//! Getting a newer doominator. The installer does the work; this finds it.

use crate::git::Error;
use crate::own;
use std::process::{Command, Stdio};
use std::time::Duration;

const REPO: &str = "https://github.com/venkat1701/doominator/releases/latest";
const HERE: &str = env!("CARGO_PKG_VERSION");
/// How often GitHub is asked for the latest version.
const EVERY: Duration = Duration::from_secs(12 * 3_600);

/// The version to move to, if there is one. Remembered for half a day.
pub fn check() -> Result<Option<String>, Error> {
    if std::env::var_os("DOOM_NO_UPDATE_CHECK").is_some() {
        return Ok(None);
    }
    let file = own::folder()?.join("latest");
    let asked = file.metadata().and_then(|about| about.modified());
    let is_known = asked.is_ok_and(|at| at.elapsed().is_ok_and(|past| past < EVERY));
    if !is_known {
        // Noted even when it fails, so being offline is not asked about again
        // and again.
        std::fs::write(&file, latest().unwrap_or_default())?;
    }
    let found = std::fs::read_to_string(&file)?;
    Ok(is_newer(&found, HERE).then_some(found))
}

/// GitHub sends the latest release's address on to the one with its number.
fn latest() -> Option<String> {
    let nowhere = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let out = Command::new("curl")
        .args(["-fsSLI", "--max-time", "10", "-o", nowhere])
        .args(["-w", "%{url_effective}", REPO])
        .stdin(Stdio::null())
        .output()
        .ok()?;
    let to = String::from_utf8(out.stdout).ok()?;
    let version = to.trim().rsplit_once("/tag/v")?.1.to_owned();
    (out.status.success() && parts(&version).is_some()).then_some(version)
}

fn parts(version: &str) -> Option<[u32; 3]> {
    let all: Result<Vec<u32>, _> = version.split('.').map(str::parse).collect();
    all.ok()?.try_into().ok()
}

fn is_newer(found: &str, here: &str) -> bool {
    parts(found).is_some_and(|found| parts(here).is_some_and(|here| found > here))
}

/// Run the installer of the latest release, the same as the README's command.
pub fn run() -> Result<String, Error> {
    // Asked again: the person wants to know what is there now.
    let found = latest();
    if found.as_deref().is_some_and(|found| !is_newer(found, HERE)) {
        return Ok(format!("doominator {HERE} is the newest version.\n"));
    }
    let ran = installer().stdin(Stdio::null()).output()?;
    let said = [ran.stdout, ran.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    if !ran.status.success() || !said.contains("Installed doom") {
        let last: Vec<&str> = said.trim().lines().rev().take(3).collect();
        let last: Vec<&str> = last.into_iter().rev().collect();
        return Err(Error::Refused(format!(
            "the update did not work: {}",
            last.join("\n")
        )));
    }
    let version = found.unwrap_or_else(|| "the newest version".into());
    Ok(format!(
        "Updated doominator from {HERE} to {version}. In each open Claude Code window, type /reload-plugins to use it.\n"
    ))
}

#[cfg(unix)]
fn installer() -> Command {
    let mut sh = Command::new("sh");
    let get = format!("{REPO}/download/install.sh");
    // Downloaded whole before any of it runs.
    sh.arg("-c").arg(format!(
        "set -e; new=$(curl -fsSL --retry 3 '{get}' || wget -qO- '{get}'); printf '%s\\n' \"$new\" | sh"
    ));
    sh
}

#[cfg(windows)]
fn installer() -> Command {
    use std::os::windows::process::CommandExt;
    const NO_WINDOW: u32 = 0x0800_0000;
    let mut shell = Command::new("powershell");
    let run = format!("irm {REPO}/download/install.ps1 | iex");
    shell
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
        ])
        .args(["-Command", &run])
        // PowerShell 7 leaves its own modules in there, which this one can't load.
        .env_remove("PSModulePath")
        .creation_flags(NO_WINDOW);
    shell
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_higher_number_is_newer() {
        assert!(is_newer("0.1.10", "0.1.9"));
        assert!(is_newer("1.0.0", "0.9.9"));
        for not in ["0.1.9", "0.1.8", "", "nonsense", "0.2", "0.2.0-rc1"] {
            assert!(!is_newer(not, "0.1.9"), "{not}");
        }
    }
}
