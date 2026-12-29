//! Memory that is not about one project: private notes, which never leave this
//! computer, and decisions that hold in every project.
//!
//! The second kind lives in a Git repository of its own that everyone can
//! reach. It is a space like a project's, with no code in it.

use crate::git::{Error, Repo};
use crate::team::{self, Memo, Space, memo_text};
use serde_json::json;
use std::fmt::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

const LOOK_EVERY: Duration = Duration::from_secs(300);
const EVERYWHERE: &str = "doominator 2026-12 decisions for every project v1";
/// Marks in a note's file, on the lines after its text.
const FITS: &str = "when it fits";
const NOTICED: &str = "noticed by Claude";
const NOT_CONNECTED: &str =
    "connect first, with a Git repository your whole team can reach: doom connect ADDRESS";

/// Which memory an id belongs to, and its id there.
enum Place<'a> {
    Me(&'a str),
    Everywhere(&'a str),
    Project(&'a str),
}

fn place(id: &str) -> Place<'_> {
    if let Some(id) = id.strip_prefix("me-") {
        Place::Me(id)
    } else if let Some(id) = id.strip_prefix("all-") {
        Place::Everywhere(id)
    } else {
        Place::Project(id)
    }
}

/// This person's own folder, which nobody else can open.
pub fn folder() -> Result<PathBuf, Error> {
    let home = std::env::var_os("HOME").filter(|home| Path::new(home).is_absolute());
    let home = home.ok_or_else(|| Error::Refused("HOME is not set".into()))?;
    let dir = PathBuf::from(home).join(".doominator");
    std::fs::create_dir_all(&dir)?;
    std::fs::set_permissions(&dir, PermissionsExt::from_mode(0o700))?;
    Ok(dir)
}

/// How a private note is kept.
#[derive(Default)]
pub struct Keep<'a> {
    /// Give it only when it fits a request, not in every conversation.
    pub fits: bool,
    /// Claude saved it by itself, so more is refused.
    pub noticed: bool,
    /// The id of an older note this one takes the place of.
    pub replaces: Option<&'a str>,
}

/// Keep something only this person's Claude gets. One file each, so two
/// sessions can write at the same moment.
pub fn note(text: &str, keep: &Keep) -> Result<String, Error> {
    let text = memo_text(text)?;
    let old = match keep.replaces.map(place) {
        None => None,
        Some(Place::Me(id)) if is_id(id) => Some(id),
        Some(_) => return Err(Error::Refused("there is no such note".into())),
    };
    if keep.noticed {
        if text.split_whitespace().any(crate::doing::is_address) {
            return Err(Error::Refused(
                "that holds someone's address, so it was not saved".into(),
            ));
        }
        let is_old = |id: &str| id.strip_prefix("me-") == old;
        let same = |m: &&Memo| !is_old(&m.id) && crate::recall::alike(&m.text, &text);
        if let Some(have) = notes()?.iter().find(same) {
            return Err(Error::Refused(format!(
                "there is one like it already, {}: {}. If yours is newer, save it again and replace that one",
                have.id, have.text
            )));
        }
    }
    let dir = folder()?.join("notes");
    std::fs::create_dir_all(&dir)?;
    let id = &blake3::hash(text.as_bytes()).to_hex()[..8];
    let mut file = text;
    for (is_so, mark) in [(keep.fits, FITS), (keep.noticed, NOTICED)] {
        if is_so {
            file = file + "\n" + mark;
        }
    }
    crate::cache::save(&dir.join(id), file.as_bytes())?;
    if let Some(old) = old.filter(|old| *old != id) {
        // Another session may have dropped it already.
        let _ = std::fs::remove_file(dir.join(old));
    }
    Ok("Noted, only for you.\n".into())
}

fn notes() -> Result<Vec<Memo>, Error> {
    let Ok(files) = std::fs::read_dir(folder()?.join("notes")) else {
        return Ok(vec![]);
    };
    let mut found: Vec<_> = files
        .filter_map(|file| {
            let file = file.ok()?;
            let id = file.file_name().into_string().ok()?;
            is_id(&id).then_some(())?;
            let text = std::fs::read_to_string(file.path()).ok()?;
            Some((file.metadata().ok()?.modified().ok()?, id, text))
        })
        .collect();
    found.sort();
    let memo = |(_, id, file): (_, String, String)| {
        let mut lines = file.lines();
        let text = lines.next().unwrap_or_default().to_owned();
        let marks: Vec<&str> = lines.collect();
        Memo {
            id: format!("me-{id}"),
            scope: "me",
            text,
            who: String::new(),
            state: "agreed",
            waiting: vec![],
            forget: false,
            always: !marks.contains(&FITS),
            noticed: marks.contains(&NOTICED),
        }
    };
    Ok(found.into_iter().map(memo).collect())
}

/// Ids become file names, so nothing else may pass.
fn is_id(id: &str) -> bool {
    id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn everywhere() -> Result<Space, Error> {
    let dir = folder()?.join("everywhere");
    if !dir.join(".git").is_dir() {
        return Err(Error::Refused(NOT_CONNECTED.into()));
    }
    Space::open(Repo::at(&dir)?)
}

pub fn connect(address: &str, name: Option<String>) -> Result<String, Error> {
    let dir = folder()?.join("everywhere");
    if dir.exists() {
        return Err(Error::Refused(
            "already connected; to change it, first run: doom disconnect".into(),
        ));
    }
    if address.is_empty() || address.starts_with('-') {
        return Err(Error::Refused("that is not a Git address".into()));
    }
    // A folder on this computer has to be found from anywhere.
    let local = Path::new(address).canonicalize();
    let address = local.map_or(address.to_owned(), |path| path.display().to_string());
    let git = |args: &[&str]| -> Result<(), Error> {
        let out = Command::new("git").args(args).output()?;
        if out.status.success() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        Err(Error::Refused(said))
    };
    let at = dir.display().to_string();
    let joined = git(&[
        "init",
        "--quiet",
        "--template=",
        "--initial-branch=main",
        &at,
    ])
    .and_then(|()| git(&["-C", &at, "remote", "add", "origin", &address]))
    .and_then(|()| {
        git(&[
            "-C",
            &at,
            "-c",
            "user.name=doominator",
            "-c",
            "user.email=doominator@localhost",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "--no-verify",
            "--allow-empty",
            "-m",
            "Nothing here: doominator keeps decisions in its own refs",
        ])
    })
    .and_then(|()| {
        let id = blake3::derive_key(EVERYWHERE, b"");
        Space::join(Repo::at(&dir)?, name, Some(id))
    });
    match joined {
        Ok((_, who)) => Ok(format!(
            "Connected as {who}. Decisions for every project are kept there, for anyone who can read it.\nTo add one: doom remember --everywhere \"...\"\n"
        )),
        Err(error) => {
            if dir.exists() {
                std::fs::remove_dir_all(&dir)?;
            }
            Err(error)
        }
    }
}

pub fn disconnect() -> Result<String, Error> {
    let space = everywhere()?;
    team::leave(&space)?;
    std::fs::remove_dir_all(folder()?.join("everywhere"))?;
    Ok("Disconnected. What was already decided stays there for the others.\n".into())
}

pub fn remember(text: &str, with: &[String], for_all: bool) -> Result<String, Error> {
    if !for_all {
        return team::remember(Space::here()?, text, with);
    }
    let space = everywhere()?;
    // Whoever joined since the last look should be asked too.
    space.exchange()?;
    team::remember(space, text, with)
}

pub fn decide(id: &str, agree: bool) -> Result<String, Error> {
    match place(id) {
        Place::Me(_) => Err(Error::Refused("a private note needs nobody's yes".into())),
        Place::Everywhere(id) => team::decide(everywhere()?, id, agree),
        Place::Project(id) => team::decide(Space::here()?, id, agree),
    }
}

pub fn forget(id: &str) -> Result<String, Error> {
    match place(id) {
        Place::Me(id) if is_id(id) => {
            std::fs::remove_file(folder()?.join("notes").join(id))
                .map_err(|_| Error::Refused("there is no such note".into()))?;
            Ok("Forgotten.\n".into())
        }
        Place::Me(_) => Err(Error::Refused("there is no such note".into())),
        Place::Everywhere(id) => team::forget(everywhere()?, id),
        Place::Project(id) => team::forget(Space::here()?, id),
    }
}

/// Decisions for every project. `None` when this person is not connected.
fn shared(look: bool) -> Option<Vec<Memo>> {
    let space = everywhere().ok()?;
    if look {
        // Offline, what is already here still counts.
        let _ = space.exchange();
    }
    let mut all = space.decisions().ok()?;
    for one in &mut all {
        one.id = format!("all-{}", one.id);
        one.scope = "everywhere";
    }
    Some(all)
}

/// For the plugin: everything that is not about one project.
pub fn list(local: bool) -> Result<String, Error> {
    let look = !local && everywhere().is_ok_and(|space| space.is_due(LOOK_EVERY));
    let all = shared(look);
    let connected = all.is_some();
    let memory: Vec<Memo> = notes()?
        .into_iter()
        .chain(all.unwrap_or_default())
        .collect();
    Ok(json!({ "memory": memory, "connected": connected }).to_string() + "\n")
}

pub fn show() -> Result<String, Error> {
    let project = Space::here().and_then(|space| {
        let _ = space.exchange();
        space.decisions()
    });
    let parts = [
        ("Only you", notes()?, "doom note \"...\""),
        (
            "Every project",
            shared(true).unwrap_or_default(),
            "doom remember --everywhere \"...\"",
        ),
        (
            "This project",
            project.unwrap_or_default(),
            "doom remember \"...\"",
        ),
    ];
    let mut out = String::new();
    for (title, all, add) in parts {
        let _ = writeln!(out, "{title}");
        if all.is_empty() {
            let _ = writeln!(out, "  Nothing yet. To add something: {add}");
        }
        for m in all {
            let what = if m.forget { "Forget: " } else { "" };
            let state = match m.state {
                "agreed" => String::new(),
                "yours" => format!("  ({} asks you: doom agree {})", m.who, m.id),
                _ => format!("  (waiting for {})", m.waiting.join(" or ")),
            };
            let _ = writeln!(out, "  {}  {what}{}{state}", m.id, m.text);
        }
    }
    Ok(out)
}
