//! Scaffolds a slice, in a new project or inside an existing repository.
//! The template is embedded, so an installed `csf` needs nothing else.

use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::Path,
};

type Files = &'static [(&'static str, &'static str)];

/// Embed files by their path below a directory.
macro_rules! embed {
    ($base:literal: $($path:literal),+ $(,)?) => {
        &[$(($path, include_str!(concat!("../../../", $base, "/", $path)))),+]
    };
}

const MANIFEST: &str = include_str!("../../../template/Cargo.toml");
const WORKSPACE: Files = &[
    ("Cargo.toml", MANIFEST),
    (".gitignore", include_str!("../../../template/.gitignore")),
];

const SLICE: Files = embed!("template/slices/slice-name":
    ".gitignore",
    "slice.md",
    "tla/Spec.tla",
    "tla/Spec.cfg",
    "tla/Export.tla",
    "tla/Export.cfg",
    "veil/Model.lean",
    "core/Cargo.toml",
    "core/src/lib.rs",
    "core/src/guards.rs",
    "core/src/proofs.rs",
    "core/tests/behaviour.rs",
    "app/Cargo.toml",
    "app/src/lib.rs",
    "app/src/main.rs",
    "flux/Cargo.toml",
    "flux/src/lib.rs",
    "fuzz/Cargo.toml",
    "fuzz/fuzz_targets/machine.rs",
);

/// The kit is embedded, so the vendor check can tell an edited shell apart.
pub const KIT: Files = embed!("crates/csf-kit":
    "src/cli.rs",
    "src/fuzz.rs",
    "src/lib.rs",
    "src/machine.rs",
    "src/node.rs",
    "src/rng.rs",
    "src/row.rs",
    "src/sim.rs",
    "src/storage.rs",
    "src/tcp.rs",
    "src/twin.rs",
    "src/wal.rs",
    "tests/kit.rs",
    "Cargo.toml",
);

/// The kit is formatted upstream, so the host's rustfmt settings must not judge it.
const KIT_RUSTFMT: &str = "disable_all_formatting = true\n";

/// Names that Cargo refuses for a binary, or that hide a crate the build needs.
const RESERVED: [&str; 8] = [
    "alloc",
    "build",
    "core",
    "csf-kit",
    "deps",
    "examples",
    "incremental",
    "std",
];

/// Create `slices/<name>` below `root`, plus the workspace files that are missing.
/// Existing files are never changed, so it is safe to run this again.
pub fn slice(root: &Path, name: &str) -> Result<String, String> {
    check_name(name)?;
    let had_manifest = root.join("Cargo.toml").exists();
    let dir = root.join("slices").join(name);
    let mut tally = Tally::default();

    for (path, text) in WORKSPACE {
        tally.create(&root.join(path), text)?;
    }
    let kit = root.join("vendor/csf-kit");
    if !kit.join("Cargo.toml").exists() {
        tally.create(&kit.join("rustfmt.toml"), KIT_RUSTFMT)?;
        for (path, text) in KIT {
            tally.create(&kit.join(path), text)?;
        }
    }
    for (path, text) in SLICE {
        tally.create(&dir.join(path), &fill(text, name))?;
    }

    let mut report = format!(
        "slices/{name}: {} files created, {} already there",
        tally.created, tally.kept
    );
    if had_manifest {
        report += &advice(root, name)?;
    }
    report += &format!("\nNext: write the requirements in slices/{name}/slice.md");
    Ok(report)
}

fn check_name(name: &str) -> Result<(), String> {
    let plain = name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    if !plain {
        return Err(format!(
            "bad slice name `{name}`: use lowercase letters, digits and hyphens, starting with a letter"
        ));
    }
    if RESERVED.contains(&name) {
        return Err(format!(
            "slice name `{name}` clashes with Cargo or Rust, choose another"
        ));
    }
    Ok(())
}

fn fill(text: &str, name: &str) -> String {
    text.replace("slice-name", name)
        .replace("slice_name", &name.replace('-', "_"))
}

#[derive(Default)]
struct Tally {
    created: usize,
    kept: usize,
}

impl Tally {
    /// Create a file, or leave the one that is there. `create_new` makes that atomic.
    fn create(&mut self, path: &Path, text: &str) -> Result<(), String> {
        let explain = |e: std::io::Error| format!("{}: {e}", path.display());
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(explain)?;
        }
        match File::options().write(true).create_new(true).open(path) {
            Ok(mut file) => {
                self.created += 1;
                file.write_all(text.as_bytes()).map_err(explain)
            }
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                self.kept += 1;
                Ok(())
            }
            Err(e) => Err(explain(e)),
        }
    }
}

/// What the owner of an existing repository still has to add by hand.
fn advice(root: &Path, name: &str) -> Result<String, String> {
    let read = |path: &str| fs::read_to_string(root.join(path)).map_err(|e| format!("{path}: {e}"));
    let (manifest, ignored) = (read("Cargo.toml")?, read(".gitignore")?);
    let mut advice = String::new();

    let members: Vec<String> = [
        ("slices/*/core", format!("slices/{name}/core")),
        ("slices/*/app", format!("slices/{name}/app")),
        ("vendor/csf-kit", "vendor/csf-kit".to_owned()),
    ]
    .iter()
    .filter(|(glob, exact)| {
        ![*glob, exact.as_str()]
            .iter()
            .any(|m| manifest.contains(&format!("\"{m}\"")))
    })
    .map(|(glob, _)| format!("\"{glob}\""))
    .collect();
    if !members.is_empty() {
        advice += &format!(
            "\nCargo.toml: add to `members` under [workspace]:\n  {}",
            members.join(", ")
        );
    }

    let lints = missing_lints(&manifest);
    if !lints.is_empty() {
        advice += &format!("\nCargo.toml: add these lints, which every slice inherits:{lints}");
    }

    for dir in [".csf", "target"] {
        if !ignored
            .lines()
            .any(|line| line.trim().trim_matches('/') == dir)
        {
            advice += &format!("\n.gitignore: add this line:\n  {dir}/");
        }
    }
    Ok(advice)
}

/// Lint lines of the template manifest that `manifest` lacks, below their headings.
fn missing_lints(manifest: &str) -> String {
    let squash = |line: &str| line.split_whitespace().collect::<String>();
    let present: Vec<String> = manifest.lines().map(squash).collect();
    let mut heading = None;
    let mut missing = String::new();
    for line in MANIFEST.lines() {
        if line.starts_with('[') {
            heading = line.starts_with("[workspace.lints").then_some(line);
        } else if !line.is_empty() && !present.contains(&squash(line)) {
            if let Some(table) = heading {
                if !missing.contains(table) {
                    missing += &format!("\n  {table}");
                }
                missing += &format!("\n  {line}");
            }
        }
    }
    missing
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    type Checked = Result<(), String>;

    /// A directory that disappears when the test ends, even a failing one.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(test: &str) -> Result<Self, String> {
            let dir = std::env::temp_dir().join(format!("csf-new-{}-{test}", std::process::id()));
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            Ok(Self(dir))
        }

        fn read(&self, path: &str) -> Result<String, String> {
            fs::read_to_string(self.0.join(path)).map_err(|e| format!("{path}: {e}"))
        }

        fn write(&self, path: &str, text: &str) -> Checked {
            fs::write(self.0.join(path), text).map_err(|e| format!("{path}: {e}"))
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Every file below `dir`, relative to it, skipping build output.
    fn files(dir: &Path, below: &str) -> Result<Vec<String>, String> {
        let mut found = Vec::new();
        for entry in fs::read_dir(dir.join(below)).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = if below.is_empty() {
                name.clone()
            } else {
                format!("{below}/{name}")
            };
            if entry.path().is_dir() {
                if name != "target" {
                    found.extend(files(dir, &path)?);
                }
            } else if name != "Cargo.lock" {
                found.push(path);
            }
        }
        found.sort();
        Ok(found)
    }

    fn embedded(set: Files) -> Vec<String> {
        let mut paths: Vec<String> = set.iter().map(|(path, _)| (*path).to_owned()).collect();
        paths.sort();
        paths
    }

    #[test]
    fn every_template_and_kit_file_is_embedded() -> Checked {
        let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert_eq!(
            files(&repo.join("template/slices/slice-name"), "")?,
            embedded(SLICE)
        );
        assert_eq!(files(&repo.join("crates/csf-kit"), "")?, embedded(KIT));
        Ok(())
    }

    #[test]
    fn an_empty_directory_becomes_a_project() -> Checked {
        let dir = Scratch::new("empty")?;
        let report = slice(&dir.0, "gift-cards")?;
        assert!(!report.contains(": add"), "{report}");
        assert!(dir.read("Cargo.toml")?.contains("slices/*/core"));
        assert!(dir
            .read("vendor/csf-kit/src/lib.rs")?
            .contains("pub use machine::Machine"));
        assert!(dir
            .read("slices/gift-cards/app/Cargo.toml")?
            .contains("name = \"gift-cards\""));
        assert!(dir
            .read("slices/gift-cards/app/src/main.rs")?
            .contains("gift_cards_app::Slice"));
        for path in files(&dir.0, "")? {
            let text = dir.read(&path)?;
            assert!(
                !text.contains("slice-name") && !text.contains("slice_name"),
                "{path}"
            );
        }
        Ok(())
    }

    #[test]
    fn running_again_changes_nothing() -> Checked {
        let dir = Scratch::new("again")?;
        slice(&dir.0, "one")?;
        dir.write("slices/one/slice.md", "mine")?;
        dir.write("vendor/csf-kit/src/lib.rs", "mine")?;
        assert!(slice(&dir.0, "one")?.contains(": 0 files created"));
        assert_eq!(dir.read("slices/one/slice.md")?, "mine");
        slice(&dir.0, "two")?;
        assert_eq!(dir.read("vendor/csf-kit/src/lib.rs")?, "mine");
        Ok(())
    }

    #[test]
    fn an_existing_repository_keeps_its_files_and_gets_advice() -> Checked {
        let dir = Scratch::new("existing")?;
        dir.write("Cargo.toml", "[workspace]\nmembers = [\"crates/a\"]\n")?;
        dir.write(".gitignore", "target\n")?;
        let report = slice(&dir.0, "one")?;
        assert_eq!(
            dir.read("Cargo.toml")?,
            "[workspace]\nmembers = [\"crates/a\"]\n"
        );
        assert_eq!(dir.read(".gitignore")?, "target\n");
        for line in [
            "\"slices/*/core\", \"slices/*/app\", \"vendor/csf-kit\"",
            "[workspace.lints.rust]",
            "[workspace.lints.clippy]",
            "unwrap_used = \"deny\"",
            "  .csf/",
        ] {
            assert!(report.contains(line), "no `{line}` in {report}");
        }
        assert!(!report.contains("  target/"), "{report}");
        Ok(())
    }

    #[test]
    fn advice_covers_only_what_is_missing() -> Checked {
        let dir = Scratch::new("partial")?;
        let whole = MANIFEST
            .replace("slices/*/core", "slices/one/core")
            .replace("panic = \"deny\"", "panic=\"deny\"");
        dir.write("Cargo.toml", &whole)?;
        dir.write(".gitignore", "/.csf\n/target/\n")?;
        assert!(!slice(&dir.0, "one")?.contains(": add"));
        dir.write("Cargo.toml", &whole.replace("unwrap_used", "other"))?;
        let report = slice(&dir.0, "one")?;
        assert!(
            report.contains("unwrap_used") && !report.contains("indexing_slicing"),
            "{report}"
        );
        Ok(())
    }

    #[test]
    fn bad_names_create_nothing() -> Checked {
        let dir = Scratch::new("names")?;
        for name in [
            "", "-a", "1a", "A", "a_b", "a/b", "../a", "a b", "é", "core", "build",
        ] {
            assert!(slice(&dir.0, name).is_err(), "accepted `{name}`");
        }
        assert!(files(&dir.0, "")?.is_empty());
        Ok(())
    }
}
