//! Direct2D + DirectWrite glass UI renderer and hit-test layout engine.
//! Renders identically onto the live DWM Acrylic window and offscreen WIC PNG bitmaps.

use crate::state::{Action, DataProblem, HitBox, RectF, Tab, WidgetState, PANEL_MAX_H, PANEL_W};
use crate::winutil::wide;
use smooth_life_core::compat::{
    CompatPolicy, LayerMode, SmoothCompat, ThemePref, TESTED_SMOOTH_MAX,
};
use smooth_life_core::date::Date;
use smooth_life_core::life::{
    DueState, FollowUp, HabitDef, LifeTask, LinkKind, Priority, Project, ProjectStatus,
    STREAK_THRESHOLD,
};
use smooth_life_core::theme::Rgba;
use windows::core::{Result, PCWSTR};
use windows::Win32::Graphics::Direct2D::Common::{D2D1_COLOR_F, D2D_RECT_F};
use windows::Win32::Graphics::Direct2D::{
    ID2D1RenderTarget, ID2D1SolidColorBrush, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_LAYER_OPTIONS_NONE, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT,
    DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_PARAGRAPH_ALIGNMENT_CENTER,
    DWRITE_TEXT_ALIGNMENT, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_LEADING,
    DWRITE_TEXT_ALIGNMENT_TRAILING, DWRITE_TRIMMING, DWRITE_TRIMMING_GRANULARITY_CHARACTER,
    DWRITE_WORD_WRAPPING_NO_WRAP,
};
use windows_core::Interface;
use windows_numerics::Vector2;

mod posts;

const PAD: f32 = 18.0;
const COUNTER_ROW: f32 = 58.0;
const TOGGLE_ROW: f32 = 44.0;
const TOGGLE_GAP: f32 = 8.0;
const HISTORY_H: f32 = 108.0;
const SEC_H: f32 = 24.0;
const CARD_PAD: f32 = 12.0;
const PROJECT_ROW: f32 = 54.0;
const TASK_ROW: f32 = 38.0;
const TASK_ROW_META: f32 = 52.0;
const FOLLOWUP_ROW: f32 = 58.0;
const PREVIEW_ROW: f32 = 34.0;
const SETTING_ROW: f32 = 46.0;

/// Segoe Fluent Icons glyphs built into Windows 11.
pub mod glyph {
    pub const SETTINGS: char = '\u{E713}';
    pub const BELL: char = '\u{EA8F}';
    pub const BELL_OFF: char = '\u{E7ED}';
    pub const PIN: char = '\u{E718}';
    pub const UNPIN: char = '\u{E77A}';
    pub const CLOSE: char = '\u{E711}';
    pub const CHECK: char = '\u{E73E}';
    pub const ADD: char = '\u{E710}';
    pub const MINUS: char = '\u{E738}';
    pub const FOLDER: char = '\u{E8B7}';
    pub const GLOBE: char = '\u{E774}';
    pub const LINK: char = '\u{E71B}';
    pub const CODE: char = '\u{E943}';
    pub const WINDOW: char = '\u{E8A7}';
    pub const MAIL: char = '\u{E715}';
    pub const CLOCK: char = '\u{E823}';
    pub const DROP: char = '\u{EB42}';
    pub const CAFE: char = '\u{EC32}';
    pub const HEART: char = '\u{EB51}';
    pub const STAR: char = '\u{E734}';
    pub const BOLT: char = '\u{E945}';
    pub const SUN: char = '\u{E706}';
    pub const WALK: char = '\u{E805}';
    pub const LEAF: char = '\u{EC0A}';
    pub const REFRESH: char = '\u{E72C}';
    pub const TODO: char = '\u{E9D5}';
    pub const INFO: char = '\u{E946}';
    pub const SEND: char = '\u{E724}';
    pub const CALENDAR: char = '\u{E787}';
}

fn habit_glyph(icon: &str) -> char {
    match icon {
        "water" => glyph::DROP,
        "meal" => glyph::CAFE,
        "meds" => glyph::HEART,
        "vitamins" => glyph::STAR,
        "workout" => glyph::BOLT,
        "outside" => glyph::SUN,
        "walk" => glyph::WALK,
        _ => glyph::LEAF,
    }
}

fn d2d_color(c: Rgba) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: c.r,
        g: c.g,
        b: c.b,
        a: c.a,
    }
}

fn d2d_rect(r: RectF) -> D2D_RECT_F {
    D2D_RECT_F {
        left: r.x,
        top: r.y,
        right: r.right(),
        bottom: r.bottom(),
    }
}

fn short_due(due: &str, today: Date) -> String {
    let Some(d) = Date::parse(due) else {
        return due.to_string();
    };
    match d.days() - today.days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        -1 => "Yesterday".into(),
        _ => format!("{} {}", d.weekday_short(), d.d),
    }
}

fn visible_projects(st: &WidgetState) -> Vec<&Project> {
    st.life
        .projects
        .iter()
        .filter(|p| {
            st.show_closed
                || p.status != ProjectStatus::Done
                || st.project_transition(&p.id).is_some()
        })
        .collect()
}

fn project_row_h(st: &WidgetState, p: &Project) -> f32 {
    match st.project_transition(&p.id) {
        Some((_, s)) => PROJECT_ROW * s,
        None => PROJECT_ROW,
    }
}

fn link_glyph(kind: LinkKind) -> char {
    match kind {
        LinkKind::Web => glyph::GLOBE,
        LinkKind::Editor => glyph::CODE,
        LinkKind::Folder => glyph::FOLDER,
        LinkKind::App => glyph::LINK,
    }
}

fn task_has_meta(t: &LifeTask) -> bool {
    t.project.is_some() || t.due.is_some() || (!t.source.is_empty() && !t.done)
}

fn task_row_h(t: &LifeTask) -> f32 {
    if task_has_meta(t) {
        TASK_ROW_META
    } else {
        TASK_ROW
    }
}

fn up_next_count(st: &WidgetState) -> usize {
    let today = st.today();
    let due = st
        .life
        .sorted_followups(today)
        .into_iter()
        .filter(|f| matches!(f.due_state(today), DueState::Overdue | DueState::Today))
        .count();
    let open_tasks = st
        .life
        .sorted_tasks()
        .into_iter()
        .filter(|t| !t.done)
        .count();
    let active_proj = st
        .life
        .projects
        .iter()
        .filter(|p| p.status != ProjectStatus::Done)
        .count();
    let mut n = usize::from(due > 0) + usize::from(posts::up_next(st).is_some());
    n += open_tasks.min(2);
    if n < 3 && active_proj > 0 {
        n += active_proj.min(3 - n);
    }
    n.min(3)
}

fn has_instagram(st: &WidgetState) -> bool {
    st.life
        .buffer
        .iter()
        .flat_map(|b| &b.channels)
        .any(|c| c.service.eq_ignore_ascii_case("instagram"))
}

pub fn body_height(st: &WidgetState) -> f32 {
    if st.compat.should_pause(st.settings.compat_policy) && st.tab != Tab::Settings {
        return 250.0;
    }
    match st.tab {
        Tab::Today => {
            let counters = st.life.enabled_habits().filter(|h| h.is_counter()).count();
            let toggles = st.life.enabled_habits().filter(|h| !h.is_counter()).count();
            let mut h = 0.0;
            if counters > 0 {
                h += 20.0 + counters as f32 * COUNTER_ROW - 10.0 + 10.0;
            }
            if toggles > 0 {
                let rows = toggles.div_ceil(2);
                h += rows as f32 * TOGGLE_ROW + rows.saturating_sub(1) as f32 * TOGGLE_GAP + 10.0;
            }
            h += HISTORY_H;
            let preview = up_next_count(st);
            if preview > 0 {
                h += 10.0 + SEC_H + CARD_PAD + preview as f32 * PREVIEW_ROW;
            }
            h
        }
        Tab::Tasks => {
            let projects = visible_projects(st);
            let tasks = st.life.sorted_tasks();
            let mut h = 0.0;
            if projects.is_empty() && st.life.projects.is_empty() {
                h += SEC_H + 48.0 + 10.0;
            } else if projects.is_empty() {
                h += SEC_H + CARD_PAD + PROJECT_ROW + 10.0;
            } else {
                let proj_h: f32 = projects.iter().map(|p| project_row_h(st, p)).sum();
                h += SEC_H + CARD_PAD + proj_h + 10.0;
            }
            if tasks.is_empty() {
                h += SEC_H + 92.0;
            } else {
                let rows_h: f32 = tasks.iter().map(|t| task_row_h(t)).sum();
                h += SEC_H + CARD_PAD + rows_h;
            }
            h
        }
        Tab::FollowUps => {
            let list = st.life.sorted_followups(st.today());
            if list.is_empty() {
                170.0
            } else {
                SEC_H + CARD_PAD + list.len() as f32 * FOLLOWUP_ROW
            }
        }
        Tab::Posts => posts::height(st),
        Tab::Settings if has_instagram(st) => 456.0 + SETTING_ROW,
        Tab::Settings => 456.0,
    }
}

/// Computes the ideal logical `(width, height)` for the panel in DIPs.
pub fn panel_size(st: &WidgetState) -> (f32, f32) {
    let banner =
        if st.data_problem.is_some() || st.show_compat_banner() || st.update_available.is_some() {
            42.0
        } else {
            0.0
        };
    let foot = match st.tab {
        Tab::Tasks | Tab::FollowUps if !st.compat.should_pause(st.settings.compat_policy) => 44.0,
        _ => 0.0,
    };
    let chrome = PAD * 2.0 + 30.0 + 46.0 + banner + foot;
    let body = body_height(st).max(160.0);
    (PANEL_W, (chrome + body).min(PANEL_MAX_H))
}

pub struct TextEngine {
    dwrite: IDWriteFactory,
}

impl TextEngine {
    pub fn new() -> Result<Self> {
        let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)? };
        Ok(Self { dwrite })
    }

    fn format(
        &self,
        family: &str,
        size: f32,
        weight: DWRITE_FONT_WEIGHT,
        align: DWRITE_TEXT_ALIGNMENT,
    ) -> Result<IDWriteTextFormat> {
        let fam = wide(if family.is_empty() {
            "Segoe UI Variable"
        } else {
            family
        });
        let loc = wide("en-US");
        unsafe {
            let fmt = self.dwrite.CreateTextFormat(
                PCWSTR(fam.as_ptr()),
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                PCWSTR(loc.as_ptr()),
            )?;
            let _ = fmt.SetTextAlignment(align);
            let _ = fmt.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
            let _ = fmt.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
            let trim = DWRITE_TRIMMING {
                granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                delimiter: 0,
                delimiterCount: 0,
            };
            let _ = fmt.SetTrimming(&trim, None);
            Ok(fmt)
        }
    }

    fn measure(&self, family: &str, text: &str, size: f32, semibold: bool) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let weight = if semibold {
            DWRITE_FONT_WEIGHT_SEMI_BOLD
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        let Ok(fmt) = self.format(family, size, weight, DWRITE_TEXT_ALIGNMENT_LEADING) else {
            return text.len() as f32 * size * 0.55;
        };
        let w: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let Ok(layout) = self.dwrite.CreateTextLayout(&w, &fmt, 2000.0, 100.0) else {
                return text.len() as f32 * size * 0.55;
            };
            let mut m = Default::default();
            if layout.GetMetrics(&mut m).is_ok() {
                m.widthIncludingTrailingWhitespace
            } else {
                text.len() as f32 * size * 0.55
            }
        }
    }
}

struct Draw<'a> {
    rt: &'a ID2D1RenderTarget,
    text: &'a TextEngine,
    st: &'a WidgetState,
    hits: Vec<HitBox>,
    hover_idx: Option<usize>,
    /// Offset applied to hit boxes when painting inside the scrolled body region.
    hit_scroll_y: f32,
    clip_rect: Option<RectF>,
}

impl<'a> Draw<'a> {
    fn brush(&self, col: Rgba) -> Option<ID2D1SolidColorBrush> {
        unsafe { self.rt.CreateSolidColorBrush(&d2d_color(col), None).ok() }
    }

    fn fill_rr(&self, r: RectF, radius: f32, col: Rgba) {
        if col.a <= 0.004 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if let Some(b) = self.brush(col) {
            let rr = D2D1_ROUNDED_RECT {
                rect: d2d_rect(r),
                radiusX: radius,
                radiusY: radius,
            };
            unsafe { self.rt.FillRoundedRectangle(&rr, &b) };
        }
    }

    fn stroke_rr(&self, r: RectF, radius: f32, width: f32, col: Rgba) {
        if col.a <= 0.004 || r.w <= 0.0 || r.h <= 0.0 {
            return;
        }
        if let Some(b) = self.brush(col) {
            let rr = D2D1_ROUNDED_RECT {
                rect: d2d_rect(r),
                radiusX: radius,
                radiusY: radius,
            };
            unsafe { self.rt.DrawRoundedRectangle(&rr, &b, width, None) };
        }
    }

    fn circle(&self, cx: f32, cy: f32, r: f32, col: Rgba) {
        if col.a <= 0.004 || r <= 0.0 {
            return;
        }
        if let Some(b) = self.brush(col) {
            let e = D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: r,
                radiusY: r,
            };
            unsafe { self.rt.FillEllipse(&e, &b) };
        }
    }

    fn card(&self, r: RectF) {
        self.fill_rr(r, 14.0, self.st.palette.card);
        self.stroke_rr(r.inset(0.5, 0.5), 14.0, 1.0, self.st.palette.card_border);
    }

    fn draw_text(
        &self,
        s: &str,
        r: RectF,
        size: f32,
        semibold: bool,
        align: DWRITE_TEXT_ALIGNMENT,
        col: Rgba,
    ) {
        if s.is_empty() || col.a <= 0.004 || r.w <= 1.0 || r.h <= 1.0 {
            return;
        }
        let weight = if semibold {
            DWRITE_FONT_WEIGHT_SEMI_BOLD
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        if let (Ok(fmt), Some(b)) = (
            self.text.format(&self.st.palette.font, size, weight, align),
            self.brush(col),
        ) {
            let w: Vec<u16> = s.encode_utf16().collect();
            unsafe {
                self.rt.DrawText(
                    &w,
                    &fmt,
                    &d2d_rect(r),
                    &b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    Default::default(),
                )
            };
        }
    }

    fn draw_icon(&self, ch: char, r: RectF, size: f32, col: Rgba) {
        if col.a <= 0.004 {
            return;
        }
        let mut buf = [0u16; 2];
        let slice = ch.encode_utf16(&mut buf);
        if let (Ok(fmt), Some(b)) = (
            self.text.format(
                "Segoe Fluent Icons",
                size,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_TEXT_ALIGNMENT_CENTER,
            ),
            self.brush(col),
        ) {
            unsafe {
                self.rt.DrawText(
                    slice,
                    &fmt,
                    &d2d_rect(r),
                    &b,
                    D2D1_DRAW_TEXT_OPTIONS_CLIP,
                    Default::default(),
                )
            };
        }
    }

    fn measure(&self, s: &str, size: f32, semibold: bool) -> f32 {
        self.text.measure(&self.st.palette.font, s, size, semibold)
    }

    fn spot(&mut self, r: RectF, radius: f32, action: Action, hover_fill: bool) -> bool {
        self.spot_tip(r, radius, action, hover_fill, None)
    }

    fn spot_tip(
        &mut self,
        r: RectF,
        radius: f32,
        action: Action,
        hover_fill: bool,
        tip: Option<String>,
    ) -> bool {
        let screen_r = RectF::new(r.x, r.y - self.hit_scroll_y, r.w, r.h);
        if let Some(clip) = self.clip_rect {
            if screen_r.bottom() <= clip.y || screen_r.y >= clip.bottom() {
                return false;
            }
        }
        let idx = self.hits.len();
        let hovered = self.hover_idx == Some(idx);
        if hovered && hover_fill {
            self.fill_rr(r, radius, self.st.palette.hover);
        }
        self.hits.push(HitBox {
            rect: screen_r,
            action,
            tip,
        });
        hovered
    }

    fn icon_button(&mut self, r: RectF, ch: char, size: f32, col: Rgba, action: Action) {
        self.icon_button_tip(r, ch, size, col, action, None);
    }

    fn icon_button_tip(
        &mut self,
        r: RectF,
        ch: char,
        size: f32,
        col: Rgba,
        action: Action,
        tip: Option<String>,
    ) {
        let hov = self.spot_tip(r, r.h * 0.5, action, true, tip);
        self.draw_icon(ch, r, size, if hov { self.st.palette.text } else { col });
    }

    fn pill_button(&mut self, r: RectF, label: &str, primary: bool, action: Action) {
        let c = &self.st.palette;
        let bg = if primary { c.accent } else { c.card };
        let fg = if primary { c.on_accent } else { c.text };
        self.fill_rr(r, 10.0, bg);
        if !primary {
            self.stroke_rr(r.inset(0.5, 0.5), 10.0, 1.0, c.card_border);
        }
        self.spot(r, 10.0, action, true);
        self.draw_text(label, r, 12.5, true, DWRITE_TEXT_ALIGNMENT_CENTER, fg);
    }
}

/// Paints the entire panel inside `bounds` (in DIPs), returning updated `(hits, content_h, viewport_h)`.
/// When `opaque_backdrop` is true (e.g. PNG render mode), draws the rounded panel glass body explicitly.
pub fn paint_panel(
    rt: &ID2D1RenderTarget,
    text: &TextEngine,
    st: &WidgetState,
    bounds: RectF,
    opaque_backdrop: bool,
) -> (Vec<HitBox>, f32, f32) {
    let c = &st.palette;
    unsafe { rt.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };

    let mut d = Draw {
        rt,
        text,
        st,
        hits: Vec::with_capacity(64),
        hover_idx: st.hover_idx,
        hit_scroll_y: 0.0,
        clip_rect: None,
    };

    if opaque_backdrop {
        d.fill_rr(bounds, c.corner_radius, c.surface);
        d.stroke_rr(
            bounds.inset(0.5, 0.5),
            c.corner_radius,
            1.0,
            c.surface_border,
        );
    } else {
        // Live DWM Acrylic window: fill softly tinted glass surface; DWM supplies blur + rounded frame.
        d.fill_rr(bounds, 0.0, c.surface);
    }

    // Subtle drag handle bar centered in top margin.
    d.fill_rr(
        RectF::new(bounds.cx() - 18.0, bounds.y + 6.0, 36.0, 3.0),
        1.5,
        c.text.alpha(0.18),
    );

    let mut a = bounds.inset(PAD, PAD);
    let today = st.today();
    let day = today.add(st.day_offset);
    let score = st.life.day_score(day);
    let streak = st.life.streak(today);
    let all_done = score.total > 0 && score.done >= score.total;

    // Header row.
    let sub_text = if st.tab == Tab::Settings {
        match st.compat {
            SmoothCompat::Compatible { version } => format!("Companion · Smooth {version}"),
            SmoothCompat::UntestedNewer { version } => format!("Smooth {version} (fallback)"),
            SmoothCompat::Standalone => format!("Standalone v{}", env!("CARGO_PKG_VERSION")),
        }
    } else if st.day_offset < 0 {
        let lbl = if st.day_offset == -1 {
            "Yesterday"
        } else {
            day.weekday_name()
        };
        format!("{lbl} · {}%", (score.ratio * 100.0).round() as u32)
    } else if all_done {
        if streak > 0 {
            format!("All done · {streak}d streak")
        } else {
            "All done for today".into()
        }
    } else if streak > 0 {
        format!(
            "{}% · {streak}d streak",
            (score.ratio * 100.0).round() as u32
        )
    } else {
        format!(
            "{}/{} · {}%",
            score.done,
            score.total,
            (score.ratio * 100.0).round() as u32
        )
    };
    let sub_col = if all_done {
        c.good
    } else if st.day_offset < 0 || streak > 0 {
        c.accent
    } else {
        c.dim
    };

    let close_btn = RectF::new(a.right() - 28.0, a.y - 3.0, 28.0, 28.0);
    let pin_btn = RectF::new(a.right() - 58.0, a.y - 3.0, 28.0, 28.0);
    let gear_btn = RectF::new(a.right() - 88.0, a.y - 3.0, 28.0, 28.0);
    let bell_btn = RectF::new(a.right() - 118.0, a.y - 3.0, 28.0, 28.0);

    let mut hdr = a.cut_top(24.0);
    a.cut_top(6.0);
    hdr.cut_right(124.0);
    let tw = d.measure("Life Status", 15.0, true) + 9.0;
    d.draw_text(
        "Life Status",
        hdr.cut_left(tw),
        15.0,
        true,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.text,
    );
    d.draw_text(
        &sub_text,
        RectF::new(hdr.x, hdr.y + 1.0, hdr.w, hdr.h),
        12.0,
        false,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        sub_col,
    );

    // Header buttons: Bell, Settings, Desktop/On-Top pin, Hide-to-tray.
    if st.settings.reminders {
        d.fill_rr(bell_btn, 14.0, c.accent.alpha(0.18));
        d.icon_button(
            bell_btn,
            glyph::BELL,
            13.5,
            c.accent,
            Action::ToggleReminders,
        );
    } else {
        d.icon_button(
            bell_btn,
            glyph::BELL_OFF,
            13.5,
            c.dim,
            Action::ToggleReminders,
        );
    }
    let next_tab_for_gear = if st.tab == Tab::Settings {
        st.prev_tab
    } else {
        Tab::Settings
    };
    if st.tab == Tab::Settings {
        d.fill_rr(gear_btn, 14.0, c.accent.alpha(0.18));
        d.icon_button(
            gear_btn,
            glyph::SETTINGS,
            13.5,
            c.accent,
            Action::SwitchTab(next_tab_for_gear),
        );
    } else {
        d.icon_button(
            gear_btn,
            glyph::SETTINGS,
            13.5,
            c.dim,
            Action::SwitchTab(next_tab_for_gear),
        );
    }
    let on_top = st.settings.layer == LayerMode::AlwaysOnTop;
    let next_layer = if on_top {
        LayerMode::Desktop
    } else {
        LayerMode::AlwaysOnTop
    };
    if on_top {
        d.fill_rr(pin_btn, 14.0, c.accent.alpha(0.18));
        d.icon_button(
            pin_btn,
            glyph::UNPIN,
            13.5,
            c.accent,
            Action::SetLayer(next_layer),
        );
    } else {
        d.icon_button(
            pin_btn,
            glyph::PIN,
            13.5,
            c.dim,
            Action::SetLayer(next_layer),
        );
    }
    d.icon_button(close_btn, glyph::CLOSE, 12.5, c.dim, Action::HideToTray);

    // One banner at a time: data problems first, then updates, then Smooth compatibility.
    if let Some(problem) = st.data_problem {
        let mut ban = a.cut_top(34.0);
        a.cut_top(8.0);
        d.fill_rr(ban, 10.0, c.bad.alpha(0.14));
        d.stroke_rr(ban.inset(0.5, 0.5), 10.0, 1.0, c.bad.alpha(0.42));
        let msg = match problem {
            DataProblem::Unreadable => {
                let act = ban.cut_right(92.0).inset(4.0, 4.0);
                d.pill_button(act, "Open folder", false, Action::OpenDataFolder);
                "Data file can't be read. Nothing was changed."
            }
            DataProblem::NotSaved => "Your last change was not saved. Please try again.",
        };
        d.draw_text(
            msg,
            ban.inset(10.0, 0.0),
            12.0,
            true,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            c.text,
        );
    } else if let Some(rel) = &st.update_available {
        let mut ban = a.cut_top(34.0);
        a.cut_top(8.0);
        d.fill_rr(ban, 10.0, c.accent.alpha(0.16));
        d.stroke_rr(ban.inset(0.5, 0.5), 10.0, 1.0, c.accent.alpha(0.40));
        let act = ban.cut_right(68.0).inset(4.0, 4.0);
        d.pill_button(act, "Update", true, Action::ApplyUpdate);
        let msg = format!("Smooth Life v{} available", rel.version);
        d.draw_text(
            &msg,
            ban.inset(10.0, 0.0),
            12.0,
            true,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            c.text,
        );
    } else if st.show_compat_banner() {
        if let Some(ver) = st.compat.untested_version() {
            let mut ban = a.cut_top(34.0);
            a.cut_top(8.0);
            d.fill_rr(ban, 10.0, c.warn.alpha(0.14));
            d.stroke_rr(ban.inset(0.5, 0.5), 10.0, 1.0, c.warn.alpha(0.38));
            let dismiss = ban.cut_right(28.0).center(22.0, 22.0);
            d.icon_button(
                dismiss,
                glyph::CLOSE,
                10.5,
                c.warn,
                Action::DismissCompatBanner,
            );
            let upd = ban.cut_right(58.0).inset(2.0, 5.0);
            d.fill_rr(upd, 7.0, c.warn.alpha(0.22));
            d.spot(upd, 7.0, Action::CheckUpdates, true);
            d.draw_text(
                "Update",
                upd,
                11.0,
                true,
                DWRITE_TEXT_ALIGNMENT_CENTER,
                c.warn,
            );
            let msg = format!("Smooth {ver} detected · fallback theme");
            d.draw_text(
                &msg,
                ban.inset(10.0, 0.0),
                11.5,
                false,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                c.warn,
            );
        }
    }

    // Segmented control. `Posts` is only there for people who sync Buffer.
    let seg_r = a.cut_top(36.0);
    a.cut_top(10.0);
    d.fill_rr(seg_r, 12.0, c.card);
    let inner_seg = seg_r.inset(3.0, 3.0);
    let open_tasks = st.life.open_tasks();
    let open_fus = st.life.open_followups();
    let mut tabs = vec![
        (
            if all_done {
                "Today".to_string()
            } else {
                format!("Today  {}/{}", score.done, score.total)
            },
            Tab::Today,
        ),
        (
            if open_tasks > 0 {
                format!("Tasks  {open_tasks}")
            } else {
                "Tasks".to_string()
            },
            Tab::Tasks,
        ),
        (
            if open_fus > 0 {
                format!("Follow-ups  {open_fus}")
            } else {
                "Follow-ups".to_string()
            },
            Tab::FollowUps,
        ),
    ];
    if st.life.has_posts() {
        let label = match st.life.upcoming_posts().len() {
            0 => "Posts".to_string(),
            n => format!("Posts  {n}"),
        };
        tabs.push((label, Tab::Posts));
    }
    let col_w = (inner_seg.w - 2.0 * (tabs.len() - 1) as f32) / tabs.len() as f32;
    let tab_font = if tabs.len() > 3 { 12.0 } else { 12.5 };
    for (i, (label, tab)) in tabs.iter().enumerate() {
        let tr = RectF::new(
            inner_seg.x + i as f32 * (col_w + 2.0),
            inner_seg.y,
            col_w,
            inner_seg.h,
        );
        let active = st.tab == *tab;
        if active {
            d.fill_rr(
                tr,
                9.5,
                if c.dark {
                    Rgba::rgb(0xFFFFFF).alpha(0.14)
                } else {
                    Rgba::rgb(0xFFFFFF).alpha(0.92)
                },
            );
        }
        d.spot(tr, 9.5, Action::SwitchTab(*tab), !active);
        d.draw_text(
            label,
            tr,
            tab_font,
            active,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            if active { c.text } else { c.dim },
        );
    }

    let paused = st.compat.should_pause(st.settings.compat_policy) && st.tab != Tab::Settings;

    // Inline quick-add input footer on Tasks / Follow-ups.
    if !paused && matches!(st.tab, Tab::Tasks | Tab::FollowUps) {
        let foot = a.cut_bottom(36.0);
        a.cut_bottom(8.0);
        let placeholder = if st.tab == Tab::Tasks {
            "Add task, p: project, or !urgent"
        } else {
            "Add follow-up: Who - topic (email)"
        };
        paint_input(
            &mut d,
            foot,
            st.active_draft(),
            placeholder,
            st.input_focused,
        );
    }

    let viewport = a;
    let total_h = body_height(st);
    let scroll = st.scroll_y.clamp(0.0, (total_h - viewport.h).max(0.0));

    // Clip and paint scrollable body.
    unsafe { rt.PushAxisAlignedClip(&d2d_rect(viewport), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    d.hit_scroll_y = 0.0;
    d.clip_rect = Some(viewport);
    let mut body_r = RectF::new(
        viewport.x,
        viewport.y - scroll,
        viewport.w,
        total_h.max(viewport.h),
    );

    if paused {
        paint_paused(&mut d, body_r);
    } else {
        match st.tab {
            Tab::Today => paint_today(&mut d, &mut body_r),
            Tab::Tasks => paint_tasks(&mut d, &mut body_r),
            Tab::FollowUps => paint_followups(&mut d, &mut body_r),
            Tab::Posts => posts::paint(&mut d, &mut body_r),
            Tab::Settings => paint_settings(&mut d, &mut body_r),
        }
    }

    unsafe { rt.PopAxisAlignedClip() };

    // Scroll indicator when body overflows viewport.
    if total_h > viewport.h + 2.0 {
        let ratio = (viewport.h / total_h).clamp(0.12, 1.0);
        let thumb_h = (viewport.h * ratio).max(24.0);
        let frac = scroll / (total_h - viewport.h).max(1.0);
        let thumb_y = viewport.y + (viewport.h - thumb_h) * frac;
        d.fill_rr(
            RectF::new(viewport.right() + 4.0, thumb_y, 3.5, thumb_h),
            1.75,
            c.faint.alpha(0.35),
        );
    }

    // Floating hover tooltip for jump links and truncated task labels.
    if !opaque_backdrop {
        if let Some((anchor, tip_text)) = st
            .hover_idx
            .and_then(|i| d.hits.get(i))
            .and_then(|h| h.tip.as_deref().map(|t| (h.rect, t.to_string())))
        {
            let max_w = (bounds.w - 24.0).max(120.0);
            let tw = (d.measure(&tip_text, 11.5, false) + 18.0).clamp(48.0, max_w);
            let th = 26.0;
            let tx = (anchor.cx() - tw * 0.5).clamp(bounds.x + 12.0, bounds.right() - 12.0 - tw);
            let ty = if anchor.y - th - 6.0 >= bounds.y + 8.0 {
                anchor.y - th - 6.0
            } else {
                (anchor.bottom() + 6.0).min(bounds.bottom() - th - 8.0)
            };
            let tr = RectF::new(tx, ty, tw, th);
            let bg = if c.dark {
                Rgba::rgb(0x16181F).alpha(0.96)
            } else {
                Rgba::rgb(0xFFFFFF).alpha(0.97)
            };
            d.fill_rr(tr, 8.0, bg);
            d.stroke_rr(tr.inset(0.5, 0.5), 8.0, 1.0, c.surface_border);
            d.draw_text(
                &tip_text,
                tr.inset(8.0, 0.0),
                11.5,
                false,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                c.text,
            );
        }
    }

    let _ = D2D1_LAYER_OPTIONS_NONE;
    let _ = ID2D1RenderTarget::IID;
    (d.hits, total_h, viewport.h)
}

fn paint_input(d: &mut Draw, r: RectF, text: &str, placeholder: &str, focused: bool) {
    let c = &d.st.palette;
    d.fill_rr(r, 11.0, c.card);
    d.stroke_rr(
        r.inset(0.5, 0.5),
        11.0,
        if focused { 1.5 } else { 1.0 },
        if focused { c.accent } else { c.card_border },
    );
    d.spot(r, 11.0, Action::FocusInput, false);
    let mut q = r.inset(10.0, 0.0);
    let ic = q.cut_left(20.0);
    d.draw_icon(
        glyph::ADD,
        ic,
        13.0,
        if focused { c.accent } else { c.faint },
    );
    q.cut_left(6.0);
    if text.is_empty() {
        d.draw_text(
            placeholder,
            q,
            12.5,
            false,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            c.faint,
        );
        if focused {
            d.fill_rr(RectF::new(q.x, q.cy() - 8.0, 1.5, 16.0), 0.75, c.accent);
        }
    } else {
        d.draw_text(text, q, 12.5, false, DWRITE_TEXT_ALIGNMENT_LEADING, c.text);
        if focused {
            let cx = (q.x + d.measure(text, 12.5, false) + 1.0).min(q.right() - 2.0);
            d.fill_rr(RectF::new(cx, q.cy() - 8.0, 1.5, 16.0), 0.75, c.accent);
        }
    }
}

fn paint_paused(d: &mut Draw, area: RectF) {
    let c = &d.st.palette;
    let card = RectF::new(area.x, area.y + 8.0, area.w, 224.0);
    d.card(card);
    let mut q = card.inset(20.0, 18.0);
    d.draw_icon(glyph::INFO, q.cut_top(34.0), 26.0, c.warn);
    q.cut_top(8.0);
    let ver =
        d.st.compat
            .untested_version()
            .map(|v| v.to_string())
            .unwrap_or_else(|| "newer".into());
    d.draw_text(
        &format!("Paused for Smooth {ver}"),
        q.cut_top(24.0),
        15.0,
        true,
        DWRITE_TEXT_ALIGNMENT_CENTER,
        c.text,
    );
    q.cut_top(4.0);
    let detail = format!(
        "Strict pause is on (tested up to Smooth {}.{}.x)",
        TESTED_SMOOTH_MAX.0, TESTED_SMOOTH_MAX.1
    );
    d.draw_text(
        &detail,
        q.cut_top(20.0),
        12.0,
        false,
        DWRITE_TEXT_ALIGNMENT_CENTER,
        c.dim,
    );
    if let Some(status) = &d.st.update_status {
        q.cut_top(4.0);
        d.draw_text(
            status,
            q.cut_top(18.0),
            11.5,
            false,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            c.accent,
        );
    }
    q.cut_top(16.0);
    let row = q.cut_top(34.0);
    let half = (row.w - 10.0) * 0.5;
    d.pill_button(
        RectF::new(row.x, row.y, half, row.h),
        "Check for updates",
        true,
        Action::CheckUpdates,
    );
    d.pill_button(
        RectF::new(row.x + half + 10.0, row.y, half, row.h),
        "Resume standalone",
        false,
        Action::ResumeStandalone,
    );
}

fn paint_today(d: &mut Draw, a: &mut RectF) {
    let st = d.st;
    let c = &st.palette;
    let today = st.today();
    let day = today.add(st.day_offset);
    let counters: Vec<&HabitDef> = st
        .life
        .enabled_habits()
        .filter(|h| h.is_counter())
        .collect();
    let toggles: Vec<&HabitDef> = st
        .life
        .enabled_habits()
        .filter(|h| !h.is_counter())
        .collect();

    if !counters.is_empty() {
        let card_h = 20.0 + counters.len() as f32 * COUNTER_ROW - 10.0;
        let card = a.cut_top(card_h);
        a.cut_top(10.0);
        d.card(card);
        let mut inner = card.inset(14.0, 10.0);
        for (idx, h) in counters.iter().enumerate() {
            if idx > 0 {
                inner.cut_top(10.0);
            }
            let mut block = inner.cut_top(COUNTER_ROW - 10.0);
            let count = st.life.count(day, &h.id);
            let target = h.target.max(1);
            let done = count >= target;
            let fill_col = if done { c.good } else { c.accent };

            let mut top = block.cut_top(26.0);
            let plus = top.cut_right(44.0);
            top.cut_right(6.0);
            let minus = top.cut_right(26.0);
            top.cut_right(8.0);

            d.pill_button(
                plus,
                "+1",
                !done,
                Action::StepHabit {
                    id: h.id.clone(),
                    delta: 1,
                },
            );
            if count > 0 {
                d.icon_button(
                    minus.center(24.0, 24.0),
                    glyph::MINUS,
                    12.0,
                    c.dim,
                    Action::StepHabit {
                        id: h.id.clone(),
                        delta: -1,
                    },
                );
            } else {
                d.draw_icon(
                    glyph::MINUS,
                    minus.center(24.0, 24.0),
                    12.0,
                    c.faint.alpha(0.45),
                );
            }

            let icon_box = top.cut_left(22.0);
            d.draw_icon(habit_glyph(&h.icon), icon_box, 14.5, fill_col);
            top.cut_left(7.0);
            let tw = d.measure(&h.name, 13.5, true) + 8.0;
            d.draw_text(
                &h.name,
                top.cut_left(tw),
                13.5,
                true,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                c.text,
            );
            let stat = if h.unit.is_empty() {
                format!("{count}/{target}")
            } else {
                format!("{count}/{target} {}", h.unit)
            };
            d.draw_text(
                &stat,
                top,
                12.0,
                false,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                if done { c.good } else { c.dim },
            );

            block.cut_top(8.0);
            let bar = block.cut_top(12.0);
            let segs = (target as usize).clamp(1, 12);
            let gap = if segs > 6 { 4.0 } else { 6.0 };
            let seg_w = (bar.w - gap * (segs - 1) as f32) / segs as f32;
            for i in 0..segs {
                let filled = if target as usize <= segs {
                    (i as u16) < count
                } else {
                    (count as f32 / target as f32) >= (i as f32 + 1.0) / segs as f32
                };
                let pill = RectF::new(bar.x + i as f32 * (seg_w + gap), bar.y + 1.0, seg_w, 10.0);
                d.fill_rr(pill, 5.0, if filled { fill_col } else { c.track });
            }
            d.spot(
                bar,
                6.0,
                Action::StepHabit {
                    id: h.id.clone(),
                    delta: 1,
                },
                false,
            );
        }
    }

    if !toggles.is_empty() {
        for (row_idx, chunk) in toggles.chunks(2).enumerate() {
            if row_idx > 0 {
                a.cut_top(TOGGLE_GAP);
            }
            let row = a.cut_top(TOGGLE_ROW);
            let half = (row.w - 8.0) * 0.5;
            for (col_idx, h) in chunk.iter().enumerate() {
                let r = if chunk.len() == 1 {
                    row
                } else {
                    RectF::new(row.x + col_idx as f32 * (half + 8.0), row.y, half, row.h)
                };
                let done = st.life.count(day, &h.id) >= h.target.max(1);
                let h_streak = st.life.habit_streak(today, &h.id);
                if done {
                    d.fill_rr(r, 14.0, c.good.alpha(0.16));
                    d.stroke_rr(r.inset(0.5, 0.5), 14.0, 1.0, c.good.alpha(0.45));
                } else {
                    d.card(r);
                }
                d.spot(r, 14.0, Action::ToggleHabit(h.id.clone()), true);
                let mut q = r.inset(11.0, 0.0);
                let badge = q.cut_left(26.0).center(26.0, 26.0);
                d.fill_rr(badge, 9.0, if done { c.good } else { c.track });
                d.draw_icon(
                    if done {
                        glyph::CHECK
                    } else {
                        habit_glyph(&h.icon)
                    },
                    badge,
                    if done { 12.0 } else { 13.0 },
                    if done { c.on_accent } else { c.dim },
                );
                q.cut_left(9.0);
                if h_streak >= 2 {
                    let stxt = format!("{h_streak}d");
                    let sw = d.measure(&stxt, 11.0, true) + 6.0;
                    d.draw_text(
                        &stxt,
                        q.cut_right(sw),
                        11.0,
                        true,
                        DWRITE_TEXT_ALIGNMENT_TRAILING,
                        if done { c.good } else { c.faint },
                    );
                }
                d.draw_text(
                    &h.name,
                    q,
                    13.0,
                    done,
                    DWRITE_TEXT_ALIGNMENT_LEADING,
                    if done { c.text } else { c.dim },
                );
            }
        }
        a.cut_top(10.0);
    }

    // 7-day history card.
    let hist_card = a.cut_top(HISTORY_H);
    d.card(hist_card);
    let mut hq = hist_card.inset(14.0, 10.0);
    let mut head = hq.cut_top(20.0);
    let streak = st.life.streak(today);
    let right_txt = if streak > 0 {
        format!("{streak}d streak")
    } else {
        format!("{}%", (st.life.day_score(day).ratio * 100.0).round() as u32)
    };
    let rw = d.measure(&right_txt, 12.0, true) + 4.0;
    d.draw_text(
        &right_txt,
        head.cut_right(rw),
        12.0,
        true,
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        if streak > 0 { c.accent } else { c.dim },
    );
    d.draw_text(
        "7-day streak",
        head,
        12.0,
        true,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.dim,
    );
    hq.cut_top(6.0);

    let history = st.life.history(today, 7);
    let col_w = (hq.w - 6.0 * 8.0) / 7.0;
    for (idx, (day_item, sc)) in history.into_iter().enumerate() {
        let col = RectF::new(hq.x + idx as f32 * (col_w + 8.0), hq.y, col_w, hq.h);
        let selected = day_item == day;
        let offset = day_item.days() - today.days();
        let bar = RectF::new(
            col.x + 6.0,
            col.y,
            (col.w - 12.0).max(8.0),
            (col.h - 20.0).max(20.0),
        );
        d.fill_rr(bar, 6.0, c.track);
        if sc.ratio > 0.0 {
            let fh = (bar.h * sc.ratio).max(6.0);
            let fill = RectF::new(bar.x, bar.bottom() - fh, bar.w, fh);
            let base = if sc.ratio >= 0.999 {
                c.good
            } else if sc.ratio >= STREAK_THRESHOLD {
                c.accent
            } else {
                c.accent.alpha(0.55)
            };
            d.fill_rr(fill, 6.0, if selected { base } else { base.alpha(0.75) });
        }
        if selected {
            d.stroke_rr(bar.inset(-1.5, -1.5), 7.5, 1.5, c.accent);
        }
        d.draw_text(
            day_item.weekday_short(),
            RectF::new(col.x - 4.0, col.bottom() - 16.0, col.w + 8.0, 15.0),
            11.0,
            selected,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            if selected { c.text } else { c.faint },
        );
        d.spot(col, 8.0, Action::SelectDay(offset), true);
    }

    // Up next preview strip.
    let preview_count = up_next_count(st);
    if preview_count > 0 {
        a.cut_top(10.0);
        d.draw_text(
            "Up next",
            a.cut_top(SEC_H).inset(4.0, 0.0),
            12.0,
            true,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            c.dim,
        );
        let card = a.cut_top(CARD_PAD + preview_count as f32 * PREVIEW_ROW);
        d.card(card);
        let mut inner = card.inset(8.0, CARD_PAD * 0.5);
        let mut shown = 0usize;

        if let Some(f) = st
            .life
            .sorted_followups(today)
            .into_iter()
            .find(|f| matches!(f.due_state(today), DueState::Overdue | DueState::Today))
        {
            let mut r = inner.cut_top(PREVIEW_ROW);
            d.spot(r, 9.0, Action::SwitchTab(Tab::FollowUps), true);
            r = r.inset(6.0, 0.0);
            let col = if f.due_state(today) == DueState::Overdue {
                c.bad
            } else {
                c.warn
            };
            d.draw_icon(glyph::MAIL, r.cut_left(18.0), 13.0, col);
            r.cut_left(8.0);
            let tag = if f.due_state(today) == DueState::Overdue {
                "Overdue"
            } else {
                "Due today"
            };
            let tw = d.measure(tag, 11.0, true) + 8.0;
            d.draw_text(
                tag,
                r.cut_right(tw),
                11.0,
                true,
                DWRITE_TEXT_ALIGNMENT_TRAILING,
                col,
            );
            let txt = if f.subject.is_empty() {
                f.who.clone()
            } else {
                format!("{} · {}", f.who, f.subject)
            };
            d.draw_text(&txt, r, 12.5, true, DWRITE_TEXT_ALIGNMENT_LEADING, c.text);
            shown += 1;
        }
        if let Some(p) = posts::up_next(st) {
            posts::paint_up_next(d, inner.cut_top(PREVIEW_ROW), p);
            shown += 1;
        }
        for t in st
            .life
            .sorted_tasks()
            .into_iter()
            .filter(|t| !t.done)
            .take(2)
        {
            if shown >= 3 {
                break;
            }
            let mut r = inner.cut_top(PREVIEW_ROW);
            if let Some((uri, kind)) = st.life.task_link_target(t) {
                let open = r.cut_right(26.0).center(22.0, 22.0);
                d.icon_button_tip(
                    open,
                    link_glyph(kind),
                    12.0,
                    c.dim,
                    Action::OpenLink(uri.to_string()),
                    Some(uri.to_string()),
                );
            }
            if let Some(tid) = st.life.task_thread_id(t) {
                let open = r.cut_right(26.0).center(22.0, 22.0);
                let tip = match st.life.task_project(t) {
                    Some(p) => format!("Open T3 thread · {}", p.name),
                    None => "Open T3 thread".into(),
                };
                d.icon_button_tip(
                    open,
                    glyph::WINDOW,
                    12.0,
                    c.dim,
                    Action::OpenT3Thread(tid.to_string()),
                    Some(tip),
                );
            }
            let avail_w = (r.w - 38.0).max(0.0);
            let row_tip = (d.measure(&t.text, 12.5, false) > avail_w).then(|| t.text.clone());
            d.spot_tip(r, 9.0, Action::ToggleTask(t.id.clone()), true, row_tip);
            r = r.inset(6.0, 0.0);
            let box_r = r.cut_left(18.0).center(15.0, 15.0);
            d.stroke_rr(
                box_r,
                5.0,
                1.5,
                if t.priority == Priority::High {
                    c.warn
                } else {
                    c.faint
                },
            );
            r.cut_left(8.0);
            if let Some(p) = &t.project {
                let tag = format!("#{p}");
                let pw = d.measure(&tag, 11.0, false) + 8.0;
                d.draw_text(
                    &tag,
                    r.cut_right(pw),
                    11.0,
                    false,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    c.faint,
                );
            }
            d.draw_text(
                &t.text,
                r,
                12.5,
                false,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                c.text,
            );
            shown += 1;
        }
        for p in st
            .life
            .projects
            .iter()
            .filter(|p| p.status != ProjectStatus::Done)
        {
            if shown >= 3 {
                break;
            }
            let mut r = inner.cut_top(PREVIEW_ROW);
            d.spot(r, 9.0, Action::SwitchTab(Tab::Tasks), true);
            r = r.inset(6.0, 0.0);
            d.draw_icon(glyph::FOLDER, r.cut_left(18.0), 13.0, c.accent);
            r.cut_left(8.0);
            let (dn, tot) = st.life.project_tasks(&p.id);
            if tot > 0 {
                let stat = format!("{dn}/{tot}");
                let sw = d.measure(&stat, 11.5, true) + 6.0;
                d.draw_text(
                    &stat,
                    r.cut_right(sw),
                    11.5,
                    true,
                    DWRITE_TEXT_ALIGNMENT_TRAILING,
                    c.dim,
                );
            }
            d.draw_text(
                &p.name,
                r,
                12.5,
                true,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                c.text,
            );
            shown += 1;
        }
    }
}

fn paint_tasks(d: &mut Draw, a: &mut RectF) {
    let st = d.st;
    let c = &st.palette;
    let projects = visible_projects(st);
    let has_closed = st
        .life
        .projects
        .iter()
        .any(|p| p.status == ProjectStatus::Done);

    let mut ph = a.cut_top(SEC_H);
    if has_closed {
        let lbl = if st.show_closed {
            "Hide closed"
        } else {
            "Show closed"
        };
        let w = d.measure(lbl, 11.5, true) + 12.0;
        let btn = ph.cut_right(w);
        d.spot(btn, 6.0, Action::ToggleShowClosed, true);
        d.draw_text(
            lbl,
            btn,
            11.5,
            true,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
            c.accent,
        );
    }
    d.draw_text(
        "Active projects",
        ph.inset(4.0, 0.0),
        12.0,
        true,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.dim,
    );

    if projects.is_empty() && st.life.projects.is_empty() {
        let r = a.cut_top(48.0);
        a.cut_top(10.0);
        d.card(r);
        d.draw_text(
            "Type p: Project name below or sync via CLI",
            r.inset(12.0, 0.0),
            12.0,
            false,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            c.faint,
        );
    } else if projects.is_empty() {
        let r = a.cut_top(CARD_PAD + PROJECT_ROW);
        a.cut_top(10.0);
        d.card(r);
        d.draw_text(
            "No active projects",
            r,
            12.5,
            false,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            c.faint,
        );
    } else {
        let rows_h: f32 = projects.iter().map(|p| project_row_h(st, p)).sum();
        let card = a.cut_top(CARD_PAD + rows_h);
        a.cut_top(10.0);
        d.card(card);
        let mut inner = card.inset(8.0, CARD_PAD * 0.5);
        for p in projects {
            let trans = st.project_transition(&p.id);
            let (opacity, scale) = trans.unwrap_or((1.0, 1.0));
            let rh = PROJECT_ROW * scale;
            let mut row = inner.cut_top(rh);
            if opacity <= 0.02 || rh < 14.0 {
                continue;
            }
            let fade = |col: Rgba| col.mul_alpha(opacity);
            let done = p.status == ProjectStatus::Done;
            if trans.is_some() {
                d.fill_rr(row.inset(2.0, 2.0), 10.0, c.good.alpha(0.11 * opacity));
            }
            let del = row.cut_right(28.0).center(24.0, 24.0);
            if opacity > 0.5 {
                d.icon_button(
                    del,
                    glyph::CLOSE,
                    11.5,
                    c.dim,
                    Action::DeleteProject(p.id.clone()),
                );
            }
            if let Some((uri, kind)) = p.link_target() {
                let open = row.cut_right(28.0).center(24.0, 24.0);
                if opacity > 0.5 {
                    d.icon_button_tip(
                        open,
                        link_glyph(kind),
                        12.5,
                        c.dim,
                        Action::OpenLink(uri.to_string()),
                        Some(uri.to_string()),
                    );
                }
            }
            if let Some(tid) = &p.t3_thread_id {
                let open = row.cut_right(28.0).center(24.0, 24.0);
                if opacity > 0.5 {
                    d.icon_button_tip(
                        open,
                        glyph::WINDOW,
                        12.5,
                        c.dim,
                        Action::OpenT3Thread(tid.clone()),
                        Some(format!("Open T3 thread · {}", p.name)),
                    );
                }
            }
            if opacity > 0.5 {
                d.spot(row, 10.0, Action::ToggleProject(p.id.clone()), true);
            }

            let mut q = row.inset(6.0, 6.0);
            let chk = q.cut_left(22.0).center(18.0, 18.0);
            if done {
                d.fill_rr(chk, 9.0, fade(c.good));
                d.draw_icon(glyph::CHECK, chk, 11.0, fade(c.on_accent));
            } else {
                d.stroke_rr(chk, 9.0, 1.6, fade(c.accent));
            }
            q.cut_left(9.0);

            let mut top = q.cut_top(20.0);
            if trans.is_some() {
                let bw = d.measure("Completed", 10.5, true) + 12.0;
                let pill = top.cut_right(bw).center(bw - 2.0, 17.0);
                d.fill_rr(pill, 8.5, c.good.alpha(0.16 * opacity));
                d.draw_text(
                    "Completed",
                    pill,
                    10.5,
                    true,
                    DWRITE_TEXT_ALIGNMENT_CENTER,
                    fade(c.good),
                );
                top.cut_right(4.0);
            } else {
                let (dn, tot) = st.life.project_tasks(&p.id);
                if tot > 0 {
                    let stat = format!("{dn}/{tot}");
                    let sw = d.measure(&stat, 11.5, true) + 8.0;
                    d.draw_text(
                        &stat,
                        top.cut_right(sw),
                        11.5,
                        true,
                        DWRITE_TEXT_ALIGNMENT_TRAILING,
                        fade(if dn == tot { c.good } else { c.dim }),
                    );
                }
            }
            d.draw_text(
                &p.name,
                top,
                13.0,
                !done,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                fade(if done { c.faint } else { c.text }),
            );
            let sub = if !p.next_step.is_empty() {
                p.next_step.clone()
            } else if done {
                "Completed".into()
            } else {
                format!("#{}", p.id)
            };
            d.draw_text(
                &sub,
                q,
                11.5,
                false,
                DWRITE_TEXT_ALIGNMENT_LEADING,
                fade(if done { c.faint } else { c.dim }),
            );
        }
    }

    // Tasks header.
    let tasks = st.life.sorted_tasks();
    let has_done = tasks.iter().any(|t| t.done);
    let mut th = a.cut_top(SEC_H);
    if has_done {
        let w = d.measure("Clear done", 11.5, true) + 12.0;
        let btn = th.cut_right(w);
        d.spot(btn, 6.0, Action::ClearDoneTasks, true);
        d.draw_text(
            "Clear done",
            btn,
            11.5,
            true,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
            c.dim,
        );
    }
    d.draw_text(
        "Open tasks",
        th.inset(4.0, 0.0),
        12.0,
        true,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.dim,
    );

    if tasks.is_empty() {
        let r = a.cut_top(92.0);
        d.card(r);
        let mut q = r.inset(12.0, 14.0);
        d.draw_icon(glyph::TODO, q.cut_top(24.0), 18.0, c.faint);
        d.draw_text(
            "No open tasks",
            q.cut_top(20.0),
            13.0,
            true,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            c.dim,
        );
        d.draw_text(
            "Add one below or sync via smooth-life CLI",
            q.cut_top(18.0),
            11.5,
            false,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            c.faint,
        );
        return;
    }

    let rows_h: f32 = tasks.iter().map(|t| task_row_h(t)).sum();
    let card = a.cut_top(CARD_PAD + rows_h);
    d.card(card);
    let mut inner = card.inset(8.0, CARD_PAD * 0.5);
    let today = st.today();
    for t in tasks {
        let rh = task_row_h(t);
        paint_task_row(d, inner.cut_top(rh), t, today);
    }
}

fn paint_task_row(d: &mut Draw, mut row: RectF, t: &LifeTask, today: Date) {
    let st = d.st;
    let c = &st.palette;
    let has_meta = task_has_meta(t);
    let del = row.cut_right(26.0).center(24.0, 24.0);
    d.icon_button(
        del,
        glyph::CLOSE,
        11.5,
        c.dim,
        Action::DeleteTask(t.id.clone()),
    );
    if let Some((uri, kind)) = st.life.task_link_target(t) {
        let open = row.cut_right(26.0).center(24.0, 24.0);
        d.icon_button_tip(
            open,
            link_glyph(kind),
            12.5,
            c.dim,
            Action::OpenLink(uri.to_string()),
            Some(uri.to_string()),
        );
    }
    if let Some(tid) = st.life.task_thread_id(t) {
        let open = row.cut_right(26.0).center(24.0, 24.0);
        let tip = match st.life.task_project(t) {
            Some(p) => format!("Open T3 thread · {}", p.name),
            None => "Open T3 thread".into(),
        };
        d.icon_button_tip(
            open,
            glyph::WINDOW,
            12.5,
            c.dim,
            Action::OpenT3Thread(tid.to_string()),
            Some(tip),
        );
    }

    let bold = t.priority == Priority::High && !t.done;
    let text_avail = (row.w - 41.0).max(0.0);
    let row_tip = (d.measure(&t.text, 13.0, bold) > text_avail).then(|| t.text.clone());
    d.spot_tip(row, 10.0, Action::ToggleTask(t.id.clone()), true, row_tip);

    let mut q = row.inset(6.0, if has_meta { 6.0 } else { 0.0 });
    let chk_col = q.cut_left(20.0);
    let chk = if has_meta {
        RectF::new(chk_col.x + 1.5, chk_col.y + 2.0, 17.0, 17.0)
    } else {
        chk_col.center(17.0, 17.0)
    };
    if t.done {
        d.fill_rr(chk, 5.5, c.accent);
        d.draw_icon(glyph::CHECK, chk, 10.5, c.on_accent);
    } else {
        d.stroke_rr(
            chk,
            5.5,
            1.6,
            if t.priority == Priority::High {
                c.warn
            } else {
                c.faint
            },
        );
    }
    q.cut_left(9.0);

    let fg = if t.done { c.faint } else { c.text };
    if !has_meta {
        d.draw_text(&t.text, q, 13.0, bold, DWRITE_TEXT_ALIGNMENT_LEADING, fg);
        return;
    }

    d.draw_text(
        &t.text,
        q.cut_top(20.0),
        13.0,
        bold,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        fg,
    );
    q.cut_top(2.0);
    let mut meta = q;
    if let Some(proj) = &t.project {
        let label = st
            .life
            .projects
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(proj))
            .map_or_else(|| format!("#{proj}"), |p| p.name.clone());
        let pw = d.measure(&label, 10.5, true).min(140.0) + 12.0;
        let pill = meta.cut_left(pw).center(pw, 16.0);
        d.fill_rr(pill, 8.0, c.accent.alpha(0.16));
        d.draw_text(
            &label,
            pill,
            10.5,
            true,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            c.accent,
        );
        meta.cut_left(6.0);
    }
    if let Some(due) = &t.due {
        let dtxt = short_due(due, today);
        let dw = d.measure(&dtxt, 11.0, true) + 4.0;
        let dcol = match Date::parse(due) {
            Some(dt) if !t.done && dt < today => c.bad,
            Some(dt) if !t.done && dt == today => c.warn,
            _ => c.faint,
        };
        d.draw_text(
            &dtxt,
            meta.cut_left(dw),
            11.0,
            true,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            dcol,
        );
        meta.cut_left(6.0);
    }
    if !t.source.is_empty() && !t.done {
        let bw = d.measure(&t.source, 10.0, true) + 10.0;
        let pill = meta.cut_left(bw).center(bw, 16.0);
        d.fill_rr(pill, 8.0, c.track);
        d.draw_text(
            &t.source,
            pill,
            10.0,
            true,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            c.dim,
        );
    }
}

fn paint_followups(d: &mut Draw, a: &mut RectF) {
    let st = d.st;
    let c = &st.palette;
    let today = st.today();
    let list = st.life.sorted_followups(today);
    if list.is_empty() {
        let r = a.cut_top(160.0);
        d.card(r);
        let mut q = r.inset(16.0, 38.0);
        d.draw_icon(glyph::MAIL, q.cut_top(28.0), 22.0, c.faint);
        q.cut_top(6.0);
        d.draw_text(
            "No follow-ups waiting",
            q.cut_top(22.0),
            13.5,
            true,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            c.dim,
        );
        d.draw_text(
            "Add an email or person to follow up with",
            q.cut_top(18.0),
            12.0,
            false,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            c.faint,
        );
        return;
    }

    let has_done = list.iter().any(|f| f.done);
    let mut head = a.cut_top(SEC_H);
    if has_done {
        let w = d.measure("Clear done", 11.5, true) + 12.0;
        let btn = head.cut_right(w);
        d.spot(btn, 6.0, Action::ClearDoneFollowUps, true);
        d.draw_text(
            "Clear done",
            btn,
            11.5,
            true,
            DWRITE_TEXT_ALIGNMENT_TRAILING,
            c.dim,
        );
    }
    d.draw_text(
        "Follow-ups",
        head.inset(4.0, 0.0),
        12.0,
        true,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.dim,
    );

    let card = a.cut_top(CARD_PAD + list.len() as f32 * FOLLOWUP_ROW);
    d.card(card);
    let mut inner = card.inset(8.0, CARD_PAD * 0.5);
    for f in list {
        paint_followup_row(d, inner.cut_top(FOLLOWUP_ROW), f, today);
    }
}

fn paint_followup_row(d: &mut Draw, mut row: RectF, f: &FollowUp, today: Date) {
    let c = &d.st.palette;
    let del = row.cut_right(26.0).center(24.0, 24.0);
    d.icon_button(
        del,
        glyph::CLOSE,
        11.5,
        c.dim,
        Action::DeleteFollowUp(f.id.clone()),
    );
    if !f.done {
        let snooze = row.cut_right(26.0).center(24.0, 24.0);
        d.icon_button(
            snooze,
            glyph::CLOCK,
            12.5,
            c.dim,
            Action::SnoozeFollowUp(f.id.clone()),
        );
    }
    if let Some(uri) = f.contact_uri() {
        let open = row.cut_right(26.0).center(24.0, 24.0);
        let ch = if uri.starts_with("mailto:") {
            glyph::MAIL
        } else {
            glyph::LINK
        };
        d.icon_button(open, ch, 12.5, c.dim, Action::OpenLink(uri));
    }
    d.spot(row, 10.0, Action::ToggleFollowUp(f.id.clone()), true);

    let mut q = row.inset(6.0, 7.0);
    let chk = q.cut_left(20.0).center(17.0, 17.0);
    let state = f.due_state(today);
    if f.done {
        d.fill_rr(chk, 8.5, c.good);
        d.draw_icon(glyph::CHECK, chk, 10.5, c.on_accent);
    } else {
        let rim = match state {
            DueState::Overdue => c.bad,
            DueState::Today => c.warn,
            _ => c.faint,
        };
        d.stroke_rr(chk, 8.5, 1.6, rim);
    }
    q.cut_left(9.0);

    let mut top = q.cut_top(20.0);
    let badge = match state {
        DueState::Overdue => Some(("Overdue".to_string(), c.bad)),
        DueState::Today => Some(("Due today".to_string(), c.warn)),
        DueState::Upcoming => f.due.as_deref().map(|due| (short_due(due, today), c.dim)),
        DueState::None => None,
    };
    if let Some((btxt, bcol)) = badge {
        let bw = d.measure(&btxt, 10.5, true) + 12.0;
        let pill = top.cut_right(bw).center(bw - 2.0, 17.0);
        d.fill_rr(pill, 8.5, bcol.alpha(0.16));
        d.draw_text(&btxt, pill, 10.5, true, DWRITE_TEXT_ALIGNMENT_CENTER, bcol);
        top.cut_right(4.0);
    }
    d.draw_text(
        &f.who,
        top,
        13.0,
        !f.done,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        if f.done { c.faint } else { c.text },
    );
    let sub = if !f.subject.is_empty() {
        f.subject.as_str()
    } else {
        f.contact.as_str()
    };
    d.draw_text(
        sub,
        q,
        11.5,
        false,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        if f.done { c.faint } else { c.dim },
    );
}

fn paint_settings(d: &mut Draw, a: &mut RectF) {
    let st = d.st;
    let c = &st.palette;

    d.draw_text(
        "Window & Smooth Companion",
        a.cut_top(SEC_H).inset(4.0, 0.0),
        12.0,
        true,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.dim,
    );
    let card1 = a.cut_top(164.0);
    a.cut_top(10.0);
    d.card(card1);
    let mut inner = card1.inset(12.0, 8.0);

    // Layer mode row.
    paint_choice_row(
        d,
        inner.cut_top(48.0),
        "Panel layer",
        "Behind windows on desktop, or on top",
        &[
            (
                "Desktop",
                st.settings.layer == LayerMode::Desktop,
                Action::SetLayer(LayerMode::Desktop),
            ),
            (
                "On top",
                st.settings.layer == LayerMode::AlwaysOnTop,
                Action::SetLayer(LayerMode::AlwaysOnTop),
            ),
        ],
    );
    // Theme row.
    paint_choice_row(
        d,
        inner.cut_top(48.0),
        "Theme",
        if st.palette.synced_from_smooth {
            "Live-synced from Smooth config.toml"
        } else {
            "Standalone appearance"
        },
        &[
            (
                "Smooth",
                st.settings.theme == ThemePref::SyncSmooth,
                Action::SetTheme(ThemePref::SyncSmooth),
            ),
            (
                "Dark",
                st.settings.theme == ThemePref::Dark,
                Action::SetTheme(ThemePref::Dark),
            ),
            (
                "Light",
                st.settings.theme == ThemePref::Light,
                Action::SetTheme(ThemePref::Light),
            ),
        ],
    );
    // Smooth upgrade policy row.
    paint_choice_row(
        d,
        inner.cut_top(48.0),
        "If Smooth upgrades ahead",
        &format!(
            "Tested through Smooth {}.{}.x",
            TESTED_SMOOTH_MAX.0, TESTED_SMOOTH_MAX.1
        ),
        &[
            (
                "Fallback",
                st.settings.compat_policy == CompatPolicy::Fallback,
                Action::SetCompatPolicy(CompatPolicy::Fallback),
            ),
            (
                "Pause",
                st.settings.compat_policy == CompatPolicy::StrictPause,
                Action::SetCompatPolicy(CompatPolicy::StrictPause),
            ),
        ],
    );

    d.draw_text(
        "Reminders & Startup",
        a.cut_top(SEC_H).inset(4.0, 0.0),
        12.0,
        true,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.dim,
    );
    let story_row = if has_instagram(st) { SETTING_ROW } else { 0.0 };
    let card2 = a.cut_top(156.0 + story_row);
    a.cut_top(10.0);
    d.card(card2);
    let mut inner2 = card2.inset(12.0, 8.0);
    paint_toggle_row(
        d,
        inner2.cut_top(SETTING_ROW),
        "Gentle reminders",
        "Water, meds, movement & due follow-ups",
        st.settings.reminders,
        Action::ToggleReminders,
    );
    let wlbl = if st.settings.water_interval_minutes == 0 {
        "Off".into()
    } else {
        format!("{}m", st.settings.water_interval_minutes)
    };
    paint_action_row(
        d,
        inner2.cut_top(SETTING_ROW),
        "Water nudge interval",
        "Click to cycle Off / 60m / 90m / 120m",
        &wlbl,
        Action::CycleWaterInterval,
    );
    paint_toggle_row(
        d,
        inner2.cut_top(SETTING_ROW),
        "Start with Windows",
        "Launch Smooth Life automatically at sign-in",
        st.autostart,
        Action::ToggleAutostart,
    );
    if has_instagram(st) {
        paint_toggle_row(
            d,
            inner2.cut_top(SETTING_ROW),
            "Instagram Story check",
            "Warn in Posts when 24 hours pass without one",
            st.settings.story_check,
            Action::ToggleStoryCheck,
        );
    }

    // Quick utility buttons.
    let btns = a.cut_top(34.0);
    let w3 = (btns.w - 16.0) / 3.0;
    d.pill_button(
        RectF::new(btns.x, btns.y, w3, btns.h),
        "Check updates",
        false,
        Action::CheckUpdates,
    );
    d.pill_button(
        RectF::new(btns.x + w3 + 8.0, btns.y, w3, btns.h),
        "Reset pos",
        false,
        Action::ResetPosition,
    );
    d.pill_button(
        RectF::new(btns.x + (w3 + 8.0) * 2.0, btns.y, w3, btns.h),
        "Open life.json",
        false,
        Action::OpenLifeJson,
    );

    if let Some(status) = &st.update_status {
        a.cut_top(8.0);
        d.draw_text(
            status,
            a.cut_top(20.0),
            11.5,
            false,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            c.accent,
        );
    }
    let _ = glyph::REFRESH;
}

fn paint_choice_row(
    d: &mut Draw,
    mut r: RectF,
    title: &str,
    sub: &str,
    items: &[(&str, bool, Action)],
) {
    let c = &d.st.palette;
    let total_btn_w: f32 = items
        .iter()
        .map(|(l, _, _)| d.measure(l, 11.0, true) + 16.0)
        .sum::<f32>()
        + (items.len().saturating_sub(1) as f32 * 4.0);
    let mut right = r.cut_right(total_btn_w).center(total_btn_w, 26.0);
    for (idx, (lbl, active, act)) in items.iter().enumerate() {
        if idx > 0 {
            right.cut_left(4.0);
        }
        let bw = d.measure(lbl, 11.0, true) + 16.0;
        let br = right.cut_left(bw);
        d.fill_rr(
            br,
            8.0,
            if *active {
                c.accent.alpha(0.22)
            } else {
                c.track
            },
        );
        if *active {
            d.stroke_rr(br.inset(0.5, 0.5), 8.0, 1.0, c.accent.alpha(0.55));
        }
        d.spot(br, 8.0, act.clone(), true);
        d.draw_text(
            lbl,
            br,
            11.0,
            *active,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            if *active { c.accent } else { c.dim },
        );
    }
    r.cut_right(8.0);
    let mut t = r.inset(0.0, 4.0);
    d.draw_text(
        title,
        t.cut_top(20.0),
        13.0,
        true,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.text,
    );
    d.draw_text(sub, t, 11.0, false, DWRITE_TEXT_ALIGNMENT_LEADING, c.faint);
}

fn paint_toggle_row(d: &mut Draw, mut r: RectF, title: &str, sub: &str, on: bool, action: Action) {
    let c = &d.st.palette;
    d.spot(r, 10.0, action, true);
    let pill = r.cut_right(44.0).center(40.0, 22.0);
    d.fill_rr(pill, 11.0, if on { c.accent } else { c.track });
    let knob_x = if on {
        pill.right() - 11.0
    } else {
        pill.x + 11.0
    };
    d.circle(
        knob_x,
        pill.cy(),
        8.0,
        if on { c.on_accent } else { c.text.alpha(0.85) },
    );
    r.cut_right(8.0);
    let mut t = r.inset(0.0, 4.0);
    d.draw_text(
        title,
        t.cut_top(20.0),
        13.0,
        true,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.text,
    );
    d.draw_text(sub, t, 11.0, false, DWRITE_TEXT_ALIGNMENT_LEADING, c.faint);
}

fn paint_action_row(
    d: &mut Draw,
    mut r: RectF,
    title: &str,
    sub: &str,
    pill_text: &str,
    action: Action,
) {
    let c = &d.st.palette;
    let pw = d.measure(pill_text, 11.5, true) + 20.0;
    let btn = r.cut_right(pw).center(pw, 26.0);
    d.fill_rr(btn, 8.0, c.track);
    d.spot(btn, 8.0, action, true);
    d.draw_text(
        pill_text,
        btn,
        11.5,
        true,
        DWRITE_TEXT_ALIGNMENT_CENTER,
        c.text,
    );
    r.cut_right(8.0);
    let mut t = r.inset(0.0, 4.0);
    d.draw_text(
        title,
        t.cut_top(20.0),
        13.0,
        true,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.text,
    );
    d.draw_text(sub, t, 11.0, false, DWRITE_TEXT_ALIGNMENT_LEADING, c.faint);
}
