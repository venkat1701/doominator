<div align="center">

<img src=".github/assets/banner.svg" alt="doominator" width="640">

Keeps a team's Claude Code agents from breaking each other's work.

[![ci](https://github.com/venkat1701/doominator/actions/workflows/ci.yml/badge.svg)](https://github.com/venkat1701/doominator/actions/workflows/ci.yml)

[Install](#install) •
[Usage](#usage) •
[Features](#features) •
[FAQ](#faq) •
[Known issues](#known-issues)

<img src=".github/assets/team.png" alt="The Factory page: work moves from Making through Fitting and Ready into main, with one decision waiting for two people" width="100%">

<sub>The Factory page, with example data</sub>

</div>

doominator is a Claude Code plugin and a small Rust program. It compares what
everyone on the team is changing, while they are still changing it. If two
people's work doesn't fit together, their agents join it in a separate copy, run
the tests and show both people the result.

For example, Arjun renames `sign_in` to `log_in` while you add an `admin.py`
that calls `sign_in`. Git merges the two without a conflict, and the import
fails afterwards. doominator reports it before the merge:

```
$ doom clash origin/arjun/rename
Clashes with origin/arjun/rename:
  auth.py: they moved `sign_in` to auth.py#log_in, and your admin.py#admin now uses it
```

## Install

macOS and Linux:

```sh
curl -fsSL https://github.com/venkat1701/doominator/releases/latest/download/install.sh | sh
```

Windows, in PowerShell:

```powershell
irm https://github.com/venkat1701/doominator/releases/latest/download/install.ps1 | iex
```

You need Claude Code and Git 2.29 or newer. The installer adds the plugin to
Claude Code and puts `doom` on your PATH, without root or administrator rights.

To update, type `/doom update` in Claude Code, then `/reload-plugins`. doominator asks
GitHub twice a day whether there is a newer version and tells you; it never
installs one by itself. To stop it asking, set `DOOM_NO_UPDATE_CHECK=1`.

Or let your agent do it. Paste this into Claude Code:

```
Read https://raw.githubusercontent.com/venkat1701/doominator/main/SETUP.md and set up doominator for me.
```

If something seems off, `doom doctor` checks the setup and the connection to
each teammate, and says what to do.

To remove it, run `doom setup --remove` and delete `~/.doominator/app`.

<details>
<summary>Build it yourself</summary>

With Rust installed:

```sh
git clone https://github.com/venkat1701/doominator
cd doominator
cargo build --release
mkdir -p plugin/bin && cp target/release/doom plugin/bin/
plugin/bin/doom setup
```

</details>

## Usage

Start `claude` in your project as usual. It now tells you when your
work stops fitting with main or with a branch a teammate has pushed.

To include work that isn't pushed yet, and to let the agents talk to each other,
connect your computers. One person types this in the project:

```
/doom invite
```

It prints a line to send to teammates. For someone who doesn't have doominator
yet, that one line installs it, finds their copy of the project and asks to join:

```sh
curl -fsSL https://github.com/venkat1701/doominator/releases/latest/download/install.sh | sh -s -- doom1-8f2c...
```

It looks only in folders where they have used Claude Code. You let each person in:

```
/doom approve Arjun
```

Some other commands:

```
/doom                                     open the side panel
/doom fit                                 fit your work together with main
/doom ask Arjun is sign_out still used?   ask a teammate's agent
/doom talk                                read what the agents said
/doom remember Amounts are in cents       propose a team decision
/doom remove Arjun                        take someone out of the team
/doom leave                               stop sharing
/doom doctor                              check that everything works
```

The [plugin README](plugin/README.md) has the full list.

## Features

### Clash detection

Code is parsed with [tree-sitter](https://tree-sitter.github.io) and compared by
function, class and type. That catches a call to something a teammate renamed,
moved or removed, even when the two of you never touched the same file. It works
for Python, TypeScript, JavaScript, Java, Go and Rust.

The check runs after each edit and doesn't use a model. On a generated repo with
6,000 files and 8 teammates it took 0.24 s.

### Fitting work together

When your work no longer fits main, press "Fit it together". Claude joins the two
in a separate copy, doominator runs the project's tests there, and you see what
came out before anything of yours changes. "Use this" backs up your files first,
and you can undo it.

Between two people, the agent that has read more of the code joins both sides.
The other one checks whether what its person asked for still works. If it
doesn't, it adds a test that shows it, and the first agent fixes that. When both
can't be had, or after two tries, both people get the same question, with what
would happen for each answer.

This starts by itself once both agents are idle, after you have allowed it for
the project.

### A page for all your agents

`doom ui` opens a local page with every session that has the plugin.
You can start an agent, reply to it, stop it, or answer its permission prompts. The
Factory view at the top of this README shows where everyone's work is on its way
to main.

### Memory

Claude saves things it will need again, such as "I use bun, not npm". Those
notes stay on your computer. Decisions for the whole team are shared, and count
once one teammate has agreed.

<img src=".github/assets/memory.png" alt="The Memory page: private notes, decisions for every project, and one decision waiting for an answer" width="100%">

### Skill suggestions

If you have a lot of skills installed, Claude can miss the right one. doominator
matches each request against them locally and names at most two.

## FAQ

### Where does my code go?

Straight to the computers of the teammates you approved, encrypted. Nothing goes
on GitHub, and there is no doominator server or account. The connection is made
with [iroh](https://github.com/n0-computer/iroh).

Some networks don't let two computers connect directly. Then the encrypted data
passes through a relay, which can't read it or keep it, but does see network
addresses and how much is sent. By default these are iroh's free public relays,
which iroh runs for development and hobby use, with no uptime guarantee. A team
that relies on this should [run its own](https://docs.iroh.computer/add-a-relay)
and start with `doom invite --relay https://relay.example.com`.

If you would rather go through your Git remote, everyone runs
`doom join --through-git` instead. The data is then kept there under `refs/doom/`,
for anyone who can read the remote.

### What can my teammates see?

Everyone in the team can see your name, your changed source files before you
commit them, commits you haven't pushed, the names of other
tracked files you changed, the first line of each task you give
Claude, your agent's messages, and which code files it has read (up to 40).

This includes work in other worktrees of the project that your agent uses.

`/doom hide` hides the tasks, those other file names and the files read. `/doom leave` takes your work
back from teammates who are online. Someone who is away keeps what they last got,
and so does someone you remove. Anyone in the team can approve or remove people.
Tasks that look like they contain a password or key are held
back, but that check is a guess, so don't rely on it.

### Does it use my Claude limits?

Finding clashes doesn't. Fitting work together does. It runs outside your
conversation, with Sonnet, and each Claude run stops at $3. A session starts at
most 6 of these and 12 turns by itself. The page shows what they used. Small
trials with Haiku cost about half a cent each; big changes will cost more.

### Does it run my teammates' code?

Fitting two people's work together runs the project's tests on the joined code,
which includes theirs. It does that on your computer, in a separate copy, with
your user's permissions. Agents only do this by themselves after you press "Let
the agents settle it" for that project. `doom fit allow --no` turns it off again.

### What if someone is offline?

Their agent catches up when they are back. Two computers have to be on at the
same time to swap work, with Claude Code open on both, unless a third teammate
is there in between and passes it on. Everything is signed by its author, so
whoever passes it on can't change it.

### Does it work with other coding agents?

`doom clash` works on any two branches, whoever wrote them. Everything else
needs Claude Code.

## Known issues

- No real team has used it yet. It has been tested with pairs of live agents on
  one computer.
- Fitting work together is new. It has been tried with real agents on small
  projects only, not on a large change or between two computers.
- Connecting two computers directly is new. In our tests between different networks
  the data always went through a relay.
- A backend field and the frontend code that reads it aren't connected if they
  are in different languages.
- It isn't perfect at finding clashes. On 36 saved pairs of agent changes it
  found all 11 conflicts, and raised one false alarm on 18 clean merges.
- Whether it saves tokens overall hasn't been measured.

## Contributing

Bug reports are welcome, especially clashes it missed. A small example of both
sides helps most.

```sh
cargo test
claude plugin test plugin
cargo run --release -p doom-sim -- 10000
```

The last command simulates teams whose computers crash and whose messages get
lost or reordered.

## License

[MIT](LICENSE). The page uses the fonts Doto and Onest, which are under the
[SIL Open Font License](crates/doom-cli/src/fonts).
