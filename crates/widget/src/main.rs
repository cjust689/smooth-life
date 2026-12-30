//! Smooth Life — Standalone Windows 11 desktop companion widget for Smooth (`fursonek/smooth`).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod render;
mod render_png;
mod state;
mod updater;
mod winutil;

use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--version" | "-V") => {
            println!("Smooth Life {}", env!("CARGO_PKG_VERSION"));
            return;
        }
        Some("--quit") => {
            let _ = app::quit_existing();
            return;
        }
        Some("--install") => {
            let _ = app::quit_existing();
            std::thread::sleep(std::time::Duration::from_millis(250));
            if let Ok(dest) = updater::install_self() {
                let _ = std::process::Command::new(dest).spawn();
            }
            return;
        }
        Some("--update") => {
            if let Ok(Some(rel)) = updater::check_latest_release() {
                let _ = updater::apply_update(&rel);
            }
            return;
        }
        Some("--render") => {
            let view = args.get(1).map(String::as_str).unwrap_or("today");
            let out = args
                .get(2)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("smooth-life.png"));
            let light = args.iter().any(|a| a == "light");
            let scale = args
                .iter()
                .find_map(|a| a.strip_prefix("scale=").and_then(|v| v.parse::<f32>().ok()))
                .unwrap_or(1.5);
            if let Err(e) = render_png::render_to_png(view, &out, light, scale) {
                eprintln!("render error: {e}");
                std::process::exit(1);
            }
            return;
        }
        _ => {}
    }

    if let Err(e) = app::run_widget() {
        eprintln!("smooth-life-widget: {e}");
        std::process::exit(1);
    }
}
