//! From generated C to an executable: write the files, call the C compiler, cache the result.
//!
//! Everything lives in `<cache>/<hash>/` (cache.rs). The hash covers the generated C,
//! the runtime, the compiler version, the C compiler, every flag and what the processor can do, so an unchanged
//! program is not rebuilt, and a changed anything is.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use scepter_codegen_c::{
    DISPATCH_FILE, GPU_FILES, LEVEL_FILES, PYTHON_FILES, RUNTIME_C, RUNTIME_H, TENSOR_FILES,
    TEST_FILE, runtime_text,
};

use crate::cache;
use crate::cc::{CCompiler, CcKind};
use crate::evolve;
use crate::resource;

/// How the program is compiled by the C compiler.
#[derive(Clone, Debug, Default)]
pub struct Mode {
    /// `-O3` and wrapping integer arithmetic (bounds and division checks stay on).
    pub release: bool,
    /// With `release`: whole numbers that do not fit are still E0503.
    pub overflow: bool,
    /// Also drop the bounds and division checks (for benchmarks only).
    pub unchecked: bool,
    /// For every processor of this kind, not only for this one: the kernels are there once for each level.
    pub portable: bool,
    /// A library that Python loads, not a program.
    pub module: bool,
    /// `scepter test`.
    pub test: bool,
}

/// The levels of a portable program (runtime/tensor/sct_level.h) and the C compiler flags of each; the first one is what
/// everything but the kernels is compiled for. None: this machine has no levels.
fn levels(target: &str) -> Option<&'static [(&'static str, &'static [&'static str])]> {
    if target.starts_with("x86_64") {
        return Some(&[
            ("plain", &["-march=x86-64"]),
            ("sse42", &["-march=x86-64-v2"]),
            ("avx2", &["-march=x86-64-v3"]),
            ("avx2_vnni", &["-march=x86-64-v3", "-mavxvnni"]),
            ("avx512_vnni", &["-march=x86-64-v4", "-mavx512vnni"]),
        ]);
    }
    if target.starts_with("aarch64") || target.starts_with("arm64") {
        return Some(&[
            ("neon", &["-march=armv8-a"]),
            ("neon_dotprod", &["-march=armv8.2-a+dotprod"]),
        ]);
    }
    None
}

impl Mode {
    /// The C compiler flags that depend on the mode.
    fn flags(&self, cc: &CCompiler) -> Vec<String> {
        let mut f: Vec<String> = Vec::new();
        if cc.target().contains("msvc") {
            // The headers of Microsoft call `getenv`, `fopen` and others deprecated, for functions that only they have.
            // And all of windows.h makes `small` and other words mean something else.
            f.extend(["-D_CRT_SECURE_NO_WARNINGS", "-DWIN32_LEAN_AND_MEAN"].map(String::from));
        }
        if self.release {
            f.extend(["-O3", "-fwrapv", "-DSCT_RELEASE"].map(String::from));
            if !self.portable {
                f.push(native(cc).to_string());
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
        if self.overflow {
            f.push("-DSCT_OVERFLOW_CHECKS".to_string());
        }
        if self.unchecked {
            f.push("-DSCT_UNCHECKED".to_string());
        }
        if self.test {
            f.push("-DSCT_TEST".to_string());
        }
        if self.module {
            f.push("-DSCT_MODULE".to_string());
            let target = cc.target();
            if !(target.contains("mingw") || target.contains("windows")) {
                // Two modules in one process must not see each other's functions.
                f.extend(["-fPIC", "-fvisibility=hidden"].map(String::from));
            }
        }
        if cc.kind == CcKind::ZigCc {
            // zig turns this on for debug builds, and it needs a library of its own.
            f.push("-fno-sanitize=undefined".to_string());
            // And notes for a debugger, also with -O3. With them, its clang needs minutes for a large function, not seconds.
            if self.release {
                f.push("-g0".to_string());
            }
        }
        if cc.link_set().is_some() {
            f.push("--target=x86_64-windows-gnu".to_string());
            if !self.release {
                // zig writes the notes of Microsoft otherwise, and its linker leaves those out.
                f.push("-gdwarf-4".to_string());
            }
        }
        f
    }
}

/// The flag for all instructions that this processor has.
fn native(cc: &CCompiler) -> &'static str {
    match cc.kind {
        CcKind::ZigCc => "-mcpu=native",
        _ => "-march=native",
    }
}

/// The flags of a level, as the compiler wants them: zig has names of its own for processors.
fn level_flags(cc: &CCompiler, flags: &[&str]) -> Vec<String> {
    if cc.kind != CcKind::ZigCc {
        return flags.iter().map(ToString::to_string).collect();
    }
    let mut cpu = String::new();
    for f in flags {
        cpu += &match *f {
            "-march=x86-64" => "x86_64".to_string(),
            "-march=x86-64-v2" => "x86_64_v2".to_string(),
            "-march=x86-64-v3" => "x86_64_v3".to_string(),
            "-march=x86-64-v4" => "x86_64_v4".to_string(),
            "-march=armv8-a" => "generic".to_string(),
            "-march=armv8.2-a+dotprod" => "generic+v8_2a+dotprod".to_string(),
            more => format!("+{}", more.trim_start_matches("-m")),
        };
    }
    vec![format!("-mcpu={cpu}")]
}

/// FNV-1a, 64 bits: a stable hash, so the cache survives rebuilding the compiler.
pub fn fnv1a(parts: &[&[u8]]) -> u64 {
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

/// What makes a difference for `-march=native`: a home folder can be shared by several computers, or move to another one. On x86-64
/// everything the processor says about itself, so that nothing new can be missing here.
fn processor() -> String {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::{__cpuid, __cpuid_count};
        // Not the first ebx: it has the number of the core in it.
        let (a, b, c) = (__cpuid(1), __cpuid_count(7, 0), __cpuid_count(7, 1));
        let words = [
            a.eax,
            a.ecx,
            a.edx,
            b.ebx,
            b.ecx,
            b.edx,
            c.eax,
            c.edx,
            __cpuid(0x8000_0001).ecx,
        ];
        let avx = std::arch::is_x86_feature_detected!("avx"); // the system has to allow it, too
        format!("{words:x?} {avx}")
    }
    #[cfg(target_arch = "aarch64")]
    {
        let mut has: Vec<&str> = Vec::new();
        macro_rules! look {
            ($($name:tt)*) => { $(if std::arch::is_aarch64_feature_detected!($name) { has.push($name); })* };
        }
        look!("aes" "bf16" "dotprod" "fhm" "fp16" "i8mm" "lse" "lse2" "rcpc" "rcpc2" "sha3" "sm4" "sve" "sve2");
        // Linux also says which kind of core it is.
        let info = fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
        let part = info.lines().find(|l| l.starts_with("CPU part"));
        format!("{} {}", has.join(" "), part.unwrap_or(""))
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    String::new()
}

/// What is said about warnings of the C compiler. Whoever builds a program can do nothing about them, and the next version of a
/// compiler has new ones: they must never stop a build. Only the tests of Scepter itself (`SCEPTER_WERROR=1`, set by tasks.py and
/// in the CI) want to see them, as errors.
fn warnings() -> &'static [&'static str] {
    if std::env::var("SCEPTER_WERROR").is_ok_and(|v| v == "1") {
        &["-Wall", "-Wextra", "-Werror"]
    } else {
        &["-w"]
    }
}

pub fn exe_suffix() -> &'static str {
    if cfg!(windows) { ".exe" } else { "" }
}

/// The result of a build.
pub struct Built {
    pub exe: PathBuf,
    /// Its entry in the cache.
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

/// What the program needs besides the runtime.
#[derive(Clone, Copy, Default)]
pub struct Needs<'a> {
    pub tensors: Option<&'a Tensors>,
    pub python: bool,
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
    needs: Needs,
) -> Result<Built, String> {
    // Before anything else is in the folder: `prepare` marks only a new one.
    let _ = cache::prepare(&cache::root());
    until_nobody_disturbs(
        || cc.life(),
        || build_once(sources, cc, mode, version, verbose, lto, needs),
    )
}

/// Somebody may empty the cache at any time, also in the middle of a build: then everything is made again. Twenty times is only a
/// limit, so that this ends. `life` changes when the C compiler lost its own files, and then its complaint can be anything.
fn until_nobody_disturbs<T>(
    life: impl Fn() -> String,
    build: impl Fn() -> Result<T, String>,
) -> Result<T, String> {
    for _ in 0..20 {
        let before = life();
        match build() {
            Err(e) if e == GONE || life() != before => {}
            done => return done,
        }
    }
    build()
}

/// The error for files that were there a moment ago.
const GONE: &str = "files disappeared from the cache while they were used";

/// What went wrong with a folder: somebody emptied the cache, or something else.
fn gone(own: &std::path::Path, why: String) -> String {
    if own.is_dir() { why } else { GONE.to_string() }
}

fn build_once(
    sources: &[(&str, &str)],
    cc: &CCompiler,
    mode: &Mode,
    version: &str,
    verbose: bool,
    lto: bool,
    needs: Needs,
) -> Result<Built, String> {
    let tensors = needs.tensors;
    if cc.kind == CcKind::Msvc {
        return Err(
            "the Microsoft compiler `cl` is not supported yet; use clang, gcc or `zig cc` \
                    (set SCEPTER_CC or pass --cc)"
                .to_string(),
        );
    }
    let levels = match (mode.portable, levels(&cc.target())) {
        (false, _) => None,
        (true, Some(l)) => Some(l),
        (true, None) => {
            return Err(format!(
                "`--portable` knows x86-64 and 64-bit ARM, not `{}`",
                cc.target()
            ));
        }
    };
    let mut flags = mode.flags(cc);
    if let Some(l) = levels {
        flags.extend(level_flags(cc, l[0].1));
    }
    // Extra C flags from the environment, e.g. sanitizers in CI: SCEPTER_CFLAGS="-fsanitize=address".
    if let Ok(extra) = std::env::var("SCEPTER_CFLAGS") {
        flags.extend(extra.split_whitespace().map(String::from));
    }
    // `-flto` changes what the objects contain, so it belongs to both steps; choosing the linker is
    // only about the last one, and clang warns that it is unused when it just compiles.
    let mut link_flags: Vec<String> = Vec::new();
    if mode.module {
        link_flags.push("-shared".to_string());
    }
    let target = cc.target();
    let gnu = target.contains("mingw") || target.contains("windows-gnu");
    // zig needs no DLLs of its own, and with both flags it makes a library for linking, which Python cannot load.
    if gnu && !(mode.module && cc.kind == CcKind::ZigCc) {
        // Otherwise a program can need the DLLs of the C compiler, which nobody else has.
        link_flags.push("-static".to_string());
    }
    if lto {
        flags.push("-flto".to_string());
        link_flags.push("-fuse-ld=lld".to_string());
    }
    let cc_id = if mode.portable {
        cc.identity()
    } else {
        format!("{} {}", cc.identity(), processor())
    };
    if tensors.is_some_and(|t| t.gpu) {
        // Programs keep the compiled shaders here between runs, if the folder is there.
        let _ = fs::create_dir_all(cache::root().join("gpu"));
    }
    let header = runtime_text("scepter_rt.h", RUNTIME_H);
    let runtime = runtime_text("scepter_rt.c", RUNTIME_C);
    let gpu = tensors.is_some_and(|t| t.gpu);
    let tensor_text: Vec<_> = TENSOR_FILES
        .iter()
        .chain(if gpu { GPU_FILES } else { &[] })
        .chain(mode.portable.then_some(&DISPATCH_FILE))
        .map(|&(name, text)| (name, runtime_text(name, text)))
        .collect();
    let tensor_files: Vec<(&str, &str)> = tensor_text.iter().map(|(n, t)| (*n, &**t)).collect();
    let python_text: Vec<_> = PYTHON_FILES
        .iter()
        .filter(|(name, _)| needs.python && (tensors.is_some() || *name != "sct_py_tensor.c"))
        .map(|&(name, text)| (name, runtime_text(name, text)))
        .collect();
    let python_files: Vec<(&str, &str)> = python_text.iter().map(|(n, t)| (*n, &**t)).collect();
    // What `scepter tune --evolve` has found on this computer; not for a program that goes to others.
    let kernel_flags = if mode.portable || tensors.is_none() {
        Vec::new()
    } else {
        evolve::found(version)
    };
    let kernel_text = kernel_flags.join(" ");
    let mut parts: Vec<&[u8]> = Vec::new();
    for (name, text) in sources {
        parts.push(name.as_bytes());
        parts.push(text.as_bytes());
    }
    if let Some(t) = tensors {
        parts.push(t.kernels.as_deref().unwrap_or("").as_bytes());
        parts.extend(tensor_files.iter().map(|(_, text)| text.as_bytes()));
        parts.push(kernel_text.as_bytes());
    }
    parts.extend(python_files.iter().map(|(_, text)| text.as_bytes()));
    let test_text = runtime_text(TEST_FILE.0, TEST_FILE.1);
    if mode.test {
        parts.push(test_text.as_bytes());
    }
    parts.extend([
        header.as_bytes(),
        runtime.as_bytes(),
        version.as_bytes(),
        cc_id.as_bytes(),
    ]);
    let flag_text = [warnings().join(" "), flags.join(" "), link_flags.join(" ")].join(" ");
    parts.push(flag_text.as_bytes());
    let hash = fnv1a(&parts);
    let root = cache::root();
    let _ = cache::prepare(&root); // if it cannot be written, the building says so
    let dir = root.join(format!("{hash:016x}"));
    let suffix = match mode.module {
        true if cfg!(windows) => ".pyd",
        true => ".so",
        false => exe_suffix(),
    };
    let exe = dir.join(format!("prog{suffix}"));
    if exe.is_file() {
        cache::touch(&dir);
        cache::tidy(&root);
        if verbose {
            eprintln!("scepter: using the cached build {}", dir.display());
        }
        return Ok(Built {
            exe,
            dir,
            cached: true,
        });
    }
    // Several compilers may build the same program at once. Each does it in a folder of its own, and the renaming at the end is
    // the moment the program exists: nobody ever starts half of one.
    let own = cache::own_folder(&dir)
        .map_err(|e| format!("cannot write to the cache {}: {e}", dir.display()))?;
    let own_exe = own.join(format!("prog{suffix}"));
    let common = [
        "-std=c11",
        "-ffp-contract=off",
        // A user function that calls itself forever is a valid program (it ends in E0504 at run
        // time); the C compiler's warning about it is about the user's code.
        "-Wno-infinite-recursion",
        // `vec[f32, 8]` is passed and returned as a 32-byte vector, which a compiler without AVX
        // warns about: the calling convention for it differs between compiler versions. Every part
        // of a program is compiled here, with these same flags, so they always agree.
        "-Wno-psabi",
    ];
    // clang on a Mac names the system in another way than `clang -v` does (macosx26.0.0 and darwin25), and warns about that.
    let names = (cc.kind != CcKind::Gcc).then_some("-Wno-override-module");
    let args: Vec<&str> = warnings()
        .iter()
        .copied()
        .chain(common)
        .chain(names)
        .chain(flags.iter().map(String::as_str))
        .collect();
    let rt = ("scepter_rt.h", &*header);
    let mut jobs: Vec<Job> = vec![Job {
        file: ("scepter_rt.c", &*runtime),
        args: args.iter().map(ToString::to_string).collect(),
    }];
    let mut headers = vec![rt];
    if let Some(t) = tensors {
        headers.extend(tensor_files.iter().filter(|f| f.0.ends_with(".h")));
        // The tensor runtime and the kernels are always optimized: a debug build checks the program,
        // not the arithmetic loops. They take no part in link-time optimization: a call is for a whole
        // tensor, so there is nothing to inline, and every program would optimize all of them again.
        let mut fast: Vec<String> = args
            .iter()
            .filter(|a| **a != "-flto")
            .map(ToString::to_string)
            .collect();
        let mut add = |flag: &str| fast.push(flag.to_string());
        for flag in [
            "-O3",
            "-g0",
            "-ffp-contract=fast",
            "-fno-math-errno",
            "-fno-trapping-math",
            "-fwrapv",
        ] {
            add(flag);
        }
        if mode.portable {
            add("-DSCT_PORTABLE");
        } else {
            add(native(cc));
        }
        if cfg!(windows) && cc.kind == CcKind::Gcc {
            add("-Wa,-muse-unaligned-vector-move");
        }
        if gpu {
            add("-DSCT_GPU_BACKEND");
        }
        let code = tensor_files.iter().filter(|f| f.0.ends_with(".c")).copied();
        for file in code.chain(t.kernels.as_deref().map(|k| ("kernels.c", k))) {
            let has_levels = LEVEL_FILES.contains(&file.0);
            let mut job = |flags: Vec<String>, define: Option<String>| {
                let mut args = fast.clone();
                args.extend(flags.into_iter().chain(define));
                jobs.push(Job { file, args });
            };
            for (name, flags) in levels.filter(|_| has_levels).unwrap_or(&[]) {
                job(level_flags(cc, flags), Some(format!("-DSCT_LEVEL={name}")));
            }
            // Of the kernels of the program there is a file without a level too: what describes them.
            if levels.is_none() || !has_levels || file.0 == "kernels.c" {
                let release = || format!("-DSCT_VERSION=\"{version}\"");
                let own: Vec<String> = if ["sct_tune.c", "sct_kernels.c"].contains(&file.0) {
                    kernel_flags.clone()
                } else {
                    Vec::new()
                };
                job(own, (file.0 == "sct_tune.c").then(release));
            }
        }
    }
    headers.extend(python_files.iter().filter(|f| f.0.ends_with(".h")));
    for file in python_files.iter().filter(|f| f.0.ends_with(".c")) {
        // Nothing in it is worth being optimized together with the program.
        let own = args.iter().filter(|a| **a != "-flto");
        jobs.push(Job {
            file: *file,
            args: own
                .map(ToString::to_string)
                .chain(["-O2".to_string()])
                .collect(),
        });
    }
    if mode.test {
        jobs.push(Job {
            file: (TEST_FILE.0, &test_text),
            args: args.iter().map(ToString::to_string).collect(),
        });
    }
    let mut objects = compile_all(cc, &cc_id, &jobs, &headers, verbose)?;
    for (name, text) in sources.iter().chain(&headers) {
        fs::write(own.join(name), text)
            .map_err(|e| gone(&own, format!("cannot write {name}: {e}")))?;
    }

    let mut cmd = cc.command();
    cmd.args(&args);
    if !mode.release {
        cmd.arg(for_good(&own));
    }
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
    cmd.arg("-I").arg(&own);
    for (name, _) in sources {
        cmd.arg(own.join(name));
    }
    // Link flags depend on what the C compiler targets, not on the system the compiler runs on.
    let target = cc.target();
    let msvc = target.contains("msvc");
    if gnu || msvc || cc.link_set().is_some() {
        let texts = [
            match mode.module {
                true => ("FileDescription", "A module for Python made with Scepter"),
                false => ("FileDescription", "A program made with Scepter"),
            },
            ("ProductName", "Scepter program"),
            ("ProductVersion", version),
            ("FileVersion", version), // PowerShell shows nothing without this one
        ];
        let arch = target.split('-').next().unwrap_or("");
        let (about, bytes) = if msvc {
            (own.join("about.res"), Some(resource::res(version, &texts)))
        } else {
            let object = resource::object(arch, version, &texts);
            (own.join("about.o"), object)
        };
        // Without it the program works too.
        if let Some(bytes) = bytes
            && fs::write(&about, bytes).is_ok()
        {
            objects.push(about);
        }
    }
    cmd.args(&objects);
    cmd.arg("-o").arg(&own_exe);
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
            if !mode.module {
                cmd.arg("-Wl,--stack,67108864");
            }
        } else {
            cmd.arg("-pthread"); // the `par for` thread pool (Windows uses Win32 threads)
            if gpu || needs.python {
                cmd.arg("-ldl"); // the Vulkan driver and Python are loaded at run time
            }
        }
    }
    if verbose {
        eprintln!("scepter: C compiler: {}", cc.describe());
    }
    let output = match cc.link_set() {
        Some(set) => link_windows(
            sources, cc, mode, &args, &own, &own_exe, &objects, &set, verbose,
        )?,
        None => {
            if verbose {
                eprintln!("scepter: {cmd:?}");
            }
            run_quiet(&mut cmd)?
        }
    };
    if !output.status.success() {
        if !own.is_dir() || objects.iter().any(|o| !o.is_file()) {
            return Err(GONE.to_string());
        }
        return Err(format!(
            "the C compiler rejected the generated code (a compiler bug). Output:\n{}{}\nThe generated file is {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr),
            own.join(sources.first().map_or("prog.c", |s| s.0))
                .display()
        ));
    }
    if !own_exe.is_file() && own.is_dir() {
        // The C compiler was content, so somebody else has taken it away.
        let gone = std::io::Error::from(std::io::ErrorKind::NotFound);
        return Err(crate::start::cannot_start(&own_exe, &gone));
    }
    // The sources go with it, for whoever looks for a mistake. The program is the last one.
    for f in fs::read_dir(&own).into_iter().flatten().flatten() {
        if f.path() != own_exe {
            let _ = fs::rename(f.path(), dir.join(f.file_name()));
        }
    }
    // On Windows a program that is running cannot be replaced, but then it is there already.
    cache::publish(&own_exe, &exe)
        .map_err(|e| gone(&own, format!("cannot write {}: {e}", exe.display())))?;
    let _ = fs::remove_dir_all(&own);
    cache::touch(&dir);
    cache::tidy(&root);
    Ok(Built {
        exe,
        dir,
        cached: false,
    })
}

/// The flag that lets a program say where its sources are for good: not in the folder of this compiler alone, but in the one around it.
fn for_good(own: &std::path::Path) -> String {
    let dir = own.parent().unwrap_or(own);
    format!("-fdebug-prefix-map={}={}", own.display(), dir.display())
}

/// Compile and link with zig on Windows, with the libraries that Scepter brings along (toolchain.rs): `zig cc` would build them
/// first, for a minute. These are the arguments that it gives its linker itself.
#[allow(clippy::too_many_arguments)]
fn link_windows(
    sources: &[(&str, &str)],
    cc: &CCompiler,
    mode: &Mode,
    args: &[&str],
    own: &std::path::Path,
    exe: &std::path::Path,
    objects: &[PathBuf],
    set: &std::path::Path,
    verbose: bool,
) -> Result<std::process::Output, String> {
    let mut link = cc.zig("lld-link");
    link.args([
        "-lldmingw",
        "-ERRORLIMIT:0",
        "-NOLOGO",
        "-MACHINE:X64",
        "-BREPRO",
    ]);
    link.args(["-STACK:67108864", "-BASE:5368709120"]);
    link.arg("-ALTERNATENAME:__image_base__=__ImageBase");
    if !mode.release {
        link.arg("-DEBUG:DWARF");
    }
    link.arg(format!("-OUT:{}", exe.display()));
    for (name, _) in sources {
        let object = own.join(format!("{name}.o"));
        let mut compile = cc.command();
        compile.args(args).arg("-I").arg(own).arg("-c");
        if !mode.release {
            compile.arg(for_good(own));
        }
        compile.arg(own.join(name)).arg("-o").arg(&object);
        if verbose {
            eprintln!("scepter: {compile:?}");
        }
        let output = run_quiet(&mut compile)?;
        if !output.status.success() {
            return Ok(output);
        }
        link.arg(object);
    }
    if mode.module {
        link.arg("-DLL");
    }
    let start = if mode.module {
        "dllcrt2.obj"
    } else {
        "crt2.obj"
    };
    link.args(objects).arg(set.join(start));
    let mut libraries: Vec<PathBuf> = fs::read_dir(set)
        .map_err(|e| format!("cannot read {}: {e}", set.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "lib"))
        .collect();
    libraries.sort();
    link.args(libraries);
    if verbose {
        eprintln!("scepter: {link:?}");
    }
    run_quiet(&mut link)
}

/// A C file, and the flags it is compiled with.
struct Job<'a> {
    file: (&'a str, &'a str),
    args: Vec<String>,
}

/// The objects of all files, in order. What is not there yet is compiled several at a time.
fn compile_all(
    cc: &CCompiler,
    cc_id: &str,
    jobs: &[Job],
    headers: &[(&str, &str)],
    verbose: bool,
) -> Result<Vec<PathBuf>, String> {
    // The C compiler needs up to 300 MB for a file.
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let workers = cores.div_ceil(2).min(jobs.len()).max(1);
    let next = AtomicUsize::new(0);
    let done: Vec<Mutex<Option<Result<PathBuf, String>>>> =
        jobs.iter().map(|_| Mutex::new(None)).collect();
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| {
                while let Some(i) =
                    Some(next.fetch_add(1, Ordering::Relaxed)).filter(|i| *i < jobs.len())
                {
                    let args: Vec<&str> = jobs[i].args.iter().map(String::as_str).collect();
                    let result = object(cc, cc_id, jobs[i].file, headers, &args, verbose);
                    if let Ok(mut slot) = done[i].lock() {
                        *slot = Some(result);
                    }
                }
            });
        }
    });
    let missing = || Err("a C file was not compiled".to_string());
    done.into_iter()
        .map(|r| r.into_inner().ok().flatten().unwrap_or_else(missing))
        .collect()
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
    let dir = cache::root().join(format!("rt-{hash:016x}"));
    let file = format!("{}.o", name.trim_end_matches(".c"));
    let object = dir.join(&file);
    if object.is_file() {
        cache::touch(&dir);
        return Ok(object);
    }
    // Several compilers may get here at once: each writes files of its own, and the rename is the
    // moment the object exists.
    let own = cache::own_folder(&dir)
        .map_err(|e| format!("cannot write to the cache {}: {e}", dir.display()))?;
    for (name, text) in headers.iter().chain([&(name, text)]) {
        fs::write(own.join(name), text)
            .map_err(|e| gone(&own, format!("cannot write {name}: {e}")))?;
    }
    let mut cmd = cc.command();
    cmd.args(args).arg("-c").arg(own.join(name));
    cmd.arg("-o").arg(own.join(&file));
    if verbose {
        eprintln!("scepter: {cmd:?}");
    }
    let output = run_quiet(&mut cmd)?;
    if !output.status.success() {
        if !own.join(name).is_file() {
            return Err(GONE.to_string());
        }
        return Err(format!(
            "the C compiler rejected {name} (a compiler bug). Output:
{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    cache::publish(&own.join(&file), &object)
        .map_err(|e| gone(&own, format!("cannot write {}: {e}", object.display())))?;
    let _ = fs::remove_dir_all(&own);
    cache::touch(&dir);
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
    fn what_the_c_compiler_keeps_may_disappear() {
        let zig = std::env::temp_dir().join(format!("scepter life {}", std::process::id()));
        let times = std::cell::Cell::new(0);
        let build = |delete: usize| {
            times.set(times.get() + 1);
            if times.get() <= delete {
                fs::remove_dir_all(&zig).unwrap();
            }
            match times.get() {
                3 => Ok("built"),
                _ => Err("error: FileNotFound".to_string()),
            }
        };
        let life = || cache::life(&zig);
        assert_eq!(until_nobody_disturbs(life, || build(2)), Ok("built"));
        // Nobody has deleted anything: the complaint is a real one, and once is enough.
        times.set(0);
        assert!(until_nobody_disturbs(life, || build(0)).is_err());
        assert_eq!(times.get(), 1);
        fs::remove_dir_all(&zig).unwrap();
    }

    #[test]
    fn a_processor_is_always_the_same_one() {
        // On every core, also when some of them are of another kind.
        let first = processor();
        let more: Vec<_> = (0..16).map(|_| std::thread::spawn(processor)).collect();
        for t in more {
            assert_eq!(t.join().unwrap(), first);
        }
        assert!(first.len() > 8 || !cfg!(target_arch = "x86_64"), "{first}");
    }

    #[test]
    fn the_hash_depends_on_every_part() {
        assert_ne!(fnv1a(&[b"ab", b"c"]), fnv1a(&[b"a", b"bc"]));
        assert_eq!(fnv1a(&[b"x"]), fnv1a(&[b"x"]));
        assert_ne!(fnv1a(&[b"x"]), fnv1a(&[b"y"]));
    }
}
