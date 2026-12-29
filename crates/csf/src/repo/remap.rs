use super::{checked_failures, passed_tests, Change, Gate, Verdict, MINUTE};
use std::fs;

pub const FOCUSED: Gate<Change> = Gate {
    name: "focused",
    proves: "the ticket's dedicated catalog integration target passed",
    run: focused,
};

fn production(file: &str) -> bool {
    file == "crates/catalog-tool/src/relations.rs"
        || file
            .strip_prefix("crates/catalog-tool/src/relations/")
            .is_some_and(|module| {
                module != "tests.rs" && !module.contains('/') && module.ends_with(".rs")
            })
}

pub(super) fn scope(c: &Change) -> Result<(), String> {
    if !c.id.strip_prefix("rv").is_some_and(|n| {
        n.len() == 4 && n.bytes().all(|b| b.is_ascii_digit()) && ("0001"..="0400").contains(&n)
    }) {
        return Err("remap requires rv0001 through rv0400".into());
    }
    let target = format!("crates/catalog-tool/tests/{}.rs", c.id);
    if !c.removed.is_empty() || c.files.len() > 6 {
        return Err("remap accepts at most six files and no deletions".into());
    }
    if !c.files.contains(&target) || !c.lines(&["ls-tree", &c.base, "--", &target])?.is_empty() {
        return Err(format!("add a new integration test at {target}"));
    }
    if !c.files.iter().any(|f| production(f)) {
        return Err("missing production relations change".into());
    }
    for f in &c.files {
        if (f != &target && !production(f))
            || !fs::symlink_metadata(c.root.join(f)).is_ok_and(|meta| meta.is_file())
        {
            return Err(format!("outside offline remap scope: {f}"));
        }
    }
    if c.packages()? != [("crates/catalog-tool".to_owned(), "catalog-tool".to_owned())] {
        return Err("unexpected remap package".into());
    }
    let lines: usize = c.added.iter().map(|s| s.text.lines().count()).sum();
    if lines > 600 {
        return Err(format!(
            "{lines} added lines exceeds the 600-line offline remap limit; narrow the change"
        ));
    }
    Ok(())
}

fn completed(line: &str) -> bool {
    let passed = passed_tests(line);
    passed > 0 && line.starts_with(&format!("test result: ok. {passed} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in "))
        && line.ends_with('s')
}

pub(super) fn package_includes(text: &str, id: &str) -> bool {
    let header = format!("Running tests/{id}.rs (");
    let mut lines = text.lines().map(str::trim_start);
    lines.any(|line| line.starts_with(&header))
        && lines
            .take_while(|line| !line.starts_with("Running ") && !line.starts_with("Doc-tests "))
            .find(|line| line.starts_with("test result:"))
            .is_some_and(completed)
}

fn focused(c: &Change) -> Verdict {
    let out = c.exec(
        "focused",
        &c.root,
        45 * MINUTE,
        &[
            "cargo",
            "test",
            "--locked",
            "-p",
            "catalog-tool",
            "--test",
            &c.id,
        ],
    )?;
    let passed = passed_tests(&out.text);
    let mut summaries = out
        .text
        .lines()
        .filter(|line| line.starts_with("test result:"));
    let valid = summaries.next().is_some_and(completed);
    if !out.ok
        || passed == 0
        || !valid
        || summaries.next().is_some()
        || !checked_failures(&out, &c.id)?.is_empty()
    {
        return Err(format!(
            "expected a complete passing run of {}, see {}",
            c.id,
            out.failure_log().display()
        ));
    }
    Ok(format!("{passed} dedicated integration tests passed"))
}

#[cfg(test)]
mod tests {
    use super::package_includes;

    #[test]
    fn r1_only_the_ticket_target_can_supply_its_result() {
        let header = "     Running tests/rv0010.rs (path)\n";
        let ok = "test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.12s";
        let run = |body: &str| package_includes(&format!("{header}{body}"), "rv0010");
        assert!(run(ok));
        assert!(!run(&ok.replace("0 ignored", "1 ignored")));
        assert!(!run(&ok.replace("2 passed", "0 passed")));
        assert!(!run(&format!("     Running tests/rv0011.rs (path)\n{ok}")));
        assert!(!run(&format!("   Doc-tests catalog_tool\n{ok}")));
        assert!(!package_includes(ok, "rv0010"));
    }
}
