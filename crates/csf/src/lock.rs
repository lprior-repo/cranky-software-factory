//! Freezes the approved specification. The lock lives outside the worktree, so an
//! implementer that edits the spec to fit its code gets caught.

use crate::parse::Verdict;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// What is frozen: named files below one root.
pub struct Lock<'a> {
    pub root: &'a Path,
    pub name: &'a str,
    pub files: Vec<PathBuf>,
}

fn fnv(seed: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(seed, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn digest(lock: &Lock) -> Result<String, String> {
    if lock.files.is_empty() {
        return Err("there is no specification to freeze".to_owned());
    }
    lock.files
        .iter()
        .map(|path| {
            let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
            let hash = fnv(0xcbf2_9ce4_8422_2325, &bytes);
            Ok(format!("{hash:016x} {} {}\n", bytes.len(), path.display()))
        })
        .collect()
}

fn path(lock: &Lock) -> Result<PathBuf, String> {
    let state =
        env::var("XDG_STATE_HOME").or_else(|_| env::var("HOME").map(|h| h + "/.local/state"));
    let root = fs::canonicalize(lock.root).map_err(|e| e.to_string())?;
    let key = fnv(0xcbf2_9ce4_8422_2325, root.to_string_lossy().as_bytes());
    let file = format!("csf/{key:016x}-{}.lock", lock.name);
    Ok(PathBuf::from(state.map_err(|e| e.to_string())?).join(file))
}

pub fn freeze(lock: &Lock) -> Verdict {
    let path = path(lock)?;
    fs::create_dir_all(path.parent().ok_or("bad lock path")?).map_err(|e| e.to_string())?;
    fs::write(&path, digest(lock)?).map_err(|e| e.to_string())?;
    Ok(format!("{} files frozen", lock.files.len()))
}

/// Any added, removed or edited file breaks the lock.
pub fn check(lock: &Lock) -> Verdict {
    let locked =
        fs::read_to_string(path(lock)?).map_err(|_| "the specification was never frozen")?;
    let now = digest(lock)?;
    let differs = |from: &str, other: &str| {
        from.lines()
            .filter(|line| !other.lines().any(|o| o == *line))
            .filter_map(|line| line.splitn(3, ' ').nth(2).map(str::to_owned))
            .collect::<Vec<_>>()
    };
    let mut changed = differs(&now, &locked);
    changed.extend(differs(&locked, &now));
    changed.sort();
    changed.dedup();
    if changed.is_empty() {
        Ok("specification unchanged since approval".to_owned())
    } else {
        Err(format!("changed after approval: {}", changed.join(", ")))
    }
}
