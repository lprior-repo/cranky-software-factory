//! Clones the pinned source of every tool, so that one pull gives the exact code.

use crate::proc::{Output, Tool};
use std::{fs, path::Path, time::Duration};

const PINNED: &str = include_str!("../sources.tsv");

struct Source<'a> {
    name: &'a str,
    url: &'a str,
    commit: &'a str,
}

fn parse(table: &str) -> Result<Vec<Source<'_>>, String> {
    table
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| {
            let mut fields = line.split('\t');
            let (Some(name), Some(url), Some(commit)) =
                (fields.next(), fields.next(), fields.next())
            else {
                return Err(format!("sources.tsv: unreadable line `{line}`"));
            };
            let exact = commit.len() == 40 && commit.chars().all(|c| c.is_ascii_hexdigit());
            let safe = !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '-');
            if !exact || !safe || !url.starts_with("https://") {
                return Err(format!(
                    "sources.tsv: {name} needs a plain name, an https URL and a full commit"
                ));
            }
            Ok(Source { name, url, commit })
        })
        .collect()
}

/// Fetch everything into `root`. Local edits and local commits are never overwritten.
pub fn sync(root: &Path) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let root = fs::canonicalize(root).map_err(|e| e.to_string())?;
    let mut problems = Vec::new();
    for source in parse(PINNED)? {
        match place(&root, &source) {
            Ok(state) => println!("OK   {:<20} {} {state}", source.name, short(source.commit)),
            Err(why) => {
                println!("FAIL {:<20} {why}", source.name);
                problems.push(source.name);
            }
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(format!("not updated: {}", problems.join(", ")))
    }
}

fn short(commit: &str) -> &str {
    commit.get(..10).unwrap_or(commit)
}

fn place(root: &Path, source: &Source) -> Result<&'static str, String> {
    let dir = root.join(source.name);
    // Read-only calls skip the index refresh, as in `Change::git`; the
    // mutating ones (clone, checkout, fetch) keep the locks they need.
    let git = |cwd: &Path, args: &[&str], no_optional_locks: bool| -> Result<Output, String> {
        let logs = root.join(".logs");
        let tool = Tool {
            logs: &logs,
            log: source.name,
            cwd,
            limit: Duration::from_secs(1_800),
            no_optional_locks,
        };
        tool.run(&[&["git"], args].concat(), None)
    };
    let read = |cwd: &Path, args: &[&str]| git(cwd, args, true);
    let write = |cwd: &Path, args: &[&str]| git(cwd, args, false);
    let must = |args: &[&str]| {
        let out = read(&dir, args)?;
        out.ok
            .then_some(out.text)
            .ok_or_else(|| format!("git {} failed, see {}", args.join(" "), out.log.display()))
    };
    let must_write = |args: &[&str]| {
        let out = write(&dir, args)?;
        out.ok
            .then_some(out.text)
            .ok_or_else(|| format!("git {} failed, see {}", args.join(" "), out.log.display()))
    };
    if !dir.exists() {
        let out = write(
            root,
            &[
                "clone",
                "--quiet",
                "--filter=blob:none",
                "--no-checkout",
                source.url,
                source.name,
            ],
        )?;
        if !out.ok {
            return Err(format!("clone failed, see {}", out.log.display()));
        }
        must_write(&["checkout", "--quiet", "--detach", source.commit])?;
        return Ok("cloned");
    }
    if must(&["rev-parse", "HEAD"])?.trim() == source.commit {
        return Ok("already there");
    }
    if !must(&["status", "--porcelain"])?.trim().is_empty() {
        return Err("has local edits, left alone".to_owned());
    }
    if must(&["branch", "--remotes", "--contains", "HEAD"])?
        .trim()
        .is_empty()
    {
        return Err("has local commits, left alone".to_owned());
    }
    must_write(&["fetch", "--quiet", source.url, source.commit])?;
    must_write(&["checkout", "--quiet", "--detach", source.commit])?;
    Ok("updated")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_source_is_pinned_to_a_full_commit() {
        assert!(parse(PINNED).is_ok_and(|all| all.len() >= 9));
        assert!(parse("fabro\thttps://example.com/fabro\tmain").is_err());
        assert!(
            parse("../x\thttps://example.com/x\t0123456789012345678901234567890123456789").is_err()
        );
        assert!(parse("fabro").is_err());
    }
}
