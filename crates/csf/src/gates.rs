//! One function per gate. Every gate fails unless its tool proves it did work.

use crate::{
    lean,
    lock::{self, Lock},
    new, parse,
    parse::Verdict,
    proc::{Output, Tool},
    rules::{self, Source},
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub const MINUTE: u64 = 60;
/// Proof tools share one machine-wide queue, so their limits include waiting.
pub const PROOF_LIMIT: u64 = 90 * MINUTE;
const SIM_SEEDS: &str = "2000";
const FUZZ_SECONDS: &str = "-max_total_time=60";
const CANARIES: [&str; 3] = ["no-dedupe", "reply-before-sync", "skip-checksum"];

pub struct Slice {
    pub name: String,
    pub root: PathBuf,
    pub dir: PathBuf,
}

/// One check of a subject `T`: a standalone slice, or a change to an existing repo.
pub struct Gate<T> {
    pub name: &'static str,
    pub proves: &'static str,
    pub run: fn(&T) -> Verdict,
}

const FROZEN: [&str; 6] = [
    "slice.md",
    "tla/Spec.tla",
    "tla/Spec.cfg",
    "tla/Export.tla",
    "tla/Export.cfg",
    "veil/Model.lean",
];

/// Cheapest first, so an agent hears about simple mistakes before slow proofs start.
pub const GATES: [Gate<Slice>; 15] = [
    Gate {
        name: "kit",
        proves: "the shell is the embedded csf-kit, and main.rs calls it",
        run: kit,
    },
    Gate {
        name: "trace",
        proves: "every requirement reaches a model and a Rust check",
        run: trace,
    },
    Gate {
        name: "shortcuts",
        proves: "no proof is assumed, admitted, trusted or ignored",
        run: shortcuts,
    },
    Gate {
        name: "pure",
        proves: "the core has no I/O, clock, dependencies or silenced lints",
        run: pure,
    },
    Gate {
        name: "lint",
        proves: "rustfmt and clippy are clean, warnings denied",
        run: lint,
    },
    Gate {
        name: "test",
        proves: "unit and behaviour tests pass, none ignored",
        run: test,
    },
    Gate {
        name: "dst",
        proves: "deterministic simulation survives faults and catches planted bugs",
        run: dst,
    },
    Gate {
        name: "twin",
        proves: "a real server matches its twin through SIGKILL and retries",
        run: twin,
    },
    Gate {
        name: "veil",
        proves: "the invariants hold for unbounded state",
        run: veil,
    },
    Gate {
        name: "tla",
        proves: "TLC finds no error and takes every action",
        run: tla,
    },
    Gate {
        name: "conform",
        proves: "compiled Rust equals the TLA+ model on every reachable step",
        run: conform,
    },
    Gate {
        name: "flux",
        proves: "refinement types hold on the production guards",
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
        name: "mutants",
        proves: "the tests notice every mutation of the core",
        run: mutants,
    },
];

/// Fuzzing is timed, so it runs apart from the exact gates.
pub const FUZZ: Gate<Slice> = Gate {
    name: "fuzz",
    proves: "coverage-guided fuzzing finds no crash",
    run: fuzz,
};

/// Gates that judge the specification before any Rust exists.
pub const SPEC: [&str; 2] = ["veil", "tla"];

impl Slice {
    fn tool<'a>(&'a self, logs: &'a Path, log: &'a str, cwd: &'a Path, limit: u64) -> Tool<'a> {
        Tool {
            logs,
            log,
            cwd,
            limit: Duration::from_secs(limit),
            no_optional_locks: false,
        }
    }

    fn logs(&self) -> PathBuf {
        self.root.join(".csf/logs").join(&self.name)
    }

    fn exec(&self, log: &str, cwd: &Path, limit: u64, argv: &[&str]) -> Result<Output, String> {
        self.tool(&self.logs(), log, cwd, limit).run(argv, None)
    }

    fn package(&self, part: &str) -> String {
        format!("{}-{part}", self.name)
    }

    fn read(&self, path: &str) -> Result<String, String> {
        fs::read_to_string(self.dir.join(path)).map_err(|e| format!("{path}: {e}"))
    }

    fn sources(&self, below: &str) -> Result<Vec<Source>, String> {
        let mut found = Vec::new();
        walk(&self.dir.join(below), &mut found)?;
        Ok(found)
    }

    /// Build the slice's binary once and return its path.
    fn binary(&self) -> Result<String, String> {
        let app = self.package("app");
        let built = self.exec(
            "build",
            &self.root,
            30 * MINUTE,
            &["cargo", "build", "-q", "-p", &app],
        )?;
        succeeded(&built, "cargo build")?;
        let target =
            env::var_os("CARGO_TARGET_DIR").map_or_else(|| self.root.join("target"), PathBuf::from);
        let path = target.join("debug").join(&self.name);
        path.is_file()
            .then(|| path.to_string_lossy().into_owned())
            .ok_or_else(|| format!("no binary at {}", path.display()))
    }
}

pub fn walk(dir: &Path, found: &mut Vec<Source>) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let path = entry.map_err(|e| e.to_string())?.path();
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if path.is_dir() {
            if !["target", "states", "corpus", "artifacts"].contains(&name.as_str()) {
                walk(&path, found)?;
            }
        } else if let Ok(text) = fs::read_to_string(&path) {
            found.push(Source {
                path: path.to_string_lossy().into_owned(),
                text,
            });
        }
    }
    Ok(())
}

pub fn succeeded(output: &Output, what: &str) -> Result<(), String> {
    output
        .ok
        .then_some(())
        .ok_or_else(|| format!("{what} failed, see {}", output.failure_log().display()))
}

/// Combine the exit status with the evidence in the text. Both must be good.
pub fn judge(output: &Output, what: &str, verdict: Verdict) -> Verdict {
    let verdict = verdict.map_err(|why| format!("{why}, see {}", output.failure_log().display()));
    verdict.and_then(|proof| succeeded(output, what).map(|()| proof))
}

pub fn none(problems: Vec<String>, ok: &str) -> Verdict {
    if problems.is_empty() {
        Ok(ok.to_owned())
    } else {
        Err(problems.join("\n     "))
    }
}

pub fn text_of(sources: &[Source]) -> String {
    sources
        .iter()
        .map(|s| s.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// `rustfmt` may reflow the vendored kit, but it cannot change its meaning,
/// so canonicalize both sides with `rustfmt --edition 2021` and compare
/// byte for byte. No separate checksum file is needed: the kit is embedded
/// in this binary.
fn canonical(bytes: &[u8], label: &str) -> Result<Vec<u8>, String> {
    let dir = env::temp_dir().join(format!("csf-kit-{label}-{}", std::process::id()));
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("kit.rs");
    fs::write(&file, bytes).map_err(|e| e.to_string())?;
    let out = std::process::Command::new("rustfmt")
        .args([
            "--edition",
            "2021",
            "--config",
            "skip_children=true",
            &file.to_string_lossy(),
        ])
        .output()
        .map_err(|e| format!("rustfmt is not installed: {e}"))?;
    if !out.status.success() {
        return Err(format!("rustfmt could not parse the {} kit", label));
    }
    let text = fs::read(&file).map_err(|e| e.to_string())?;
    let _ = fs::remove_dir_all(&dir);
    Ok(text)
}

/// The shell that runs a slice must be the one `csf` embeds. Without this a
/// slice can print the simulator and twin counters itself and be accepted.
fn kit(s: &Slice) -> Verdict {
    let mut problems = Vec::new();
    let manifest = s.root.join("Cargo.toml");
    match fs::read_to_string(&manifest) {
        Ok(text) if text.contains("\"vendor/csf-kit\"") => {}
        _ => problems
            .push("Cargo.toml does not list `vendor/csf-kit` as a workspace member".to_owned()),
    }
    let vendor = s.root.join("vendor/csf-kit");
    let mut found = Vec::new();
    walk(&vendor, &mut found)?;
    let embedded: Vec<&str> = new::KIT.iter().map(|(path, _)| *path).collect();
    let mut seen = Vec::new();
    let mut canonicalized = Vec::new();
    for (path, text) in new::KIT {
        if !path.ends_with(".rs") {
            continue;
        }
        canonicalized.push((*path, canonical(text.as_bytes(), "embedded")?));
    }
    for (path, want) in &canonicalized {
        let file = vendor.join(path);
        match fs::read(&file) {
            Ok(bytes) if canonical(&bytes, "vendored")? == *want => {
                seen.push(path);
            }
            Ok(_) => problems.push(format!(
                "vendor/csf-kit/{path} differs from the embedded kit"
            )),
            Err(_) => problems.push(format!("vendor/csf-kit/{path} is missing")),
        }
    }
    // A `Cargo.toml` is not Rust, so it is compared byte for byte.
    for (path, text) in new::KIT {
        if path.ends_with(".rs") {
            continue;
        }
        match fs::read_to_string(vendor.join(path)) {
            Ok(got) if got == *text => seen.push(path),
            Ok(_) => problems.push(format!(
                "vendor/csf-kit/{path} differs from the embedded kit"
            )),
            Err(_) => problems.push(format!("vendor/csf-kit/{path} is missing")),
        }
    }
    let extra: Vec<String> = found
        .iter()
        .filter_map(|source| {
            source
                .path
                .strip_prefix(vendor.to_string_lossy().as_ref())
                .map(|rel| rel.trim_start_matches(std::path::MAIN_SEPARATOR).to_owned())
        })
        .filter(|rel| !embedded.contains(&rel.as_str()))
        .collect();
    if !extra.is_empty() {
        problems.push(format!(
            "vendor/csf-kit has files outside the embedded kit: {}",
            extra.join(", ")
        ));
    }
    let crate_name = format!("{}_app", s.name.replace('-', "_"));
    let main = s.read("app/src/main.rs")?;
    if !rules::code_only(&main).contains(&format!("csf_kit::run::<{crate_name}::")) {
        problems.push(format!(
            "app/src/main.rs must call `csf_kit::run::<{crate_name}::...>()`, not print gate evidence itself"
        ));
    }
    let manifest = s.read("app/Cargo.toml")?;
    if !manifest.contains("csf-kit = { path = \"../../../vendor/csf-kit\" }") {
        problems.push("app/Cargo.toml must depend on the vendored csf-kit by path".to_owned());
    }
    if problems.is_empty() {
        Ok(format!(
            "{} kit files match the embedded kit, main.rs calls it",
            seen.len()
        ))
    } else {
        Err(problems.join("\n     "))
    }
}

fn trace(s: &Slice) -> Verdict {
    let spec = s.read("slice.md")?;
    let wanted = rules::requirements(&spec)?;
    let model = [s.sources("tla")?, s.sources("veil")?]
        .map(|v| text_of(&v))
        .join("\n");
    let tests = [s.sources("core")?, s.sources("app")?]
        .map(|v| text_of(&v))
        .join("\n");
    // The code the proof gates judge: core and app sources without their
    // test items. A helper defined only in a test is not verified.
    let verified = [s.sources("core/src")?, s.sources("app/src")?]
        .map(|v| text_of(&v))
        .join("\n");
    none(
        rules::untraced(&wanted, &model, &spec, &tests, &verified),
        &format!("{} requirements traced", wanted.len()),
    )
}

fn shortcuts(s: &Slice) -> Verdict {
    let sources = s.sources("")?;
    none(
        rules::shortcuts(&sources),
        &format!("{} files clean", sources.len()),
    )
}

fn pure(s: &Slice) -> Verdict {
    let core = s.sources("core/src")?;
    let manifest = s.read("core/Cargo.toml")?;
    let mut problems = rules::impurities(&core);
    problems.extend(rules::core_dependencies(&manifest));
    if rules::forbidden_test_harness(&manifest) {
        problems.push("core/Cargo.toml [[test]] may not set harness = false".to_owned());
    }
    problems.extend(rules::silenced_lints(&core));
    problems.extend(rules::loosened(&manifest, &s.sources("")?));
    none(problems, "core is pure")
}

fn lint(s: &Slice) -> Verdict {
    let format = s.exec(
        "fmt",
        &s.root,
        5 * MINUTE,
        &["cargo", "fmt", "--all", "--check"],
    )?;
    succeeded(&format, "cargo fmt --check")?;
    let argv = [
        "cargo",
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ];
    let clippy = s.exec("clippy", &s.root, 30 * MINUTE, &argv)?;
    succeeded(&clippy, "clippy").map(|()| "rustfmt and clippy clean".to_owned())
}

fn test(s: &Slice) -> Verdict {
    let out = s.exec(
        "test",
        &s.root,
        30 * MINUTE,
        &[
            "cargo",
            "test",
            "-p",
            &s.package("core"),
            "-p",
            &s.package("app"),
        ],
    )?;
    judge(&out, "cargo test", parse::tests(&out.text))
}

/// The `sim` header must name this slice and the seed range, and the run
/// must reach more than one outcome. A canned report can print counters but
/// cannot know the machine's name from the flag it was given.
fn sim_header(s: &Slice, text: &str) -> Result<(), String> {
    let expected = format!("sim machine={} from=0 seeds={SIM_SEEDS} ", s.name);
    if !text.lines().any(|line| line.starts_with(&expected)) {
        return Err(format!(
            "simulation did not report `machine={}` over {SIM_SEEDS} seeds",
            s.name
        ));
    }
    let outcomes = text
        .lines()
        .find(|line| line.starts_with("outcomes "))
        .ok_or("simulation printed no outcomes")?;
    let distinct = outcomes
        .split_whitespace()
        .skip(1)
        .filter(|token| token.contains('=') && !token.ends_with("=0"))
        .count();
    if distinct < 2 {
        return Err(format!(
            "simulation reached {distinct} outcome(s), not a machine that decides"
        ));
    }
    Ok(())
}

fn dst(s: &Slice) -> Verdict {
    kit(s)?;
    let binary = s.binary()?;
    let sim = |log: &str| {
        s.exec(
            log,
            &s.root,
            15 * MINUTE,
            &[&binary, "sim", "--seeds", SIM_SEEDS],
        )
    };
    let (first, second) = (sim("dst")?, sim("dst-again")?);
    succeeded(&first, "simulation")?;
    if first.text != second.text {
        return Err("the same seeds gave different traces".to_owned());
    }
    sim_header(s, &first.text)?;
    let faults = [
        "commits",
        "dropped",
        "duplicated",
        "reordered",
        "crashes",
        "torn",
        "corrupted",
        "failed_syncs",
        "retries",
    ];
    let proof = parse::counters(&first.text, &faults)?;
    for canary in CANARIES {
        let log = format!("dst-{canary}");
        let out = s.exec(
            &log,
            &s.root,
            15 * MINUTE,
            &[&binary, "sim", "--seeds", SIM_SEEDS, "--canary", canary],
        )?;
        if out.ok || !out.text.contains(" failed: ") {
            return Err(format!("the simulator missed the planted bug `{canary}`"));
        }
    }
    Ok(format!("{proof}, {} planted bugs caught", CANARIES.len()))
}

fn twin(s: &Slice) -> Verdict {
    kit(s)?;
    let binary = s.binary()?;
    let dir = env::temp_dir().join(format!("csf-twin-{}", std::process::id()));
    let path = dir.to_string_lossy().into_owned();
    let out = s.exec(
        "twin",
        &s.root,
        10 * MINUTE,
        &[&binary, "twin", "--dir", &path, "--seed", "7"],
    )?;
    if !out.text.contains(&format!("twin machine={} ", s.name)) {
        return Err(format!("twin did not report `machine={}`", s.name));
    }
    judge(
        &out,
        "twin",
        parse::counters(
            &out.text,
            &["lockstep", "concurrent", "kills", "duplicates", "hangups"],
        ),
    )
}

fn veil(s: &Slice) -> Verdict {
    let text = s.read("veil/Model.lean")?;
    // A model that can print its own verdict, or that opens the kernel, is not
    // evidence even when Veil's output looks right.
    none(lean::model(&text), "veil/Model.lean is a Veil model")?;
    let model = absolute(&s.dir.join("veil/Model.lean"))?;
    let home = veil_home(&text)?;
    let out = s.exec("veil", &home, 20 * MINUTE, &["lake", "lean", &model])?;
    judge(&out, "veil", parse::veil(&out.text))
}

/// Where Veil is installed. The model itself must ask for kernel-checked
/// proofs; `lean::model` is what judges that, so this only resolves the path.
pub fn veil_home(_model: &str) -> Result<PathBuf, String> {
    let home = env::var("VEIL_HOME")
        .or_else(|_| env::var("HOME").map(|h| format!("{h}/.local/share/veil")));
    home.map(PathBuf::from).map_err(|e| e.to_string())
}

/// Verus leaves a compiled library in its working directory, so keep it out of the sources.
pub fn scratch(root: &Path) -> Result<PathBuf, String> {
    let dir = root.join(".csf/verus");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

pub fn absolute(path: &Path) -> Result<String, String> {
    fs::canonicalize(path)
        .map(|p| p.to_string_lossy().into_owned())
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn tlc(s: &Slice, module: &str) -> Result<Output, String> {
    let states = absolute(&s.root)? + "/.csf/tlc-" + module;
    let config = format!("{module}.cfg");
    // One worker keeps printed tuples whole.
    let argv = [
        "tlc",
        "-workers",
        "1",
        "-coverage",
        "1",
        "-cleanup",
        "-metadir",
        &states,
        "-config",
        &config,
        module,
    ];
    s.exec(
        &format!("tlc-{module}"),
        &s.dir.join("tla"),
        PROOF_LIMIT,
        &argv,
    )
}

fn tla(s: &Slice) -> Verdict {
    let config = s.read("tla/Spec.cfg")?;
    if !config.contains("INVARIANT") || !config.contains("PROPERT") {
        return Err("Spec.cfg must check invariants and temporal properties".to_owned());
    }
    let out = tlc(s, "Spec")?;
    judge(&out, "TLC", parse::tlc(&out.text))
}

fn conform(s: &Slice) -> Verdict {
    let export = tlc(s, "Export")?;
    judge(&export, "TLC export", parse::tlc(&export.text))?;
    let transitions = parse::transitions(&export.text)?;
    let state_len = transitions.first().map_or(0, |t| t.state_len).to_string();
    let lines = |f: fn(&parse::Transition) -> &str| {
        transitions
            .iter()
            .map(|t| f(t).to_owned() + "\n")
            .collect::<String>()
    };
    let input = s.logs().join("conform.in");
    fs::write(&input, lines(|t| &t.input)).map_err(|e| e.to_string())?;
    let binary = s.binary()?;
    let logs = s.logs();
    let out = s
        .tool(&logs, "conform", &s.root, 5 * MINUTE)
        .run(&[&binary, "replay", &state_len], Some(&input))?;
    succeeded(&out, "replay")?;
    let answers: Vec<&str> = out.text.lines().collect();
    if answers.len() != transitions.len() {
        return Err(format!(
            "{} transitions but {} answers",
            transitions.len(),
            answers.len()
        ));
    }
    let differs = transitions
        .iter()
        .zip(answers)
        .find(|(t, got)| t.expected != **got);
    match differs {
        Some((t, got)) => Err(format!(
            "on `{}` the model gives `{}` but Rust gives `{got}`",
            t.input, t.expected
        )),
        None => Ok(format!("{} model transitions replayed", transitions.len())),
    }
}

fn flux(s: &Slice) -> Verdict {
    let source = s.read("flux/src/lib.rs")?;
    let source_code = rules::code_only(&source);
    let source_paths = rules::strip_comments(&source);
    if !source_paths.contains("core/src/guards.rs") {
        return Err("flux/src/lib.rs must check core/src/guards.rs".to_owned());
    }
    if !source_code.contains("should_fail") {
        return Err("flux/src/lib.rs must keep a should_fail canary".to_owned());
    }
    let guards = s.read("core/src/guards.rs")?;
    let guards_code = rules::code_only(&guards);
    if !guards_code.contains("flux_rs::sig") {
        return Err("guards.rs has no Flux signature".to_owned());
    }
    let untried = rules::untried(&guards_code, &source_code);
    if !untried.is_empty() {
        return Err(format!(
            "flux/src/lib.rs needs an accepted and a should_fail call of: {}",
            untried.join(", ")
        ));
    }
    let canary = rules::canaries(&source_code);
    if !canary.is_empty() {
        return Err(canary.join("; "));
    }
    // A fresh target directory: a cached success prints nothing and proves nothing.
    let target = absolute(&s.root)? + "/.csf/flux-target";
    if Path::new(&target).exists() {
        fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
    }
    let argv = [
        "env",
        &format!("CARGO_TARGET_DIR={target}"),
        "cargo",
        "flux",
    ];
    let out = s.exec("flux", &s.dir.join("flux"), PROOF_LIMIT, &argv)?;
    succeeded(&out, "flux")?;
    let summary = parse::flux_summary(&out.text)?;
    let checked = format!("Checking {} ", s.package("flux"));
    out.text
        .contains(&checked)
        .then(|| format!("{summary}, guards checked, canaries rejected"))
        .ok_or_else(|| {
            format!(
                "Flux never checked the slice, see {}",
                out.failure_log().display()
            )
        })
}

fn verus(s: &Slice) -> Verdict {
    let source = absolute(&s.dir.join("core/src/lib.rs"))?;
    let argv = ["verus", "--crate-type=lib", "--no-cheating", &source];
    let out = s.exec("verus", &scratch(&s.root)?, PROOF_LIMIT, &argv)?;
    judge(&out, "verus", parse::verus(&out.text))
}

pub fn covered(harnesses: &str) -> Result<(), String> {
    let bare = rules::uncovered(harnesses);
    if bare.is_empty() {
        return Ok(());
    }
    Err(format!(
        "no kani::cover after the last assumption in: {}",
        bare.join(", ")
    ))
}

fn kani(s: &Slice) -> Verdict {
    if !s
        .read("core/src/lib.rs")?
        .contains("#[cfg(kani)]\nmod proofs;")
    {
        return Err(
            "core/src/lib.rs must keep its harnesses in `#[cfg(kani)] mod proofs;`".to_owned(),
        );
    }
    let source = text_of(&s.sources("core/src")?);
    covered(&source)?;
    let harnesses = source.matches("#[kani::proof]").count();
    let out = s.exec(
        "kani",
        &s.root,
        PROOF_LIMIT,
        &["cargo", "kani", "-p", &s.package("core")],
    )?;
    judge(&out, "kani", parse::kani(&out.text, harnesses))
}

fn mutants(s: &Slice) -> Verdict {
    let output = absolute(&s.root)? + "/.csf/mutants";
    fs::create_dir_all(&output).map_err(|e| e.to_string())?;
    let argv = [
        "cargo",
        "mutants",
        "--package",
        &s.package("core"),
        "--output",
        &output,
        "--colors",
        "never",
        "--no-shuffle",
        // Kani harnesses are not compiled by `cargo test`. The Kani gate runs them.
        "--exclude",
        "**/proofs.rs",
    ];
    let out = s.exec("mutants", &s.root, 60 * MINUTE, &argv)?;
    let caught = parse::number_before(&out.text, " caught").unwrap_or(0);
    if caught == 0 {
        return Err(format!(
            "no mutant was caught, see {}",
            out.failure_log().display()
        ));
    }
    succeeded(&out, "mutation testing").map(|()| format!("{caught} mutants caught, none missed"))
}

fn fuzz(s: &Slice) -> Verdict {
    let argv = [
        "cargo",
        "+nightly",
        "fuzz",
        "run",
        "--fuzz-dir",
        "fuzz",
        "machine",
        "--",
        FUZZ_SECONDS,
        "-print_final_stats=1",
    ];
    let out = s.exec("fuzz", &s.dir, 30 * MINUTE, &argv)?;
    let runs = parse::number_after(&out.text, "stat::number_of_executed_units:").unwrap_or(0);
    succeeded(&out, "fuzzing")?;
    if runs < 1_000 {
        return Err(format!(
            "only {runs} fuzz runs, see {}",
            out.failure_log().display()
        ));
    }
    Ok(format!("{runs} inputs, no crash"))
}

fn lock(s: &Slice) -> Lock<'_> {
    Lock {
        root: &s.root,
        name: &s.name,
        files: FROZEN.iter().map(|f| s.dir.join(f)).collect(),
    }
}

pub fn freeze(s: &Slice) -> Verdict {
    lock::freeze(&lock(s))
}

/// The approved specification must be the one the Rust was judged against.
pub fn locked(s: &Slice) -> Verdict {
    lock::check(&lock(s))
}
