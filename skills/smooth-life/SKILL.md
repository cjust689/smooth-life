---
name: smooth-life
description: Read and update the Smooth Life desktop companion widget (daily hydration, meals, meds, vitamins, workout/walk/outside, streaks, projects, to-dos, and follow-ups) via the `smooth-life` CLI and shared `life.json`. Works with T3 Code, VS Code, Claude Code, Codex, Cursor, and any shell-capable agent.
---

# Smooth Life (`smooth-life`)

Smooth Life is a standalone Windows 11 desktop companion widget for Smooth backed by a single live-reloaded `life.json` file (`%LOCALAPPDATA%\Smooth\life.json` when Smooth is installed, or `%LOCALAPPDATA%\SmoothLife\life.json` standalone).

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

# Projects (link any URL, editor URI, local folder, and/or T3 Code thread)
smooth-life project add "Website Redesign" --next "Ship responsive header" --link "https://github.com/org/site/pull/18"
smooth-life project add "API Server" --next "Fix auth tests" --link "vscode://file/C:/Projects/api"
smooth-life project update p1 --next "Merge after CI green" --status waiting
smooth-life project close p1
smooth-life project list --all --json

# To-dos (attach --link and/or --thread for 1-click jump buttons back to the source)
smooth-life task add "Review release notes" --project p1 --due tomorrow --high --source vscode --link "https://github.com/org/site/pull/18"
smooth-life task update t1 --due today --high --link "https://..." --thread "<thread-id>"
smooth-life task done t1
smooth-life task list --all --json

# Follow-ups (email addresses become 1-click mailto links)
smooth-life followup add "Alex Rivera" "Confirm schedule" --contact "alex@example.com" --due today --source agent
smooth-life followup snooze f1 1
smooth-life followup done f1
smooth-life followup list --all --json

# Customize habits / daily targets
smooth-life habit target water 10
smooth-life habit add stretch "Stretch" --group move --icon workout
```

## Guidelines for agents

- Prefer the `smooth-life` CLI over editing `life.json` directly so writes stay atomic and schema-safe.
- Pass `--source <tool>` (e.g. `t3`, `vscode`, `claude`, `codex`, `cursor`) when adding tasks or follow-ups so the widget displays the origin badge.
- Pass `--link <url|uri|path>` on projects and tasks for 1-click jump buttons to PRs, VS Code/Cursor workspaces, Obsidian notes, or local folders, and `--thread <threadId>` whenever creating a project or task from a T3 Code thread so the user can always jump straight back to its origin.
