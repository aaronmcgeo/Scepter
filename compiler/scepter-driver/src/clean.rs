//! `scepter clean` and `scepter cache info`, and what to do about the `.scepter-build` folders that v0.4 left next to programs.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::cache::{self, Cleaned};
use crate::{EXIT_OK, EXIT_USAGE};

/// The folder in which v0.4 kept its builds.
const LEGACY: &str = ".scepter-build";
/// Something could not be deleted.
const EXIT_LEFT: u8 = 1;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum What {
    #[default]
    Everything,
    /// The programs of a folder.
    Project,
    /// Old `.scepter-build` folders.
    Legacy,
}

pub fn run(what: What, folder: Option<&str>) -> u8 {
    let folder = Path::new(folder.unwrap_or("."));
    if !folder.is_dir() {
        eprintln!("error: there is no folder {}", shown(folder));
        return EXIT_USAGE;
    }
    if what == What::Legacy {
        return legacy(folder);
    }
    let root = cache::root();
    let done = if !root.exists() {
        Ok(Cleaned::default()) // nothing was built yet
    } else {
        match cache::prepare(&root) {
            Ok(true) if what == What::Project => cache::clean_project(&root, folder),
            Ok(true) => cache::clean(&root),
            Ok(false) => {
                eprintln!(
                    "error: there are other things than builds in {}, so nothing was deleted; give Scepter a folder of its own with SCEPTER_CACHE",
                    shown(&root)
                );
                return EXIT_LEFT;
            }
            Err(e) => Err(e),
        }
    };
    let done = match done {
        Ok(done) => done,
        Err(e) => {
            eprintln!("error: cannot clean {}: {e}", shown(&root));
            return EXIT_LEFT;
        }
    };
    if what == What::Project {
        let programs = count(done.entries, "build", "builds");
        let folder = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
        println!(
            "{programs} of {} deleted, {} freed",
            shown(&folder),
            size(done.bytes)
        );
    } else {
        println!("{} freed in {}", size(done.bytes), shown(&root));
    }
    left(&done)
}

fn left(done: &Cleaned) -> u8 {
    if done.left == 0 {
        return EXIT_OK;
    }
    eprintln!(
        "{} could not be deleted ({}); if a program from there is running, end it and run this again",
        count(done.left, "entry", "entries"),
        done.why
    );
    EXIT_LEFT
}

fn legacy(folder: &Path) -> u8 {
    let mut found = Vec::new();
    let full = std::path::absolute(folder).unwrap_or_else(|_| folder.to_path_buf());
    if full.file_name().is_some_and(|n| n == LEGACY) {
        found.push(folder.to_path_buf());
    } else {
        find(folder, &mut found);
    }
    let mut all = Cleaned::default();
    for old in &found {
        let done = match cache::clean(old) {
            Ok(done) => done,
            Err(e) => {
                all.left += 1;
                all.why = e.to_string();
                continue;
            }
        };
        if cache::is_marked(old) && done.left == 0 {
            // Somebody used it as the cache of v0.6 for a while.
            for ours in ["CACHEDIR.TAG", "old-folders-said"] {
                let _ = fs::remove_file(old.join(ours));
            }
        }
        // Only an empty folder can be removed like this.
        if done.left > 0 {
            println!("{} stays for now", shown(old));
        } else if fs::remove_dir(old).is_ok() {
            println!("{} deleted, {} freed", shown(old), size(done.bytes));
        } else {
            println!(
                "{} stays, because there is something in it that is not a build; {} freed",
                shown(old),
                size(done.bytes)
            );
        }
        all.bytes += done.bytes;
        if done.left > 0 {
            (all.left, all.why) = (all.left + done.left, done.why);
        }
    }
    println!(
        "{}, {} freed",
        count(found.len(), "old folder", "old folders"),
        size(all.bytes)
    );
    left(&all)
}

/// The old folders at or below `folder`. Links, other hidden folders and those of other tools are left alone.
fn find(folder: &Path, out: &mut Vec<PathBuf>) {
    let Ok(all) = fs::read_dir(folder) else {
        return;
    };
    let mut inside: Vec<_> = all.flatten().collect();
    inside.sort_by_key(fs::DirEntry::file_name);
    for e in inside {
        if !e.file_type().is_ok_and(|t| t.is_dir()) {
            continue;
        }
        let name = e.file_name();
        let name = name.to_string_lossy();
        if name == LEGACY {
            out.push(e.path());
        } else if !name.starts_with('.') && name != "target" && name != "node_modules" {
            find(&e.path(), out);
        }
    }
}

/// Says once for every folder that the old builds next to a program are not needed any more. Nothing is deleted.
pub fn notice(source: &Path) {
    let parent = source.parent().unwrap_or(Path::new(""));
    for folder in [Path::new("."), parent] {
        let Ok(old) = fs::canonicalize(folder.join(LEGACY)) else {
            continue;
        };
        let root = cache::root();
        if !old.is_dir() || fs::canonicalize(&root).is_ok_and(|r| r == old) {
            continue;
        }
        let said = root.join("old-folders-said");
        let line = old.display().to_string();
        let before = fs::read_to_string(&said).unwrap_or_default();
        if before.lines().any(|l| l == line) {
            continue;
        }
        let mut open = fs::OpenOptions::new();
        let note = fs::create_dir_all(&root)
            .and_then(|()| open.append(true).create(true).open(said))
            .and_then(|mut f| f.write_all(format!("{line}\n").as_bytes()));
        // If it cannot be remembered, it would be said every time.
        if note.is_ok() {
            let where_ = match shown(folder).as_str() {
                "." => String::new(),
                other => format!(" \"{other}\""),
            };
            eprintln!(
                "note: {} is from an older Scepter and not used any more; `scepter clean --legacy{where_}` deletes it",
                shown(&folder.join(LEGACY))
            );
        }
    }
}

pub fn info() -> u8 {
    let root = cache::root();
    let c = match cache::contents(&root) {
        Ok(c) => c,
        Err(_) if !root.exists() => cache::Contents::default(),
        Err(e) => {
            eprintln!("error: cannot read {}: {e}", shown(&root));
            return EXIT_LEFT;
        }
    };
    let all = c.programs.1 + c.runtime.1 + c.others;
    println!("folder:   {}", shown(&root));
    println!("size:     {} of at most {}", size(all), size(cache::most()));
    println!("programs: {}, {}", c.programs.0, size(c.programs.1));
    println!(
        "runtime:  {}, {}",
        count(c.runtime.0, "part", "parts"),
        size(c.runtime.1)
    );
    if let Some(age) = c.oldest {
        let days = age.as_secs() / 86_400;
        let when = if days == 0 {
            "today".to_string()
        } else {
            format!("{} ago", count(days as usize, "day", "days"))
        };
        println!("oldest:   used {when}; what is not used for 30 days is deleted");
    }
    println!(
        "`scepter clean` deletes all builds. SCEPTER_CACHE_MB sets the limit, SCEPTER_CACHE another folder."
    );
    EXIT_OK
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// 1234567 -> "1.2 MB"
fn size(bytes: u64) -> String {
    let b = bytes as f64;
    match bytes {
        0..1_000 => format!("{bytes} bytes"),
        1_000..1_000_000 => format!("{:.1} KB", b / 1e3),
        1_000_000..1_000_000_000 => format!("{:.1} MB", b / 1e6),
        _ => format!("{:.2} GB", b / 1e9),
    }
}

fn shown(path: &Path) -> String {
    let path = path.strip_prefix(".").unwrap_or(path);
    let text = path.display().to_string();
    if text.is_empty() {
        ".".to_string()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_easy_to_read() {
        let all = [0, 999, 1_500, 2_340_000, 1_990_000_000].map(size);
        assert_eq!(all, ["0 bytes", "999 bytes", "1.5 KB", "2.3 MB", "1.99 GB"]);
    }
}
