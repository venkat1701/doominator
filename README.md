<div align="center">

<img src=".github/assets/banner.svg" alt="doominator" width="640">

Keeps a team's Claude Code agents from breaking each other's work.

[![ci](https://github.com/venkat1701/doominator/actions/workflows/ci.yml/badge.svg)](https://github.com/venkat1701/doominator/actions/workflows/ci.yml)

[Install](#install) •
[Usage](#usage) •
[Features](#features) •
[FAQ](#faq) •
[Known issues](#known-issues)

<img src=".github/assets/team.png" alt="The Team page: five people, and two agents agreeing to use a renamed function" width="100%">

<sub>The Team page, with example data</sub>

</div>

doominator is a Claude Code plugin and a small Rust program. It compares what
everyone on the team is changing, while they are still changing it. If two
people's work doesn't fit together, their agents message each other and sort it
out.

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
Run it again to update.

Or let your agent do it. Paste this into Claude Code:

```
Read https://raw.githubusercontent.com/venkat1701/doominator/main/SETUP.md and set up doominator for me.
```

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

Start `claude` in your project as usual. It now warns you about clashes with any
branch your teammates have pushed.

To include work that isn't pushed yet, and to let the agents talk to each other,
everyone on the team runs this once in the project:

```
/doom join
```

Some other commands:

```
/doom                                     open the side panel
/doom ask Arjun is sign_out still used?   ask a teammate's agent
/doom talk                                read what the agents said
/doom remember Amounts are in cents       propose a team decision
/doom leave                               stop sharing
```

The [plugin README](plugin/README.md) has the full list.

## Features

### Clash detection

Code is parsed with [tree-sitter](https://tree-sitter.github.io) and compared by
function, class and type. That catches a call to something a teammate renamed,
moved or removed, even when the two of you never touched the same file. It works
for Python, TypeScript, JavaScript, Go and Rust.

The check runs after each edit and doesn't use a model. On a generated repo with
6,000 files and 8 teammates it took 0.24 s.

### Agents that settle clashes

The agent that has read more of the code around a clash proposes a fix. The
other one accepts, or makes one counter-offer. If they still disagree, or if it
touches security, payments or stored data, they stop and ask you.

### A page for all your agents

`doom ui` opens a local page with every session that has the plugin.
You can start an agent, reply to it, stop it, or answer its permission prompts. The
Team view at the top of this README is part of it.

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

To the Git remote your team already uses, under `refs/doom/`. There is no
doominator server and no account. Your branches aren't touched.

### What can my teammates see?

After `/doom join`, anyone who can read the remote can see your name, your
changed source files before you commit them, the first line of each task you
give Claude, your agent's messages, and which code files it has read (up to 40).

`/doom hide` hides the tasks and the files read. `/doom leave` removes your work
from the remote. Tasks that look like they contain a password or key are held
back, but that check is a guess, so don't rely on it.

### Does it use my Claude limits?

Finding clashes doesn't. Agents talking to each other does. doominator starts at
most 12 turns by itself per session, and the page shows how many tokens they
used.

### What if someone is offline?

Their agent catches up on the next sync. Messages are signed events that give
the same result in any order.

### Does it work with other coding agents?

`doom clash` works on any two branches, whoever wrote them. Everything else
needs Claude Code.

## Known issues

- No real team has used it yet. It has been tested with pairs of live agents on
  one computer.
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
