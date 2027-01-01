//! The `Posts` tab: the Buffer queue, drafts and failed posts. Only people who sync Buffer see it.

use super::*;
use smooth_life_core::date::DAY;
use smooth_life_core::posts::{ago_label, when_label, PostStatus, SocialPost};

const FILTER_H: f32 = 32.0;
const NOTICE_H: f32 = 34.0;
const EMPTY_H: f32 = 124.0;
const POST_ROW: f32 = 56.0;
const GAP: f32 = 8.0;

fn rows(st: &WidgetState) -> Vec<&SocialPost> {
    if st.show_drafts {
        st.life.draft_posts()
    } else {
        st.life.upcoming_posts()
    }
}

/// The one thing to know first: its text, the full text for the tooltip, and whether it is urgent.
fn notice(st: &WidgetState) -> Option<(String, String, bool)> {
    let failed = st.life.failed_posts();
    if failed > 0 {
        let text = match failed {
            1 => "1 post failed. Fix it in Buffer.".to_string(),
            n => format!("{n} posts failed. Fix them in Buffer."),
        };
        return Some((text.clone(), text, true));
    }
    if !st.settings.story_check {
        return None;
    }
    let gaps: Vec<String> = st
        .life
        .story_gaps(st.now)
        .iter()
        .map(|c| c.handle())
        .collect();
    let first = gaps.first()?;
    let more = match gaps.len() {
        1 => String::new(),
        n => format!(" +{}", n - 1),
    };
    Some((
        format!("No Story live or planned: {first}{more}"),
        format!(
            "No Instagram Story in the last or next 24 hours: {}",
            gaps.join(", ")
        ),
        false,
    ))
}

pub(super) fn height(st: &WidgetState) -> f32 {
    let list = match rows(st).len() {
        0 => EMPTY_H,
        n => CARD_PAD + n as f32 * POST_ROW,
    };
    let notice = if notice(st).is_some() {
        NOTICE_H + GAP
    } else {
        0.0
    };
    SEC_H + FILTER_H + GAP + notice + list
}

/// The post for the `Up next` card: a failed one, or one that goes out within a day.
pub(super) fn up_next(st: &WidgetState) -> Option<&SocialPost> {
    st.life
        .next_post(st.now)
        .filter(|p| p.status == PostStatus::Error || p.due_ts.is_some_and(|ts| ts <= st.now + DAY))
}

pub(super) fn paint_up_next(d: &mut Draw, mut r: RectF, p: &SocialPost) {
    let st = d.st;
    let c = &st.palette;
    let (label, col) = time_pill(st, p);
    let text = format!("{} · {}", p.handle(), p.headline());
    d.spot_tip(
        r,
        9.0,
        Action::SwitchTab(Tab::Posts),
        true,
        Some(text.clone()),
    );
    r = r.inset(6.0, 0.0);
    d.draw_icon(glyph::SEND, r.cut_left(18.0), 13.0, col);
    r.cut_left(8.0);
    let w = d.measure(&label, 11.0, true) + 8.0;
    d.draw_text(
        &label,
        r.cut_right(w),
        11.0,
        true,
        DWRITE_TEXT_ALIGNMENT_TRAILING,
        col,
    );
    d.draw_text(&text, r, 12.5, false, DWRITE_TEXT_ALIGNMENT_LEADING, c.text);
}

fn time_pill(st: &WidgetState, p: &SocialPost) -> (String, Rgba) {
    let c = &st.palette;
    let when = p.due_ts.map(|ts| when_label(ts, st.now));
    match p.status {
        PostStatus::Error => ("Failed".into(), c.bad),
        PostStatus::NeedsApproval => ("Needs approval".into(), c.warn),
        PostStatus::Sending => ("Sending".into(), c.accent),
        _ => match when {
            Some(when) if p.due_ts.is_some_and(|ts| ts < st.now) => (when, c.dim),
            Some(when) => (when, c.accent),
            None => ("No date".into(), c.dim),
        },
    }
}

pub(super) fn paint(d: &mut Draw, a: &mut RectF) {
    let st = d.st;
    let c = &st.palette;

    // Where the posts come from and how fresh they are.
    let mut head = a.cut_top(SEC_H);
    let calendar = head.cut_right(26.0).center(24.0, 24.0);
    d.icon_button_tip(
        calendar,
        glyph::CALENDAR,
        12.5,
        c.dim,
        Action::OpenLink(st.life.calendar_url().into()),
        Some("Open the Buffer calendar".into()),
    );
    let synced = st.life.buffer.as_ref().map_or(0, |b| b.synced_at);
    if let Some(meta) = &st.life.buffer {
        if let Some(id) = &meta.t3_thread_id {
            let open = head.cut_right(26.0).center(24.0, 24.0);
            d.icon_button_tip(
                open,
                glyph::WINDOW,
                12.5,
                c.dim,
                Action::OpenT3Thread(id.clone()),
                Some("Open the T3 thread that syncs Buffer".into()),
            );
        }
    }
    head = head.inset(4.0, 0.0);
    let name = match st.life.buffer.as_ref().map(|b| b.organization.as_str()) {
        None | Some("") => "Buffer",
        Some(name) => name,
    };
    let fresh = if synced > 0 {
        format!("synced {}", ago_label(synced, st.now))
    } else {
        "not synced yet".into()
    };
    let fresh_w = d.measure(&fresh, 11.5, false) + 4.0;
    let name_w = (d.measure(name, 12.0, true) + 8.0).min((head.w - fresh_w).max(0.0));
    d.draw_text(
        name,
        head.cut_left(name_w),
        12.0,
        true,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.dim,
    );
    d.draw_text(
        &fresh,
        head,
        11.5,
        false,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        if st.now - synced > DAY {
            c.warn
        } else {
            c.faint
        },
    );

    // Upcoming or drafts.
    let filter = a.cut_top(FILTER_H);
    a.cut_top(GAP);
    let half = (filter.w - GAP) * 0.5;
    let sides = [
        ("Upcoming", st.life.upcoming_posts().len(), false),
        ("Drafts", st.life.draft_posts().len(), true),
    ];
    for (i, (label, count, drafts)) in sides.into_iter().enumerate() {
        let r = RectF::new(filter.x + i as f32 * (half + GAP), filter.y, half, filter.h);
        let active = st.show_drafts == drafts;
        d.fill_rr(
            r,
            9.0,
            if active {
                c.accent.alpha(0.20)
            } else {
                c.track
            },
        );
        if active {
            d.stroke_rr(r.inset(0.5, 0.5), 9.0, 1.0, c.accent.alpha(0.50));
        }
        d.spot(r, 9.0, Action::ShowDrafts(drafts), !active);
        d.draw_text(
            &format!("{label}  {count}"),
            r,
            12.0,
            active,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            if active { c.accent } else { c.dim },
        );
    }

    if let Some((text, tip, urgent)) = notice(st) {
        let r = a.cut_top(NOTICE_H);
        a.cut_top(GAP);
        let col = if urgent { c.bad } else { c.warn };
        d.fill_rr(r, 10.0, col.alpha(0.14));
        d.stroke_rr(r.inset(0.5, 0.5), 10.0, 1.0, col.alpha(0.40));
        d.spot_tip(
            r,
            10.0,
            Action::OpenLink(st.life.calendar_url().into()),
            true,
            Some(tip),
        );
        d.draw_text(
            &text,
            r.inset(10.0, 0.0),
            12.0,
            true,
            DWRITE_TEXT_ALIGNMENT_LEADING,
            c.text,
        );
    }

    let list = rows(st);
    if list.is_empty() {
        let card = a.cut_top(EMPTY_H);
        d.card(card);
        let mut q = card.inset(16.0, 22.0);
        d.draw_icon(glyph::SEND, q.cut_top(28.0), 20.0, c.faint);
        q.cut_top(6.0);
        d.draw_text(
            if st.show_drafts {
                "No drafts"
            } else {
                "Nothing scheduled"
            },
            q.cut_top(22.0),
            13.5,
            true,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            c.dim,
        );
        d.draw_text(
            "New posts appear after the next Buffer sync",
            q.cut_top(18.0),
            12.0,
            false,
            DWRITE_TEXT_ALIGNMENT_CENTER,
            c.faint,
        );
        return;
    }
    let card = a.cut_top(CARD_PAD + list.len() as f32 * POST_ROW);
    d.card(card);
    let mut inner = card.inset(8.0, CARD_PAD * 0.5);
    for p in list {
        let row = inner.cut_top(POST_ROW);
        // Long queues are common: draw only what can be seen.
        if d.clip_rect
            .is_none_or(|clip| row.bottom() > clip.y && row.y < clip.bottom())
        {
            paint_row(d, row, p);
        }
    }
}

fn paint_row(d: &mut Draw, row: RectF, p: &SocialPost) {
    let st = d.st;
    let c = &st.palette;
    let (line, line_col) = match &p.error {
        Some(e) if p.status == PostStatus::Error => (e.clone(), c.bad),
        _ => (p.headline(), c.text),
    };
    let tip = if line_col == c.bad {
        format!("{} · {line}", p.headline())
    } else {
        line.clone()
    };
    d.spot_tip(row, 10.0, Action::OpenLink(p.web_url()), true, Some(tip));

    let mut q = row.inset(6.0, 7.0);
    d.draw_icon(glyph::WINDOW, q.cut_right(22.0), 11.5, c.faint);
    let badge = q.cut_left(32.0).center(30.0, 22.0);
    d.fill_rr(badge, 7.0, c.accent.alpha(0.16));
    d.draw_text(
        p.service_short(),
        badge,
        10.5,
        true,
        DWRITE_TEXT_ALIGNMENT_CENTER,
        c.accent,
    );
    q.cut_left(9.0);

    let mut top = q.cut_top(20.0);
    let (when, when_col) = time_pill(st, p);
    let w = d.measure(&when, 10.5, true) + 14.0;
    let pill = top.cut_right(w).center(w - 2.0, 17.0);
    d.fill_rr(pill, 8.5, when_col.alpha(0.16));
    d.draw_text(
        &when,
        pill,
        10.5,
        true,
        DWRITE_TEXT_ALIGNMENT_CENTER,
        when_col,
    );
    top.cut_right(6.0);

    let handle = p.handle();
    let handle_w = (d.measure(&handle, 12.5, true) + 6.0).min(top.w);
    d.draw_text(
        &handle,
        top.cut_left(handle_w),
        12.5,
        true,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.text,
    );
    let kind = match p.post_type.to_ascii_lowercase().as_str() {
        "story" => "Story",
        "reel" => "Reel",
        "carousel" => "Carousel",
        "thread" => "Thread",
        _ => "",
    };
    // A reel is always one video, so saying that again only takes up room.
    let media = if kind == "Reel" {
        String::new()
    } else {
        p.media_label()
    };
    let about = [kind, media.as_str()]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ");
    d.draw_text(
        &about,
        top,
        11.0,
        false,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        c.faint,
    );
    d.draw_text(
        &line,
        q,
        12.0,
        false,
        DWRITE_TEXT_ALIGNMENT_LEADING,
        if line_col == c.bad { c.bad } else { c.dim },
    );
}
