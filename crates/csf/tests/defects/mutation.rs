use super::{make, output, read, repo_bench, stdout, write, Checked};
use std::{env, path::Path, process::Command};

fn pinned_models(root: &Path) -> Checked {
    let git = |dir: &Path, args: &[&str]| -> Checked<String> {
        let out = output(Command::new("git").current_dir(dir).args(args))?;
        if !out.status.success() {
            return Err(format!("{out:?}"));
        }
        Ok(stdout(&out))
    };
    let commit = [
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "-c",
        "commit.gpgsign=false",
        "commit",
        "-qm",
        "models",
    ];
    let dir = root.join(".local/aws-models");
    make(&dir)?;
    git(&dir, &["init", "-q"])?;
    write(&dir.join("model"), "fixture")?;
    git(&dir, &["add", "model"])?;
    git(&dir, &commit)?;
    let pin = git(&dir, &["rev-parse", "HEAD"])?;
    write(&root.join("models.lock"), &format!("aws-models: {pin}"))?;
    write(
        &root.join(".gitmodules"),
        "[submodule \".local/aws-models\"]\npath = .local/aws-models\nurl = unused\n",
    )?;
    git(
        root,
        &["add", ".local/aws-models", ".gitmodules", "models.lock"],
    )?;
    git(root, &commit)?;
    git(root, &["submodule", "absorbgitdirs"])?;
    Ok(())
}

#[test]
fn r1_repo_mutants_rejects_wrong_model_pin_before_cargo() -> Checked {
    let bench = repo_bench("repo-wrong-model-pin")?;
    pinned_models(&bench.project)?;
    write(&bench.project.join("models.lock"), "aws-models: wrong\n")?;
    let result = output(
        bench
            .command(&["repo", "gate", "holds", "mutants"])
            .env("CSF_BASE", "HEAD"),
    )?;
    assert!(!result.status.success(), "{result:?}");
    assert!(
        stdout(&result).contains("models.lock differs"),
        "{result:?}"
    );
    Ok(())
}

const LIB: &str = r#"pub fn local(value: bool) -> bool { value }
pub fn matching(value: bool) -> bool { value }
pub fn unrelated(value: bool) -> bool { value }

#[cfg(test)]
mod tests {
    #[test]
    fn r1_local_preserves_both_values() {
        assert!(super::local(true));
        assert!(!super::local(false));
    }
}
"#;

const OTHER: &str = r#"#[test]
fn r3_unrelated_preserves_both_values() {
    assert!(fixture::unrelated(true));
    assert!(!fixture::unrelated(false));
}
"#;

#[test]
fn repo_mutants_rechecks_survivors_with_the_full_suite() -> Checked {
    if !env::var("CSF_PROOF_DEFECTS").is_ok_and(|v| {
        v.split(',')
            .any(|gate| matches!(gate.trim(), "all" | "mutants"))
    }) {
        super::say("SKIPPED     repo mutation fallback: run with CSF_PROOF_DEFECTS=mutants");
        return Ok(());
    }
    let bench = repo_bench("repo-mutants")?;
    let root = &bench.project;
    pinned_models(root)?;
    let invalid = output(
        bench
            .command(&["repo", "gate", "holds", "mutants"])
            .env("CSF_BASE", "HEAD")
            .env("CSF_MUTANT_JOBS", "0"),
    )?;
    assert!(!invalid.status.success(), "{invalid:?}");
    assert!(stdout(&invalid).contains("CSF_MUTANT_JOBS"), "{invalid:?}");
    make(&root.join("src"))?;
    make(&root.join("tests"))?;
    write(
        &root.join("Cargo.toml"),
        r#"[package]
name = "fixture"
version = "0.1.0"
edition = "2021"
"#,
    )?;
    write(
        &root.join("Cargo.lock"),
        r#"version = 3

[[package]]
name = "fixture"
version = "0.1.0"
"#,
    )?;
    write(&root.join("src/lib.rs"), LIB)?;
    write(
        &root.join("tests/holds.rs"),
        r#"#[test]
fn r2_matching_preserves_both_values() {
    let git = std::process::Command::new("git")
        .args(["-C", ".local/aws-models", "rev-parse", "HEAD"])
        .output().unwrap();
    assert!(git.status.success());
    assert_eq!(format!("aws-models: {}", String::from_utf8(git.stdout).unwrap().trim()), include_str!("../models.lock").trim());
    assert!(fixture::matching(true));
    assert!(!fixture::matching(false));
}
"#,
    )?;
    let other = root.join("tests/other.rs");
    write(&other, OTHER)?;
    for n in 1..=14 {
        write(
            &root.join(format!("tests/group{n}.rs")),
            "#[test]\nfn r1_local_is_true() { assert!(fixture::local(true)); }\n",
        )?;
    }
    let run = || {
        output(
            bench
                .command(&["repo", "gate", "holds", "mutants"])
                .env("CSF_MUTANT_JOBS", "2")
                .env("CSF_BASE", "HEAD"),
        )
    };
    let logs = root.join(".csf/logs/holds");
    let focus = logs.join("mutants-focus.log");
    let fallback = logs.join("mutants.log");
    let passed = run()?;
    assert!(passed.status.success(), "{passed:?}");
    assert!(
        stdout(&passed).contains("6 mutants caught, none missed"),
        "{passed:?}"
    );
    let focused = read(&focus)?;
    assert!(
        focused.contains("4 caught") && focused.contains("2 missed"),
        "{focused}"
    );
    let full = read(&fallback)?;
    assert!(full.contains("2 caught"), "{full}");
    let survivor = "replace unrelated -> bool with true";
    assert!(
        focused
            .lines()
            .any(|line| line.contains("MISSED") && line.contains(survivor)),
        "{focused}"
    );
    write(
        &other,
        &OTHER.replace("    assert!(!fixture::unrelated(false));\n", ""),
    )?;
    let rejected = run()?;
    assert!(!rejected.status.success(), "{rejected:?}");
    assert!(!stdout(&rejected).contains("none missed"), "{rejected:?}");
    let rerun = read(&fallback)?;
    assert!(
        rerun.contains("1 caught")
            && rerun
                .lines()
                .any(|line| line.contains("MISSED") && line.contains(survivor)),
        "{rerun}"
    );
    Ok(())
}
