use crate::{
    gates::{
        absolute, covered, judge, none, scratch, succeeded, text_of, veil_home, walk, Gate, MINUTE,
        PROOF_LIMIT,
    },
    lean,
    lock::{self, Lock},
    parse::{self, Verdict},
    proc::{Output, Tool},
    rules::{self, Source},
};
use std::{
    collections::BTreeSet,
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

mod remap;
pub use remap::FOCUSED;

pub struct Change {
    pub profile: Profile,
    id: String,
    root: PathBuf,
    base: String,
    files: Vec<String>,
    removed: Vec<String>,
    added: Vec<Source>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Profile {
    Full,
    Streamlined,
    Remap,
}

impl Profile {
    fn configured() -> Result<Self, String> {
        match env::var("CSF_REPO_PROFILE") {
            Err(env::VarError::NotPresent) => Ok(Self::Full),
            Ok(name) if name == "full" => Ok(Self::Full),
            Ok(name) if name == "streamlined" => Ok(Self::Streamlined),
            Ok(name) if name == "remap" => Ok(Self::Remap),
            _ => Err("CSF_REPO_PROFILE must be full, streamlined or remap".to_owned()),
        }
    }

    pub fn includes(self, gate: &str) -> bool {
        match self {
            Self::Full => true,
            Self::Streamlined => !matches!(gate, "tla" | "verus" | "mutants"),
            Self::Remap => matches!(gate, "scope" | "shortcuts" | "comments" | "lint"),
        }
    }
}

pub const SPEC: [Gate<Change>; 2] = [
    Gate {
        name: "veil",
        proves: "the invariants hold for unbounded state",
        run: veil,
    },
    Gate {
        name: "tla",
        proves: "TLC passes and every witness is reachable",
        run: tla,
    },
];

pub const GATES: [Gate<Change>; 12] = [
    Gate {
        name: "scope",
        proves: "the change stays in product code and keeps every proof",
        run: scope,
    },
    Gate {
        name: "shortcuts",
        proves: "no added proof is assumed, admitted, trusted or ignored",
        run: shortcuts,
    },
    Gate {
        name: "comments",
        proves: "no code comment is added, the repository's house rule",
        run: comments,
    },
    Gate {
        name: "lint",
        proves: "changed files are formatted and free of clippy errors",
        run: lint,
    },
    Gate {
        name: "test",
        proves: "changed packages pass, no failure is new",
        run: test,
    },
    Gate {
        name: "veil",
        proves: "the invariants hold for unbounded state",
        run: veil,
    },
    Gate {
        name: "tla",
        proves: "TLC passes and every witness is reachable",
        run: tla,
    },
    Gate {
        name: "flux",
        proves: "refinement types hold on production code",
        run: flux,
    },
    Gate {
        name: "verus",
        proves: "Rust equals its specification for all inputs",
        run: verus,
    },
    Gate {
        name: "kani",
        proves: "compiled code meets every harness, covers reachable",
        run: kani,
    },
    Gate {
        name: "linked",
        proves: "each proof includes a production file from this change",
        run: linked,
    },
    Gate {
        name: "mutants",
        proves: "the tests notice every mutation of the change",
        run: mutants,
    },
];

pub const LOCKED: Gate<Change> = Gate {
    name: "locked",
    proves: "the specification is the approved one",
    run: locked,
};

impl Change {
    pub fn open(id: &str) -> Result<Self, String> {
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        if id.is_empty() || !id.chars().all(plain) {
            return Err(format!(
                "bad item id `{id}`: use the short id, such as aib16"
            ));
        }
        let base = env::var("CSF_BASE")
            .map_err(|_| "set CSF_BASE to the commit this work started from")?;
        let mut change = Self {
            profile: Profile::configured()?,
            id: id.to_owned(),
            root: PathBuf::from("."),
            base,
            files: Vec::new(),
            removed: Vec::new(),
            added: Vec::new(),
        };
        let commit = format!("{}^{{commit}}", change.base);
        change.base = change
            .git(&["rev-parse", "--verify", &commit])?
            .trim()
            .to_owned();
        let base = change.base.clone();
        let mut untracked = change.lines(&["ls-files", "--others", "--exclude-standard"])?;
        untracked.retain(|path| !path.starts_with(".csf/"));
        change.removed = change.lines(&[
            "diff",
            "--name-only",
            "--no-renames",
            "--diff-filter=D",
            &base,
        ])?;
        change.files = change.lines(&[
            "diff",
            "--name-only",
            "--no-renames",
            "--diff-filter=d",
            &base,
        ])?;
        change.added = added_lines(&change.git(&[
            "diff",
            "--no-ext-diff",
            "--no-renames",
            "--unified=0",
            &base,
        ])?);
        for path in untracked {
            if let Ok(text) = fs::read_to_string(change.root.join(&path)) {
                change.added.push(Source {
                    path: path.clone(),
                    text,
                });
            }
            change.files.push(path);
        }
        Ok(change)
    }

    fn exec(&self, log: &str, cwd: &Path, limit: u64, argv: &[&str]) -> Result<Output, String> {
        let logs = absolute(&self.root)? + "/.csf/logs/" + &self.id;
        Tool {
            logs: Path::new(&logs),
            log,
            cwd,
            limit: Duration::from_secs(limit),
            no_optional_locks: false,
        }
        .run(argv, None)
    }

    pub(crate) fn base_dir(&self) -> Result<PathBuf, String> {
        Ok(PathBuf::from(absolute(&self.root)?).join(".csf/base"))
    }

    pub(crate) fn run_in(
        &self,
        cwd: &Path,
        log: &str,
        limit: u64,
        argv: &[&str],
    ) -> Result<Output, String> {
        self.exec(log, cwd, limit, argv)
    }

    pub(crate) fn add_worktree(&self, dir: &Path) -> Result<String, String> {
        self.git_mutating(&[
            "worktree",
            "add",
            "--detach",
            &dir.to_string_lossy(),
            &self.base,
        ])
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn base(&self) -> &str {
        &self.base
    }

    #[cfg(test)]
    pub(crate) fn fixture(root: PathBuf, base: String) -> Self {
        Self {
            profile: Profile::Full,
            id: "race".to_owned(),
            root,
            base,
            files: Vec::new(),
            removed: Vec::new(),
            added: Vec::new(),
        }
    }

    fn git(&self, args: &[&str]) -> Result<String, String> {
        self.git_read_only(args)
    }

    fn git_mutating(&self, args: &[&str]) -> Result<String, String> {
        let argv: Vec<&str> = [&["git", "-c", "core.quotePath=false"], args].concat();
        let out = self.exec_git(&argv, false)?;
        succeeded(&out, "git").map(|()| out.text)
    }

    fn git_read_only(&self, args: &[&str]) -> Result<String, String> {
        let argv: Vec<&str> = [&["git", "-c", "core.quotePath=false"], args].concat();
        let out = self.exec_git(&argv, true)?;
        succeeded(&out, "git").map(|()| out.text)
    }

    fn exec_git(&self, argv: &[&str], no_optional_locks: bool) -> Result<Output, String> {
        let logs = absolute(&self.root)? + "/.csf/logs/" + &self.id;
        Tool {
            logs: Path::new(&logs),
            log: "git",
            cwd: &self.root,
            limit: Duration::from_secs(5 * MINUTE),
            no_optional_locks,
        }
        .run(argv, None)
    }

    fn lines(&self, args: &[&str]) -> Result<Vec<String>, String> {
        Ok(self.git(args)?.lines().map(str::to_owned).collect())
    }

    fn proofs(&self, dir: &str) -> Result<Vec<&str>, String> {
        let found: Vec<&str> = self
            .files
            .iter()
            .map(String::as_str)
            .filter(|f| {
                f.starts_with(dir) && f.ends_with(".rs") && f.to_lowercase().contains(&self.id)
            })
            .collect();
        if found.is_empty() {
            Err(format!("no proof named {} below {dir}", self.id))
        } else {
            Ok(found)
        }
    }

    fn tla_dirs(&self) -> Result<Vec<String>, String> {
        let mut dirs: Vec<String> = self
            .files
            .iter()
            .map(String::as_str)
            .filter_map(|f| {
                f.strip_prefix("specs/tla/")
                    .and_then(|rest| rest.split_once('/'))
            })
            .map(|(dir, _)| format!("specs/tla/{dir}"))
            .collect();
        dirs.sort_unstable();
        dirs.dedup();
        if dirs.is_empty() {
            return Err("no TLA+ directory under specs/tla/ in this change".to_owned());
        }
        Ok(dirs)
    }

    fn area_names(&self) -> Vec<String> {
        let mut names = vec![self.id.clone()];
        if let Some(stem) = self.id.strip_prefix("ai") {
            names.push(stem.to_owned());
        }
        let prefixed = names
            .iter()
            .map(|name| format!("assessment_{name}"))
            .collect::<Vec<_>>();
        names.extend(prefixed);
        names
    }

    fn veil_models(&self) -> Result<Vec<String>, String> {
        let mut models: Vec<String> = self
            .files
            .iter()
            .filter(|f| f.starts_with("specs/veil/") && f.ends_with(".lean"))
            .cloned()
            .collect();
        models.sort_unstable();
        models.dedup();
        if models.is_empty() {
            return Err(format!(
                "no Veil model under specs/veil/ in this change: write specs/veil/{}/Model.lean",
                self.id
            ));
        }
        Ok(models)
    }

    fn kani_dir(&self) -> PathBuf {
        self.root.join(format!("verification/{}-kani", self.id))
    }

    fn packages(&self) -> Result<Vec<(String, String)>, String> {
        let dirs: BTreeSet<String> = self
            .files
            .iter()
            .chain(&self.removed)
            .filter_map(|f| crate_dir(f))
            .collect();
        dirs.into_iter()
            .map(|dir| {
                let manifest = fs::read_to_string(self.root.join(&dir).join("Cargo.toml"))
                    .map_err(|e| format!("{dir}: {e}"))?;
                package_name(&manifest)
                    .map(|name| (dir.clone(), name))
                    .ok_or_else(|| format!("{dir} has no package name"))
            })
            .collect()
    }
}

fn crate_dir(path: &str) -> Option<String> {
    let mut parts = path.split('/');
    match (parts.next()?, parts.next()?) {
        ("crates", name) => parts.next().map(|_| format!("crates/{name}")),
        ("src" | "tests", _) => Some(".".to_owned()),
        _ => None,
    }
}

fn package_name(manifest: &str) -> Option<String> {
    let package = manifest.split_once("[package]")?.1;
    let line = package
        .lines()
        .map(str::trim)
        .take_while(|l| !l.starts_with('['))
        .find(|l| l.starts_with("name"))?;
    line.split('"').nth(1).map(str::to_owned)
}

fn added_lines(diff: &str) -> Vec<Source> {
    let mut found: Vec<Source> = Vec::new();
    let mut in_header = false;
    for line in diff.lines() {
        if line.starts_with("diff --git ") {
            in_header = true;
        } else if line.starts_with("@@") {
            in_header = false;
        } else if in_header {
            if let Some(path) = line.strip_prefix("+++ b/") {
                found.push(Source {
                    path: path.to_owned(),
                    text: String::new(),
                });
            }
        } else if let (Some(text), Some(source)) = (line.strip_prefix('+'), found.last_mut()) {
            source.text.push_str(text);
            source.text.push('\n');
        }
    }
    found
}

const PRODUCT: [&str; 6] = [
    "crates/",
    "src/",
    "tests/",
    "specs/",
    "verification/",
    "Cargo.",
];

fn check_file_cap(c: &Change) -> Verdict {
    let cap = match c.profile {
        Profile::Streamlined => 10,
        Profile::Remap => 6,
        Profile::Full => return Ok("full profile: no per-repair file cap".to_owned()),
    };
    let changed = c.files.len() + c.removed.len();
    if changed > cap {
        return Err(format!(
            "{changed} files changed, over the per-repair cap of {cap}: split the repair into smaller, independent fixes"
        ));
    }
    Ok("within the per-repair file cap".to_owned())
}

fn scope(c: &Change) -> Verdict {
    if c.profile == Profile::Remap {
        remap::scope(c)?;
    }
    if c.files.is_empty() {
        return Err("nothing changed".to_owned());
    }
    let mut manifest_problems = Vec::new();
    for file in c.files.iter().filter(|f| f.ends_with("Cargo.toml")) {
        let text = fs::read_to_string(c.root.join(file)).map_err(|e| format!("{file}: {e}"))?;
        if rules::forbidden_test_harness(&text) {
            manifest_problems.push(format!("{file}: [[test]] may not set harness = false"));
        }
    }
    if !manifest_problems.is_empty() {
        return Err(manifest_problems.join("\n     "));
    }
    let outside = c
        .files
        .iter()
        .filter(|f| !PRODUCT.iter().any(|p| f.starts_with(p)))
        .map(|f| format!("{f}: outside the product"));
    let lost = c.removed.iter().filter(|f| {
        f.starts_with("specs/") || f.starts_with("verification/") || f.contains("tests")
    });
    let problems = outside
        .chain(lost.map(|f| format!("{f}: a proof or test was deleted")))
        .collect();
    let verdict = none(problems, &format!("{} files changed", c.files.len()));
    verdict.and_then(|_| check_file_cap(c))
}

fn shortcuts(c: &Change) -> Verdict {
    none(rules::repo_shortcuts(&c.added), "no shortcut added")
}

fn comments(c: &Change) -> Verdict {
    none(rules::comments(&c.added), "no comment added")
}

fn lint(c: &Change) -> Verdict {
    let rust: Vec<&str> = c
        .files
        .iter()
        .map(String::as_str)
        .filter(|f| f.ends_with(".rs"))
        .collect();
    if rust.is_empty() {
        return Err("no Rust changed".to_owned());
    }
    let format = [
        &[
            "rustfmt",
            "--edition",
            "2024",
            "--check",
            "--config",
            "skip_children=true",
        ],
        rust.as_slice(),
    ]
    .concat();
    succeeded(
        &c.exec("fmt", &c.root, 5 * MINUTE, &format)?,
        "rustfmt --check",
    )?;
    for (_, package) in c.packages()? {
        let argv = [
            "cargo",
            "clippy",
            "--locked",
            "-p",
            &package,
            "--no-deps",
            "--message-format=short",
            "--",
            "-D",
            "warnings",
        ];
        let out = c.exec(&format!("clippy-{package}"), &c.root, 60 * MINUTE, &argv)?;
        let errors: Vec<&str> = out.text.lines().filter(|l| l.contains(": error")).collect();
        let mine: Vec<String> = errors
            .iter()
            .filter(|l| rust.iter().any(|f| l.starts_with(&format!("{f}:"))))
            .take(20)
            .map(|l| (*l).to_owned())
            .collect();
        if !mine.is_empty() || (!out.ok && (errors.is_empty() || out.text.contains(": error[E"))) {
            return Err(format!(
                "clippy on {package}, see {}\n     {}",
                out.failure_log().display(),
                mine.join("\n     ")
            ));
        }
    }
    Ok("formatted, no clippy error in changed files".to_owned())
}

fn failed_tests(text: &str) -> BTreeSet<String> {
    text.lines()
        .filter_map(|l| {
            l.strip_prefix("test ")?
                .strip_suffix(" ... FAILED")
                .map(str::to_owned)
        })
        .collect()
}

fn passed_tests(text: &str) -> u64 {
    text.lines()
        .filter(|l| l.starts_with("test result:"))
        .filter_map(|l| parse::number_before(l, " passed"))
        .sum()
}

fn parallel_test_packages() -> Result<BTreeSet<String>, String> {
    const KEY: &str = "CSF_PARALLEL_TEST_PACKAGES";
    let mut names = BTreeSet::new();
    let list = match env::var(KEY) {
        Ok(list) => list,
        Err(env::VarError::NotPresent) => return Ok(names),
        Err(env::VarError::NotUnicode(_)) => return Err(format!("{KEY} must be UTF-8")),
    };
    for name in list.split(',') {
        if name.is_empty()
            || name.starts_with('-')
            || !name.bytes().any(|b| b.is_ascii_alphanumeric())
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            || !names.insert(name.to_owned())
        {
            return Err(format!(
                "{KEY} requires comma-separated distinct package names"
            ));
        }
    }
    Ok(names)
}

fn checked_failures(out: &Output, package: &str) -> Result<BTreeSet<String>, String> {
    let names = failed_tests(&out.text);
    let count = out
        .text
        .lines()
        .filter(|l| l.starts_with("test result:"))
        .try_fold(0u64, |total, line| {
            total.checked_add(parse::number_before(line, " failed")?)
        });
    if count != Some(names.len() as u64) || out.ok != names.is_empty() {
        return Err(format!(
            "inconsistent test failures for {package}, see {}",
            out.failure_log().display()
        ));
    }
    Ok(names)
}

fn parse_test_threads(raw: &str) -> Result<u32, String> {
    let threads: u32 = raw
        .trim()
        .parse()
        .map_err(|_| "CSF_TEST_THREADS must be a positive integer".to_owned())?;
    if threads == 0 {
        return Err("CSF_TEST_THREADS must be a positive integer".to_owned());
    }
    Ok(threads)
}

fn test_threads(package: &str) -> Result<u32, String> {
    if let Ok(raw) = env::var("CSF_TEST_THREADS") {
        return parse_test_threads(&raw);
    }
    if parallel_test_packages()?.contains(package) {
        Ok(2)
    } else {
        Ok(1)
    }
}

fn test(c: &Change) -> Verdict {
    let mut total = 0;
    for (_, package) in c.packages()? {
        let threads_arg = format!("--test-threads={}", test_threads(&package)?);
        let argv = [
            "cargo",
            "test",
            "--locked",
            "--no-fail-fast",
            "-p",
            &package,
            "--",
            threads_arg.as_str(),
        ];
        let out = c.exec(&format!("test-{package}"), &c.root, 90 * MINUTE, &argv)?;
        if c.profile == Profile::Remap && !remap::package_includes(&out.text, &c.id) {
            return Err(format!(
                "missing or failed integration target {}, see {}",
                c.id,
                out.failure_log().display()
            ));
        }
        let passed = passed_tests(&out.text);
        if passed == 0 {
            return Err(format!(
                "no test of {package} passed, see {}",
                out.failure_log().display()
            ));
        }
        total += passed;
        let failed = checked_failures(&out, &package)?;
        if !failed.is_empty() {
            let known = failing_on_base(c, &argv, &package)?;
            let new: Vec<&str> = failed.difference(&known).map(String::as_str).collect();
            if !new.is_empty() {
                return Err(format!(
                    "{package} fails: {}, see {}",
                    new.join(", "),
                    out.failure_log().display()
                ));
            }
        }
    }
    if total == 0 {
        return Err("no package changed, so nothing was tested".to_owned());
    }
    Ok(format!("{total} tests passed, no new failure"))
}

fn failing_on_base(c: &Change, argv: &[&str], package: &str) -> Result<BTreeSet<String>, String> {
    let out = crate::base::build(c, argv, package)?;
    if passed_tests(&out.text) == 0 {
        return Err(format!(
            "the base commit could not be tested, see {}",
            out.failure_log().display()
        ));
    }
    checked_failures(&out, package)
}

fn veil_name(model: &str) -> Option<&str> {
    let rest = model.strip_prefix("specs/veil/")?;
    match rest.split_once('/') {
        Some((dir, _)) => Some(dir),
        None => rest.strip_suffix(".lean"),
    }
}

fn veil_log(model: &str) -> String {
    let tail = model.strip_prefix("specs/veil/").unwrap_or(model);
    let stem = tail.strip_suffix(".lean").unwrap_or(tail);
    format!("veil-{}", stem.replace('/', "-"))
}

fn veil(c: &Change) -> Verdict {
    let models = c.veil_models()?;
    for model in &models {
        let name = veil_name(model).unwrap_or_default().to_owned();
        if !c.area_names().contains(&name) {
            return Err(format!(
                "{model} does not model {}: name it for the item or its file stem",
                c.id
            ));
        }
    }
    let mut summary = Vec::new();
    for model in &models {
        let path = c.root.join(model);
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let problems = lean::model(&text);
        if !problems.is_empty() {
            return Err(format!("{model}: {}", problems.join("; ")));
        }
        let out = c.exec(
            &veil_log(model),
            &veil_home(&text)?,
            20 * MINUTE,
            &["lake", "lean", &absolute(&path)?],
        )?;
        summary.push(judge(&out, "veil", parse::veil(&out.text))?);
    }
    Ok(summary.join(", "))
}

fn tla(c: &Change) -> Verdict {
    let mut all = Vec::new();
    for dir in &c.tla_dirs()? {
        let name = dir.trim_start_matches("specs/tla/");
        if !c.area_names().contains(&name.to_owned()) {
            return Err(format!(
                "{dir} does not model {}: name it for the item or its file stem",
                c.id
            ));
        }
        let mut sources = Vec::new();
        walk(&c.root.join(dir), &mut sources)?;
        all.push((dir.clone(), sources));
    }
    let mut proofs = 0;
    let mut witnesses = 0;
    for (dir, sources) in &all {
        let configs: Vec<&Source> = sources
            .iter()
            .filter(|s| s.path.ends_with(".cfg"))
            .collect();
        let dir_witnesses = configs
            .iter()
            .filter(|s| s.path.ends_with(".expect-violation.cfg"))
            .count();
        let dir_proofs = configs
            .iter()
            .filter(|s| !s.path.ends_with(".expect-violation.cfg") && s.text.contains("INVARIANT"))
            .count();
        if dir_witnesses == 0 || dir_proofs == 0 {
            return Err(format!(
                "{dir} needs a safety config with an INVARIANT and an expect-violation witness"
            ));
        }
        proofs += dir_proofs;
        witnesses += dir_witnesses;
    }
    let mut argv = vec!["verify-scoped", "bash", "scripts/verify-tla.sh"];
    argv.extend(all.iter().map(|(dir, _)| dir.as_str()));
    let argv: Vec<&str> = argv;
    let out = c.exec("tla", &c.root, PROOF_LIMIT, &argv)?;
    succeeded(&out, "verify-tla.sh")?;
    let total: usize = all
        .iter()
        .map(|(_, sources)| sources.iter().filter(|s| s.path.ends_with(".cfg")).count())
        .sum();
    let passed = out.text.lines().filter(|l| l.starts_with("ok ")).count();
    let explored = out
        .text
        .lines()
        .filter(|l| parse::number_before(l, " distinct states found").is_some_and(|n| n > 0))
        .count();
    if passed != total || explored < proofs {
        return Err(format!(
            "{passed} of {total} configs passed, {explored} explored states, see {}",
            out.failure_log().display()
        ));
    }
    Ok(format!(
        "{proofs} safety configs hold, {witnesses} witnesses reached"
    ))
}

fn flux(c: &Change) -> Verdict {
    let proofs = c.proofs("specs/flux/")?;
    let mut summary = Vec::new();
    for proof in &proofs {
        let text = fs::read_to_string(c.root.join(proof)).map_err(|e| e.to_string())?;
        let code = rules::code_only(&text);
        let output = absolute(&c.root)? + "/.csf/flux.rmeta";
        let argv = [
            "flux",
            "--cfg",
            "flux",
            "--edition",
            "2024",
            "--crate-type",
            "lib",
            "--emit",
            "metadata",
            "-o",
            &output,
            proof,
        ];
        let out = c.exec("flux", &c.root, PROOF_LIMIT, &argv)?;
        let proof_summary =
            parse::flux_summary(&out.text).map_err(|why| format!("{proof}: {why}"))?;
        let expects_violation = code.lines().any(|line| {
            let line = line.trim();
            line.starts_with("#[") && line.contains("should_fail")
        });
        let witness = code.contains("flux_expect_violation");
        if out.ok {
            summary.push(format!("{proof}: {proof_summary}"));
        } else if (expects_violation || witness) && out.text.contains("E0999") {
            summary.push(format!(
                "{proof}: expected refinement violation, {proof_summary}"
            ));
        } else {
            return Err(format!(
                "{proof}: flux failed, see {}",
                out.failure_log().display()
            ));
        }
    }
    Ok(format!(
        "{} Flux files hold: {}",
        proofs.len(),
        summary.join(", ")
    ))
}

fn verus(c: &Change) -> Verdict {
    let binary = env::var("VERUS_BIN")
        .ok()
        .filter(|v| !v.is_empty())
        .or_else(|| {
            let home = env::var("HOME").ok()?;
            let dir =
                format!("{home}/.local/share/verus/0.2026.12.06.d8ac11a/verus-x86-linux/verus");
            (fs::metadata(&dir).is_ok()).then_some(dir)
        })
        .unwrap_or_else(|| "verus".to_owned());
    let mut summary = Vec::new();
    for proof in c.proofs("specs/verus/")? {
        let source = absolute(&c.root.join(proof))?;
        let argv = [
            "verify-scoped",
            &binary,
            "--edition",
            "2024",
            "--crate-type",
            "lib",
            "--cfg",
            "inventory_verus",
            "--no-cheating",
            &source,
        ];
        let out = c.exec("verus", &scratch(&c.root)?, PROOF_LIMIT, &argv)?;
        summary.push(judge(&out, "verus", parse::verus(&out.text))?);
    }
    Ok(summary.join(", "))
}

fn kani(c: &Change) -> Verdict {
    let dir = c.kani_dir();
    let mut sources = Vec::new();
    walk(&dir, &mut sources)?;
    let source = text_of(&sources);
    covered(&source)?;
    let harnesses = source.matches("#[kani::proof]").count();
    let out = c.exec("kani", &dir, PROOF_LIMIT, &["cargo", "kani"])?;
    judge(&out, "kani", parse::kani(&out.text, harnesses))
}

fn included(from: &str, text: &str) -> Vec<String> {
    let base = from.rsplit_once('/').map_or("", |(dir, _)| dir);
    let clean = rules::strip_comments(text);
    clean
        .split("#[path")
        .skip(1)
        .filter_map(|attr| {
            let (rest, _) = attr.split_once(']')?;
            let path = rest.split('"').nth(1)?;
            if path.starts_with('/') {
                let rel = path
                    .rsplit("/crates/")
                    .next()
                    .map_or(path.to_owned(), |tail| format!("crates/{tail}"));
                return (!rel.is_empty()
                    && rel.ends_with(".rs")
                    && !rel.contains(char::is_whitespace))
                .then_some(rel);
            }
            (!path.is_empty() && path.ends_with(".rs") && !path.contains(char::is_whitespace))
                .then(|| resolve(base, path))
        })
        .collect()
}

fn resolve(base: &str, path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in base.split('/').chain(path.split('/')) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

fn linked(c: &Change) -> Verdict {
    let kani = format!("verification/{}-kani/", c.id);
    let harness: Vec<&str> = c
        .files
        .iter()
        .map(String::as_str)
        .filter(|f| f.starts_with(&kani) && f.ends_with(".rs"))
        .collect();
    if harness.is_empty() {
        return Err(format!("no Kani harness below {kani}"));
    }
    let mut problems = Vec::new();
    let mut proofs = c.proofs("specs/flux/")?;
    if c.profile.includes("verus") {
        proofs.extend(c.proofs("specs/verus/")?);
    }
    for proof in proofs {
        let text = fs::read_to_string(c.root.join(proof)).map_err(|e| format!("{proof}: {e}"))?;
        let production = included(proof, &text)
            .into_iter()
            .any(|p| p.starts_with("crates/") && c.files.contains(&p));
        if !production {
            problems.push(format!(
                "{proof}: includes no production file from this change"
            ));
        }
    }
    let mut production = false;
    let mut todo: Vec<String> = harness.iter().map(|f| (*f).to_owned()).collect();
    let mut seen: Vec<String> = Vec::new();
    while let Some(file) = todo.pop() {
        if seen.contains(&file) {
            continue;
        }
        let text = fs::read_to_string(c.root.join(&file)).map_err(|e| format!("{file}: {e}"))?;
        for target in included(&file, &text) {
            if target.starts_with("crates/") && c.files.contains(&target) {
                production = true;
            } else if harness.contains(&target.as_str()) && !todo.contains(&target) {
                todo.push(target);
            }
        }
        seen.push(file);
    }
    if !production {
        problems.push(format!(
            "{kani}: the harness includes no production file from this change"
        ));
    }
    none(problems, "every proof reads production code")
}

mod mutation;
mod slots;

fn mutants(c: &Change) -> Verdict {
    let ceiling = mutant_jobs_ceiling()?;
    let _slot = slots::acquire()?;
    let root = absolute(&c.root)?;
    let (diff, output) = (root.clone() + "/.csf/change.diff", root + "/.csf/mutants");
    fs::create_dir_all(&output).map_err(|e| e.to_string())?;
    let mut text = c.git(&[
        "diff",
        "--no-ext-diff",
        "--no-renames",
        &c.base,
        "--",
        "crates",
        "src",
    ])?;
    for path in c.lines(&[
        "ls-files",
        "--others",
        "--exclude-standard",
        "--",
        "crates",
        "src",
    ])? {
        let body = fs::read_to_string(c.root.join(&path)).map_err(|e| format!("{path}: {e}"))?;
        let count = body.lines().count();
        let lines: String = body.lines().map(|l| format!("+{l}\n")).collect();
        text.push_str(&format!("diff --git a/{path} b/{path}\nnew file mode 100644\n--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{count} @@\n{lines}"));
    }
    fs::write(&diff, text).map_err(|e| e.to_string())?;
    let changed = c.packages()?;
    let inputs = mutation::Inputs::prepare(c)?;
    if let [(dir, package)] = changed.as_slice() {
        let path = c.root.join(dir);
        if mutation::large_library(&path, &c.id) {
            return mutation::staged(c, &inputs, package, &diff, &output, ceiling);
        }
    }
    let packages: Vec<String> = changed.into_iter().map(|(_, p)| p).collect();
    let argv = mutants_argv(&packages, &diff, &output, ceiling);
    let out = inputs.run(c, "mutants", 180 * MINUTE, argv)?;
    match parse::number_before(&out.text, " caught") {
        Some(caught) if caught > 0 => succeeded(&out, "mutation testing")
            .map(|()| format!("{caught} mutants caught, none missed")),
        _ => Err(format!(
            "no mutant was caught, see {}",
            out.failure_log().display()
        )),
    }
}

fn mutants_argv(
    packages: &[String],
    diff: &str,
    output: &str,
    ceiling: Option<usize>,
) -> Vec<String> {
    let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
    let mut argv = mutation_command(packages, diff, output, (cpus / 4).max(2), ceiling);
    argv.extend(["--baseline", "skip", "--", "--locked"].map(str::to_owned));
    argv
}

fn mutation_command(
    packages: &[String],
    diff: &str,
    output: &str,
    requested: usize,
    ceiling: Option<usize>,
) -> Vec<String> {
    let mut argv: Vec<String> = ["cargo", "mutants", "--in-diff", diff]
        .into_iter()
        .map(str::to_owned)
        .collect();
    for package in packages {
        argv.push("-p".to_owned());
        argv.push(package.clone());
    }
    let jobs = cap_jobs(requested, ceiling);
    let jobs = if ceiling.is_some() {
        crate::pressure::mutation_jobs(jobs)
    } else {
        jobs
    };
    if ceiling.is_some() {
        let tasks = std::thread::available_parallelism()
            .map_or(2, |n| n.get())
            .min(jobs * 2);
        println!("  .. mutation budget: {jobs} workers, {tasks} Cargo jobserver tasks");
        argv.extend(["--jobserver-tasks".to_owned(), tasks.to_string()]);
    }
    let jobs = jobs.to_string();
    let fixed = [
        "--output",
        output,
        "--colors",
        "never",
        "--no-shuffle",
        "--jobs",
        &jobs,
        r#"--cargo-arg=--config=build.build-dir="target""#,
        "--exclude",
        "**/tests.rs",
        "--exclude",
        "**/tests/**",
        "--exclude",
        "**/proofs.rs",
        "--exclude",
        "**/proofs/**",
        "--timeout",
        "600",
    ];
    argv.extend(fixed.into_iter().map(str::to_owned));
    argv
}

fn parse_mutant_jobs(value: &str) -> Result<usize, String> {
    let parsed = if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
        None
    } else {
        value.parse::<usize>().ok()
    };
    match parsed {
        Some(n) if (1..=8).contains(&n) => Ok(n),
        _ => Err(format!(
            "invalid CSF_MUTANT_JOBS `{value}`: use a whole number from 1 to 8"
        )),
    }
}

fn mutant_jobs_ceiling() -> Result<Option<usize>, String> {
    match env::var_os("CSF_MUTANT_JOBS") {
        None => Ok(None),
        Some(value) => match value.to_str() {
            Some(text) => parse_mutant_jobs(text).map(Some),
            None => Err("invalid CSF_MUTANT_JOBS: use a whole number from 1 to 8".to_owned()),
        },
    }
}

fn cap_jobs(jobs: usize, ceiling: Option<usize>) -> usize {
    ceiling.map_or(jobs, |ceiling| jobs.min(ceiling))
}

fn specification(c: &Change) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<PathBuf> = Vec::new();
    if c.profile.includes("tla") || c.files.iter().any(|p| p.starts_with("specs/tla/")) {
        for dir in c.tla_dirs()? {
            let mut sources = Vec::new();
            walk(&c.root.join(&dir), &mut sources)?;
            files.extend(sources.into_iter().map(|s| PathBuf::from(s.path)));
        }
    }
    files.extend(c.veil_models()?.into_iter().map(PathBuf::from));
    files.sort();
    Ok(files)
}

pub fn freeze(c: &Change) -> Verdict {
    lock::freeze(&Lock {
        root: &c.root,
        name: &c.id,
        files: specification(c)?,
    })
}

fn locked(c: &Change) -> Verdict {
    lock::check(&Lock {
        root: &c.root,
        name: &c.id,
        files: specification(c)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_added_lines_are_judged() {
        let diff = "diff --git a/crates/a/src/x.rs b/crates/a/src/x.rs\n--- a/crates/a/src/x.rs\n+++ b/crates/a/src/x.rs\n@@ -1 +1 @@\n-    assume(true);\n+++ counter;\n";
        let added = added_lines(diff);
        assert_eq!(
            added
                .iter()
                .map(|s| (s.path.as_str(), s.text.as_str()))
                .collect::<Vec<_>>(),
            [("crates/a/src/x.rs", "++ counter;\n")]
        );
    }

    #[test]
    fn parse_test_threads_accepts_only_positive_integers() {
        assert_eq!(parse_test_threads("1"), Ok(1));
        assert_eq!(parse_test_threads("8"), Ok(8));
        assert_eq!(parse_test_threads(" 4 "), Ok(4));
        assert!(parse_test_threads("0").is_err());
        assert!(parse_test_threads("-1").is_err());
        assert!(parse_test_threads("fast").is_err());
        assert!(parse_test_threads("").is_err());
    }

    #[test]
    fn mutants_name_every_changed_package() {
        let argv = mutants_argv(
            &["inventory-assessment".to_owned(), "other".to_owned()],
            "/r/.csf/change.diff",
            "/r/.csf/mutants",
            None,
        );
        let names_package = argv
            .iter()
            .zip(argv.iter().skip(1))
            .any(|(flag, name)| flag == "-p" && name == "inventory-assessment");
        assert!(names_package, "{argv:?}");
        let count = argv.iter().filter(|a| *a == "-p").count();
        assert_eq!(count, 2, "{argv:?}");
        assert!(
            argv.iter().any(|a| a == "**/tests.rs"),
            "mutants in test files are caught by construction"
        );
        assert!(argv.iter().any(|a| a == "**/proofs.rs"), "{argv:?}");
        let jobs = argv
            .windows(2)
            .find(|pair| pair.first().is_some_and(|f| f == "--jobs"))
            .and_then(|pair| pair.get(1))
            .and_then(|jobs| jobs.parse::<usize>().ok());
        assert!(jobs.is_some_and(|n| n >= 2), "{argv:?}");
        assert!(argv
            .iter()
            .take_while(|arg| arg.as_str() != "--")
            .any(|arg| arg == r#"--cargo-arg=--config=build.build-dir="target""#));
    }

    #[test]
    fn packages_come_from_changed_paths() {
        assert_eq!(
            crate_dir("crates/assessment/src/lib.rs").as_deref(),
            Some("crates/assessment")
        );
        assert_eq!(crate_dir("crates/README.md"), None);
        assert_eq!(crate_dir("src/main.rs").as_deref(), Some("."));
        assert_eq!(crate_dir("specs/tla/a/A.tla"), None);
        assert_eq!(
            package_name("[package]\nname = \"inventory-assessment\"\n").as_deref(),
            Some("inventory-assessment")
        );
        assert_eq!(
            package_name("[package]\nversion = \"1\"\n[lib]\nname = \"x\""),
            None
        );
    }

    #[test]
    fn proofs_resolve_to_production_files() {
        let text = "#[path = \"../../crates/assessment/src/finance/a.rs\"]\nmod a;";
        assert_eq!(
            included("specs/verus/proof.rs", text),
            ["crates/assessment/src/finance/a.rs"]
        );
    }

    #[test]
    fn commented_path_attributes_do_not_link() {
        let text = "// #[path = \"../../crates/assessment/src/finance/a.rs\"]\nmod a;";
        assert!(included("specs/verus/proof.rs", text).is_empty());
        let text = "let s = \"#[path = \\\"../../crates/a.rs\\\"]\";";
        assert!(included("specs/verus/proof.rs", text).is_empty());
    }

    #[test]
    fn failing_tests_are_named() {
        let text = "test a::b ... FAILED\ntest c ... ok\ntest result: FAILED. 1 passed; 1 failed; 0 ignored";
        assert_eq!(failed_tests(text).into_iter().collect::<Vec<_>>(), ["a::b"]);
        assert_eq!(passed_tests(text), 1);
    }

    fn change(id: &str, files: &[&str]) -> Change {
        Change {
            profile: Profile::Full,
            id: id.to_owned(),
            root: PathBuf::from("/nonexistent"),
            base: "HEAD~1".to_owned(),
            files: files.iter().map(|f| (*f).to_owned()).collect(),
            removed: Vec::new(),
            added: Vec::new(),
        }
    }

    #[test]
    fn per_repair_file_cap_allows_ten_and_rejects_more() {
        let mut ten = change(
            "aiw",
            &[
                "crates/a.rs",
                "crates/b.rs",
                "crates/c.rs",
                "crates/d.rs",
                "crates/e.rs",
                "crates/f.rs",
                "crates/g.rs",
                "crates/h.rs",
                "crates/i.rs",
                "crates/j.rs",
            ],
        );
        ten.profile = Profile::Streamlined;
        assert!(check_file_cap(&ten).is_ok());
        let mut eleven = change("aiw", &["crates/a.rs"]);
        eleven.profile = Profile::Streamlined;
        eleven.removed = (0..10).map(|n| format!("crates/removed{n}.rs")).collect();
        let err = match check_file_cap(&eleven) {
            Ok(_) => String::new(),
            Err(why) => why,
        };
        assert!(err.contains("over the per-repair cap of 10"), "{err}");
        let mut wide_full = change("aiw", &["crates/a.rs"]);
        wide_full.removed = (0..20).map(|n| format!("crates/removed{n}.rs")).collect();
        assert!(
            check_file_cap(&wide_full).is_ok(),
            "full profile is exempt from the per-repair cap"
        );
    }

    #[test]
    fn streamlined_gate_set_is_exact() {
        let names = |profile: Profile| {
            GATES
                .iter()
                .filter(|g| profile.includes(g.name))
                .map(|g| g.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(Profile::Full).len(), 12);
        assert_eq!(
            names(Profile::Streamlined),
            [
                "scope",
                "shortcuts",
                "comments",
                "lint",
                "test",
                "veil",
                "flux",
                "kani",
                "linked"
            ]
        );
        assert!(Profile::Streamlined.includes(LOCKED.name));
    }

    #[test]
    fn every_touched_tla_area_is_judged() {
        let c = change(
            "aiwnetwork03",
            &[
                "specs/tla/assessment_wnetwork03/A.tla",
                "specs/tla/aaa_trivial/Second.tla",
            ],
        );
        let dirs = c.tla_dirs().unwrap_or_default();
        assert_eq!(
            dirs,
            [
                "specs/tla/aaa_trivial".to_owned(),
                "specs/tla/assessment_wnetwork03".to_owned()
            ]
        );
        assert!(dirs.len() > 1, "a decoy cannot hide");
    }

    #[test]
    fn a_foreign_tla_area_is_rejected() {
        let c = change("aiwnetwork03", &["specs/tla/aaa_trivial/Second.tla"]);
        let names = c.area_names();
        for name in [
            "aiwnetwork03",
            "wnetwork03",
            "assessment_aiwnetwork03",
            "assessment_wnetwork03",
        ] {
            assert!(names.contains(&name.to_owned()), "{name} in {names:?}");
        }
        assert!(!names.contains(&"aaa_trivial".to_owned()));
        assert!(tla(&c).is_err(), "a decoy area is not this item's model");
    }

    #[test]
    fn every_touched_veil_model_is_judged() {
        let c = change(
            "aiwnetwork03",
            &[
                "specs/veil/aaa_trivial/Model.lean",
                "specs/veil/aiwnetwork03/Model.lean",
            ],
        );
        let models = c.veil_models().unwrap_or_default();
        assert_eq!(
            models,
            [
                "specs/veil/aaa_trivial/Model.lean".to_owned(),
                "specs/veil/aiwnetwork03/Model.lean".to_owned()
            ]
        );
        assert!(
            models.len() > 1,
            "a decoy model cannot hide behind the real one"
        );
    }

    #[test]
    fn a_foreign_veil_model_is_rejected() {
        let decoy = change("aiwnetwork03", &["specs/veil/aaa_trivial/Model.lean"]);
        let err = veil(&decoy).err().unwrap_or_default();
        assert!(err.contains("does not model aiwnetwork03"), "{err}");

        let hidden = change(
            "aiwnetwork03",
            &[
                "specs/veil/aaa_trivial/Model.lean",
                "specs/veil/aiwnetwork03/Model.lean",
            ],
        );
        let err = veil(&hidden).err().unwrap_or_default();
        assert!(err.contains("specs/veil/aaa_trivial"), "{err}");
        assert!(err.contains("does not model aiwnetwork03"), "{err}");
    }

    #[test]
    fn a_named_veil_model_passes_the_name_check() {
        let c = change("aib16", &["specs/veil/aib16/Model.lean"]);
        let models = c.veil_models().unwrap_or_default();
        let name = models
            .first()
            .and_then(|m| veil_name(m))
            .unwrap_or_default();
        assert_eq!(name, "aib16");
        assert!(c.area_names().contains(&name.to_owned()), "{name}");
        assert_eq!(
            models.first().map(|m| veil_log(m)).unwrap_or_default(),
            "veil-aib16-Model"
        );
        let flat = change("aib16", &["specs/veil/aib16.lean"]);
        let models = flat.veil_models().unwrap_or_default();
        let name = models
            .first()
            .and_then(|m| veil_name(m))
            .unwrap_or_default();
        assert_eq!(name, "aib16");
        assert_eq!(
            models.first().map(|m| veil_log(m)).unwrap_or_default(),
            "veil-aib16"
        );
    }

    #[test]
    fn two_veil_models_do_not_share_a_log() {
        let models = [
            "specs/veil/aib16/Model.lean",
            "specs/veil/aib16/Second.lean",
            "specs/veil/assessment_aib16/Model.lean",
        ];
        let logs: Vec<String> = models.iter().map(|m| veil_log(m)).collect();
        assert_eq!(
            logs,
            [
                "veil-aib16-Model".to_owned(),
                "veil-aib16-Second".to_owned(),
                "veil-assessment_aib16-Model".to_owned()
            ]
        );
    }

    #[test]
    fn a_change_without_a_veil_model_says_so() {
        let c = change("aib16", &["specs/tla/assessment_aib16/Spec.tla"]);
        let err = c.veil_models().err().unwrap_or_default();
        assert!(err.contains("specs/veil/aib16/Model.lean"), "{err}");
    }

    #[test]
    fn mutant_jobs_accepts_one_through_eight() {
        assert_eq!(parse_mutant_jobs("1"), Ok(1));
        assert_eq!(parse_mutant_jobs("4"), Ok(4));
        assert_eq!(parse_mutant_jobs("8"), Ok(8));
    }

    #[test]
    fn mutant_jobs_rejects_values_outside_one_through_eight() {
        for value in ["0", "9", "-1", "", "abc", "2.0", " 2", "2 ", "+2"] {
            assert!(parse_mutant_jobs(value).is_err(), "{value:?}");
        }
        assert!(parse_mutant_jobs("999999999999999999999").is_err());
    }

    #[test]
    fn mutant_jobs_ceiling_never_increases() {
        assert_eq!(cap_jobs(4, None), 4);
        assert_eq!(cap_jobs(4, Some(8)), 4);
        assert_eq!(cap_jobs(4, Some(2)), 2);
        assert_eq!(cap_jobs(2, Some(1)), 1);
        let args = mutants_argv(&["fixture".to_owned()], "diff", "output", Some(1));
        assert!(args.windows(2).any(|pair| pair == ["--jobs", "1"]));
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--jobserver-tasks", "2"] || pair == ["--jobserver-tasks", "1"]));
        assert!(!mutants_argv(&[], "diff", "output", None)
            .iter()
            .any(|arg| arg == "--jobserver-tasks"));
    }
}
