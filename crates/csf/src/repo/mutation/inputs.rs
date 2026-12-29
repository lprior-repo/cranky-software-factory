use super::{Change, Output};
use std::{
    env, fs,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Command,
};

const MODELS: &str = ".local/aws-models";

pub(in crate::repo) struct Inputs(Option<PathBuf>);

impl Drop for Inputs {
    fn drop(&mut self) {
        if let Some(root) = &self.0 {
            let _ = fs::remove_dir_all(root);
        }
    }
}

impl Inputs {
    pub(in crate::repo) fn prepare(c: &Change) -> Result<Self, String> {
        let root = c.root.canonicalize().map_err(|e| e.to_string())?;
        let link = git(&root, &["ls-tree", &c.base, "--", MODELS])?;
        let indexed = git(&root, &["ls-files", "--stage", "--", MODELS])?;
        if link.is_empty()
            && indexed.is_empty()
            && !root.join(MODELS).try_exists().map_err(|e| e.to_string())?
        {
            return Ok(Self(None));
        }
        let pin = link
            .strip_prefix("160000 commit ")
            .and_then(|s| s.strip_suffix("\t.local/aws-models\n"))
            .ok_or("missing base gitlink for .local/aws-models")?;
        if indexed != format!("160000 {pin} 0\t{MODELS}\n") {
            return Err(".local/aws-models index differs from base pin".into());
        }
        let source = root.join(MODELS);
        let pointer = checked(&root, Path::new(".local/aws-models/.git"))?;
        let metadata = checked(&root, Path::new(".git/modules/.local/aws-models"))?;
        if !pointer.is_file()
            || fs::read_to_string(pointer)
                .map_err(|e| e.to_string())?
                .trim_end()
                != "gitdir: ../../.git/modules/.local/aws-models"
            || !metadata.is_dir()
        {
            return Err("invalid .local/aws-models Git pointer".into());
        }
        for file in ["HEAD", "config", "objects", "refs"] {
            checked(&metadata, Path::new(file))?;
        }
        for file in [
            "commondir",
            "objects/info/alternates",
            "objects/info/http-alternates",
        ] {
            match metadata.join(file).symlink_metadata() {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                _ => return Err("external .local/aws-models Git storage".into()),
            }
        }
        if head(&source)? != pin {
            return Err(".local/aws-models HEAD differs from base pin".into());
        }
        let parent = env::var_os("CSF_MUTATION_STAGE_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(env::temp_dir);
        if !parent.is_absolute() {
            return Err("CSF_MUTATION_STAGE_DIR must be absolute".into());
        }
        let parent = parent
            .canonicalize()
            .map_err(|e| format!("mutation storage: {e}"))?;
        if parent.starts_with(&root) {
            return Err("mutation staging must be outside the source tree".into());
        }
        let scratch = parent.join(format!("csf-mutants-{}", std::process::id()));
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&scratch)
            .map_err(|e| format!("private mutation directory: {e}"))?;
        let guard = Self(Some(scratch.clone()));
        copy_workspace(c, &root, &scratch)?;
        let lock = scratch.join("models.lock");
        if lock.is_file() || !git(&root, &["ls-tree", &c.base, "--", "models.lock"])?.is_empty() {
            let text = fs::read_to_string(lock).map_err(|e| e.to_string())?;
            let pins: Vec<_> = text
                .lines()
                .filter_map(|s| s.trim().strip_prefix("aws-models:").map(str::trim))
                .collect();
            if pins != [pin] {
                return Err("models.lock differs from .local/aws-models base pin".into());
            }
        }
        materialize(&metadata, &source, &scratch.join(MODELS), pin)?;
        Ok(guard)
    }

    pub(in crate::repo) fn run(
        &self,
        c: &Change,
        log: &str,
        limit: u64,
        mut argv: Vec<String>,
    ) -> Result<Output, String> {
        if self.0.is_some() {
            argv.insert(2, "--copy-vcs=true".into());
            if let Some(at) = argv.iter().position(|arg| arg == "--baseline") {
                *argv.get_mut(at + 1).ok_or("missing baseline mode")? = "run".into();
            }
        }
        let argv: Vec<_> = argv.iter().map(String::as_str).collect();
        c.exec(log, self.0.as_ref().unwrap_or(&c.root), limit, &argv)
    }
}

fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let mut command = Command::new("timeout");
    for (key, _) in env::vars_os() {
        if key.as_encoded_bytes().starts_with(b"GIT_") {
            command.env_remove(key);
        }
    }
    let out = command
        .current_dir(dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_NO_LAZY_FETCH", "1")
        .args([
            "--kill-after=10",
            "300",
            "git",
            "--no-optional-locks",
            "--no-replace-objects",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
        ])
        .args(args)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!(
            "mutation input git {} failed in {}",
            args.first().unwrap_or(&""),
            dir.display()
        ));
    }
    String::from_utf8(out.stdout).map_err(|_| "non-UTF8 mutation inputs".into())
}

fn head(dir: &Path) -> Result<String, String> {
    Ok(git(dir, &["rev-parse", "--verify", "HEAD^{commit}"])?
        .trim()
        .to_owned())
}

fn checked(root: &Path, relative: &Path) -> Result<PathBuf, String> {
    if relative
        .components()
        .any(|part| !matches!(part, std::path::Component::Normal(_)))
    {
        return Err("invalid relative mutation input".into());
    }
    let path = root.join(relative);
    let resolved = path
        .canonicalize()
        .map_err(|e| format!("mutation input {}: {e}", relative.display()))?;
    if path != resolved || !resolved.starts_with(root) {
        return Err(format!("unsafe mutation input {}", relative.display()));
    }
    Ok(path)
}

fn copy_workspace(c: &Change, root: &Path, dest: &Path) -> Result<(), String> {
    let files = git(root, &["ls-files", "-z", "--cached"])?;
    let paths: super::Names = files
        .split_terminator('\0')
        .map(str::to_owned)
        .chain(c.files.iter().cloned())
        .collect();
    for name in &paths {
        let path = Path::new(name);
        if path.starts_with(".local")
            || path.starts_with(".csf")
            || path.starts_with("catalog")
            || path.starts_with("target")
            || name == ".gitmodules"
            || c.removed.contains(name)
        {
            continue;
        }
        copy_file(root, dest, path)?;
    }
    if root
        .join("catalog")
        .try_exists()
        .map_err(|e| e.to_string())?
    {
        copy_catalog(root, dest, Path::new("catalog"))?;
    }
    for name in c.files.iter().filter(|name| {
        name.ends_with(".rs") && (name.starts_with("crates/") || name.starts_with("src/"))
    }) {
        if !dest.join(name).is_file() {
            return Err(format!("missing mutation source: {name}"));
        }
    }
    Ok(())
}

fn copy_catalog(root: &Path, dest: &Path, path: &Path) -> Result<(), String> {
    for entry in fs::read_dir(checked(root, path)?).map_err(|e| e.to_string())? {
        let entry = entry.map_err(|e| e.to_string())?;
        let child = path.join(entry.file_name());
        if entry.file_name().as_encoded_bytes().starts_with(b".") {
            return Err("unexpected hidden input in catalog".into());
        }
        if entry.file_type().map_err(|e| e.to_string())?.is_dir() {
            copy_catalog(root, dest, &child)?;
        } else {
            copy_file(root, dest, &child)?;
        }
    }
    Ok(())
}

fn copy_file(root: &Path, dest: &Path, path: &Path) -> Result<(), String> {
    let source = checked(root, path)?;
    if !source.is_file()
        || path.iter().any(|p| {
            matches!(
                p.to_str(),
                Some(".git" | ".env" | ".aws" | "credentials" | "credentials.toml")
            )
        })
    {
        return Err(format!("unsafe mutation input {}", path.display()));
    }
    let target = dest.join(path);
    fs::create_dir_all(target.parent().ok_or("invalid mutation path")?)
        .map_err(|e| e.to_string())?;
    fs::copy(source, target).map_err(|e| format!("copy {}: {e}", path.display()))?;
    Ok(())
}

fn materialize(metadata: &Path, source: &Path, dest: &Path, pin: &str) -> Result<(), String> {
    fs::create_dir_all(dest).map_err(|e| e.to_string())?;
    git(dest, &["init", "--quiet", "--template="])?;
    git(
        dest,
        &[
            "fetch",
            "--depth=1",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-recurse-submodules",
            metadata.to_str().ok_or("invalid model path")?,
            pin,
        ],
    )?;
    let tree = git(dest, &["ls-tree", "-rz", pin])?;
    if tree.is_empty()
        || tree
            .split_terminator('\0')
            .any(|row| !row.starts_with("100644 blob ") && !row.starts_with("100755 blob "))
    {
        return Err("empty or unsafe .local/aws-models tree".into());
    }
    git(dest, &["checkout", "--detach", pin])?;
    if head(dest)? != pin {
        return Err("copied .local/aws-models differs from base pin".into());
    }
    git(
        dest,
        &[
            "--work-tree",
            source.to_str().ok_or("invalid model source")?,
            "diff",
            "--quiet",
            "--no-ext-diff",
            "HEAD",
            "--",
        ],
    )
    .map_err(|_| "missing or modified .local/aws-models files".to_owned())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r1_only_verified_model_objects_reach_private_mutation_inputs() -> Result<(), String> {
        let root = env::temp_dir().join(format!("csf-pin-test-{}", std::process::id()));
        fs::create_dir(&root).map_err(|e| e.to_string())?;
        let _cleanup = Inputs(Some(root.clone()));
        git(&root, &["init", "--template="])?;
        let models = root.join(MODELS);
        fs::create_dir_all(&models).map_err(|e| e.to_string())?;
        git(&models, &["init", "--template="])?;
        let commit = |dir: &Path| {
            git(
                dir,
                &[
                    "-c",
                    "user.name=Test",
                    "-c",
                    "user.email=test@example.invalid",
                    "commit",
                    "-qm",
                    "fixture",
                ],
            )
        };
        let write =
            |path: &str, text: &str| fs::write(root.join(path), text).map_err(|e| e.to_string());
        write(".local/aws-models/model", "input")?;
        git(&models, &["add", "model"])?;
        commit(&models)?;
        let pin = head(&models)?;
        write("models.lock", &format!("aws-models: {pin}"))?;
        write(
            ".gitmodules",
            "[submodule \".local/aws-models\"]\npath = .local/aws-models\nurl = unused\n",
        )?;
        git(&root, &["add", "."])?;
        commit(&root)?;
        git(&root, &["submodule", "absorbgitdirs"])?;
        git(&models, &["config", "remote.origin.url", "private"])?;
        write(".local/aws-models/private", "private")?;
        let mut c = Change::fixture(root.clone(), head(&root)?);
        fs::create_dir(root.join("src")).map_err(|e| e.to_string())?;
        write("src/decision.rs", "pub fn decide() {}")?;
        c.files.push("src/decision.rs".into());
        let prepared = Inputs::prepare(&c)?;
        let sandbox = prepared.0.as_ref().ok_or("missing sandbox")?;
        assert!(!sandbox.join(".git").exists());
        assert!(sandbox.join("src/decision.rs").is_file());
        let nested = sandbox.join(MODELS);
        assert_eq!(head(&nested)?, pin);
        assert!(git(&nested, &["remote"])?.is_empty());
        assert!(!nested.join("private").exists());
        assert!(nested.join("model").is_file());
        drop(prepared);
        c.files.push("src/missing.rs".into());
        assert!(Inputs::prepare(&c).is_err_and(|e| e.contains("src/missing.rs")));
        c.files.pop();
        write(".local/aws-models/model", "modified")?;
        assert!(Inputs::prepare(&c).is_err());
        write(".local/aws-models/.git", "gitdir: /outside")?;
        assert!(Inputs::prepare(&c).is_err());
        Ok(())
    }
}
