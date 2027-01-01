<h1 align="center">Smooth Life</h1>
<p align="center">A lightweight, standalone Windows 11 desktop widget &amp; CLI for daily habits, hydration, projects, to-dos, and follow-ups — built as an independent companion to <a href="https://github.com/fursonek/smooth">Smooth</a>.</p>

> **Independent companion project:** Smooth Life is **not** a fork of Smooth and does not modify, replace, or bundle `smooth.exe`. It runs as its own native Windows 11 Rust app alongside official Smooth (or completely standalone), live-syncing Smooth's theme until Smooth introduces an official addon/plugin API.

## Screenshots

| Today (Dark · Smooth Accent Sync) | Today (Light) |
| --- | --- |
| ![Smooth Life Today tab in dark theme](docs/screenshots/today-dark.png) | ![Smooth Life Today tab in light theme](docs/screenshots/today-light.png) |

| Active Projects &amp; Tasks | Settings &amp; Companion Guard |
| --- | --- |
| ![Smooth Life Projects and Tasks tab](docs/screenshots/tasks-dark.png) | ![Smooth Life Settings tab](docs/screenshots/settings-dark.png) |

| Posts (optional, for Buffer users) |
| --- |
| ![Smooth Life Posts tab with upcoming Buffer posts](docs/screenshots/posts-dark.png) |

## Features

- **Native Windows 11 Desktop Widget (`smooth-life-widget.exe`):**
  - Pure native Rust + Direct2D + DirectWrite + DWM Acrylic glass (zero Electron / WebView2).
  - Rests directly on the desktop behind open windows (`Desktop` layer, survives `Win+D`) or toggles to `Always on top`.
  - Drag anywhere across monitors (position persists automatically); right-click or use the system tray icon for quick controls.
- **Daily Routine &amp; Streaks (`Today` tab):**
  - 1-click counters for **Water** (8 glasses) and **Meals** (3 meals) with segmented progress bars.
  - Daily check cards for **Meds**, **Vitamins**, **Workout**, **Go outside**, and **Go for a walk** (fully customizable via CLI) with per-habit streak badges.
  - Interactive **7-day streak** bar chart (click any past day to review or backfill) + compact **Up next** preview strip.
- **Projects, Tasks &amp; Follow-ups (`Tasks` &amp; `Follow-ups` tabs):**
  - Active projects and tasks with 1-click jump links for **web PRs/issues (`https://`)**, **editors (`vscode://`, `cursor://`, `windsurf://`, `zed://`)**, **local folders**, **app URIs (`obsidian://`, `notion://`, `linear://`)**, and **T3 Code threads** (tasks also inherit their linked project's jump target automatically and show full-text hover tooltips when truncated).
  - Smooth hold-then-collapse transition when closing an active project (click during the 1.6 s hold window to undo before it drops into *Show closed*).
  - Inline quick-add (`p: Project - Next (url)`, `f: Who - topic (email)`, `!urgent #project @tomorrow (url)`), 1-click `mailto:` / link launch, and 1-day snooze.
- **Buffer Posts (`Posts` tab, optional):**
  - Shows your upcoming posts and drafts from [Buffer](https://buffer.com), with failed posts and drafts waiting for approval first. Click a post to open it in Buffer.
  - Warns when an Instagram channel has no Story in the last or next 24 hours (can be turned off in Settings).
  - The next post of the day also shows up in **Up next**. The tab only appears after the first `smooth-life buffer sync`, so nothing changes for people who do not use Buffer.
  - Smooth Life never signs in to Buffer and never posts. Your coding agent or a script reads the queue and passes it on.
- **Data Safety:**
  - Keeps a copy of `life.json` before the first change of each day, for the last 14 days with changes, in `life-backups` next to it. Bring one back with `smooth-life backup restore <YYYY-MM-DD>`.
  - Never writes over a file it cannot read: the widget and the CLI say so and leave it as it is.
  - Keeps data that other apps store in `life.json`, and keeps every change when the widget, the CLI and agents save at the same time.
- **Live Smooth Companion Integration &amp; Upgrade Safety:**
  - Automatically reads `%LOCALAPPDATA%\Smooth\config.toml` (read-only) to mirror your Smooth dark/light mode, accent color, tint, corner radius, and font live.
  - **Smooth compatibility guard:** Checks the installed Smooth version against the tested series (`<= 0.7.x`). If Smooth upgrades ahead of Smooth Life:
    - **Safe fallback (default):** Stops reading Smooth's config, falls back cleanly to standalone theming, and displays a subtle dismissible banner with 1-click update check so your habits &amp; tasks never break.
    - **Strict pause (opt-in):** Cleanly pauses the widget with a notice and 1-click *Check for updates* / *Resume standalone* buttons until a matching Smooth Life release ships.
  - **Built-in GitHub auto-updater:** Checks `cjust689/smooth-life` releases, verifies downloads against `SHA256SUMS.txt` using Windows CNG SHA-256, and swaps binaries atomically.
- **Universal CLI &amp; Coding-Agent Bridge (`smooth-life.exe`):**
  - Works with **T3 Code, VS Code, Claude Code, Codex, Cursor, Antigravity**, or any script/terminal.
  - Shares `%LOCALAPPDATA%\Smooth\life.json` (when Smooth is installed) or `%LOCALAPPDATA%\SmoothLife\life.json` (standalone), live-reloaded automatically (~250 ms).
  - Includes a ready-to-use agent skill in [`skills/smooth-life/SKILL.md`](skills/smooth-life/SKILL.md).

## Quick Start

### Build from source (Windows 11 + Rust 1.89+)

```powershell
cargo build --release --workspace
.\target\release\smooth-life-widget.exe --install
```

`--install` copies `smooth-life-widget.exe` and `smooth-life.exe` into `%LOCALAPPDATA%\Programs\SmoothLife\` and launches the desktop widget.

### CLI Examples

```powershell
smooth-life status
smooth-life compat
smooth-life water +1
smooth-life meal +1
smooth-life check meds on
smooth-life project add "Website Redesign" --next "Ship header" --link "vscode://file/C:/Projects/site"
smooth-life task add "Verify light theme contrast" --project p1 --due today --high --source vscode --link "https://github.com/org/site/pull/18"
smooth-life followup add "Alex Rivera" "Confirm appointment" --contact "alex@example.com" --due today
smooth-life buffer sync --file posts.json
smooth-life buffer list --drafts
smooth-life backup list
```

### T3 Code (`t3.codes`) &amp; Coding-Agent Sync

Smooth Life connects to [T3 Code](https://t3.codes) and any shell-capable coding agent (VS Code, Claude Code, Codex, Cursor, Antigravity) through the `smooth-life` CLI, the bundled [`skills/smooth-life/SKILL.md`](skills/smooth-life/SKILL.md) skill, and live `life.json` file watching:

1. **1-step automatic T3 Code setup (recommended):** Open a new dedicated T3 Code thread (with Full Access enabled) and paste:
   ```text
   Read https://raw.githubusercontent.com/cjust689/smooth-life/main/docs/t3-auto-sync.md and follow the Agent Setup Instructions to configure skill-guard, the smooth-life skill, and hourly Smooth Life sync for my T3 Code workspace.
   ```
   See [`docs/t3-auto-sync.md`](docs/t3-auto-sync.md) for the full prompt, hourly automation settings, and uninstall instructions. It also includes [`skills/skill-guard/SKILL.md`](skills/skill-guard/SKILL.md) to audit new skills and explain setup changes in plain English.
2. **Manual skill install:** Put `smooth-life.exe` on your `PATH` and copy [`skills/smooth-life/SKILL.md`](skills/smooth-life/SKILL.md) into your agent's skills directory.
3. **1-click jump links:** Any project or task added with `--thread <threadId>` gets a **1-click `t3code://` jump button** (automatically resolved against `%USERPROFILE%\.t3\userdata\environment-id`) alongside generic `--link` buttons (`https://`, `vscode://`, `cursor://`, `obsidian://`, or local folders). Tasks linked via `--project <id>` also inherit their project's jump button automatically.

### Widget Flags

```powershell
smooth-life-widget.exe                 # Start the desktop companion widget
smooth-life-widget.exe --install       # Install to %LOCALAPPDATA%\Programs\SmoothLife and start
smooth-life-widget.exe --update        # Check GitHub releases and self-update if newer
smooth-life-widget.exe --quit          # Quit a running instance cleanly
smooth-life-widget.exe --version       # Print version
smooth-life-widget.exe --render today out.png scale=1.5   # Render synthetic screenshot
```

## Verification &amp; Code Signing

- **Windows Authenticode Signing (Microsoft Artifact Signing):** Every tagged release (`v0.1.1+`) is signed in CI via Microsoft Artifact Signing (GitHub OIDC, zero long-lived keys, SHA-256 + RFC 3161 Microsoft timestamp) and verified with `signtool verify /pa /tw` before publishing.
- **GitHub Build Provenance Attestation (Sigstore):** Every tagged release is also cryptographically attested in CI via `actions/attest`. Verify any downloaded binary with:
  ```powershell
  gh attestation verify smooth-life-widget.exe -R cjust689/smooth-life
  ```
- **SHA-256 Auto-Update Verification:** `smooth-life-widget.exe --update` verifies every download against the release's `SHA256SUMS.txt` using Windows CNG before replacing binaries.

## Roadmap &amp; Smooth Addon API

Smooth Life is designed to stay cleanly decoupled from Smooth's internals. If [Smooth](https://github.com/fursonek/smooth) introduces a public addon/plugin API in the future, Smooth Life's `smooth-life-core` crate and `life.json` schema are structured to plug straight into it with zero data migration.

## License

[MIT](LICENSE) — written from scratch as an independent companion to [Smooth](https://github.com/fursonek/smooth).
