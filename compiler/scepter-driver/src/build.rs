//! From generated C to an executable: write the files, call the C compiler, cache the result.
//!
//! Everything lives in `.scepter-build/<hash>/` (ignored by git). The hash covers the generated C,
//! the runtime, the compiler version, the C compiler and every flag, so an unchanged program is not
//! rebuilt, and a changed anything is.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use scepter_codegen_c::{RUNTIME_C, RUNTIME_H};

use crate::cc::{CCompiler, CcKind};

/// How the program is compiled by the C compiler.
#[derive(Clone, Debug, Default)]
pub struct Mode {
    /// `-O3` and wrapping integer arithmetic (bounds and division checks stay on).
    pub release: bool,
    /// Also drop the bounds and division checks (for benchmarks only).
    pub unchecked: bool,
}

impl Mode {
    /// The C compiler flags that depend on the mode.
    fn flags(&self, cc: &CCompiler) -> Vec<String> {
        let mut f: Vec<String> = Vec::new();
        if self.release {
            f.extend(["-O3", "-fwrapv", "-DSCT_RELEASE"].map(String::from));
            if cc.kind != CcKind::ZigCc {
                f.push("-march=native".to_string());
            }
            // GCC on Windows cannot align the stack to 32 bytes (GCC bug 54412): with AVX it
            // stores vectors to misaligned stack slots and crashes. Make the assembler use the
            // unaligned forms of those moves (same speed on current CPUs).
            if cfg!(windows) && cc.kind == CcKind::Gcc {
                f.push("-Wa,-muse-unaligned-vector-move".to_string());
            }
        } else {
            f.extend(["-O0", "-g"].map(String::from));
        }
        if self.unchecked {
            f.push("-DSCT_UNCHECKED".to_string());
        }
        f
    }
}

/// FNV-1a, 64 bits: a stable hash, so the cache survives rebuilding the compiler.
fn fnv1a(parts: &[&[u8]]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in parts {
        for b in *part {
            h ^= u64::from(*b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
        h ^= 0xff; // a separator, so ("ab", "c") and ("a", "bc") differ
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub fn exe_suffix() -> &'static str {
    if cfg!(windows) { ".exe" } else { "" }
}

/// The result of a build.
pub struct Built {
    pub exe: PathBuf,
    #[allow(dead_code)] // kept for diagnostics
    pub dir: PathBuf,
    /// True when the executable was already there (nothing was compiled).
    pub cached: bool,
}

/// Is `ld.lld` there, so that clang can link with link-time optimization?
pub fn have_lld() -> bool {
    // On Windows, Command adds `.exe` only to a name without an extension, and `ld.lld` has one.
    Command::new(if cfg!(windows) {
        "ld.lld.exe"
    } else {
        "ld.lld"
    })
    .arg("--version")
    .output()
    .is_ok_and(|o| o.status.success())
}

/// Compile the generated sources (with the runtime) to an executable and return its path.
/// `sources` are (file name, text): `prog.c` for the C back end, `prog.ll` and `helpers.c` for
/// the LLVM back end. `lto`: link-time optimization (clang with lld), so the helpers are inlined.
pub fn build(
    sources: &[(&str, &str)],
    cc: &CCompiler,
    mode: &Mode,
    version: &str,
    verbose: bool,
    lto: bool,
) -> Result<Built, String> {
    if cc.kind == CcKind::Msvc {
        return Err(
            "the Microsoft compiler `cl` is not supported yet; use clang, gcc or `zig cc` \
                    (set SCEPTER_CC or pass --cc)"
                .to_string(),
        );
    }
    let mut flags = mode.flags(cc);
    // Extra C flags from the environment, e.g. sanitizers in CI: SCEPTER_CFLAGS="-fsanitize=address".
    if let Ok(extra) = std::env::var("SCEPTER_CFLAGS") {
        flags.extend(extra.split_whitespace().map(String::from));
    }
    if lto {
        flags.extend(["-flto", "-fuse-ld=lld"].map(String::from));
    }
    let cc_id = cc.describe();
    let mut parts: Vec<&[u8]> = Vec::new();
    for (name, text) in sources {
        parts.push(name.as_bytes());
        parts.push(text.as_bytes());
    }
    parts.extend([
        RUNTIME_H.as_bytes(),
        RUNTIME_C.as_bytes(),
        version.as_bytes(),
        cc_id.as_bytes(),
    ]);
    let flag_text = flags.join(" ");
    parts.push(flag_text.as_bytes());
    let hash = fnv1a(&parts);
    let dir = Path::new(".scepter-build").join(format!("{hash:016x}"));
    let exe = dir.join(format!("prog{}", exe_suffix()));
    if exe.is_file() {
        if verbose {
            eprintln!("scepter: using the cached build {}", dir.display());
        }
        return Ok(Built {
            exe,
            dir,
            cached: true,
        });
    }
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let runtime = [("scepter_rt.h", RUNTIME_H), ("scepter_rt.c", RUNTIME_C)];
    for (name, text) in sources.iter().chain(runtime.iter()) {
        fs::write(dir.join(name), text).map_err(|e| format!("cannot write {name}: {e}"))?;
    }

    let mut cmd = cc.command();
    cmd.args([
        "-std=c11",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-ffp-contract=off",
    ]);
    // A user function that calls itself forever is a valid program (it ends in E0504 at run time);
    // the C compiler's warning about it is about the user's code, not about the generated code.
    cmd.arg("-Wno-infinite-recursion");
    cmd.args(&flags);
    cmd.arg("-I").arg(&dir);
    for (name, _) in sources {
        cmd.arg(dir.join(name));
    }
    cmd.arg(dir.join("scepter_rt.c"));
    cmd.arg("-o").arg(&exe);
    // Link flags depend on what the C compiler targets, not on the system the compiler runs on.
    let target = cc.target();
    if target.contains("msvc") {
        // clang for the Microsoft toolchain: the math library is part of the C runtime, and the
        // linker (lld-link) takes `/STACK:` for a bigger stack (the debug build allows 2,500 calls).
        cmd.arg("-Wl,/STACK:67108864");
    } else {
        cmd.arg("-lm");
        // MinGW: gcc says `x86_64-w64-mingw32`, clang `x86_64-w64-windows-gnu`.
        if target.contains("mingw")
            || target.contains("windows")
            || (target.is_empty() && cfg!(windows))
        {
            cmd.arg("-Wl,--stack,67108864");
        } else {
            cmd.arg("-pthread"); // the `par for` thread pool (Windows uses Win32 threads)
        }
    }
    if verbose {
        eprintln!("scepter: C compiler: {}", cc.describe());
        eprintln!("scepter: {cmd:?}");
    }
    let output = run_quiet(&mut cmd)?;
    if !output.status.success() {
        let _ = fs::remove_file(&exe);
        return Err(format!(
            "the C compiler rejected the generated code (a compiler bug). Output:\n{}{}\nThe generated file is {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
            dir.join(sources.first().map_or("prog.c", |s| s.0))
                .display()
        ));
    }
    Ok(Built {
        exe,
        dir,
        cached: false,
    })
}

fn run_quiet(cmd: &mut Command) -> Result<std::process::Output, String> {
    cmd.output()
        .map_err(|e| format!("cannot start the C compiler: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_depends_on_every_part() {
        assert_ne!(fnv1a(&[b"ab", b"c"]), fnv1a(&[b"a", b"bc"]));
        assert_eq!(fnv1a(&[b"x"]), fnv1a(&[b"x"]));
        assert_ne!(fnv1a(&[b"x"]), fnv1a(&[b"y"]));
    }
}
