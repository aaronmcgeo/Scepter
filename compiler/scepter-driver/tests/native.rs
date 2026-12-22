//! End-to-end: compile every example and conformance program with `scepter run` and check the
//! output and the exit code against the `# expect` lines. This is the whole compiler (lexer to C
//! compiler) in `cargo test`, with no Python needed. (`python tasks.py conformance` also compares
//! the result with the prototype's, byte for byte, including stderr.)
//!
//! The tests need a C compiler (clang or gcc). Without one they print a note and pass.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

const SCEPTER: &str = env!("CARGO_BIN_EXE_scepter");

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn have_c_compiler() -> bool {
    ["clang", "gcc"].iter().any(|c| {
        Command::new(c)
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
    }) || std::env::var("SCEPTER_CC").is_ok()
}

struct Expect {
    stdin: String,
    output: Vec<String>,
    exit: i32,
    debug_only: bool,
}

fn expectations(text: &str) -> Expect {
    let mut output = Vec::new();
    let mut stdin = String::new();
    let mut exit = 0;
    let mut debug_only = false;
    for line in text.lines() {
        if let Some((_, rest)) = line.split_once("# expect runtime error[") {
            exit = 70;
            debug_only |= rest.starts_with("E0503") || rest.starts_with("E0504");
        } else if line.contains("# expect error[") {
            exit = 65;
        } else if let Some((_, rest)) = line.split_once("# expect:") {
            output.push(rest.strip_prefix(' ').unwrap_or(rest).to_string());
        } else if let Some((_, rest)) = line.split_once("# stdin:") {
            stdin.push_str(rest.strip_prefix(' ').unwrap_or(rest));
            stdin.push('\n');
        }
    }
    Expect {
        stdin,
        output,
        exit,
        debug_only,
    }
}

fn programs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for dir in [
        "examples",
        "tests/conformance",
        "tests/modules",
        "tests/memory",
        "tests/stdlib",
        "tests/par",
        "tests/native",
    ] {
        let mut files: Vec<_> = fs::read_dir(root().join(dir))
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "sct"))
            .collect();
        files.sort();
        out.extend(files);
    }
    out
}

/// Run one program; returns a description of the problem, if any.
fn check_program(path: &Path, release: bool) -> Option<String> {
    let text = fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let want = expectations(&text);
    if release && want.debug_only {
        return None;
    }
    let rel = path
        .strip_prefix(root())
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/");
    let mut cmd = Command::new(SCEPTER);
    cmd.arg("run").arg(&rel).current_dir(root());
    if release {
        cmd.arg("--release");
    }
    let mut child = cmd
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("scepter starts");
    {
        use std::io::Write;
        let mut input = child.stdin.take().expect("stdin is piped");
        let _ = input.write_all(want.stdin.as_bytes()); // closed when `input` goes out of scope
    }
    let out = child.wait_with_output().expect("scepter finishes");
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let got: Vec<&str> = stdout.lines().collect();
    let code = out.status.code().unwrap_or(-1);
    let mode = if release { "release" } else { "debug" };
    if got != want.output {
        let first = got
            .iter()
            .zip(&want.output)
            .position(|(a, b)| a != b)
            .unwrap_or(got.len().min(want.output.len()));
        return Some(format!(
            "{rel} ({mode}): output differs at line {}: got {:?}, want {:?}\nstderr: {}",
            first + 1,
            got.get(first),
            want.output.get(first),
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    if code != want.exit {
        return Some(format!(
            "{rel} ({mode}): exit code {code}, want {}\nstderr: {}",
            want.exit,
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    None
}

fn run_all(release: bool) {
    if !have_c_compiler() {
        eprintln!("note: no C compiler found; skipping the end-to-end test");
        return;
    }
    let programs = programs();
    assert!(
        programs.len() >= 90,
        "expected 20 examples and 70+ conformance programs"
    );
    let problems = Mutex::new(Vec::new());
    let next = Mutex::new(0usize);
    std::thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                loop {
                    let i = {
                        let mut n = next.lock().unwrap();
                        *n += 1;
                        *n - 1
                    };
                    let Some(p) = programs.get(i) else { break };
                    if let Some(problem) = check_program(p, release) {
                        problems.lock().unwrap().push(problem);
                    }
                }
            });
        }
    });
    let problems = problems.into_inner().unwrap();
    assert!(
        problems.is_empty(),
        "{} programs failed:\n{}",
        problems.len(),
        problems.join("\n")
    );
}

#[test]
fn every_program_runs_correctly_in_a_debug_build() {
    run_all(false);
}

#[test]
fn every_program_runs_correctly_in_a_release_build() {
    run_all(true);
}

#[test]
fn emit_c_prints_a_c_file_without_a_c_compiler() {
    let out = Command::new(SCEPTER)
        .args(["emit-c", "examples/01_hello.sct"])
        .current_dir(root())
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("int main(int argc, char **argv)") && text.contains("Hello, Scepter!"));
}

#[test]
fn compile_errors_exit_with_65_and_print_the_diagnostic() {
    let out = Command::new(SCEPTER)
        .args(["run", "examples/16_error_types.sct"])
        .current_dir(root())
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(65));
    assert!(String::from_utf8_lossy(&out.stderr).contains("error[E0401]: mismatched types"));
}

#[test]
fn usage_errors_exit_with_2() {
    let out = Command::new(SCEPTER).args(["run"]).output().unwrap();
    assert_eq!(out.status.code(), Some(2));
    let out = Command::new(SCEPTER)
        .args(["run", "no-such-file.sct"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn the_version_flag_works() {
    let out = Command::new(SCEPTER).arg("--version").output().unwrap();
    let want = format!("scepter {}", env!("CARGO_PKG_VERSION"));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with(&want));
}
