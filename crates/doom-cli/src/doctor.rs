//! Checks what doominator needs, puts right what it safely can, and says what
//! is left for the person to do.

use crate::git::{Error, Repo};
use crate::{direct, launch, system, team, ui, update};
use std::fmt::Write;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Default)]
struct Found {
    text: String,
    to_do: usize,
}

impl Found {
    fn good(&mut self, what: &str) {
        let _ = writeln!(self.text, "ok    {what}");
    }

    fn note(&mut self, what: &str) {
        let _ = writeln!(self.text, "      {what}");
    }

    fn bad(&mut self, what: &str, fix: &str) {
        self.to_do += 1;
        let _ = writeln!(self.text, "fix   {what}\n      {fix}");
    }
}

pub fn check() -> Result<String, Error> {
    let mut found = Found::default();
    let here = env!("CARGO_PKG_VERSION");
    match update::check() {
        Ok(Some(newer)) => found.bad(
            &format!("doominator {here}; {newer} is out"),
            "Run: doom update",
        ),
        _ => found.good(&format!("doominator {here}")),
    }
    git(&mut found);
    claude(&mut found);
    project(&mut found);
    let end = match found.to_do {
        0 => "Everything is in order.".to_owned(),
        1 => "One thing to do.".to_owned(),
        many => format!("{many} things to do."),
    };
    Ok(format!("{}\n{end}\n", found.text))
}

fn git(found: &mut Found) {
    let get = "Get it from https://git-scm.com/downloads";
    let said = Command::new(doom_p2p::git()).arg("version").output();
    let said = said.ok().filter(|out| out.status.success());
    let Some(said) = said else {
        return found.bad("Git was not found", get);
    };
    let said = String::from_utf8_lossy(&said.stdout);
    let version = said.split_whitespace().nth(2).unwrap_or_default();
    if is_new_enough(version) {
        found.good(&format!("Git {version}"));
    } else {
        found.bad(&format!("Git {version} is too old; 2.29 is needed"), get);
    }
}

fn is_new_enough(version: &str) -> bool {
    let mut parts = version
        .split('.')
        .map_while(|part| part.parse::<u32>().ok());
    (parts.next(), parts.next()) >= (Some(2), Some(29))
}

fn claude(found: &mut Found) {
    match launch::is_set_up() {
        Ok(true) => found.good("Claude Code has the plugin"),
        // The installer does this too, so it is what the person asked for.
        Ok(false) => match launch::setup(ui::plugin().as_deref(), false) {
            Ok(_) => {
                found.good("Claude Code did not have the plugin, so it was added");
                found.note("In windows that are already open, type /reload-plugins");
            }
            Err(error) => found.bad(
                "Claude Code does not have the plugin",
                &format!("It could not be added: {error}"),
            ),
        },
        Err(_) if !system::has_claude() => found.bad(
            "Claude Code was not found",
            "Get it from https://claude.com/claude-code, then run: doom setup",
        ),
        Err(error) => found.bad("Claude Code did not answer", &error.to_string()),
    }
}

fn project(found: &mut Found) {
    let Ok((repo, _)) = Repo::joined() else {
        return found.note("This folder is not a Git project, so there is no team to check.");
    };
    let dir = repo.private_dir();
    if !dir.join("key").exists() {
        return found.note(
            "This project has no team yet. To start one: doom invite. With a link: doom join LINK",
        );
    }
    let Some(folder) = doom_p2p::Folder::at(&dir) else {
        return found.good("This project shares through its Git remote");
    };
    if let Err(error) = folder.start() {
        return found.bad("The link to teammates does not start", &error.to_string());
    }
    // One that just started needs a moment to find its way.
    let started = Instant::now();
    let status = loop {
        let status = folder.status().unwrap_or_default();
        let is_done = status.online && status.people.values().all(|one| one.online);
        if is_done || started.elapsed() > Duration::from_secs(6) {
            break status;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    if status.online {
        found.good("Teammates can reach this computer");
    } else {
        found.bad(
            "This computer can't be reached",
            "Check your internet connection. Some company networks block this; a relay of your own can help: doom invite --relay",
        );
    }
    if folder.joining().is_some() {
        found.note("Waiting for the person who sent the link to let you in.");
    }
    let names = team::names(repo).unwrap_or_default();
    for who in folder.team() {
        let name = names.get(&who).map_or("A teammate", String::as_str);
        match status.people.get(&doom_p2p::hex(&who.0)) {
            Some(one) if one.online && one.direct => {
                found.good(&format!("{name} is connected, straight to their computer"));
            }
            Some(one) if one.online => found.good(&format!("{name} is connected, through a relay")),
            one => {
                let seen = one.map_or(0, |one| one.seen);
                let last = if seen == 0 {
                    String::new()
                } else {
                    format!(", last here {}", ago(seen))
                };
                found.note(&format!(
                    "{name} is away{last}. Their computer has to be on, with Claude Code open in this project."
                ));
            }
        }
    }
    for one in direct::links(&folder).asking {
        found.bad(
            &format!("{} asks to join, with code {}", one.who, one.code),
            &format!("If that is the code they see: doom approve {}", one.code),
        );
    }
}

fn ago(at: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    let past = now.unwrap_or_default().as_secs().saturating_sub(at);
    match past {
        0..60 => "just now".into(),
        60..3_600 => format!("{} min ago", past / 60),
        3_600..86_400 => format!("{} h ago", past / 3_600),
        _ => format!("{} days ago", past / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::is_new_enough;

    #[test]
    fn reads_every_way_git_writes_its_version() {
        for good in ["2.29.0", "2.50.1", "3.0", "2.45.1.windows.1"] {
            assert!(is_new_enough(good), "{good}");
        }
        for bad in ["2.28.9", "1.99", "", "unknown"] {
            assert!(!is_new_enough(bad), "{bad}");
        }
    }
}
