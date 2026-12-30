//! Theme palette and read-only Smooth `config.toml` theme bridge.
//! Reads `[look]` fields (`theme`, `accent`, `tint`, `corners`, `font`) without ever writing to Smooth's config,
//! and falls back cleanly when Smooth is not installed or uses an unknown schema.

use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Rgba {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn rgb(hex: u32) -> Self {
        Self {
            r: ((hex >> 16) & 0xFF) as f32 / 255.0,
            g: ((hex >> 8) & 0xFF) as f32 / 255.0,
            b: (hex & 0xFF) as f32 / 255.0,
            a: 1.0,
        }
    }

    pub const fn alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    pub fn mul_alpha(self, factor: f32) -> Self {
        Self {
            a: (self.a * factor).clamp(0.0, 1.0),
            ..self
        }
    }

    pub fn parse_hex(s: &str) -> Option<Self> {
        let hex = s.trim().strip_prefix('#')?;
        if hex.len() != 6 {
            return None;
        }
        let val = u32::from_str_radix(hex, 16).ok()?;
        Some(Self::rgb(val))
    }

    /// Relative luminance for picking readable foreground text on an accent pill.
    pub fn luminance(self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
    pub dark: bool,
    pub surface: Rgba,
    pub surface_border: Rgba,
    pub card: Rgba,
    pub card_border: Rgba,
    pub track: Rgba,
    pub hover: Rgba,
    pub text: Rgba,
    pub dim: Rgba,
    pub faint: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub good: Rgba,
    pub warn: Rgba,
    pub bad: Rgba,
    pub corner_radius: f32,
    pub font: String,
    pub synced_from_smooth: bool,
}

impl Palette {
    pub fn dark_default() -> Self {
        Self::build(true, Rgba::rgb(0x60A5FA), 0.72, 100.0, String::new(), false)
    }

    pub fn light_default() -> Self {
        Self::build(
            false,
            Rgba::rgb(0x2563EB),
            0.78,
            100.0,
            String::new(),
            false,
        )
    }

    pub fn build(
        dark: bool,
        accent: Rgba,
        tint: f32,
        corners_pct: f32,
        font: String,
        synced_from_smooth: bool,
    ) -> Self {
        let tint = tint.clamp(0.35, 0.96);
        let corner_radius = (18.0 * (corners_pct.clamp(0.0, 150.0) / 100.0)).clamp(4.0, 24.0);
        let on_accent = if accent.luminance() > 0.56 {
            Rgba::rgb(0x111111)
        } else {
            Rgba::rgb(0xFFFFFF)
        };
        if dark {
            Self {
                dark: true,
                surface: Rgba::rgb(0x18171A).alpha(tint),
                surface_border: Rgba::rgb(0xFFFFFF).alpha(0.11),
                card: Rgba::rgb(0xFFFFFF).alpha(0.065),
                card_border: Rgba::rgb(0xFFFFFF).alpha(0.07),
                track: Rgba::rgb(0xFFFFFF).alpha(0.11),
                hover: Rgba::rgb(0xFFFFFF).alpha(0.10),
                text: Rgba::rgb(0xF5F5F7),
                dim: Rgba::rgb(0xF5F5F7).alpha(0.72),
                faint: Rgba::rgb(0xF5F5F7).alpha(0.46),
                accent,
                on_accent,
                good: Rgba::rgb(0x34D399),
                warn: Rgba::rgb(0xFBBF24),
                bad: Rgba::rgb(0xF87171),
                corner_radius,
                font,
                synced_from_smooth,
            }
        } else {
            Self {
                dark: false,
                surface: Rgba::rgb(0xF4F5F8).alpha((tint + 0.14).clamp(0.72, 0.96)),
                surface_border: Rgba::rgb(0x000000).alpha(0.10),
                card: Rgba::rgb(0x000000).alpha(0.045),
                card_border: Rgba::rgb(0x000000).alpha(0.06),
                track: Rgba::rgb(0x000000).alpha(0.10),
                hover: Rgba::rgb(0x000000).alpha(0.075),
                text: Rgba::rgb(0x141417),
                dim: Rgba::rgb(0x141417).alpha(0.68),
                faint: Rgba::rgb(0x141417).alpha(0.44),
                accent,
                on_accent,
                good: Rgba::rgb(0x16A34A),
                warn: Rgba::rgb(0xD97706),
                bad: Rgba::rgb(0xDC2626),
                corner_radius,
                font,
                synced_from_smooth,
            }
        }
    }

    /// Parses Smooth's `[look]` section from `config.toml` content.
    /// Returns `None` if parsing fails or `[look]` is missing so callers can fall back safely.
    pub fn from_smooth_toml(content: &str, system_dark: bool) -> Option<Self> {
        let doc: toml::Value = toml::from_str(content).ok()?;
        let look = doc.get("look")?.as_table()?;
        let dark = match look.get("theme").and_then(|v| v.as_str()).unwrap_or("auto") {
            "dark" => true,
            "light" => false,
            _ => system_dark,
        };
        let default_accent = if dark {
            Rgba::rgb(0x60A5FA)
        } else {
            Rgba::rgb(0x2563EB)
        };
        let accent = look
            .get("accent")
            .and_then(|v| v.as_str())
            .and_then(Rgba::parse_hex)
            .unwrap_or(default_accent);
        let tint = look
            .get("tint")
            .and_then(|v| v.as_float())
            .map(|v| v as f32)
            .unwrap_or(0.72);
        let corners = look
            .get("corners")
            .and_then(|v| v.as_float())
            .map(|v| v as f32)
            .unwrap_or(100.0);
        let font = look
            .get("font")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        Some(Self::build(dark, accent, tint, corners, font, true))
    }

    pub fn load_from_smooth_file(path: &Path, system_dark: bool) -> Option<Self> {
        let text = std::fs::read_to_string(path).ok()?;
        Self::from_smooth_toml(&text, system_dark)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_smooth_look_config_safely() {
        let toml = r##"
[look]
theme = "dark"
accent = "#fb923c"
tint = 0.62
corners = 100.0
font = "Segoe UI Variable"
"##;
        let pal = Palette::from_smooth_toml(toml, false).unwrap();
        assert!(pal.dark);
        assert!(pal.synced_from_smooth);
        assert_eq!(pal.accent, Rgba::rgb(0xFB923C));
        assert_eq!(pal.font, "Segoe UI Variable");
        assert!((pal.surface.a - 0.62).abs() < 0.01);

        assert!(Palette::from_smooth_toml("not valid {{{ toml", true).is_none());
        assert!(Palette::from_smooth_toml("[general]\nname = \"x\"", true).is_none());
    }
}
