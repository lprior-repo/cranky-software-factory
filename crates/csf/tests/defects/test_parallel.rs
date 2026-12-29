use super::{make, output, read, repo_bench, stdout, write, Checked};
use std::{env, fs, os::unix::fs::PermissionsExt};

#[test]
fn r1_repo_parallel_tests_compare_exact_packages_and_reject_new_failures() -> Checked {
    let bench = repo_bench("parallel-tests")?;
    for name in ["fixture", "fixture-extra"] {
        let dir = bench.project.join("crates").join(name);
        make(&dir.join("src"))?;
        write(
            &dir.join("Cargo.toml"),
            &format!("[package]\nname = \"{name}\"\n"),
        )?;
        write(&dir.join("src/lib.rs"), "pub fn changed() {}\n")?;
    }
    let tools = bench.home.join("tools");
    let cargo = tools.join("cargo");
    write(
        &cargo,
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$CALLS"
if [ "$5" = fixture-extra ]; then
    echo 'test result: ok. 1 passed; 0 failed; 0 ignored'
    exit 0
fi
if [ -f .ready ]; then
    echo 'test r1_known ... FAILED'
    echo 'test r1_pass ... ok'
else
    echo 'test r1_pass ... ok'
    echo 'test r1_known ... FAILED'
    if [ "$CASE" != known ]; then
        if [ "$CASE" = new ]; then echo 'test r1_regression ... FAILED'; fi
        echo 'test result: FAILED. 1 passed; 2 failed; 0 ignored'
        exit 101
    fi
fi
echo 'test result: FAILED. 1 passed; 1 failed; 0 ignored'
exit 101
"#,
    )?;
    fs::set_permissions(&cargo, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
    let calls = bench.home.join("calls");
    let path = env::var_os("PATH").ok_or("missing PATH")?;
    let path = env::join_paths([tools].into_iter().chain(env::split_paths(&path)))
        .map_err(|e| e.to_string())?;
    let run = |list: Option<&str>, case: &str| {
        write(&calls, "")?;
        let mut command = bench.command(&["repo", "gate", "holds", "test"]);
        command.env_remove("CSF_PARALLEL_TEST_PACKAGES");
        if let Some(names) = list {
            command.env("CSF_PARALLEL_TEST_PACKAGES", names);
        }
        output(
            command
                .env("CSF_BASE", "HEAD")
                .env("PATH", &path)
                .env("CALLS", &calls)
                .env("CASE", case),
        )
    };
    for bad in [
        "",
        "*",
        "fixture,",
        "fixture, extra",
        "fixture,fixture",
        "--all",
    ] {
        let out = run(Some(bad), "known")?;
        assert!(
            !out.status.success() && stdout(&out).contains("CSF_PARALLEL_TEST_PACKAGES"),
            "{out:?}"
        );
        assert_eq!(read(&calls)?, "");
    }
    let selected = Some("other,fixture");
    for (list, n) in [(None, 1), (selected, 2)] {
        let out = run(list, "known")?;
        assert!(out.status.success(), "{out:?}");
        let args = format!("test --locked --no-fail-fast -p fixture -- --test-threads={n}\n");
        assert_eq!(
            read(&calls)?,
            format!(
                "{args}{args}test --locked --no-fail-fast -p fixture-extra -- --test-threads=1\n"
            )
        );
    }
    for (case, reason) in [
        ("new", "fixture fails: r1_regression"),
        ("missing", "inconsistent test failures"),
    ] {
        let out = run(selected, case)?;
        assert!(
            !out.status.success() && stdout(&out).contains(reason),
            "{out:?}"
        );
    }
    Ok(())
}
