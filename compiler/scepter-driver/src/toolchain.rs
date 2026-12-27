//! The C compiler that Scepter fetches when the computer has none: `zig cc`, which is clang with everything that belongs to it.
//!
//! One version, from ziglang.org, with its checksum in here. It is kept in a folder of the user (`home`), and fetched once: a
//! download that was interrupted goes on where it stopped. Nothing needs an administrator.
//!
//! On Windows the first link with zig takes a minute, because zig builds the libraries of MinGW then. The archives of Scepter
//! contain them (`link_set`), and then only a tenth of zig's files is needed.

use std::env;
use std::fs;
use std::io::{self, BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use sha2::{Digest, Sha256};

pub const VERSION: &str = "0.17.1";
/// Written last: without it, something is missing. What it says: `small` or `full`.
const COMPLETE: &str = "complete";

struct Package {
    /// As in the names of zig's archives.
    system: &'static str,
    sha256: &'static str,
    bytes: u64,
}

/// https://ziglang.org/download/index.json
const PACKAGES: [Package; 6] = [
    Package {
        system: "x86_64-windows",
        sha256: "b03f477a1943673e02aca0f570e8030dffd536ce1f45cbc4d3326ec31159562e",
        bytes: 100_343_666,
    },
    Package {
        system: "aarch64-windows",
        sha256: "4789895bdb1e312a2ea73b2a7c0a0cc8d2ab62ba6976e834a7c54cf443377c15",
        bytes: 96_063_469,
    },
    Package {
        system: "x86_64-linux",
        sha256: "3581863e3cbcfd0fce0efc682ce7e9e93da96668a977791d356a26d2a7e9b17a",
        bytes: 57_411_036,
    },
    Package {
        system: "aarch64-linux",
        sha256: "a1546d5646eb184437918d6635ca6b762a0e889eac09cef720ee7a1ed3fe7795",
        bytes: 52_977_364,
    },
    Package {
        system: "x86_64-macos",
        sha256: "9af07b20319fbd0c92ee46ad23e81d6a782b1aaea2cfb8dcbff35f1d2c7ddbb7",
        bytes: 59_496_824,
    },
    Package {
        system: "aarch64-macos",
        sha256: "75f1bc7a1e9852f17ec9a0c1895f767c4ec56d46bc8a834920eece1d0359dd8d",
        bytes: 54_001_240,
    },
];

impl Package {
    fn here() -> Option<&'static Package> {
        let system = format!("{}-{}", env::consts::ARCH, env::consts::OS);
        PACKAGES.iter().find(|p| p.system == system)
    }

    fn file(&self) -> String {
        let ending = if self.system.ends_with("windows") {
            "zip"
        } else {
            "tar.xz"
        };
        format!("zig-{}-{VERSION}.{ending}", self.system)
    }

    /// `SCEPTER_ZIG_URL` is for companies that keep a copy; the checksum stays the same.
    fn url(&self) -> String {
        let base = env::var("SCEPTER_ZIG_URL").ok().filter(|u| !u.is_empty());
        let base = base.unwrap_or_else(|| format!("https://ziglang.org/download/{VERSION}"));
        format!("{}/{}", base.trim_end_matches('/'), self.file())
    }
}

fn folder(var: impl Fn(&str) -> Option<String>) -> PathBuf {
    let set = |name: &str| {
        var(name)
            .filter(|v| !v.trim().is_empty())
            .map(PathBuf::from)
    };
    if let Some(own) = set("SCEPTER_TOOLCHAIN") {
        return own;
    }
    let below = |base: PathBuf, name: &str| base.join(name).join("toolchain");
    if cfg!(windows)
        && let Some(local) = set("LOCALAPPDATA")
    {
        return below(local, "Scepter");
    }
    let home = set("HOME");
    if cfg!(target_os = "macos")
        && let Some(home) = &home
    {
        return below(home.join("Library/Application Support"), "Scepter");
    }
    let data = set("XDG_DATA_HOME").filter(|p| p.is_absolute());
    match data.or(home.map(|h| h.join(".local/share"))) {
        Some(base) => below(base, "scepter"),
        None => env::temp_dir().join("scepter-toolchain"),
    }
}

/// Where fetched compilers are.
pub fn home() -> PathBuf {
    folder(|name| env::var(name).ok())
}

/// The libraries for linking with zig on Windows, next to `scepter.exe`: made by tools/link_set.py for the archives of a release.
pub fn link_set() -> Option<PathBuf> {
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return None;
    }
    let own = env::var_os("SCEPTER_LINK_SET").map(PathBuf::from);
    let found = own.or_else(|| {
        let exe = env::current_exe().ok()?;
        Some(exe.parent()?.parent()?.join("link/x86_64-windows-gnu"))
    })?;
    found.join("crt2.obj").is_file().then_some(found)
}

fn exe_in(folder: &Path) -> PathBuf {
    folder.join(if cfg!(windows) { "zig.exe" } else { "zig" })
}

/// The fetched compiler, if it is there and has all that is needed.
pub fn installed() -> Option<PathBuf> {
    let folder = home().join(format!("zig-{VERSION}"));
    let kind = fs::read_to_string(folder.join(COMPLETE)).ok()?;
    let enough = kind.trim() == "full" || link_set().is_some();
    let exe = exe_in(&folder);
    (enough && exe.is_file()).then_some(exe)
}

/// Fetch the compiler, or take it from an archive that somebody has downloaded. The answer is where it is. `again`: also if it
/// is there, because files of it may be missing or damaged.
pub fn fetch(archive: Option<&Path>, again: bool) -> Result<PathBuf, String> {
    let package = Package::here().ok_or_else(|| {
        format!(
            "there is no C compiler to fetch for {} on {}; install clang or gcc",
            env::consts::OS,
            env::consts::ARCH
        )
    })?;
    let home = home();
    let cannot = |e: io::Error| format!("cannot write to {}: {e}", home.display());
    fs::create_dir_all(&home).map_err(cannot)?;
    if let Some(archive) = archive {
        let sum = sha256(archive).map_err(|e| format!("cannot read {}: {e}", archive.display()))?;
        if sum != package.sha256 {
            return Err(format!(
                "{} is not {}: its SHA-256 is {sum}, and has to be {}",
                archive.display(),
                package.url(),
                package.sha256
            ));
        }
        return unpack(archive, &home, true);
    }
    let part = home.join(format!("{}.part", package.file()));
    let _lock = Lock::take(&home.join("fetching.lock")).map_err(cannot)?;
    // Somebody else may have fetched it meanwhile.
    if let Some(exe) = installed().filter(|_| !again) {
        return Ok(exe);
    }
    // The second time from the beginning: what was there may have been something else.
    for from_start in [false, true] {
        if from_start {
            let _ = fs::remove_file(&part);
        }
        if sha256(&part).ok().as_deref() != Some(package.sha256) {
            download(&package.url(), &part)?;
        }
        let sum = sha256(&part).map_err(cannot)?;
        if sum == package.sha256 {
            let exe = unpack(&part, &home, again)?;
            let _ = fs::remove_file(&part);
            return Ok(exe);
        }
    }
    let _ = fs::remove_file(&part);
    Err(format!(
        "what came from {} has another checksum than it should, so it was deleted; is there a proxy that changes it?",
        package.url()
    ))
}

/// One compiler fetches, the others wait. The system gives a lock of a file back when its owner ends, however that happens, so
/// nobody waits for one that has crashed. The file stays.
struct Lock(#[allow(dead_code)] fs::File);

impl Lock {
    fn take(path: &Path) -> io::Result<Lock> {
        let mut how = fs::OpenOptions::new();
        let file = how.create(true).truncate(false).write(true).open(path)?;
        if let Err(fs::TryLockError::WouldBlock) = file.try_lock() {
            eprintln!("scepter: another Scepter is fetching the C compiler; waiting for it");
            // Some file systems of other computers have no locks. Then two may fetch at once, and the checksum decides.
            let _ = file.lock();
        }
        Ok(Lock(file))
    }
}

/// curl is part of Windows since 2018 and of macOS, and it knows the proxy and the certificates of the system.
pub fn curl() -> PathBuf {
    let system = env::var_os("SystemRoot").map(|r| Path::new(&r).join("System32/curl.exe"));
    system.filter(|p| p.is_file()).unwrap_or("curl".into())
}

fn download(url: &str, to: &Path) -> Result<(), String> {
    let mut c = Command::new(curl());
    c.args(["-fL", "--retry", "3", "--connect-timeout", "20", "-C", "-"]);
    // Nothing for a minute: the connection is dead, whatever it says.
    c.args(["--speed-limit", "1000", "--speed-time", "60"]);
    c.arg("--progress-bar").arg("-o").arg(to).arg(url);
    let why = match c.status() {
        Ok(s) if s.success() => return Ok(()),
        // The file is complete already, or the server cannot continue: the checksum decides.
        Ok(s) if matches!(s.code(), Some(33 | 36)) => return Ok(()),
        Ok(s) => format!("curl ended with {}", s.code().unwrap_or(-1)),
        Err(_) => {
            let mut w = Command::new("wget");
            match w.args(["-c", "-q", "-O"]).arg(to).arg(url).status() {
                Ok(s) if s.success() => return Ok(()),
                _ => "neither curl nor wget works".to_string(),
            }
        }
    };
    Err(format!(
        "cannot fetch {url} ({why}).\n  \
         Without internet: download this file somewhere else, then `scepter toolchain install --archive <file>`.\n  \
         Behind a proxy: set HTTPS_PROXY. Or install clang or gcc, and Scepter uses that."
    ))
}

fn sha256(file: &Path) -> io::Result<String> {
    let mut read = fs::File::open(file)?;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 20];
    loop {
        match read.read(&mut buffer)? {
            0 => break,
            n => hash.update(&buffer[..n]),
        }
    }
    let digest = hash.finalize();
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

/// With the libraries of `link_set`, zig only has to compile: these files are enough, 1,900 of 19,500.
fn is_needed(path: &str) -> bool {
    let folders = ["lib/include/", "lib/libc/include/any-windows-any/"];
    let files = ["zig.exe", "LICENSE", "lib/std/std.zig"];
    files.contains(&path) || folders.iter().any(|f| path.starts_with(f))
}

/// Without the first folder, and only if it stays inside: the archive has the right checksum, but this costs nothing.
fn inside(path: &Path) -> Option<String> {
    let parts: Option<Vec<&str>> = path
        .components()
        .skip(1)
        .map(|c| match c {
            Component::Normal(n) => n.to_str(),
            _ => None,
        })
        .collect();
    parts.filter(|p| !p.is_empty()).map(|p| p.join("/"))
}

fn unpack(archive: &Path, home: &Path, replace: bool) -> Result<PathBuf, String> {
    let small = link_set().is_some();
    let own = home.join(format!("zig-{VERSION}.new-{}", std::process::id()));
    let _ = fs::remove_dir_all(&own);
    let done = match is_zip(archive) {
        Ok(true) => unzip(archive, &own, small),
        Ok(false) => untar(archive, &own),
        Err(e) => Err(e),
    };
    let done = done.and_then(|()| {
        let kind = if small && cfg!(windows) {
            "small"
        } else {
            "full"
        };
        fs::write(own.join(COMPLETE), kind)?;
        let last = home.join(format!("zig-{VERSION}"));
        // One that is not complete, or has too little.
        if last.exists() && (replace || installed().is_none()) {
            fs::remove_dir_all(&last)?;
        }
        rename_patiently(&own, &last)
    });
    if let Err(e) = done {
        let _ = fs::remove_dir_all(&own);
        // Another one may have been faster.
        let other = installed().filter(|_| !replace);
        return other.ok_or_else(|| format!("cannot unpack {}: {e}", archive.display()));
    }
    installed().ok_or_else(|| "the C compiler is not complete".to_string())
}

/// A virus scanner may still look at the new files.
fn rename_patiently(from: &Path, to: &Path) -> io::Result<()> {
    for wait in [50, 200, 500, 1000, 2000] {
        if fs::rename(from, to).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(wait));
    }
    fs::rename(from, to)
}

fn is_zip(archive: &Path) -> io::Result<bool> {
    let mut start = [0; 2];
    fs::File::open(archive)?.read_exact(&mut start)?;
    Ok(&start == b"PK")
}

fn unzip(archive: &Path, to: &Path, small: bool) -> io::Result<()> {
    let file = BufReader::new(fs::File::open(archive)?);
    let mut zip = zip::ZipArchive::new(file).map_err(io::Error::other)?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(io::Error::other)?;
        let Some(name) = entry.enclosed_name().as_deref().and_then(inside) else {
            continue;
        };
        if entry.is_dir() || (small && !is_needed(&name)) {
            continue;
        }
        write_file(&mut entry, &to.join(name))?;
    }
    Ok(())
}

fn untar(archive: &Path, to: &Path) -> io::Result<()> {
    let file = BufReader::new(fs::File::open(archive)?);
    let mut tar = tar::Archive::new(lzma_rust2::XzReader::new(file, true));
    for entry in tar.entries()? {
        let mut entry = entry?;
        let Some(name) = inside(&entry.path()?) else {
            continue;
        };
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let path = to.join(name);
        write_file(&mut entry, &path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = entry.header().mode()? & 0o755;
            fs::set_permissions(&path, fs::Permissions::from_mode(mode | 0o600))?;
        }
    }
    Ok(())
}

fn write_file(from: &mut impl Read, to: &Path) -> io::Result<()> {
    if let Some(folder) = to.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut out = io::BufWriter::new(fs::File::create(to)?);
    io::copy(from, &mut out)?;
    out.flush()
}

/// `scepter toolchain install [--archive <file> | --if-needed | --again]`, for the installer and for computers without internet.
/// `if_needed`: only if there is no other one that works, or one that somebody has chosen.
pub fn install(archive: Option<&str>, if_needed: bool, again: bool) -> u8 {
    if if_needed && env::var("SCEPTER_CC").is_ok_and(|c| !c.is_empty()) {
        match crate::cc::detect(None) {
            Ok(cc) => println!("C compiler: {} (SCEPTER_CC)", cc.about_line()),
            Err(why) => println!("{why} (SCEPTER_CC)"),
        }
        return crate::EXIT_OK;
    }
    if if_needed && let Some(cc) = crate::cc::there() {
        println!("C compiler: {}", cc.about_line());
        return crate::EXIT_OK;
    }
    if archive.is_none()
        && !again
        && let Some(exe) = installed()
    {
        println!("zig {VERSION} is there already: {}", exe.display());
        return crate::EXIT_OK;
    }
    if archive.is_none() && is_forbidden() {
        println!("{FORBIDDEN}");
        return u8::from(!if_needed);
    }
    match fetch(archive.map(Path::new), again) {
        Ok(exe) => {
            println!("zig {VERSION}: {}", exe.display());
            crate::EXIT_OK
        }
        Err(why) => {
            eprintln!("error: {why}");
            1
        }
    }
}

pub const FORBIDDEN: &str = "no C compiler found that works, and SCEPTER_FETCH=0 forbids fetching one. Install clang or gcc, or set SCEPTER_CC";

pub fn is_forbidden() -> bool {
    env::var("SCEPTER_FETCH").is_ok_and(|v| v.trim() == "0")
}

/// How large the download is, for the message before it.
pub fn megabytes() -> u64 {
    Package::here().map_or(0, |p| p.bytes / 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_in_an_archive_stays_inside() {
        let ok = |p: &str| inside(Path::new(p));
        assert_eq!(ok("zig-1/lib/a.h").as_deref(), Some("lib/a.h"));
        for bad in ["zig-1", "zig-1/../../a", "zig-1/lib/../../../a"] {
            assert_eq!(ok(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_checksum_is_the_usual_one() {
        let file = env::temp_dir().join(format!("scepter sum {}", std::process::id()));
        fs::write(&file, "abc").unwrap();
        let want = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256(&file).unwrap(), want);
        fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_lock_is_waited_for_and_an_error_is_not() {
        let folder = env::temp_dir().join(format!("scepter lock {}", std::process::id()));
        // The folder is not there, so nobody can lock anything in it, however long it takes.
        assert!(Lock::take(&folder.join("a")).is_err());
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("a");
        let first = Lock::take(&path).unwrap();
        let (say, hear) = std::sync::mpsc::channel();
        let second = {
            let path = path.clone();
            std::thread::spawn(move || {
                let lock = Lock::take(&path).unwrap();
                say.send(()).unwrap();
                drop(lock);
            })
        };
        let wait = Duration::from_millis(300);
        assert!(hear.recv_timeout(wait).is_err(), "two have the lock");
        drop(first);
        hear.recv_timeout(Duration::from_secs(20)).unwrap();
        second.join().unwrap();
        // The file of one that has crashed: it is there, and nobody holds it.
        drop(Lock::take(&path).unwrap());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn every_package_has_a_checksum_and_a_size() {
        for p in &PACKAGES {
            assert!(p.sha256.len() == 64 && p.bytes > 40_000_000, "{}", p.system);
            assert!(p.url().starts_with("https://"), "{}", p.url());
        }
    }

    #[test]
    fn small_has_the_compiler_and_no_library() {
        assert!(is_needed("zig.exe") && is_needed("lib/include/stddef.h"));
        assert!(!is_needed("lib/std/fs.zig") && !is_needed("lib/libc/mingw/crt/crtexe.c"));
    }
}
