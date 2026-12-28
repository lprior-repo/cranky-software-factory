use serde_json::{json, Value};
use std::env;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

const LEGACY: &str = "BYPASS_CARGO_LINTS_WEAKENING";

fn hex(text: &str) -> bool {
    text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn field<'a>(value: &'a Value, name: &str) -> Option<&'a str> {
    value.get(name)?.as_str().filter(|s| !s.trim().is_empty())
}

fn findings(report: &Value, code: Option<i32>) -> io::Result<Vec<Value>> {
    let invalid = || io::Error::other(format!("invalid policy receipt for exit {code:?}"));
    if field(report, "lane") != Some("PolicyScan") {
        return Err(invalid());
    }
    let outcome = report
        .get("outcome")
        .and_then(Value::as_object)
        .filter(|obj| obj.len() == 1)
        .ok_or_else(invalid)?;
    if let Some(evidence) = outcome.get("Clean").and_then(|v| v.get("evidence")) {
        if code == Some(0)
            && evidence.get("exit_status") == Some(&json!({"Exited":{"code":0}}))
            && evidence.pointer("/command/argv")
                == Some(&json!(["titania-check", "run-lane", "policy-scan"]))
            && field(evidence, "parsed_result_digest").is_some_and(|d| d.len() == 64 && hex(d))
        {
            return Ok(Vec::new());
        }
        return Err(invalid());
    }
    let items = outcome
        .get("Findings")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    if code != Some(1)
        || items.is_empty()
        || items.iter().any(|v| {
            field(v, "lane") != Some("PolicyScan")
                || field(v, "effect") != Some("Reject")
                || field(v, "rule_id").is_none()
                || field(v, "message").is_none()
        })
    {
        return Err(invalid());
    }
    Ok(items.clone())
}

fn regressions<'a>(before: &[Value], after: &'a [Value]) -> Vec<&'a Value> {
    let mut debt: Vec<_> = before
        .iter()
        .filter(|v| field(v, "rule_id") == Some(LEGACY))
        .collect();
    after
        .iter()
        .filter(|item| {
            if let Some(pos) = debt.iter().position(|old| old == item) {
                debt.swap_remove(pos);
                false
            } else {
                true
            }
        })
        .collect()
}

fn checked(output: Output, what: &str) -> io::Result<String> {
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "{what}: {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(String::from_utf8(output.stdout)
        .map_err(io::Error::other)?
        .trim()
        .to_owned())
}

fn git(root: &Path, args: &[&str]) -> io::Result<String> {
    let mut command = Command::new("git");
    for (key, _) in env::vars_os().filter(|(k, _)| k.as_encoded_bytes().starts_with(b"GIT_")) {
        command.env_remove(key);
    }
    let output = command
        .current_dir(root)
        .args(["--no-replace-objects", "-c", "core.hooksPath=/dev/null"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .args(args)
        .output()?;
    checked(output, "git")
}

fn checkout(root: &Path, tree: &str) -> io::Result<()> {
    git(root, &["init", "-q", "--template="])?;
    let objects = git(
        Path::new("."),
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "objects",
        ],
    )?;
    fs::write(
        root.join(".git/objects/info/alternates"),
        format!("{objects}\n"),
    )?;
    git(root, &["read-tree", "--reset", "-u", tree])?;
    if git(root, &["write-tree"])? != tree || !root.join("Cargo.toml").symlink_metadata()?.is_file()
    {
        return Err(io::Error::other("incomplete sealed checkout"));
    }
    for name in [".titania", ".titania/out", ".titania/hermetic"] {
        let path = root.join(name);
        if path.is_symlink() || (name != ".titania" && path.try_exists()?) {
            return Err(io::Error::other(format!("untrusted Titania path: {name}")));
        }
    }
    Ok(())
}

fn sandbox(root: &Path, base: &str) -> io::Result<Command> {
    let home = env::var_os("HOME").ok_or_else(|| io::Error::other("missing HOME"))?;
    let checker = PathBuf::from(home).join(".local/bin/titania-check");
    let mut cmd = Command::new("timeout");
    cmd.env_clear();
    for key in ["HOME", "PATH", "CARGO_HOME", "RUSTUP_HOME"] {
        if let Some(value) = env::var_os(key) {
            cmd.env(key, value);
        }
    }
    cmd.env("TITANIA_BASE", base)
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("PWD", "/mnt")
        .args([
            "--kill-after=10s",
            "1200s",
            "bwrap",
            "--unshare-net",
            "--ro-bind",
            "/",
            "/",
            "--dev",
            "/dev",
            "--bind",
        ])
        .arg(root)
        .args(["/mnt", "--chdir", "/mnt", "--"])
        .arg(checker);
    Ok(cmd)
}

fn policy(root: &Path, base: &str, tree: &str) -> io::Result<Vec<Value>> {
    checkout(root, tree)?;
    checked(
        sandbox(root, base)?.arg("setup-hermetic").output()?,
        "setup-hermetic",
    )?;
    let result = sandbox(root, base)?
        .env("CARGO_HOME", "/mnt/.titania/hermetic/cargo-home")
        .env("RUSTUP_HOME", "/mnt/.titania/hermetic/rustup-home")
        .args(["run-lane", "policy-scan"])
        .output()?;
    let path = root.join(".titania/out/release/policy-scan.json");
    let data = fs::read(path).map_err(|e| {
        io::Error::other(format!(
            "missing policy receipt: {e}: {}",
            String::from_utf8_lossy(&result.stderr)
        ))
    })?;
    findings(&serde_json::from_slice(&data)?, result.status.code())
}

fn scan(base: &str, tree: &str) -> io::Result<Vec<Value>> {
    let root = checked(
        Command::new("mktemp")
            .args(["-d", "-t", "titania-policy.XXXXXXXXXX"])
            .output()?,
        "mktemp",
    )?;
    let result = policy(Path::new(&root), base, tree);
    fs::remove_dir_all(root)?;
    result
}

fn compare(base: &str, tree: &str, log: &mut File) -> io::Result<()> {
    let here = Path::new(".");
    for (oid, kind) in [(base, "commit"), (tree, "tree")] {
        if !matches!(oid.len(), 40 | 64)
            || !hex(oid)
            || git(here, &["cat-file", "-t", oid])? != kind
        {
            return Err(io::Error::other(format!("expected sealed {kind}")));
        }
    }
    let original = git(here, &["rev-parse", &format!("{base}^{{tree}}")])?;
    if original == tree || git(here, &["write-tree"])? != tree {
        return Err(io::Error::other("empty or mismatched staged change"));
    }
    let (before, after) = thread::scope(|scope| {
        let old = scope.spawn(|| scan(base, &original));
        let new = scan(base, tree);
        (old.join(), new)
    });
    let before = before.map_err(|_| io::Error::other("baseline worker failed"))??;
    let after = after?;
    if git(here, &["write-tree"])? != tree {
        return Err(io::Error::other("staged tree changed during Titania scan"));
    }
    let new = regressions(&before, &after);
    writeln!(
        log,
        "{}",
        json!({"base":base,"tree":tree,"before":before,"after":after,"new":new})
    )?;
    if !new.is_empty() {
        for item in &new {
            if let (Some(rule), Some(message)) = (field(item, "rule_id"), field(item, "message")) {
                eprintln!("{rule:?}: {message:?}");
            }
        }
        return Err(io::Error::other(format!(
            "{} policy regression(s)",
            new.len()
        )));
    }
    println!(
        "PASS titania: no new findings, {} existing lint findings, {tree}",
        after.len()
    );
    Ok(())
}

pub(super) fn run(args: &[String]) -> Result<(), String> {
    let [base, tree] = args else {
        return Err("usage: csf-contract integrity BASE TREE".into());
    };
    check(base, tree, Path::new(".csf/logs/titania"))
}

pub(super) fn check(base: &str, tree: &str, logs: &Path) -> Result<(), String> {
    fs::create_dir_all(logs).map_err(|e| format!("FAIL titania: {e}"))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let path = logs.join(format!("{}-{stamp}.json", std::process::id()));
    let mut log = File::create_new(&path).map_err(|e| format!("FAIL titania: {e}"))?;
    println!("Titania evidence: {}", path.display());
    if let Err(e) = compare(base, tree, &mut log) {
        if log.metadata().is_ok_and(|m| m.len() == 0) {
            writeln!(log, "{}", json!({"error":e.to_string()})).map_err(|err| err.to_string())?;
        }
        return Err(format!("FAIL titania: {e}, see {}", path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_identical_existing_lint_debt_is_carried_once() {
        let lint = json!({"rule_id":LEGACY,"message":"pin","location":"first"});
        let other = json!({"rule_id":LEGACY,"message":"pin","location":"second"});
        let test = json!({"rule_id":"INTEGRITY_EXISTING_TEST_CHANGED"});
        let before = [lint.clone(), test.clone()];
        let after = [lint.clone(), lint.clone(), other.clone(), test.clone()];
        assert_eq!(regressions(&before, &after), vec![&lint, &other, &test]);
        assert!(regressions(&before, &[]).is_empty());
    }

    #[test]
    fn clean_requires_a_completed_policy_command() -> io::Result<()> {
        let clean = json!({"lane":"PolicyScan","outcome":{"Clean":{"evidence":{
            "exit_status":{"Exited":{"code":0}},"parsed_result_digest":"ab".repeat(32),
            "command":{"argv":["titania-check","run-lane","policy-scan"]}
        }}}});
        assert!(findings(&clean, Some(0))?.is_empty());
        for status in [None, Some(1), Some(124)] {
            assert!(findings(&clean, status).is_err());
        }
        for bad in [
            json!({"Clean":{}}),
            json!({"Findings":[]}),
            json!({"InfrastructureError":"no git"}),
        ] {
            assert!(findings(&json!({"lane":"PolicyScan","outcome":bad}), Some(0)).is_err());
        }
        Ok(())
    }

    #[test]
    fn findings_must_match_the_lane_and_exit_code() -> io::Result<()> {
        let item = json!({"lane":"PolicyScan","effect":"Reject","rule_id":LEGACY,"message":"pin"});
        let receipt = |lane| json!({"lane":lane,"outcome":{"Findings":[item]}});
        assert_eq!(
            findings(&receipt("PolicyScan"), Some(1))?,
            vec![item.clone()]
        );
        assert!(findings(&receipt("PolicyScan"), Some(0)).is_err());
        assert!(findings(&receipt("Test"), Some(1)).is_err());
        assert!(findings(
            &json!({"lane":"PolicyScan","outcome":{"Findings":[]}}),
            Some(1)
        )
        .is_err());
        Ok(())
    }
}
