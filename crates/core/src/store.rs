//! Safe reading and writing of `life.json`.
//!
//! The file is shared by the widget, the CLI, coding agents and other apps, so every change follows the
//! same rules: take the lock, read the newest version, change it, and replace the file in one step.
//! A file that cannot be read is never written to, and the first change of a day keeps a dated backup.

use crate::date::Date;
use crate::life::LifeData;
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

/// Daily backups kept next to the data file.
pub const KEEP_BACKUPS: usize = 14;
/// How often a change is tried again when another app wrote to the file in between.
pub const CHANGE_ATTEMPTS: usize = 8;
const LOCK_WAIT: Duration = Duration::from_secs(5);
const BACKUP_DIR: &str = "life-backups";

#[derive(Debug)]
pub enum StoreError {
    /// The file exists but is not valid Smooth Life data. It was left as it is.
    Damaged { path: PathBuf, detail: String },
    /// Another app changed the file between reading and writing. Nothing was written.
    Changed,
    /// Another Smooth Life process kept the file locked for too long.
    Busy,
    /// No backup with this name, or the backup itself cannot be used.
    Backup(String),
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Damaged { path, detail } => write!(
                f,
                "{} cannot be read ({detail}). It was not changed. Run `smooth-life backup list` to see backups.",
                path.display()
            ),
            Self::Changed => write!(f, "another app kept changing the data file; nothing was saved"),
            Self::Busy => write!(f, "another Smooth Life process is using the data file; nothing was saved"),
            Self::Backup(msg) => write!(f, "{msg}"),
            Self::Io { path, source } => write!(f, "{}: {source}", path.display()),
        }
    }
}

impl std::error::Error for StoreError {}

fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> StoreError + '_ {
    move |source| StoreError::Io {
        path: path.to_path_buf(),
        source,
    }
}

/// Reads the data without locking. `Ok(None)` means there is no file yet.
pub fn read(path: &Path) -> Result<Option<LifeData>, StoreError> {
    match read_bytes(path)? {
        Some(bytes) => parse(path, &bytes).map(Some),
        None => Ok(None),
    }
}

fn parse(path: &Path, bytes: &[u8]) -> Result<LifeData, StoreError> {
    // Some editors put a byte order mark in front, which JSON does not allow.
    let body = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut data: LifeData = serde_json::from_slice(body).map_err(|e| StoreError::Damaged {
        path: path.to_path_buf(),
        detail: if body.iter().all(u8::is_ascii_whitespace) {
            "the file is empty".into()
        } else {
            e.to_string()
        },
    })?;
    data.ensure_defaults();
    Ok(data)
}

/// Reads the file. Apps that replace it in two steps leave it missing or blocked for a moment, so both get a
/// short second chance before they count.
fn read_bytes(path: &Path) -> Result<Option<Vec<u8>>, StoreError> {
    let mut tries = 0;
    loop {
        tries += 1;
        match std::fs::read(path) {
            Ok(bytes) => return Ok(Some(bytes)),
            Err(e) if e.kind() == ErrorKind::NotFound && tries >= 4 => return Ok(None),
            Err(source) if e_is_final(&source) || tries >= 12 => {
                return Err(StoreError::Io {
                    path: path.to_path_buf(),
                    source,
                })
            }
            Err(_) => std::thread::sleep(Duration::from_millis(25)),
        }
    }
}

fn e_is_final(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        ErrorKind::IsADirectory | ErrorKind::InvalidInput | ErrorKind::InvalidFilename
    )
}

/// An open change: the lock is held until it is committed or dropped.
pub struct Edit {
    path: PathBuf,
    seen: Option<Vec<u8>>,
    _lock: File,
}

impl Edit {
    /// Locks the file and reads its newest version.
    pub fn begin(path: &Path) -> Result<(Self, LifeData), StoreError> {
        let lock = lock(path)?;
        let seen = read_bytes(path)?;
        let data = match &seen {
            Some(bytes) => parse(path, bytes)?,
            None => LifeData::default(),
        };
        let edit = Self {
            path: path.to_path_buf(),
            seen,
            _lock: lock,
        };
        Ok((edit, data))
    }

    /// Whether there was a data file when the change began.
    pub fn had_file(&self) -> bool {
        self.seen.is_some()
    }

    /// Writes the change, unless an app that does not use the lock changed the file in the meantime.
    pub fn commit(self, data: &LifeData, today: Date) -> Result<(), StoreError> {
        if read_bytes(&self.path)? != self.seen {
            return Err(StoreError::Changed);
        }
        if let Some(before) = &self.seen {
            keep_daily_backup(&self.path, before, today)?;
        }
        let bytes = serde_json::to_vec_pretty(data)
            .map_err(std::io::Error::other)
            .map_err(io_error(&self.path))?;
        crate::write_atomic(&self.path, &bytes).map_err(io_error(&self.path))
    }
}

/// Applies `change` to the newest data and saves it. `change` returns `None` when there is nothing to save.
/// It can run more than once, always on freshly read data. `fallback` is used when the file has disappeared.
pub fn change<R>(
    path: &Path,
    today: Date,
    fallback: Option<&LifeData>,
    change: impl Fn(&mut LifeData) -> Option<R>,
) -> Result<(LifeData, Option<R>), StoreError> {
    let mut result = Err(StoreError::Changed);
    for _ in 0..CHANGE_ATTEMPTS {
        let (edit, mut data) = Edit::begin(path)?;
        if let (false, Some(known)) = (edit.had_file(), fallback) {
            data = known.clone();
        }
        let out = change(&mut data);
        if out.is_none() {
            return Ok((data, None));
        }
        result = edit.commit(&data, today).map(|()| (data, out));
        if !matches!(result, Err(StoreError::Changed)) {
            break;
        }
    }
    result
}

fn lock(path: &Path) -> Result<File, StoreError> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(io_error(dir))?;
    }
    // The lock file stays in place: removing it could hand the same lock to two processes.
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".lock");
    let lock_path = path.with_file_name(name);
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)
        .map_err(io_error(&lock_path))?;
    match file.try_lock() {
        Ok(()) => return Ok(file),
        Err(TryLockError::WouldBlock) => {}
        Err(TryLockError::Error(e)) => return Err(io_error(&lock_path)(e)),
    }
    // The system hands the lock to waiting processes in order, so nobody is passed over. That wait has no time
    // limit of its own, which is why it runs on a thread. A lock that arrives too late is dropped right away.
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(file.lock().map(|()| file));
    });
    match receiver.recv_timeout(LOCK_WAIT) {
        Ok(Ok(file)) => Ok(file),
        Ok(Err(e)) => Err(io_error(&lock_path)(e)),
        Err(_) => Err(StoreError::Busy),
    }
}

pub fn backup_dir(path: &Path) -> PathBuf {
    path.with_file_name(BACKUP_DIR)
}

fn daily_name(day: Date) -> String {
    format!("life-{}.json", day.key())
}

/// The day of a backup made by `keep_daily_backup`. Any other file in the folder is not ours to remove.
fn backup_day(name: &str) -> Option<Date> {
    Date::parse(name.strip_prefix("life-")?.strip_suffix(".json")?)
}

fn keep_daily_backup(path: &Path, before: &[u8], today: Date) -> Result<(), StoreError> {
    let dir = backup_dir(path);
    let file = dir.join(daily_name(today));
    if file.exists() {
        return Ok(());
    }
    std::fs::create_dir_all(&dir).map_err(io_error(&dir))?;
    crate::write_atomic(&file, before).map_err(io_error(&file))?;
    for old in backups(path).into_iter().skip(KEEP_BACKUPS) {
        let _ = std::fs::remove_file(dir.join(daily_name(old)));
    }
    Ok(())
}

/// Days with a backup, newest first.
pub fn backups(path: &Path) -> Vec<Date> {
    let mut days: Vec<Date> = std::fs::read_dir(backup_dir(path))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| backup_day(e.file_name().to_str()?))
        .collect();
    days.sort_unstable_by(|a, b| b.cmp(a));
    days
}

/// Puts a daily backup back. The current file is kept in the backup folder first, readable or not.
/// Returns where the replaced file was kept, if there was one.
pub fn restore(path: &Path, day: Date, now: i64) -> Result<Option<PathBuf>, StoreError> {
    let source = backup_dir(path).join(daily_name(day));
    let bytes = std::fs::read(&source)
        .map_err(|_| StoreError::Backup(format!("there is no backup for {}", day.key())))?;
    parse(&source, &bytes)
        .map_err(|_| StoreError::Backup(format!("the backup for {} is damaged", day.key())))?;
    let _lock = lock(path)?;
    let kept = match read_bytes(path)? {
        Some(current) => {
            let mut keep = backup_dir(path).join(format!("before-restore-{now}.json"));
            let mut n = 1;
            while keep.exists() {
                keep.set_file_name(format!("before-restore-{now}-{n}.json"));
                n += 1;
            }
            crate::write_atomic(&keep, &current).map_err(io_error(&keep))?;
            Some(keep)
        }
        None => None,
    };
    crate::write_atomic(path, &bytes).map_err(io_error(path))?;
    Ok(kept)
}

/// Writes to a file of its own first and puts it in place in one step. The old file is only ever replaced by
/// a complete new one: if that is not possible, it stays.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static COUNT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{}-{n}.tmp", std::process::id()));
    let tmp = path.with_file_name(name);
    let written = File::create(&tmp).and_then(|mut f| {
        f.write_all(bytes)?;
        f.sync_all()
    });
    let mut result = written;
    if result.is_ok() {
        // On Windows a reader can block the replacement for a moment.
        for attempt in 0..40 {
            result = std::fs::rename(&tmp, path);
            if result.is_ok() {
                return Ok(());
            }
            if attempt < 39 {
                std::thread::sleep(Duration::from_millis(25));
            }
        }
    }
    let _ = std::fs::remove_file(&tmp);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    struct Dir(PathBuf);
    impl Dir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("smooth-life-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn file(&self) -> PathBuf {
            self.0.join("life.json")
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const TODAY: Date = Date::new(2027, 1, 1);

    fn add(path: &Path, text: &str) -> Result<(), StoreError> {
        change(path, TODAY, None, |d| d.add_task(text, TODAY, 0, "")).map(|_| ())
    }

    fn json_of(path: &Path) -> Value {
        serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
    }

    #[test]
    fn keeps_fields_it_does_not_know_at_every_level() {
        let dir = Dir::new("unknown");
        let path = dir.file();
        let before = json!({
            "version": 1, "from_the_future": {"a": [1, 2.5, null, "x"]},
            "habits": [{"id": "water", "name": "Water", "group": "body", "target": 8, "unit": "glasses", "icon": "water", "enabled": true, "color": "#00f"}],
            "days": {"2026-12-31": {"counts": {"water": 2}, "mood": "good"}},
            "projects": [{"id": "p1", "name": "P", "status": "active", "updated_at": 1, "owner": "Sam"}],
            "tasks": [{"id": "t1", "text": "T", "done": false, "priority": "normal", "created_at": 1, "labels": ["a"]}],
            "followups": [{"id": "f1", "who": "W", "subject": "S", "done": false, "created_at": 1, "phone": "1"}],
        });
        std::fs::write(&path, before.to_string()).unwrap();
        add(&path, "new").unwrap();
        let mut after = json_of(&path);
        assert_eq!(
            after["tasks"].as_array_mut().unwrap().pop().unwrap()["text"],
            "new"
        );
        assert_eq!(after, before);
    }

    #[test]
    fn never_writes_to_a_file_it_cannot_read() {
        let dir = Dir::new("damaged");
        let path = dir.file();
        for bad in [
            "{\"version\":1,\"tasks\":[{\"id\":\"t1\"}], BROKEN",
            "",
            "  \n",
            "[]",
            "{\"tasks\":5}",
        ] {
            std::fs::write(&path, bad).unwrap();
            assert!(
                matches!(read(&path), Err(StoreError::Damaged { .. })),
                "{bad:?}"
            );
            assert!(
                matches!(add(&path, "x"), Err(StoreError::Damaged { .. })),
                "{bad:?}"
            );
            assert_eq!(std::fs::read_to_string(&path).unwrap(), bad);
        }
    }

    #[test]
    fn reads_a_byte_order_mark_and_a_missing_file() {
        let dir = Dir::new("bom");
        let path = dir.file();
        assert!(read(&path).unwrap().is_none());
        std::fs::write(&path, b"\xEF\xBB\xBF{\"version\":1}").unwrap();
        assert_eq!(read(&path).unwrap().unwrap().version, 1);
    }

    #[test]
    fn backs_up_once_a_day_and_removes_only_its_own_old_files() {
        let dir = Dir::new("backup");
        let path = dir.file();
        add(&path, "first").unwrap();
        assert!(
            backups(&path).is_empty(),
            "a new file has nothing to back up"
        );
        let first = std::fs::read(&path).unwrap();
        add(&path, "second").unwrap();
        add(&path, "third").unwrap();
        assert_eq!(backups(&path), vec![TODAY]);
        let kept = backup_dir(&path).join(daily_name(TODAY));
        assert_eq!(std::fs::read(kept).unwrap(), first);

        let mine = backup_dir(&path).join("life-notes.json");
        std::fs::write(&mine, "mine").unwrap();
        for n in 1..=20 {
            change(&path, TODAY.add(n), None, |d| d.add_task("x", TODAY, 0, "")).unwrap();
        }
        let days = backups(&path);
        assert_eq!(days.len(), KEEP_BACKUPS);
        assert_eq!(days[0], TODAY.add(20));
        assert!(mine.exists());
    }

    #[test]
    fn restores_a_backup_and_keeps_what_it_replaced() {
        let dir = Dir::new("restore");
        let path = dir.file();
        add(&path, "first").unwrap();
        add(&path, "second").unwrap();
        std::fs::write(&path, "broken").unwrap();
        assert!(matches!(
            restore(&path, TODAY.add(-1), 5),
            Err(StoreError::Backup(_))
        ));
        let kept = restore(&path, TODAY, 5).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(kept).unwrap(), "broken");
        let again = restore(&path, TODAY, 5).unwrap().unwrap();
        assert_ne!(std::fs::read_to_string(again).unwrap(), "broken");
        assert_eq!(read(&path).unwrap().unwrap().tasks.len(), 1);
    }

    #[test]
    fn notices_a_change_by_an_app_that_does_not_lock() {
        let dir = Dir::new("changed");
        let path = dir.file();
        add(&path, "first").unwrap();
        let (edit, mut data) = Edit::begin(&path).unwrap();
        let mut other = read(&path).unwrap().unwrap();
        other.add_task("from another app", TODAY, 0, "");
        std::fs::write(&path, serde_json::to_vec(&other).unwrap()).unwrap();
        data.add_task("mine", TODAY, 0, "");
        assert!(matches!(
            edit.commit(&data, TODAY),
            Err(StoreError::Changed)
        ));
        add(&path, "mine").unwrap();
        let texts: Vec<_> = read(&path)
            .unwrap()
            .unwrap()
            .tasks
            .into_iter()
            .map(|t| t.text)
            .collect();
        assert_eq!(texts, ["first", "from another app", "mine"]);
    }

    #[test]
    fn keeps_every_change_made_at_the_same_time() {
        let dir = Dir::new("parallel");
        let path = dir.file();
        std::thread::scope(|s| {
            for w in 0..8 {
                let path = &path;
                s.spawn(move || (0..10).for_each(|n| add(path, &format!("w{w} n{n}")).unwrap()));
            }
        });
        let tasks = read(&path).unwrap().unwrap().tasks;
        assert_eq!(tasks.len(), 80);
        let ids: std::collections::BTreeSet<_> = tasks.iter().map(|t| &t.id).collect();
        assert_eq!(ids.len(), 80);
        let left: Vec<_> = std::fs::read_dir(&dir.0)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert!(
            !left.iter().any(|n| n.to_string_lossy().ends_with(".tmp")),
            "{left:?}"
        );
    }

    #[test]
    fn gives_up_on_a_lock_that_is_never_released_and_leaves_it_free_afterwards() {
        let dir = Dir::new("stuck");
        let path = dir.file();
        let held = Edit::begin(&path).unwrap();
        assert!(matches!(add(&path, "late"), Err(StoreError::Busy)));
        drop(held);
        add(&path, "after").unwrap();
        assert_eq!(read(&path).unwrap().unwrap().tasks.len(), 1);
    }

    #[test]
    fn a_missing_file_falls_back_to_what_the_widget_knows() {
        let dir = Dir::new("gone");
        let path = dir.file();
        let mut known = LifeData::default();
        known.add_task("known", TODAY, 0, "");
        let (data, _) = change(&path, TODAY, Some(&known), |d| {
            d.add_task("new", TODAY, 0, "")
        })
        .unwrap();
        assert_eq!(data.tasks.len(), 2);
        assert_eq!(read(&path).unwrap().unwrap(), data);
    }
}
