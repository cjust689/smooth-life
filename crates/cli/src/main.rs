//! Standalone console CLI for Smooth Life (`life.json`).
//! Works with any terminal, script, or coding agent (T3 Code, VS Code, Claude Code, Codex, Cursor, etc.).

mod buffer;
mod clock;

use clock::local_now;
use smooth_life_core::compat::{SemVer, SmoothCompat, TESTED_SMOOTH_MAX};
use smooth_life_core::date::Date;
use smooth_life_core::life::{
    DueState, HabitDef, HabitGroup, LifeData, Priority, ProjectPatch, ProjectStatus, TaskPatch,
};
use smooth_life_core::store::{self, Edit, StoreError};
use smooth_life_core::theme::Palette;
use std::path::{Path, PathBuf};

const VERSION: &str = env!("CARGO_PKG_VERSION");

const HELP: &str = "smooth-life — CLI for the Smooth Life desktop companion widget

Usage:
  smooth-life status [--json]
  smooth-life path
  smooth-life compat [--json]
  smooth-life water [+1|-1|set <n>]
  smooth-life meal [+1|-1|set <n>]
  smooth-life check <habit-id> [on|off|toggle]
  smooth-life habit list [--json]
  smooth-life habit add <id> <name> [--target <n>] [--unit <u>] [--group body|move] [--icon <name>]
  smooth-life habit target <id> <n>
  smooth-life habit remove <id>
  smooth-life task list [--all] [--json]
  smooth-life task add <text> [--project <id>] [--due <YYYY-MM-DD|today|tomorrow|+Nd>] [--high] [--source <tag>] [--link <url|uri|path>] [--thread <t3-thread-id>]
  smooth-life task update <id> [--text <text>] [--project <id|none>] [--due <YYYY-MM-DD|today|tomorrow|+Nd|none>] [--high|--normal] [--link <url|uri|path|none>] [--thread <t3-thread-id|none>]
  smooth-life task done <id>
  smooth-life task reopen <id>
  smooth-life task rm <id>
  smooth-life task clear-done
  smooth-life project list [--all] [--json]
  smooth-life project add <name> [--next <step>] [--link <url|uri|path>] [--thread <t3-thread-id>]
  smooth-life project update <id> [--name <name>] [--next <step>] [--link <url|uri|path|none>] [--thread <t3-thread-id|none>] [--status <active|waiting|done>]
  smooth-life project close <id>
  smooth-life project reopen <id>
  smooth-life project status <id> <active|waiting|done>
  smooth-life project rm <id>
  smooth-life followup list [--all] [--json]
  smooth-life followup add <who> <subject> [--contact <email|url>] [--due <YYYY-MM-DD|today|tomorrow|+Nd>] [--source <tag>]
  smooth-life followup update <id> [--who <who>] [--subject <subject>] [--contact <email|url|none>] [--due <YYYY-MM-DD|today|tomorrow|+Nd|none>]
  smooth-life followup done <id>
  smooth-life followup snooze <id> [days]
  smooth-life followup rm <id>
  smooth-life followup clear-done
  smooth-life buffer status [--json]
  smooth-life buffer list [--all|--drafts|--errors] [--channel <handle|service>] [--json]
  smooth-life buffer sync (--file <posts.json> | --stdin) [--org <name>] [--org-id <id>] [--thread <t3-thread-id>]
  smooth-life buffer clear
  smooth-life backup list [--json]
  smooth-life backup restore <YYYY-MM-DD>";

fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local").join("share")))
}

fn life_path() -> PathBuf {
    let lad = local_app_data();
    let env_over = std::env::var_os("SMOOTH_LIFE_DATA").map(PathBuf::from);
    smooth_life_core::resolve_life_path(lad.as_deref(), env_over.as_deref())
}

fn detect_smooth_version(lad: Option<&Path>) -> Option<SemVer> {
    let exe = lad?.join("Programs").join("Smooth").join("smooth.exe");
    if !exe.exists() {
        return None;
    }
    let out = std::process::Command::new(exe)
        .arg("--version")
        .output()
        .ok()?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    SemVer::parse(&stdout)
}

/// Why a command did not work.
enum Fail {
    /// Another app wrote to the file in between: the command can simply run again.
    Changed,
    Message(String),
}

impl From<String> for Fail {
    fn from(msg: String) -> Self {
        Self::Message(msg)
    }
}

impl From<&str> for Fail {
    fn from(msg: &str) -> Self {
        Self::Message(msg.into())
    }
}

impl From<StoreError> for Fail {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Changed => Self::Changed,
            other => Self::Message(other.to_string()),
        }
    }
}

/// Reads the data for a command that only shows it.
fn load(path: &Path) -> Result<LifeData, Fail> {
    Ok(store::read(path)?.unwrap_or_default())
}

/// Opens the data for a subcommand. Only the ones that change something take the lock.
fn open(path: &Path, sub: &str) -> Result<(Option<Edit>, LifeData), Fail> {
    if matches!(sub, "list") {
        return Ok((None, load(path)?));
    }
    let (edit, data) = Edit::begin(path)?;
    Ok((Some(edit), data))
}

fn save(edit: Option<Edit>, data: &LifeData) -> Result<(), Fail> {
    if let Some(edit) = edit {
        edit.commit(data, Date::of(local_now()))?;
    }
    Ok(())
}

fn has_flag(args: &[String], flag: &str) -> bool {
    args.iter().any(|a| a == flag)
}

fn flag_val(args: &[String], flag: &str) -> Option<String> {
    args.iter()
        .position(|a| a == flag)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn positionals(args: &[String], valued: &[&str], bools: &[&str]) -> Vec<String> {
    let mut out = vec![];
    let mut i = 0;
    while i < args.len() {
        let a = args[i].as_str();
        if valued.contains(&a) {
            i += 2;
            continue;
        }
        if bools.contains(&a) {
            i += 1;
            continue;
        }
        out.push(args[i].clone());
        i += 1;
    }
    out
}

fn run(args: &[String]) -> Result<(), Fail> {
    let path = life_path();
    let now = local_now();
    let today = Date::of(now);
    let cmd = args.first().map(String::as_str).unwrap_or("status");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };

    match cmd {
        "-h" | "--help" | "help" => {
            println!("{HELP}");
            Ok(())
        }
        "-V" | "--version" | "version" => {
            println!("smooth-life {VERSION}");
            Ok(())
        }
        "path" => {
            println!("{}", path.display());
            Ok(())
        }
        "compat" => {
            let lad = local_app_data();
            let smooth_ver = detect_smooth_version(lad.as_deref());
            let compat = SmoothCompat::evaluate(smooth_ver);
            let smooth_cfg = smooth_life_core::smooth_config_path(lad.as_deref());
            let theme_synced = compat.allow_smooth_theme_sync()
                && smooth_cfg
                    .as_deref()
                    .and_then(|p| Palette::load_from_smooth_file(p, true))
                    .is_some();
            if has_flag(rest, "--json") {
                let status = match compat {
                    SmoothCompat::Standalone => "standalone",
                    SmoothCompat::Compatible { .. } => "compatible",
                    SmoothCompat::UntestedNewer { .. } => "untested-newer",
                };
                let out = serde_json::json!({
                    "smooth_life_version": VERSION,
                    "tested_smooth_max": format!("{}.{}.x", TESTED_SMOOTH_MAX.0, TESTED_SMOOTH_MAX.1),
                    "smooth_version": smooth_ver.map(|v| v.to_string()),
                    "status": status,
                    "theme_sync_active": theme_synced,
                    "life_json": path.display().to_string(),
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
                );
            } else {
                println!(
                    "Smooth Life {VERSION} (tested with Smooth <= {}.{}.x)",
                    TESTED_SMOOTH_MAX.0, TESTED_SMOOTH_MAX.1
                );
                match compat {
                    SmoothCompat::Standalone => {
                        println!("Smooth: not detected (running standalone)")
                    }
                    SmoothCompat::Compatible { version } => println!(
                        "Smooth: {version} (compatible; theme sync {})",
                        if theme_synced { "active" } else { "default" }
                    ),
                    SmoothCompat::UntestedNewer { version } => {
                        println!("Smooth: {version} (newer than tested; using safe fallback theme)")
                    }
                }
                println!("Data: {}", path.display());
            }
            Ok(())
        }
        "status" => {
            let data = load(&path)?;
            let score = data.day_score(today);
            let streak = data.streak(today);
            if has_flag(rest, "--json") {
                let habits: Vec<_> = data
                    .enabled_habits()
                    .map(|h| {
                        let c = data.count(today, &h.id);
                        serde_json::json!({
                            "id": h.id,
                            "name": h.name,
                            "count": c,
                            "target": h.target,
                            "done": c >= h.target.max(1),
                            "streak": data.habit_streak(today, &h.id),
                        })
                    })
                    .collect();
                let mut out = serde_json::json!({
                    "date": today.key(),
                    "path": path.display().to_string(),
                    "percent": (score.ratio * 100.0).round() as u32,
                    "done": score.done,
                    "total": score.total,
                    "streak_days": streak,
                    "habits": habits,
                    "active_projects": data.projects.iter().filter(|p| p.status != ProjectStatus::Done).collect::<Vec<_>>(),
                    "open_tasks": data.sorted_tasks().into_iter().filter(|t| !t.done).collect::<Vec<_>>(),
                    "open_followups": data.sorted_followups(today).into_iter().filter(|f| !f.done).collect::<Vec<_>>(),
                });
                if data.has_posts() {
                    out["posts"] = buffer::summary(&data, now);
                }
                println!(
                    "{}",
                    serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
                );
                return Ok(());
            }
            println!(
                "Life Status ({}) — {}% ({}/{}) | {}d streak",
                today.key(),
                (score.ratio * 100.0).round() as u32,
                score.done,
                score.total,
                streak
            );
            for h in data.enabled_habits() {
                let c = data.count(today, &h.id);
                let mark = if c >= h.target.max(1) { "[x]" } else { "[ ]" };
                if h.is_counter() {
                    println!("  {mark} {:<14} {}/{} {}", h.name, c, h.target, h.unit);
                } else {
                    println!("  {mark} {}", h.name);
                }
            }
            let active: Vec<_> = data
                .projects
                .iter()
                .filter(|p| p.status != ProjectStatus::Done)
                .collect();
            if !active.is_empty() {
                println!("Projects ({}):", active.len());
                for p in active {
                    let (d, t) = data.project_tasks(&p.id);
                    let prog = if t > 0 {
                        format!(" [{d}/{t}]")
                    } else {
                        String::new()
                    };
                    let next = if p.next_step.is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", p.next_step)
                    };
                    println!("  {} {}{}{}", p.id, p.name, prog, next);
                }
            }
            let tasks: Vec<_> = data
                .sorted_tasks()
                .into_iter()
                .filter(|t| !t.done)
                .collect();
            if !tasks.is_empty() {
                println!("Tasks ({}):", tasks.len());
                for t in tasks {
                    let pri = if t.priority == Priority::High {
                        "!"
                    } else {
                        " "
                    };
                    let proj = t
                        .project
                        .as_deref()
                        .map(|p| format!(" #{p}"))
                        .unwrap_or_default();
                    let due = t
                        .due
                        .as_deref()
                        .map(|d| format!(" @{d}"))
                        .unwrap_or_default();
                    println!("  {pri} {} {}{}{}", t.id, t.text, proj, due);
                }
            }
            let fus: Vec<_> = data
                .sorted_followups(today)
                .into_iter()
                .filter(|f| !f.done)
                .collect();
            if !fus.is_empty() {
                println!("Follow-ups ({}):", fus.len());
                for f in fus {
                    let tag = match f.due_state(today) {
                        DueState::Overdue => " [OVERDUE]",
                        DueState::Today => " [TODAY]",
                        _ => "",
                    };
                    let subj = if f.subject.is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", f.subject)
                    };
                    println!("  {} {}{}{}", f.id, f.who, subj, tag);
                }
            }
            if data.has_posts() {
                println!(
                    "Posts: {} upcoming, {} drafts, {} failed",
                    data.upcoming_posts().len(),
                    data.draft_posts().len(),
                    data.failed_posts()
                );
            }
            Ok(())
        }
        "water" | "meal" | "meals" => {
            let id = if cmd == "water" { "water" } else { "meals" };
            let (edit, mut data) = open(&path, cmd)?;
            let res = match rest.first().map(String::as_str) {
                None | Some("+1") | Some("add") => data.step_habit(today, id, 1, now),
                Some("-1") | Some("sub") => data.step_habit(today, id, -1, now),
                Some("set") => {
                    let n: u16 = rest
                        .get(1)
                        .ok_or("missing number after set")?
                        .parse()
                        .map_err(|_| "invalid number")?;
                    data.set_habit(today, id, n, now)
                }
                Some(v) => {
                    let delta: i16 = v
                        .parse()
                        .map_err(|_| format!("expected +1, -1, set <n>, or integer, got '{v}'"))?;
                    data.step_habit(today, id, delta, now)
                }
            };
            let (c, t) = res.ok_or_else(|| format!("habit '{id}' not found"))?;
            save(edit, &data)?;
            println!("{id}: {c}/{t}");
            Ok(())
        }
        "check" => {
            let id = rest
                .first()
                .ok_or("usage: smooth-life check <habit-id> [on|off|toggle]")?;
            let (edit, mut data) = open(&path, cmd)?;
            let done = match rest.get(1).map(String::as_str) {
                None | Some("on") | Some("done") | Some("true") => {
                    let target = data
                        .habit(id)
                        .ok_or_else(|| format!("unknown habit '{id}'"))?
                        .target
                        .max(1);
                    data.set_habit(today, id, target, now);
                    true
                }
                Some("off") | Some("undo") | Some("false") => {
                    data.set_habit(today, id, 0, now)
                        .ok_or_else(|| format!("unknown habit '{id}'"))?;
                    false
                }
                Some("toggle") => data
                    .toggle_habit(today, id, now)
                    .ok_or_else(|| format!("unknown habit '{id}'"))?,
                Some(other) => return Err(format!("expected on|off|toggle, got '{other}'").into()),
            };
            save(edit, &data)?;
            println!("{id}: {}", if done { "done" } else { "open" });
            Ok(())
        }
        "habit" => run_habit(&path, rest),
        "task" => run_task(&path, rest, today, now),
        "project" => run_project(&path, rest, now),
        "followup" | "followups" => run_followup(&path, rest, today, now),
        "buffer" | "posts" => buffer::run(&path, rest, now),
        "backup" | "backups" => run_backup(&path, rest, now),
        other => {
            Err(format!("unknown command '{other}'. Run `smooth-life --help` for usage.").into())
        }
    }
}

fn run_habit(path: &Path, args: &[String]) -> Result<(), Fail> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let (edit, mut data) = open(path, sub)?;
    match sub {
        "list" => {
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&data.habits).map_err(|e| e.to_string())?
                );
            } else {
                for h in &data.habits {
                    println!(
                        "{:<12} {:<16} target={} unit={} enabled={}",
                        h.id, h.name, h.target, h.unit, h.enabled
                    );
                }
            }
            Ok(())
        }
        "add" => {
            let pos = positionals(rest, &["--target", "--unit", "--group", "--icon"], &[]);
            if pos.len() < 2 {
                return Err("usage: smooth-life habit add <id> <name> [--target N] [--unit U] [--group body|move] [--icon I]".into());
            }
            let id = pos[0].trim().to_ascii_lowercase();
            if data.habit(&id).is_some() {
                return Err(format!("habit '{id}' already exists").into());
            }
            let target = flag_val(rest, "--target")
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(1)
                .max(1);
            let unit = flag_val(rest, "--unit").unwrap_or_default();
            let group = match flag_val(rest, "--group").as_deref() {
                Some("move") => HabitGroup::Move,
                _ => HabitGroup::Body,
            };
            let icon = flag_val(rest, "--icon").unwrap_or_else(|| id.clone());
            data.habits.push(HabitDef {
                id: id.clone(),
                name: pos[1..].join(" "),
                group,
                target,
                unit,
                icon,
                enabled: true,
                ..Default::default()
            });
            save(edit, &data)?;
            println!("added habit {id}");
            Ok(())
        }
        "target" => {
            if rest.len() < 2 {
                return Err("usage: smooth-life habit target <id> <n>".into());
            }
            let n: u16 = rest[1].parse().map_err(|_| "invalid target number")?;
            let h = data
                .habits
                .iter_mut()
                .find(|h| h.id.eq_ignore_ascii_case(&rest[0]))
                .ok_or("habit not found")?;
            h.target = n.max(1);
            let (hid, htarget) = (h.id.clone(), h.target);
            save(edit, &data)?;
            println!("{hid}: target={htarget}");
            Ok(())
        }
        "remove" | "rm" => {
            let id = rest.first().ok_or("usage: smooth-life habit remove <id>")?;
            let before = data.habits.len();
            data.habits.retain(|h| !h.id.eq_ignore_ascii_case(id));
            if data.habits.len() == before {
                return Err(format!("habit '{id}' not found").into());
            }
            save(edit, &data)?;
            println!("removed habit {id}");
            Ok(())
        }
        other => Err(format!("unknown habit subcommand '{other}'").into()),
    }
}

fn run_task(path: &Path, args: &[String], today: Date, now: i64) -> Result<(), Fail> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let (edit, mut data) = open(path, sub)?;
    match sub {
        "list" => {
            let all = has_flag(rest, "--all");
            let items: Vec<_> = data
                .sorted_tasks()
                .into_iter()
                .filter(|t| all || !t.done)
                .collect();
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&items).map_err(|e| e.to_string())?
                );
            } else if items.is_empty() {
                println!("No tasks.");
            } else {
                for t in items {
                    let mark = if t.done { "[x]" } else { "[ ]" };
                    let pri = if t.priority == Priority::High {
                        "!"
                    } else {
                        " "
                    };
                    let proj = t
                        .project
                        .as_deref()
                        .map(|p| format!(" #{p}"))
                        .unwrap_or_default();
                    let due = t
                        .due
                        .as_deref()
                        .map(|d| format!(" @{d}"))
                        .unwrap_or_default();
                    println!("{mark}{pri} {} {}{}{}", t.id, t.text, proj, due);
                }
            }
            Ok(())
        }
        "add" => {
            let project = flag_val(rest, "--project");
            let due = flag_val(rest, "--due");
            let thread = flag_val(rest, "--thread");
            let link = flag_val(rest, "--link");
            let priority = if has_flag(rest, "--high") {
                Priority::High
            } else {
                Priority::Normal
            };
            let source = flag_val(rest, "--source").unwrap_or_else(|| "agent".into());
            let text = positionals(
                rest,
                &["--project", "--due", "--source", "--thread", "--link"],
                &["--high"],
            )
            .join(" ");
            let id = if project.is_some()
                || due.is_some()
                || priority == Priority::High
                || thread.is_some()
                || link.is_some()
            {
                data.add_task_parts(&text, project, due, priority, thread, link, now, &source)
            } else {
                data.add_task(&text, today, now, &source)
            }
            .ok_or("task text cannot be empty")?;
            save(edit, &data)?;
            println!("{id}");
            Ok(())
        }
        "update" => {
            let id = rest.first().ok_or("usage: smooth-life task update <id> [--text T] [--project ID|none] [--due D|none] [--high|--normal] [--link U|none] [--thread ID|none]")?;
            let flags = &rest[1..];
            let text = flag_val(flags, "--text");
            let project = flag_val(flags, "--project");
            let due = flag_val(flags, "--due");
            let thread = flag_val(flags, "--thread");
            let link = flag_val(flags, "--link");
            let priority = if has_flag(flags, "--high") {
                Some(Priority::High)
            } else if has_flag(flags, "--normal") {
                Some(Priority::Normal)
            } else {
                None
            };
            let proj_opt = project
                .as_deref()
                .map(|s| (!s.eq_ignore_ascii_case("none")).then_some(s));
            let due_opt = due
                .as_deref()
                .map(|s| (!s.eq_ignore_ascii_case("none")).then_some(s));
            let thread_opt = thread
                .as_deref()
                .map(|s| (!s.eq_ignore_ascii_case("none")).then_some(s));
            let link_opt = link
                .as_deref()
                .map(|s| (!s.eq_ignore_ascii_case("none")).then_some(s));
            let patch = TaskPatch {
                text: text.as_deref(),
                project: proj_opt,
                due: due_opt,
                priority,
                t3_thread_id: thread_opt,
                link: link_opt,
            };
            if !data.update_task(id, patch, today) {
                return Err(format!("task '{id}' not found").into());
            }
            save(edit, &data)?;
            println!("updated {id}");
            Ok(())
        }
        "done" | "reopen" => {
            let id = rest.first().ok_or("missing task id")?;
            let target_done = sub == "done";
            let t = data
                .tasks
                .iter_mut()
                .find(|t| t.id.eq_ignore_ascii_case(id))
                .ok_or("task not found")?;
            t.done = target_done;
            t.completed_at = target_done.then_some(now);
            let tid = t.id.clone();
            save(edit, &data)?;
            println!("{tid}: {}", if target_done { "done" } else { "open" });
            Ok(())
        }
        "rm" | "delete" => {
            let id = rest.first().ok_or("missing task id")?;
            if !data.delete_task(id) {
                return Err(format!("task '{id}' not found").into());
            }
            save(edit, &data)?;
            println!("deleted {id}");
            Ok(())
        }
        "clear-done" => {
            let n = data.clear_done_tasks();
            save(edit, &data)?;
            println!("cleared {n}");
            Ok(())
        }
        other => Err(format!("unknown task subcommand '{other}'").into()),
    }
}

fn run_project(path: &Path, args: &[String], now: i64) -> Result<(), Fail> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let (edit, mut data) = open(path, sub)?;
    match sub {
        "list" => {
            let all = has_flag(rest, "--all");
            let items: Vec<_> = data
                .projects
                .iter()
                .filter(|p| all || p.status != ProjectStatus::Done)
                .collect();
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&items).map_err(|e| e.to_string())?
                );
            } else if items.is_empty() {
                println!("No projects.");
            } else {
                for p in items {
                    let (d, t) = data.project_tasks(&p.id);
                    println!(
                        "{} [{:?}] {} ({d}/{t}) {}",
                        p.id, p.status, p.name, p.next_step
                    );
                }
            }
            Ok(())
        }
        "add" => {
            let next = flag_val(rest, "--next").unwrap_or_default();
            let thread = flag_val(rest, "--thread");
            let link = flag_val(rest, "--link");
            let name = positionals(rest, &["--next", "--thread", "--link"], &[]).join(" ");
            let id = data
                .add_project(&name, &next, thread, link, now)
                .ok_or("project name cannot be empty")?;
            save(edit, &data)?;
            println!("{id}");
            Ok(())
        }
        "update" => {
            let id = rest.first().ok_or("usage: smooth-life project update <id> [--name N] [--next S] [--link U|none] [--thread ID|none] [--status active|waiting|done]")?;
            let flags = &rest[1..];
            let name = flag_val(flags, "--name");
            let next = flag_val(flags, "--next");
            let thread = flag_val(flags, "--thread");
            let link = flag_val(flags, "--link");
            let status = match flag_val(flags, "--status")
                .as_deref()
                .map(str::to_ascii_lowercase)
                .as_deref()
            {
                None => None,
                Some("active") => Some(ProjectStatus::Active),
                Some("waiting") => Some(ProjectStatus::Waiting),
                Some("done" | "closed") => Some(ProjectStatus::Done),
                Some(other) => return Err(format!("unknown status '{other}'").into()),
            };
            let thread_opt = thread
                .as_deref()
                .map(|s| (!s.eq_ignore_ascii_case("none")).then_some(s));
            let link_opt = link
                .as_deref()
                .map(|s| (!s.eq_ignore_ascii_case("none")).then_some(s));
            let patch = ProjectPatch {
                name: name.as_deref(),
                next_step: next.as_deref(),
                t3_thread_id: thread_opt,
                link: link_opt,
                status,
            };
            if !data.update_project(id, patch, now) {
                return Err(format!("project '{id}' not found").into());
            }
            save(edit, &data)?;
            println!("updated {id}");
            Ok(())
        }
        "close" | "reopen" => {
            let id = rest.first().ok_or("missing project id")?;
            let status = if sub == "close" {
                ProjectStatus::Done
            } else {
                ProjectStatus::Active
            };
            if !data.set_project_status(id, status, now) {
                return Err(format!("project '{id}' not found").into());
            }
            save(edit, &data)?;
            println!("{id}: {status:?}");
            Ok(())
        }
        "status" => {
            if rest.len() < 2 {
                return Err("usage: smooth-life project status <id> <active|waiting|done>".into());
            }
            let status = match rest[1].to_ascii_lowercase().as_str() {
                "active" => ProjectStatus::Active,
                "waiting" => ProjectStatus::Waiting,
                "done" | "closed" => ProjectStatus::Done,
                other => return Err(format!("unknown status '{other}'").into()),
            };
            if !data.set_project_status(&rest[0], status, now) {
                return Err(format!("project '{}' not found", rest[0]).into());
            }
            save(edit, &data)?;
            println!("{}: {status:?}", rest[0]);
            Ok(())
        }
        "rm" | "delete" => {
            let id = rest.first().ok_or("missing project id")?;
            if !data.delete_project(id) {
                return Err(format!("project '{id}' not found").into());
            }
            save(edit, &data)?;
            println!("deleted {id}");
            Ok(())
        }
        other => Err(format!("unknown project subcommand '{other}'").into()),
    }
}

fn run_followup(path: &Path, args: &[String], today: Date, now: i64) -> Result<(), Fail> {
    let sub = args.first().map(String::as_str).unwrap_or("list");
    let rest = if args.is_empty() { &[][..] } else { &args[1..] };
    let (edit, mut data) = open(path, sub)?;
    match sub {
        "list" => {
            let all = has_flag(rest, "--all");
            let items: Vec<_> = data
                .sorted_followups(today)
                .into_iter()
                .filter(|f| all || !f.done)
                .collect();
            if has_flag(rest, "--json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&items).map_err(|e| e.to_string())?
                );
            } else if items.is_empty() {
                println!("No follow-ups.");
            } else {
                for f in items {
                    let mark = if f.done { "[x]" } else { "[ ]" };
                    let due = f
                        .due
                        .as_deref()
                        .map(|d| format!(" @{d}"))
                        .unwrap_or_default();
                    println!("{mark} {} {} — {}{}", f.id, f.who, f.subject, due);
                }
            }
            Ok(())
        }
        "add" => {
            let contact = flag_val(rest, "--contact").unwrap_or_default();
            let due = flag_val(rest, "--due");
            let source = flag_val(rest, "--source").unwrap_or_else(|| "agent".into());
            let pos = positionals(rest, &["--contact", "--due", "--source"], &[]);
            let id = if pos.len() >= 2 && contact.is_empty() && due.is_none() && pos[0].contains(" - ") {
                data.add_followup(&pos.join(" "), today, now, &source)
            } else if pos.len() >= 2 {
                data.add_followup_parts(&pos[0], &pos[1..].join(" "), &contact, due.or_else(|| Some(today.key())), now, &source)
            } else if pos.len() == 1 {
                data.add_followup(&pos[0], today, now, &source)
            } else {
                None
            }
            .ok_or("usage: smooth-life followup add <who> <subject> [--contact email|url] [--due YYYY-MM-DD|today|tomorrow]")?;
            save(edit, &data)?;
            println!("{id}");
            Ok(())
        }
        "update" => {
            let id = rest.first().ok_or("usage: smooth-life followup update <id> [--who W] [--subject S] [--contact C|none] [--due D|none]")?;
            let flags = &rest[1..];
            let who = flag_val(flags, "--who");
            let subject = flag_val(flags, "--subject");
            let contact_raw = flag_val(flags, "--contact");
            let contact = contact_raw.as_deref().map(|s| {
                if s.eq_ignore_ascii_case("none") {
                    ""
                } else {
                    s
                }
            });
            let due = flag_val(flags, "--due");
            let due_opt = due
                .as_deref()
                .map(|s| (!s.eq_ignore_ascii_case("none")).then_some(s));
            if !data.update_followup(
                id,
                who.as_deref(),
                subject.as_deref(),
                contact,
                due_opt,
                today,
            ) {
                return Err(format!("follow-up '{id}' not found").into());
            }
            save(edit, &data)?;
            println!("updated {id}");
            Ok(())
        }
        "done" | "reopen" => {
            let id = rest.first().ok_or("missing follow-up id")?;
            let target_done = sub == "done";
            let f = data
                .followups
                .iter_mut()
                .find(|f| f.id.eq_ignore_ascii_case(id))
                .ok_or("follow-up not found")?;
            f.done = target_done;
            f.completed_at = target_done.then_some(now);
            let fid = f.id.clone();
            save(edit, &data)?;
            println!("{fid}: {}", if target_done { "done" } else { "open" });
            Ok(())
        }
        "snooze" => {
            let id = rest.first().ok_or("missing follow-up id")?;
            let days: i64 = rest.get(1).and_then(|s| s.parse().ok()).unwrap_or(1);
            let next = data
                .snooze_followup(id, days, today)
                .ok_or("follow-up not found")?;
            save(edit, &data)?;
            println!("{id}: snoozed to {next}");
            Ok(())
        }
        "rm" | "delete" => {
            let id = rest.first().ok_or("missing follow-up id")?;
            if !data.delete_followup(id) {
                return Err(format!("follow-up '{id}' not found").into());
            }
            save(edit, &data)?;
            println!("deleted {id}");
            Ok(())
        }
        "clear-done" => {
            let n = data.clear_done_followups();
            save(edit, &data)?;
            println!("cleared {n}");
            Ok(())
        }
        other => Err(format!("unknown followup subcommand '{other}'").into()),
    }
}

fn run_backup(path: &Path, args: &[String], now: i64) -> Result<(), Fail> {
    match args.first().map(String::as_str).unwrap_or("list") {
        "list" => {
            let days: Vec<String> = store::backups(path).into_iter().map(Date::key).collect();
            if has_flag(args, "--json") {
                let out = serde_json::json!({
                    "folder": store::backup_dir(path).display().to_string(),
                    "days": days,
                });
                println!(
                    "{}",
                    serde_json::to_string_pretty(&out).map_err(|e| e.to_string())?
                );
            } else if days.is_empty() {
                println!("No backups yet. One is kept before the first change of each day.");
            } else {
                println!("Backups in {}:", store::backup_dir(path).display());
                days.iter().for_each(|d| println!("  {d}"));
            }
            Ok(())
        }
        "restore" => {
            let day = args
                .get(1)
                .and_then(|d| Date::parse(d))
                .ok_or("usage: smooth-life backup restore <YYYY-MM-DD>")?;
            let kept = store::restore(path, day, now)?;
            println!("restored {}", day.key());
            if let Some(file) = kept {
                println!("the replaced file is kept at {}", file.display());
            }
            Ok(())
        }
        other => Err(format!("unknown backup subcommand '{other}'").into()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut result = run(&args);
    for _ in 1..store::CHANGE_ATTEMPTS {
        if !matches!(result, Err(Fail::Changed)) {
            break;
        }
        result = run(&args);
    }
    let msg = match result {
        Ok(()) => return,
        Err(Fail::Changed) => StoreError::Changed.to_string(),
        Err(Fail::Message(msg)) => msg,
    };
    eprintln!("smooth-life: {msg}");
    std::process::exit(1);
}
