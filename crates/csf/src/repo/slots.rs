use std::{env, fs::File};

pub(super) fn acquire() -> Result<Option<File>, String> {
    let Some(dir) = env::var_os("CSF_MUTATION_SLOTS_DIR") else {
        return Ok(None);
    };
    #[cfg(target_os = "linux")]
    {
        linux::wait(dir.as_ref(), std::time::Duration::from_secs(180 * 60))
            .map(Some)
            .map_err(|e| format!("CSF_MUTATION_SLOTS_DIR {dir:?}: {e}"))
    }
    #[cfg(not(target_os = "linux"))]
    Err(format!("CSF_MUTATION_SLOTS_DIR {dir:?} requires Linux"))
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        fs::{self, File, TryLockError},
        io,
        os::{
            fd::AsRawFd,
            unix::fs::{MetadataExt, OpenOptionsExt},
        },
        path::{Component, Path, PathBuf},
        thread,
        time::{Duration, Instant},
    };

    const O_DIRECTORY: i32 = 0o200000;
    const O_NOFOLLOW: i32 = 0o400000;
    const O_NONBLOCK: i32 = 0o4000;

    fn pinned(dir: &File) -> PathBuf {
        PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd()))
    }

    fn directory(path: &Path, uid: u32) -> io::Result<File> {
        let mut parts = path.components();
        if parts.next() != Some(Component::RootDir) {
            return Err(io::Error::other("expected an absolute directory"));
        }
        let mut dir = File::open("/")?;
        for part in parts {
            let Component::Normal(name) = part else {
                return Err(io::Error::other("invalid directory component"));
            };
            dir = File::options()
                .read(true)
                .custom_flags(O_DIRECTORY | O_NOFOLLOW)
                .open(pinned(&dir).join(name))?;
        }
        let meta = dir.metadata()?;
        if path == Path::new("/") || meta.uid() != uid || meta.mode() & 0o022 != 0 {
            return Err(io::Error::other(
                "expected a user-owned directory without group or other write access",
            ));
        }
        Ok(dir)
    }

    fn slot(dir: &File, uid: u32, name: &str) -> io::Result<File> {
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .custom_flags(O_NOFOLLOW | O_NONBLOCK)
            .open(pinned(dir).join(name))?;
        let meta = file.metadata()?;
        if !meta.is_file() || meta.uid() != uid || meta.nlink() != 1 || meta.mode() & 0o022 != 0 {
            return Err(io::Error::other(format!("unsafe mutation slot {name}")));
        }
        Ok(file)
    }

    pub(super) fn wait(path: &Path, limit: Duration) -> io::Result<File> {
        let uid = fs::metadata("/proc/self")?.uid();
        let dir = directory(path, uid)?;
        let slots = [slot(&dir, uid, "0.lock")?, slot(&dir, uid, "1.lock")?];
        let start = Instant::now();
        let mut report = Duration::ZERO;
        loop {
            for file in &slots {
                match file.try_lock() {
                    Ok(()) => return file.try_clone(),
                    Err(TryLockError::WouldBlock) => (),
                    Err(TryLockError::Error(e)) => return Err(e),
                }
            }
            let elapsed = start.elapsed();
            if elapsed >= limit {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "timed out waiting for a mutation slot",
                ));
            }
            if elapsed >= report {
                println!(
                    "  .. waiting for a mutation slot (2 busy, {}s elapsed)",
                    elapsed.as_secs()
                );
                report = elapsed + Duration::from_secs(30);
            }
            thread::sleep(Duration::from_secs(1).min(limit - elapsed));
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::linux::wait;
    use std::{
        env, fs, io,
        os::unix::fs::{symlink, DirBuilderExt, PermissionsExt},
        path::PathBuf,
        process,
        time::Duration,
    };

    fn fixture(label: &str) -> io::Result<PathBuf> {
        let path = env::temp_dir()
            .canonicalize()?
            .join(format!("csf-slots-{}-{label}", process::id()));
        fs::DirBuilder::new().mode(0o700).create(&path)?;
        Ok(path)
    }

    #[test]
    fn mutation_slots_limit_processes_and_recover() -> io::Result<()> {
        const CHILD: &str = "CSF_TEST_MUTATION_SLOT_CHILD";
        if let Some(dir) = env::var_os(CHILD) {
            assert_eq!(
                wait(dir.as_ref(), Duration::ZERO).err().map(|e| e.kind()),
                Some(io::ErrorKind::TimedOut)
            );
            println!("third mutation slot denied");
            return Ok(());
        }
        let path = fixture("limit")?;
        let first = wait(&path, Duration::ZERO)?;
        let second = wait(&path, Duration::ZERO)?;
        let child = process::Command::new(env::current_exe()?)
            .args(["mutation_slots_limit_processes_and_recover", "--nocapture"])
            .env(CHILD, &path)
            .output()?;
        assert!(
            child.status.success()
                && String::from_utf8_lossy(&child.stdout).contains("third mutation slot denied"),
            "{child:?}"
        );
        drop(first);
        let replacement = wait(&path, Duration::ZERO)?;
        assert_eq!(
            wait(&path, Duration::ZERO).err().map(|e| e.kind()),
            Some(io::ErrorKind::TimedOut)
        );
        drop((second, replacement));
        fs::remove_dir_all(path)
    }

    #[test]
    fn mutation_slots_reject_unsafe_paths_even_with_a_free_slot() -> io::Result<()> {
        let path = fixture("unsafe")?;
        let dir = path.join("slots");
        fs::DirBuilder::new().mode(0o700).create(&dir)?;
        let alias = path.join("alias");
        symlink(&path, &alias)?;
        assert!(wait(&alias.join("slots"), Duration::ZERO).is_err());
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o720))?;
        assert!(wait(&dir, Duration::ZERO).is_err());
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
        let target = path.join("target");
        symlink(&target, dir.join("1.lock"))?;
        assert!(wait(&dir, Duration::ZERO).is_err());
        assert!(!target.try_exists()?);
        fs::remove_dir_all(path)
    }
}
