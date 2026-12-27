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
            .filter(|p| p.extension().is_some_and(|e| e == "scep"))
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
        .args(["emit-c", "examples/01_hello.scep"])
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
        .args(["run", "examples/16_error_types.scep"])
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
        .args(["run", "no-such-file.scep"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
}

/// On Linux, `getrusage` gives a new program the peak of the one that started it.
#[test]
fn the_peak_of_memory_is_that_of_the_program_and_not_of_who_started_it() {
    if !have_c_compiler() {
        return;
    }
    let folder = std::env::temp_dir().join(format!("scepter-peak-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    let source = folder.join("peak.scep");
    let exe = folder.join(format!("peak{}", std::env::consts::EXE_SUFFIX));
    let text = "from std import env


def main():
    print(env.peak_memory() // 1000000)
";
    fs::write(&source, text).unwrap();
    let mut build = Command::new(SCEPTER);
    build.arg("build").arg(&source).arg("-o").arg(&exe);
    let built = build.output().unwrap();
    assert!(built.status.success(), "{built:?}");
    let large = vec![1u8; 300_000_000]; // every page is written
    let out = Command::new(&exe).output().unwrap();
    assert_eq!(std::hint::black_box(&large)[299_999_999], 1);
    let peak: i64 = String::from_utf8(out.stdout)
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    fs::remove_dir_all(&folder).unwrap();
    assert!(peak < 200, "{peak} MB for a program that prints one number");
}

#[test]
fn the_version_flag_works() {
    let out = Command::new(SCEPTER).arg("--version").output().unwrap();
    let want = format!("scepter {}", env!("CARGO_PKG_VERSION"));
    assert!(String::from_utf8_lossy(&out.stdout).starts_with(&want));
}

/// DQ-67 of the decision log: files of v0.4 have to be renamed, and there is a command for that.
#[test]
fn migrate_renames_files_with_the_old_extension() {
    let dir = std::env::temp_dir().join(format!("scepter old {}", std::process::id()));
    fs::create_dir_all(dir.join("in/.hidden")).unwrap();
    let write = |name: &str, text: &str| fs::write(dir.join(name), text).unwrap();
    let scepter = |args: &[&str]| {
        let mut command = Command::new(SCEPTER);
        let out = command.args(args).current_dir(&dir).output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    };
    let main = "import geo\n\n\ndef main():\n    print(geo.two())\n";
    write("a.sct", main);
    write("geo.sct", "def two() -> i64:\n    return 2\n");
    write("in/c.sct", "");
    write("in/c.scep", "new");
    write("in/.hidden/d.sct", "");

    // As the main file, and as a module.
    let (code, _, err) = scepter(&["check", "a.sct"]);
    assert_eq!(code, Some(65));
    assert!(
        err.contains("error[E0309]") && err.contains("scepter migrate"),
        "{err}"
    );
    write("b.scep", main);
    let (code, _, err) = scepter(&["check", "b.scep"]);
    assert_eq!(code, Some(65));
    assert!(
        err.contains("error[E0306]") && err.contains("only the old geo.sct"),
        "{err}"
    );

    // Capital letters do not hide the old extension.
    write("BIG.SCT", main);
    let (code, _, err) = scepter(&["check", "BIG.SCT"]);
    assert!(code == Some(65) && err.contains("error[E0309]"), "{err}");
    fs::remove_file(dir.join("BIG.SCT")).unwrap();
    // The new file is there and cannot be read: then the old one is not the reason.
    fs::write(dir.join("geo.scep"), [0xff, 0xfe, 0x00]).unwrap();
    let (code, _, err) = scepter(&["check", "b.scep"]);
    assert!(code == Some(65) && err.contains("error[E0306]"), "{err}");
    assert!(!err.contains("only the old"), "{err}");
    fs::remove_file(dir.join("geo.scep")).unwrap();

    let said = |what: &str, code, (got, out, err): (Option<i32>, String, String)| {
        assert_eq!(got, Some(code), "{out}{err}");
        assert!(
            out.contains(&format!(
                "a.sct -> a.scep\ngeo.sct -> geo.scep\n2 of 3 files {what}\n"
            )),
            "{out}"
        );
        assert!(
            err.contains("in/c.sct was not renamed: there is a file"),
            "{err}"
        );
    };
    said("would be renamed", 1, scepter(&["migrate", "--dry-run"]));
    assert!(dir.join("a.sct").exists() && !dir.join("a.scep").exists());
    said("renamed", 1, scepter(&["migrate"]));
    assert_eq!(scepter(&["check", "a.scep"]).0, Some(0));
    assert_eq!(fs::read_to_string(dir.join("in/c.scep")).unwrap(), "new");
    assert!(dir.join("in/c.sct").exists() && dir.join("in/.hidden/d.sct").exists());
    assert_eq!(scepter(&["migrate", "in/.hidden"]).0, Some(0));
    assert!(dir.join("in/.hidden/d.scep").exists());
    // Folders that contain each other are looked through once, and capital letters do not matter.
    write("in/E.SCT", "");
    let (code, out, _) = scepter(&["migrate", ".", "in", "--dry-run"]);
    assert_eq!(code, Some(1));
    assert!(out.contains("in/E.SCT -> in/E.scep\n1 of 2 files"), "{out}");
    // What is not understood renames nothing, and `--dry-run` never changes a file.
    let ugly = "def  main( ):\n    print( 1 )\n";
    write("ugly.scep", ugly);
    for wrong in [
        &["check", "a.scep", "--dry-run"][..],
        &["fmt", "ugly.scep", "--dry-run"],
        &["fmt", "--dry-run", "."],
        &["migrate", "--", "in"],
        &["migrate", "--release"],
        &["migrate", "nowhere"],
    ] {
        assert_eq!(scepter(wrong).0, Some(2), "{wrong:?}");
    }
    assert!(dir.join("in/E.SCT").exists());
    assert_eq!(fs::read_to_string(dir.join("ugly.scep")).unwrap(), ugly);
    // The formatter does not pass over them in silence.
    let (code, _, err) = scepter(&["fmt", ".", "--check"]);
    assert!(code == Some(65) && err.contains("in/c.sct"), "{err}");
    fs::remove_dir_all(&dir).unwrap();
}

/// `migrate` stays in the folder that it is given, and a link with the new name counts as a file.
#[test]
fn migrate_leaves_links_alone() {
    let dir = std::env::temp_dir().join(format!("scepter links {}", std::process::id()));
    let (inside, outside) = (dir.join("inside"), dir.join("outside"));
    fs::create_dir_all(&inside).unwrap();
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("far.sct"), "").unwrap();
    fs::write(inside.join("near.sct"), "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(&outside, inside.join("link")).unwrap();
        fs::write(inside.join("taken.sct"), "").unwrap();
        symlink(inside.join("nowhere"), inside.join("taken.scep")).unwrap();
        symlink(inside.join("nowhere"), inside.join("broken.sct")).unwrap();
    }
    // On Windows, only junctions need no special rights.
    #[cfg(windows)]
    {
        let mut link = Command::new("cmd");
        link.args(["/C", "mklink", "/J"]);
        link.arg(inside.join("link")).arg(&outside);
        assert!(link.output().unwrap().status.success());
    }
    let mut command = Command::new(SCEPTER);
    let out = command.arg("migrate").arg(&inside).output().unwrap();
    assert!(inside.join("near.scep").exists(), "{out:?}");
    assert!(outside.join("far.sct").exists(), "{out:?}");
    #[cfg(unix)]
    {
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(inside.join("taken.sct").exists(), "{out:?}");
        assert!(
            fs::symlink_metadata(inside.join("taken.scep"))
                .unwrap()
                .is_symlink()
        );
        assert!(fs::symlink_metadata(inside.join("broken.sct")).is_ok());
    }
    #[cfg(windows)]
    {
        assert_eq!(out.status.code(), Some(0), "{out:?}");
        fs::remove_dir(inside.join("link")).unwrap(); // the link, not what it leads to
    }
    fs::remove_dir_all(&dir).unwrap();
}

// ---- scepter fmt ----

/// Run `scepter fmt` with this standard input: exit code and standard output.
fn fmt(args: &[&str], input: &str) -> (Option<i32>, String) {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(SCEPTER)
        .arg("fmt")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    (out.status.code(), text)
}

#[test]
fn fmt_changes_files_and_check_only_reports_them() {
    let dir = std::env::temp_dir().join(format!("scepter fmt {}", std::process::id()));
    fs::create_dir_all(dir.join("inner")).unwrap();
    let (a, b) = (dir.join("a.scep"), dir.join("inner/b.scep"));
    let (ugly, good) = (
        "N :i64=1
",
        "N: i64 = 1
",
    );
    fs::write(&a, ugly).unwrap();
    fs::write(&b, good).unwrap();
    fs::write(dir.join("notes.txt"), ugly).unwrap();
    let folder = dir.to_str().unwrap();

    let (code, out) = fmt(&["--check", folder], "");
    assert_eq!(code, Some(1));
    assert!(
        out.trim_end().ends_with("a.scep") && out.lines().count() == 1,
        "{out}"
    );
    assert_eq!(fs::read_to_string(&a).unwrap(), ugly);

    assert_eq!(fmt(&[folder], "").0, Some(0));
    assert_eq!(fs::read_to_string(&a).unwrap(), good);
    assert_eq!(fs::read_to_string(dir.join("notes.txt")).unwrap(), ugly);
    assert_eq!(fmt(&["--check", folder], "").0, Some(0));

    // Windows line ends stay, and a file with an error is not touched.
    fs::write(
        &a,
        "N :i64=1
",
    )
    .unwrap();
    fs::write(
        &b, "def f(:
",
    )
    .unwrap();
    assert_eq!(fmt(&[folder], "").0, Some(65));
    assert_eq!(
        fs::read_to_string(&a).unwrap(),
        "N: i64 = 1
"
    );
    assert_eq!(
        fs::read_to_string(&b).unwrap(),
        "def f(:
"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn fmt_reads_stdin_for_editors() {
    let (code, out) = fmt(
        &["-"],
        "N :i64=1
",
    );
    assert_eq!(
        (code, out.as_str()),
        (
            Some(0),
            "N: i64 = 1
"
        )
    );
    assert_eq!(
        fmt(
            &["--check", "-"],
            "N :i64=1
"
        )
        .0,
        Some(1)
    );
    assert_eq!(
        fmt(
            &["-"],
            "def f(:
"
        )
        .0,
        Some(65)
    );
    assert_eq!(fmt(&[], "").0, Some(2));
    assert_eq!(fmt(&["no such file.scep"], "").0, Some(2));
}
