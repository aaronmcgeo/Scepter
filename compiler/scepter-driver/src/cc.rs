//! Finding and calling the C compiler that turns the generated C into an executable.
//!
//! Detection order (Phase 2 prompt, section 3): `--cc`, `SCEPTER_CC`, `clang`, `gcc`, `zig cc`,
//! `cl`. We search `PATH` ourselves (no `which` crate) and only check that the file exists.

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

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
        let mut cmd = Command::new(&self.path);
        if self.kind == CcKind::ZigCc {
            cmd.arg("cc");
        }
        cmd
    }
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

/// Pick the C compiler. `requested` is the `--cc` value, if any.
pub fn detect(requested: Option<&str>) -> Result<CCompiler, String> {
    let from_env = env::var("SCEPTER_CC").ok().filter(|s| !s.is_empty());
    if let Some(name) = requested.map(str::to_string).or(from_env) {
        let path = find_on_path(&name)
            .ok_or_else(|| format!("the C compiler `{name}` was not found on PATH"))?;
        return Ok(CCompiler {
            kind: kind_of(&name),
            path,
            about: OnceLock::new(),
        });
    }
    for (name, kind) in [
        ("clang", CcKind::Clang),
        ("gcc", CcKind::Gcc),
        ("zig", CcKind::ZigCc),
        ("cl", CcKind::Msvc),
    ] {
        if let Some(path) = find_on_path(name) {
            return Ok(CCompiler {
                kind,
                path,
                about: OnceLock::new(),
            });
        }
    }
    Err(
        "no C compiler found. Install clang or gcc (or set SCEPTER_CC), \
         e.g. on Windows: winget install -e --id zig.zig"
            .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_are_guessed_from_the_name() {
        assert_eq!(kind_of("clang"), CcKind::Clang);
        assert_eq!(kind_of("C:/MinGW/bin/clang.exe"), CcKind::Clang);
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
    fn a_missing_compiler_is_an_error() {
        let err = detect(Some("definitely-not-a-compiler-xyz")).unwrap_err();
        assert!(err.contains("not found"));
    }
}
