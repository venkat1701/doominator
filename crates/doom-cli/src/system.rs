//! What differs between operating systems, kept in one place.

use crate::git::Error;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Between folders in a list of them, as Git reads it.
pub const LIST: &str = if cfg!(windows) { ";" } else { ":" };

pub fn home() -> Result<PathBuf, Error> {
    std::env::home_dir()
        .filter(|home| home.is_absolute())
        .ok_or_else(|| Error::Refused("your home folder could not be found".into()))
}

/// Let nobody else open this file or folder. Windows already keeps what is in
/// a person's own folder from other people.
#[cfg_attr(windows, expect(clippy::unnecessary_wraps))]
pub fn only_mine(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if path.is_dir() { 0o700 } else { 0o600 };
        std::fs::set_permissions(path, PermissionsExt::from_mode(mode))?;
    }
    #[cfg(windows)]
    let _ = path;
    Ok(())
}

/// Changes whenever the file does, without reading it.
pub fn stamp(about: &Metadata) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        format!(
            "{} {} {} {}.{} {}.{}",
            about.ino(),
            about.mode(),
            about.size(),
            about.mtime(),
            about.mtime_nsec(),
            about.ctime(),
            about.ctime_nsec()
        )
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        format!(
            "{} {} {} {}",
            about.file_attributes(),
            about.file_size(),
            about.last_write_time(),
            about.creation_time()
        )
    }
}

/// Claude Code, also where its installer puts it before a new terminal knows.
pub fn claude() -> Command {
    Command::new(find_claude().unwrap_or_else(|| "claude".into()))
}

pub fn has_claude() -> bool {
    find_claude().is_some()
}

fn find_claude() -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["claude.exe", "claude.cmd"]
    } else {
        &["claude"]
    };
    let listed = std::env::var_os("PATH").unwrap_or_default();
    let own = home().map(|home| home.join(".local/bin"));
    std::env::split_paths(&listed)
        .chain(own)
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|path| path.is_file())
}

/// Show a page in the person's browser. The address is printed too, so this
/// may fail.
pub fn open(url: &str) {
    let (program, before): (&str, &[&str]) = if cfg!(target_os = "macos") {
        ("open", &[])
    } else if cfg!(windows) {
        ("rundll32", &["url.dll,FileProtocolHandler"])
    } else {
        ("xdg-open", &[])
    };
    let _ = Command::new(program)
        .args(before)
        .arg(url)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
}
