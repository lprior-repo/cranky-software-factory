use super::{make, output, stdout, write, Bench, Checked};
use std::{env, path::Path, process::Command};

const GRAPH: &str = include_str!("../../../../.fabro/workflows/aws-inventory/workflow.fabro");
const ORIGINAL: &str = "#[test]\nfn doubles() { assert_eq!(counter::double(3), 6); }\n";
const EXTRA: &str = "#[test]\nfn doubles_zero() { assert_eq!(counter::double(0), 0); }\n";

fn guard(stage: &str) -> Checked<String> {
    let node = GRAPH
        .split_once(&format!("    {stage} [\n"))
        .and_then(|(_, rest)| rest.split_once("\n    ]"))
        .map(|(node, _)| node.replace("\\\"", "\""))
        .ok_or_else(|| format!("missing {stage}"))?;
    let (before, _) = node
        .split_once(&format!(" csf repo {stage} "))
        .ok_or("missing csf invocation")?;
    assert!(before.contains("script=\"set -eu\n"));
    let line = before
        .lines()
        .find(|line| line.starts_with("csf-contract integrity "))
        .ok_or("missing integrity guard")?;
    Ok(line.to_owned())
}

#[test]
fn titania_precedes_both_repo_gates() -> Checked {
    assert_eq!(
        guard("verify")?,
        "csf-contract integrity \"$BASE\" \"$TREE\" 2>&1"
    );
    assert_eq!(
        guard("certify")?,
        "csf-contract integrity \"$1\" \"$2\" 2>&1"
    );
    Ok(())
}

fn git(dir: &Path, args: &[&str]) -> Checked<String> {
    let out = output(
        Command::new("git")
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .args(args),
    )?;
    if !out.status.success() {
        return Err(format!("git failed: {args:?}"));
    }
    Ok(stdout(&out).trim().to_owned())
}

#[test]
fn titania_self_check_keeps_the_trusted_base_out_of_child_tests() -> Checked {
    let graph = include_str!("../../../../.fabro/workflows/titania/workflow.fabro");
    let script = graph.replace("\\\"", "\"");
    let (setup, _) = script
        .split_once("exec csf-contract titania ")
        .ok_or("missing native worker")?;
    assert!(setup.contains("mktemp -d /var/tmp/titania-worker."));
    assert!(setup.contains("git remote remove origin"));
    assert!(setup.contains("unset TITANIA_APPROVE TITANIA_BASE"));
    assert!(setup.contains("BASE=$(csf-contract titania-base)"));
    assert!(setup.contains("$BASE:refs/remotes/origin/main"));
    assert!(!setup.contains("export TITANIA_BASE"));
    Ok(())
}

#[test]
fn titania_blocks_changed_and_deleted_tests_at_both_gates() -> Checked {
    if !env::var("CSF_PROOF_DEFECTS").is_ok_and(|v| {
        v.split(',')
            .any(|gate| matches!(gate.trim(), "all" | "titania"))
    }) {
        super::say("SKIPPED     Titania guards: run with CSF_PROOF_DEFECTS=titania");
        return Ok(());
    }
    let bench = Bench::new("titania")?;
    let dir = &bench.home.join("counter");
    make(&dir.join("src"))?;
    make(&dir.join("tests"))?;
    write(
        &dir.join("Cargo.toml"),
        "[package]\nname=\"counter\"\nversion=\"0.1.0\"\nedition=\"2024\"\n",
    )?;
    write(
        &dir.join("src/lib.rs"),
        "pub fn double(n: u8) -> u16 { u16::from(n) * 2 }\n",
    )?;
    let tests = dir.join("tests/double.rs");
    write(&tests, ORIGINAL)?;
    git(dir, &["init", "-q", "--template="])?;
    git(dir, &["add", "."])?;
    git(
        dir,
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "commit",
            "-qm",
            "base",
        ],
    )?;
    let base = git(dir, &["rev-parse", "HEAD"])?;
    for (case, prior, accepted) in [
        ("added", ORIGINAL.to_owned(), true),
        ("changed", ORIGINAL.replace("(3), 6", "(4), 8"), false),
        ("deleted", String::new(), false),
    ] {
        write(&tests, &format!("{prior}{EXTRA}"))?;
        git(dir, &["add", "tests"])?;
        let tree = git(dir, &["write-tree"])?;
        write(&tests, ORIGINAL)?;
        for stage in ["verify", "certify"] {
            let script = format!("{}\necho advanced", guard(stage)?);
            let mut shell = Command::new("sh");
            shell.args(["-eu", "-c", &script, stage]).current_dir(dir);
            if stage == "verify" {
                shell.env("BASE", &base).env("TREE", &tree);
            } else {
                shell.args([&base, &tree]);
            }
            let out = output(&mut shell)?;
            let text = stdout(&out);
            assert_eq!(out.status.success(), accepted, "{stage} {case}");
            assert_eq!(text.ends_with("advanced\n"), accepted, "{stage} {case}");
            if accepted {
                assert!(text.contains("PASS titania:"));
            } else {
                assert!(
                    text.contains("INTEGRITY_EXISTING_TEST_CHANGED"),
                    "{stage} {case}: missing test integrity finding"
                );
            }
        }
    }
    let protected = dir.join(".moon/tasks");
    make(&protected)?;
    write(&protected.join("all.yml"), "tasks: {}\n")?;
    git(dir, &["add", "tests", ".moon"])?;
    let tree = git(dir, &["write-tree"])?;
    let out =
        output(
            Command::new("csf-contract")
                .current_dir(dir)
                .args(["integrity", &base, &tree]),
        )?;
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("INTEGRITY_PROTECTED_FILE"));
    Ok(())
}
