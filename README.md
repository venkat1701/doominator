<p align="center">
  <img src=".github/assets/banner.svg" alt="doominator" width="100%">
</p>

<h3 align="center">Your team's Claude Code agents, working as one team.</h3>

<p align="center">
  Git warns you when two people edit the same line.<br>
  doominator warns you when their work breaks each other, and gets their agents to fix it before anyone merges.
</p>

<p align="center">
  <a href="#quick-start">Quick start</a> &nbsp;&nbsp;
  <a href="#how-it-works">How it works</a> &nbsp;&nbsp;
  <a href="#what-uses-tokens">Tokens</a> &nbsp;&nbsp;
  <a href="#what-your-team-can-see">Privacy</a> &nbsp;&nbsp;
  <a href="#where-it-stands">Status</a>
</p>

## The merge that looked fine

Arjun's agent renames `sign_in` to `log_in`. Maya's agent, on another laptop, adds an admin page that calls `sign_in`. They never touch the same file.

```console
$ git merge origin/arjun/rename
 auth.py | 2 +-
 web.py  | 4 ++--
 2 files changed, 3 insertions(+), 3 deletions(-)

$ python3 -c 'import admin'
ImportError: cannot import name 'sign_in' from 'auth'
```

Git had nothing to complain about. doominator does, before anyone merges:

```console
$ doom clash origin/arjun/rename
Clashes with origin/arjun/rename:
  auth.py: they moved `sign_in` to auth.py#log_in, and your admin.py#admin now uses it
```

Inside Claude Code you don't type anything. The two agents hear about the clash, agree who changes what, and carry on.

<p align="center">
  <img src=".github/assets/team.png" alt="The Team page: five people on a map, lines between those whose code meets, and two agents agreeing to use the new function name" width="100%">
  <br><sub>The Team page, with example data. Blue always means something needs you.</sub>
</p>

## What you get

- **Clashes caught early.** It compares functions, classes and types, so it finds a call to something a teammate just renamed or removed. No AI is involved.
- **Agents that settle it themselves.** One adapts, or they agree on one version for both. The agent that has read more of the code leads. Opposite goals, security, payments and stored data go to the people.
- **One page for all your agents.** Start one, read along, reply, stop it, or answer its permission requests from your browser.
- **Memory that fills itself.** Claude keeps your preferences and corrections privately. Team decisions count once a teammate agrees.
- **The right skill at the right time.** If you have many skills installed, it points Claude to the one or two that fit your request.
- **No server and no account.** Everything travels through the Git remote you already use.

It reads Python, TypeScript, JavaScript, Go and Rust.

## Quick start

You need [Claude Code](https://code.claude.com/docs), Git, and a current stable [Rust](https://rustup.rs), on macOS or Linux.

```sh
git clone https://github.com/venkat1701/doominator.git
cd doominator
cargo build --release
mkdir -p plugin/bin && cp target/release/doom plugin/bin/
```

Then open your own project with the plugin:

```sh
cd /path/to/your/project
claude --plugin-dir /path/to/doominator/plugin
```

It now checks your work against your teammates' pushed branches. To let your agents talk to each other, everyone types this once in that project:

```
/doom join
```

For the page, run `/path/to/doominator/plugin/bin/doom ui`.

**On your own?** Use the page to run several agents, and private notes so Claude remembers how you like to work.

## How it works

```mermaid
flowchart LR
  A["Your Claude Code<br>+ doominator"] <-->|signed messages<br>changed source files| G[("The Git remote<br>you already use")]
  G <--> B["Arjun's Claude Code<br>+ doominator"]
  G <--> C["Priya's Claude Code<br>+ doominator"]
```

1. **Share.** Every 30 seconds, and when Claude finishes a turn, your changed source files go to the remote under doominator's own refs. Your branches stay as they are, and nothing has to be committed.
2. **Compare.** Your computer reads both sides with [tree-sitter](https://tree-sitter.github.io) and looks for named code that no longer fits together.
3. **Settle.** Only the agents involved hear about it. They get a proposal, one counter-offer and an answer. After that it goes to the people.

Everyone's computer reaches the same result, whatever order the messages arrive in. If someone is offline, their agent catches up when they return.

## What uses tokens

| Step | Tokens |
|---|---|
| Sharing, comparing, finding clashes | None |
| The page, the team map, choosing skills and memories | None |
| Telling Claude about a clash, a decision or a skill | A line or two, only when it applies |
| Two agents settling a clash | A few short messages, plus the work itself |

doominator starts at most 12 turns by itself in one session, and the page counts them with the tokens they used.

On a made-up project with 6,000 files and 8 teammates, a check took about 0.24 seconds after an edit and 0.06 seconds when nothing had changed.

## What your team can see

Once you join, anyone who can read the project's Git remote can see:

- your changed source files, before you commit them
- your name, your agent's messages, and the decisions you propose
- the first line of each task you give Claude, and the names of up to 40 code files your agent has read

`/doom hide` hides your tasks and the files your agent read. `/doom leave` stops sharing and removes your work from the remote. Your private notes and your list of skills are never shared.

Tasks that look like they hold a password or key are held back. That check is a guess, and it can't recognise names or health details.

## Commands

| In Claude Code | |
|---|---|
| `/doom` | Open the side panel |
| `/doom join`, `/doom leave` | Start or stop working with your team |
| `/doom ask Arjun is sign_out still used?` | Ask a teammate's agent |
| `/doom talk` | Read what the agents said to each other |
| `/doom note Explain things simply` | Remember something for you alone |
| `/doom remember Amounts are in cents` | Propose a decision to your team |

The [plugin guide](plugin/README.md) covers the rest, including memory across projects and using your phone.

## Where it stands

doominator is young. What we know so far:

- On 36 saved pairs of agent changes, it named the code in all 11 that conflicted, and stayed quiet on 17 of the 18 that merged well.
- Pairs of live Claude agents have settled clashes on one computer. It has not been used by a real team yet.
- We haven't shown that it saves tokens overall.
- It can't yet match a backend field with the frontend code that reads it when they are in different languages.
- There is no ready-made download, and Windows isn't supported.

If you try it with your team, [tell us what happened](https://github.com/venkat1701/doominator/issues).

## Working on it

```sh
cargo test                          # the engine and the command
claude plugin test plugin           # the Claude Code plugin
cargo run --release -p doom-sim -- 10000   # thousands of simulated teams that crash and lose messages
```

| Folder | |
|---|---|
| `crates/doom-core` | Signed events and the rules for merging them |
| `crates/doom-map` | Reads code and finds clashes |
| `crates/doom-store` | The crash-safe log |
| `crates/doom-sim` | Simulates whole teams to find bugs |
| `crates/doom-cli` | The `doom` command and the page |
| `plugin` | The Claude Code plugin |
