# doom for Claude Code

Warns you, and Claude, when your work clashes with a teammate's branch. It
compares named pieces of code, so it also catches changes that Git merges
without complaint but that would break, such as a call to a function a
teammate just removed. The comparison uses no AI and no tokens.

- A row above the prompt appears only when something clashes.
- `/doom` checks every recent unmerged branch from teammates.
- `/doom their-branch` checks one branch.
- Claude gets one short note about each new set of clashes, and is told to ask
  you before it changes that code. That note does use a few tokens.

It sees branches as of your last `git fetch`; it does not fetch by itself.

## Try it

    cargo build --release
    mkdir -p plugin/bin && cp target/release/doom plugin/bin/doom
    claude --plugin-dir /path/to/doominator/plugin

Tests: `claude plugin test plugin`
