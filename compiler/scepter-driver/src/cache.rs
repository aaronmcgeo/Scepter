//! Where finished builds are kept: one folder for the user, not one next to every program.
//!
//! `SCEPTER_CACHE`, or `%LOCALAPPDATA%\scepter\cache`, or `$XDG_CACHE_HOME/scepter`, or `~/.cache/scepter`.
//! Everything in it can be deleted at any time; it is made again when it is needed. What was not used for a month goes by
//! itself, and so does what was used longest ago when all of it is larger than 500 MB (`SCEPTER_CACHE_MB`).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const MEGABYTES: u64 = 500;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// In every entry: written when it is used, so that its age is known.
const USED: &str = "used";
/// What is being deleted starts with this.
const TRASH: &str = "gone-";

/// The folder. The names of variables are given as a function, so that this can be tested.
fn folder(var: impl Fn(&str) -> Option<String>) -> PathBuf {
    let set = |name: &str| {
        var(name)
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from)
    };
    if let Some(own) = set("SCEPTER_CACHE") {
        return own;
    }
    if cfg!(windows)
        && let Some(local) = set("LOCALAPPDATA")
    {
        return local.join("scepter").join("cache");
    }
    if let Some(cache) = set("XDG_CACHE_HOME").filter(|p| p.is_absolute()) {
        return cache.join("scepter");
    }
    match set("HOME") {
        Some(home) => home.join(".cache").join("scepter"),
        None => env::temp_dir().join("scepter-cache"),
    }
}

/// The folder of the cache; it does not have to exist.
pub fn root() -> PathBuf {
    folder(|name| env::var(name).ok())
}

/// Remember that an entry was needed now.
pub fn touch(entry: &Path) {
    let _ = fs::write(entry.join(USED), "");
}

struct Entry {
    path: PathBuf,
    used: SystemTime,
    bytes: u64,
}

fn size_of(folder: &Path) -> u64 {
    let Ok(files) = fs::read_dir(folder) else {
        return 0;
    };
    files
        .flatten()
        .map(|f| match f.metadata() {
            Ok(m) if m.is_dir() => size_of(&f.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Is this the name of an entry: 16 hexadecimal digits, for objects of the runtime with `rt-` in front? Nothing else is ever
/// deleted, whatever folder somebody chooses.
fn is_entry(name: &str) -> bool {
    let digits = name.strip_prefix("rt-").unwrap_or(name);
    digits.len() == 16 && digits.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Which entries go: those that nobody used for 30 days, then the oldest until the rest fits. What was used in the last hour
/// stays, because another compiler may be working with it.
fn choose(mut entries: Vec<Entry>, now: SystemTime, most: u64) -> Vec<(PathBuf, SystemTime)> {
    entries.sort_by_key(|e| e.used);
    let mut all: u64 = entries.iter().map(|e| e.bytes).sum();
    let mut gone = Vec::new();
    for e in entries {
        let age = now.duration_since(e.used).unwrap_or_default();
        if age > DAY / 24 && (age > 30 * DAY || all > most) {
            all -= e.bytes;
            gone.push((e.path, e.used));
        }
    }
    gone
}

fn age(entry: &Path) -> Option<SystemTime> {
    let time = |p: &Path| fs::metadata(p).and_then(|m| m.modified()).ok();
    time(&entry.join(USED)).or_else(|| time(entry))
}

/// Delete an entry, unless somebody has used it since `seen`. It gets another name first, in one step: another compiler finds all
/// of it or nothing.
fn remove(entry: &Path, seen: SystemTime) {
    if age(entry) != Some(seen) {
        return;
    }
    let Some(name) = entry.file_name().and_then(|n| n.to_str()) else {
        return;
    };
    let gone = entry.with_file_name(format!("{TRASH}{name}-{}", std::process::id()));
    if fs::rename(entry, &gone).is_ok() {
        let _ = fs::remove_dir_all(gone);
    }
}

/// Tidy up, after something new was built, but at most every ten minutes. Problems do not matter: a program that is running cannot
/// be deleted on Windows, for example, and goes the next time.
pub fn tidy(root: &Path) {
    let stamp = root.join("tidied");
    let last = fs::metadata(&stamp).and_then(|m| m.modified()).ok();
    let recent = |t: SystemTime| t.elapsed().is_ok_and(|e| e < DAY / 144);
    if last.is_some_and(recent) || fs::write(&stamp, "").is_err() {
        return;
    }
    tidy_now(root);
}

fn tidy_now(root: &Path) {
    let most = env::var("SCEPTER_CACHE_MB")
        .ok()
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(MEGABYTES);
    let Ok(all) = fs::read_dir(root) else { return };
    let mut entries = Vec::new();
    for e in all.flatten() {
        let path = e.path();
        let name = e.file_name();
        let name = name.to_str().unwrap_or("");
        if name.starts_with(TRASH) {
            let _ = fs::remove_dir_all(path); // somebody was interrupted
        } else if is_entry(name)
            && let Some(used) = age(&path)
        {
            let bytes = size_of(&path);
            entries.push(Entry { path, used, bytes });
        }
    }
    for (path, seen) in choose(entries, SystemTime::now(), most.saturating_mul(1_000_000)) {
        remove(&path, seen);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with<'a>(set: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |name| {
            let found = set.iter().find(|(n, _)| *n == name);
            found.map(|(_, v)| v.to_string())
        }
    }

    #[test]
    fn the_setting_comes_first() {
        let all = [
            ("SCEPTER_CACHE", "here"),
            ("LOCALAPPDATA", "l"),
            ("HOME", "h"),
        ];
        assert_eq!(folder(with(&all)), PathBuf::from("here"));
        let empty = [("SCEPTER_CACHE", " "), ("LOCALAPPDATA", "l"), ("HOME", "h")];
        assert_ne!(folder(with(&empty)), PathBuf::from(" "));
    }

    #[test]
    fn every_system_has_its_place() {
        let all = [("LOCALAPPDATA", "local"), ("HOME", "home")];
        let want = if cfg!(windows) {
            Path::new("local").join("scepter").join("cache")
        } else {
            Path::new("home").join(".cache").join("scepter")
        };
        assert_eq!(folder(with(&all)), want);
        assert_eq!(folder(with(&[])), env::temp_dir().join("scepter-cache"));
    }

    #[test]
    fn only_entries_are_ever_deleted() {
        assert!(is_entry("0123456789abcdef") && is_entry("rt-0123456789abcdef"));
        for other in [
            "gpu",
            "llm",
            "0123456789abcde",
            "0123456789abcdeg",
            "rt-",
            "my photos",
        ] {
            assert!(!is_entry(other), "{other}");
        }
    }

    #[test]
    fn old_ones_go_and_then_the_oldest_until_it_fits() {
        let now = SystemTime::now();
        let entry = |name: &str, hours: u32, bytes| Entry {
            path: PathBuf::from(name),
            used: now - DAY / 24 * hours,
            bytes,
        };
        let some = || {
            vec![
                entry("new", 0, 50),
                entry("day", 24, 30),
                entry("month", 24 * 31, 1),
                entry("week", 24 * 7, 30),
            ]
        };
        let names = |v: Vec<(PathBuf, SystemTime)>| {
            v.iter()
                .map(|p| p.0.display().to_string())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(choose(some(), now, 1000)), ["month"]);
        assert_eq!(names(choose(some(), now, 80)), ["month", "week"]);
        // What was used a moment ago stays, even if it is too large alone.
        assert_eq!(names(choose(some(), now, 10)), ["month", "week", "day"]);
    }

    #[test]
    fn what_somebody_uses_meanwhile_stays() {
        let root = env::temp_dir().join(format!("scepter-cache-test-{}", std::process::id()));
        let entry = root.join("0123456789abcdef");
        fs::create_dir_all(&entry).unwrap();
        fs::write(entry.join("prog"), "x").unwrap();
        let before = SystemTime::now() - DAY;
        // Its age was read, and then another compiler used it.
        touch(&entry);
        remove(&entry, before);
        assert!(entry.join("prog").is_file());
        let seen = age(&entry).unwrap();
        remove(&entry, seen);
        assert!(!entry.exists());
        // Leftovers go, and nothing else does.
        fs::create_dir_all(root.join("gone-0123456789abcdef-7")).unwrap();
        fs::create_dir_all(root.join("my photos")).unwrap();
        tidy(&root);
        assert!(!root.join("gone-0123456789abcdef-7").exists() && root.join("my photos").exists());
        fs::create_dir_all(root.join("gone-0123456789abcdef-8")).unwrap();
        tidy(&root); // it was tidied a moment ago
        assert!(root.join("gone-0123456789abcdef-8").exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
