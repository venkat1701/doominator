//! Keeps one link running for each connected project while someone works on it.

use crate::folder::{Folder, clean};
use crate::{Res, Status};
use std::ffi::OsStr;
use std::fs::{File, TryLockError};
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream};
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

/// Every check from an open Claude session puts this off.
const IDLE: Duration = Duration::from_secs(600);

/// More than a link needs to end. Windows deletes nothing it still has open.
const GOODBYE: Duration = Duration::from_secs(10);

impl Folder {
    fn lock(&self) -> Res<File> {
        let path = self.path().join("running");
        // Windows can't lock a file that was opened only to add to it.
        let mut how = File::options();
        Ok(how.read(true).append(true).create(true).open(path)?)
    }

    pub fn is_running(&self) -> bool {
        self.lock()
            .is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
    }

    /// What the link knows. Nothing when it is not running.
    pub fn status(&self) -> Option<Status> {
        self.is_running().then_some(())?;
        serde_json::from_slice(&std::fs::read(self.path().join("status")).ok()?).ok()
    }

    /// Start the link unless it runs, and keep it going a while longer.
    pub fn start(&self) -> Res<()> {
        self.stamp("used")?;
        if self.is_running() {
            return Ok(());
        }
        let _ = std::fs::remove_file(self.path().join("status"));
        alone(
            &std::env::current_exe()?,
            &[OsStr::new("link"), self.path().as_os_str()],
        )
    }
}

/// Start a program that goes on by itself.
#[cfg(unix)]
pub fn alone(program: &Path, args: &[&OsStr]) -> Res<()> {
    use std::os::unix::process::CommandExt;
    clean(program)
        .args(args)
        // Closing the terminal must not end it.
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

/// Start a program that goes on by itself.
///
/// One started the usual way would hold on to the pipes Claude Code
/// reads from this one, and Claude Code would wait for it to end.
#[cfg(windows)]
pub fn alone(program: &Path, args: &[&OsStr]) -> Res<()> {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let quoted = |text: &OsStr| text.to_string_lossy().replace('\'', "''");
    let args: Vec<String> = args
        .iter()
        .map(|arg| format!("'\"{}\"'", quoted(arg)))
        .collect();
    let script = format!(
        "Start-Process -WindowStyle Hidden -FilePath '{}' -ArgumentList {}",
        quoted(program.as_os_str()),
        args.join(", ")
    );
    let ended = clean("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if ended.success() {
        Ok(())
    } else {
        Err("could not start the link in the background".into())
    }
}

/// Be the link, until nobody has needed it for a while.
pub fn serve(dir: &Path) -> Res<()> {
    let folder = Folder::at(dir).ok_or("this project is not linked directly")?;
    let lock = folder.lock()?;
    match lock.try_lock() {
        Err(TryLockError::WouldBlock) => return Ok(()),
        tried => tried?,
    }
    let program = std::env::current_exe()?;
    let made = move || program.metadata().and_then(|about| about.modified()).ok();
    let first = made();
    let used = dir.join("used");
    let is_idle = move || {
        let at = used.metadata().and_then(|about| about.modified());
        at.map_or(true, |at| at.elapsed().is_ok_and(|past| past > IDLE))
    };
    // After an update the next check starts the new version.
    let stop = move || is_idle() || made() != first;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()?;
    let ended = runtime.block_on(crate::run(folder, stop));
    runtime.shutdown_timeout(Duration::from_secs(2));
    ended
}

/// Delete a project's folder, though its link may still be writing there.
pub fn erase(dir: &Path) -> std::io::Result<()> {
    // Without its key the link ends by itself.
    let _ = std::fs::remove_file(dir.join("key"));
    let started = Instant::now();
    loop {
        match std::fs::remove_dir_all(dir) {
            Err(_) if !dir.exists() => return Ok(()),
            Err(_) if started.elapsed() < GOODBYE => {
                std::thread::sleep(Duration::from_millis(50));
            }
            ended => return ended,
        }
    }
}

/// Join git's input and output to the link that started it.
pub fn pipe() -> Res<()> {
    let to = std::env::var("DOOM_PIPE")?;
    let (address, password) = to.split_once(' ').ok_or("no address")?;
    let mut link = TcpStream::connect(address)?;
    link.set_nodelay(true)?;
    link.write_all(password.as_bytes())?;
    let mut up = link.try_clone()?;
    std::thread::spawn(move || {
        let _ = pass(&mut std::io::stdin().lock(), &mut up);
        let _ = up.shutdown(Shutdown::Write);
    });
    pass(&mut link, &mut std::io::stdout().lock())
}

/// Passes on each part as it comes, since the other side may wait for it.
fn pass(from: &mut impl Read, to: &mut impl Write) -> Res<()> {
    let mut part = vec![0; 64 * 1024];
    loop {
        let size = from.read(&mut part)?;
        if size == 0 {
            return Ok(());
        }
        to.write_all(&part[..size])?;
        to.flush()?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_link_runs_at_a_time() {
        let place = tempfile::tempdir().unwrap();
        std::fs::create_dir(place.path().join("box")).unwrap();
        let folder = Folder::at(place.path()).unwrap();
        assert!(!folder.is_running());
        let lock = folder.lock().unwrap();
        lock.try_lock().unwrap();
        assert!(folder.is_running());
    }

    #[test]
    fn every_nudge_and_every_use_can_be_seen() {
        let place = tempfile::tempdir().unwrap();
        std::fs::create_dir(place.path().join("box")).unwrap();
        let folder = Folder::at(place.path()).unwrap();
        let used = || place.path().join("used").metadata().unwrap().modified();
        folder.nudge().unwrap();
        folder.stamp("used").unwrap();
        let before = (folder.nudged(), used().unwrap());
        std::thread::sleep(Duration::from_millis(50));
        folder.nudge().unwrap();
        folder.stamp("used").unwrap();
        assert_ne!(folder.nudged(), before.0);
        assert!(used().unwrap() > before.1);
    }

    #[test]
    fn a_folder_goes_even_while_its_link_still_writes() {
        for _ in 0..20 {
            let place = tempfile::tempdir().unwrap();
            let dir = place.path().join("doom");
            std::fs::create_dir(&dir).unwrap();
            std::fs::write(dir.join("key"), "k").unwrap();
            let at = dir.clone();
            // Like the link: it stops a moment after its key is gone.
            let link = std::thread::spawn(move || {
                let mut left = 300;
                while left > 0 {
                    let _ = std::fs::write(at.join(format!("part{left}")), "x");
                    left -= i32::from(!at.join("key").exists());
                }
            });
            std::thread::sleep(Duration::from_millis(5));
            let gone = erase(&dir);
            link.join().unwrap();
            gone.unwrap();
            assert!(!dir.exists());
        }
    }
}
