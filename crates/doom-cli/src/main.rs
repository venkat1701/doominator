//! The `doom` command.

mod git;

use clap::{Parser, Subcommand};
use doom_map::{Change, Clash, Effect, Level, changes, clashes};
use git::{Error, Repo};
use std::fmt::Write;
use std::process::ExitCode;

/// Keeps a team's work, and their coding agents, in sync.
#[derive(Parser)]
#[command(version)]
struct Cli {
    #[command(subcommand)]
    command: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Check whether your work clashes with someone else's branch.
    ///
    /// Exits with 0 when nothing clashes, 1 when something does, and 2 when
    /// it could not tell.
    Clash {
        /// Their branch or commit, such as origin/their-branch.
        theirs: String,
        /// Compare this branch or commit instead of your files as they are now.
        #[arg(long)]
        mine: Option<String>,
    },
}

fn main() -> ExitCode {
    let Task::Clash { theirs, mine } = Cli::parse().command;
    match compare(&theirs, mine.as_deref()) {
        Ok(report) => {
            print!("{}", report.text);
            ExitCode::from(u8::from(report.clash))
        }
        Err(error) => {
            eprintln!("doom: {error}");
            ExitCode::from(2)
        }
    }
}

struct Report {
    clash: bool,
    text: String,
}

fn compare(theirs: &str, mine: Option<&str>) -> Result<Report, Error> {
    let repo = Repo::open()?;
    let their_commit = repo.commit(theirs)?;
    let my_commit = match mine {
        Some(name) => repo.commit(name)?,
        None => repo.working_tree()?,
    };
    let start = repo.common_start(&my_commit, &their_commit)?;
    let read = |side: &str| -> Result<Vec<Change>, Error> {
        let edits = repo.edits(&start, side)?;
        Ok(edits
            .iter()
            .flat_map(|e| changes(&e.path, e.before.as_deref(), e.after.as_deref()))
            .collect())
    };
    let found = clashes(&read(&my_commit)?, &read(&their_commit)?);
    let conflicts = repo.conflicts(&my_commit, &their_commit)?;
    Ok(describe(theirs, &found, &conflicts))
}

fn describe(theirs: &str, found: &[Clash], conflicts: &[String]) -> Report {
    let clash = !conflicts.is_empty() || found.iter().any(|c| c.level == Level::Clash);
    let mut text = String::new();
    if !clash {
        let _ = writeln!(text, "No clash with {theirs}.");
    }
    for (level, title) in [
        (Level::Clash, format!("Clashes with {theirs}:")),
        (Level::Notice, "Worth knowing:".to_owned()),
    ] {
        let mut lines: Vec<String> = found
            .iter()
            .filter(|c| c.level == level)
            .map(line)
            .collect();
        if level == Level::Clash {
            // A named clash already explains why git cannot merge that file.
            let named = |file: &String| found.iter().any(|c| c.level == level && c.path == *file);
            lines.extend(
                conflicts
                    .iter()
                    .filter(|file| !named(file))
                    .map(|f| format!("{f}: Git cannot merge your edits")),
            );
        }
        if !lines.is_empty() {
            let _ = writeln!(text, "{title}");
        }
        for line in lines {
            let _ = writeln!(text, "  {line}");
        }
    }
    // Names come from someone else's branch, so they must not control the terminal.
    text.retain(|c| c == '\n' || !c.is_control());
    Report { clash, text }
}

fn line(clash: &Clash) -> String {
    let (changer, user) = if clash.by_first {
        ("you", "their")
    } else {
        ("they", "your")
    };
    let (path, name) = (&clash.path, &clash.name);
    let did = match &clash.effect {
        Effect::BothChange => return format!("{path}: you both change `{name}`"),
        Effect::BothAdd => return format!("{path}: you both add `{name}`, differently"),
        Effect::RemovedVersusChanged => {
            let other = if clash.by_first { "they" } else { "you" };
            return format!("{path}: {changer} removed `{name}`, which {other} changed");
        }
        Effect::UsesRemoved => format!("{changer} removed `{name}`"),
        Effect::UsesRenamed { to } => format!("{changer} moved `{name}` to {to}"),
        Effect::UsesReshaped => format!("{changer} changed how `{name}` is declared"),
        Effect::UsesChanged => format!("{changer} changed what `{name}` does"),
    };
    let place = match clash.used_by.as_slice() {
        [one] => one.clone(),
        [one, rest @ ..] => format!("{one} (and {} more)", rest.len()),
        [] => "code".to_owned(),
    };
    format!("{path}: {did}, and {user} {place} now uses it")
}
