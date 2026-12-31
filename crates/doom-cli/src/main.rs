//! The `doom` command.

mod branches;
mod cache;
mod compare;
mod direct;
mod doctor;
mod doing;
mod fit;
mod git;
mod launch;
mod own;
mod recall;
mod system;
mod team;
mod ui;
mod update;

use clap::{Parser, Subcommand};
use compare::{Comparison, Snapshot};
use doom_map::{Clash, Effect, Level};
use git::{Error, Repo};
use std::fmt::Write;
use std::path::PathBuf;
use std::process::ExitCode;

/// Keeps a team's work, and their coding agents, in sync.
#[derive(Parser)]
#[command(name = "doom", version)]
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
    /// Start a team for this project, and get a link to send to teammates.
    ///
    /// Your computers connect to each other directly and everything between
    /// them is encrypted. Nothing is put on GitHub or in any remote. Nobody
    /// gets in with the link until you approve them.
    Invite {
        /// The name teammates see. Your Git name if left out, or your computer's.
        #[arg(long)]
        name: Option<String>,
        /// Your team's own relay, for when two computers can't reach each
        /// other. iroh's free public ones if left out, which are for trying
        /// this out.
        #[arg(long)]
        relay: Option<String>,
    },
    /// Let in someone who used your link, by name or code.
    ///
    /// On its own it shows who is asking.
    Approve { who: Option<String> },
    /// Check that everything works, and say what to do about what doesn't.
    Doctor,
    /// Take someone out of the team, by name or code.
    Remove { who: String },
    /// Connect this project to your team, with the link a teammate sent you.
    ///
    /// The team can then see your changed source files, committed or not, your
    /// name and your agent's messages to other agents. So is the first line of
    /// each task you give Claude, which `doom doing` can change or hide, and the
    /// names of code files your agent has read, which hiding also hides. Other
    /// changed files are never shared.
    Join {
        /// What `doom invite` printed for them.
        link: Option<String>,
        /// Share through the project's Git remote instead. Anyone who can read
        /// the remote can then see all of this.
        #[arg(long, conflicts_with = "link")]
        through_git: bool,
        /// The name teammates see. Your Git name if left out, or your computer's.
        #[arg(long)]
        name: Option<String>,
    },
    /// Compare your work with every recent branch. Used by the plugin.
    #[command(hide = true)]
    Branches,
    /// Find the skills and team decisions that fit a request. Used by the plugin.
    #[command(hide = true)]
    Recall,
    /// Propose a decision for the whole team to follow.
    ///
    /// Everyone's Claude gets it when it fits their task, once the people you
    /// ask have agreed. Anyone who can read the remote can read it.
    Remember {
        text: String,
        /// Ask only this person. Repeat it for more. Everyone active if left out.
        #[arg(long)]
        with: Vec<String>,
        /// Make it count in every project, for everyone who is connected.
        #[arg(long)]
        everywhere: bool,
    },
    /// Keep something for yourself. Only your own Claude gets it, in every
    /// project, and it never leaves this computer except as part of your chats.
    Note {
        text: String,
        /// Give it to Claude only when it fits a request, not every time.
        #[arg(long)]
        when_it_fits: bool,
        /// For Claude, when it saves something without being asked.
        #[arg(long)]
        noticed: bool,
        /// The note this one takes the place of.
        #[arg(long)]
        replaces: Option<String>,
    },
    /// Keep decisions for every project in a Git repository your team can reach.
    ///
    /// Use a private one made for this. Your name and the decisions become
    /// visible to anyone who can read it. No code is put there.
    Connect {
        address: String,
        /// The name teammates see. Your Git name if left out, or your computer's.
        #[arg(long)]
        name: Option<String>,
    },
    /// Stop using decisions for every project.
    Disconnect,
    /// List your notes, what the team decided, and what is waiting for a yes.
    Memory {
        /// Print what is not about one project, for programs.
        #[arg(long)]
        json: bool,
        /// Use what was last fetched, without the network.
        #[arg(long, requires = "json")]
        local: bool,
    },
    /// Agree to a proposed decision.
    Agree { id: String },
    /// Say no to a proposed decision.
    Decline { id: String },
    /// Propose to drop a decision.
    Forget { id: String },
    /// Show, change or hide what your team sees you working on.
    Doing {
        /// What to show instead.
        text: Option<String>,
        /// Show nothing, now and for later tasks.
        #[arg(long, conflicts_with_all = ["text", "show"])]
        hide: bool,
        /// Show your tasks again.
        #[arg(long)]
        show: bool,
        /// The text is what the person typed to Claude.
        #[arg(long, hide = true, requires = "text")]
        typed: bool,
    },
    /// Get the newest version of doominator.
    Update {
        /// Only print its number, and only when it is newer than this one.
        #[arg(long)]
        check: bool,
    },
    /// Keep the link to teammates' computers. Started when it is needed.
    #[command(hide = true)]
    Link { dir: PathBuf },
    /// Joins git to that link.
    #[command(hide = true)]
    Pipe,
    /// Stop sharing, and take back your shared work.
    Leave,
    /// Share your latest work, get everyone else's, and say what needs doing.
    Sync {
        /// Use what was last fetched, without the network.
        #[arg(long)]
        local: bool,
        /// Print it for programs.
        #[arg(long)]
        json: bool,
        /// The Claude session this comes from.
        #[arg(long, hide = true)]
        by: Option<String>,
        /// A file that session has open in its conversation.
        #[arg(long, hide = true, requires = "by")]
        read: Vec<PathBuf>,
        /// A file or folder where that session works, perhaps in another worktree.
        #[arg(long, hide = true)]
        at: Vec<PathBuf>,
    },
    /// Send a teammate's agent a message about code you both touch.
    Say {
        #[arg(value_enum)]
        act: team::Word,
        /// Whose agent: a name from `doom sync`.
        #[arg(long)]
        to: String,
        #[arg(long)]
        text: String,
        /// With `propose` or `counter`: your agent writes the shared code.
        #[arg(long)]
        i_write: bool,
    },
    /// Read what your agent and a teammate's have said to each other.
    Talk {
        /// A name from `doom sync`. Everyone if left out.
        with: Option<String>,
    },
    /// Mark an answer as heard. Used by the plugin.
    #[command(hide = true)]
    Seen { id: String },
    /// Open a page in your browser to see and direct all your agents.
    ///
    /// It is served to this computer alone. Close it with Ctrl+C; your agents
    /// carry on.
    Ui {
        /// Print the address instead of opening a browser.
        #[arg(long)]
        no_open: bool,
    },
    /// Add doominator to Claude Code, for every session. The installer runs this.
    Setup {
        /// Take it out again.
        #[arg(long)]
        remove: bool,
    },
    /// Join your work with main, or with a teammate's, in a separate copy.
    ///
    /// Claude joins the two, doominator runs your tests, and your files change
    /// only when you use the result.
    Fit {
        #[command(subcommand)]
        what: FitTask,
    },
    /// Run a command, such as your tests, on your work merged with a teammate's.
    Try {
        /// Whose work: a name from `doom sync`.
        with: String,
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
}

#[derive(Subcommand)]
enum FitTask {
    /// Start. With main unless you name a teammate.
    Start {
        #[arg(long)]
        with: Option<String>,
        /// Have your other computer join its work with main, by its name.
        #[arg(long, conflicts_with = "with")]
        at: Option<String>,
        /// Take that back.
        #[arg(long, conflicts_with_all = ["with", "at"])]
        not_there: bool,
        /// Stay until it is finished.
        #[arg(long)]
        wait: bool,
    },
    /// Everything started here, for programs.
    List,
    /// Bring a result into your files. They are kept first.
    Use { id: String },
    /// Put your files back as they were.
    Undo { id: String },
    /// Drop a result.
    Discard { id: String },
    /// Stop one that is running.
    Stop { id: String },
    /// Answer a question, counting from 0.
    Choose {
        id: String,
        option: usize,
        #[arg(long)]
        wait: bool,
    },
    /// Let your agents settle things with teammates' agents by themselves.
    ///
    /// They do it in a separate copy, and run this project's tests there with
    /// your teammates' code. Your files change only when you use a result.
    Allow {
        /// Not any more.
        #[arg(long)]
        no: bool,
    },
    /// Show or set the command that tests this project.
    Tests { command: Option<String> },
    /// Do what `doom sync` said is next. Used by the plugin.
    #[command(hide = true)]
    Go {
        todo: String,
        #[arg(long)]
        wait: bool,
    },
    #[command(hide = true)]
    Run { id: String },
}

fn main() -> ExitCode {
    match run(Cli::parse().command) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("doom: {error}");
            ExitCode::from(2)
        }
    }
}

fn run(task: Task) -> Result<ExitCode, Error> {
    let done = |text: String| {
        print!("{text}");
        Ok(ExitCode::SUCCESS)
    };
    match task {
        Task::Clash { theirs, mine } => {
            let report = compare(&theirs, mine.as_deref())?;
            print!("{}", report.text);
            Ok(ExitCode::from(u8::from(report.clash)))
        }
        Task::Branches => done(branches::check()?),
        Task::Recall => done(recall::recall(std::io::stdin().lock())?),
        Task::Remember {
            text,
            with,
            everywhere,
        } => done(own::remember(&text, &with, everywhere)?),
        Task::Note {
            text,
            when_it_fits: fits,
            noticed,
            replaces,
        } => {
            let replaces = replaces.as_deref();
            let keep = own::Keep {
                fits,
                noticed,
                replaces,
            };
            done(own::note(&text, &keep)?)
        }
        Task::Connect { address, name } => done(own::connect(&address, name)?),
        Task::Disconnect => done(own::disconnect()?),
        Task::Memory { json: true, local } => done(own::list(local)?),
        Task::Memory { .. } => done(own::show()?),
        Task::Agree { id } => done(own::decide(&id, true)?),
        Task::Decline { id } => done(own::decide(&id, false)?),
        Task::Forget { id } => done(own::forget(&id)?),
        Task::Invite { name, relay } => done(direct::invite(name, relay.as_deref())?),
        Task::Approve { who } => done(direct::approve(who.as_deref())?),
        Task::Doctor => done(doctor::check()?),
        Task::Remove { who } => done(direct::remove(&who)?),
        Task::Join {
            link: Some(link),
            name,
            ..
        } => done(direct::join(&link, name)?),
        Task::Join {
            through_git: true,
            name,
            ..
        } => done(team::join(name)?),
        Task::Join { .. } => Err(direct::refused(
            "to join a team, add the link a teammate sent you: doom join LINK. To start one: doom invite",
        )),
        Task::Link { dir } => {
            doom_p2p::serve(&dir).map_err(direct::refused)?;
            done(String::new())
        }
        Task::Update { check: true } => done(update::check()?.unwrap_or_default()),
        Task::Update { check: false } => done(update::run()?),
        Task::Pipe => {
            doom_p2p::pipe().map_err(direct::refused)?;
            done(String::new())
        }
        Task::Doing {
            text,
            hide,
            show,
            typed,
        } => done(team::doing(text.as_deref(), hide, show, typed)?),
        Task::Leave => done(team::leave(&team::Space::here()?)?),
        Task::Sync {
            local,
            json,
            by,
            read,
            at,
        } => done(team::sync(local, json, by.map(|by| (by, read)), &at)?),
        Task::Say {
            act,
            to,
            text,
            i_write,
        } => done(team::say(act, &to, &text, i_write)?),
        Task::Talk { with } => done(team::talk(with.as_deref())?),
        Task::Seen { id } => done(team::seen(&id)?),
        Task::Ui { no_open } => ui::serve(no_open),
        Task::Setup { remove } => done(launch::setup(ui::plugin().as_deref(), remove)?),
        Task::Fit { what } => done(match what {
            FitTask::Start { at: Some(at), .. } => team::ask_there(&at)?,
            FitTask::Start {
                not_there: true, ..
            } => team::ask_no_more()?,
            FitTask::Start { with, wait, .. } => fit::start(with.as_deref(), wait)?,
            FitTask::List => fit::list()?,
            FitTask::Use { id } => fit::use_it(&id)?,
            FitTask::Undo { id } => fit::undo(&id)?,
            FitTask::Discard { id } => fit::discard(&id)?,
            FitTask::Stop { id } => fit::stop(&id)?,
            FitTask::Choose { id, option, wait } => fit::choose(&id, option, wait)?,
            FitTask::Allow { no } => fit::allow(!no)?,
            FitTask::Tests { command } => fit::tests(command.as_deref())?,
            FitTask::Go { todo, wait } => fit::go(&todo, wait)?,
            FitTask::Run { id } => fit::run(&id)?,
        }),
        Task::Try { with, command } => team::attempt(&with, &command),
    }
}

struct Report {
    clash: bool,
    /// Only what clashes, one line each.
    lines: Vec<String>,
    text: String,
}

fn compare(theirs: &str, mine: Option<&str>) -> Result<Report, Error> {
    let repo = Repo::open()?;
    let named = |name: &str| -> Result<Snapshot, Error> {
        let commit = repo.commit(name)?;
        let tree = repo.tree_of(&commit)?;
        Ok(Snapshot::new(commit.clone(), tree, Some(commit)))
    };
    let their_work = named(theirs)?;
    let my_work = match mine {
        Some(name) => named(name)?,
        None => {
            let work = repo.work()?;
            let tree = repo.tree(&work, |_| true)?;
            Snapshot::new(repo.base(&work)?, tree, None)
        }
    };
    let (found, conflicts) = Comparison::new(&repo).find(&my_work, &their_work)?;
    Ok(describe(theirs, &found, &conflicts))
}

fn describe(theirs: &str, found: &[Clash], conflicts: &[String]) -> Report {
    let clash = !conflicts.is_empty() || found.iter().any(|c| c.level == Level::Clash);
    let mut text = String::new();
    let mut told = vec![];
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
            told.clone_from(&lines);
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
    for line in &mut told {
        line.retain(|c| !c.is_control());
    }
    Report {
        clash,
        lines: told,
        text,
    }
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
