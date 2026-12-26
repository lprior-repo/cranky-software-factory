//! Gates for a change to an existing repository that keeps its proofs beside its
//! crates, such as AWS inventory v2. Only the change is judged, against `CSF_BASE`.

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
    io::ErrorKind,
    path::{Path, PathBuf},
    time::Duration,
};

pub struct Change {
    id: String,
    root: PathBuf,
    base: String,
    /// Files that differ from the base and still exist, new ones included.
    files: Vec<String>,
    removed: Vec<String>,
    /// Added lines only, so older code is not blamed on this change.
    added: Vec<Source>,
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
        // Our own logs are not part of the change, even where .gitignore misses them.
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

    /// Read-only git: skip the index refresh, so two gates launched together
    /// never trip on each other's optional locks.
    fn git(&self, args: &[&str]) -> Result<String, String> {
        self.git_read_only(args)
    }

    /// Mutating git: keep the locks it genuinely needs. Read-only calls use
    /// `git`, which suppresses only the optional refresh locks.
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

    /// Changed Rust files below `dir` whose path names this item.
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

    /// Every TLA+ directory this change touched. The repo names an area after
    /// the file stem (`assessment_wnetwork03` for `aiwnetwork03`) and a stem
    /// may drop a prefix, so no name can be guessed: judge them all. Picking
    /// one would let a small unrelated area stand in for the real model, and a
    /// four-state decoy would satisfy the whole gate.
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

    /// The names an area modelling this item may have. A change that brings its
    /// own tiny area under an unrelated name is not modelling the item, it is
    /// manufacturing a spec that is cheap to satisfy.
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

    /// Every Veil model this change touched, in path order. As with `tla_dirs`,
    /// no name can be guessed: a change may bring its own model under any
    /// area name, and picking one would let a two-invariant model stand in for
    /// the real one while the real model went unjudged.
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

    /// Changed crates as (directory, package name).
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

fn scope(c: &Change) -> Verdict {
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
    none(problems, &format!("{} files changed", c.files.len()))
}

fn shortcuts(c: &Change) -> Verdict {
    none(rules::shortcuts(&c.added), "no shortcut added")
}

/// The user's standing rule for AWS inventory v2: no comments in code.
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
                out.log.display(),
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

fn test(c: &Change) -> Verdict {
    let mut total = 0;
    for (_, package) in c.packages()? {
        let argv = [
            "cargo",
            "test",
            "--locked",
            "--no-fail-fast",
            "-p",
            &package,
            "--",
            "--test-threads=1",
        ];
        let out = c.exec(&format!("test-{package}"), &c.root, 90 * MINUTE, &argv)?;
        let passed = passed_tests(&out.text);
        if passed == 0 {
            return Err(format!(
                "no test of {package} passed, see {}",
                out.log.display()
            ));
        }
        total += passed;
        if !out.ok {
            let failed = failed_tests(&out.text);
            let known = if failed.is_empty() {
                BTreeSet::new()
            } else {
                failing_on_base(c, &argv, &package)?
            };
            let new: Vec<&str> = failed.difference(&known).map(String::as_str).collect();
            if failed.is_empty() || !new.is_empty() {
                return Err(format!(
                    "{package} fails: {}, see {}",
                    new.join(", "),
                    out.log.display()
                ));
            }
        }
    }
    if total == 0 {
        return Err("no package changed, so nothing was tested".to_owned());
    }
    Ok(format!("{total} tests passed, no new failure"))
}

const GENERATED: [&str; 2] = ["catalog", ".local/aws-models"];

/// Tests that already fail without this change.
fn failing_on_base(c: &Change, argv: &[&str], package: &str) -> Result<BTreeSet<String>, String> {
    let dir = PathBuf::from(absolute(&c.root)?).join(".csf/base");
    prepare_base(c, &dir)?;
    let out = c.exec(&format!("test-base-{package}"), &dir, 90 * MINUTE, argv)?;
    if passed_tests(&out.text) == 0 {
        return Err(format!(
            "the base commit could not be tested, see {}",
            out.log.display()
        ));
    }
    Ok(failed_tests(&out.text))
}

/// Create `.csf/base` once, even when two gates start it together.
///
/// Two `git worktree add` calls into the same path race on the new worktree's
/// index lock, and the loser leaves a prunable `.git/worktrees/<name>1`
/// entry behind. The claim file, created with `create_new`, is the one gate
/// that builds the tree; the other waits for the `.ready` file, then reads
/// the finished worktree. A dead claim is retried rather than waited on
/// forever, so a gate killed mid-build does not block every later one.
fn prepare_base(c: &Change, dir: &Path) -> Result<(), String> {
    if dir.join(".ready").is_file() {
        return Ok(());
    }
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let claim = dir.with_extension("base.claim");
    // A builder that died leaves a half-made tree, and `worktree add` refuses
    // a path that exists. Clearing it is only safe once no live builder owns
    // the claim, so the counter guards the one case with no claim at all:
    // a builder that released its claim without marking the tree ready.
    let mut abandoned = 0;
    loop {
        // Claim by renaming a directory that already holds our pid, so a
        // waiter never sees a claim without one and mistakes a builder that
        // is starting for one that died. A plain file would be stolen empty.
        if claim_once(&claim)? {
            // A builder can finish while we wait for the claim, so the tree may
            // be ready already. Building again would fail, because `worktree
            // add` refuses a path that exists.
            if dir.join(".ready").is_file() {
                let _ = fs::remove_dir_all(&claim);
                return Ok(());
            }
            return build_base(c, dir, &claim);
        }
        // The builder may have finished between our failed claim and here.
        if dir.join(".ready").is_file() {
            return Ok(());
        }
        if !claim.exists() {
            // Its builder released the claim without marking the tree ready,
            // so that attempt failed. Look again, and clear the wreckage only
            // after a few looks, so a builder releasing on success is not
            // mistaken for one that failed.
            abandoned += 1;
            if abandoned > 3 {
                let _ = fs::remove_dir_all(dir);
                abandoned = 0;
            }
            continue;
        }
        // A claim whose builder died must not block a later gate forever:
        // steal it, once the pid is readable and gone.
        if !claim_is_live(&claim.join("pid")) {
            let _ = fs::remove_dir_all(&claim);
            let _ = fs::remove_dir_all(dir);
            continue;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// True when this process took the claim. `create_dir` is atomic and fails
/// when the claim is there, so exactly one builder wins. The pid is written
/// straight after; a claim without one is treated as live, never stolen,
/// because the only window is the microseconds before that write.
fn claim_once(claim: &Path) -> Result<bool, String> {
    match fs::create_dir(claim) {
        Ok(()) => {
            fs::write(claim.join("pid"), std::process::id().to_string())
                .map_err(|e| e.to_string())?;
            Ok(true)
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

fn claim_is_live(claim: &Path) -> bool {
    match fs::read_to_string(claim) {
        // A claim that has no pid yet belongs to a builder that just won it.
        Err(e) if e.kind() == ErrorKind::NotFound => true,
        Err(_) => true,
        // A pid file being written can be read back empty or partial, so an
        // unparsable pid is a builder starting, not one that died. Only a
        // pid that parses and no longer runs makes the claim stale.
        Ok(text) => text.trim().parse::<i32>().ok().is_none_or(|pid| {
            pid > 0
                && std::process::Command::new("kill")
                    .arg("-0")
                    .arg(pid.to_string())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success())
        }),
    }
}

fn build_base(c: &Change, dir: &Path, claim: &Path) -> Result<(), String> {
    let result = (|| -> Result<(), String> {
        let place = dir.to_string_lossy().into_owned();
        c.git_mutating(&["worktree", "add", "--detach", &place, &c.base])?;
        // Git does not carry generated inputs, and without them base tests fail for
        // the wrong reason, which would excuse a real new failure.
        for input in GENERATED.iter().filter(|input| c.root.join(input).is_dir()) {
            fs::create_dir_all(dir.join(input)).map_err(|e| e.to_string())?;
            let (from, to) = (format!("{input}/."), format!("{place}/{input}/"));
            let argv = ["cp", "-a", "--reflink=auto", &from, &to];
            succeeded(
                &c.exec("base-inputs", &c.root, 10 * MINUTE, &argv)?,
                "copying base inputs",
            )?;
        }
        fs::write(dir.join(".ready"), c.base.as_bytes()).map_err(|e| e.to_string())
    })();
    let _ = fs::remove_dir_all(claim);
    result
}

/// The name an area modelling this item may have: the first directory below
/// `specs/veil/`, or the file stem when the model sits directly there.
fn veil_name(model: &str) -> Option<&str> {
    let rest = model.strip_prefix("specs/veil/")?;
    match rest.split_once('/') {
        Some((dir, _)) => Some(dir),
        None => rest.strip_suffix(".lean"),
    }
}

/// `specs/veil/assessment_aib16/Model.lean` becomes `veil-assessment_aib16-Model`,
/// a log name that is one file per model and cannot collide with another model's.
fn veil_log(model: &str) -> String {
    let tail = model.strip_prefix("specs/veil/").unwrap_or(model);
    let stem = tail.strip_suffix(".lean").unwrap_or(tail);
    format!("veil-{}", stem.replace('/', "-"))
}

fn veil(c: &Change) -> Verdict {
    let models = c.veil_models()?;
    // A model named after another item, or after nothing at all, is a spec
    // made to be cheap to satisfy. Judge only models for this item.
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
        // A TLA area named after another item, or after nothing at all, is a
        // spec made to be cheap to satisfy. Judge only areas for this item.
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
    // One turn in the shared proof queue for the whole script. Without the wrapper every
    // config queues again, and waits far longer than it runs.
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
            out.log.display()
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
            return Err(format!("{proof}: flux failed, see {}", out.log.display()));
        }
    }
    Ok(format!(
        "{} Flux files hold: {}",
        proofs.len(),
        summary.join(", ")
    ))
}

fn verus(c: &Change) -> Verdict {
    // The repository's proofs need a newer Verus than the default one on PATH.
    // Prefer VERUS_BIN, then the pinned verus-aws-inventory install under
    // ~/.local/share/verus, and only then a bare `verus`.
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

/// Paths named by `#[path = "..."]` attributes, resolved against the file
/// that names them. Comments are stripped first, so a commented-out
/// attribute or a string mentioning a path counts for nothing.
fn included(from: &str, text: &str) -> Vec<String> {
    let base = from.rsplit_once('/').map_or("", |(dir, _)| dir);
    let clean = rules::strip_comments(text);
    clean
        .split("#[path")
        .skip(1)
        .filter_map(|attr| {
            let (rest, _) = attr.split_once(']')?;
            let path = rest.split('"').nth(1)?;
            // A path may be an absolute filesystem path when the file is built
            // from a checkout. Keep the part under the repo root as a bare
            // repo-relative path, or the whole path if it names no such root.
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

/// A proof of a copy proves nothing about the product.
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
    for proof in [c.proofs("specs/verus/")?, c.proofs("specs/flux/")?].concat() {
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
    // A Kani crate binds production code in its entry point and reaches the
    // harnesses through `#[path]` chains, so judge the closure of every
    // harness file, not each file alone: a file that only calls into a
    // sibling module that includes the product is linked.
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

fn mutants(c: &Change) -> Verdict {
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
    // Without `-p` cargo-mutants only scans the default package, so a change in
    // another workspace member yields no mutants and passes vacuously. Mutants
    // in test and proof files are caught by construction, so they prove nothing.
    let packages: Vec<String> = c.packages()?.into_iter().map(|(_, p)| p).collect();
    let argv = mutants_argv(&packages, &diff, &output);
    let argv: Vec<&str> = argv.iter().map(String::as_str).collect();
    let out = c.exec("mutants", &c.root, 180 * MINUTE, &argv)?;
    match parse::number_before(&out.text, " caught") {
        Some(caught) if caught > 0 => succeeded(&out, "mutation testing")
            .map(|()| format!("{caught} mutants caught, none missed")),
        _ => Err(format!("no mutant was caught, see {}", out.log.display())),
    }
}

/// The command that mutates a change. Every changed package must be named, or
/// cargo-mutants falls back to one default package. It also defaults to one
/// job, which cannot finish a large change inside the gate's time limit.
fn mutants_argv(packages: &[String], diff: &str, output: &str) -> Vec<String> {
    let mut argv: Vec<String> = ["cargo", "mutants", "--in-diff", diff]
        .into_iter()
        .map(str::to_owned)
        .collect();
    for package in packages {
        argv.push("-p".to_owned());
        argv.push(package.clone());
    }
    let jobs = mutant_jobs();
    let fixed = [
        "--output",
        output,
        "--colors",
        "never",
        "--no-shuffle",
        "--jobs",
        &jobs,
        "--exclude",
        "**/tests.rs",
        "--exclude",
        "**/tests/**",
        "--exclude",
        "**/proofs.rs",
        "--exclude",
        "**/proofs/**",
        "--baseline",
        "skip",
        "--timeout",
        "600",
        "--",
        "--locked",
    ];
    argv.extend(fixed.into_iter().map(str::to_owned));
    argv
}

/// How many mutants to build and test at once. One job per core would crowd out
/// the other work on the machine, and one job in total is far too slow.
fn mutant_jobs() -> String {
    let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
    (cpus / 4).max(2).to_string()
}

/// The TLA+ and Veil files of this item.
fn specification(c: &Change) -> Result<Vec<PathBuf>, String> {
    let mut files: Vec<PathBuf> = Vec::new();
    for dir in c.tla_dirs()? {
        let mut sources = Vec::new();
        walk(&c.root.join(&dir), &mut sources)?;
        files.extend(sources.into_iter().map(|s| PathBuf::from(s.path)));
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
    fn mutants_name_every_changed_package() {
        let argv = mutants_argv(
            &["inventory-assessment".to_owned(), "other".to_owned()],
            "/r/.csf/change.diff",
            "/r/.csf/mutants",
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
            id: id.to_owned(),
            root: PathBuf::from("/nonexistent"),
            base: "HEAD~1".to_owned(),
            files: files.iter().map(|f| (*f).to_owned()).collect(),
            removed: Vec::new(),
            added: Vec::new(),
        }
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
        // The decoy sorts first, so naming nothing is not enough: it is refused
        // before any tool runs, and so is the model it was hiding.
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
        // A file stem is a name too, for a model that sits directly under specs/veil/.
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
    fn a_dead_claim_is_stolen_and_a_live_one_is_not() -> Result<(), String> {
        let scratch = std::env::temp_dir()
            .join(format!("csf-base-claim-{}-", std::process::id()))
            .join("dir");
        let _ = fs::remove_dir_all(&scratch);
        fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
        let claim = scratch.with_extension("base.claim");
        fs::create_dir(&claim).map_err(|e| e.to_string())?;
        let pid = claim.join("pid");
        fs::write(&pid, std::process::id().to_string()).map_err(|e| e.to_string())?;
        assert!(claim_is_live(&pid), "this process is live");
        fs::write(&pid, "999999999").map_err(|e| e.to_string())?;
        assert!(!claim_is_live(&pid), "no such process");
        fs::write(&pid, "not a pid").map_err(|e| e.to_string())?;
        // A pid file being written can be read back empty or partial, so an
        // unparsable pid is a builder starting, not one that died. Stealing
        // that claim would let two builders run at once.
        assert!(claim_is_live(&pid), "a pid being written is live");
        fs::write(&pid, "").map_err(|e| e.to_string())?;
        assert!(claim_is_live(&pid), "an empty pid is live");
        fs::remove_file(&pid).map_err(|e| e.to_string())?;
        assert!(claim_is_live(&pid), "a claim being written is live");
        let _ = fs::remove_dir_all(scratch.parent().unwrap_or(&scratch));
        Ok(())
    }

    #[test]
    fn two_gates_build_the_base_worktree_once() -> Result<(), String> {
        let scratch = std::env::temp_dir()
            .join(format!("csf-base-race-{}-", std::process::id()))
            .join("main");
        let _ = fs::remove_dir_all(&scratch);
        fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
        let git = |args: &[&str]| -> Result<(), String> {
            std::process::Command::new("git")
                .arg("-C")
                .arg(&scratch)
                .args(args)
                .output()
                .map_err(|e| e.to_string())
                .and_then(|out| {
                    out.status
                        .success()
                        .then_some(())
                        .ok_or_else(|| String::from_utf8_lossy(&out.stderr).into_owned())
                })
        };
        git(&["init", "-q"])?;
        fs::write(scratch.join("f.txt"), "base\n").map_err(|e| e.to_string())?;
        git(&["add", "."])?;
        git(&["commit", "-qm", "base"])?;
        let base = std::process::Command::new("git")
            .arg("-C")
            .arg(&scratch)
            .args(["rev-parse", "HEAD"])
            .output()
            .map_err(|e| e.to_string())?;
        let base = String::from_utf8_lossy(&base.stdout).trim().to_owned();
        let c = Change {
            id: "race".to_owned(),
            root: scratch.clone(),
            base,
            files: Vec::new(),
            removed: Vec::new(),
            added: Vec::new(),
        };
        let dir = scratch.join(".csf/base");
        let ready = dir.join(".ready");
        let first = std::thread::scope(|s| {
            let a = s.spawn(|| prepare_base(&c, &dir));
            let b = s.spawn(|| prepare_base(&c, &dir));
            let (a, b) = (a.join(), b.join());
            (
                a.unwrap_or_else(|_| Err("first gate panicked".to_owned())),
                b.unwrap_or_else(|_| Err("second gate panicked".to_owned())),
            )
        });
        let logs = scratch.join(".csf/logs/race");
        let evidence = fs::read_dir(&logs)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| {
                        let text = fs::read_to_string(entry.path()).unwrap_or_default();
                        format!("{}: {text}", entry.path().display())
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        assert!(first.0.is_ok(), "{:?}\n{evidence}", first.0.err());
        assert!(first.1.is_ok(), "{:?}\n{evidence}", first.1.err());
        assert!(ready.is_file(), "the worktree was marked ready");
        assert!(
            !dir.with_extension("base.claim").exists(),
            "the claim is released"
        );
        let _ = fs::remove_dir_all(scratch.parent().unwrap_or(&scratch));
        Ok(())
    }
}
