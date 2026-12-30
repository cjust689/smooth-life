//! Core domain model, theme bridge, Smooth compatibility guard, and update logic for Smooth Life.
//! Pure platform-independent Rust — no UI or OS dependencies required.
pub mod compat;
pub mod date;
pub mod life;
pub mod theme;
pub mod update;

use std::path::{Path, PathBuf};

/// Atomically writes serialized JSON to `path` via a sibling `.tmp` file so readers never observe partial JSON.
pub fn save_json_atomic<T: serde::Serialize>(path: &Path, value: &T) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let bytes = serde_json::to_vec_pretty(value).map_err(std::io::Error::other)?;
    write_atomic(path, &bytes)
}

/// Atomically writes UTF-8 text to `path` via a sibling `.tmp` file.
pub fn save_text_atomic(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    write_atomic(path, text.as_bytes())
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!(
        "{}.tmp",
        path.extension().and_then(|e| e.to_str()).unwrap_or("data")
    ));
    std::fs::write(&tmp, bytes)?;
    if let Err(e) = std::fs::rename(&tmp, path) {
        // On Windows, `rename` over an existing file can occasionally fail if another reader holds a handle briefly.
        let _ = std::fs::remove_file(path);
        std::fs::rename(&tmp, path).map_err(|_| e)?;
    }
    Ok(())
}

/// Resolves the shared `life.json` path:
/// 1. `SMOOTH_LIFE_DATA` environment variable (directory or direct `.json` file path)
/// 2. `%LOCALAPPDATA%\Smooth\life.json` when Smooth's data folder exists (seamless companion sharing)
/// 3. `%LOCALAPPDATA%\SmoothLife\life.json` for standalone installations
pub fn resolve_life_path(local_app_data: Option<&Path>, env_override: Option<&Path>) -> PathBuf {
    if let Some(over) = env_override.filter(|p| !p.as_os_str().is_empty()) {
        if over
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            return over.to_path_buf();
        }
        return over.join("life.json");
    }
    if let Some(base) = local_app_data {
        let smooth_dir = base.join("Smooth");
        if smooth_dir.exists() {
            return smooth_dir.join("life.json");
        }
        return base.join("SmoothLife").join("life.json");
    }
    PathBuf::from("life.json")
}

/// Resolves the companion widget's own settings file (`%LOCALAPPDATA%\SmoothLife\settings.toml`).
/// Smooth Life never modifies Smooth's own `config.toml`.
pub fn resolve_settings_path(local_app_data: Option<&Path>) -> PathBuf {
    match local_app_data {
        Some(base) => base.join("SmoothLife").join("settings.toml"),
        None => PathBuf::from("smooth-life-settings.toml"),
    }
}

/// Resolves Smooth's read-only `config.toml` path for live theme syncing.
pub fn smooth_config_path(local_app_data: Option<&Path>) -> Option<PathBuf> {
    let p = local_app_data?.join("Smooth").join("config.toml");
    p.exists().then_some(p)
}
