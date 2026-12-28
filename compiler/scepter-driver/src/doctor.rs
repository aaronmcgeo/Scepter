//! `scepter doctor`: looks at everything that Scepter needs, and says for each thing that is wrong how to correct it. `--json` is for
//! the extension of VS Code. Nothing is fetched; the only question to the internet is which release is the newest. A small program is
//! built, run and deleted again.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::json;

use crate::cc;
use crate::{VERSION, cache, toolchain};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Good,
    /// Something is missing that not everybody needs.
    Note,
    Bad,
}

struct Finding {
    /// For programs: stays the same when the texts change.
    id: &'static str,
    state: State,
    said: String,
    /// One line; empty if there is nothing to do.
    fix: String,
}

fn good(id: &'static str, said: String) -> Finding {
    Finding {
        id,
        state: State::Good,
        said,
        fix: String::new(),
    }
}

fn note(id: &'static str, said: String, fix: &str) -> Finding {
    Finding {
        id,
        state: State::Note,
        said,
        fix: fix.to_string(),
    }
}

fn bad(id: &'static str, said: String, fix: &str) -> Finding {
    Finding {
        state: State::Bad,
        ..note(id, said, fix)
    }
}

/// Exit code 1 if something does not work.
pub fn run(as_json: bool) -> u8 {
    let all: Vec<Finding> = [
        version(),
        on_path(),
        compiler(),
        builds(),
        app_control(),
        cache_folder(),
        processor(),
        tuned(),
        gpu(),
        python(),
        editor(),
        long_paths(),
    ]
    .into_iter()
    .flatten()
    .collect();
    if as_json {
        let list: Vec<_> = all
            .iter()
            .map(|f| {
                let state = match f.state {
                    State::Good => "good",
                    State::Note => "note",
                    State::Bad => "bad",
                };
                json!({ "id": f.id, "state": state, "said": f.said, "fix": f.fix })
            })
            .collect();
        println!("{}", json!({ "version": VERSION, "checks": list }));
    } else {
        for f in &all {
            let mark = match f.state {
                State::Good => "✅",
                State::Note => "⚠️ ",
                State::Bad => "❌",
            };
            println!("{mark} {}", f.said);
            if !f.fix.is_empty() {
                println!("     -> {}", f.fix);
            }
        }
        let count = |s| all.iter().filter(|f| f.state == s).count();
        println!(
            "\n{}",
            match (count(State::Bad), count(State::Note)) {
                (0, 0) => "Everything is fine.".to_string(),
                (0, n) => format!("Scepter works. {n} of these could be better."),
                (n, _) => format!("{n} of these has to be corrected before Scepter works."),
            }
        );
    }
    u8::from(all.iter().any(|f| f.state == State::Bad))
}

/// What a program says, if it ends well.
fn ask(program: &Path, args: &[&str]) -> Option<String> {
    let mut c = Command::new(program);
    c.args(args).stdin(Stdio::null()).stderr(Stdio::null());
    let out = c.output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// "v1.12.3" -> [1, 12, 3]
fn numbers(version: &str) -> Vec<u32> {
    let text = version.trim().trim_start_matches('v');
    let plain = text.split(['-', '+', ' ']).next().unwrap_or("");
    plain.split('.').map_while(|n| n.parse().ok()).collect()
}

/// For comparing: a version for trying (`0.6.0-rc.1`) comes before the one without the addition.
fn order(version: &str) -> (Vec<u32>, bool) {
    (numbers(version), !version.contains('-'))
}

fn version() -> Option<Finding> {
    let mine = format!("Scepter {VERSION}");
    if toolchain::is_forbidden() {
        return Some(good("version", mine));
    }
    // This page only leads to the newest one, so its address is the answer.
    let newest = ask(
        &toolchain::curl(),
        &[
            "-fsSL",
            "--max-time",
            "5",
            "-o",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "-w",
            "%{url_effective}",
            "https://github.com/aaronmcgeo/Scepter/releases/latest",
        ],
    )
    .and_then(|u| Some(u.rsplit_once("/tag/")?.1.to_string()));
    Some(match newest {
        Some(n) if order(&n) > order(VERSION) => note(
            "version",
            format!("{mine}; {n} is there"),
            "run the installer again: docs/install.md",
        ),
        Some(n) if order(&n) < order(VERSION) => good(
            "version",
            format!("{mine}, newer than the last release, {n}"),
        ),
        Some(_) => good("version", format!("{mine}, the newest one")),
        None => good(
            "version",
            format!("{mine} (no answer from GitHub about newer ones)"),
        ),
    })
}

fn on_path() -> Option<Finding> {
    let me = env::current_exe().ok()?;
    let same = |a: &Path, b: &Path| match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    let folder = me.parent()?.display().to_string();
    Some(match cc::find_on_path("scepter") {
        Some(p) if same(&p, &me) => good(
            "path",
            format!("`scepter` in a terminal starts {}", me.display()),
        ),
        Some(p) => note(
            "path",
            format!(
                "`scepter` in a terminal starts another one: {}",
                p.display()
            ),
            &format!("put {folder} in front of it on PATH, or remove the other one"),
        ),
        None => note(
            "path",
            "`scepter` is not on PATH".to_string(),
            &format!("add {folder} to PATH; after an installation, open a new terminal"),
        ),
    })
}

fn compiler() -> Option<Finding> {
    cc::look_again();
    let wish = env::var("SCEPTER_CC").ok().filter(|c| !c.is_empty());
    if let Some(name) = wish {
        return Some(match cc::detect(None) {
            Ok(c) if c.works() => good(
                "compiler",
                format!("C compiler: {} (SCEPTER_CC)", c.about_line()),
            ),
            Ok(c) => bad(
                "compiler",
                format!(
                    "the C compiler of SCEPTER_CC cannot build a program: {}",
                    c.path.display()
                ),
                "remove SCEPTER_CC, and Scepter looks for one itself",
            ),
            Err(_) => bad(
                "compiler",
                format!("SCEPTER_CC is `{name}`, and that is not there"),
                "remove SCEPTER_CC, and Scepter looks for one itself",
            ),
        });
    }
    Some(match cc::there() {
        Some(c) => good("compiler", format!("C compiler: {}", c.about_line())),
        None if toolchain::is_forbidden() => bad(
            "compiler",
            "no C compiler that works, and SCEPTER_FETCH=0 forbids fetching one".to_string(),
            "install clang or gcc, or remove SCEPTER_FETCH",
        ),
        None => note(
            "compiler",
            "no C compiler yet".to_string(),
            &format!(
                "nothing to do: the first program fetches one ({} MB, once); or now: scepter toolchain install",
                toolchain::megabytes()
            ),
        ),
    })
}

/// The same way that every program goes, from the source to its output.
fn builds() -> Option<Finding> {
    let wish = env::var("SCEPTER_CC").ok().filter(|c| !c.is_empty());
    let cc = wish
        .as_ref()
        .map_or_else(cc::there, |_| cc::detect(None).ok())?;
    let me = env::current_exe().ok()?;
    let own = cache::own_folder(&cache::root().join("try")).ok()?;
    let started = std::time::Instant::now();
    // The name of the folder is always another one, so this program is not in the cache.
    let text = own.file_name()?.to_string_lossy().into_owned();
    let source = format!("def main():\n    print(\"{text}\")\n");
    let me = |command: &str, options: &[&str], what: &Path| {
        let mut c = Command::new(&me);
        c.arg(command).args(options).arg(what).stdin(Stdio::null());
        c.env("SCEPTER_FETCH", "0").output()
    };
    let out =
        fs::write(own.join("a.scep"), source).and_then(|()| me("run", &[], &own.join("a.scep")));
    let seconds = started.elapsed().as_secs_f64();
    let _ = me("clean", &["--project"], &own);
    let _ = fs::remove_dir_all(&own);
    let why = match out {
        Ok(o) if String::from_utf8_lossy(&o.stdout).trim() == text => {
            return Some(good(
                "build",
                format!("a small program was built and run in {seconds:.1} s"),
            ));
        }
        Ok(o) => String::from_utf8_lossy(&o.stderr).into_owned(),
        Err(e) => e.to_string(),
    };
    let line = why.lines().find(|l| l.contains("error")).unwrap_or("");
    let line = if line.is_empty() {
        why.lines().next().unwrap_or("")
    } else {
        line
    };
    let fix = if wish.is_some() {
        "remove SCEPTER_CC, and Scepter looks for one itself"
    } else if toolchain::installed().is_some_and(|zig| zig == cc.path) {
        "scepter toolchain install --again"
    } else {
        "install clang or gcc again; `scepter run --verbose` with a small program says more"
    };
    Some(bad(
        "build",
        format!(
            "a small program could not be built and run: {}",
            line.trim()
        ),
        fix,
    ))
}

/// Smart App Control of Windows 11 starts only programs that somebody has signed or that Microsoft knows.
fn app_control() -> Option<Finding> {
    if !cfg!(windows) {
        return None;
    }
    let key = r"HKLM\SYSTEM\CurrentControlSet\Control\CI\Policy";
    let args = ["query", key, "/v", "VerifiedAndReputablePolicyState"];
    let said = ask(Path::new("reg"), &args)?;
    // 0: off, 1: on, 2: Windows is still deciding
    said.contains("0x1").then(|| {
        note(
            "app-control",
            "Smart App Control is on, and may stop programs that you build".to_string(),
            "if it does: Windows Security > App & browser control > Smart App Control",
        )
    })
}

fn cache_folder() -> Option<Finding> {
    let root = cache::root();
    let shown = root.display();
    let probe = cache::prepare(&root).and_then(|_| {
        let file = root.join(format!("try-{}", std::process::id()));
        fs::write(&file, "x").and_then(|()| fs::remove_file(file))
    });
    Some(match (probe, cache::contents(&root)) {
        (Ok(()), Ok(c)) => {
            let used = (c.programs.1 + c.runtime.1 + c.others) / 1_000_000;
            good(
                "cache",
                format!(
                    "finished builds: {shown}, {used} of at most {} MB",
                    cache::most() / 1_000_000
                ),
            )
        }
        (Err(e), _) | (_, Err(e)) => bad(
            "cache",
            format!("cannot write to the folder for finished builds, {shown}: {e}"),
            "set SCEPTER_CACHE to a folder that you may write to",
        ),
    })
}

fn processor() -> Option<Finding> {
    let level = level();
    Some(match level {
        "avx512-vnni" | "avx2-vnni" | "neon-dotprod" => good(
            "processor",
            format!("processor: the fastest kernels, {level}"),
        ),
        "plain" => note(
            "processor",
            "processor: only the plain kernels, tensors will be slow".to_string(),
            "nothing to do: it has no newer instructions",
        ),
        _ => good("processor", format!("processor: kernels for {level}")),
    })
}

/// The kernels that a program chooses here (runtime/tensor/sct_dispatch.c).
fn level() -> &'static str {
    #[cfg(target_arch = "x86_64")]
    {
        macro_rules! has {
            ($($name:tt)*) => { true $(&& std::arch::is_x86_feature_detected!($name))* };
        }
        if has!("avx512f" "avx512bw" "avx512vl" "avx512vnni") {
            return "avx512-vnni";
        }
        if has!("avx2" "fma" "avxvnni") {
            return "avx2-vnni";
        }
        if has!("avx2" "fma") {
            return "avx2";
        }
        if has!("sse4.2") { "sse4.2" } else { "plain" }
    }
    #[cfg(target_arch = "aarch64")]
    {
        if std::arch::is_aarch64_feature_detected!("dotprod") {
            "neon-dotprod"
        } else {
            "neon"
        }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    "plain"
}

fn tuned() -> Option<Finding> {
    let base = |name: &str| env::var_os(name).map(PathBuf::from);
    // The same places as in runtime/tensor/sct_tune.c.
    let folder = if cfg!(windows) {
        base("LOCALAPPDATA")?.join("Scepter")
    } else {
        base("XDG_CACHE_HOME")
            .or_else(|| Some(base("HOME")?.join(".cache")))?
            .join("scepter")
    };
    Some(if folder.join("tune.json").is_file() {
        good(
            "tuned",
            "measured for this processor (scepter tune)".to_string(),
        )
    } else {
        note(
            "tuned",
            "not measured for this processor yet".to_string(),
            "nothing to do: the first language model does it, in a few seconds; or now: scepter tune",
        )
    })
}

fn gpu() -> Option<Finding> {
    let places: Vec<PathBuf> = if cfg!(windows) {
        vec![Path::new(&env::var_os("SystemRoot")?).join("System32/vulkan-1.dll")]
    } else if cfg!(target_os = "macos") {
        vec![
            "/usr/local/lib/libvulkan.dylib".into(),
            "/opt/homebrew/lib/libvulkan.dylib".into(),
        ]
    } else {
        let arch = env::consts::ARCH;
        [
            "/usr/lib64",
            "/usr/lib",
            &format!("/usr/lib/{arch}-linux-gnu"),
        ]
        .map(|f| Path::new(f).join("libvulkan.so.1"))
        .to_vec()
    };
    Some(if places.iter().any(|p| p.exists()) {
        good(
            "gpu",
            "GPU: Vulkan is there, for orb.device(\"gpu\")".to_string(),
        )
    } else {
        note(
            "gpu",
            "GPU: no Vulkan, so tensors are computed by the processor".to_string(),
            "only if you want the GPU: install the newest driver of your graphics card",
        )
    })
}

fn python() -> Option<Finding> {
    let inside = env::var_os("VIRTUAL_ENV").map(|v| {
        let v = PathBuf::from(v);
        if cfg!(windows) {
            v.join("Scripts/python.exe")
        } else {
            v.join("bin/python")
        }
    });
    let conda = env::var_os("CONDA_PREFIX").map(|v| {
        let below = if cfg!(windows) {
            "python.exe"
        } else {
            "bin/python"
        };
        PathBuf::from(v).join(below)
    });
    let named = |n: &str| cc::find_on_path(n);
    // In the order of runtime/python/sct_py.c
    let (first, second) = if cfg!(windows) {
        ("python", "python3")
    } else {
        ("python3", "python")
    };
    let candidates = [
        env::var_os("SCEPTER_PYTHON").map(PathBuf::from),
        inside,
        conda,
        named(first),
        // The launcher of Windows
        cfg!(windows).then(|| named("py")).flatten(),
        named(second),
    ];
    let mut old = None;
    for path in candidates.into_iter().flatten().filter(|p| !cc::is_door(p)) {
        // On Windows, `python` may be a door to the store, which says nothing.
        let Some(said) = ask(&path, &["--version"]).filter(|s| s.starts_with("Python ")) else {
            continue;
        };
        if numbers(&said["Python ".len()..]) >= vec![3, 10] {
            return Some(good(
                "python",
                format!("{said}, for `from python import ...`: {}", path.display()),
            ));
        }
        old = old.or(Some(said));
    }
    let why = old.map_or("no Python".to_string(), |v| format!("{v} is too old"));
    Some(note(
        "python",
        format!("{why}; only programs with `from python import ...` need one"),
        "install Python 3.10 or newer from python.org",
    ))
}

fn editor() -> Option<Finding> {
    let home = env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    let all = fs::read_dir(Path::new(&home).join(".vscode/extensions")).ok()?;
    let newest = all
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_lowercase();
            Some(numbers(name.strip_prefix("aaronmcgeo.scepter-lang-")?))
        })
        .max()?;
    let text = newest
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(".");
    // The last number may differ: it is for corrections of one of the two.
    Some(if newest.get(..2) == numbers(VERSION).get(..2) {
        good("editor", format!("VS Code: extension {text}"))
    } else {
        note(
            "editor",
            format!("VS Code: extension {text} belongs to another version of Scepter"),
            "update the extension and Scepter, so that both have the same version",
        )
    })
}

fn long_paths() -> Option<Finding> {
    if !cfg!(windows) {
        return None;
    }
    let key = r"HKLM\SYSTEM\CurrentControlSet\Control\FileSystem";
    let said = ask(Path::new("reg"), &["query", key, "/v", "LongPathsEnabled"])?;
    Some(if said.contains("0x1") {
        good(
            "long-paths",
            "paths may be longer than 260 characters".to_string(),
        )
    } else {
        note(
            "long-paths",
            "Windows does not allow paths with more than 260 characters".to_string(),
            "only if a path is too long: move the project closer to the drive, for example to C:\\code",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_compared_as_numbers() {
        assert!(numbers("v0.10.0") > numbers("0.9.12"));
        assert_eq!(numbers("v0.6.0-rc.1"), [0, 6, 0]);
        assert_eq!(numbers("3.12.10"), [3, 12, 10]);
        assert!(order("v0.6.0") > order("0.6.0-rc.1") && order("0.6.0-rc.1") > order("0.5.9"));
        assert_eq!(numbers("nothing"), Vec::<u32>::new());
    }

    #[test]
    fn a_fix_belongs_to_everything_that_is_not_good() {
        for f in [
            compiler(),
            cache_folder(),
            processor(),
            tuned(),
            gpu(),
            python(),
        ]
        .into_iter()
        .flatten()
        {
            assert_eq!(f.fix.is_empty(), f.state == State::Good, "{}", f.said);
        }
    }
}
