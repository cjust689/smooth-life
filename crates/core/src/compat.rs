//! Companion widget settings and Smooth compatibility guard.
//! Detects Smooth's installed version and safely falls back (or pauses, if the user opts into strict pause)
//! whenever Smooth upgrades past the tested version range.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Highest Smooth `(major, minor)` version series this release of Smooth Life has been verified against.
pub const TESTED_SMOOTH_MAX: (u32, u32) = (0, 7);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CompatPolicy {
    /// Keep running smoothly with fallback theme and show a subtle update notice when Smooth moves ahead.
    #[default]
    Fallback,
    /// Pause the widget cleanly until Smooth Life ships an update verified for the newer Smooth release.
    StrictPause,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LayerMode {
    /// Rest on the desktop behind normal application windows (survives Win+D).
    #[default]
    Desktop,
    /// Float above normal windows.
    AlwaysOnTop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemePref {
    #[default]
    SyncSmooth,
    System,
    Dark,
    Light,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetSettings {
    pub layer: LayerMode,
    pub theme: ThemePref,
    pub compat_policy: CompatPolicy,
    /// Saved top-left virtual-screen coordinates in physical pixels (or `None` to dock top-right of primary monitor).
    pub pos_x: Option<i32>,
    pub pos_y: Option<i32>,
    pub reminders: bool,
    pub water_interval_minutes: u32,
    pub meds_hour: u8,
    pub move_hour: u8,
    pub wake_hour: u8,
    pub sleep_hour: u8,
    pub auto_check_updates: bool,
    /// Warn in `Posts` when an Instagram channel has no Story in the last or next 24 hours.
    pub story_check: bool,
    /// Dismissed banner notice for a specific detected Smooth version string (e.g. `"0.8.0"`).
    pub dismissed_smooth_notice: Option<String>,
}

impl Default for WidgetSettings {
    fn default() -> Self {
        Self {
            layer: LayerMode::Desktop,
            theme: ThemePref::SyncSmooth,
            compat_policy: CompatPolicy::Fallback,
            pos_x: None,
            pos_y: None,
            reminders: true,
            water_interval_minutes: 90,
            meds_hour: 10,
            move_hour: 15,
            wake_hour: 8,
            sleep_hour: 22,
            auto_check_updates: true,
            story_check: true,
            dismissed_smooth_notice: None,
        }
    }
}

impl WidgetSettings {
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::default();
        };
        toml::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        crate::save_text_atomic(path, &text)
    }

    pub fn reminder_cfg(&self) -> crate::life::ReminderCfg {
        crate::life::ReminderCfg {
            reminders: self.reminders,
            water_interval_minutes: self.water_interval_minutes,
            meds_hour: self.meds_hour,
            move_hour: self.move_hour,
            wake_hour: self.wake_hour,
            sleep_hour: self.sleep_hour,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemVer {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl SemVer {
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    /// Parses `"0.7.1"`, `"v0.7.1"`, or `"Smooth 0.7.1"`.
    pub fn parse(raw: &str) -> Option<Self> {
        let token = raw.split_whitespace().find_map(|w| {
            let t = w.trim_start_matches(['v', 'V']);
            t.chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
                .then_some(t)
        })?;
        let core = token.split(['-', '+']).next()?;
        let mut parts = core.split('.');
        let major: u32 = parts.next()?.parse().ok()?;
        let minor: u32 = parts.next()?.parse().ok()?;
        let patch: u32 = parts.next().unwrap_or("0").parse().ok()?;
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

impl std::fmt::Display for SemVer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SmoothCompat {
    /// Smooth is not installed; Smooth Life runs standalone cleanly.
    Standalone,
    /// Smooth is installed and within the tested compatibility range (`<= TESTED_SMOOTH_MAX`).
    Compatible { version: SemVer },
    /// Smooth was upgraded past `TESTED_SMOOTH_MAX`; theme sync is skipped safely until updated.
    UntestedNewer { version: SemVer },
}

impl SmoothCompat {
    pub fn evaluate(installed: Option<SemVer>) -> Self {
        match installed {
            None => Self::Standalone,
            Some(v) if (v.major, v.minor) <= TESTED_SMOOTH_MAX => Self::Compatible { version: v },
            Some(v) => Self::UntestedNewer { version: v },
        }
    }

    /// Whether Smooth's `config.toml` should be read for live theme syncing.
    pub fn allow_smooth_theme_sync(&self) -> bool {
        matches!(self, Self::Compatible { .. })
    }

    /// Whether the widget should display its paused compatibility screen instead of live content.
    pub fn should_pause(&self, policy: CompatPolicy) -> bool {
        matches!(self, Self::UntestedNewer { .. }) && policy == CompatPolicy::StrictPause
    }

    pub fn untested_version(&self) -> Option<SemVer> {
        match self {
            Self::UntestedNewer { version } => Some(*version),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_smooth_version_and_evaluates_compat() {
        assert_eq!(
            SemVer::parse("Smooth 0.7.1\r\n"),
            Some(SemVer::new(0, 7, 1))
        );
        assert_eq!(SemVer::parse("v0.8.0-beta.1"), Some(SemVer::new(0, 8, 0)));
        assert_eq!(SemVer::parse("nothing here"), None);

        let ok = SmoothCompat::evaluate(Some(SemVer::new(0, 7, 4)));
        assert!(ok.allow_smooth_theme_sync());
        assert!(!ok.should_pause(CompatPolicy::StrictPause));

        let newer = SmoothCompat::evaluate(Some(SemVer::new(0, 8, 0)));
        assert!(!newer.allow_smooth_theme_sync());
        assert!(!newer.should_pause(CompatPolicy::Fallback));
        assert!(newer.should_pause(CompatPolicy::StrictPause));

        let alone = SmoothCompat::evaluate(None);
        assert!(!alone.allow_smooth_theme_sync());
        assert!(!alone.should_pause(CompatPolicy::StrictPause));
    }
}
