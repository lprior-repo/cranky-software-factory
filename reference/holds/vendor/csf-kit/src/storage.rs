//! The storage port and its two adapters: a real file and a faulty simulated disk.

use crate::rng::Rng;
use std::{
    fs::{File, OpenOptions},
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

pub trait Storage {
    fn read_all(&mut self) -> io::Result<Vec<u8>>;
    fn append(&mut self, bytes: &[u8]) -> io::Result<()>;
    fn sync(&mut self) -> io::Result<()>;
    fn truncate(&mut self, len: u64) -> io::Result<()>;
}

pub struct FileStorage(File);

impl FileStorage {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        // The directory entry must be durable before the first record is acknowledged.
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            File::open(parent)?.sync_all()?;
        }
        Ok(Self(file))
    }
}

impl Storage for FileStorage {
    fn read_all(&mut self) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        self.0.seek(SeekFrom::Start(0))?;
        self.0.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.0.seek(SeekFrom::End(0))?;
        self.0.write_all(bytes)
    }

    fn sync(&mut self) -> io::Result<()> {
        self.0.sync_data()
    }

    fn truncate(&mut self, len: u64) -> io::Result<()> {
        self.0.set_len(len)?;
        self.0.sync_data()
    }
}

/// Bytes survive a crash only once synced. Unsynced bytes may tear or rot.
#[derive(Clone, Debug, Default)]
pub struct SimDisk {
    durable: Vec<u8>,
    pending: Vec<u8>,
    /// The next sync fails and the caller must treat the node as crashed.
    pub fail_next_sync: bool,
}

/// What a crash did to the unsynced tail.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CrashEffect {
    pub lost: usize,
    pub kept: usize,
    pub corrupted: bool,
}

impl SimDisk {
    pub fn crash(&mut self, rng: &mut Rng) -> CrashEffect {
        let written = self.pending.len();
        let kept = usize::try_from(rng.below(written as u64 + 1)).unwrap_or(0);
        let mut tail: Vec<u8> = self.pending.drain(..).take(kept).collect();
        let corrupted = !tail.is_empty() && rng.chance(40);
        if corrupted {
            let at = usize::try_from(rng.below(tail.len() as u64)).unwrap_or(0);
            let bit = 1u8 << rng.below(8);
            if let Some(byte) = tail.get_mut(at) {
                *byte ^= bit;
            }
        }
        self.durable.append(&mut tail);
        self.fail_next_sync = false;
        CrashEffect {
            lost: written - kept,
            kept,
            corrupted,
        }
    }
}

impl Storage for SimDisk {
    fn read_all(&mut self) -> io::Result<Vec<u8>> {
        Ok(self.durable.iter().chain(&self.pending).copied().collect())
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.pending.extend_from_slice(bytes);
        Ok(())
    }

    fn sync(&mut self) -> io::Result<()> {
        if std::mem::take(&mut self.fail_next_sync) {
            return Err(io::Error::other("simulated sync failure"));
        }
        self.durable.append(&mut self.pending);
        Ok(())
    }

    fn truncate(&mut self, len: u64) -> io::Result<()> {
        let len = usize::try_from(len).map_err(io::Error::other)?;
        let mut all = self.read_all()?;
        all.truncate(len);
        self.durable = all;
        self.pending.clear();
        Ok(())
    }
}
