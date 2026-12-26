//! The base worktree that a package's tests are also run in.
//!
//! Only tests that already fail without the change are excused, so the base
//! commit has to be built somewhere. Every gate that needs it asks for the same
//! `.csf/base` path, which is why building it is a claim rather than a check.

use crate::{
    gates::{succeeded, MINUTE},
    proc::Output,
    repo::Change,
};
use std::{fs, io::ErrorKind, path::Path, time::Duration};

/// Inputs that git does not carry but base tests need.
const GENERATED: [&str; 2] = ["catalog", ".local/aws-models"];

/// The base worktree for `c`, built if need be, so `argv` can be run inside it.
pub fn build(c: &Change, argv: &[&str], package: &str) -> Result<Output, String> {
    let dir = c.base_dir()?;
    prepare(c, &dir)?;
    c.run_in(&dir, &format!("test-base-{package}"), 90 * MINUTE, argv)
}

/// Create the base worktree once, even when two gates start it together.
///
/// Two `git worktree add` calls into the same path race on the new worktree's
/// index lock, and the loser leaves a prunable `.git/worktrees/<name>1` entry
/// behind. A claim directory, created with `create_dir`, elects the one gate
/// that builds the tree; the other waits for the `.ready` file, then reads the
/// finished worktree. A dead claim is retried rather than waited on forever, so
/// a gate killed mid-build does not block every later one.
pub fn prepare(c: &Change, dir: &Path) -> Result<(), String> {
    if dir.join(".ready").is_file() {
        return Ok(());
    }
    if let Some(parent) = dir.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let claim = dir.with_extension("base.claim");
    // A builder that died leaves a half-made tree, and `worktree add` refuses a
    // path that exists. Clearing it is only safe once no live builder owns the
    // claim, so the counter guards the one case with no claim at all: a builder
    // that released its claim without marking the tree ready.
    let mut abandoned = 0;
    loop {
        // The claim is a directory whose only file is our pid. A plain file
        // would be observable while empty, and a waiter would steal it.
        if claim_once(&claim)? {
            // A builder can finish while we wait for the claim, so the tree may
            // be ready already. Building again would fail, because `worktree
            // add` refuses a path that exists.
            if dir.join(".ready").is_file() {
                let _ = fs::remove_dir_all(&claim);
                return Ok(());
            }
            return build_it(c, dir, &claim);
        }
        // The builder may have finished between our failed claim and here.
        if dir.join(".ready").is_file() {
            return Ok(());
        }
        if !claim.exists() {
            // Its builder released the claim without marking the tree ready, so
            // that attempt failed. Look again, and clear the wreckage only
            // after a few looks, so a builder releasing on success is not
            // mistaken for one that failed.
            abandoned += 1;
            if abandoned > 3 {
                let _ = fs::remove_dir_all(dir);
                abandoned = 0;
            }
            continue;
        }
        // A claim whose builder died must not block a later gate forever: steal
        // it, once the pid is readable and gone.
        if !claim_is_live(&claim.join("pid")) {
            let _ = fs::remove_dir_all(&claim);
            let _ = fs::remove_dir_all(dir);
            continue;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
}

/// True when this process took the claim. `create_dir` is atomic and fails when
/// the claim is there, so exactly one builder wins. The pid is written straight
/// after; a claim without one is treated as live, never stolen, because the
/// only window is the microseconds before that write.
fn claim_once(claim: &Path) -> Result<bool, String> {
    match fs::create_dir(claim) {
        Ok(()) => {
            fs::write(claim.join("pid"), std::process::id().to_string())
                .map_err(|e| e.to_string())?;
            Ok(true)
        }
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Ok(false),
        Err(e) => Err(e.to_string()),
    }
}

fn claim_is_live(claim: &Path) -> bool {
    match fs::read_to_string(claim) {
        // A claim that has no pid yet belongs to a builder that just won it.
        Err(e) if e.kind() == ErrorKind::NotFound => true,
        Err(_) => true,
        // A pid file being written can be read back empty or partial, so an
        // unparsable pid is a builder starting, not one that died. Only a pid
        // that parses and no longer runs makes the claim stale.
        Ok(text) => text.trim().parse::<i32>().ok().is_none_or(|pid| {
            pid > 0
                && std::process::Command::new("kill")
                    .arg("-0")
                    .arg(pid.to_string())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .status()
                    .is_ok_and(|status| status.success())
        }),
    }
}

fn build_it(c: &Change, dir: &Path, claim: &Path) -> Result<(), String> {
    let result = (|| -> Result<(), String> {
        c.add_worktree(dir)?;
        // Git does not carry generated inputs, and without them base tests fail
        // for the wrong reason, which would excuse a real new failure.
        for input in GENERATED
            .iter()
            .filter(|input| c.root().join(input).is_dir())
        {
            fs::create_dir_all(dir.join(input)).map_err(|e| e.to_string())?;
            let (from, to) = (format!("{input}/."), format!("{}/{}", dir.display(), input));
            let argv = ["cp", "-a", "--reflink=auto", &from, &to];
            succeeded(
                &c.run_in(c.root(), "base-inputs", 10 * MINUTE, &argv)?,
                "copying base inputs",
            )?;
        }
        fs::write(dir.join(".ready"), c.base().as_bytes()).map_err(|e| e.to_string())
    })();
    let _ = fs::remove_dir_all(claim);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repo::Change;
    use std::path::PathBuf;

    fn scratch(name: &str) -> PathBuf {
        std::env::temp_dir()
            .join(format!("csf-base-{name}-{}", std::process::id()))
            .join("main")
    }

    #[test]
    fn a_dead_claim_is_stolen_and_a_live_one_is_not() -> Result<(), String> {
        let root = scratch("claim");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let claim = root.with_extension("base.claim");
        fs::create_dir(&claim).map_err(|e| e.to_string())?;
        let pid = claim.join("pid");
        fs::write(&pid, std::process::id().to_string()).map_err(|e| e.to_string())?;
        assert!(claim_is_live(&pid), "this process is live");
        fs::write(&pid, "999999999").map_err(|e| e.to_string())?;
        assert!(!claim_is_live(&pid), "no such process");
        fs::write(&pid, "not a pid").map_err(|e| e.to_string())?;
        // A pid file being written can be read back empty or partial, so an
        // unparsable pid is a builder starting, not one that died. Stealing
        // that claim would let two builders run at once.
        assert!(claim_is_live(&pid), "a pid being written is live");
        fs::write(&pid, "").map_err(|e| e.to_string())?;
        assert!(claim_is_live(&pid), "an empty pid is live");
        fs::remove_file(&pid).map_err(|e| e.to_string())?;
        assert!(claim_is_live(&pid), "a claim being written is live");
        let _ = fs::remove_dir_all(claim.parent().unwrap_or(&claim));
        Ok(())
    }

    #[test]
    fn two_gates_build_the_base_worktree_once() -> Result<(), String> {
        let root = scratch("race");
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let git = |args: &[&str]| -> Result<String, String> {
            std::process::Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(args)
                .output()
                .map_err(|e| e.to_string())
                .and_then(|out| {
                    out.status
                        .success()
                        .then_some(out.stdout)
                        .ok_or_else(|| String::from_utf8_lossy(&out.stderr).into_owned())
                })
                .map(|stdout| String::from_utf8_lossy(&stdout).trim().to_owned())
        };
        git(&["init", "-q"])?;
        fs::write(root.join("f.txt"), "base\n").map_err(|e| e.to_string())?;
        git(&["add", "."])?;
        git(&["commit", "-qm", "base"])?;
        let c = Change::fixture(root.clone(), git(&["rev-parse", "HEAD"])?);
        let dir = c.base_dir()?;
        let (a, b) = std::thread::scope(|s| {
            let a = s.spawn(|| prepare(&c, &dir));
            let b = s.spawn(|| prepare(&c, &dir));
            let (a, b) = (a.join(), b.join());
            (
                a.unwrap_or_else(|_| Err("first gate panicked".to_owned())),
                b.unwrap_or_else(|_| Err("second gate panicked".to_owned())),
            )
        });
        let evidence = fs::read_dir(root.join(".csf/logs/race"))
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| {
                        let text = fs::read_to_string(entry.path()).unwrap_or_default();
                        format!("{}: {text}", entry.path().display())
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        assert!(a.is_ok(), "{:?}\n{evidence}", a.err());
        assert!(b.is_ok(), "{:?}\n{evidence}", b.err());
        assert!(
            dir.join(".ready").is_file(),
            "the worktree was marked ready"
        );
        assert!(
            !dir.with_extension("base.claim").exists(),
            "the claim is released"
        );
        let _ = fs::remove_dir_all(root.parent().unwrap_or(&root));
        Ok(())
    }
}
