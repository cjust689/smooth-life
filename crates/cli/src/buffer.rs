//! `smooth-life buffer`: brings the Buffer queue into Smooth Life. The posts come from an agent or a script,
//! so no Buffer password or key is ever needed here.

use crate::clock::to_local;
use crate::{flag_val, has_flag, load, Fail};
use smooth_life_core::date::Date;
use smooth_life_core::life::LifeData;
use smooth_life_core::posts::{ago_label, when_label, PostStatus, SocialPost, SyncInfo};
use smooth_life_core::store;
use std::cell::RefCell;
use std::io::Read;
use std::path::Path;

const SYNC_USAGE: &str = "usage: smooth-life buffer sync (--file <posts.json> | --stdin) [--org <name>] [--org-id <id>] [--thread <t3-thread-id>]";

fn print_json(value: &impl serde::Serialize) -> Result<(), Fail> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    println!("{text}");
    Ok(())
}

/// Counts and the next post, for `status --json` and `buffer status --json`.
pub fn summary(data: &LifeData, now: i64) -> serde_json::Value {
    serde_json::json!({
        "upcoming": data.upcoming_posts().len(),
        "drafts": data.draft_posts().len(),
        "failed": data.failed_posts(),
        "next": data.next_post(now),
        "synced_at": data.buffer.as_ref().map(|b| b.synced_at),
        "no_story_24h": data.story_gaps(now).iter().map(|c| c.handle()).collect::<Vec<_>>(),
    })
}

fn line(p: &SocialPost, now: i64) -> String {
    let when = p.due_ts.map_or("no date".into(), |ts| when_label(ts, now));
    let status = match &p.status {
        PostStatus::Error => " [FAILED]",
        PostStatus::NeedsApproval => " [NEEDS APPROVAL]",
        PostStatus::Draft => " [DRAFT]",
        PostStatus::Sending => " [SENDING]",
        PostStatus::Sent => " [SENT]",
        PostStatus::Scheduled | PostStatus::Other(_) => "",
    };
    format!(
        "{} {} ({}) {when}{status}: {}",
        p.id,
        p.handle(),
        p.service_short(),
        p.error.clone().unwrap_or_else(|| p.headline())
    )
}

fn on_channel(p: &SocialPost, wanted: &str) -> bool {
    let wanted = wanted.trim_start_matches('@');
    [
        p.handle().trim_start_matches('@'),
        &p.channel_id,
        &p.service,
    ]
    .iter()
    .any(|have| have.eq_ignore_ascii_case(wanted))
}

/// PowerShell adds a byte order mark to files and can write them as UTF-16.
fn decode(bytes: &[u8]) -> Result<String, String> {
    let wide = |bytes: &[u8], read: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes.as_chunks().0.iter().map(|b| read(*b)).collect();
        String::from_utf16(&units).map_err(|e| e.to_string())
    };
    match bytes {
        [0xEF, 0xBB, 0xBF, rest @ ..] => decode(rest),
        [0xFF, 0xFE, rest @ ..] => wide(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => wide(rest, u16::from_be_bytes),
        _ => String::from_utf8(bytes.to_vec()).map_err(|e| e.to_string()),
    }
}

fn sync(path: &Path, args: &[String], now: i64) -> Result<(), Fail> {
    let bytes = match flag_val(args, "--file") {
        Some(file) => std::fs::read(&file).map_err(|e| format!("could not read {file}: {e}"))?,
        None if has_flag(args, "--stdin") => {
            let mut all = vec![];
            std::io::stdin()
                .read_to_end(&mut all)
                .map_err(|e| e.to_string())?;
            all
        }
        None => return Err(SYNC_USAGE.into()),
    };
    let file: serde_json::Value = decode(&bytes)
        .and_then(|text| serde_json::from_str(&text).map_err(|e| e.to_string()))
        .map_err(|e| format!("the posts are not valid JSON ({e}); nothing was changed"))?;
    let refused = RefCell::new(None);
    // The input is read only once, so trying again must happen in here and not by running the command again.
    let (data, _) = store::change(path, Date::of(now), None, |data| {
        let info = SyncInfo {
            organization: flag_val(args, "--org"),
            organization_id: flag_val(args, "--org-id"),
            t3_thread_id: flag_val(args, "--thread"),
        };
        data.sync_posts(&file, info, now, to_local)
            .map_err(|e| *refused.borrow_mut() = Some(e))
            .ok()
    })
    .map_err(|e| e.to_string())?;
    if let Some(e) = refused.into_inner() {
        return Err(e.into());
    }
    println!(
        "synced {} posts ({} upcoming, {} drafts, {} failed)",
        data.posts.len(),
        data.upcoming_posts().len(),
        data.draft_posts().len(),
        data.failed_posts()
    );
    Ok(())
}

pub fn run(path: &Path, args: &[String], now: i64) -> Result<(), Fail> {
    match args.first().map(String::as_str).unwrap_or("status") {
        "status" => {
            let data = load(path)?;
            if has_flag(args, "--json") {
                let mut out = summary(&data, now);
                out["organization"] = data
                    .buffer
                    .as_ref()
                    .map_or("", |b| b.organization.as_str())
                    .into();
                out["channels"] = serde_json::json!(data.buffer.as_ref().map(|b| &b.channels));
                return print_json(&out);
            }
            let Some(meta) = &data.buffer else {
                println!("No Buffer posts yet. Bring them in with `smooth-life buffer sync`.");
                return Ok(());
            };
            println!(
                "Buffer{}{}, synced {}",
                if meta.organization.is_empty() {
                    ""
                } else {
                    ": "
                },
                meta.organization,
                ago_label(meta.synced_at, now)
            );
            println!(
                "{} upcoming, {} drafts, {} failed",
                data.upcoming_posts().len(),
                data.draft_posts().len(),
                data.failed_posts()
            );
            if let Some(next) = data.next_post(now) {
                println!("Next: {}", line(next, now));
            }
            for ch in data.story_gaps(now) {
                println!(
                    "No Instagram Story in the last or next 24 hours: {}",
                    ch.handle()
                );
            }
            Ok(())
        }
        "list" => {
            let data = load(path)?;
            let mut posts: Vec<&SocialPost> = if has_flag(args, "--all") {
                data.posts.iter().collect()
            } else if has_flag(args, "--drafts") {
                data.draft_posts()
            } else {
                data.upcoming_posts()
            };
            if has_flag(args, "--errors") {
                posts.retain(|p| p.status == PostStatus::Error);
            }
            if let Some(wanted) = flag_val(args, "--channel") {
                posts.retain(|p| on_channel(p, &wanted));
            }
            if has_flag(args, "--json") {
                return print_json(&posts);
            }
            if posts.is_empty() {
                println!("No posts here.");
            }
            posts.iter().for_each(|p| println!("{}", line(p, now)));
            Ok(())
        }
        "sync" => sync(path, args, now),
        "clear" => {
            store::change(path, Date::of(now), None, |data| {
                let had = data.has_posts();
                data.buffer = None;
                data.posts.clear();
                had.then_some(())
            })
            .map_err(|e| e.to_string())?;
            println!("removed the Buffer posts from Smooth Life; nothing changed in Buffer");
            Ok(())
        }
        other => Err(format!("unknown buffer subcommand '{other}'").into()),
    }
}

#[cfg(test)]
mod tests {
    use super::decode;

    #[test]
    fn reads_the_text_formats_powershell_writes() {
        let text = "{\"a\":\"é\"}";
        let units = |f: fn(u16) -> [u8; 2]| text.encode_utf16().flat_map(f).collect::<Vec<u8>>();
        let cases = [
            text.as_bytes().to_vec(),
            [&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat(),
            [&[0xFF, 0xFE][..], &units(u16::to_le_bytes)].concat(),
            [&[0xFE, 0xFF][..], &units(u16::to_be_bytes)].concat(),
        ];
        for bytes in cases {
            assert_eq!(decode(&bytes).unwrap(), text);
        }
    }
}
