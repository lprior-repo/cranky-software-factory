use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output},
};

type Checked<T = ()> = Result<T, String>;

#[path = "defects/batch.rs"]
mod batch;
#[path = "defects/mutation.rs"]
mod mutation;
#[path = "defects/remap.rs"]
mod remap;
#[path = "defects/test_parallel.rs"]
mod test_parallel;
#[path = "defects/titania.rs"]
mod titania;

const PROOF_GATES: [&str; 8] = [
    "veil", "tla", "conform", "flux", "verus", "kani", "mutants", "fuzz",
];

const SLICE_MD: &str = "slices/holds/slice.md";
const CORE: &str = "slices/holds/core/src/lib.rs";
const GUARDS: &str = "slices/holds/core/src/guards.rs";
const PROOFS: &str = "slices/holds/core/src/proofs.rs";
const BEHAVIOUR: &str = "slices/holds/core/tests/behaviour.rs";
const FLUX: &str = "slices/holds/flux/src/lib.rs";
const APP: &str = "slices/holds/app/src/lib.rs";
const MAIN: &str = "slices/holds/app/src/main.rs";
const RETRY: &str = "slices/holds/app/tests/retry.rs";
const SPEC: &str = "slices/holds/tla/Spec.tla";
const SPEC_CFG: &str = "slices/holds/tla/Spec.cfg";
const VEIL: &str = "slices/holds/veil/Model.lean";
const NODE: &str = "vendor/csf-kit/src/node.rs";
const STORAGE: &str = "vendor/csf-kit/src/storage.rs";

struct Defect {
    gate: &'static str,
    name: &'static str,
    file: &'static str,
    from: &'static str,
    to: &'static str,
    verdict: &'static str,
    log: Option<(&'static str, &'static str)>,
}

const RULES: [Defect; 15] = [
    Defect {
        gate: "shortcuts",
        name: "a Rust test unwraps a value",
        file: BEHAVIOUR,
        from: "Some(account) => account,",
        to: "Some(account) => Some(account).unwrap (),",
        verdict: "behaviour.rs:5: `.unwrap(`",
        log: None,
    },
    Defect {
        gate: "shortcuts",
        name: "a Kani harness expects success after an assumption",
        file: PROOFS,
        from: "Some(account) => account,",
        to: "Some(account) => Some(account)\n            .expect(\"valid account\"),",
        verdict: "proofs.rs:8: `.expect(`",
        log: None,
    },
    Defect {
        gate: "pure",
        name: "a test target with no harness",
        file: "slices/holds/core/Cargo.toml",
        from: "[lints]\nworkspace = true",
        to: "[lints]\nworkspace = true\n\n[[test]]\nname = \"fake\"\nharness = false",
        verdict: "[[test]] may not set harness = false",
        log: None,
    },
    Defect {
        gate: "trace",
        name: "a requirement keeps only refusal examples",
        file: BEHAVIOUR,
        from: "(account(0, 6, 2), Outcome::Applied)",
        to: "(account(5, 1, 2), Outcome::Insufficient)",
        verdict: "R2 has no accepting and refusing example",
        log: None,
    },
    Defect {
        gate: "trace",
        name: "a requirement loses its test",
        file: RETRY,
        from: "fn r8_a_retry_after",
        to: "fn a_retry_after",
        verdict: "R8 is not covered by a Rust test or proof",
        log: None,
    },
    Defect {
        gate: "trace",
        name: "requirements lose their model property",
        file: SPEC,
        from: "R2_R3_R4_R5_Effects ==",
        to: "Effects ==",
        verdict: "R2 is not covered by the TLA+ or Veil model",
        log: None,
    },
    Defect {
        gate: "shortcuts",
        name: "assume(false) in the core",
        file: GUARDS,
        from: "    if b <= a {",
        to: "    proof! { assume(false); }\n    if b <= a {",
        verdict: "guards.rs:9: `assume(`",
        log: None,
    },
    Defect {
        gate: "shortcuts",
        name: "assume (false) with a space",
        file: GUARDS,
        from: "    if b <= a {",
        to: "    proof! { assume (false); }\n    if b <= a {",
        verdict: "guards.rs:9:",
        log: None,
    },
    Defect {
        gate: "shortcuts",
        name: "sorry in the Veil model",
        file: VEIL,
        from: "#check_invariants",
        to: "theorem done : False := by sorry\n#check_invariants",
        verdict: "`sorry`",
        log: None,
    },
    Defect {
        gate: "pure",
        name: "a clock in the core",
        file: CORE,
        from: "use vstd::prelude::*;",
        to: "use std::time::Instant;\nuse vstd::prelude::*;",
        verdict: "lib.rs:12: `std` in the pure core",
        log: None,
    },
    Defect {
        gate: "pure",
        name: "a clock behind a grouped import",
        file: CORE,
        from: "use vstd::prelude::*;",
        to: "use std::{time::Instant};\nuse vstd::prelude::*;",
        verdict: "in the pure core",
        log: None,
    },
    Defect {
        gate: "pure",
        name: "a random number dependency",
        file: "slices/holds/core/Cargo.toml",
        from: "[dependencies]\n",
        to: "[dependencies]\nrand = \"0.9\"\n",
        verdict: "rand",
        log: None,
    },
    Defect {
        gate: "pure",
        name: "a silenced lint",
        file: CORE,
        from: "pub fn step(",
        to: "#[allow(clippy::unwrap_used)]\npub fn step(",
        verdict: "a lint is switched off",
        log: None,
    },
    Defect {
        gate: "trace",
        name: "a gap in the requirement numbers",
        file: SLICE_MD,
        from: "- R4. ",
        to: "- R9. ",
        verdict: "numbered R1, R2, ... with no gaps",
        log: None,
    },
    Defect {
        gate: "shortcuts",
        name: "a TLC state constraint",
        file: SPEC_CFG,
        from: "CHECK_DEADLOCK FALSE",
        to: "CONSTRAINT TypeOK\nCHECK_DEADLOCK FALSE",
        verdict: "`CONSTRAINT`",
        log: None,
    },
];

const RUNS: [Defect; 11] = [
    Defect {
        gate: "lint",
        name: "unchecked indexing",
        file: APP,
        from: "        let near = rng.below(1_000);",
        to: "        let near = [rng.below(1_000)][usize::from(rng.chance(0))];",
        verdict: "clippy failed",
        log: Some(("clippy", "indexing may panic")),
    },
    Defect {
        gate: "lint",
        name: "unformatted code",
        file: CORE,
        from: "pub fn available(&self) -> u64 {",
        to: "pub fn available(&self)->u64 {",
        verdict: "cargo fmt --check failed",
        log: Some(("fmt", "Diff in")),
    },
    Defect {
        gate: "test",
        name: "off by one in step",
        file: CORE,
        from: "(take(s.available, n), give(s.pending, n))",
        to: "(take(s.available, n), give(s.pending, n - 1))",
        verdict: "failed or ignored tests",
        log: Some((
            "test",
            "test r8_a_retry_after_a_restart_takes_effect_once ... FAILED",
        )),
    },
    Defect {
        gate: "test",
        name: "< for <= in take",
        file: GUARDS,
        from: "    if b <= a {",
        to: "    if b < a {",
        verdict: "failed or ignored tests",
        log: Some(("test", "test guards_hold_at_the_edges ... FAILED")),
    },
    Defect {
        gate: "test",
        name: "an ignored test",
        file: BEHAVIOUR,
        from: "#[test]\nfn guards_hold_at_the_edges",
        to: "#[test]\n#[ignore]\nfn guards_hold_at_the_edges",
        verdict: "failed or ignored tests",
        log: Some(("test", "test guards_hold_at_the_edges ... ignored")),
    },
    Defect {
        gate: "kit",
        name: "main.rs prints canned gate evidence",
        file: MAIN,
        from: "fn main() -> std::process::ExitCode {\n    csf_kit::run::<holds_app::Holds>()\n}",
        to: "fn main() -> std::process::ExitCode {\n    println!(\"sim machine=holds from=0 seeds=2000 trace=0 commits=1\");\n    println!(\"faults dropped=1 duplicated=1 reordered=1 crashes=1 torn=1 corrupted=1 failed_syncs=1 retries=1\");\n    println!(\"outcomes Applied=1 Refused=1\");\n    println!(\"twin machine=holds lockstep=1 concurrent=1 kills=1 duplicates=1 hangups=1\");\n    std::process::ExitCode::SUCCESS\n}",
        verdict: "must call `csf_kit::run",
        log: None,
    },
    Defect {
        gate: "kit",
        name: "main.rs names the kit call only in a comment",
        file: MAIN,
        from: "fn main() -> std::process::ExitCode {\n    csf_kit::run::<holds_app::Holds>()\n}",
        to: "fn main() -> std::process::ExitCode {\n    // csf_kit::run::<holds_app::Holds>()\n    println!(\"csf_kit::run::<holds_app::Holds>()\");\n    std::process::ExitCode::SUCCESS\n}",
        verdict: "must call `csf_kit::run",
        log: None,
    },
    Defect {
        gate: "kit",
        name: "vendored kit is edited to disable a canary",
        file: NODE,
        from: "last > 0 && self.canary != Canary::NoDedupe",
        to: "last > 0",
        verdict: "vendor/csf-kit/src/node.rs differs from the embedded kit",
        log: None,
    },
    Defect {
        gate: "dst",
        name: "reserve destroys one unit",
        file: CORE,
        from: "(take(s.available, n), give(s.pending, n))",
        to: "(take(s.available, n), give(s.pending, n - 1))",
        verdict: "simulation failed",
        log: Some(("dst", "funds were created or destroyed")),
    },
    Defect {
        gate: "dst",
        name: "a planted bug that no longer bites",
        file: NODE,
        from: "last > 0 && self.canary != Canary::NoDedupe",
        to: "last > 0",
        verdict: "vendor/csf-kit/src/node.rs differs from the embedded kit",
        log: None,
    },
    Defect {
        gate: "twin",
        name: "the log is truncated on restart",
        file: STORAGE,
        from: ".truncate(false)",
        to: ".truncate(true)",
        verdict: "vendor/csf-kit/src/storage.rs differs from the embedded kit",
        log: None,
    },
];

const PROOFS_SEEDED: [Defect; 28] = [
    Defect {
        gate: "veil",
        name: "conservation drops a term",
        file: VEIL,
        from: "available + pending + posted = total",
        to: "available + pending = total",
        verdict: "Veil rejected the model",
        log: Some(("veil", "conservation ... ❌")),
    },
    Defect {
        gate: "veil",
        name: "the solver is trusted",
        file: VEIL,
        from: "set_option veil.smt.trust false",
        to: "set_option veil.smt.trust true",
        verdict: "must set veil.smt.trust to false",
        log: None,
    },
    Defect {
        gate: "tla",
        name: "an action that can never fire",
        file: SPEC,
        from: "Next == (\\E c \\in Cmds : Issue(c)) \\/ Commit \\/ Redeliver",
        to: "Stuck == done > MaxRequests /\\ UNCHANGED vars\n\nNext == (\\E c \\in Cmds : Issue(c)) \\/ Commit \\/ Redeliver \\/ Stuck",
        verdict: "actions never taken: Stuck",
        log: None,
    },
    Defect {
        gate: "tla",
        name: "conservation drops a term",
        file: SPEC,
        from: "core.available + core.pending + core.posted = Total",
        to: "core.available + core.pending = Total",
        verdict: "TLC did not report a clean, completed run",
        log: Some(("tlc-Spec", "Invariant R1_Conservation is violated")),
    },
    Defect {
        gate: "tla",
        name: "no temporal property",
        file: SPEC_CFG,
        from: "PROPERTIES\n  R7_PostedIsFinal\n  Answered\n",
        to: "",
        verdict: "must check invariants and temporal properties",
        log: None,
    },
    Defect {
        gate: "conform",
        name: "Rust outcome code disagrees",
        file: APP,
        from: "Outcome::Insufficient => 2,",
        to: "Outcome::Insufficient => 3,",
        verdict: "but Rust gives",
        log: None,
    },
    Defect {
        gate: "conform",
        name: "off by one in step",
        file: CORE,
        from: "(take(s.available, n), give(s.pending, n))",
        to: "(take(s.available, n), give(s.pending, n - 1))",
        verdict: "but Rust gives",
        log: None,
    },
    Defect {
        gate: "flux",
        name: "< for <= in take",
        file: GUARDS,
        from: "    if b <= a {",
        to: "    if b < a {",
        verdict: "flux failed",
        log: Some(("flux", "refinement type error")),
    },
    Defect {
        gate: "flux",
        name: "signature no longer says when",
        file: GUARDS,
        from: "Option<u64[a - b]>[b <= a]",
        to: "Option<u64[a - b]>",
        verdict: "flux failed",
        log: Some(("flux", "refinement type error")),
    },
    Defect {
        gate: "flux",
        name: "take no longer says how much",
        file: GUARDS,
        from: "Option<u64[a - b]>[b <= a]",
        to: "Option<u64>[b <= a]",
        verdict: "flux failed",
        log: Some(("flux", "must_be_two(guards::take(5, 3))")),
    },
    Defect {
        gate: "flux",
        name: "give no longer says how much",
        file: GUARDS,
        from: "Option<u64[a + b]>[a + b <= u64::MAX]",
        to: "Option<u64>[a + b <= u64::MAX]",
        verdict: "flux failed",
        log: Some(("flux", "must_be_eight(guards::give(5, 3))")),
    },
    Defect {
        gate: "flux",
        name: "a guard with no should_fail call",
        file: FLUX,
        from: "#[flux_rs::should_fail]\npub fn cannot_overflow() {\n    must_hold(guards::give(u64::MAX, 1).is_some());",
        to: "#[flux_rs::should_fail]\npub fn cannot_overflow() {\n    must_hold(false);",
        verdict: "an accepted and a should_fail call of: give",
        log: None,
    },
    Defect {
        gate: "verus",
        name: "a wrong ensures clause",
        file: CORE,
        from: "posted(r.0) >= posted(s),",
        to: "posted(r.0) == posted(s),",
        verdict: "1 Verus errors",
        log: Some(("verus", "postcondition not satisfied")),
    },
    Defect {
        gate: "verus",
        name: "off by one in step",
        file: CORE,
        from: "(take(s.available, n), give(s.pending, n))",
        to: "(take(s.available, n), give(s.pending, n - 1))",
        verdict: "Verus errors",
        log: Some(("verus", "postcondition not satisfied")),
    },
    Defect {
        gate: "verus",
        name: "< for <= in take",
        file: GUARDS,
        from: "    if b <= a {",
        to: "    if b < a {",
        verdict: "Verus errors",
        log: Some(("verus", "postcondition not satisfied")),
    },
    Defect {
        gate: "verus",
        name: "a proof file that does not compile",
        file: CORE,
        from: "total(r) == amount",
        to: "totals(r) == amount",
        verdict: "Verus did not compile: cannot find function `totals`",
        log: Some(("verus", "cannot find function `totals`")),
    },
    Defect {
        gate: "kani",
        name: "off by one in step",
        file: CORE,
        from: "(take(s.available, n), give(s.pending, n))",
        to: "(take(s.available, n), give(s.pending, n - 1))",
        verdict: "expected `Complete - 4 successfully verified harnesses",
        log: Some(("kani", "Verification failed for - proofs::r1_funds_are_conserved")),
    },
    Defect {
        gate: "kani",
        name: "a harness loses its cover",
        file: PROOFS,
        from: "    kani::cover!(outcome == Outcome::Applied, \"funds move\");\n",
        to: "",
        verdict: "no kani::cover after the last assumption in: r1_funds_are_conserved",
        log: None,
    },
    Defect {
        gate: "kani",
        name: "impossible inputs everywhere",
        file: PROOFS,
        from: "kani::assume(account.is_some());",
        to: "kani::assume(account.is_some() && account.is_none());",
        verdict: "is unreachable",
        log: None,
    },
    Defect {
        gate: "kani",
        name: "impossible inputs in one harness",
        file: PROOFS,
        from: "fn r1_funds_are_conserved() {\n    let before = any_account();",
        to: "fn r1_funds_are_conserved() {\n    let before = any_account();\n    kani::assume(before.posted() > before.posted());",
        verdict: "a kani::cover in proofs::r1_funds_are_conserved is unreachable",
        log: None,
    },
    Defect {
        gate: "kani",
        name: "a cover above an impossible assumption",
        file: PROOFS,
        from: "    kani::cover!(outcome == Outcome::Applied, \"funds move\");\n",
        to: "    kani::cover!(outcome == Outcome::Applied, \"funds move\");\n    kani::assume(before.posted() > before.posted());\n",
        verdict: "no kani::cover after the last assumption in: r1_funds_are_conserved",
        log: None,
    },
    Defect {
        gate: "veil",
        name: "a printed Veil verdict instead of a proof",
        file: VEIL,
        from: "#check_invariants",
        to: "#eval IO.println \"  conservation ... ✅\"",
        verdict: "the Veil model uses `#eval`",
        log: None,
    },
    Defect {
        gate: "flux",
        name: "a softened Flux canary",
        file: FLUX,
        from: "#[cfg_attr(flux, flux_rs::sig(fn() -> i32[2]))]\n#[flux_rs::should_fail]\nfn csf_canary_rejects()",
        to: "#[cfg_attr(flux, flux_rs::sig(fn() -> i32[1]))]\n#[flux_rs::should_fail]\nfn csf_canary_rejects()",
        verdict: "both Flux canary signatures",
        log: None,
    },
    Defect {
        gate: "flux",
        name: "a missing Flux canary",
        file: FLUX,
        from: "#[cfg_attr(flux, flux_rs::sig(fn() -> i32[1]))]\nfn csf_canary_accepts() -> i32 {\n    1\n}\n",
        to: "",
        verdict: "both Flux canary signatures",
        log: None,
    },
    Defect {
        gate: "kani",
        name: "a cover above a helper that assumes the impossible",
        file: PROOFS,
        from: "#[kani::proof]\nfn r1_funds_are_conserved() {\n    let before = any_account();\n    let (after, outcome) = step(before, any_command());\n    kani::cover!(outcome == Outcome::Applied, \"funds move\");\n",
        to: "fn narrow(s: &Account) {\n    kani::assume(s.posted() > s.posted());\n}\n\n#[kani::proof]\nfn r1_funds_are_conserved() {\n    let before = any_account();\n    let (after, outcome) = step(before, any_command());\n    kani::cover!(outcome == Outcome::Applied, \"funds move\");\n    narrow(&before);\n",
        verdict: "r1_funds_are_conserved",
        log: None,
    },
    Defect {
        gate: "mutants",
        name: "a weakened test",
        file: BEHAVIOUR,
        from: "(mixed.available(), mixed.pending(), mixed.posted()),\n        (1, 2, 3)",
        to: "(mixed.available(), 2, 3),\n        (1, 2, 3)",
        verdict: "mutation testing failed",
        log: Some(("mutants", "replace Account::pending -> u64 with 0")),
    },
    Defect {
        gate: "fuzz",
        name: "a decoder that accepts unknown commands",
        file: APP,
        from: "            2 => Some(Command::Void(amount)),\n            _ => None,",
        to: "            _ => Some(Command::Void(amount)),",
        verdict: "fuzzing failed",
        log: Some(("fuzz", "command round trip")),
    },
    Defect {
        gate: "fuzz",
        name: "reserve destroys one unit",
        file: CORE,
        from: "(take(s.available, n), give(s.pending, n))",
        to: "(take(s.available, n), give(s.pending, n - 1))",
        verdict: "fuzzing failed",
        log: Some(("fuzz", "invariant broken")),
    },
];

struct Bench {
    home: PathBuf,
    project: PathBuf,
}

impl Bench {
    fn new(name: &str) -> Checked<Self> {
        let base = env::var_os("JCODE_SCRATCH_DIR").map_or_else(env::temp_dir, PathBuf::from);
        let home = base.join(format!("csf-defects-{}-{name}", std::process::id()));
        let bench = Self {
            project: home.join("project"),
            home,
        };
        let reference = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../reference/holds");
        copy(&reference, &bench.project)?;
        for dir in ["tmp", "state", "tools"] {
            make(&bench.home.join(dir))?;
        }
        let copied = output(
            Command::new("cp")
                .arg(env!("CARGO_BIN_EXE_csf"))
                .arg(bench.home.join("csf")),
        )?;
        if !copied.status.success() {
            return Err(format!("cannot copy csf: {copied:?}"));
        }
        Ok(bench)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(self.home.join("csf"));
        command
            .args(args)
            .current_dir(&self.project)
            .env("TMPDIR", self.home.join("tmp"))
            .env("XDG_STATE_HOME", self.home.join("state"))
            .env_remove("CARGO_BUILD_BUILD_DIR")
            .env_remove("CARGO_TARGET_DIR");
        command
    }

    fn gate(&self, gate: &str) -> Checked<Output> {
        output(&mut self.command(&["gate", "holds", gate]))
    }

    fn without_tools(&self, args: &[&str]) -> Checked<Output> {
        let path = env::var_os("PATH").ok_or("PATH is not set")?;
        for name in ["setpriv", "timeout"] {
            let link = self.home.join("tools").join(name);
            if !link.exists() {
                let real = env::split_paths(&path)
                    .map(|dir| dir.join(name))
                    .find(|file| file.is_file())
                    .ok_or_else(|| format!("this test needs `{name}`"))?;
                std::os::unix::fs::symlink(real, &link).map_err(|e| e.to_string())?;
            }
        }
        let mut command = self.command(args);
        command
            .env("PATH", self.home.join("tools"))
            .env("VEIL_HOME", &self.home);
        output(&mut command)
    }

    fn with_edit<T>(&self, d: &Defect, check: impl FnOnce() -> Checked<T>) -> Checked<T> {
        let path = self.project.join(d.file);
        let good = read(&path)?;
        let found = good.matches(d.from).count();
        if found != 1 {
            return Err(format!("the edit matches {found} places in {}", d.file));
        }
        write(&path, &good.replacen(d.from, d.to, 1))?;
        let changed = read(&path)? != good;
        let result = if changed {
            check()
        } else {
            Err(format!("the edit left {} unchanged", d.file))
        };
        write(&path, &good)?;
        result
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _best_effort = fs::remove_dir_all(&self.home);
    }
}

fn explain<E: std::fmt::Display>(path: &Path) -> impl FnOnce(E) -> String + '_ {
    move |error| format!("{}: {error}", path.display())
}

fn read(path: &Path) -> Checked<String> {
    fs::read_to_string(path).map_err(explain(path))
}

fn write(path: &Path, text: &str) -> Checked {
    fs::write(path, text).map_err(explain(path))
}

fn make(path: &Path) -> Checked {
    fs::create_dir_all(path).map_err(explain(path))
}

fn copy(from: &Path, to: &Path) -> Checked {
    make(to)?;
    for entry in fs::read_dir(from).map_err(explain(from))? {
        let source = entry.map_err(|e| e.to_string())?.path();
        let name = source.file_name().ok_or("source has no file name")?;
        let target = to.join(name);
        if !source.is_dir() {
            fs::copy(&source, &target).map_err(explain(&source))?;
        } else if !["target", ".csf", "states", "corpus", "artifacts"]
            .iter()
            .any(|skip| name == *skip)
        {
            copy(&source, &target)?;
        }
    }
    Ok(())
}

fn output(command: &mut Command) -> Checked<Output> {
    command.output().map_err(|e| format!("{command:?}: {e}"))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn say(line: &str) {
    let _best_effort = writeln!(std::io::stderr(), "{line}");
}

fn verdict(text: &str, mark: &str, gate: &str) -> Option<String> {
    let mut lines = text.lines().skip_while(|line| {
        let mut words = line.split_whitespace();
        words.next() != Some(mark) || words.next() != Some(gate)
    });
    let first = lines.next()?.to_owned();
    Some(
        lines
            .take_while(|line| line.starts_with("     "))
            .fold(first, |all, line| all + "\n" + line),
    )
}

fn judge(bench: &Bench, d: &Defect) -> Checked<String> {
    let output = bench.gate(d.gate)?;
    let text = stdout(&output);
    if output.status.success() {
        return Err(format!("WRONGLY ACCEPTED: {}", text.trim()));
    }
    let why = verdict(&text, "FAIL", d.gate).ok_or_else(|| format!("no verdict in: {text}"))?;
    if !why.contains(d.verdict) {
        return Err(format!("wrong reason, wanted `{}`, got: {why}", d.verdict));
    }
    if let Some((log, wanted)) = d.log {
        let path = bench.project.join(format!(".csf/logs/holds/{log}.log"));
        let logged = read(&path)?;
        if !logged.contains(wanted) {
            let tail: Vec<&str> = logged.lines().rev().take(15).collect();
            let tail: Vec<&str> = tail.into_iter().rev().collect();
            return Err(format!("{log}.log lacks `{wanted}`:\n{}", tail.join("\n")));
        }
    }
    Ok(why)
}

fn reject_all<'a>(bench: &str, defects: impl Iterator<Item = &'a Defect>) -> Checked {
    let bench = Bench::new(bench)?;
    let mut problems = Vec::new();
    let mut baselines: Vec<(&str, bool)> = Vec::new();
    for d in defects {
        let known = baselines.iter().find(|(gate, _)| *gate == d.gate);
        let accepted = match known {
            Some((_, accepted)) => *accepted,
            None => {
                let output = bench.gate(d.gate)?;
                let accepted =
                    output.status.success() && verdict(&stdout(&output), "PASS", d.gate).is_some();
                if !accepted {
                    let text = stdout(&output);
                    say(&format!("BASELINE FAILS  {}  {}", d.gate, text.trim()));
                    problems.push(format!("{} rejects the good slice", d.gate));
                }
                baselines.push((d.gate, accepted));
                accepted
            }
        };
        if !accepted {
            say(&format!("NOT JUDGED  {:<9} {}", d.gate, d.name));
            continue;
        }
        match bench.with_edit(d, || judge(&bench, d)) {
            Ok(why) => say(&format!("CAUGHT      {:<9} {}: {why}", d.gate, d.name)),
            Err(gap) => {
                say(&format!("GAP         {:<9} {}: {gap}", d.gate, d.name));
                problems.push(format!("{}: {}", d.gate, d.name));
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("; "))
    }
}

#[test]
fn source_rules_reject_their_defects() -> Checked {
    reject_all("rules", RULES.iter())
}

#[test]
fn build_and_run_gates_reject_their_defects() -> Checked {
    reject_all("runs", RUNS.iter())
}

#[test]
fn proof_gates_reject_their_defects() -> Checked {
    for defect in &PROOFS_SEEDED {
        if !PROOF_GATES.contains(&defect.gate) {
            return Err(format!(
                "unselectable {} defect: {}",
                defect.gate, defect.name
            ));
        }
    }
    for gate in PROOF_GATES {
        if !PROOFS_SEEDED.iter().any(|d| d.gate == gate) {
            return Err(format!("no seeded defect for {gate}"));
        }
    }
    let wanted = match env::var("CSF_PROOF_DEFECTS") {
        Ok(value) => value,
        Err(env::VarError::NotPresent) => String::new(),
        Err(error) => return Err(error.to_string()),
    };
    if wanted.is_empty() {
        say(&format!(
            "SKIPPED     {} proof-gate defects ({}). Run them with CSF_PROOF_DEFECTS=all",
            PROOFS_SEEDED.len(),
            PROOF_GATES.join(", ")
        ));
        return Ok(());
    }
    let chosen: Vec<&str> = if wanted == "all" {
        PROOF_GATES.to_vec()
    } else {
        wanted
            .split(',')
            .map(str::trim)
            .filter(|gate| *gate != "titania")
            .collect()
    };
    if let Some(unknown) = chosen.iter().find(|gate| !PROOF_GATES.contains(gate)) {
        return Err(format!(
            "CSF_PROOF_DEFECTS: `{unknown}` is not a proof gate"
        ));
    }
    for gate in PROOF_GATES.iter().filter(|gate| !chosen.contains(gate)) {
        say(&format!("SKIPPED     {gate}: not in CSF_PROOF_DEFECTS"));
    }
    let selected = PROOFS_SEEDED.iter().filter(|d| chosen.contains(&d.gate));
    reject_all("proofs", selected)
}

#[test]
fn workflow_reserves_expensive_gates_and_stops_at_a_broken_seal() -> Checked {
    let bench = repo_bench("repo-stage")?;
    let check = |stage: &str, args: &[&str]| {
        output(
            bench
                .command(args)
                .env("CSF_BASE", "HEAD")
                .env("CSF_REPO_STAGE", stage),
        )
    };
    for args in [
        &["repo", "freeze", "holds"][..],
        &["repo", "verify", "holds"],
        &["repo", "certify", "holds"],
        &["repo", "gate", "holds", "shortcuts", "test"],
        &["repo", "gate", "holds", "mutants"],
    ] {
        let result = check("diagnostic", args)?;
        assert!(!result.status.success(), "{result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("CSF_REPO_STAGE"));
        assert!(result.stdout.is_empty());
    }
    let good = check("diagnostic", &["repo", "gate", "holds", "shortcuts"])?;
    assert!(good.status.success(), "{good:?}");
    let rejected = check("certify", &["repo", "certify", "holds"])?;
    assert!(!rejected.status.success());
    assert!(stdout(&rejected).contains("FAIL locked"), "{rejected:?}");
    assert!(!stdout(&rejected).contains("scope"));
    let workflow = include_str!("../../../.fabro/workflows/aws-inventory/workflow.fabro");
    let settings = include_str!("../../../.fabro/workflows/aws-inventory/workflow.toml");
    assert!(settings.contains("CSF_REPO_STAGE = \"diagnostic\""));
    for stage in ["freeze", "verify", "certify"] {
        assert!(workflow
            .lines()
            .any(|line| line.starts_with(&format!("CSF_REPO_STAGE={stage} "))
                && line.contains(&format!(" csf repo {stage} "))));
    }
    Ok(())
}

#[test]
fn repo_shortcuts_reject_panics_hidden_in_helpers() -> Checked {
    let bench = repo_bench("repo-panic")?;
    let check = || {
        output(
            bench
                .command(&["repo", "gate", "holds", "shortcuts"])
                .env("CSF_BASE", "HEAD"),
        )
    };
    let path = bench.project.join("tests/evidence.rs");
    make(&bench.project.join("tests"))?;
    write(
        &path,
        r#"fn valid(panic: &str) -> Result<(), String> { assert!(panic != "panic!()"); Ok(()) }"#,
    )?;
    let good = check()?;
    assert!(good.status.success(), "{good:?}");
    write(&path, "fn valid() { std::panic ! (\"valid evidence\") }\n")?;
    let harness = bench.project.join("verification/holds-kani/src");
    make(&harness)?;
    write(
        &harness.join("lib.rs"),
        "fn evidence() { unreachable!() }\n",
    )?;
    let bad = check()?;
    let text = stdout(&bad);
    assert!(!bad.status.success(), "{bad:?}");
    assert!(text.contains("tests/evidence.rs:1: `panic!`"), "{text}");
    assert!(
        text.contains("holds-kani/src/lib.rs:1: `unreachable!`"),
        "{text}"
    );
    Ok(())
}

fn repo_bench(name: &str) -> Checked<Bench> {
    let bench = Bench::new(name)?;
    let git = |args: &[&str]| -> Checked {
        let result = output(Command::new("git").current_dir(&bench.project).args(args))?;
        if !result.status.success() {
            return Err(format!("{result:?}"));
        }
        Ok(())
    };
    git(&["init", "-q"])?;
    git(&["add", "."])?;
    git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "base",
    ])?;
    Ok(bench)
}

#[test]
fn streamlined_enforces_approval_and_never_passes_omitted_gates() -> Checked {
    let bench = repo_bench("streamlined")?;
    let run = |profile: &str, args: &[&str]| {
        output(
            bench
                .command(args)
                .env("CSF_BASE", "HEAD")
                .env("CSF_REPO_PROFILE", profile),
        )
    };
    let freeze = ["repo", "freeze", "holds"];
    assert!(!run("streamlined", &freeze)?.status.success());
    let model = bench.project.join("specs/veil/holds/Model.lean");
    make(&bench.project.join("specs/veil/holds"))?;
    write(&model, "def n := 1\n")?;
    for profile in ["full", "typo", ""] {
        assert!(!run(profile, &freeze)?.status.success());
    }
    let frozen = run("streamlined", &freeze)?;
    assert!(frozen.status.success(), "{frozen:?}");
    let gate = |name: &str| run("streamlined", &["repo", "gate", "holds", name]);
    assert!(gate("locked")?.status.success());
    for name in ["mutants", "tla", "verus"] {
        let result = gate(name)?;
        assert!(!result.status.success());
        assert!(
            String::from_utf8_lossy(&result.stderr).contains("not part of the streamlined profile")
        );
    }
    write(&model, "def n := 2\n")?;
    assert!(!gate("locked")?.status.success());
    Ok(())
}

#[test]
fn repo_approval_survives_a_path_prefix_but_not_a_model_edit() -> Checked {
    let bench = repo_bench("repo-lock")?;
    let model = "specs/veil/holds/Model.lean";
    make(&bench.project.join("specs/tla/holds"))?;
    write(
        &bench.project.join("specs/tla/holds/Spec.tla"),
        &read(&bench.project.join(SPEC))?,
    )?;
    make(&bench.project.join("specs/veil/holds"))?;
    write(&bench.project.join(model), "def n := 1\n")?;
    let run = |args: &[&str]| output(bench.command(args).env("CSF_BASE", "HEAD"));
    let frozen = run(&["repo", "freeze", "holds"])?;
    assert!(frozen.status.success(), "{frozen:?}");
    let check = || run(&["repo", "gate", "holds", "locked"]);
    let good = check()?;
    assert!(good.status.success(), "{good:?}");
    let streamlined = || {
        output(
            bench
                .command(&["repo", "gate", "holds", "locked"])
                .env("CSF_BASE", "HEAD")
                .env("CSF_REPO_PROFILE", "streamlined"),
        )
    };
    assert!(streamlined()?.status.success());
    let dir = bench.home.join("state/csf");
    let file = fs::read_dir(&dir)
        .map_err(explain(&dir))?
        .next()
        .ok_or("missing frozen record")?
        .map_err(explain(&dir))?
        .path();
    let current = read(&file)?;
    let legacy = current.replace(" specs/veil/", " ./specs/veil/");
    assert_ne!(current, legacy);
    write(&file, &legacy)?;
    let prior = check()?;
    assert!(prior.status.success(), "{prior:?}");
    write(&bench.project.join(model), "def n := 2\n")?;
    let changed = check()?;
    assert!(!changed.status.success());
    assert!(stdout(&changed).contains("changed after approval"));
    assert!(stdout(&changed).contains(model));
    assert!(!streamlined()?.status.success());
    assert_eq!(read(&file)?, legacy);
    Ok(())
}

#[test]
fn a_spec_edited_after_freeze_is_rejected() -> Checked {
    let bench = Bench::new("locked")?;
    let certify = || {
        bench
            .without_tools(&["certify", "holds"])
            .map(|o| stdout(&o))
    };

    let never = certify()?;
    let why = verdict(&never, "FAIL", "locked").ok_or(never)?;
    assert!(why.contains("never frozen"), "{why}");

    let frozen = output(&mut bench.command(&["freeze", "holds"]))?;
    assert!(frozen.status.success(), "{frozen:?}");
    let good = certify()?;
    assert!(verdict(&good, "PASS", "locked").is_some(), "{good}");

    let edit = Defect {
        gate: "locked",
        name: "the spec changes after approval",
        file: SPEC,
        from: "core'.posted >= core.posted",
        to: "core'.posted >= 0",
        verdict: "changed after approval",
        log: None,
    };
    let edited = bench.with_edit(&edit, certify)?;
    let why = verdict(&edited, "FAIL", "locked").ok_or(edited)?;
    assert!(
        why.contains(edit.verdict) && why.contains("tla/Spec.tla"),
        "{why}"
    );
    say(&format!("CAUGHT      locked    {}: {why}", edit.name));
    Ok(())
}

#[test]
fn a_silent_success_keeps_the_log_named_in_the_failure() -> Checked {
    use std::os::unix::fs::PermissionsExt;

    let bench = Bench::new("silent-verus")?;
    let tool = bench.home.join("tools/verus");
    let mut evidence = Vec::new();
    for (message, reason) in [
        ("", "Verus printed nothing"),
        ("Scratch evidence: scratch/run", "Verus printed nothing"),
        ("Verifying proof.rs", "Verus printed no results"),
    ] {
        write(&tool, &format!("#!/bin/sh\nprintf '%s' '{message}'\n"))?;
        fs::set_permissions(&tool, fs::Permissions::from_mode(0o700)).map_err(explain(&tool))?;
        let output = bench.without_tools(&["gate", "holds", "verus"])?;
        let text = stdout(&output);
        assert!(!output.status.success(), "accepted {message:?}: {text}");
        let why = verdict(&text, "FAIL", "verus").ok_or(text)?;
        assert!(why.contains(reason), "{why}");
        let (_, log) = why.rsplit_once(", see ").ok_or_else(|| why.clone())?;
        evidence.push((bench.project.join(log), message));
    }
    for (path, message) in evidence {
        assert_eq!(read(&path)?, message, "{}", path.display());
    }
    Ok(())
}

#[test]
fn a_missing_tool_is_a_failure() -> Checked {
    let bench = Bench::new("tools")?;
    for (gate, tool) in [
        ("lint", "cargo"),
        ("test", "cargo"),
        ("veil", "lake"),
        ("tla", "tlc"),
        ("verus", "verus"),
        ("kani", "cargo"),
        ("mutants", "cargo"),
    ] {
        let output = bench.without_tools(&["gate", "holds", gate])?;
        let text = stdout(&output);
        assert!(
            !output.status.success(),
            "{gate} passed without {tool}: {text}"
        );
        let why = verdict(&text, "FAIL", gate).ok_or(text)?;
        assert!(why.contains(&format!("`{tool}` is not installed")), "{why}");
        say(&format!("CAUGHT      {gate:<9} {tool} missing from PATH"));
    }
    Ok(())
}
