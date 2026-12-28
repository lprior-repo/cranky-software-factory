use super::{mutation_command, parse, succeeded, Change, Output, Verdict, MINUTE};
use std::{collections::BTreeSet, fs, path::Path, time::Instant};

type Names = BTreeSet<String>;

pub(super) fn large_library(package: &Path, id: &str) -> bool {
    const MIN_TARGETS: usize = 16;
    let tests = package.join("tests");
    package.join("src/lib.rs").is_file()
        && tests.join(format!("{id}.rs")).is_file()
        && fs::read_dir(tests).is_ok_and(|files| {
            files
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "rs") && path.is_file())
                .take(MIN_TARGETS)
                .count()
                == MIN_TARGETS
        })
}

fn names(text: &str) -> Result<Names, String> {
    let mut set = Names::new();
    for name in text.lines() {
        if name.trim().is_empty() || !set.insert(name.to_owned()) {
            return Err(format!("empty or duplicate mutant: {name}"));
        }
    }
    Ok(set)
}

fn read(dir: &Path, kind: &str) -> Result<Names, String> {
    let file = dir.join(format!("{kind}.txt"));
    names(&fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?)
}

fn reconcile(
    expected: &Names,
    caught: &Names,
    missed: &Names,
    unviable: &Names,
) -> Result<(), String> {
    let mut remaining = expected.clone();
    for name in caught.iter().chain(missed).chain(unviable) {
        if !remaining.remove(name) {
            return Err(format!("unexpected or repeated mutation result: {name}"));
        }
    }
    match remaining.first() {
        Some(name) => Err(format!("missing mutation result: {name}")),
        None => Ok(()),
    }
}

fn checked(out: &Output, path: &str, expected: &Names, focused: bool) -> Result<Names, String> {
    let dir = Path::new(path).join("mutants.out");
    let caught = read(&dir, "caught")?;
    let missed = read(&dir, "missed")?;
    let unviable = read(&dir, "unviable")?;
    let code = if focused && !missed.is_empty() { 2 } else { 0 };
    if out.code != Some(code)
        || (!focused && !missed.is_empty())
        || !read(&dir, "timeout")?.is_empty()
    {
        return Err(format!(
            "mutation testing failed, see {}",
            out.failure_log().display()
        ));
    }
    let tested = out
        .text
        .lines()
        .rev()
        .find(|line| line.contains("mutant") && line.contains(" tested"));
    if tested.and_then(|line| parse::number_before(line, " mutant")) != Some(expected.len() as u64)
        || (!caught.is_empty()
            && tested.and_then(|line| parse::number_before(line, " caught"))
                != Some(caught.len() as u64))
    {
        return Err(format!(
            "incomplete mutation summary, see {}",
            out.failure_log().display()
        ));
    }
    reconcile(expected, &caught, &missed, &unviable)?;
    Ok(caught)
}

fn exact(name: &str) -> String {
    let mut pattern = String::from("^");
    for ch in name.chars() {
        if r"\.^$|?*+()[]{}".contains(ch) {
            pattern.push('\\');
        }
        pattern.push(ch);
    }
    pattern.push('$');
    pattern
}

pub(super) fn staged(
    c: &Change,
    package: &str,
    diff: &str,
    output: &str,
    ceiling: Option<usize>,
) -> Verdict {
    let start = Instant::now();
    let root = format!("{output}/run-{}", std::process::id());
    fs::create_dir(&root).map_err(|e| format!("{root}: {e}"))?;
    let focus = format!("{root}/focus");
    let full = format!("{root}/full");
    let packages = [package.to_owned()];
    let run = |log: &str, mut args: Vec<String>| {
        args.extend(["--", "--locked"].map(str::to_owned));
        let remaining = (180 * MINUTE).saturating_sub(start.elapsed().as_secs());
        if remaining == 0 {
            return Err("mutation gate exhausted its 180 minute limit".to_owned());
        }
        let argv: Vec<_> = args.iter().map(String::as_str).collect();
        c.exec(log, &c.root, remaining, &argv)
    };
    let mut listing = mutation_command(&packages, diff, &root, "1");
    listing.push("--list".to_owned());
    let listed = run("mutants-list", listing)?;
    succeeded(&listed, "listing mutations")?;
    let inventory = listed
        .text
        .lines()
        .filter(|line| !parse::silent(line))
        .collect::<Vec<_>>()
        .join("\n");
    let expected = names(&inventory)?;
    if expected.is_empty() {
        return Err("no mutations to check".to_owned());
    }
    let jobs = std::thread::available_parallelism()
        .map_or(1, |n| n.get().div_ceil(8))
        .min(4);
    let jobs = super::cap_jobs(jobs, ceiling);
    let mut args = mutation_command(&packages, diff, &focus, &jobs.to_string());
    args.extend(["--baseline", "run", "--cargo-arg=--lib"].map(str::to_owned));
    args.push(format!("--cargo-arg=--test={}", c.id));
    println!(
        "  .. checking {} mutants with library and {} tests, evidence: {root}",
        expected.len(),
        c.id
    );
    let first = run("mutants-focus", args)?;
    let killed = checked(&first, &focus, &expected, true)?;
    let rest: Names = expected.difference(&killed).cloned().collect();
    let mut caught = killed.len();
    if !rest.is_empty() {
        println!(
            "  .. {caught} caught, checking all {} remaining mutants with the full package",
            rest.len()
        );
        let jobs = super::cap_jobs(2, ceiling);
        let mut args = mutation_command(&packages, diff, &full, &jobs.to_string());
        args.extend(["--baseline", "skip"].map(str::to_owned));
        for name in &rest {
            args.extend(["--re".to_owned(), exact(name)]);
        }
        let second = run("mutants", args)?;
        caught += checked(&second, &full, &rest, false)?.len();
    }
    if caught == 0 {
        return Err(format!("no mutant was caught, see {root}"));
    }
    Ok(format!(
        "{caught} mutants caught, none missed, {} unviable, evidence: {root}",
        expected.len() - caught
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duplicate_missing_and_substituted_results_fail() -> Result<(), String> {
        let all = names("a\nb")?;
        let a = names("a")?;
        let b = names("b")?;
        let empty = Names::new();
        reconcile(&all, &a, &empty, &b)?;
        assert!(names("a\na").is_err());
        assert!(reconcile(&all, &a, &empty, &empty).is_err());
        assert!(reconcile(&all, &a, &a, &b).is_err());
        assert!(reconcile(&all, &a, &empty, &names("c")?).is_err());
        Ok(())
    }

    #[test]
    fn fallback_names_are_literals() {
        assert_eq!(
            exact("a.rs:1:2: f(x) + [a]* | b?"),
            r"^a\.rs:1:2: f\(x\) \+ \[a\]\* \| b\?$"
        );
    }
}
