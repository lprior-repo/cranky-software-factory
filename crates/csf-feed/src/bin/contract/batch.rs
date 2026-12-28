use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::Path,
    process::{self, Command},
    time::{SystemTime, UNIX_EPOCH},
};

const CONTRACT: &str = include_str!("../../../../../reference/contracts/aib16/FactoryBatch.tla");
const RULES: &str = "FactoryBatchVerdict FactoryZeroBucket";
const WITNESSES: [&str; 6] = [
    "NoKnownThenUnknown",
    "NoUnknownThenKnown",
    "NoKnownThenUnreadable",
    "NoUnreadableThenKnown",
    "NoRejectionAfterSuccess",
    "NoRecovery",
];

fn positive_count(line: &str) -> bool {
    let Some((prefix, _)) = line.split_once(" distinct states found") else {
        return false;
    };
    let Some(count) = prefix.split_whitespace().next_back() else {
        return false;
    };
    let mut groups = count.split(',');
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    !count.starts_with('0')
        && groups.next().is_some_and(|g| !g.is_empty() && digits(g))
        && groups.all(|g| g.len() == 3 && digits(g))
}

fn confirmed(code: Option<i32>, text: &str, witness: Option<&str>) -> bool {
    if !text.lines().any(positive_count)
        || !text.lines().any(|line| line.starts_with("Finished in "))
    {
        return false;
    }
    if let Some(name) = witness {
        let violation = format!("Error: Invariant {name} is violated.");
        return code == Some(12) && text.lines().any(|line| line == violation);
    }
    code == Some(0)
        && text.contains("Model checking completed. No error has been found.")
        && text.contains(", 0 states left on queue.")
        && !text.contains("Error:")
}

fn check(work: &Path, log: &mut File, witness: Option<&str>) -> io::Result<()> {
    let rule = match witness {
        Some(name) => name,
        None => RULES,
    };
    fs::write(
        work.join("FactoryBatch.cfg"),
        format!("SPECIFICATION FactoryHistory\nINVARIANT {rule}\nCHECK_DEADLOCK TRUE\n"),
    )?;
    println!("Checking {rule}");
    writeln!(log, "Checking {rule}")?;
    let start = log.stream_position()?;
    let status = Command::new("tlc")
        .args(["-workers", "1", "FactoryBatch.tla"])
        .current_dir(work)
        .stdout(log.try_clone()?)
        .stderr(log.try_clone()?)
        .status()?;
    log.seek(SeekFrom::Start(start))?;
    let mut text = String::new();
    log.read_to_string(&mut text)?;
    if !confirmed(status.code(), &text, witness) {
        println!("{text}");
        let reason = match witness {
            Some(name) => format!("expected a reachable violation of {name}"),
            None => rule.to_owned(),
        };
        return Err(io::Error::other(format!("{reason}, TLC {status}")));
    }
    Ok(())
}

fn replay(work: &Path, model: &[u8], log: &mut File) -> io::Result<()> {
    fs::write(work.join("AssessmentAib16.tla"), model)?;
    fs::write(work.join("FactoryBatch.tla"), CONTRACT)?;
    check(work, log, None)?;
    for name in WITNESSES {
        check(work, log, Some(name))?;
    }
    Ok(())
}

fn batch(tree: &str) -> io::Result<()> {
    let source = format!("{tree}:specs/tla/assessment_aib16/AssessmentAib16.tla");
    let model = Command::new("git")
        .args(["cat-file", "blob", &source])
        .output()?;
    if !model.status.success() || model.stdout.is_empty() {
        return Err(io::Error::other(format!(
            "cannot read {source}: {}",
            String::from_utf8_lossy(&model.stderr)
        )));
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_nanos();
    let id = format!("{}-{stamp}", process::id());
    let logs = Path::new(".csf/logs/aib16");
    fs::create_dir_all(logs)?;
    let path = logs.join(format!("batch.{id}.log"));
    let mut log = File::options()
        .create_new(true)
        .read(true)
        .write(true)
        .mode(0o600)
        .open(&path)?;
    writeln!(log, "{source}")?;
    let work = std::env::temp_dir().join(format!("factory-batch-{id}"));
    fs::DirBuilder::new().mode(0o700).create(&work)?;
    let result = replay(&work, &model.stdout, &mut log);
    let cleanup = fs::remove_dir_all(&work);
    result
        .and(cleanup)
        .map_err(|e| io::Error::other(format!("{e}, see {}", path.display())))?;
    println!(
        "PASS independent batch contract: 2 invariants, 6 witnesses, see {}",
        path.display()
    );
    Ok(())
}

pub(super) fn run(args: &[String]) -> Result<(), String> {
    let [item, tree] = args else {
        return Err("usage: csf-contract batch ITEM TREE".to_owned());
    };
    if item != "aib16" {
        return Ok(());
    }
    if !matches!(tree.len(), 40 | 64) || !tree.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("expected a sealed Git tree ID".to_owned());
    }
    batch(tree).map_err(|e| format!("FAIL independent batch contract: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATS: &str = "2,000 states generated, 1,234 distinct states found, 0 states left on queue.\nFinished in 1s";

    #[test]
    fn aib16_requires_complete_nonempty_clean_run() {
        let ok = format!("Model checking completed. No error has been found.\n{STATS}");
        assert!(confirmed(Some(0), &ok, None));
        for bad in [
            String::new(),
            STATS.to_owned(),
            ok.replace("1,234", "0"),
            ok.replace("1,234", "x123"),
            ok.replace("Finished in", "unfinished"),
            ok.replace("0 states left", "10 states left"),
            format!("{ok}\nError:"),
        ] {
            assert!(!confirmed(Some(0), &bad, None));
        }
        assert!(!confirmed(None, &ok, None));
        assert!(!confirmed(Some(12), &ok, None));
    }

    #[test]
    fn aib16_requires_exact_reachable_witness_and_exit() {
        for name in WITNESSES {
            let violation = format!("Error: Invariant {name} is violated.");
            let full = format!("{violation}\n{STATS}");
            assert!(confirmed(Some(12), &full, Some(name)));
            assert!(!confirmed(Some(0), &full, Some(name)));
            assert!(!confirmed(Some(12), &violation, Some(name)));
            assert!(!confirmed(Some(12), &full, Some("Other")));
            assert!(!confirmed(Some(12), &format!("prefix {full}"), Some(name)));
        }
    }

    #[test]
    fn aib16_requires_sealed_input_and_no_contract_path() {
        assert!(run(&["other".into(), "tree".into()]).is_ok());
        assert!(run(&["aib16".into(), "HEAD".into()]).is_err());
        assert!(run(&["aib16".into(), "0".repeat(40), "other".into()]).is_err());
    }
}
