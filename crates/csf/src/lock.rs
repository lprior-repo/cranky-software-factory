//! Freezes the approved specification. The lock lives outside the worktree, so an
//! implementer that edits the spec to fit its code gets caught.

use crate::{gates::Slice, parse::Verdict};
use std::{env, fs, path::PathBuf};

const FROZEN: [&str; 6] =
    ["slice.md", "tla/Spec.tla", "tla/Spec.cfg", "tla/Export.tla", "tla/Export.cfg", "veil/Model.lean"];

fn fnv(seed: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(seed, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3))
}

fn digest(s: &Slice) -> Result<String, String> {
    FROZEN
        .iter()
        .map(|path| {
            let bytes = fs::read(s.dir.join(path)).map_err(|e| format!("{path}: {e}"))?;
            Ok(format!("{path} {:016x} {}\n", fnv(0xcbf2_9ce4_8422_2325, &bytes), bytes.len()))
        })
        .collect()
}

fn path(s: &Slice) -> Result<PathBuf, String> {
    let state = env::var("XDG_STATE_HOME").or_else(|_| env::var("HOME").map(|h| h + "/.local/state"));
    let root = fs::canonicalize(&s.root).map_err(|e| e.to_string())?;
    let key = fnv(0xcbf2_9ce4_8422_2325, root.to_string_lossy().as_bytes());
    Ok(PathBuf::from(state.map_err(|e| e.to_string())?).join(format!("csf/{key:016x}-{}.lock", s.name)))
}

pub fn freeze(s: &Slice) -> Verdict {
    let path = path(s)?;
    fs::create_dir_all(path.parent().ok_or("bad lock path")?).map_err(|e| e.to_string())?;
    fs::write(&path, digest(s)?).map_err(|e| e.to_string())?;
    Ok(format!("{} files frozen", FROZEN.len()))
}

pub fn check(s: &Slice) -> Verdict {
    let locked = fs::read_to_string(path(s)?).map_err(|_| "the specification was never frozen")?;
    let now = digest(s)?;
    let changed: Vec<&str> =
        now.lines().filter(|l| !locked.lines().any(|k| k == *l)).filter_map(|l| l.split(' ').next()).collect();
    if changed.is_empty() {
        Ok("specification unchanged since approval".to_owned())
    } else {
        Err(format!("changed after approval: {}", changed.join(", ")))
    }
}
