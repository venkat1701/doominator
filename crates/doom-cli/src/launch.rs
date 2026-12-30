//! Starts Claude Code sessions that need no terminal.
//!
//! Claude Code runs and keeps them itself. It refuses folders the person has
//! not said they trust, and this never answers that question for them.

use crate::git::Error;
use crate::own;
use crate::system::claude;
use serde_json::{Value, json};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const PATIENCE: Duration = Duration::from_secs(40);
const MOST: usize = 40;
/// The name in `.claude-plugin/marketplace.json`.
const MARKET: &str = "doominator";

/// Folders this person has used Claude Code in and trusts, latest first.
pub fn projects() -> Vec<Value> {
    let read = || {
        let file = crate::system::home().ok()?.join(".claude.json");
        serde_json::from_slice::<Value>(&std::fs::read(file).ok()?).ok()
    };
    let known = read().unwrap_or_default();
    let mut found: Vec<(i64, &String)> = known["projects"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(path, about)| about["hasTrustDialogAccepted"] == true && Path::new(path).is_dir())
        .map(|(path, about)| (about["lastStartTime"].as_i64().unwrap_or(0), path))
        .collect();
    found.sort_by_key(|(at, path)| (std::cmp::Reverse(*at), *path));
    let shown = |(_, path): (i64, &String)| {
        let name = Path::new(path).file_name().unwrap_or_default();
        json!({ "path": path, "name": name.to_string_lossy() })
    };
    found.into_iter().take(MOST).map(shown).collect()
}

/// Start one with its first task. Gives its short id.
pub fn start(plugin: Option<&Path>, path: &str, task: &str) -> Result<String, Error> {
    if !projects().iter().any(|one| one["path"] == path) {
        return Err(Error::Refused(
            "run `claude` in that folder once and say you trust it, then try again".into(),
        ));
    }
    let mut claude = claude();
    claude.current_dir(path).arg("--bg");
    if let Some(plugin) = plugin {
        claude.arg("--plugin-dir").arg(plugin);
    }
    let said = run(claude.arg("--").arg(task))?;
    let id = said
        .split(|c: char| !c.is_ascii_alphanumeric())
        .find(|word| is_id(word))
        .ok_or_else(|| Error::Refused(format!("Claude Code said: {}", said.trim())))?;
    let file = own::folder()?.join("started");
    let mut all = started();
    all.push(id.to_owned());
    crate::cache::save(
        &file,
        all[all.len().saturating_sub(200)..].join("\n").as_bytes(),
    )?;
    Ok(id.to_owned())
}

/// Sessions that were started here, so only those can be ended here.
pub fn started() -> Vec<String> {
    let all = own::folder().and_then(|dir| Ok(std::fs::read_to_string(dir.join("started"))?));
    all.unwrap_or_default().lines().map(str::to_owned).collect()
}

/// End one. Claude Code keeps its conversation.
pub fn stop(session: &str) -> Result<(), Error> {
    let id = started().into_iter().find(|id| session.starts_with(id));
    let id = id.ok_or_else(|| Error::Refused("close that one in its own terminal".into()))?;
    run(claude().args(["stop", &id])).map(|_| ())
}

/// Whether Claude Code has the plugin, and it is on.
pub fn is_set_up() -> Result<bool, Error> {
    let said = run(claude().args(["plugin", "list", "--json"]))?;
    let all: Value = serde_json::from_str(&said)
        .map_err(|_| Error::Refused("its list of plugins could not be read".into()))?;
    let name = format!("doom@{MARKET}");
    let mut all = all.as_array().into_iter().flatten();
    Ok(all.any(|one| one["id"] == *name && one["enabled"] == true))
}

/// Add the plugin this program came with to Claude Code, or take it out.
pub fn setup(plugin: Option<&Path>, remove: bool) -> Result<String, Error> {
    if remove {
        run(claude().args(["plugin", "marketplace", "remove", MARKET]))?;
        return Ok(
            "Removed from Claude Code. Your notes are still in .doominator in your home folder.\n"
                .into(),
        );
    }
    let app = plugin
        .and_then(Path::parent)
        .filter(|app| app.join(".claude-plugin/marketplace.json").is_file())
        .ok_or_else(|| {
            Error::Refused("the plugin is not next to this program; use the installer".into())
        })?;
    // Added again after an update, or when the folder moved.
    let _ = run(claude().args(["plugin", "marketplace", "remove", MARKET]));
    run(claude().args(["plugin", "marketplace", "add"]).arg(app))?;
    let name = format!("doom@{MARKET}");
    run(claude().args(["plugin", "install", &name, "--scope", "user"]))?;
    Ok("Added to Claude Code. It is on in every session you start from now. In windows that are already open, type /reload-plugins\n".into())
}

fn is_id(word: &str) -> bool {
    word.len() == 8
        && word
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// What a command printed. It goes through a file: a background service that
/// `claude` starts would hold a pipe open for as long as it lives.
fn run(command: &mut Command) -> Result<String, Error> {
    let said = tempfile::NamedTempFile::new()?;
    let child = command
        .stdin(Stdio::null())
        .stdout(said.reopen()?)
        .stderr(said.reopen()?)
        // Set when `doom ui` was itself started by Claude.
        .env_remove("CLAUDECODE")
        .env_remove("CLAUDE_CODE_ENTRYPOINT")
        .spawn();
    let mut child =
        child.map_err(|_| Error::Refused("the `claude` command was not found".into()))?;
    let until = Instant::now() + PATIENCE;
    let done = loop {
        if let Some(done) = child.try_wait()? {
            break done;
        }
        if Instant::now() > until {
            child.kill()?;
            child.wait()?;
            return Err(Error::Refused("Claude Code took too long to answer".into()));
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let text = String::from_utf8_lossy(&std::fs::read(said.path())?).into_owned();
    if done.success() {
        Ok(text)
    } else {
        Err(Error::Refused(text.trim().chars().take(400).collect()))
    }
}
