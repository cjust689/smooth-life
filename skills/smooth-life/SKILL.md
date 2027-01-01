---
name: smooth-life
description: Read and update the Smooth Life desktop companion widget (daily hydration, meals, meds, vitamins, workout/walk/outside, streaks, active projects with jump links, to-dos, and follow-ups) via the `smooth-life` CLI and shared `life.json`. Use whenever the user asks to log a habit, check their daily status, add or complete a task or reminder, track or close out a project, or queue/snooze a follow-up. Works with T3 Code, VS Code, Claude Code, Codex, Cursor, Antigravity, and any shell-capable agent.
---

# Smooth Life (`smooth-life`)

Smooth Life is a standalone Windows 11 desktop companion widget backed by a single live-reloaded `life.json` file (`%LOCALAPPDATA%\Smooth\life.json` when Smooth is installed, or `%LOCALAPPDATA%\SmoothLife\life.json` standalone). The widget watches that file and refreshes automatically (~250–300 ms) whenever the `smooth-life` CLI updates it.

## CLI location

Run `smooth-life` directly if it is on `PATH`, or invoke the installed binary explicitly:

```powershell
smooth-life status
# fallback paths if not on PATH:
& "$env:LOCALAPPDATA\Programs\SmoothLife\smooth-life.exe" status
# or:
& "$env:USERPROFILE\.t3\bin\smooth-life.exe" status
```

## Common commands

```powershell
# Inspect today's status, streak, open projects, tasks, and follow-ups
smooth-life status --json
smooth-life compat --json

# Daily routine
smooth-life water +1
smooth-life meal +1
smooth-life check meds on
smooth-life check vitamins on
smooth-life check workout on
smooth-life check outside on
smooth-life check walk on

# Projects (link any URL, editor URI, local folder via --link, and/or a T3 Code thread id via --thread)
smooth-life project add "Website Redesign" --next "Ship responsive header" --link "https://github.com/org/site/pull/18" --thread "<thread-id>"
smooth-life project add "API Server" --next "Fix auth tests" --link "vscode://file/C:/Projects/api"
smooth-life project update p1 --next "Merge after CI green" --status waiting --link "vscode://file/C:/Projects/api"
smooth-life project close p1
smooth-life project list --all --json

# To-dos (attach --thread and/or --link for 1-click jump buttons back to the source)
smooth-life task add "Review release notes" --project p1 --due tomorrow --high --source t3 --thread "<thread-id>" --link "https://github.com/org/site/pull/18"
smooth-life task update t1 --due today --high --link "https://..." --thread "<thread-id>"
smooth-life task done t1
smooth-life task list --all --json

# Follow-ups (email addresses become 1-click mailto links)
smooth-life followup add "Alex Rivera" "Confirm schedule" --contact "alex@example.com" --due today --source t3
smooth-life followup update f1 --subject "Updated schedule" --due tomorrow
smooth-life followup snooze f1 1
smooth-life followup done f1
smooth-life followup list --all --json

# Customize habits / daily targets
smooth-life habit target water 10
smooth-life habit add stretch "Stretch" --group move --icon workout
```

## Guidelines for agents

- Always prefer the `smooth-life` CLI over editing `life.json` directly so writes stay atomic and schema-safe.
- Pass `--source <tool>` (e.g. `t3`, `vscode`, `claude`, `codex`, `cursor`, `antigravity`) when adding tasks or follow-ups on the user's behalf so the widget displays the origin badge.
- Always pass `--thread <threadId>` on projects and tasks created from a T3 Code thread, and `--link <url|uri|path>` for any relevant PR, issue, app/workspace (`vscode://file/...`, `cursor://file/...`, `https://github.com/...`, `obsidian://...`, or local repo folder) so the user always has a 1-click jump button straight back to the source.
- When the user closes out a project or finishes a milestone in a T3 thread, offer or run `smooth-life project close <id>` / `smooth-life task done <id>` so Smooth Life stays accurate without manual bookkeeping.
