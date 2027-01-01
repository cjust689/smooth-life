//! Interactive UI state, actions, hit-test rectangles, and closing-project transition timing.

use smooth_life_core::compat::{CompatPolicy, LayerMode, SmoothCompat, ThemePref, WidgetSettings};
use smooth_life_core::date::Date;
use smooth_life_core::life::{LifeData, NudgeState};
use smooth_life_core::theme::Palette;
use smooth_life_core::update::ReleaseInfo;
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub const PANEL_W: f32 = 416.0;
pub const PANEL_MAX_H: f32 = 660.0;
pub const PROJECT_HOLD: Duration = Duration::from_millis(1600);
pub const PROJECT_FADE: Duration = Duration::from_millis(450);
pub const PROJECT_DROP: Duration = Duration::from_millis(2050);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Today,
    Tasks,
    FollowUps,
    Posts,
    Settings,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn cx(self) -> f32 {
        self.x + self.w * 0.5
    }

    pub fn cy(self) -> f32 {
        self.y + self.h * 0.5
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.right() && py >= self.y && py <= self.bottom()
    }

    pub fn inset(self, dx: f32, dy: f32) -> Self {
        Self::new(
            self.x + dx,
            self.y + dy,
            (self.w - 2.0 * dx).max(0.0),
            (self.h - 2.0 * dy).max(0.0),
        )
    }

    pub fn center(self, w: f32, h: f32) -> Self {
        Self::new(
            self.x + (self.w - w) * 0.5,
            self.y + (self.h - h) * 0.5,
            w,
            h,
        )
    }

    pub fn cut_top(&mut self, amount: f32) -> Self {
        let a = amount.min(self.h).max(0.0);
        let top = Self::new(self.x, self.y, self.w, a);
        self.y += a;
        self.h -= a;
        top
    }

    pub fn cut_bottom(&mut self, amount: f32) -> Self {
        let a = amount.min(self.h).max(0.0);
        self.h -= a;
        Self::new(self.x, self.y + self.h, self.w, a)
    }

    pub fn cut_left(&mut self, amount: f32) -> Self {
        let a = amount.min(self.w).max(0.0);
        let left = Self::new(self.x, self.y, a, self.h);
        self.x += a;
        self.w -= a;
        left
    }

    pub fn cut_right(&mut self, amount: f32) -> Self {
        let a = amount.min(self.w).max(0.0);
        self.w -= a;
        Self::new(self.x + self.w, self.y, a, self.h)
    }
}

/// Something is wrong with the data file. The panel says so instead of showing or saving the wrong thing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DataProblem {
    /// The file cannot be read. It is left as it is, and nothing is saved until it can be.
    Unreadable,
    /// The last change could not be saved.
    NotSaved,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    SwitchTab(Tab),
    SelectDay(i64),
    StepHabit { id: String, delta: i16 },
    ToggleHabit(String),
    ToggleTask(String),
    DeleteTask(String),
    ClearDoneTasks,
    ToggleProject(String),
    DeleteProject(String),
    ToggleShowClosed,
    ToggleFollowUp(String),
    SnoozeFollowUp(String),
    DeleteFollowUp(String),
    ClearDoneFollowUps,
    ShowDrafts(bool),
    ToggleStoryCheck,
    OpenLink(String),
    OpenT3Thread(String),
    FocusInput,
    SubmitInput,
    ToggleReminders,
    CycleWaterInterval,
    SetLayer(LayerMode),
    SetTheme(ThemePref),
    SetCompatPolicy(CompatPolicy),
    ToggleAutostart,
    ResetPosition,
    OpenLifeJson,
    OpenDataFolder,
    CheckUpdates,
    ApplyUpdate,
    DismissCompatBanner,
    ResumeStandalone,
    HideToTray,
}

#[derive(Clone, Debug)]
pub struct HitBox {
    pub rect: RectF,
    pub action: Action,
    pub tip: Option<String>,
}

pub struct WidgetState {
    pub life: LifeData,
    pub data_problem: Option<DataProblem>,
    pub settings: WidgetSettings,
    pub palette: Palette,
    pub compat: SmoothCompat,
    pub update_available: Option<ReleaseInfo>,
    pub update_status: Option<String>,
    pub autostart: bool,
    pub tab: Tab,
    pub prev_tab: Tab,
    pub day_offset: i64,
    pub show_closed: bool,
    /// Whether the `Posts` tab lists drafts instead of upcoming posts.
    pub show_drafts: bool,
    pub closing_projects: HashMap<String, Instant>,
    pub scroll_y: f32,
    pub content_h: f32,
    pub viewport_h: f32,
    pub input_focused: bool,
    pub task_draft: String,
    pub followup_draft: String,
    pub hover_idx: Option<usize>,
    pub hits: Vec<HitBox>,
    pub nudges: NudgeState,
    pub now: i64,
    pub last_width: f32,
    pub last_height: f32,
}

impl WidgetState {
    pub fn new(
        life: LifeData,
        settings: WidgetSettings,
        palette: Palette,
        compat: SmoothCompat,
        autostart: bool,
        now: i64,
    ) -> Self {
        Self {
            life,
            data_problem: None,
            settings,
            palette,
            compat,
            update_available: None,
            update_status: None,
            autostart,
            tab: Tab::Today,
            prev_tab: Tab::Today,
            day_offset: 0,
            show_closed: false,
            show_drafts: false,
            closing_projects: HashMap::new(),
            scroll_y: 0.0,
            content_h: 0.0,
            viewport_h: 0.0,
            input_focused: false,
            task_draft: String::new(),
            followup_draft: String::new(),
            hover_idx: None,
            hits: Vec::new(),
            nudges: NudgeState::default(),
            now,
            last_width: PANEL_W,
            last_height: 540.0,
        }
    }

    pub fn today(&self) -> Date {
        Date::of(self.now)
    }

    /// Leaves the `Posts` tab when the posts are gone, because the tab is then gone as well.
    pub fn leave_missing_tab(&mut self) {
        if self.life.has_posts() {
            return;
        }
        for tab in [&mut self.tab, &mut self.prev_tab] {
            if *tab == Tab::Posts {
                *tab = Tab::Today;
            }
        }
    }

    pub fn active_draft(&self) -> &str {
        match self.tab {
            Tab::FollowUps => &self.followup_draft,
            _ => &self.task_draft,
        }
    }

    pub fn active_draft_mut(&mut self) -> &mut String {
        match self.tab {
            Tab::FollowUps => &mut self.followup_draft,
            _ => &mut self.task_draft,
        }
    }

    pub fn show_compat_banner(&self) -> bool {
        if self.compat.should_pause(self.settings.compat_policy) {
            return false;
        }
        if let Some(v) = self.compat.untested_version() {
            return self.settings.dismissed_smooth_notice.as_deref() != Some(&v.to_string());
        }
        false
    }

    /// Transition `(opacity, height_scale)` for a freshly closed project while `show_closed` is off.
    pub fn project_transition(&self, id: &str) -> Option<(f32, f32)> {
        if self.show_closed {
            return None;
        }
        let elapsed = self.closing_projects.get(id)?.elapsed();
        if elapsed >= PROJECT_DROP {
            return None;
        }
        if elapsed <= PROJECT_HOLD {
            return Some((1.0, 1.0));
        }
        let t =
            ((elapsed - PROJECT_HOLD).as_secs_f32() / PROJECT_FADE.as_secs_f32()).clamp(0.0, 1.0);
        let ease = |x: f32| {
            let v = x.clamp(0.0, 1.0);
            v * v * (3.0 - 2.0 * v)
        };
        let opacity = (1.0 - ease(t / 0.6)).clamp(0.0, 1.0);
        let height = (1.0 - ease((t - 0.25) / 0.75)).clamp(0.0, 1.0);
        Some((opacity, height))
    }

    pub fn clamp_scroll(&mut self) {
        let max_scroll = (self.content_h - self.viewport_h).max(0.0);
        self.scroll_y = self.scroll_y.clamp(0.0, max_scroll);
    }
}
