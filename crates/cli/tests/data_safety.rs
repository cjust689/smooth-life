//! Runs the real program against throwaway folders, never against the user's own data.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir =
            std::env::temp_dir().join(format!("smooth-life-cli-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dir = Self(dir);
        let shown = String::from_utf8(dir.run(&["path"]).stdout).unwrap();
        assert_eq!(
            Path::new(shown.trim()),
            dir.file(),
            "must not touch real data"
        );
        dir
    }

    fn file(&self) -> PathBuf {
        self.0.join("life.json")
    }

    fn text(&self) -> String {
        std::fs::read_to_string(self.file()).unwrap()
    }

    fn start(&self, args: &[&str]) -> Child {
        Command::new(env!("CARGO_BIN_EXE_smooth-life"))
            .args(args)
            .env("SMOOTH_LIFE_DATA", &self.0)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    }

    fn run(&self, args: &[&str]) -> Output {
        self.start(args).wait_with_output().unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_damaged_file_stops_every_command_and_stays_as_it_is() {
    let dir = Dir::new("damaged");
    let bad = r#"{"version":1,"tasks":[{"id":"t1","text":"keep me"}], BROKEN"#;
    std::fs::write(dir.file(), bad).unwrap();
    for args in [
        &["water", "+1"][..],
        &["check", "meds"],
        &["status"],
        &["habit", "target", "water", "9"],
        &["task", "add", "x"],
        &["task", "list"],
        &["project", "add", "x"],
        &["followup", "add", "a", "b"],
    ] {
        let out = dir.run(args);
        assert!(!out.status.success(), "{args:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("It was not changed"),
            "{args:?}"
        );
        assert_eq!(dir.text(), bad, "{args:?}");
    }
}

#[test]
fn data_from_other_apps_survives_every_kind_of_change() {
    let dir = Dir::new("other-apps");
    std::fs::write(
        dir.file(),
        r#"{"version":1,"other_app":{"items":[{"id":"x","n":1.5}]},"tasks":[]}"#,
    )
    .unwrap();
    for args in [
        &["water", "+1"][..],
        &["check", "meds", "on"],
        &["habit", "add", "stretch", "Stretch"],
        &["task", "add", "one"],
        &["task", "done", "t1"],
        &["task", "clear-done"],
        &["project", "add", "two"],
        &["followup", "add", "Alex", "Call"],
    ] {
        assert!(dir.run(args).status.success(), "{args:?}");
    }
    let now: serde_json::Value = serde_json::from_str(&dir.text()).unwrap();
    assert_eq!(now["other_app"]["items"][0]["n"], 1.5);
}

#[test]
fn commands_started_together_all_count() {
    let dir = Dir::new("together");
    let running: Vec<Child> = (0..20)
        .map(|n| dir.start(&["task", "add", &format!("task {n}")]))
        .collect();
    for child in running {
        let out = child.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
    let now: serde_json::Value = serde_json::from_str(&dir.text()).unwrap();
    assert_eq!(now["tasks"].as_array().unwrap().len(), 20);
}

#[test]
fn a_backup_can_be_listed_and_restored() {
    let dir = Dir::new("backup");
    assert!(dir.run(&["task", "add", "first"]).status.success());
    let first = dir.text();
    assert!(dir.run(&["task", "add", "second"]).status.success());
    let list = String::from_utf8(dir.run(&["backup", "list", "--json"]).stdout).unwrap();
    let list: serde_json::Value = serde_json::from_str(&list).unwrap();
    let day = list["days"][0].as_str().unwrap().to_string();
    std::fs::write(dir.file(), "broken").unwrap();
    assert!(!dir
        .run(&["backup", "restore", "1999-01-01"])
        .status
        .success());
    assert_eq!(dir.text(), "broken");
    assert!(dir.run(&["backup", "restore", &day]).status.success());
    assert_eq!(dir.text(), first);
}

#[test]
fn buffer_posts_come_in_and_leave_without_touching_the_rest() {
    let dir = Dir::new("buffer");
    assert!(dir.run(&["task", "add", "keep me"]).status.success());
    let posts = dir.0.join("posts.json");
    std::fs::write(
        &posts,
        r#"{"organization":"Example","channels":[{"id":"c1","name":"example","service":"instagram"}],
            "posts":[{"id":"1","channelId":"c1","status":"scheduled","text":"Hello","dueAt":"2099-01-01T12:00:00Z"},
                     {"id":"2","channelId":"c1","status":"draft"}]}"#,
    )
    .unwrap();
    let file = posts.to_str().unwrap();
    let json = |args: &[&str]| -> serde_json::Value {
        let out = dir.run(args);
        assert!(out.status.success(), "{args:?}");
        serde_json::from_slice(&out.stdout).unwrap()
    };
    assert!(dir
        .run(&["buffer", "sync", "--file", file])
        .status
        .success());
    assert_eq!(
        json(&["buffer", "list", "--json"])[0]["channel"],
        "@example"
    );
    assert_eq!(
        json(&[
            "buffer",
            "list",
            "--drafts",
            "--channel",
            "@Example",
            "--json"
        ])[0]["id"],
        "2"
    );
    assert_eq!(json(&["status", "--json"])["posts"]["upcoming"], 1);

    let synced = dir.text();
    for wrong in ["not json", "{}", r#"{"error":"signed out"}"#] {
        std::fs::write(&posts, wrong).unwrap();
        assert!(
            !dir.run(&["buffer", "sync", "--file", file])
                .status
                .success(),
            "{wrong}"
        );
        assert_eq!(dir.text(), synced, "{wrong}");
    }

    assert!(dir.run(&["buffer", "clear"]).status.success());
    let now: serde_json::Value = serde_json::from_str(&dir.text()).unwrap();
    assert_eq!(now["tasks"][0]["text"], "keep me");
    assert!(now.get("posts").is_none() && now.get("buffer").is_none());
    assert!(json(&["status", "--json"]).get("posts").is_none());
}

#[test]
fn piped_buffer_posts_survive_other_programs_saving_at_the_same_time() {
    use std::io::Write;
    let dir = Dir::new("buffer-pipe");
    let others: Vec<Child> = (0..8)
        .map(|n| dir.start(&["task", "add", &format!("task {n}")]))
        .collect();
    let mut sync = Command::new(env!("CARGO_BIN_EXE_smooth-life"))
        .args(["buffer", "sync", "--stdin"])
        .env("SMOOTH_LIFE_DATA", &dir.0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    sync.stdin
        .take()
        .unwrap()
        .write_all(br#"[{"id":"1","status":"scheduled"}]"#)
        .unwrap();
    assert!(sync.wait_with_output().unwrap().status.success());
    for child in others {
        assert!(child.wait_with_output().unwrap().status.success());
    }
    let now: serde_json::Value = serde_json::from_str(&dir.text()).unwrap();
    assert_eq!(now["posts"].as_array().unwrap().len(), 1);
    assert_eq!(now["tasks"].as_array().unwrap().len(), 8);
}
