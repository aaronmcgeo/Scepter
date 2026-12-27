//! Where finished builds are kept: one folder for the user, not one next to every program.
//!
//! `SCEPTER_CACHE`, or `%LOCALAPPDATA%\Scepter\cache`, or `$XDG_CACHE_HOME/scepter`, or `~/Library/Caches/Scepter` on a Mac,
//! or `~/.cache/scepter`. runtime/gpu/sct_gpu.c looks in the same places.
//!
//! Everything in it can be deleted at any time; it is made again when it is needed. What was not used for a month goes by
//! itself, and so does what was used longest ago when all of it is larger than 2 GB (`SCEPTER_CACHE_MB`).
//!
//! Nothing is ever deleted in a folder that is not marked as a cache (`MARK`), and there only what has the name of something
//! that Scepter makes. Links are left alone.
//!
//! There are no locks. Who builds something writes it into a folder of its own (`own_folder`) and gives it its final name in one
//! step at the end. If two do the same at once, both work, and the second one finds that it is there. So nobody waits for a
//! lock whose owner has crashed.

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const MEGABYTES: u64 = 2000;
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// In every entry: written when it is used, so that its age is known.
const USED: &str = "used";
/// What is being deleted starts with this.
const TRASH: &str = "gone-";
/// In the entry of a program: the files it was built from, one in each line.
const FROM: &str = "from";
/// What else is in the folder and can be made again.
/// `zig` is what zig keeps, `try` is where Scepter finds out whether a C compiler works.
const OTHERS: [&str; 5] = ["gpu", "evolve", "tidied", "zig", "try"];
/// And what stays when it is cleaned: the kernels that `scepter tune --evolve` found, which took minutes, what was said already, and
/// which C compilers work.
const KEPT: [&str; 3] = ["evolved-kernels.txt", "old-folders-said", "compilers"];
/// The mark of a cache (https://bford.info/cachedir/): programs for backups know it too.
const MARK: (&str, &str) = (
    "CACHEDIR.TAG",
    "Signature: 8a477f597d28d172789f06886806bc55\n# Finished builds of Scepter. All of it can be deleted: `scepter clean`.\n",
);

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
        return local.join("Scepter").join("cache");
    }
    if let Some(cache) = set("XDG_CACHE_HOME").filter(|p| p.is_absolute()) {
        return cache.join("scepter");
    }
    match set("HOME") {
        Some(home) if cfg!(target_os = "macos") => home.join("Library/Caches/Scepter"),
        Some(home) => home.join(".cache").join("scepter"),
        None => env::temp_dir().join("scepter-cache"),
    }
}

/// The folder of the cache; it does not have to exist.
pub fn root() -> PathBuf {
    folder(|name| env::var(name).ok())
}

/// A short name for a text, always the same one.
pub fn name_of(text: &str) -> String {
    format!("{:016x}", crate::build::fnv1a(&[text.as_bytes()]))
}

/// Is this the folder that Scepter chose, and not one that somebody named?
fn is_usual(root: &Path) -> bool {
    root == folder(|name| env::var(name).ok().filter(|_| name != "SCEPTER_CACHE"))
}

/// Make the folder, and mark it as a cache. A folder that somebody chose gets the mark only if it is empty, or if there are builds
/// and nothing else in it. Ok(false): it has other things in it. Err: it cannot be read or written.
pub fn prepare(root: &Path) -> std::io::Result<bool> {
    fs::create_dir_all(root)?;
    if is_marked(root) {
        return Ok(true);
    }
    let (mut others, mut builds, mut all) = (0, 0, 0);
    for e in fs::read_dir(root)? {
        let e = e?;
        let name = e.file_name();
        let name = name.to_str().unwrap_or("");
        let build = is_entry(name) && e.path().join(USED).is_file();
        // The mark itself: without a text if somebody was interrupted, or that of another program.
        let mark = name == MARK.0 && e.metadata()?.len() == 0;
        let ours =
            is_entry(name) || is_trash(name) || OTHERS.contains(&name) || KEPT.contains(&name);
        all += usize::from(!mark);
        builds += usize::from(build);
        others += usize::from(!ours && !mark);
    }
    if !is_usual(root) && (others > 0 || (all > 0 && builds == 0)) {
        return Ok(false);
    }
    // In one step, so that nobody sees half of it.
    let own = root.join(format!("{}-{}", MARK.0, std::process::id()));
    fs::write(&own, MARK.1)?;
    let done = fs::rename(&own, root.join(MARK.0));
    if done.is_err() {
        let _ = fs::remove_file(&own);
    }
    // Another compiler may have been faster.
    if is_marked(root) {
        Ok(true)
    } else {
        done.map(|()| true)
    }
}

/// Is it a cache of Scepter? Other programs use the same mark, with another text behind it.
pub fn is_marked(root: &Path) -> bool {
    let text = fs::read_to_string(root.join(MARK.0)).unwrap_or_default();
    text.starts_with("Signature: 8a477f597d28d172789f06886806bc55")
        && text.contains("builds of Scepter")
}

/// Something that stays the same as long as a folder is not deleted. The folder is made if it is not there.
pub fn life(folder: &Path) -> String {
    let file = folder.join("alive");
    if let Ok(text) = fs::read_to_string(&file) {
        return text;
    }
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let new = format!("{} {:?}", std::process::id(), now.unwrap_or_default());
    let made = fs::create_dir_all(folder).and_then(|()| fs::File::create_new(&file));
    let _ = made.and_then(|mut f| f.write_all(new.as_bytes()));
    // Another one may have been faster.
    fs::read_to_string(&file).unwrap_or_default()
}

/// Remember that an entry was needed now.
pub fn touch(entry: &Path) {
    let _ = fs::write(entry.join(USED), "");
}

/// Remember which file a program was built from, for `scepter clean --project`.
pub fn built_from(entry: &Path, source: &Path) {
    // Without links and `..`: the same file has the same name, wherever somebody stands.
    let Ok(source) = fs::canonicalize(source) else {
        return;
    };
    let line = source.display().to_string();
    let file = entry.join(FROM);
    let known = fs::read_to_string(&file).unwrap_or_default();
    if !known.lines().any(|l| l == line)
        && let Ok(mut f) = fs::OpenOptions::new().append(true).create(true).open(file)
    {
        let _ = f.write_all(format!("{line}\n").as_bytes());
    }
}

/// A folder in an entry that belongs to this compiler alone. If it is interrupted, `tidy` removes it a day later. The number of
/// the process is not enough: in two containers, or on two computers with one home folder, it can be the same.
pub fn own_folder(entry: &Path) -> std::io::Result<PathBuf> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH);
    let part = now.map_or(0, |d| d.subsec_nanos());
    // Somebody may empty the cache between the two steps, and then once more.
    for wait in 1..10 {
        if fs::create_dir_all(entry).is_ok()
            && let Ok(own) = first_free(entry, part)
        {
            return Ok(own);
        }
        std::thread::sleep(Duration::from_millis(wait));
    }
    fs::create_dir_all(entry)?;
    first_free(entry, part)
}

fn first_free(entry: &Path, start: u32) -> std::io::Result<PathBuf> {
    for part in start..start + 100 {
        let own = entry.join(format!("{}-{part}", std::process::id()));
        match fs::create_dir(&own) {
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            done => return done.map(|()| own),
        }
    }
    Err(std::io::Error::other("no free name"))
}

fn is_own(name: &str) -> bool {
    let number = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    name.split_once('-')
        .is_some_and(|(a, b)| number(a) && number(b))
}

/// Give a finished file its final name. A virus scanner may hold a new program for a moment, on Windows: then again, for about two seconds.
pub fn publish(from: &Path, to: &Path) -> std::io::Result<()> {
    let waits: &[u64] = if cfg!(windows) {
        &[20, 80, 200, 500, 1200]
    } else {
        &[]
    };
    for wait in waits {
        // Somebody else was faster, or the cache was emptied: waiting does not help.
        if fs::rename(from, to).is_ok() || to.is_file() || !from.is_file() {
            break;
        }
        std::thread::sleep(Duration::from_millis(*wait));
    }
    if to.is_file() || fs::rename(from, to).is_ok() {
        return Ok(());
    }
    fs::rename(from, to)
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

/// `gone-<something of ours>-<number>`
fn is_trash(name: &str) -> bool {
    let inside = name.strip_prefix(TRASH).and_then(|n| n.rsplit_once('-'));
    inside.is_some_and(|(what, number)| {
        (is_entry(what) || OTHERS.contains(&what))
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit())
    })
}

/// The folders and files in a folder, with their names, without links.
fn inside(folder: &Path) -> std::io::Result<Vec<(PathBuf, String)>> {
    let real = |e: &fs::DirEntry| e.file_type().is_ok_and(|t| !t.is_symlink());
    Ok(fs::read_dir(folder)?
        .flatten()
        .filter(real)
        .filter_map(|e| Some((e.path(), e.file_name().to_str()?.to_string())))
        .collect())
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
    if !is_marked(root) {
        return;
    }
    let stamp = root.join("tidied");
    let last = fs::metadata(&stamp).and_then(|m| m.modified()).ok();
    let recent = |t: SystemTime| t.elapsed().is_ok_and(|e| e < DAY / 144);
    if last.is_some_and(recent) || fs::write(&stamp, "").is_err() {
        return;
    }
    tidy_now(root);
}

/// How large all of it may become, in bytes.
pub fn most() -> u64 {
    let set = env::var("SCEPTER_CACHE_MB").ok();
    set.and_then(|v| v.trim().parse().ok())
        .unwrap_or(MEGABYTES)
        .saturating_mul(1_000_000)
}

/// Folders of compilers that were interrupted more than a day ago.
fn leftovers(entry: &Path) -> Vec<PathBuf> {
    let abandoned = |path: &Path| {
        let info = fs::metadata(path).ok().filter(fs::Metadata::is_dir);
        let changed = info.and_then(|m| m.modified().ok());
        changed.is_some_and(|t| t.elapsed().is_ok_and(|e| e > DAY))
    };
    let all = inside(entry).unwrap_or_default().into_iter();
    all.filter(|(path, name)| is_own(name) && abandoned(path))
        .map(|(path, _)| path)
        .collect()
}

fn tidy_now(root: &Path) {
    // zig keeps what it compiled a second time, and never deletes anything. Whoever uses it right now notices that (`life`).
    let zig = root.join("zig");
    if size_of(&zig) > most() / 4 {
        Cleaned::default().take(&zig, "zig");
    }
    let mut entries = Vec::new();
    for (path, name) in inside(root).unwrap_or_default() {
        if is_trash(&name) {
            let _ = fs::remove_dir_all(path); // somebody was interrupted
        } else if is_entry(&name)
            && let Some(used) = age(&path)
        {
            for old in leftovers(&path) {
                let _ = fs::remove_dir_all(old);
            }
            let bytes = size_of(&path);
            entries.push(Entry { path, used, bytes });
        }
    }
    for (path, seen) in choose(entries, SystemTime::now(), most()) {
        remove(&path, seen);
    }
}

/// What `scepter clean` did.
#[derive(Debug, Default, PartialEq)]
pub struct Cleaned {
    pub entries: usize,
    pub bytes: u64,
    /// What could not be deleted, and why, for one of them.
    pub left: usize,
    pub why: String,
    waited: Duration,
}

impl Cleaned {
    /// On Windows, a virus scanner may hold a file for a moment, above all a program that has just run. So again, but for all files
    /// together not longer than two seconds: a program that is running stays.
    fn patiently(&mut self, act: impl Fn() -> std::io::Result<()>) -> std::io::Result<()> {
        let step = Duration::from_millis(50);
        loop {
            match act() {
                Err(e)
                    if cfg!(windows)
                        && e.kind() != std::io::ErrorKind::NotFound
                        && self.waited < 40 * step =>
                {
                    std::thread::sleep(step);
                    self.waited += step;
                }
                done => return done,
            }
        }
    }

    /// Delete one thing. Under another name first, as in `remove`.
    fn take(&mut self, path: &Path, name: &str) {
        let info = fs::symlink_metadata(path);
        let is_dir = info.as_ref().is_ok_and(fs::Metadata::is_dir);
        let bytes = if is_dir {
            size_of(path)
        } else {
            info.map_or(0, |m| m.len())
        };
        let mut gone = path.to_path_buf();
        if !is_trash(name) {
            gone = path.with_file_name(format!("{TRASH}{name}-{}", std::process::id()));
            if let Err(e) = self.patiently(|| fs::rename(path, &gone)) {
                return self.failed(path, &e);
            }
        }
        let removed = self.patiently(|| {
            if is_dir {
                fs::remove_dir_all(&gone)
            } else {
                fs::remove_file(&gone)
            }
        });
        if let Err(e) = removed {
            return self.failed(&gone, &e); // the next `tidy` tries again
        }
        self.entries += 1;
        self.bytes += bytes;
    }

    fn failed(&mut self, path: &Path, e: &std::io::Error) {
        if fs::symlink_metadata(path).is_ok() {
            self.left += 1;
            self.why = e.to_string();
        }
    }
}

/// Delete everything that Scepter put into a folder and that can be made again. Nothing else is touched. Err: it cannot be read.
pub fn clean(root: &Path) -> std::io::Result<Cleaned> {
    let mut done = Cleaned::default();
    for (path, name) in inside(root)? {
        match name.as_str() {
            // Somebody may have a folder with such a name: only what we put there.
            "gpu" => {
                for (file, name) in inside(&path).unwrap_or_default() {
                    if name.ends_with(".bin") && file.is_file() {
                        done.take(&file, &name);
                    }
                }
                let _ = fs::remove_dir(&path); // if it is empty
            }
            "evolve" if !path.join("evolve.scep").is_file() => {}
            _ if is_entry(&name) || is_trash(&name) || OTHERS.contains(&name.as_str()) => {
                done.take(&path, &name);
            }
            _ => {}
        }
    }
    Ok(done)
}

/// Is `file` in `folder`, or below it?
fn is_below(file: &str, folder: &Path) -> bool {
    if cfg!(windows) {
        let small = |t: &str| PathBuf::from(t.to_lowercase());
        return small(file).starts_with(small(&folder.display().to_string()));
    }
    Path::new(file).starts_with(folder)
}

/// Delete the programs that were built from files in a folder or below it. An entry that a program elsewhere has too stays.
pub fn clean_project(root: &Path, folder: &Path) -> std::io::Result<Cleaned> {
    let folder = fs::canonicalize(folder)?;
    let mut done = Cleaned::default();
    for (path, name) in inside(root)? {
        let from = path.join(FROM);
        let Some(text) = is_entry(&name)
            .then(|| fs::read_to_string(&from).ok())
            .flatten()
        else {
            continue;
        };
        let others: Vec<&str> = text.lines().filter(|l| !is_below(l, &folder)).collect();
        if others.is_empty() {
            done.take(&path, &name);
        } else if others.len() < text.lines().count() {
            let _ = fs::write(&from, others.join("\n") + "\n");
        }
    }
    Ok(done)
}

/// What is in the cache: how many and how many bytes.
#[derive(Debug, Default, PartialEq)]
pub struct Contents {
    pub programs: (usize, u64),
    pub runtime: (usize, u64),
    pub others: u64,
    pub oldest: Option<Duration>,
}

pub fn contents(root: &Path) -> std::io::Result<Contents> {
    let mut c = Contents::default();
    for (path, name) in inside(root)? {
        let is_dir = path.is_dir();
        let bytes = match is_dir {
            true => size_of(&path),
            false => fs::metadata(&path).map_or(0, |m| m.len()),
        };
        if !is_entry(&name) {
            // What somebody else keeps there does not count.
            let ours = OTHERS.contains(&name.as_str()) || KEPT.contains(&name.as_str());
            c.others += if ours || is_trash(&name) { bytes } else { 0 };
            continue;
        }
        let kind = if name.starts_with("rt-") {
            &mut c.runtime
        } else {
            &mut c.programs
        };
        *kind = (kind.0 + 1, kind.1 + bytes);
        let age = age(&path).and_then(|t| t.elapsed().ok());
        c.oldest = c.oldest.max(age);
    }
    Ok(c)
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
            Path::new("local").join("Scepter").join("cache")
        } else if cfg!(target_os = "macos") {
            Path::new("home").join("Library/Caches/Scepter")
        } else {
            Path::new("home").join(".cache").join("scepter")
        };
        assert_eq!(folder(with(&all)), want);
        assert_eq!(folder(with(&[])), env::temp_dir().join("scepter-cache"));
    }

    #[test]
    fn only_entries_are_ever_deleted() {
        assert!(is_entry("0123456789abcdef") && is_entry("rt-0123456789abcdef"));
        for name in [
            "gone-0123456789abcdef-7",
            "gone-rt-0123456789abcdef-7",
            "gone-gpu-7",
        ] {
            assert!(is_trash(name), "{name}");
        }
        for name in [
            "gone-fishing",
            "gone-fishing-2026",
            "gone-0123456789abcdef-",
            "gone-gpu",
        ] {
            assert!(!is_trash(name), "{name}");
        }
        assert!(is_own("4242-17") && !is_own("4242") && !is_own("2026-notes") && !is_own("-1"));
        for other in [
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

    /// A cache with these entries, each with a program of 1,000 bytes that was built from these files.
    fn cache(name: &str, entries: &[(&str, &[&Path])]) -> PathBuf {
        let root = env::temp_dir().join(format!("scepter {name} {}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        for (entry, from) in entries {
            let entry = root.join(entry);
            fs::create_dir_all(&entry).unwrap();
            fs::write(entry.join("prog"), [0u8; 1000]).unwrap();
            touch(&entry);
            from.iter().for_each(|f| built_from(&entry, f));
        }
        root
    }

    fn names(folder: &Path) -> Vec<String> {
        let mut all: Vec<_> = inside(folder)
            .unwrap()
            .into_iter()
            .map(|(_, n)| n)
            .collect();
        all.sort();
        all
    }

    /// A link to a folder. On Windows, only junctions need no special rights.
    fn link(to: &Path, at: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
        #[cfg(windows)]
        {
            let mut c = std::process::Command::new("cmd");
            c.args(["/C", "mklink", "/J"]).arg(at).arg(to);
            assert!(c.output().unwrap().status.success());
        }
    }

    #[test]
    fn a_project_has_only_its_own_programs() {
        let base = env::temp_dir().join(format!("scepter projects {}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let (mine, other) = (base.join("mine"), base.join("mine too"));
        fs::create_dir_all(mine.join("in")).unwrap();
        fs::create_dir_all(&other).unwrap();
        let (a, deep, b) = (
            mine.join("a.scep"),
            mine.join("in/a.scep"),
            other.join("a.scep"),
        );
        for file in [&a, &deep, &b] {
            fs::write(file, "").unwrap();
        }
        // The same file, seen from another folder.
        let around = other.join("..").join("mine").join("a.scep");
        let [one, both, theirs, runtime] = [
            "0000000000000001",
            "0000000000000002",
            "0000000000000003",
            "rt-0000000000000004",
        ];
        let root = cache(
            "project",
            &[
                (one, &[&a, &deep, &around]),
                (both, &[&around, &b]),
                (theirs, &[&b]),
                (runtime, &[]),
            ],
        );
        // The same file twice is one line.
        let from = |entry: &str| fs::read_to_string(root.join(entry).join(FROM)).unwrap();
        assert_eq!(from(one).lines().count(), 2);
        let done = clean_project(&root, &other.join("..").join("mine")).unwrap();
        assert_eq!((done.entries, done.left), (1, 0));
        assert!(done.bytes >= 1000);
        assert_eq!(names(&root), [both, theirs, runtime]);
        // The program that both have stays, and belongs to the other one alone from now on.
        assert_eq!(from(both), from(theirs));
        assert_eq!(clean_project(&root, &mine).unwrap().entries, 0);
        assert!(clean_project(&root, &base.join("nowhere")).is_err());
        fs::remove_dir_all(&root).unwrap();
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn clean_takes_what_scepter_made_and_nothing_else() {
        let root = cache(
            "clean",
            &[("0000000000000001", &[]), ("rt-0000000000000002", &[])],
        );
        let far = cache("clean far", &[("0000000000000009", &[])]);
        fs::create_dir_all(far.join("4242-1")).unwrap();
        for folder in [
            "gone-0000000000000003-7",
            "gpu",
            "evolve",
            "my photos",
            "gone-fishing",
        ] {
            fs::create_dir_all(root.join(folder)).unwrap();
        }
        for file in [
            "tidied",
            "evolved-kernels.txt",
            "gpu/pipelines.bin",
            "gpu/mine.txt",
            "evolve/darwin.txt",
            "my photos/cat.jpg",
        ] {
            fs::write(root.join(file), [0u8; 10]).unwrap();
        }
        link(&far, &root.join("0000000000000005"));
        let c = contents(&root).unwrap();
        assert_eq!(
            (c.programs, c.runtime, c.others),
            ((1, 1000), (1, 1000), 50)
        );
        let done = clean(&root).unwrap();
        assert_eq!((done.entries, done.bytes, done.left), (5, 2020, 0));
        assert_eq!(
            names(&root),
            [
                "evolve",
                "evolved-kernels.txt",
                "gone-fishing",
                "gpu",
                "my photos"
            ]
        );
        assert!(root.join("my photos/cat.jpg").exists());
        assert_eq!(names(&root.join("gpu")), ["mine.txt"]);
        // The link and what it leads to are not ours.
        assert!(root.join("0000000000000005/0000000000000009/prog").exists());
        assert!(clean(&root.join("nowhere")).is_err() && contents(&root.join("nowhere")).is_err());
        fs::remove_dir_all(&root).unwrap();
        fs::remove_dir_all(&far).unwrap();
    }

    /// A virus scanner opens a new program before anybody else can.
    #[cfg(windows)]
    #[test]
    fn a_file_that_somebody_holds_for_a_moment_is_cleaned() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = cache("held clean", &[("0123456789abcdef", &[])]);
        let file = root.join("0123456789abcdef").join("prog.exe");
        fs::write(&file, "x").unwrap();
        let mut how = fs::OpenOptions::new();
        let held = how.read(true).share_mode(0).open(&file).unwrap();
        let scanner = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        let done = clean(&root).unwrap();
        scanner.join().unwrap();
        assert_eq!((done.entries, done.left), (1, 0), "{}", done.why);
        fs::remove_dir_all(&root).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn a_file_that_somebody_holds_for_a_moment_is_published() {
        use std::os::windows::fs::OpenOptionsExt;
        let root = cache("publish", &[("0000000000000001", &[])]);
        let (from, to) = (root.join("0000000000000001/prog"), root.join("prog"));
        let held = fs::OpenOptions::new().read(true).share_mode(1).open(&from);
        let held = held.unwrap();
        assert!(fs::rename(&from, &to).is_err());
        let scanner = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            drop(held);
        });
        publish(&from, &to).unwrap();
        scanner.join().unwrap();
        assert!(to.is_file() && !from.exists());
        // What is not there does not become there by waiting.
        let start = SystemTime::now();
        assert!(publish(&from, &root.join("other")).is_err());
        assert!(start.elapsed().unwrap() < Duration::from_secs(1));
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_folder_of_its_own_while_somebody_empties_the_cache() {
        let root = cache("own", &[("0000000000000001", &[])]);
        let entry = root.join("0000000000000001");
        let stop = std::sync::atomic::AtomicBool::new(false);
        let order = std::sync::atomic::Ordering::Relaxed;
        std::thread::scope(|s| {
            s.spawn(|| {
                let mut n = 0;
                while !stop.load(order) {
                    n += 1;
                    let _ = fs::rename(&entry, root.join(format!("gone-0000000000000001-{n}")));
                }
            });
            let failed = (0..500).filter(|_| own_folder(&entry).is_err()).count();
            stop.store(true, order);
            assert_eq!(failed, 0);
        });
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn only_a_folder_of_our_own_gets_the_mark() {
        let entry: &[(&str, &[&Path])] = &[("0000000000000001", &[])];
        let root = cache("mark", &[]);
        assert!(prepare(&root).unwrap() && is_marked(&root)); // makes it
        let old = cache("mark old", entry);
        fs::write(old.join("evolved-kernels.txt"), "").unwrap();
        fs::write(old.join(MARK.0), "").unwrap(); // the disk was full
        assert!(prepare(&old).unwrap() && is_marked(&old)); // as v0.5 left it
        assert_eq!(names(&old).len(), 3); // no other file is left behind

        // Somebody's own things, whatever they are called, and the cache of another program.
        let theirs = cache("mark theirs", entry);
        fs::write(theirs.join("thesis.txt"), "").unwrap();
        let named = cache("mark named", &[]);
        fs::create_dir_all(named.join("gpu")).unwrap();
        let cargo = cache("mark cargo", entry);
        let foreign = MARK.1.replace("Scepter", "cargo");
        fs::write(cargo.join(MARK.0), &foreign).unwrap();
        for folder in [&theirs, &named, &cargo] {
            assert!(
                !prepare(folder).unwrap() && !is_marked(folder),
                "{folder:?}"
            );
        }
        assert_eq!(fs::read_to_string(cargo.join(MARK.0)).unwrap(), foreign);
        fs::write(root.join("file"), "").unwrap();
        assert!(prepare(&root.join("file")).is_err());
        for folder in [root, old, theirs, named, cargo] {
            fs::remove_dir_all(folder).unwrap();
        }
    }

    #[test]
    fn what_an_interrupted_compiler_left_goes_after_a_day() {
        let root = cache("crash", &[("0000000000000001", &[])]);
        let entry = root.join("0000000000000001");
        let own = own_folder(&entry).unwrap();
        // Never the same one twice, even if the number and the time are the same.
        assert_ne!(own, own_folder(&entry).unwrap());
        assert_ne!(
            first_free(&entry, 5).unwrap(),
            first_free(&entry, 5).unwrap()
        );
        let (old, far) = (entry.join("4242-1"), root.join("far"));
        for folder in [&old, &far.join("4243-1")] {
            fs::create_dir_all(folder).unwrap();
        }
        assert_eq!(leftovers(&entry), Vec::<PathBuf>::new()); // somebody may be working there
        let yesterday = SystemTime::now() - DAY - DAY / 24;
        let mut open = fs::OpenOptions::new();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            open.write(true).custom_flags(0x0200_0000); // a folder can only be opened with this one
        }
        #[cfg(not(windows))]
        open.read(true);
        for folder in [&old, &far.join("4243-1")] {
            open.open(folder).unwrap().set_modified(yesterday).unwrap();
        }
        link(&far, &root.join("0000000000000002"));
        assert_eq!(leftovers(&entry), std::slice::from_ref(&old));
        tidy_now(&root);
        assert!(!old.exists() && own.exists() && entry.join("prog").exists());
        assert!(far.join("4243-1").exists()); // behind a link
        fs::remove_dir_all(&root).unwrap();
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
        // In a folder without the mark, nothing goes by itself.
        fs::create_dir_all(root.join("gone-0123456789abcdef-7")).unwrap();
        tidy(&root);
        assert!(root.join("gone-0123456789abcdef-7").exists());
        fs::write(root.join(MARK.0), MARK.1).unwrap();
        // Leftovers go, and nothing else does.
        fs::create_dir_all(root.join("my photos")).unwrap();
        tidy(&root);
        assert!(!root.join("gone-0123456789abcdef-7").exists() && root.join("my photos").exists());
        fs::create_dir_all(root.join("gone-0123456789abcdef-8")).unwrap();
        tidy(&root); // it was tidied a moment ago
        assert!(root.join("gone-0123456789abcdef-8").exists());
        fs::remove_dir_all(&root).unwrap();
    }
}
