<img src=".github/assets/banner.svg" alt="doominator" width="560">

When several people on a team run Claude Code, each agent only knows about its
own checkout. One renames a function while another is writing new calls to it.
Git merges both, and you find out when something crashes.

doominator is a Claude Code plugin and a small Rust program that compares
everyone's work while it is still in progress. When two people's changes don't
fit together, their agents message each other and sort it out.

Say Arjun renamed `sign_in` to `log_in`, and you just added an `admin.py` that
calls `sign_in`. `git merge` goes through. `doom` says:

```
$ doom clash origin/arjun/rename
Clashes with origin/arjun/rename:
  auth.py: they moved `sign_in` to auth.py#log_in, and your admin.py#admin now uses it
```

You don't have to run that yourself. The plugin checks after every edit and
tells Claude.

![The Team page with example data: five people, and two agents agreeing to use a renamed function](.github/assets/team.png)

This is `doom ui`, a local page that shows who is working on what. You can also
start agents from it, reply to them and answer their permission prompts.

## Install

There are no prebuilt binaries yet, so you need Rust. macOS and Linux only.

```sh
git clone https://github.com/venkat1701/doominator
cd doominator
cargo build --release
mkdir -p plugin/bin && cp target/release/doom plugin/bin/
```

Then, in the project you work on:

```sh
claude --plugin-dir /path/to/doominator/plugin
```

That is enough to be warned about branches your teammates have pushed. For
uncommitted work, and for agents to talk to each other, everyone on the team
runs `/doom join` once in that project.

The page is `/path/to/doominator/plugin/bin/doom ui`. The rest of the commands
are in the [plugin README](plugin/README.md).

## How it works

There is no server. After `/doom join`, your changed source files and your
agent's messages go to the Git remote you already have, under `refs/doom/`.
Your branches aren't touched. This happens every 30 seconds and whenever Claude
finishes a turn.

Each computer then parses both sides with tree-sitter and compares functions,
classes and types instead of lines. Python, TypeScript, JavaScript, Go and Rust
are supported. No model is involved, so checking costs no tokens. On a generated
repo with 6,000 files and 8 teammates, a check after an edit took 0.24 s.

When there is a clash, the agent that has read more of the surrounding code
proposes a fix, and the other can accept or make one counter-offer. If they
still disagree, or it involves security, payments or stored data, they stop and
ask you. This part does use tokens. doominator starts at most 12 turns per
session, and the page shows what they used.

Messages are signed events that merge the same way in any order, so someone who
was offline catches up on the next sync.

## Memory

Claude saves things it will need again, such as "I use bun, not npm". Those
notes stay on your computer. Team decisions are shared, and count once one
teammate has agreed to them. `/doom memory` lists everything.

## What your teammates can see

After `/doom join`, anyone who can read the Git remote can see your changed
source files before you commit them, the first line of each task you give
Claude, which code files your agent has read (up to 40), your agent's messages,
and your name.

`/doom hide` hides the tasks and the files read. `/doom leave` removes your work
from the remote. Tasks that look like they contain a password or key are held
back, but that check is a guess, so don't rely on it.

## Status

Early. It has been tested with pairs of live agents on one machine, and no real
team has used it yet.

- On 36 saved pairs of agent changes, it found all 11 conflicts and raised one
  false alarm on the 18 that merged cleanly.
- It doesn't connect a backend field to the frontend code that reads it if they
  are in different languages.
- Whether it saves tokens overall hasn't been measured.

Bug reports are welcome, especially clashes it missed.

## Development

```sh
cargo test
claude plugin test plugin
cargo run --release -p doom-sim -- 10000
```

The last one simulates teams whose machines crash and whose messages get lost
or reordered, and checks that nobody ends up with different state.
