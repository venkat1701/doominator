# Setting up doominator with an agent

This page is for a coding agent. A person can give it to one by saying:

> Read https://raw.githubusercontent.com/venkat1701/doominator/main/SETUP.md and set up doominator for me.

Agent: do the steps in order. If one fails, show the person the message and stop.

## 1. Check what is there

```sh
git --version      # 2.29 or newer
claude --version
```

If either is missing, say so and ask before installing it.

## 2. Install

On macOS or Linux:

```sh
curl -fsSL https://github.com/venkat1701/doominator/releases/latest/download/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://github.com/venkat1701/doominator/releases/latest/download/install.ps1 | iex
```

Neither needs `sudo` or an administrator. Running it again updates doominator.

## 3. Check that it worked

Your shell may not have the new PATH yet, so use the full path. On Windows the
program is `doom.exe` in the same folder.

```sh
~/.doominator/app/plugin/bin/doom --version
claude plugin list
```

The list should have `doom@doominator`, enabled. If it doesn't, or anything else
seems off, run `~/.doominator/app/plugin/bin/doom doctor`. It checks everything,
adds the plugin if it is missing, and says what else to do.

## 4. Ask about joining the team

Without joining, doominator only warns about branches that teammates have pushed.
Joining lets the agents work things out with each other, but it shares more.
**Do not join until the person says yes.** Tell them this first:

> Everyone in the team will be able to see your name, your changed source files
> before you commit them, commits you haven't pushed, the first line of each task
> you give Claude, your agent's messages, and which code files it has read. It
> goes straight to their computers, encrypted, and not to GitHub.

If they agree, ask whether a teammate sent them a link that starts with `doom1-`,
and which name teammates should see. With a link, run this in the project's folder. Elsewhere,
it finds the project among the folders where they have used Claude Code:

```sh
~/.doominator/app/plugin/bin/doom join LINK --name "NAME"
```

It prints a code. The person who sent the link has to approve it.

Without a link, they can start the team. This prints the line to send to others:

```sh
~/.doominator/app/plugin/bin/doom invite --name "NAME"
```

Only the person decides who gets in, so never run `doom approve` by yourself.

To stop sharing later: `doom leave`.

## 5. Tell the person what to do next

- In Claude Code windows that are already open, they type `/reload-plugins`. New
  ones have the plugin. Then type `/doom`.
- `doom ui`, in a new terminal, opens a page with all their agents.
- `doom invite` also prints one line that installs doominator for a teammate and
  asks to join.
