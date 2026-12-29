//! Remembers the last answer to each question, so asking again costs almost
//! nothing. Every file here can be deleted at any time.

use crate::git::{Error, Repo};
use std::path::{Path, PathBuf};

pub struct Cache {
    dir: PathBuf,
}

/// Everything an answer depends on. The program itself is part of that, so an
/// update never reads what an older version wrote.
pub struct Key(blake3::Hasher);

impl Key {
    pub fn new() -> Self {
        let mut key = Self(blake3::Hasher::new());
        if let Ok(about) = std::env::current_exe().and_then(|path| path.metadata()) {
            key.add(crate::system::stamp(&about));
        }
        key
    }

    pub fn add(&mut self, part: impl AsRef<[u8]>) {
        let part = part.as_ref();
        self.0.update(&(part.len() as u64).to_le_bytes());
        self.0.update(part);
    }

    fn hex(&self) -> String {
        self.0.finalize().to_hex().to_string()
    }
}

impl Cache {
    pub fn new(repo: &Repo) -> Self {
        let dir = repo.private_dir().with_file_name("doom-cache");
        Self { dir }
    }

    pub fn get(&self, name: &str, key: &Key) -> Option<String> {
        let saved = std::fs::read_to_string(self.dir.join(name)).ok()?;
        let (known, answer) = saved.split_once('\n')?;
        (known == key.hex()).then(|| answer.to_owned())
    }

    /// Not being able to remember is no reason to fail.
    pub fn put(&self, name: &str, key: &Key, answer: &str) {
        let _ = std::fs::create_dir_all(&self.dir);
        let _ = save(
            &self.dir.join(name),
            format!("{}\n{answer}", key.hex()).as_bytes(),
        );
    }

    pub fn clear(&self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Replace a file completely or not at all, readable by this person alone.
pub fn save(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    replace(path, bytes, false)
}

/// The same, and make sure it survives a power cut.
pub fn save_for_good(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    replace(path, bytes, true)
}

fn replace(path: &Path, bytes: &[u8], for_good: bool) -> Result<(), Error> {
    let dir = path.parent().expect("always inside doominator's folders");
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    std::io::Write::write_all(&mut file, bytes)?;
    if for_good {
        file.as_file().sync_all()?;
    }
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}
