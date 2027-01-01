//! Social posts synced from Buffer: the queue, drafts and failed posts shown in the optional `Posts` tab.
//! Smooth Life does not talk to Buffer itself. An agent or script passes the data to `smooth-life buffer sync`.

use crate::date::{Date, DAY};
use crate::life::{classify_link, LifeData, LinkKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

const CALENDAR_URL: &str = "https://publish.buffer.com/calendar";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostStatus {
    #[default]
    Scheduled,
    Draft,
    NeedsApproval,
    Sending,
    Sent,
    Error,
    /// A status this version does not know. Kept, but not shown.
    #[serde(untagged)]
    Other(String),
}

impl PostStatus {
    fn parse(raw: Option<&str>) -> Self {
        let Some(raw) = raw else {
            return Self::Scheduled;
        };
        match raw.to_ascii_lowercase().as_str() {
            "scheduled" | "queued" | "buffer" => Self::Scheduled,
            "draft" => Self::Draft,
            "needs_approval" | "needsapproval" | "approval" => Self::NeedsApproval,
            "sending" => Self::Sending,
            "sent" | "published" => Self::Sent,
            "error" | "failed" => Self::Error,
            _ => Self::Other(raw.to_string()),
        }
    }

    /// Order in the lists: what needs attention comes first.
    fn rank(&self) -> u8 {
        match self {
            Self::Error | Self::NeedsApproval => 0,
            Self::Sending => 1,
            _ => 2,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BufferChannel {
    pub id: String,
    pub name: String,
    pub service: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub avatar: String,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl BufferChannel {
    pub fn handle(&self) -> String {
        at_handle(&self.name)
    }

    fn parse(v: &Value) -> Option<Self> {
        let channel = Self {
            id: text(v, &["id", "channelId", "channel_id"]),
            name: text(v, &["name", "displayName", "display_name", "handle"]),
            service: text(v, &["service", "channelService", "platform"]),
            avatar: text(v, &["avatar", "avatarUrl"]),
            extra: BTreeMap::new(),
        };
        (!channel.id.is_empty() || !channel.name.is_empty()).then_some(channel)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BufferSyncMeta {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub organization: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub organization_id: String,
    pub synced_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub t3_thread_id: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub calendar_url: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<BufferChannel>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SocialPost {
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub channel_id: String,
    pub channel: String,
    pub service: String,
    pub status: PostStatus,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub post_type: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub text: String,
    /// The time as Buffer gives it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_at: Option<String>,
    /// The same time in local seconds, like every other time in `life.json`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due_ts: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    pub media_count: u16,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub media_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub media_urls: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buffer_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(flatten)]
    pub extra: BTreeMap<String, Value>,
}

impl SocialPost {
    pub fn is_upcoming(&self) -> bool {
        matches!(
            self.status,
            PostStatus::Scheduled | PostStatus::Sending | PostStatus::Error
        )
    }

    pub fn is_draft(&self) -> bool {
        matches!(self.status, PostStatus::Draft | PostStatus::NeedsApproval)
    }

    pub fn is_story(&self) -> bool {
        self.post_type.eq_ignore_ascii_case("story")
    }

    pub fn handle(&self) -> String {
        let handle = at_handle(&self.channel);
        if handle.is_empty() {
            self.service_short().into()
        } else {
            handle
        }
    }

    pub fn service_short(&self) -> &'static str {
        match self.service.to_ascii_lowercase().as_str() {
            "instagram" => "IG",
            "twitter" | "x" => "X",
            "youtube" => "YT",
            "tiktok" => "TT",
            "linkedin" => "LI",
            "facebook" => "FB",
            "threads" => "TH",
            "bluesky" => "BS",
            "pinterest" => "PIN",
            "mastodon" => "MA",
            _ => "POST",
        }
    }

    /// First line of the caption with something in it.
    pub fn headline(&self) -> String {
        self.text
            .lines()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .find(|l| !l.is_empty())
            .unwrap_or_else(|| "(No caption)".into())
    }

    /// `video`, `6 images`, or nothing for a post without media.
    pub fn media_label(&self) -> String {
        let kind = match self.media_type.to_ascii_lowercase().as_str() {
            "video" => "video",
            "image" | "carousel" => "image",
            _ => "file",
        };
        match self.media_count {
            0 => String::new(),
            1 => kind.into(),
            n => format!("{n} {kind}s"),
        }
    }

    /// Where the post opens in Buffer. Only web addresses are followed.
    pub fn web_url(&self) -> String {
        if let Some((url, LinkKind::Web)) = self.buffer_url.as_deref().and_then(classify_link) {
            return url.into();
        }
        if self.channel_id.is_empty() {
            return CALENDAR_URL.into();
        }
        let tab = if self.is_draft() { "drafts" } else { "queue" };
        format!(
            "https://publish.buffer.com/channels/{}/tab/{tab}",
            self.channel_id
        )
    }

    fn parse(
        v: &Value,
        channels: &HashMap<&str, &BufferChannel>,
        to_local: &impl Fn(i64) -> i64,
    ) -> Option<Self> {
        let v = v.get("node").unwrap_or(v);
        let id = text(v, &["id", "postId", "post_id"]);
        if id.is_empty() {
            return None;
        }
        let channel_id = text(v, &["channel_id", "channelId"]);
        let known = channels.get(channel_id.as_str());
        let or_known = |own: String, of: fn(&BufferChannel) -> String| {
            if own.is_empty() {
                known.map(|c| of(c)).unwrap_or_default()
            } else {
                own
            }
        };
        let due_at = some_text(v, &["due_at", "dueAt", "sent_at", "sentAt"]);
        let mut post = Self {
            channel: at_handle(&or_known(
                text(v, &["channel", "channelName", "handle"]),
                |c| c.name.clone(),
            )),
            service: or_known(text(v, &["service", "channelService"]), |c| {
                c.service.clone()
            }),
            status: PostStatus::parse(some_text(v, &["status"]).as_deref()),
            post_type: some_text(v, &["post_type", "postType"])
                .or_else(|| some_text(v.get("metadata")?, &["type"]))
                .unwrap_or_default(),
            text: text(v, &["text"]),
            due_ts: v
                .get("due_ts")
                .and_then(Value::as_i64)
                .or_else(|| due_at.as_deref().and_then(parse_iso_utc).map(to_local)),
            tags: list(v, "tags")
                .filter_map(|t| own_text(t).or_else(|| some_text(t, &["name", "label"])))
                .collect(),
            media_type: text(v, &["media_type", "mediaType"]),
            thumbnail_url: some_text(v, &["thumbnail_url", "thumbnailUrl", "thumbnail"]),
            media_urls: list(v, "media_urls").filter_map(own_text).collect(),
            buffer_url: some_text(v, &["buffer_url", "bufferUrl"]),
            error: v.get("error").and_then(|e| {
                own_text(e).or_else(|| some_text(e, &["message", "rawMessage", "description"]))
            }),
            id,
            channel_id,
            due_at,
            media_count: 0,
            extra: BTreeMap::new(),
        };
        for asset in list(v, "assets") {
            if post.media_type.is_empty() {
                let mime = text(asset, &["mimeType"]);
                post.media_type = some_text(asset, &["type"])
                    .or_else(|| mime.split_once('/').map(|(kind, _)| kind.to_string()))
                    .unwrap_or_default()
                    .to_ascii_lowercase();
            }
            if post.thumbnail_url.is_none() {
                post.thumbnail_url = some_text(asset, &["thumbnail", "thumbnailUrl", "source"]);
            }
            if let Some(url) = some_text(asset, &["source", "url", "thumbnail"]) {
                if !post.media_urls.contains(&url) {
                    post.media_urls.push(url);
                }
            }
        }
        let count = v
            .get("media_count")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .unwrap_or_else(|| list(v, "assets").count().max(post.media_urls.len()) as u64);
        post.media_count = count.min(u16::MAX.into()) as u16;
        Some(post)
    }
}

fn at_handle(name: &str) -> String {
    let name = name.trim();
    if name.is_empty() || name.starts_with('@') {
        name.into()
    } else {
        format!("@{name}")
    }
}

fn own_text(v: &Value) -> Option<String> {
    let s = v.as_str()?.trim();
    (!s.is_empty()).then(|| s.to_string())
}

fn some_text(v: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|k| own_text(v.get(*k)?))
}

fn text(v: &Value, keys: &[&str]) -> String {
    some_text(v, keys).unwrap_or_default()
}

fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v.get(key).and_then(Value::as_array).into_iter().flatten()
}

/// Finds every list of posts in a sync file. Returns whether there was one at all, so that a file without
/// any is not mistaken for an empty queue.
fn collect<'a>(root: &'a Value, out: &mut Vec<&'a Value>) -> bool {
    if let Some(all) = root.as_array() {
        out.extend(all);
        return true;
    }
    let mut found = false;
    for key in ["posts", "edges", "items"] {
        match root.get(key) {
            Some(Value::Array(all)) => {
                out.extend(all);
                found = true;
            }
            Some(inner @ Value::Object(_)) => found |= collect(inner, out),
            _ => {}
        }
    }
    for key in [
        "scheduled",
        "drafts",
        "upcoming",
        "errors",
        "sent",
        "recent_sent",
    ] {
        if let Some(inner) = root.get(key) {
            found |= collect(inner, out);
        }
    }
    found
}

/// What the caller knows about a sync besides the file itself.
#[derive(Default)]
pub struct SyncInfo {
    pub organization: Option<String>,
    pub organization_id: Option<String>,
    pub t3_thread_id: Option<String>,
}

fn by_time(a: &SocialPost, b: &SocialPost) -> Ordering {
    a.status
        .rank()
        .cmp(&b.status.rank())
        .then_with(|| match (a.due_ts, b.due_ts) {
            (Some(x), Some(y)) => x.cmp(&y),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => a.due_at.cmp(&b.due_at),
        })
        .then_with(|| a.id.cmp(&b.id))
}

impl LifeData {
    /// Whether this person uses Buffer with Smooth Life.
    pub fn has_posts(&self) -> bool {
        self.buffer.is_some() || !self.posts.is_empty()
    }

    fn posts_where(&self, keep: impl Fn(&SocialPost) -> bool) -> Vec<&SocialPost> {
        let mut out: Vec<_> = self.posts.iter().filter(|p| keep(p)).collect();
        out.sort_by(|a, b| by_time(a, b));
        out
    }

    /// Scheduled, sending and failed posts. Failed ones come first.
    pub fn upcoming_posts(&self) -> Vec<&SocialPost> {
        self.posts_where(SocialPost::is_upcoming)
    }

    /// Drafts. The ones waiting for approval come first.
    pub fn draft_posts(&self) -> Vec<&SocialPost> {
        self.posts_where(SocialPost::is_draft)
    }

    pub fn failed_posts(&self) -> usize {
        self.posts
            .iter()
            .filter(|p| p.status == PostStatus::Error)
            .count()
    }

    /// The post to show first: a failed one, or the next one due.
    pub fn next_post(&self, now: i64) -> Option<&SocialPost> {
        self.upcoming_posts()
            .into_iter()
            .find(|p| p.status == PostStatus::Error || p.due_ts.is_some_and(|ts| ts >= now - 600))
    }

    /// Instagram channels without a Story in the last 24 hours and without one planned for the next 24.
    /// Buffer's list of posts does not say which ones are Stories, so a post of an unknown type counts as one:
    /// better no warning than a wrong one.
    pub fn story_gaps(&self, now: i64) -> Vec<&BufferChannel> {
        let covers = |p: &SocialPost, ch: &BufferChannel| {
            let same = if p.channel_id.is_empty() {
                p.handle().eq_ignore_ascii_case(&ch.handle())
            } else {
                p.channel_id == ch.id
            };
            let when = match p.status {
                PostStatus::Sent => now - DAY..=now + 300,
                // A planned time that has passed means it most likely went out after the last sync.
                _ if p.is_upcoming() && p.status != PostStatus::Error => now - DAY..=now + DAY,
                _ => return false,
            };
            same && (p.is_story() || p.post_type.is_empty())
                && p.due_ts.is_some_and(|ts| when.contains(&ts))
        };
        self.buffer
            .iter()
            .flat_map(|b| &b.channels)
            .filter(|ch| ch.service.eq_ignore_ascii_case("instagram"))
            .filter(|ch| !self.posts.iter().any(|p| covers(p, ch)))
            .collect()
    }

    pub fn calendar_url(&self) -> &str {
        match self
            .buffer
            .as_ref()
            .and_then(|b| classify_link(&b.calendar_url))
        {
            Some((url, LinkKind::Web)) => url,
            _ => CALENDAR_URL,
        }
    }

    /// Replaces the posts with the ones in a sync file: plain JSON or the answers of Buffer's own tools.
    /// `to_local` turns a UTC time into local seconds.
    pub fn sync_posts(
        &mut self,
        file: &Value,
        info: SyncInfo,
        now: i64,
        to_local: impl Fn(i64) -> i64,
    ) -> Result<(), String> {
        let mut raw = vec![];
        if !collect(file, &mut raw) {
            return Err("no list of posts found; the saved posts were not changed".into());
        }
        let mut meta = self.buffer.clone().unwrap_or_default();
        let channels: Vec<_> = list(file, "channels")
            .filter_map(BufferChannel::parse)
            .collect();
        if !channels.is_empty() {
            meta.channels = channels;
        }
        let known: HashMap<&str, &BufferChannel> =
            meta.channels.iter().map(|c| (c.id.as_str(), c)).collect();
        let mut posts: Vec<SocialPost> = vec![];
        let mut seen: HashMap<String, usize> = HashMap::new();
        for mut post in raw
            .iter()
            .filter_map(|v| SocialPost::parse(v, &known, &to_local))
        {
            if post.post_type.is_empty() {
                // Found out in an earlier sync, and missing from Buffer's list.
                if let Some(before) = self.posts.iter().find(|p| p.id == post.id) {
                    post.post_type = before.post_type.clone();
                }
            }
            match seen.get(&post.id) {
                Some(&at) => posts[at] = post,
                None => {
                    seen.insert(post.id.clone(), posts.len());
                    posts.push(post);
                }
            }
        }
        if posts.is_empty() && !raw.is_empty() {
            return Err("none of the posts has an id; the saved posts were not changed".into());
        }
        let set = |slot: &mut String, given: Option<String>, keys: &[&str]| {
            if let Some(v) = given.or_else(|| some_text(file, keys)) {
                *slot = v;
            }
        };
        set(
            &mut meta.organization,
            info.organization,
            &["organization", "org", "organizationName"],
        );
        set(
            &mut meta.organization_id,
            info.organization_id,
            &["organization_id", "organizationId"],
        );
        set(
            &mut meta.calendar_url,
            None,
            &["calendar_url", "calendarUrl"],
        );
        if let Some(id) = info
            .t3_thread_id
            .or_else(|| some_text(file, &["t3_thread_id", "t3ThreadId"]))
        {
            meta.t3_thread_id = Some(id);
        }
        meta.synced_at = now;
        self.posts = posts;
        self.buffer = Some(meta);
        Ok(())
    }
}

/// A time for a list: `Today 6:00 PM`, `Fri 9:30 AM` or `Jan 14, 9:30 AM`.
pub fn when_label(ts: i64, now: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let day = Date::of(ts);
    let mins = ts.rem_euclid(DAY) / 60;
    let hour = mins / 60;
    let time = format!(
        "{}:{:02} {}",
        (hour + 11) % 12 + 1,
        mins % 60,
        if hour < 12 { "AM" } else { "PM" }
    );
    match day.days() - Date::of(now).days() {
        0 => format!("Today {time}"),
        1 => format!("Tomorrow {time}"),
        -1 => format!("Yesterday {time}"),
        2..=6 => format!("{} {time}", day.weekday_short()),
        _ => format!("{} {}, {time}", MONTHS[usize::from(day.m) - 1], day.d),
    }
}

/// How long ago something was: `just now`, `5m ago`, `3h ago` or `2d ago`.
pub fn ago_label(then: i64, now: i64) -> String {
    match (now - then).max(0) / 60 {
        0 => "just now".into(),
        m @ 1..=59 => format!("{m}m ago"),
        m @ 60..=2879 => format!("{}h ago", m / 60),
        m => format!("{}d ago", m / 1440),
    }
}

/// Seconds since 1970 for a time such as `2027-01-01T18:30:00.000Z` or `2027-01-01T13:30:00-05:00`.
pub fn parse_iso_utc(raw: &str) -> Option<i64> {
    let s = raw.trim();
    let date = Date::parse(s.get(..10)?)?;
    if !matches!(s.as_bytes().get(10)?, b'T' | b't' | b' ') {
        return None;
    }
    let part = |range: std::ops::Range<usize>, max: i64| {
        let n: i64 = s.get(range)?.parse().ok()?;
        (0..max).contains(&n).then_some(n)
    };
    let secs = part(11..13, 24)? * 3600 + part(14..16, 60)? * 60 + part(17..19, 60)?;
    let zone = s
        .get(19..)?
        .trim_start_matches(|c: char| c == '.' || c.is_ascii_digit());
    let offset = match zone.as_bytes().first() {
        None | Some(b'Z' | b'z') => 0,
        Some(sign @ (b'+' | b'-')) => {
            let digits: String = zone.chars().filter(char::is_ascii_digit).collect();
            let hours: i64 = digits.get(..2)?.parse().ok()?;
            let mins: i64 = digits.get(2..4).unwrap_or("0").parse().ok()?;
            (hours * 3600 + mins * 60) * if *sign == b'-' { -1 } else { 1 }
        }
        Some(_) => return None,
    };
    Some(date.days() * DAY + secs - offset)
}

/// Adds made-up posts for screenshots.
pub fn demo_posts(life: &mut LifeData, now: i64, failed: bool) {
    const HOUR: i64 = 3600;
    let channel = |id: &str, service: &str| BufferChannel {
        id: id.into(),
        name: "example.studio".into(),
        service: service.into(),
        ..Default::default()
    };
    let post = |id: usize, on: &str, kind: &str, status, hours: Option<i64>, media, text: &str| {
        let (media_type, media_count) = media;
        SocialPost {
            id: format!("demo-{id}"),
            channel_id: on.into(),
            channel: "@example.studio".into(),
            service: if on == "c1" { "instagram" } else { "twitter" }.into(),
            post_type: kind.into(),
            due_ts: hours.map(|h| Date::of(now).at(18 * 60) + h * HOUR),
            media_type: String::from(media_type),
            media_count,
            status,
            text: text.into(),
            ..Default::default()
        }
    };
    use PostStatus::{Draft, Error, NeedsApproval, Scheduled};
    life.posts = vec![
        post(
            1,
            "c1",
            "reel",
            Scheduled,
            Some(0),
            ("video", 1),
            "Behind the scenes of the spring shoot",
        ),
        post(
            2,
            "c2",
            "post",
            Scheduled,
            Some(15),
            ("image", 1),
            "New guide: five ways to light a small room",
        ),
        post(
            3,
            "c1",
            "carousel",
            Scheduled,
            Some(40),
            ("image", 6),
            "Before and after: a garden studio in six steps",
        ),
        post(
            4,
            "c2",
            "post",
            Scheduled,
            Some(24 * 9),
            ("", 0),
            "Which color palette should we try next?",
        ),
        post(
            5,
            "c1",
            "post",
            NeedsApproval,
            Some(64),
            ("image", 2),
            "Meet the team behind the new workshop",
        ),
        post(
            6,
            "c2",
            "post",
            Draft,
            None,
            ("", 0),
            "Notes on planning a launch week",
        ),
    ];
    if failed {
        life.posts[1].status = Error;
        life.posts[1].error = Some("The channel needs to be connected again".into());
    }
    life.buffer = Some(BufferSyncMeta {
        organization: "Example Studio".into(),
        synced_at: now - 12 * 60,
        t3_thread_id: Some("t3-demo-2".into()),
        channels: vec![channel("c1", "instagram"), channel("c2", "twitter")],
        ..Default::default()
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const HOUR: i64 = 3600;

    fn now() -> i64 {
        Date::new(2027, 1, 1).at(12 * 60)
    }

    fn synced(file: Value) -> LifeData {
        let mut life = LifeData::default();
        life.sync_posts(&file, SyncInfo::default(), now(), |utc| utc - 5 * HOUR)
            .unwrap();
        life
    }

    #[test]
    fn reads_times_with_and_without_a_zone() {
        let noon = Date::new(2027, 1, 1).at(12 * 60);
        for s in [
            "2027-01-01T12:00:00Z",
            "2027-01-01T12:00:00.123Z",
            "2027-01-01 12:00:00",
            "2027-01-01T07:00:00-05:00",
            "2027-01-01T17:30:00+0530",
            "2027-01-01T13:00:00.5+01",
        ] {
            assert_eq!(parse_iso_utc(s), Some(noon), "{s}");
        }
        for s in [
            "",
            "2027-01-01",
            "2027-13-01T00:00:00Z",
            "2027-01-01T25:00:00Z",
            "é027-01-01T00:00:00Z",
            "2027-01-01T12:00:00 PM",
        ] {
            assert_eq!(parse_iso_utc(s), None, "{s}");
        }
    }

    #[test]
    fn reads_answers_of_the_buffer_tools() {
        let life = synced(json!({
            "organization": "Studio",
            "channels": [{"id": "c1", "name": "studio", "service": "instagram"}],
            "scheduled": {"posts": {"edges": [
                {"node": {"id": "late", "channelId": "c1", "status": "scheduled", "text": "\n  Late   one\nmore", "dueAt": "2027-01-02T17:00:00Z",
                    "assets": [{"mimeType": "video/mp4", "source": "https://x/a.mp4", "thumbnail": "https://x/a.jpg"}]}},
                {"node": {"id": "soon", "channelId": "c1", "status": "scheduled", "metadata": {"type": "story"}, "dueAt": "2027-01-01T18:00:00Z"}},
                {"node": {"id": "bad", "channelId": "c1", "status": "error", "error": {"message": "Token expired"}}}]}},
            "drafts": [{"id": "d1", "channelId": "c1", "status": "draft"}, {"id": "d2", "status": "needs_approval", "channel": "@other"}],
        }));
        let ids = |l: Vec<&SocialPost>| l.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(life.upcoming_posts()), ["bad", "soon", "late"]);
        assert_eq!(ids(life.draft_posts()), ["d2", "d1"]);
        assert_eq!(
            life.next_post(now()).unwrap().error.as_deref(),
            Some("Token expired")
        );
        let late = life.posts.iter().find(|p| p.id == "late").unwrap();
        assert_eq!(
            (
                late.handle().as_str(),
                late.service_short(),
                late.media_label().as_str()
            ),
            ("@studio", "IG", "video")
        );
        assert_eq!(late.headline(), "Late one");
        assert_eq!(late.due_ts, Some(now() + DAY));
        assert_eq!(
            late.web_url(),
            "https://publish.buffer.com/channels/c1/tab/queue"
        );
        assert_eq!(
            life.draft_posts()[1].web_url(),
            "https://publish.buffer.com/channels/c1/tab/drafts"
        );
    }

    #[test]
    fn keeps_a_post_type_that_the_buffer_list_leaves_out() {
        let mut life = synced(
            json!({"posts": [{"id": "a", "status": "scheduled", "metadata": {"__typename": "InstagramPostMetadata", "type": "story"}}]}),
        );
        let list = json!({"posts": {"edges": [
            {"cursor": "x", "node": {"id": "a", "status": "scheduled", "channelService": "instagram", "error": null, "sentAt": null}},
            {"cursor": "y", "node": {"id": "b", "status": "scheduled", "channelService": "instagram"}}],
            "pageInfo": {"hasNextPage": false}}});
        life.sync_posts(&list, SyncInfo::default(), now(), |t| t)
            .unwrap();
        let types: Vec<_> = life.posts.iter().map(|p| p.post_type.as_str()).collect();
        assert_eq!(types, ["story", ""]);
        assert_eq!(
            (life.posts[0].service.as_str(), &life.posts[0].error),
            ("instagram", &None)
        );
    }

    #[test]
    fn shows_short_times() {
        let at = |days: i64, mins: i64| when_label(Date::new(2027, 1, 1).add(days).at(mins), now());
        assert_eq!(at(0, 0), "Today 12:00 AM");
        assert_eq!(at(1, 12 * 60 + 5), "Tomorrow 12:05 PM");
        assert_eq!(at(-1, 23 * 60 + 59), "Yesterday 11:59 PM");
        assert_eq!(at(2, 9 * 60), "Sun 9:00 AM");
        assert_eq!(at(13, 13 * 60), "Jan 14, 1:00 PM");
        let ago = |s: i64| ago_label(now() - s, now());
        assert_eq!(
            [ago(-5), ago(90), ago(47 * HOUR), ago(3 * DAY)],
            ["just now", "1m ago", "47h ago", "3d ago"]
        );
    }

    #[test]
    fn a_wrong_file_does_not_empty_the_queue() {
        let mut life = synced(
            json!({"organization": "Studio", "posts": [{"id": "a", "status": "scheduled"}]}),
        );
        for wrong in [
            json!({}),
            json!({"error": "not signed in"}),
            json!("x"),
            json!({"posts": [{"text": "no id"}]}),
        ] {
            let before = life.clone();
            assert!(
                life.sync_posts(&wrong, SyncInfo::default(), now(), |t| t)
                    .is_err(),
                "{wrong}"
            );
            assert_eq!(life, before);
        }
        life.sync_posts(&json!({"posts": []}), SyncInfo::default(), now(), |t| t)
            .unwrap();
        assert!(life.posts.is_empty());
        assert_eq!(life.buffer.unwrap().organization, "Studio");
    }

    #[test]
    fn finds_channels_without_a_story() {
        let mut life = synced(json!({
            "channels": [{"id": "a", "name": "a", "service": "instagram"}, {"id": "b", "name": "b", "service": "instagram"}, {"id": "x", "name": "x", "service": "twitter"}],
            "posts": [{"id": "1", "channel_id": "a", "status": "sent", "post_type": "story", "due_ts": now() - 20 * HOUR},
                      {"id": "2", "channel_id": "b", "status": "sent", "post_type": "story", "due_ts": now() - 30 * HOUR},
                      {"id": "3", "channel_id": "b", "status": "scheduled", "post_type": "post", "due_ts": now() + HOUR}],
        }));
        let gaps = |l: &LifeData| {
            l.story_gaps(now())
                .iter()
                .map(|c| c.handle())
                .collect::<Vec<_>>()
        };
        assert_eq!(gaps(&life), ["@b"]);
        life.posts[2].post_type.clear();
        assert!(
            gaps(&life).is_empty(),
            "the type is not known, so it could be a Story"
        );
        life.posts[2].post_type = "post".into();
        life.posts[1].status = PostStatus::Scheduled;
        life.posts[1].due_ts = Some(now() + 2 * HOUR);
        assert!(gaps(&life).is_empty());
    }

    #[test]
    fn keeps_what_it_does_not_know_and_opens_only_web_links() {
        let raw = json!({"version": 1, "posts": [{"id": "1", "channel": "@a", "service": "x", "status": "paused_by_buffer", "media_count": 0, "likes": 5}],
            "buffer": {"synced_at": 1, "preview_path": "C:/x.html", "channels": [{"id": "c", "name": "n", "service": "x", "color": "red"}]}});
        let life: LifeData = serde_json::from_value(raw.clone()).unwrap();
        let back = serde_json::to_value(&life).unwrap();
        assert_eq!(
            (&back["posts"], &back["buffer"]),
            (&raw["posts"], &raw["buffer"])
        );
        assert!(life.upcoming_posts().is_empty() && life.draft_posts().is_empty());
        let mut post = life.posts[0].clone();
        for bad in ["C:/Windows/notepad.exe", "file:///C:/x.exe", "vscode://x"] {
            post.buffer_url = Some(bad.into());
            assert_eq!(post.web_url(), CALENDAR_URL);
        }
    }
}
