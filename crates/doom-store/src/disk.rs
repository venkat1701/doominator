//! The few file operations the log needs, behind a trait so the simulator can
//! crash them at any point.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

pub trait Disk {
    fn read_all(&mut self) -> io::Result<Vec<u8>>;
    /// Write at the end. Nothing is guaranteed to survive until `sync`.
    fn append(&mut self, bytes: &[u8]) -> io::Result<()>;
    /// Return only once everything written so far would survive a power cut.
    fn sync(&mut self) -> io::Result<()>;
    fn truncate(&mut self, len: u64) -> io::Result<()>;
}

/// A real file, locked so that only one process can use it.
#[derive(Debug)]
pub struct FileDisk {
    file: File,
}

impl FileDisk {
    pub fn open(path: &Path) -> io::Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .truncate(false)
            .create(true)
            .open(path)?;
        file.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => io::Error::new(
                io::ErrorKind::ResourceBusy,
                "the log is in use by another process",
            ),
            TryLockError::Error(e) => e,
        })?;
        // A new file survives a power cut only once its folder is saved too.
        if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            // Windows has no way to ask for that.
            if cfg!(unix) {
                File::open(folder)?.sync_all()?;
            }
        }
        Ok(Self { file })
    }
}

impl Disk for FileDisk {
    fn read_all(&mut self) -> io::Result<Vec<u8>> {
        let mut bytes = vec![];
        self.file.seek(SeekFrom::Start(0))?;
        self.file.read_to_end(&mut bytes)?;
        Ok(bytes)
    }

    fn append(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.seek(SeekFrom::End(0))?;
        self.file.write_all(bytes)
    }

    fn sync(&mut self) -> io::Result<()> {
        // On macOS this is F_FULLFSYNC, which also empties the drive's cache.
        self.file.sync_all()
    }

    fn truncate(&mut self, len: u64) -> io::Result<()> {
        self.file.set_len(len)
    }
}
