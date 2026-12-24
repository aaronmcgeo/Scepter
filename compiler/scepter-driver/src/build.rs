//! From generated C to an executable: write the files, call the C compiler, cache the result.
//!
//! Everything lives in `.scepter-build/<hash>/` (ignored by git). The hash covers the generated C,
//! the runtime, the compiler version, the C compiler and every flag, so an unchanged program is not
//! rebuilt, and a changed anything is.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use scepter_codegen_c::{GPU_FILES, RUNTIME_C, RUNTIME_H, TENSOR_FILES, runtime_text};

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

/// What a program with tensors is linked with.
pub struct Tensors {
    /// `kernels.c`: the program's fused kernels.
    pub kernels: Option<String>,
    /// The program chooses a device: build it with the GPU back end.
    pub gpu: bool,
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
    tensors: Option<&Tensors>,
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
    // `-flto` changes what the objects contain, so it belongs to both steps; choosing the linker is
    // only about the last one, and clang rejects it as unused when it just compiles (-Werror).
    let mut link_flags: Vec<String> = Vec::new();
    if lto {
        flags.push("-flto".to_string());
        link_flags.push("-fuse-ld=lld".to_string());
    }
    let cc_id = cc.describe();
    if tensors.is_some_and(|t| t.gpu) {
        // Programs keep the compiled shaders here between runs, if the folder is there.
        let _ = fs::create_dir_all(".scepter-build/gpu");
    }
    let header = runtime_text("scepter_rt.h", RUNTIME_H);
    let runtime = runtime_text("scepter_rt.c", RUNTIME_C);
    let gpu = tensors.is_some_and(|t| t.gpu);
    let tensor_text: Vec<_> = TENSOR_FILES
        .iter()
        .chain(if gpu { GPU_FILES } else { &[] })
        .map(|&(name, text)| (name, runtime_text(name, text)))
        .collect();
    let tensor_files: Vec<(&str, &str)> = tensor_text.iter().map(|(n, t)| (*n, &**t)).collect();
    let mut parts: Vec<&[u8]> = Vec::new();
    for (name, text) in sources {
        parts.push(name.as_bytes());
        parts.push(text.as_bytes());
    }
    if let Some(t) = tensors {
        parts.push(t.kernels.as_deref().unwrap_or("").as_bytes());
        parts.extend(tensor_files.iter().map(|(_, text)| text.as_bytes()));
    }
    parts.extend([
        header.as_bytes(),
        runtime.as_bytes(),
        version.as_bytes(),
        cc_id.as_bytes(),
    ]);
    let flag_text = [flags.join(" "), link_flags.join(" ")].join(" ");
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
    let common = [
        "-std=c11",
        "-Wall",
        "-Wextra",
        "-Werror",
        "-ffp-contract=off",
        // A user function that calls itself forever is a valid program (it ends in E0504 at run
        // time); the C compiler's warning about it is about the user's code.
        "-Wno-infinite-recursion",
        // `vec[f32, 8]` is passed and returned as a 32-byte vector, which a compiler without AVX
        // warns about: the calling convention for it differs between compiler versions. Every part
        // of a program is compiled here, with these same flags, so they always agree.
        "-Wno-psabi",
    ];
    let args: Vec<&str> = common
        .into_iter()
        .chain(flags.iter().map(String::as_str))
        .collect();
    let rt = ("scepter_rt.h", &*header);
    let mut objects = vec![object(
        cc,
        &cc_id,
        ("scepter_rt.c", &*runtime),
        &[rt],
        &args,
        verbose,
    )?];
    let mut headers = vec![rt];
    if let Some(t) = tensors {
        headers.extend(tensor_files.iter().filter(|f| f.0.ends_with(".h")));
        // The tensor runtime and the kernels are always optimized: a debug build checks the program,
        // not the arithmetic loops.
        let mut fast = args.clone();
        fast.extend([
            "-O3",
            "-g0",
            "-ffp-contract=fast",
            "-fno-math-errno",
            "-fno-trapping-math",
            "-fwrapv",
        ]);
        if cc.kind != CcKind::ZigCc {
            fast.push("-march=native");
        }
        if cfg!(windows) && cc.kind == CcKind::Gcc {
            fast.push("-Wa,-muse-unaligned-vector-move");
        }
        if gpu {
            fast.push("-DSCT_GPU_BACKEND");
        }
        let code = tensor_files.iter().filter(|f| f.0.ends_with(".c")).copied();
        for file in code.chain(t.kernels.as_deref().map(|k| ("kernels.c", k))) {
            objects.push(object(cc, &cc_id, file, &headers, &fast, verbose)?);
        }
    }
    for (name, text) in sources.iter().chain(&headers) {
        fs::write(dir.join(name), text).map_err(|e| format!("cannot write {name}: {e}"))?;
    }

    let mut cmd = cc.command();
    cmd.args(&args);
    if cc.kind == CcKind::Gcc {
        // Once gcc has inlined a text of a known length into the copying of any text (`sct_copy`), it warns about
        // the branches for other lengths, which cannot be reached. In the runtime itself these warnings stay.
        cmd.args([
            "-Wno-array-bounds",
            "-Wno-stringop-overflow",
            "-Wno-stringop-overread",
        ]);
    }
    cmd.args(&link_flags);
    cmd.arg("-I").arg(&dir);
    for (name, _) in sources {
        cmd.arg(dir.join(name));
    }
    cmd.args(&objects);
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
            if gpu {
                cmd.arg("-ldl"); // the Vulkan driver is loaded at run time
            }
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

/// A C file compiled with these flags. The runtime is the same for every program, so its objects are
/// built once and kept next to the programs.
fn object(
    cc: &CCompiler,
    cc_id: &str,
    (name, text): (&str, &str),
    headers: &[(&str, &str)],
    args: &[&str],
    verbose: bool,
) -> Result<PathBuf, String> {
    let flags = args.join(" ");
    let mut parts = vec![text.as_bytes(), cc_id.as_bytes(), flags.as_bytes()];
    parts.extend(headers.iter().map(|(_, h)| h.as_bytes()));
    let hash = fnv1a(&parts);
    let dir = Path::new(".scepter-build").join(format!("rt-{hash:016x}"));
    let file = format!("{}.o", name.trim_end_matches(".c"));
    let object = dir.join(&file);
    if object.is_file() {
        return Ok(object);
    }
    // Several compilers may get here at once: each writes files of its own, and the rename is the
    // moment the object exists.
    let own = dir.join(std::process::id().to_string());
    fs::create_dir_all(&own).map_err(|e| format!("cannot create {}: {e}", own.display()))?;
    for (name, text) in headers.iter().chain([&(name, text)]) {
        fs::write(own.join(name), text).map_err(|e| format!("cannot write {name}: {e}"))?;
    }
    let mut cmd = cc.command();
    cmd.args(args).arg("-c").arg(own.join(name));
    cmd.arg("-o").arg(own.join(&file));
    if verbose {
        eprintln!("scepter: {cmd:?}");
    }
    let output = run_quiet(&mut cmd)?;
    if !output.status.success() {
        return Err(format!(
            "the C compiler rejected {name} (a compiler bug). Output:
{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    if fs::rename(own.join(&file), &object).is_err() && !object.is_file() {
        return Err(format!("cannot write {}", object.display()));
    }
    let _ = fs::remove_dir_all(&own);
    Ok(object)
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
