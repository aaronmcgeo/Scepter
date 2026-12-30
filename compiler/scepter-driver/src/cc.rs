//! Finding and calling the C compiler that turns the generated C into an executable.
//!
//! Detection order: `--cc`, `SCEPTER_CC`, then `clang` and `gcc` if they can really build a program (many computers have
//! one without its libraries), the zig that Scepter has fetched, another `zig`, and at last one is fetched (toolchain.rs). We
//! search `PATH` ourselves (no `which` crate).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::{cache, toolchain};

/// Which family a C compiler belongs to; decides the command line flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CcKind {
    Clang,
    Gcc,
    ZigCc,
    Msvc,
}

#[derive(Clone, Debug)]
pub struct CCompiler {
    pub kind: CcKind,
    pub path: PathBuf,
    /// What it says about itself; asked once.
    about: OnceLock<String>,
}

/// Everything that a program says, on both ways.
fn said(cmd: &mut Command) -> String {
    let text = |o: std::process::Output| [o.stderr, o.stdout].concat();
    cmd.output().map_or_else(
        |_| String::new(),
        |o| String::from_utf8_lossy(&text(o)).into_owned(),
    )
}

/// The target in the answer to `-v`.
fn target_in(text: &str) -> String {
    let line = |l: &str| Some(l.strip_prefix("Target:")?.trim().to_lowercase());
    text.lines().find_map(line).unwrap_or_default()
}

impl CCompiler {
    /// A name for `--verbose` output and for the build-cache key.
    pub fn describe(&self) -> String {
        format!("{:?} ({})", self.kind, self.path.display())
    }

    /// One line for people: the version and the place.
    pub fn about_line(&self) -> String {
        let mut lines = self.about().lines();
        let version = lines.find(|l| l.contains("version")).unwrap_or("").trim();
        format!("{version} ({})", self.path.display())
    }

    /// What `-v` says: the version, where the compiler and its libraries are, and the target.
    fn about(&self) -> &str {
        self.about.get_or_init(|| {
            // gcc says it in the language of the user otherwise.
            let mut text = said(self.command().arg("-v").env("LC_ALL", "C"));
            if self.kind == CcKind::ZigCc {
                // `zig cc` only knows the version of the clang in it.
                text += &said(Command::new(&self.path).arg("version"));
            }
            if target_in(&text).is_empty() {
                text += &format!(
                    "\nTarget: {}\n",
                    said(self.command().arg("-dumpmachine")).trim()
                );
            }
            text
        })
    }

    /// For the build cache: also changes when another version takes the place of this one.
    pub fn identity(&self) -> String {
        format!("{} {}", self.describe(), self.about())
    }

    /// The target the compiler builds for (`x86_64-w64-mingw32`, `x86_64-pc-windows-msvc`,
    /// `x86_64-linux-gnu` ...). Empty if the compiler does not say.
    pub fn target(&self) -> String {
        target_in(self.about())
    }

    /// The `"target-cpu"` and `"target-features"` attributes this compiler gives a function at
    /// `-O3 -march=native` (asked by compiling an empty function to LLVM IR), or None.
    pub fn native_attrs(&self) -> Option<String> {
        use std::io::Write;
        let mut cmd = self.command();
        cmd.args([
            "-O3",
            "-march=native",
            "-x",
            "c",
            "-",
            "-S",
            "-emit-llvm",
            "-o",
            "-",
        ]);
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        let mut child = cmd.spawn().ok()?;
        child.stdin.take()?.write_all(b"void f(void) {}\n").ok()?;
        let out = child.wait_with_output().ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        let line = text.lines().find(|l| l.starts_with("attributes #0"))?;
        // `"key"="value"`: from the opening quote of the key to the closing quote of the value.
        let pick = |key: &str| {
            let start = line.find(&format!("\"{key}\"=\""))?;
            let value = start + key.len() + 4;
            let end = value + line[value..].find('"')?;
            Some(line[start..=end].to_string())
        };
        Some(format!(
            "{} {}",
            pick("target-cpu")?,
            pick("target-features")?
        ))
    }

    /// The command to start, with any fixed leading arguments (`zig cc`).
    pub fn command(&self) -> Command {
        match self.kind {
            CcKind::ZigCc => self.zig("cc"),
            // The clang that takes the options of Microsoft's compiler takes the usual ones too, when it is asked to.
            CcKind::Clang if is_clang_cl(&self.path) => {
                let mut cmd = Command::new(&self.path);
                cmd.arg("--driver-mode=gcc");
                cmd
            }
            _ => Command::new(&self.path),
        }
    }

    /// One of the programs in zig. What it keeps goes into Scepter's cache, not next to the source.
    pub fn zig(&self, what: &str) -> Command {
        let mut cmd = Command::new(&self.path);
        let keep = cache::root().join("zig");
        cmd.arg(what);
        cmd.env("ZIG_GLOBAL_CACHE_DIR", &keep)
            .env("ZIG_LOCAL_CACHE_DIR", &keep);
        cmd
    }

    /// Changes when somebody has deleted what this compiler keeps in the cache.
    pub fn life(&self) -> String {
        match self.kind {
            CcKind::ZigCc => cache::life(&cache::root().join("zig")),
            _ => String::new(),
        }
    }

    /// Libraries that are built already, for linking with zig on Windows, where building them takes a minute.
    pub fn link_set(&self) -> Option<PathBuf> {
        (self.kind == CcKind::ZigCc)
            .then(toolchain::link_set)
            .flatten()
    }

    /// Can it build a program? A yes is remembered until the compiler changes, a no for an hour: somebody may install what
    /// was missing, or a virus scanner was in the way.
    pub fn works(&self) -> bool {
        let root = cache::root();
        let _ = cache::prepare(&root);
        let known = root.join("compilers");
        let id = cache::name_of(&self.identity());
        let before = fs::read_to_string(&known).unwrap_or_default();
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |d| d.as_secs());
        if let Some(answer) = remembered(&before, &id, now) {
            return answer;
        }
        let Some(works) = self.try_out() else {
            return true; // the cache cannot be written, and that is another problem
        };
        let answer = if works {
            "works".to_string()
        } else {
            now.to_string()
        };
        let others = before.lines().filter(|l| !l.starts_with(&id));
        let others: String = others.map(|l| format!("{l}\n")).collect();
        let _ = fs::write(&known, format!("{others}{id} {answer}\n"));
        works
    }

    fn try_out(&self) -> Option<bool> {
        let own = cache::own_folder(&cache::root().join("try")).ok()?;
        let (source, exe) = (own.join("a.c"), own.join("a.exe"));
        fs::write(&source, TRY).ok()?;
        let mut cmd = self.command();
        cmd.arg("-std=c11").arg(&source).arg("-o").arg(&exe);
        if !self.target().contains("msvc") {
            cmd.arg("-lm");
        }
        let built = cmd.output().is_ok_and(|o| o.status.success());
        let runs = built
            && Command::new(&exe)
                .output()
                .is_ok_and(|o| o.status.success());
        let _ = fs::remove_dir_all(&own);
        let _ = fs::remove_dir(own.parent()?); // if nobody else tries something right now
        Some(runs)
    }
}

/// What every program of Scepter needs from a system: headers, the C library, threads or windows.h, and whole numbers of 128 bits,
/// which compilers for 32 bits do not have.
const TRY: &str = r#"#include <math.h>
#include <stdio.h>
#ifdef _WIN32
#include <windows.h>
#else
#include <pthread.h>
#endif
int main(int c, char **v) {
    (void)v;
    unsigned __int128 wide = (unsigned __int128)c << 64;
    return wide != 0 && printf("%g", sin((double)c)) > 0 ? 0 : 1;
}
"#;

/// The answer about a compiler in the file `compilers`: `<id> works`, or `<id> <second in which it did not work>`.
fn remembered(text: &str, id: &str, now: u64) -> Option<bool> {
    let mut lines = text.lines().filter_map(|l| l.split_once(' '));
    let (_, answer) = lines.find(|(i, _)| *i == id)?;
    if answer == "works" {
        return Some(true);
    }
    let asked: u64 = answer.parse().ok()?;
    (asked <= now && now - asked < 60 * 60).then_some(false)
}

/// Forget which compilers work and which do not, so that they are tried again.
pub fn look_again() {
    let _ = fs::remove_file(cache::root().join("compilers"));
}

/// On a Mac without the tools of Xcode, these programs are there and do nothing but open a window that offers to install 1 GB.
pub fn is_door(path: &Path) -> bool {
    cfg!(target_os = "macos")
        && path.starts_with("/usr/bin")
        && !Command::new("/usr/bin/xcode-select")
            .arg("-p")
            .output()
            .is_ok_and(|o| o.status.success())
}

/// `clang-cl`, also with a version behind it.
fn is_clang_cl(path: &Path) -> bool {
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_lowercase());
    stem.is_some_and(|s| s.starts_with("clang-cl"))
}

/// Guess the family from a program name such as `clang`, `gcc-13`, `cl.exe`, `zig`.
pub fn kind_of(name: &str) -> CcKind {
    let stem = Path::new(name)
        .file_stem()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if stem.starts_with("clang") {
        CcKind::Clang
    } else if stem.starts_with("zig") {
        CcKind::ZigCc
    } else if stem == "cl" {
        CcKind::Msvc
    } else {
        // gcc, cc, x86_64-w64-mingw32-gcc ... all take gcc-style flags.
        CcKind::Gcc
    }
}

/// Look for `name` on `PATH` (trying the Windows executable extensions too).
pub fn find_on_path(name: &str) -> Option<PathBuf> {
    let direct = Path::new(name);
    if direct.components().count() > 1 {
        return direct.exists().then(|| direct.to_path_buf());
    }
    let exts: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd", ".bat", ""]
    } else {
        &[""]
    };
    let path = env::var_os("PATH")?;
    for dir in env::split_paths(&path) {
        for ext in exts {
            let candidate = dir.join(format!("{name}{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn new(kind: CcKind, path: PathBuf) -> CCompiler {
    CCompiler {
        kind,
        path,
        about: OnceLock::new(),
    }
}

/// Pick the C compiler. `requested` is the `--cc` value, if any.
pub fn detect(requested: Option<&str>) -> Result<CCompiler, String> {
    let from_env = env::var("SCEPTER_CC").ok().filter(|s| !s.is_empty());
    if let Some(name) = requested.map(str::to_string).or(from_env) {
        let path = find_on_path(&name)
            .ok_or_else(|| format!("the C compiler `{name}` was not found on PATH"))?;
        return Ok(new(kind_of(&name), path));
    }
    if let Some(cc) = there() {
        return Ok(cc);
    }
    if toolchain::is_forbidden() {
        return Err(toolchain::FORBIDDEN.to_string());
    }
    eprintln!(
        "scepter: no C compiler found that works, so zig {} is fetched once from ziglang.org ({} MB) into {}",
        toolchain::VERSION,
        toolchain::megabytes(),
        toolchain::home().display()
    );
    toolchain::fetch(None, false).map(|path| new(CcKind::ZigCc, path))
}

/// The one that is used without a wish, if there is one.
pub fn there() -> Option<CCompiler> {
    for (name, kind) in [("clang", CcKind::Clang), ("gcc", CcKind::Gcc)] {
        if let Some(path) = find_on_path(name).filter(|p| !is_door(p)) {
            let cc = new(kind, path);
            if cc.works() {
                return Some(cc);
            }
        }
    }
    let zig = toolchain::installed().or_else(|| find_on_path("zig"));
    zig.map(|path| new(CcKind::ZigCc, path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_guessed_from_the_name() {
        assert_eq!(kind_of("clang"), CcKind::Clang);
        assert_eq!(kind_of("C:/MinGW/bin/clang.exe"), CcKind::Clang);
        assert_eq!(kind_of("clang-cl.exe"), CcKind::Clang);
        assert!(is_clang_cl(Path::new("C:/LLVM/bin/clang-cl.exe")));
        assert!(!is_clang_cl(Path::new("C:/clang-cl/bin/clang.exe")));
        assert_eq!(kind_of("gcc-13"), CcKind::Gcc);
        assert_eq!(kind_of("zig.exe"), CcKind::ZigCc);
        assert_eq!(kind_of("cl.exe"), CcKind::Msvc);
        assert_eq!(kind_of("cc"), CcKind::Gcc);
    }

    #[test]
    fn a_compiler_says_what_it_is() {
        let Ok(cc) = detect(None) else { return };
        if cc.kind == CcKind::Msvc {
            return;
        }
        assert!(!cc.target().is_empty(), "{}", cc.about());
        assert!(cc.identity().contains("version"), "{}", cc.identity());
        // Another version at the same place is another compiler.
        let other = CCompiler {
            about: OnceLock::from(cc.about().replace("version", "version 99")),
            ..cc.clone()
        };
        assert_ne!(cc.identity(), other.identity());
        // Asked again, it says the same: otherwise nothing would ever be found in the cache.
        let again = detect(None).unwrap();
        assert_eq!(cc.identity(), again.identity());
        assert_eq!(
            cc.target(),
            said(cc.command().arg("-dumpmachine")).trim().to_lowercase()
        );
        assert_eq!(cc.target(), other.target());
    }

    #[test]
    fn a_compiler_without_its_libraries_does_not_count() {
        // This one is there, and it can do nothing that is asked.
        let Ok(other) = env::current_exe() else {
            return;
        };
        assert_eq!(new(CcKind::Clang, other).try_out(), Some(false));
        if let Some(cc) = there().filter(|c| c.kind != CcKind::ZigCc) {
            assert_eq!(cc.try_out(), Some(true));
        }
    }

    #[test]
    fn a_no_is_not_for_ever() {
        let text = "a works\nb 10000\nc does not work\n";
        assert_eq!(remembered(text, "a", 999_999), Some(true));
        assert_eq!(remembered(text, "b", 10_100), Some(false));
        assert_eq!(remembered(text, "b", 10_000 + 3600), None);
        assert_eq!(remembered(text, "b", 9_000), None, "the clock was wrong");
        assert_eq!(remembered(text, "c", 10_100), None);
        assert_eq!(remembered(text, "d", 10_100), None);
    }

    #[test]
    fn a_compiler_for_32_bits_is_not_enough() {
        // Only clang knows other processors; without the headers, which few systems have for them.
        let Some(path) = find_on_path("clang").filter(|p| !is_door(p)) else {
            return;
        };
        let file = env::temp_dir().join(format!("scepter 32 {}.c", std::process::id()));
        let plain: Vec<&str> = TRY.lines().filter(|l| !l.starts_with('#')).collect();
        fs::write(&file, plain.concat()).unwrap();
        let ok = |more: &[&str]| {
            let mut c = Command::new(&path);
            c.args(more)
                .args(["-w", "-Wno-implicit-function-declaration"]);
            c.arg("-fsyntax-only").arg(&file);
            c.output().is_ok_and(|o| o.status.success())
        };
        let (here, small) = (ok(&[]), ok(&["-m32"]));
        fs::remove_file(&file).unwrap();
        assert!(here && !small, "{here} {small}");
    }

    #[test]
    fn a_missing_compiler_is_an_error() {
        let err = detect(Some("definitely-not-a-compiler-xyz")).unwrap_err();
        assert!(err.contains("not found"));
    }
}
