//! Life Status domain model: daily hydration, meals, meds, vitamins, movement, streaks,
//! projects (with generic URL/editor/folder links and optional T3 thread IDs), tasks, follow-ups,
//! and gentle reminders. Backed by a single atomic `life.json` file.

use crate::date::{minutes, Date, DAY};
use crate::posts::{BufferSyncMeta, SocialPost};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const KEEP_DAYS: i64 = 120;
pub const STREAK_THRESHOLD: f32 = 0.70;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReminderCfg {
    pub reminders: bool,
    pub water_interval_minutes: u32,
    pub meds_hour: u8,
    pub move_hour: u8,
    pub wake_hour: u8,
    pub sleep_hour: u8,
}

impl Default for ReminderCfg {
    fn default() -> Self {
        Self {
            reminders: true,
            water_interval_minutes: 90,
            meds_hour: 10,
            move_hour: 15,
            wake_hour: 8,
            sleep_hour: 22,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HabitGroup {
    #[default]
    Body,
    Move,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HabitDef {
    pub id: String,
    pub name: String,
    pub group: HabitGroup,
    pub target: u16,
    pub unit: String,
    pub icon: String,
    pub enabled: bool,
    /// Fields written by another app or a newer version. Kept as they are.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Default for HabitDef {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            group: HabitGroup::Body,
            target: 1,
            unit: String::new(),
            icon: String::new(),
            enabled: true,
            extra: BTreeMap::new(),
        }
    }
}

impl HabitDef {
    pub fn is_counter(&self) -> bool {
        self.target > 1
    }
}

pub fn default_habits() -> Vec<HabitDef> {
    let item =
        |id: &str, name: &str, group: HabitGroup, target: u16, unit: &str, icon: &str| HabitDef {
            id: id.into(),
            name: name.into(),
            group,
            target,
            unit: unit.into(),
            icon: icon.into(),
            enabled: true,
            extra: BTreeMap::new(),
        };
    vec![
        item("water", "Water", HabitGroup::Body, 8, "glasses", "water"),
        item("meals", "Meals", HabitGroup::Body, 3, "meals", "meal"),
        item("meds", "Meds", HabitGroup::Body, 1, "", "meds"),
        item("vitamins", "Vitamins", HabitGroup::Body, 1, "", "vitamins"),
        item("workout", "Workout", HabitGroup::Move, 1, "", "workout"),
        item("outside", "Go outside", HabitGroup::Move, 1, "", "outside"),
        item("walk", "Go for a walk", HabitGroup::Move, 1, "", "walk"),
    ]
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DayLog {
    pub counts: BTreeMap<String, u16>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub logged_at: BTreeMap<String, i64>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Fields written by another app or a newer version. Kept as they are.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProjectStatus {
    #[default]
    Active,
    Waiting,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkKind {
    Web,
    Editor,
    Folder,
    App,
}

/// Validates a launchable URL, app protocol URI (`vscode://`, `cursor://`, `obsidian://`, `t3code://`, `mailto:`, etc.),
/// or absolute local Windows path (`C:\...`, `T:/...`, `\\server\...`).
pub fn classify_link(raw: &str) -> Option<(&str, LinkKind)> {
    let s = raw.trim();
    if s.is_empty() || s.chars().any(char::is_control) {
        return None;
    }
    let bytes = s.as_bytes();
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return Some((s, LinkKind::Folder));
    }
    if s.starts_with(r"\\") && s.len() > 2 {
        return Some((s, LinkKind::Folder));
    }
    let (scheme, rest) = s.split_once(':')?;
    if scheme.len() < 2
        || !scheme.as_bytes()[0].is_ascii_alphabetic()
        || !scheme
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }
    let low = scheme.to_ascii_lowercase();
    if let Some(after) = rest.strip_prefix("//") {
        if after.trim().is_empty() {
            return None;
        }
        let kind = match low.as_str() {
            "http" | "https" => LinkKind::Web,
            "vscode" | "vscode-insiders" | "cursor" | "windsurf" | "antigravity" | "zed" => {
                LinkKind::Editor
            }
            "file" => LinkKind::Folder,
            _ => LinkKind::App,
        };
        return Some((s, kind));
    }
    if (low == "mailto" && !rest.trim().is_empty()) || low == "ms-settings" {
        return Some((s, LinkKind::App));
    }
    None
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ProjectPatch<'a> {
    pub name: Option<&'a str>,
    pub next_step: Option<&'a str>,
    pub t3_thread_id: Option<Option<&'a str>>,
    pub link: Option<Option<&'a str>>,
    pub status: Option<ProjectStatus>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub status: ProjectStatus,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub next_step: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t3_thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    pub updated_at: i64,
    /// Fields written by another app or a newer version. Kept as they are.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Project {
    pub fn link_target(&self) -> Option<(&str, LinkKind)> {
        self.link.as_deref().and_then(classify_link)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Priority {
    #[default]
    Normal,
    High,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct TaskPatch<'a> {
    pub text: Option<&'a str>,
    pub project: Option<Option<&'a str>>,
    pub due: Option<Option<&'a str>>,
    pub priority: Option<Priority>,
    pub t3_thread_id: Option<Option<&'a str>>,
    pub link: Option<Option<&'a str>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LifeTask {
    pub id: String,
    pub text: String,
    pub done: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    pub priority: Priority,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t3_thread_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<i64>,
    /// Fields written by another app or a newer version. Kept as they are.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl LifeTask {
    pub fn link_target(&self) -> Option<(&str, LinkKind)> {
        self.link.as_deref().and_then(classify_link)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DueState {
    Overdue,
    Today,
    Upcoming,
    None,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FollowUp {
    pub id: String,
    pub who: String,
    pub subject: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub contact: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<String>,
    pub done: bool,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    pub created_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub completed_at: Option<i64>,
    /// Fields written by another app or a newer version. Kept as they are.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl FollowUp {
    pub fn due_state(&self, today: Date) -> DueState {
        if self.done {
            return DueState::None;
        }
        let Some(d) = self.due.as_deref().and_then(Date::parse) else {
            return DueState::None;
        };
        if d < today {
            DueState::Overdue
        } else if d == today {
            DueState::Today
        } else {
            DueState::Upcoming
        }
    }

    pub fn contact_uri(&self) -> Option<String> {
        let c = self.contact.trim();
        if c.is_empty() {
            return None;
        }
        if let Some((uri, _)) = classify_link(c) {
            return Some(uri.to_string());
        }
        if c.contains('@') && !c.chars().any(char::is_whitespace) {
            let subj = if self.subject.trim().is_empty() {
                String::new()
            } else {
                format!(
                    "?subject={}",
                    percent_encode(&format!("Re: {}", self.subject.trim()))
                )
            };
            return Some(format!("mailto:{c}{subj}"));
        }
        None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct DayScore {
    pub ratio: f32,
    pub done: usize,
    pub total: usize,
    pub water: (u16, u16),
    pub meals: (u16, u16),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LifeData {
    pub version: u32,
    pub habits: Vec<HabitDef>,
    pub days: BTreeMap<String, DayLog>,
    pub projects: Vec<Project>,
    pub tasks: Vec<LifeTask>,
    pub followups: Vec<FollowUp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buffer: Option<BufferSyncMeta>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub posts: Vec<SocialPost>,
    /// Fields written by another app or a newer version. Kept as they are.
    #[serde(flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl Default for LifeData {
    fn default() -> Self {
        Self {
            version: 1,
            habits: default_habits(),
            days: BTreeMap::new(),
            projects: vec![],
            tasks: vec![],
            followups: vec![],
            buffer: None,
            posts: vec![],
            extra: BTreeMap::new(),
        }
    }
}

impl LifeData {
    pub fn ensure_defaults(&mut self) {
        if self.version == 0 {
            self.version = 1;
        }
        if self.habits.is_empty() {
            self.habits = default_habits();
        }
        for h in &mut self.habits {
            if h.target == 0 {
                h.target = 1;
            }
        }
    }

    pub fn enabled_habits(&self) -> impl Iterator<Item = &HabitDef> {
        self.habits.iter().filter(|h| h.enabled)
    }

    pub fn habit(&self, id: &str) -> Option<&HabitDef> {
        self.habits.iter().find(|h| h.id.eq_ignore_ascii_case(id))
    }

    pub fn count(&self, day: Date, id: &str) -> u16 {
        self.days
            .get(&day.key())
            .and_then(|d| d.counts.get(id))
            .copied()
            .unwrap_or(0)
    }

    pub fn last_logged(&self, day: Date, id: &str) -> Option<i64> {
        self.days
            .get(&day.key())
            .and_then(|d| d.logged_at.get(id))
            .copied()
    }

    pub fn step_habit(&mut self, day: Date, id: &str, delta: i16, now: i64) -> Option<(u16, u16)> {
        let (canonical, target) = {
            let h = self.habit(id)?;
            (h.id.clone(), h.target.max(1))
        };
        let cap = if target == 1 {
            1
        } else {
            target.saturating_add(16)
        };
        let entry = self.days.entry(day.key()).or_default();
        let cur = entry.counts.get(&canonical).copied().unwrap_or(0);
        let next = (cur as i32 + delta as i32).clamp(0, cap as i32) as u16;
        if next == 0 {
            entry.counts.remove(&canonical);
            entry.logged_at.remove(&canonical);
        } else {
            entry.counts.insert(canonical.clone(), next);
            if next > cur {
                entry.logged_at.insert(canonical, now);
            }
        }
        self.prune(day);
        Some((next, target))
    }

    pub fn toggle_habit(&mut self, day: Date, id: &str, now: i64) -> Option<bool> {
        let (canonical, target) = {
            let h = self.habit(id)?;
            (h.id.clone(), h.target.max(1))
        };
        let cur = self.count(day, &canonical);
        let next = if cur >= target { 0 } else { target };
        self.set_habit(day, &canonical, next, now)?;
        Some(next >= target)
    }

    pub fn set_habit(&mut self, day: Date, id: &str, value: u16, now: i64) -> Option<(u16, u16)> {
        let (canonical, target) = {
            let h = self.habit(id)?;
            (h.id.clone(), h.target.max(1))
        };
        let cap = if target == 1 {
            1
        } else {
            target.saturating_add(16)
        };
        let next = value.min(cap);
        let entry = self.days.entry(day.key()).or_default();
        if next == 0 {
            entry.counts.remove(&canonical);
            entry.logged_at.remove(&canonical);
        } else {
            entry.counts.insert(canonical.clone(), next);
            entry.logged_at.insert(canonical, now);
        }
        self.prune(day);
        Some((next, target))
    }

    fn prune(&mut self, reference: Date) {
        let oldest = reference.add(-KEEP_DAYS).key();
        self.days
            .retain(|k, v| *k >= oldest && (!v.counts.is_empty() || !v.note.is_empty()));
    }

    pub fn day_score(&self, day: Date) -> DayScore {
        let mut sum = 0.0f32;
        let mut done = 0usize;
        let mut total = 0usize;
        let mut water = (0u16, 0u16);
        let mut meals = (0u16, 0u16);
        let log = self.days.get(&day.key());
        for h in self.enabled_habits() {
            let target = h.target.max(1);
            let count = log.and_then(|d| d.counts.get(&h.id)).copied().unwrap_or(0);
            sum += (count.min(target) as f32) / (target as f32);
            if count >= target {
                done += 1;
            }
            total += 1;
            if h.id == "water" {
                water = (count, target);
            } else if h.id == "meals" {
                meals = (count, target);
            }
        }
        let ratio = if total == 0 {
            0.0
        } else {
            (sum / total as f32).clamp(0.0, 1.0)
        };
        DayScore {
            ratio,
            done,
            total,
            water,
            meals,
        }
    }

    pub fn streak(&self, today: Date) -> u32 {
        let solid = |d: Date| {
            let s = self.day_score(d);
            s.total > 0 && s.ratio + 1e-4 >= STREAK_THRESHOLD
        };
        let start = if solid(today) { 0 } else { 1 };
        (start..KEEP_DAYS)
            .take_while(|i| solid(today.add(-*i)))
            .count() as u32
    }

    pub fn habit_streak(&self, today: Date, id: &str) -> u32 {
        let Some(target) = self.habit(id).map(|h| h.target.max(1)) else {
            return 0;
        };
        let hit = |d: Date| self.count(d, id) >= target;
        let start = if hit(today) { 0 } else { 1 };
        (start..KEEP_DAYS)
            .take_while(|i| hit(today.add(-*i)))
            .count() as u32
    }

    pub fn history(&self, today: Date, len: usize) -> Vec<(Date, DayScore)> {
        let n = len as i64;
        (0..n)
            .map(|i| today.add(i - (n - 1)))
            .map(|d| (d, self.day_score(d)))
            .collect()
    }

    pub fn add_project(
        &mut self,
        name: &str,
        next_step: &str,
        t3_thread_id: Option<String>,
        link: Option<String>,
        now: i64,
    ) -> Option<String> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let id = next_id("p", self.projects.iter().map(|p| p.id.as_str()));
        self.projects.push(Project {
            id: id.clone(),
            name: name.into(),
            status: ProjectStatus::Active,
            next_step: next_step.trim().into(),
            t3_thread_id: t3_thread_id
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            link: link.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            updated_at: now,
            extra: BTreeMap::new(),
        });
        Some(id)
    }

    pub fn toggle_project(&mut self, id: &str, now: i64) -> Option<ProjectStatus> {
        let p = self
            .projects
            .iter_mut()
            .find(|p| p.id.eq_ignore_ascii_case(id))?;
        p.status = match p.status {
            ProjectStatus::Done => ProjectStatus::Active,
            ProjectStatus::Active | ProjectStatus::Waiting => ProjectStatus::Done,
        };
        p.updated_at = now;
        Some(p.status)
    }

    pub fn set_project_status(&mut self, id: &str, status: ProjectStatus, now: i64) -> bool {
        let Some(p) = self
            .projects
            .iter_mut()
            .find(|p| p.id.eq_ignore_ascii_case(id))
        else {
            return false;
        };
        p.status = status;
        p.updated_at = now;
        true
    }

    pub fn update_project(&mut self, id: &str, patch: ProjectPatch<'_>, now: i64) -> bool {
        let Some(p) = self
            .projects
            .iter_mut()
            .find(|p| p.id.eq_ignore_ascii_case(id))
        else {
            return false;
        };
        if let Some(n) = patch.name.map(str::trim).filter(|s| !s.is_empty()) {
            p.name = n.into();
        }
        if let Some(next) = patch.next_step {
            p.next_step = next.trim().into();
        }
        if let Some(thread) = patch.t3_thread_id {
            p.t3_thread_id = thread
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from);
        }
        if let Some(url) = patch.link {
            p.link = url
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from);
        }
        if let Some(st) = patch.status {
            p.status = st;
        }
        p.updated_at = now;
        true
    }

    pub fn delete_project(&mut self, id: &str) -> bool {
        let before = self.projects.len();
        self.projects.retain(|p| !p.id.eq_ignore_ascii_case(id));
        self.projects.len() != before
    }

    pub fn project_tasks(&self, project_id: &str) -> (usize, usize) {
        let name = self
            .projects
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(project_id))
            .map(|p| p.name.as_str())
            .unwrap_or("");
        let matches = |t: &&LifeTask| {
            t.project.as_deref().is_some_and(|p| {
                p.eq_ignore_ascii_case(project_id)
                    || (!name.is_empty() && p.eq_ignore_ascii_case(name))
            })
        };
        let total = self.tasks.iter().filter(matches).count();
        let done = self.tasks.iter().filter(|t| matches(t) && t.done).count();
        (done, total)
    }

    pub fn active_projects(&self) -> usize {
        self.projects
            .iter()
            .filter(|p| p.status != ProjectStatus::Done)
            .count()
    }

    pub fn quick_add(&mut self, raw: &str, today: Date, now: i64, source: &str) -> Option<Added> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return None;
        }
        if let Some(rest) = trimmed
            .strip_prefix("p:")
            .or_else(|| trimmed.strip_prefix("P:"))
        {
            let (clean, link) = extract_project_link(rest);
            let (name, next) = clean.split_once(" - ").unwrap_or((clean.as_str(), ""));
            return self
                .add_project(name, next, None, link, now)
                .map(Added::Project);
        }
        if let Some(rest) = trimmed
            .strip_prefix("f:")
            .or_else(|| trimmed.strip_prefix("F:"))
        {
            return self
                .add_followup(rest, today, now, source)
                .map(Added::FollowUp);
        }
        self.add_task(trimmed, today, now, source).map(Added::Task)
    }

    /// Finds the linked `Project` for a task by id or name (case-insensitive).
    pub fn task_project(&self, task: &LifeTask) -> Option<&Project> {
        let key = task.project.as_deref()?;
        self.projects
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(key) || p.name.eq_ignore_ascii_case(key))
    }

    /// Resolves the T3 Code thread id for a task: its own `t3_thread_id` first, falling back to its linked project's thread.
    pub fn task_thread_id<'a>(&'a self, task: &'a LifeTask) -> Option<&'a str> {
        task.t3_thread_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                self.task_project(task)
                    .and_then(|p| p.t3_thread_id.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
            })
    }

    /// Resolves the launchable link for a task: its own `link` first, falling back to its linked project's link
    /// only when no T3 thread is attached (so non-T3 workspace/PR projects still provide a 1-click jump).
    pub fn task_link_target<'a>(&'a self, task: &'a LifeTask) -> Option<(&'a str, LinkKind)> {
        task.link_target().or_else(|| {
            if self.task_thread_id(task).is_some() {
                None
            } else {
                self.task_project(task).and_then(Project::link_target)
            }
        })
    }

    pub fn add_task(&mut self, raw: &str, today: Date, now: i64, source: &str) -> Option<String> {
        let (text, priority, project, due, link) = parse_task(raw, today, &self.projects);
        if text.is_empty() {
            return None;
        }
        let id = next_id("t", self.tasks.iter().map(|t| t.id.as_str()));
        self.tasks.push(LifeTask {
            id: id.clone(),
            text,
            done: false,
            project,
            due,
            priority,
            source: source.into(),
            t3_thread_id: None,
            link,
            created_at: now,
            completed_at: None,
            extra: BTreeMap::new(),
        });
        Some(id)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn add_task_parts(
        &mut self,
        text: &str,
        project: Option<String>,
        due: Option<String>,
        priority: Priority,
        t3_thread_id: Option<String>,
        link: Option<String>,
        now: i64,
        source: &str,
    ) -> Option<String> {
        let text = text.trim();
        if text.is_empty() {
            return None;
        }
        let id = next_id("t", self.tasks.iter().map(|t| t.id.as_str()));
        self.tasks.push(LifeTask {
            id: id.clone(),
            text: text.into(),
            done: false,
            project: project
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            due: due.and_then(|d| normalize_due(&d, Date::of(now))),
            priority,
            source: source.into(),
            t3_thread_id: t3_thread_id
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            link: link.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()),
            created_at: now,
            completed_at: None,
            extra: BTreeMap::new(),
        });
        Some(id)
    }

    pub fn toggle_task(&mut self, id: &str, now: i64) -> Option<bool> {
        let t = self
            .tasks
            .iter_mut()
            .find(|t| t.id.eq_ignore_ascii_case(id))?;
        t.done = !t.done;
        t.completed_at = t.done.then_some(now);
        Some(t.done)
    }

    pub fn update_task(&mut self, id: &str, patch: TaskPatch<'_>, today: Date) -> bool {
        let Some(t) = self
            .tasks
            .iter_mut()
            .find(|t| t.id.eq_ignore_ascii_case(id))
        else {
            return false;
        };
        if let Some(s) = patch.text.map(str::trim).filter(|s| !s.is_empty()) {
            t.text = s.into();
        }
        if let Some(p) = patch.project {
            t.project = p.map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        }
        if let Some(d) = patch.due {
            t.due = d.and_then(|raw| normalize_due(raw, today));
        }
        if let Some(pri) = patch.priority {
            t.priority = pri;
        }
        if let Some(thread) = patch.t3_thread_id {
            t.t3_thread_id = thread
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from);
        }
        if let Some(url) = patch.link {
            t.link = url
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from);
        }
        true
    }

    pub fn delete_task(&mut self, id: &str) -> bool {
        let before = self.tasks.len();
        self.tasks.retain(|t| !t.id.eq_ignore_ascii_case(id));
        self.tasks.len() != before
    }

    pub fn clear_done_tasks(&mut self) -> usize {
        let before = self.tasks.len();
        self.tasks.retain(|t| !t.done);
        before - self.tasks.len()
    }

    pub fn open_tasks(&self) -> usize {
        self.tasks.iter().filter(|t| !t.done).count()
    }

    pub fn sorted_tasks(&self) -> Vec<&LifeTask> {
        let mut out: Vec<&LifeTask> = self.tasks.iter().collect();
        out.sort_by(|a, b| {
            a.done
                .cmp(&b.done)
                .then(b.priority.cmp(&a.priority))
                .then_with(|| match (&a.due, &b.due) {
                    (Some(x), Some(y)) => x.cmp(y),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                })
                .then(b.created_at.cmp(&a.created_at))
        });
        out
    }

    pub fn add_followup(
        &mut self,
        raw: &str,
        today: Date,
        now: i64,
        source: &str,
    ) -> Option<String> {
        let (who, subject, contact, due) = parse_followup(raw, today);
        if who.is_empty() && subject.is_empty() {
            return None;
        }
        self.add_followup_parts(
            &who,
            &subject,
            &contact,
            due.or_else(|| Some(today.key())),
            now,
            source,
        )
    }

    pub fn add_followup_parts(
        &mut self,
        who: &str,
        subject: &str,
        contact: &str,
        due: Option<String>,
        now: i64,
        source: &str,
    ) -> Option<String> {
        let who = who.trim();
        let subject = subject.trim();
        if who.is_empty() && subject.is_empty() {
            return None;
        }
        let id = next_id("f", self.followups.iter().map(|f| f.id.as_str()));
        self.followups.push(FollowUp {
            id: id.clone(),
            who: if who.is_empty() {
                subject.into()
            } else {
                who.into()
            },
            subject: if who.is_empty() {
                String::new()
            } else {
                subject.into()
            },
            contact: contact.trim().into(),
            due: due.and_then(|d| normalize_due(&d, Date::of(now))),
            done: false,
            source: source.into(),
            created_at: now,
            completed_at: None,
            extra: BTreeMap::new(),
        });
        Some(id)
    }

    pub fn toggle_followup(&mut self, id: &str, now: i64) -> Option<bool> {
        let f = self
            .followups
            .iter_mut()
            .find(|f| f.id.eq_ignore_ascii_case(id))?;
        f.done = !f.done;
        f.completed_at = f.done.then_some(now);
        Some(f.done)
    }

    pub fn update_followup(
        &mut self,
        id: &str,
        who: Option<&str>,
        subject: Option<&str>,
        contact: Option<&str>,
        due: Option<Option<&str>>,
        today: Date,
    ) -> bool {
        let Some(f) = self
            .followups
            .iter_mut()
            .find(|f| f.id.eq_ignore_ascii_case(id))
        else {
            return false;
        };
        if let Some(w) = who.map(str::trim).filter(|s| !s.is_empty()) {
            f.who = w.into();
        }
        if let Some(s) = subject {
            f.subject = s.trim().into();
        }
        if let Some(c) = contact {
            f.contact = c.trim().into();
        }
        if let Some(d) = due {
            f.due = d.and_then(|raw| normalize_due(raw, today));
        }
        true
    }

    pub fn snooze_followup(&mut self, id: &str, days: i64, today: Date) -> Option<String> {
        let f = self
            .followups
            .iter_mut()
            .find(|f| f.id.eq_ignore_ascii_case(id))?;
        let base = f
            .due
            .as_deref()
            .and_then(Date::parse)
            .map_or(today, |d| d.max(today));
        let next = base.add(days.max(1)).key();
        f.due = Some(next.clone());
        f.done = false;
        Some(next)
    }

    pub fn delete_followup(&mut self, id: &str) -> bool {
        let before = self.followups.len();
        self.followups.retain(|f| !f.id.eq_ignore_ascii_case(id));
        self.followups.len() != before
    }

    pub fn clear_done_followups(&mut self) -> usize {
        let before = self.followups.len();
        self.followups.retain(|f| !f.done);
        before - self.followups.len()
    }

    pub fn open_followups(&self) -> usize {
        self.followups.iter().filter(|f| !f.done).count()
    }

    pub fn due_followups(&self, today: Date) -> usize {
        self.followups
            .iter()
            .filter(|f| matches!(f.due_state(today), DueState::Overdue | DueState::Today))
            .count()
    }

    pub fn sorted_followups(&self, today: Date) -> Vec<&FollowUp> {
        let mut out: Vec<&FollowUp> = self.followups.iter().collect();
        out.sort_by(|a, b| {
            a.done
                .cmp(&b.done)
                .then(a.due_state(today).cmp(&b.due_state(today)))
                .then_with(|| a.due.cmp(&b.due))
                .then(b.created_at.cmp(&a.created_at))
        });
        out
    }

    pub fn next_reminder(
        &self,
        cfg: &ReminderCfg,
        now: i64,
        nudges: &mut NudgeState,
    ) -> Option<LifeReminder> {
        if !cfg.reminders {
            return None;
        }
        let today = Date::of(now);
        let mins = minutes(now);
        let wake = (cfg.wake_hour as i64) * 60;
        let sleep = (cfg.sleep_hour as i64) * 60;
        if mins < wake || mins >= sleep {
            return None;
        }
        if nudges.day != Some(today) {
            *nudges = NudgeState {
                day: Some(today),
                ..Default::default()
            };
        }
        if nudges.last_any.is_some_and(|t| now - t < 15 * 60) {
            return None;
        }

        let meds_mins = (cfg.meds_hour as i64) * 60;
        if !nudges.meds_sent && mins >= meds_mins {
            let mut missing: Vec<(&str, &str)> = vec![];
            for id in ["meds", "vitamins"] {
                if let Some(h) = self.habit(id).filter(|h| h.enabled) {
                    if self.count(today, &h.id) < h.target.max(1) {
                        missing.push((h.id.as_str(), h.name.as_str()));
                    }
                }
            }
            if !missing.is_empty() {
                nudges.meds_sent = true;
                nudges.last_any = Some(now);
                return Some(LifeReminder::Meds {
                    first_id: missing[0].0.into(),
                    missing: missing.into_iter().map(|(_, n)| n.into()).collect(),
                });
            }
        }

        if cfg.water_interval_minutes > 0 {
            if let Some(h) = self.habit("water").filter(|h| h.enabled) {
                let target = h.target.max(1);
                let count = self.count(today, &h.id);
                if count < target {
                    let interval = (cfg.water_interval_minutes as i64) * 60;
                    let anchor = [
                        today.at(wake),
                        self.last_logged(today, &h.id).unwrap_or(0),
                        nudges.water_at.unwrap_or(0),
                    ]
                    .into_iter()
                    .max()
                    .unwrap_or(0);
                    if now - anchor >= interval {
                        nudges.water_at = Some(now);
                        nudges.last_any = Some(now);
                        return Some(LifeReminder::Water { count, target });
                    }
                }
            }
        }

        let move_mins = (cfg.move_hour as i64) * 60;
        if !nudges.move_sent && mins >= move_mins {
            let move_habits: Vec<&HabitDef> = self
                .enabled_habits()
                .filter(|h| h.group == HabitGroup::Move)
                .collect();
            let any_done = move_habits
                .iter()
                .any(|h| self.count(today, &h.id) >= h.target.max(1));
            if !move_habits.is_empty() && !any_done {
                nudges.move_sent = true;
                nudges.last_any = Some(now);
                let first_id = move_habits
                    .iter()
                    .find(|h| h.id == "outside")
                    .or(move_habits.first())
                    .map(|h| h.id.clone())
                    .unwrap_or_else(|| "outside".into());
                return Some(LifeReminder::Move { first_id });
            }
        }

        if !nudges.followups_sent && mins >= wake + 60 {
            let due: Vec<&FollowUp> = self
                .sorted_followups(today)
                .into_iter()
                .filter(|f| matches!(f.due_state(today), DueState::Overdue | DueState::Today))
                .collect();
            if let Some(first) = due.first() {
                nudges.followups_sent = true;
                nudges.last_any = Some(now);
                return Some(LifeReminder::FollowUps {
                    count: due.len(),
                    who: first.who.clone(),
                    subject: first.subject.clone(),
                });
            }
        }

        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Added {
    Task(String),
    Project(String),
    FollowUp(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NudgeState {
    pub day: Option<Date>,
    pub water_at: Option<i64>,
    pub meds_sent: bool,
    pub move_sent: bool,
    pub followups_sent: bool,
    pub last_any: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LifeReminder {
    Water {
        count: u16,
        target: u16,
    },
    Meds {
        first_id: String,
        missing: Vec<String>,
    },
    Move {
        first_id: String,
    },
    FollowUps {
        count: usize,
        who: String,
        subject: String,
    },
}

fn next_id<'a>(prefix: &str, existing: impl Iterator<Item = &'a str>) -> String {
    let max = existing
        .filter_map(|id| id.strip_prefix(prefix)?.parse::<u64>().ok())
        .max()
        .unwrap_or(0);
    format!("{prefix}{}", max + 1)
}

pub fn normalize_due(raw: &str, today: Date) -> Option<String> {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }
    match s.as_str() {
        "today" => Some(today.key()),
        "tomorrow" | "tmr" => Some(today.add(1).key()),
        _ => {
            if let Some(days) = s
                .strip_prefix('+')
                .and_then(|r| r.trim_end_matches('d').parse::<i64>().ok())
            {
                return Some(today.add(days.max(0)).key());
            }
            Date::parse(&s).map(|d| d.key())
        }
    }
}

fn parse_task(
    raw: &str,
    today: Date,
    projects: &[Project],
) -> (
    String,
    Priority,
    Option<String>,
    Option<String>,
    Option<String>,
) {
    let (clean, link) = extract_project_link(raw);
    let mut priority = Priority::Normal;
    let mut project = None;
    let mut due = None;
    let mut words = vec![];
    for tok in clean.split_whitespace() {
        if tok == "!" {
            priority = Priority::High;
            continue;
        }
        if let Some(rest) = tok.strip_prefix('!').filter(|r| !r.is_empty()) {
            priority = Priority::High;
            words.push(rest);
            continue;
        }
        if let Some(tag) = tok.strip_prefix('#').filter(|t| !t.is_empty()) {
            if project.is_none() {
                let matched = projects
                    .iter()
                    .find(|p| p.id.eq_ignore_ascii_case(tag) || p.name.eq_ignore_ascii_case(tag));
                if let Some(p) = matched {
                    project = Some(p.id.clone());
                    continue;
                }
                if tag.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
                    project = Some(tag.to_string());
                    continue;
                }
            }
        }
        if due.is_none() {
            if let Some(d) = tok.strip_prefix('@').and_then(|x| normalize_due(x, today)) {
                due = Some(d);
                continue;
            }
        }
        words.push(tok);
    }
    (
        words.join(" ").trim().to_string(),
        priority,
        project,
        due,
        link,
    )
}

fn parse_followup(raw: &str, today: Date) -> (String, String, String, Option<String>) {
    let mut s = raw.trim().to_string();
    let mut contact = String::new();
    let mut due = None;
    if let (Some(a), Some(b)) = (s.rfind('('), s.rfind(')')) {
        if b > a {
            let inside = s[a + 1..b].trim();
            if inside.contains('@') || classify_link(inside).is_some() {
                contact = inside.to_string();
                s = format!("{} {}", s[..a].trim(), s[b + 1..].trim())
                    .trim()
                    .to_string();
            }
        }
    }
    let mut kept = vec![];
    for tok in s.split_whitespace() {
        if due.is_none() {
            if let Some(d) = tok.strip_prefix('@').and_then(|x| normalize_due(x, today)) {
                due = Some(d);
                continue;
            }
        }
        let cleaned = tok.trim_matches(&[',', ';', '<', '>'][..]);
        if contact.is_empty()
            && (classify_link(cleaned).is_some()
                || (cleaned.contains('@') && cleaned.contains('.')))
        {
            contact = cleaned.to_string();
            continue;
        }
        kept.push(tok);
    }
    let clean = kept.join(" ");
    let (who, subject) = if let Some((a, b)) = clean.split_once(" - ") {
        (a.trim().to_string(), b.trim().to_string())
    } else if let Some((a, b)) = clean.split_once(": ") {
        (a.trim().to_string(), b.trim().to_string())
    } else {
        (clean, String::new())
    };
    (who, subject, contact, due)
}

fn extract_project_link(raw: &str) -> (String, Option<String>) {
    let mut s = raw.trim().to_string();
    if let (Some(a), Some(b)) = (s.rfind('('), s.rfind(')')) {
        if b > a {
            let inside = s[a + 1..b].trim();
            if classify_link(inside).is_some() {
                let link = inside.to_string();
                let clean = format!("{} {}", s[..a].trim(), s[b + 1..].trim())
                    .trim()
                    .to_string();
                return (clean, Some(link));
            }
        }
    }
    let mut link = None;
    let mut kept = vec![];
    for tok in s.split_whitespace() {
        let stripped = tok.trim_matches(&[',', ';', '<', '>'][..]);
        if link.is_none() && stripped.contains("://") && classify_link(stripped).is_some() {
            link = Some(stripped.to_string());
            continue;
        }
        kept.push(tok);
    }
    s = kept.join(" ");
    (s, link)
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

pub fn day_seconds() -> i64 {
    DAY
}

/// Generates a clean synthetic demo dataset (zero personal data) for `--render` screenshots and previews.
pub fn demo_data(now: i64) -> LifeData {
    let day = Date::of(now);
    let mut life = LifeData::default();
    for offset in 1..=5 {
        let d = day.add(-offset);
        let ts = d.at(13 * 60);
        life.set_habit(d, "water", if offset == 2 { 6 } else { 8 }, ts);
        life.set_habit(d, "meals", 3, ts);
        life.toggle_habit(d, "meds", ts);
        life.toggle_habit(d, "vitamins", ts);
        if offset % 2 == 1 {
            life.toggle_habit(d, "workout", ts);
        }
        life.toggle_habit(d, "outside", ts);
        if offset <= 3 {
            life.toggle_habit(d, "walk", ts);
        }
    }
    life.set_habit(day, "water", 5, now - 1800);
    life.set_habit(day, "meals", 2, now - 3600);
    life.toggle_habit(day, "meds", now - 14_400);
    life.toggle_habit(day, "vitamins", now - 14_400);
    life.toggle_habit(day, "workout", now - 7200);
    life.add_project(
        "Website Redesign",
        "Ship responsive header & dark theme",
        Some("t3-demo-1".into()),
        Some("https://github.com/example/site/pull/18".into()),
        now - 900,
    );
    life.add_project(
        "Home Office Setup",
        "Mount monitor arm & organize cables",
        None,
        Some("vscode://file/C:/Projects/notes".into()),
        now - 3600,
    );
    life.add_task_parts(
        "Review contrast in dark & light themes",
        Some("p1".into()),
        Some("today".into()),
        Priority::High,
        Some("t3-demo-1".into()),
        Some("https://github.com/example/site/pull/18".into()),
        now - 600,
        "agent",
    );
    life.add_task("Refill daily vitamins", day, now - 1800, "");
    life.add_task(
        "Update release changelog #p1 @tomorrow",
        day,
        now - 3200,
        "t3",
    );
    life.add_followup(
        "Alex Rivera - Confirm dentist appointment (alex@example.com) @today",
        day,
        now - 5000,
        "",
    );
    life.add_followup(
        "Sam Chen - Share design mockups (sam@example.com) @tomorrow",
        day,
        now - 2400,
        "agent",
    );
    life
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn habits_streaks_projects_tasks_followups_and_reminders() {
        let mut life = LifeData::default();
        let today = Date::new(2026, 12, 30);
        let now = today.at(10 * 60);

        for offset in 1..=3 {
            let d = today.add(-offset);
            let ts = d.at(12 * 60);
            life.set_habit(d, "water", 8, ts);
            life.set_habit(d, "meals", 3, ts);
            life.toggle_habit(d, "meds", ts);
            life.toggle_habit(d, "vitamins", ts);
            life.toggle_habit(d, "walk", ts);
        }
        assert_eq!(life.streak(today), 3);

        let pid = life.quick_add(
            "p: Site Refresh - Ship header (vscode://file/C:/work/site)",
            today,
            now,
            "user",
        );
        assert_eq!(pid, Some(Added::Project("p1".into())));
        assert_eq!(
            life.projects[0].link_target(),
            Some(("vscode://file/C:/work/site", LinkKind::Editor))
        );
        assert!(life.update_project(
            "p1",
            ProjectPatch {
                next_step: Some("Merge PR #12"),
                status: Some(ProjectStatus::Waiting),
                ..Default::default()
            },
            now + 60
        ));
        assert_eq!(life.projects[0].next_step, "Merge PR #12");

        let tid = life.quick_add("!Review PR #12 notes #p1 @tomorrow", today, now, "vscode");
        assert_eq!(tid, Some(Added::Task("t1".into())));
        assert_eq!(life.tasks[0].text, "Review PR #12 notes");
        assert_eq!(life.tasks[0].project.as_deref(), Some("p1"));
        assert_eq!(life.tasks[0].due.as_deref(), Some("2026-12-31"));
        // Project p1 has only a link (no T3 thread), so linked tasks inherit the editor jump link.
        assert_eq!(life.task_thread_id(&life.tasks[0]), None);
        assert_eq!(
            life.task_link_target(&life.tasks[0]),
            Some(("vscode://file/C:/work/site", LinkKind::Editor))
        );

        assert!(life.update_task(
            "t1",
            TaskPatch {
                t3_thread_id: Some(Some("thr-12")),
                link: Some(Some("https://github.com/org/site/pull/12")),
                ..Default::default()
            },
            today
        ));
        assert_eq!(life.task_thread_id(&life.tasks[0]), Some("thr-12"));
        assert_eq!(
            life.task_link_target(&life.tasks[0]),
            Some(("https://github.com/org/site/pull/12", LinkKind::Web))
        );

        // Standalone inline quick-add extracts an optional (url) link cleanly.
        let t_url = life.quick_add(
            "!Check deploy logs (https://github.com/org/site/actions) @today",
            today,
            now,
            "user",
        );
        assert_eq!(t_url, Some(Added::Task("t2".into())));
        assert_eq!(life.tasks[1].text, "Check deploy logs");
        assert_eq!(
            life.tasks[1].link_target(),
            Some(("https://github.com/org/site/actions", LinkKind::Web))
        );

        let fid = life.quick_add(
            "f: Alex - Confirm schedule (alex@example.com) @today",
            today,
            now,
            "",
        );
        assert_eq!(fid, Some(Added::FollowUp("f1".into())));
        assert_eq!(
            life.followups[0].contact_uri().as_deref(),
            Some("mailto:alex@example.com?subject=Re%3A%20Confirm%20schedule")
        );

        let mut nudges = NudgeState::default();
        let cfg = ReminderCfg::default();
        assert!(matches!(
            life.next_reminder(&cfg, today.at(10 * 60), &mut nudges),
            Some(LifeReminder::Meds { .. })
        ));
    }
}
