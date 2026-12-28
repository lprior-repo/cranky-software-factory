use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

pub(super) fn upstream() -> io::Result<&'static str> {
    include_str!("../../../../csf/sources.tsv")
        .lines()
        .find_map(|row| row.strip_prefix("titania\t"))
        .and_then(|fields| fields.split('\t').nth(1))
        .filter(|v| v.len() == 40 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| io::Error::other("Missing Titania source pin"))
}

const REQUIRED: [&str; 29] = [
    "fetch-locked",
    "fmt",
    "comment-free",
    "lint-src",
    "clippy-all",
    "check",
    "test",
    "build",
    "audit",
    "deny",
    "vet",
    "geiger",
    "verus",
    "setup-hermetic",
    "titania-fmt",
    "titania-compile",
    "titania-clippy",
    "titania-ast-grep",
    "titania-dylint",
    "titania-panic-scan",
    "titania-policy-scan",
    "titania-test",
    "titania-deny",
    "titania-build",
    "gate-edit",
    "gate-prepush",
    "gate-release",
    "ci",
    "pre-push",
];

fn validate(report: &Value, verdicts: &[Value]) -> io::Result<()> {
    if report.get("status").and_then(Value::as_str) != Some("completed") {
        return Err(io::Error::other("Moon CI did not complete"));
    }
    let mut missing: BTreeSet<_> = REQUIRED
        .iter()
        .map(|name| format!("titania:{name}"))
        .collect();
    let actions = report
        .get("actions")
        .and_then(Value::as_array)
        .ok_or_else(|| io::Error::other("Missing Moon actions"))?;
    for action in actions {
        if action.pointer("/node/action").and_then(Value::as_str) != Some("run-task") {
            continue;
        }
        let target = action
            .pointer("/node/params/target")
            .and_then(Value::as_str)
            .ok_or_else(|| io::Error::other("Missing Moon target"))?;
        if action.get("status").and_then(Value::as_str) != Some("passed")
            || ["allowFailure", "expectFailure"]
                .iter()
                .any(|key| action.get(*key).and_then(Value::as_bool) != Some(false))
        {
            return Err(io::Error::other(format!(
                "No unconditional fresh pass for {target}"
            )));
        }
        missing.remove(target);
    }
    if !missing.is_empty() {
        return Err(io::Error::other(format!("Missing Moon tasks: {missing:?}")));
    }
    if verdicts.len() != 2 {
        return Err(io::Error::other(
            "Expected fresh CI and release proof verdicts",
        ));
    }
    for verdict in verdicts {
        if verdict.get("verdict").and_then(Value::as_str) != Some("pass")
            || !matches!(verdict.get("verified").and_then(Value::as_u64), Some(1..))
            || !verdict
                .get("inputs_sha256")
                .and_then(Value::as_str)
                .is_some_and(|hash| {
                    hash.len() == 64 && hash.bytes().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f'))
                })
        {
            return Err(io::Error::other("Incomplete production proof"));
        }
    }
    Ok(())
}

fn output(cmd: &mut Command) -> io::Result<String> {
    let result = cmd.output()?;
    if !result.status.success() {
        return Err(io::Error::other(format!(
            "{cmd:?} failed: {}",
            String::from_utf8_lossy(&result.stderr)
        )));
    }
    Ok(String::from_utf8(result.stdout)
        .map_err(io::Error::other)?
        .trim()
        .to_owned())
}

fn require_tree(tree: &str) -> io::Result<()> {
    if output(Command::new("git").args(["rev-parse", "HEAD^{tree}"]))? != tree
        || !output(Command::new("git").args(["status", "--porcelain"]))?.is_empty()
    {
        return Err(io::Error::other("Not the requested clean Titania tree"));
    }
    if !Path::new("crates/titania-check/Cargo.toml").is_file() {
        return Err(io::Error::other("Not the Titania workspace"));
    }
    Ok(())
}

fn attempts() -> io::Result<BTreeSet<PathBuf>> {
    let mut paths = BTreeSet::new();
    let entries = match fs::read_dir(".titania/out/production-proof") {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(paths),
        Err(e) => return Err(e),
    };
    for entry in entries {
        let entry = entry?;
        if entry
            .file_name()
            .as_encoded_bytes()
            .starts_with(b"attempt-")
        {
            paths.insert(entry.path());
        }
    }
    Ok(paths)
}

fn proof(attempt: &Path) -> io::Result<Value> {
    let verdict: Value = serde_json::from_slice(&fs::read(attempt.join("verdict.json"))?)?;
    let digest =
        output(Command::new("sha256sum").stdin(fs::File::open(attempt.join("inputs.json"))?))?;
    let hash = digest
        .split_whitespace()
        .next()
        .ok_or_else(|| io::Error::other("Missing sha256sum output"))?;
    if verdict.get("inputs_sha256").and_then(Value::as_str) != Some(hash) {
        return Err(io::Error::other(format!(
            "Proof inputs changed: {}",
            attempt.display()
        )));
    }
    Ok(verdict)
}

fn passed_tests(log: &str) -> io::Result<u64> {
    let mut passed = 0_u64;
    for line in log.lines() {
        if let Some((count, _)) = line
            .strip_prefix("test result: ok. ")
            .and_then(|rest| rest.split_once(" passed; 0 failed;"))
        {
            if !count.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            passed = passed
                .checked_add(count.parse().map_err(io::Error::other)?)
                .ok_or_else(|| io::Error::other("Test count overflow"))?;
        }
    }
    if passed == 0 {
        return Err(io::Error::other("No successful workspace tests recorded"));
    }
    Ok(passed)
}

fn verify(tree: &str, root: &Path, scratch: &Path) -> io::Result<Value> {
    require_tree(tree)?;
    let base = upstream()?;
    output(Command::new("git").args(["merge-base", "--is-ancestor", base, "HEAD"]))?;
    if output(Command::new("git").args(["rev-parse", "refs/remotes/origin/main"]))? != base {
        return Err(io::Error::other(
            "Titania worker base differs from the pinned upstream",
        ));
    }
    let original = output(Command::new("git").args(["rev-parse", &format!("{base}^{{tree}}")]))?;
    if tree != original {
        super::integrity::check(base, tree, Path::new(".titania/out/factory-policy"))
            .map_err(io::Error::other)?;
    }
    let verus = root.join("verus");
    if !root.is_absolute()
        || !verus.is_file()
        || !Command::new("test")
            .arg("-x")
            .arg(verus)
            .status()?
            .success()
    {
        return Err(io::Error::other(
            "Provide an absolute path to the pinned Verus distribution",
        ));
    }
    let moon = || {
        let mut cmd = Command::new("moon-agent");
        cmd.env("TITANIA_VERUS_ROOT", root)
            .env("TMPDIR", scratch)
            .env_remove("TITANIA_APPROVE")
            .env_remove("TITANIA_BASE");
        cmd
    };
    if !moon()
        .args(["run", "titania:setup-hermetic", "--force"])
        .status()?
        .success()
    {
        return Err(io::Error::other("Titania hermetic setup failed"));
    }
    let homes = std::env::current_dir()?.join(".titania/hermetic");
    let previous = attempts()?;
    let started = SystemTime::now();
    if !moon()
        .env("CARGO_HOME", homes.join("cargo-home"))
        .env("RUSTUP_HOME", homes.join("rustup-home"))
        .args([
            "ci",
            "--force",
            "--base",
            "HEAD",
            "--summary",
            "detailed",
            "--output-style",
            "buffer-only-failure",
        ])
        .status()?
        .success()
    {
        return Err(io::Error::other("Moon CI failed"));
    }
    require_tree(tree)?;
    let report = Path::new(".moon/cache/ciReport.json");
    let tests = Path::new(".moon/cache/states/titania/test/stdout.log");
    for path in [report, tests] {
        if path.metadata()?.modified()? < started {
            return Err(io::Error::other("Stale CI evidence"));
        }
    }
    let verdicts = attempts()?
        .difference(&previous)
        .map(|path| proof(path))
        .collect::<io::Result<Vec<_>>>()?;
    validate(&serde_json::from_slice(&fs::read(report)?)?, &verdicts)?;
    let passed = passed_tests(&fs::read_to_string(tests)?)?;
    Ok(
        json!({"base":base,"tree":tree,"required_tasks":REQUIRED.len(),"passed":passed,"proofs":verdicts}),
    )
}

pub(super) fn run(args: &[String]) -> Result<(), String> {
    let [tree, root] = args else {
        return Err("usage: csf-contract titania TREE VERUS_ROOT".into());
    };
    let scratch = output(Command::new("mktemp").args(["-d", "/var/tmp/titania-ci.XXXXXXXX"]))
        .map_err(|e| e.to_string())?;
    if !scratch
        .strip_prefix("/var/tmp/titania-ci.")
        .is_some_and(|suffix| {
            suffix.len() == 8 && suffix.bytes().all(|b| b.is_ascii_alphanumeric())
        })
    {
        return Err("Invalid scratch path".into());
    }
    let result = verify(tree, Path::new(root), Path::new(&scratch));
    let cleanup = fs::remove_dir_all(scratch);
    let receipt = result.map_err(|e| e.to_string())?;
    cleanup.map_err(|e| e.to_string())?;
    println!("{receipt}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(name: &str) -> Value {
        json!({"node":{"action":"run-task","params":{"target":format!("titania:{name}")}},"status":"passed","allowFailure":false,"expectFailure":false})
    }

    fn report(status: &str, release: Option<Value>) -> Value {
        let mut actions: Vec<_> = REQUIRED
            .into_iter()
            .filter(|name| *name != "gate-release")
            .map(task)
            .collect();
        actions.extend(release);
        actions.push(json!({"node":{"action":"sync-project"},"status":"passed"}));
        json!({"status":status,"actions":actions})
    }

    fn complete() -> Value {
        report("completed", Some(task("gate-release")))
    }

    fn verdict() -> Value {
        json!({"verdict":"pass","verified":1,"inputs_sha256":"ab".repeat(32)})
    }

    #[test]
    fn complete_run_with_non_task_action() -> io::Result<()> {
        assert_eq!(REQUIRED.into_iter().collect::<BTreeSet<_>>().len(), 29);
        assert!(REQUIRED.contains(&"gate-release"));
        validate(&complete(), &[verdict(), verdict()])
    }

    #[test]
    fn missing_release_or_failed_run() {
        for run in [
            report("completed", None),
            report("failed", Some(task("gate-release"))),
        ] {
            assert!(validate(&run, &[verdict(), verdict()]).is_err());
        }
    }

    #[test]
    fn release_must_pass_without_failure_exceptions() -> io::Result<()> {
        for (field, value) in [
            ("status", json!("cached")),
            ("status", json!("skipped")),
            ("status", json!("failed")),
            ("allowFailure", json!(true)),
            ("expectFailure", json!(true)),
            ("allowFailure", json!(null)),
        ] {
            let mut release = task("gate-release");
            *release
                .get_mut(field)
                .ok_or_else(|| io::Error::other(field))? = value;
            assert!(
                validate(&report("completed", Some(release)), &[verdict(), verdict()]).is_err()
            );
        }
        Ok(())
    }

    #[test]
    fn exactly_two_proofs_required() {
        for n in [0, 1, 3] {
            assert!(validate(&complete(), &vec![verdict(); n]).is_err());
        }
    }

    #[test]
    fn both_proofs_must_pass_and_verify_something() -> io::Result<()> {
        for (field, value) in [
            ("verdict", json!("deny")),
            ("verified", json!(0)),
            ("verified", json!(true)),
            ("verified", json!(1.0)),
            ("inputs_sha256", json!("A".repeat(64))),
            ("inputs_sha256", json!("a".repeat(63))),
        ] {
            let mut bad = verdict();
            *bad.get_mut(field).ok_or_else(|| io::Error::other(field))? = value;
            assert!(validate(&complete(), &[bad.clone(), verdict()]).is_err());
            assert!(validate(&complete(), &[verdict(), bad]).is_err());
        }
        Ok(())
    }

    #[test]
    fn counts_only_successful_workspace_tests() -> io::Result<()> {
        let log = "test result: ok. 2 passed; 0 failed;\ntest result: ok. 7 passed; 0 failed;";
        assert_eq!(passed_tests(log)?, 9);
        for invalid in [
            "",
            "test result: ok. 0 passed; 0 failed;",
            "test result: ok. 1 passed; 1 failed;",
        ] {
            assert!(passed_tests(invalid).is_err());
        }
        Ok(())
    }
}
