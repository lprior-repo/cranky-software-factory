use crate::parse::Verdict;
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
};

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

fn records(text: &str) -> Result<BTreeMap<&str, (&str, &str)>, String> {
    let mut files = BTreeMap::new();
    for line in text.lines() {
        let (hash, rest) = line.split_once(' ').ok_or("invalid specification record")?;
        let (size, file) = rest.split_once(' ').ok_or("invalid specification record")?;
        let name = match file.strip_prefix("./") {
            Some(path) if path.starts_with("specs/veil/") => path,
            _ => file,
        };
        if hash.len() != 16
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || size.parse::<u64>().is_err()
            || name.is_empty()
        {
            return Err("invalid specification record".to_owned());
        }
        if files.insert(name, (hash, size)).is_some() {
            return Err(format!("duplicate specification record: {name}"));
        }
    }
    Ok(files)
}

fn compare(approved: &str, current: &str) -> Verdict {
    let locked = records(approved)?;
    let now = records(current)?;
    let changed: BTreeSet<&str> = locked
        .keys()
        .chain(now.keys())
        .copied()
        .filter(|name| locked.get(name) != now.get(name))
        .collect();
    if changed.is_empty() {
        Ok("specification unchanged since approval".to_owned())
    } else {
        let paths = changed.into_iter().collect::<Vec<_>>().join(", ");
        Err(format!("changed after approval: {paths}"))
    }
}

pub fn check(lock: &Lock) -> Verdict {
    let locked =
        fs::read_to_string(path(lock)?).map_err(|_| "the specification was never frozen")?;
    compare(&locked, &digest(lock)?)
}

#[cfg(test)]
mod tests {
    use super::compare;

    #[test]
    fn a_veil_prefix_cannot_hide_other_changes() {
        let prior = "0123456789abcdef 10 ./specs/veil/item/A model.lean\n";
        let now = "0123456789abcdef 10 specs/veil/item/A model.lean\n";
        assert!(compare(prior, now).is_ok());
        for other in [
            now.replace(" 10 ", " 11 "),
            now.replace("item/", "other/"),
            now.replace("model", "model2"),
            format!("{now}{prior}"),
            format!("{now}broken\n"),
            format!("{now}0123456789abcdef 10 specs/veil/item/Extra.lean\n"),
            String::new(),
        ] {
            assert!(compare(prior, &other).is_err());
            assert!(compare(&other, now).is_err());
        }
    }
}
