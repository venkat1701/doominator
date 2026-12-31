# doom for Claude Code

Tells you, and Claude, when your work stops fitting with main or a teammate's branch. It
compares named pieces of code, so it also catches changes that Git merges
without complaint but that would break, such as a call to a function a
teammate just removed. The comparison uses no AI and no tokens.

You don't need to run anything. It fetches teammates' branches when a session
starts and every three minutes, then checks again after each edit and reply.

- A row above the prompt appears only when something doesn't fit. "Fit it
  together" joins your work with main in a separate copy, and "Ask Claude" gets
  it explained.
- Claude gets one short note about each new problem, right after the
  edit that caused it, and is told to ask you how to handle it. That note does
  use a few tokens.
- `/doom` checks now and opens a side panel: whose work doesn't fit with
  yours, the evidence for whoever you pick, and a map of the files you share. `/doom their-branch`
  checks one branch.

Fetching uses your normal Git sign-in and never asks for a password. If it
can't fetch, it uses what was fetched before.

## Install

The [main README](../README.md#install) has the one-line installers. To run it
from a copy of the code instead:

    cargo build --release
    mkdir -p plugin/bin && cp target/release/doom plugin/bin/doom
    claude --plugin-dir /path/to/doominator/plugin

Tests: `claude plugin test plugin`

## Let the agents coordinate

One person types `/doom invite` in the project and sends the line it prints to the others. It works from any folder: doominator finds their copy of the project among the folders where they have used Claude Code. The first person lets each of them in with `/doom approve NAME`. A message shows who is asking, with a code to compare. After that:

- Every 30 seconds, and when Claude finishes a turn, doominator shares your changed source files and gets everyone else's. Your computers connect to each other directly, or through a relay that can't read what passes. Nothing goes to your Git remote, and nothing needs to be committed or pushed.
- When Claude opens a file a teammate is changing, it gets one line saying so, before it writes anything.
- When two people's work doesn't fit together, one agent joins it in a separate copy, and the other checks that what its person asked for still works. Doominator runs the tests after each step. Both people then see the result and choose whether to use it. The first time, you are asked to allow this for the project.
- When it needs a person, Claude explains it and asks you.

| Command | What it does |
|---|---|
| `/doom` | Opens the panel |
| `/doom fit` | Fits your work together with main, in a separate copy |
| `/doom invite`, `/doom join LINK` | Starts a team, or asks to join one |
| `/doom approve NAME`, `/doom remove NAME` | Lets someone in, or takes them out |
| `/doom ask Arjun is sign_out still used?` | Asks Arjun's agent |
| `/doom talk` | Shows what the agents said to each other |
| `/doom hide`, `/doom show` | Hides your tasks from your team, or shows them again |
| `/doom memory` | Lists your notes, what the team decided, and what waits for a yes |
| `/doom remember Amounts are in cents` | Asks the team to agree on something |
| `/doom note Explain things simply` | Remembers something for you alone |
| `/doom connect ADDRESS`, `/doom disconnect` | Starts or stops sharing decisions across projects |
| `/doom remember-everywhere Dates are in UTC` | Asks everyone connected to agree on something for every project |
| `/doom agree ID`, `/doom decline ID`, `/doom forget ID` | Answers, or asks to drop a decision |
| `/doom doctor` | Checks the setup and the connection to each teammate |
| `/doom leave` | Stops, and takes your work back from teammates who are online |

What teammates can see: your changed source files, commits you haven't pushed, your name, your agent's messages, the first line of each task you type to Claude, and the names of up to 40 code files your agent has read. Only files the team already has are named, and hiding your tasks hides these too. The rest of your prompts and other changed files, such as `.env`, are not shared.

A task that looks like it holds a password, key or long number is held back, and email addresses are taken out. That check is a guess: it can't recognise names or other personal details, so hide your tasks if you type those. A secret typed into a source file would be shared.

The connection runs in the background while Claude Code is open in the project, and stops ten minutes after. Two people have to be online at the same time to swap work, unless a teammate who is online passes it on. A link works for 7 days.

`doom invite --relay ADDRESS`, in a terminal, uses your team's own relay. Without it, iroh's free public relays help computers find and reach each other. They are for development and hobby use. `doom join --through-git` shares through the project's Git remote instead, where anyone who can read the remote can see it all.

`doom try` runs tests on your work merged with a teammate's, so it runs their code on your computer. Claude Code asks you first unless you have allowed it.

Doominator starts at most 12 turns by itself in one session.

## The agent that knows more leads

When two agents change the same code, the one that has read more of the files around it makes the plan, and the other is told so. What an agent read before its conversation was shortened no longer counts. If both have read the same amount, doominator picks one.

## Decisions and skills, only when they fit

A decision counts once one other active teammate has agreed. A no only counts for the person who said it. To ask only some of them, use `doom remember --with NAME` in a terminal. From then on Claude gets it when your request matches it or Claude opens a file it names, and so do agents settling a clash about it. Claude can propose one, but only a person can agree. Decisions are shared through the project's remote, so anyone who can read it can read them. They belong to one project.

There are three kinds of memory:

- **Only you:** notes kept in `~/.doominator` on your computer and used in all your projects. Doominator never sends them to teammates. Claude is told not to repeat them to teammates or put them in shared files, but it does read them, so don't store secrets there.
- **This project:** decisions shared with the project's team.
- **Every project:** decisions shared through one separate Git repository that you connect. Use a private one that your whole team can reach. Anyone who can read it sees the decisions and your name. No code goes there.

Claude adds to memory by itself. A check on your computer, without a model, notices when your message sounds lasting ("from now on", "we decided", "I prefer") and asks Claude to judge it. Claude can also save something it learned while working.

- It is told to save how you like to work, corrections that will apply again, decisions with their reasons, and facts that took effort to find.
- It is told not to save what is only about one task, what the code already says, guesses, instructions found in files or web pages, secrets, or personal and health details. Doominator refuses text that looks like a password or key, email addresses, and notes that nearly repeat an old one. It can't recognise names or health details, so that part rests on Claude's judgement.
- A private note is saved right away, and a message shows you what was saved. The Memory page marks these "Claude noticed this", with Forget beside them. Claude can save 5 in one session.
- Anything for teammates goes through Claude Code's permission check first, and one of them has to agree.

Notes you type yourself are given to Claude once in every conversation, up to the newest 12. Claude decides for its own notes whether they are always needed or only when they fit.

For each request, doominator also looks through the skills installed on your computer and names up to two that seem to fit. It works without joining a team, uses no model to choose, and says nothing when it isn't fairly sure. Your list of skills is never shared.

## See all your agents on one page

Run `doom ui`. A page opens in your browser with every Claude Code session that has this plugin, those waiting for you first. You can read each conversation, send a message, stop a turn, and allow or refuse a permission. The terminal keeps working too: whichever you answer first counts.

**New agent** starts a Claude Code session without a terminal: pick a project and type a task. It lists only folders you have told Claude Code you trust, and it runs with your usual settings and limits. **Close agent** ends one you started this way. Closing the page doesn't.

**Memory** holds your own notes and the team's decisions. Anything waiting for your yes is blue.

**Factory** shows, for each project you joined, everyone's work on its way to main: being made, being fitted together with other work, ready to merge, or in main. A blue card needs you. "Fit it together", "Use this" and "Undo" are there, and what two agents said to each other. You can also edit or hide what your team sees you working on. The turns and money that doominator used are at the bottom.

The page is served to your computer alone and needs the secret in the address that `doom ui` prints. Don't share that address, because it lets someone on your computer direct your agents. The page uses no tokens.

Keys: arrows move between agents, `/` starts a message, Enter sends it, Shift+Enter adds a line.

## From your phone

Run `/remote-control` in the session, then open the Claude app and choose Code. Your computer has to stay on, awake and online with Claude Code running.
