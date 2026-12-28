# doom for Claude Code

Warns you, and Claude, when your work clashes with a teammate's branch. It
compares named pieces of code, so it also catches changes that Git merges
without complaint but that would break, such as a call to a function a
teammate just removed. The comparison uses no AI and no tokens.

You don't need to run anything. It fetches teammates' branches when a session
starts and every three minutes, then checks again after each edit and reply.

- A row above the prompt appears only when something clashes. "Ask Claude"
  gets it explained, with suggestions.
- Claude gets one short note about each new set of clashes, right after the
  edit that caused it, and is told to ask you how to handle it. That note does
  use a few tokens.
- `/doom` checks now and opens a side panel: who clashes, the evidence for
  whoever you pick, and a map of the files you share. `/doom their-branch`
  checks one branch.

Fetching uses your normal Git sign-in and never asks for a password. If it
can't fetch, it uses what was fetched before.

## Try it

    cargo build --release
    mkdir -p plugin/bin && cp target/release/doom plugin/bin/doom
    claude --plugin-dir /path/to/doominator/plugin

Tests: `claude plugin test plugin`
