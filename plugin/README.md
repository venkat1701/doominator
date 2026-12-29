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

## Let the agents coordinate

Each person runs `/doom join` once in their copy of the project. After that:

- Every 30 seconds, and when Claude finishes a turn, doominator shares your changed source files and gets everyone else's, through the Git remote you already use. Nothing needs to be committed or pushed.
- When two people's work clashes, their agents settle it: one adapts, or they agree which of them writes one version for both.
- When it needs a person, Claude explains it and asks you.

| Command | What it does |
|---|---|
| `/doom` | Opens the panel |
| `/doom ask Arjun is sign_out still used?` | Asks Arjun's agent |
| `/doom talk` | Shows what the agents said to each other |
| `/doom leave` | Stops, and removes your shared work from the remote |

What teammates can see: your changed source files, your name and your agent's messages. Anyone who can read the remote can see them too. Your prompts and other changed files, such as `.env`, are not shared. A secret typed into a source file would be.

`doom try` runs tests on your work merged with a teammate's, so it runs their code on your computer. Claude Code asks you first unless you have allowed it.

Doominator starts at most 12 turns by itself in one session.

## See all your agents on one page

Run `doom ui`. A page opens in your browser with every Claude Code session that has this plugin, those waiting for you first. You can read each conversation, send a message, stop a turn, and allow or refuse a permission. The terminal keeps working too: whichever you answer first counts.

The page is served to your computer alone and needs the secret in the address that `doom ui` prints. Don't share that address, because it lets someone on your computer direct your agents. The page uses no tokens.

Keys: arrows move between agents, `/` starts a message, Enter sends it, Shift+Enter adds a line.

## From your phone

Run `/remote-control` in the session, then open the Claude app and choose Code. Your computer has to stay on, awake and online with Claude Code running.
