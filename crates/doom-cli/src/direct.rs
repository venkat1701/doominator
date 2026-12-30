//! Connecting a project straight to teammates' computers.

use crate::git::{Error, Repo};
use crate::team::{self, Space};
use doom_core::event::DeviceId;
use doom_p2p::{Folder, Invite, Join, Status, hex};
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, Instant};

const TELL: &str = "Once someone is in, they can see your changed source files, committed or not, your name, your agent's messages and the first line of each task you give Claude. To change or hide the task: doom doing. To stop: doom leave\n";

/// What `doom sync --json` says about the link itself.
#[derive(Serialize)]
pub struct Links {
    pub online: bool,
    /// By the short name of their device.
    people: BTreeMap<String, Contact>,
    pub asking: Vec<Asking>,
}

#[derive(Serialize)]
struct Contact {
    online: bool,
    direct: bool,
}

#[derive(Serialize)]
pub struct Asking {
    pub who: String,
    pub code: String,
}

pub fn refused(error: impl std::fmt::Display) -> Error {
    Error::Refused(error.to_string())
}

/// What both people can compare, to be sure of who is asking.
fn code(device: DeviceId) -> String {
    let id = hex(&device.0);
    format!("{}-{}-{}", &id[..4], &id[4..8], &id[8..12])
}

pub fn links(folder: &Folder) -> Links {
    let mut status = folder.status().unwrap_or_default();
    let team: Vec<_> = folder.team().iter().map(|one| hex(&one.0)).collect();
    status.people.retain(|device, _| team.contains(device));
    let contact = |(device, one): (&String, &doom_p2p::Contact)| {
        let (online, direct) = (one.online, one.direct);
        (device[..8].to_owned(), Contact { online, direct })
    };
    Links {
        online: status.online,
        people: status.people.iter().map(contact).collect(),
        asking: folder
            .asking()
            .into_iter()
            .map(|one| Asking {
                who: one.name,
                code: code(one.device),
            })
            .collect(),
    }
}

const GET: &str = "https://github.com/venkat1701/doominator/releases/latest/download";
/// Looking through other folders stops after this long.
const SEARCH: Duration = Duration::from_secs(15);

fn here() -> Result<(Repo, Folder), Error> {
    let (repo, _) = Repo::joined()?;
    let dir = repo.private_dir();
    if !dir.join("key").exists() {
        return Err(refused("not connected yet; start with: doom invite"));
    }
    let folder = Folder::at(&dir).ok_or_else(|| {
        refused("this project shares through its Git remote; to change that, everyone runs `doom leave` first")
    })?;
    Ok((repo, folder))
}

/// Set this project up to link directly. Nothing is left behind if it fails.
fn begin(repo: Repo, name: Option<String>) -> Result<(Folder, String), Error> {
    let dir = repo.private_dir();
    let made = Folder::make(&dir, repo.objects()).map_err(refused);
    let joined = made.and_then(|folder| {
        let (_, who) = Space::join(repo, name, None)?;
        std::fs::write(dir.join("name"), &who)?;
        Ok((folder, who))
    });
    if joined.is_err() && dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    joined
}

pub fn invite(name: Option<String>, relay: Option<&str>) -> Result<String, Error> {
    let repo = Repo::joined()?.0;
    let is_new = !repo.private_dir().join("key").exists();
    if !is_new && relay.is_some() {
        return Err(refused(
            "the relay is chosen when the team starts; to change it, everyone runs `doom leave` first",
        ));
    }
    let (folder, who) = if is_new {
        begin(repo, name)?
    } else {
        (here()?.1, String::new())
    };
    if let Some(relay) = relay {
        if !relay.starts_with("https://") && !relay.starts_with("http://") {
            doom_p2p::erase(folder.path())?;
            return Err(refused("a relay's address starts with https://"));
        }
        folder.set_relay(relay)?;
    }
    folder.start().map_err(refused)?;
    let link = folder.invite().map_err(refused)?.link();
    let first = if is_new {
        format!("Connected as {who}.\n")
    } else {
        String::new()
    };
    let relay = match folder.relay() {
        Some(url) => format!("When two computers can't reach each other, they meet at {url}."),
        None => "When two computers can't reach each other, they meet at iroh's free public relays, which are for trying this out. Nobody there can read your code, but they can see your network addresses. For your own: doom invite --relay ADDRESS".to_owned(),
    };
    Ok(format!(
        "{first}Send your teammates the line that fits. It works for 7 days, and only while your computer is on with Claude Code open.\n\nThey have doominator already, in Claude Code:\n  /doom join {link}\n\nThey don't, in a terminal on Mac or Linux:\n  curl -fsSL {GET}/install.sh | sh -s -- {link}\n\nThey don't, in PowerShell on Windows:\n  $env:DOOM_JOIN='{link}'; irm {GET}/install.ps1 | iex\n\nEach finds their copy of this project by itself. Nobody gets in until you say yes. {TELL}{relay}\n"
    ))
}

/// The copy of the project a link is for: this folder, or else the one folder
/// this person uses Claude Code in that is a copy of it. Says whether it is
/// another folder.
fn copy_for(invite: &Invite) -> Result<(Repo, bool), Error> {
    let here = Repo::joined().map(|(repo, _)| repo);
    let Some(mark) = invite.project else {
        return Ok((here?, false));
    };
    let is_it = |repo: &Repo| match team::space_of(repo) {
        Ok(space) => Ok(space.starts_with(&mark)),
        // Without its whole history there is no telling, and it may be the one.
        Err(Error::Shallow) => Err(Error::Shallow),
        Err(_) => Ok(false),
    };
    let is_repo = here.is_ok();
    if let Ok(repo) = here
        && is_it(&repo)?
    {
        return Ok((repo, false));
    }
    let started = Instant::now();
    let mut found = BTreeMap::new();
    for one in crate::launch::projects() {
        if started.elapsed() > SEARCH {
            break;
        }
        let path = Path::new(one["path"].as_str().unwrap_or_default());
        if let Ok((repo, _)) = Repo::joined_at(path)
            && is_it(&repo).is_ok_and(|is_it| is_it)
        {
            found.insert(repo.root().to_owned(), repo);
        }
    }
    if found.len() > 1 {
        let list = found.keys().map(|path| format!("\n  {}", path.display()));
        let list: String = list.collect();
        return Err(refused(format!(
            "you have more than one copy of that project. Run this again in the one you work in:{list}"
        )));
    }
    let why = if is_repo {
        "that link is for a different project than this folder"
    } else {
        "this folder is not a copy of that project"
    };
    let (_, repo) = found.pop_first().ok_or_else(|| {
        refused(format!(
            "{why}, and no copy was found among the folders you use Claude Code in. Clone the project, then run this again inside it"
        ))
    })?;
    Ok((repo, true))
}

pub fn join(link: &str, name: Option<String>) -> Result<String, Error> {
    let invite = Invite::read(link)
        .ok_or_else(|| refused("that is not a whole invite link; copy all of it"))?;
    let (repo, is_other) = copy_for(&invite)?;
    let place = if is_other {
        format!("The project is in {}.\n", repo.root().display())
    } else {
        String::new()
    };
    if repo.private_dir().join("key").exists() {
        return Err(refused(format!(
            "{place}That copy is already connected; to change teams, first run there: doom leave"
        )));
    }
    let (folder, who) = begin(repo, name)?;
    folder.join(&invite).map_err(refused)?;
    folder.start().map_err(refused)?;
    let started = Instant::now();
    let answer = loop {
        let status = folder.status().unwrap_or_default();
        if folder.joining().is_none() {
            return Ok(format!("{place}Connected as {who}.\n"));
        }
        if status.join.is_some() || started.elapsed() > Duration::from_secs(20) {
            break status.join;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    let no = match answer {
        Some(Join::BadLink) => "that link is wrong or has ended; ask for a new one",
        Some(Join::OtherProject) => {
            "that link is for a different project; run this in a copy of the same one"
        }
        Some(Join::Refused) => "they said no",
        Some(Join::Waiting) | None => {
            let code = code(folder.me().map_err(refused)?);
            let reached = if answer.is_some() {
                format!("Asked to join as {who}.")
            } else {
                "Their computer can't be reached yet, so this keeps trying while Claude Code is open here.".into()
            };
            return Ok(format!(
                "{place}{reached} Your code is {code}. They let you in with: /doom approve {code}\n{TELL}"
            ));
        }
    };
    doom_p2p::erase(folder.path())?;
    Err(refused(no))
}

pub fn approve(who: Option<&str>) -> Result<String, Error> {
    let (_, folder) = here()?;
    let asking = folder.asking();
    let Some(who) = who else {
        let list = asking.iter().map(|one| {
            let code = code(one.device);
            format!(
                "{} asks to join. If they see the code {code}: /doom approve {code}\n",
                one.name
            )
        });
        let list: String = list.collect();
        return Ok(if list.is_empty() {
            "Nobody is asking to join.\n".into()
        } else {
            list
        });
    };
    let found: Vec<_> = asking
        .iter()
        .filter(|one| one.name.eq_ignore_ascii_case(who) || code(one.device) == who)
        .collect();
    let [one] = found[..] else {
        let list = asking
            .iter()
            .map(|one| format!("\n  {}  {}", code(one.device), one.name));
        let list: String = list.collect();
        return Err(refused(match (asking.is_empty(), found.is_empty()) {
            (true, _) => "nobody is asking to join".to_owned(),
            (_, true) => format!("nobody called {who:?} is asking. Asking now:{list}"),
            _ => format!("more than one is called {who:?}; use the code instead:{list}"),
        }));
    };
    folder.add(one.device)?;
    folder.start().map_err(refused)?;
    Ok(format!("{} is in.\n", one.name))
}

pub fn remove(who: &str) -> Result<String, Error> {
    let (repo, folder) = here()?;
    let mut found: BTreeMap<DeviceId, String> = team::names(repo)?;
    let team = folder.team();
    found.retain(|device, _| team.contains(device));
    found.extend(
        folder
            .asking()
            .into_iter()
            .map(|one| (one.device, one.name)),
    );
    found.retain(|device, name| name.eq_ignore_ascii_case(who) || code(*device) == who);
    let mut found = found.into_iter();
    let (Some((device, name)), None) = (found.next(), found.next()) else {
        return Err(refused(format!(
            "there is no one person called {who:?} in the team"
        )));
    };
    folder.remove(device)?;
    folder.start().map_err(refused)?;
    Ok(format!(
        "{name} is out, for everyone, as soon as their computers hear of it. {name} keeps what they already have.\n"
    ))
}

/// Give teammates who are here a moment to hear that this person's work is gone.
pub fn say_goodbye(folder: &Folder) {
    let heard = |status: &Status, at| {
        let mut here = status.people.values().filter(|one| one.online);
        here.all(|one| one.has >= at)
    };
    let started = Instant::now();
    let Ok(before) = folder.settle() else { return };
    let Ok(me) = folder.me() else { return };
    let at = before.get(&me).copied().unwrap_or_default();
    let _ = folder.nudge();
    while started.elapsed() < Duration::from_secs(8) {
        match folder.status() {
            Some(status) if !heard(&status, at) => std::thread::sleep(Duration::from_millis(200)),
            _ => return,
        }
    }
}
