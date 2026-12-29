use super::{make, output, read, repo_bench, write, Bench, Checked};
use std::{env, fs, os::unix::fs::PermissionsExt, process::Command};

const SOURCE: &str = "crates/catalog-tool/src/relations/mod.rs";
const TEST: &str = "crates/catalog-tool/tests/rv0005.rs";
const FOCUSED: &str = "test --locked -p catalog-tool --test rv0005";

fn fixture(name: &str, existing_test: bool) -> Checked<Bench> {
    let bench = repo_bench(name)?;
    let package = bench.project.join("crates/catalog-tool");
    make(&package.join("src/relations"))?;
    make(&package.join("tests"))?;
    write(
        &package.join("Cargo.toml"),
        "[package]\nname = \"catalog-tool\"\nversion = \"0.1.0\"\n",
    )?;
    write(&package.join("src/lib.rs"), "pub mod relations;\n")?;
    write(&bench.project.join(SOURCE), "pub const LIMIT: usize = 1;\n")?;
    if existing_test {
        write(&bench.project.join(TEST), "#[test]\nfn r1_old() {}\n")?;
    }
    for args in [
        &["add", "crates/catalog-tool"][..],
        &[
            "-c",
            "user.name=Test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-qm",
            "catalog base",
        ],
    ] {
        let out = output(Command::new("git").current_dir(&bench.project).args(args))?;
        assert!(out.status.success(), "{out:?}");
    }
    write(&bench.project.join(SOURCE), "pub const LIMIT: usize = 2;\n")?;
    write(
        &bench.project.join(TEST),
        "#[test]\nfn r1_boundary() {\n    assert_eq!(catalog_tool::relations::LIMIT, 2);\n}\n",
    )?;
    let cargo = bench.home.join("tools/cargo");
    write(
        &cargo,
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$CALLS"
if [ "$1" = test ]; then
    if [ "$3" = --no-fail-fast ]; then printf '     Running tests/rv0005.rs (fixture)\n'; fi
    if [ "$ZERO" = yes ]; then
        printf 'running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n'
    else
        printf 'running 1 test\ntest r1_boundary ... ok\n\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s\n'
    fi
fi
"#,
    )?;
    fs::set_permissions(cargo, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    Ok(bench)
}

fn run(bench: &Bench, stage: &str, id: &str, zero: bool, success: bool) -> Checked<String> {
    let calls = bench.home.join("calls");
    write(&calls, "")?;
    let path = env::var_os("PATH").ok_or("missing PATH")?;
    let path = env::join_paths(
        [bench.home.join("tools")]
            .into_iter()
            .chain(env::split_paths(&path)),
    )
    .map_err(|e| e.to_string())?;
    let out = output(
        bench
            .command(&["repo", stage, id])
            .env("CSF_BASE", "HEAD")
            .env("CSF_REPO_PROFILE", "remap")
            .env("CSF_REPO_STAGE", stage)
            .env("PATH", path)
            .env("CALLS", &calls)
            .env("ZERO", if zero { "yes" } else { "no" }),
    )?;
    assert_eq!(out.status.success(), success, "{stage} {id}: {out:?}");
    read(&calls)
}

#[test]
fn r1_remap_runs_focused_tests_and_certifies_the_package() -> Checked {
    let bench = fixture("remap-stages", false)?;
    for stage in ["verify", "certify"] {
        let calls = run(&bench, stage, "rv0005", false, true)?;
        assert!(
            calls.lines().any(|line| line.starts_with("clippy ")),
            "{calls}"
        );
        assert_eq!(
            calls.lines().any(|line| line == FOCUSED),
            stage == "verify",
            "{calls}"
        );
        assert_eq!(
            calls
                .lines()
                .filter(|line| line.starts_with("test "))
                .count(),
            1
        );
        if stage == "verify" {
            assert!(
                calls
                    .lines()
                    .filter(|line| line.starts_with("test "))
                    .all(|line| line == FOCUSED),
                "{calls}"
            );
        }
        let full = calls.lines().any(|line| {
            line.starts_with("test ")
                && line.contains("-p catalog-tool")
                && line.contains("--no-fail-fast")
                && !line.contains("--test ")
        });
        assert_eq!(full, stage == "certify", "{calls}");
    }
    Ok(())
}

#[test]
fn r1_remap_rejects_zero_tests_and_non_rv_targets() -> Checked {
    let bench = fixture("remap-target", false)?;
    let calls = run(&bench, "verify", "rv0005", true, false)?;
    assert!(calls.lines().any(|line| line == FOCUSED), "{calls}");
    fs::rename(
        bench.project.join(TEST),
        bench.project.join("crates/catalog-tool/tests/ab0005.rs"),
    )
    .map_err(|e| e.to_string())?;
    run(&bench, "verify", "ab0005", false, false)?;
    Ok(())
}

#[test]
fn r1_remap_requires_a_new_matching_test() -> Checked {
    let bench = fixture("remap-missing", false)?;
    fs::remove_file(bench.project.join(TEST)).map_err(|e| e.to_string())?;
    run(&bench, "verify", "rv0005", false, false)?;
    let existing = fixture("remap-existing", true)?;
    run(&existing, "verify", "rv0005", false, false)?;
    Ok(())
}

#[test]
fn r1_remap_rejects_extra_paths_and_requires_regular_production_rust() -> Checked {
    let bench = fixture("remap-scope", false)?;
    let reject = || run(&bench, "verify", "rv0005", false, false);
    for extra in [
        "crates/catalog-tool/src/other.rs",
        "crates/catalog-tool/src/relations/notes.md",
        "crates/catalog-tool/tests/rv0006.rs",
        "outside.txt",
    ] {
        let path = bench.project.join(extra);
        write(&path, "pub fn extra() {}\n")?;
        reject()?;
        fs::remove_file(path).map_err(|e| e.to_string())?;
    }
    let source = bench.project.join(SOURCE);
    write(&source, "pub const LIMIT: usize = 1;\n")?;
    reject()?;
    fs::remove_file(&source).map_err(|e| e.to_string())?;
    write(
        &source.with_file_name("replacement.rs"),
        "pub const LIMIT: usize = 3;\n",
    )?;
    reject()?;
    std::os::unix::fs::symlink("replacement.rs", source).map_err(|e| e.to_string())?;
    reject()?;
    Ok(())
}
