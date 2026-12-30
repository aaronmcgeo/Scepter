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

// ---- the build cache ----

/// A folder for one test, with a cache in it, and `scepter` with both.
struct Place {
    dir: PathBuf,
}

impl Place {
    fn new(name: &str) -> Place {
        let dir = std::env::temp_dir().join(format!("scepter {name} {}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("work")).unwrap();
        Place { dir }
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.dir.join("work").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(SCEPTER);
        c.args(args).current_dir(self.dir.join("work"));
        c.env("SCEPTER_CACHE", self.dir.join("cache"));
        c.env_remove("SCEPTER_CACHE_MB");
        c
    }

    fn run(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let out = self.command(args).output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    }

    /// The names in a folder.
    fn list(&self, folder: &str) -> Vec<String> {
        let all = fs::read_dir(self.dir.join(folder)).into_iter().flatten();
        let mut names: Vec<_> = all
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    /// The entries of programs in the cache.
    fn programs(&self) -> Vec<String> {
        let hash = |n: &String| n.len() == 16 && n.bytes().all(|b| b.is_ascii_hexdigit());
        self.list("cache").into_iter().filter(hash).collect()
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn prints(text: &str) -> String {
    format!("def main():\n    print(\"{text}\")\n")
}

#[test]
fn running_a_program_leaves_nothing_next_to_it() {
    if !have_c_compiler() {
        return;
    }
    let p = Place::new("clean folder");
    p.write("a.scep", &prints("hello"));
    // Without the variable, as for everybody: in the user's own folder.
    let mut c = p.command(&["run", "a.scep"]);
    c.env_remove("SCEPTER_CACHE").env_remove("XDG_CACHE_HOME");
    let home = p.dir.join("home");
    c.env(
        if cfg!(windows) {
            "LOCALAPPDATA"
        } else {
            "HOME"
        },
        &home,
    );
    let out = c.output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        "hello",
        "{out:?}"
    );
    let want = match std::env::consts::OS {
        "windows" => "Scepter/cache",
        "macos" => "Library/Caches/Scepter",
        _ => ".cache/scepter",
    };
    assert!(home.join(want).join("tidied").exists(), "{out:?}");
    assert_eq!(p.list("work"), ["a.scep"]);
    // `build` writes what it was asked for, and nothing else.
    assert_eq!(p.run(&["build", "a.scep"]).0, Some(0));
    assert_eq!(
        p.list("work"),
        [
            format!("a{}", std::env::consts::EXE_SUFFIX),
            "a.scep".to_string()
        ]
    );
}

/// The next version of a C compiler has new warnings, and nobody who builds a program can do anything about them. In the tests of
/// Scepter they are errors.
#[test]
fn a_warning_of_the_c_compiler_stops_nobody() {
    if !have_c_compiler() {
        return;
    }
    let p = Place::new("warnings");
    p.write("a.scep", &prints("hello"));
    let run = |strict: bool| {
        let mut c = p.command(&["run", "a.scep"]);
        c.env("SCEPTER_CFLAGS", "-Wdeclaration-after-statement");
        c.env_remove("SCEPTER_WERROR");
        if strict {
            c.env("SCEPTER_WERROR", "1");
        }
        c.output().unwrap()
    };
    // First as an error: what was built once is not built again.
    let out = run(true);
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.code() == Some(101) && text.contains("rejected"),
        "{out:?}"
    );
    let out = run(false);
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success() && text.trim() == "hello", "{out:?}");
}

/// Four compilers with the same program and an empty cache, first alone, then while somebody empties it: each of them
/// starts again.
#[test]
fn compilers_at_the_same_time_do_not_disturb_each_other() {
    if !have_c_compiler() {
        return;
    }
    let p = Place::new("at once");
    p.write("a.scep", &prints("hello"));
    for cleaning in [false, true] {
        assert_eq!(p.run(&["clean"]).0, Some(0));
        let start = |_| {
            let mut c = p.command(&["run", "a.scep"]);
            c.stdout(std::process::Stdio::piped());
            c.stderr(std::process::Stdio::piped()).spawn().unwrap()
        };
        let all: Vec<_> = (0..4).map(start).collect();
        // On Windows, what a compiler has open right now cannot be deleted. So: until something was deleted, twice.
        let mut hits = 0;
        for _ in 0..if cleaning { 400 } else { 0 } {
            let (_, out, err) = p.run(&["clean"]);
            assert!(out.contains("freed"), "{out}{err}");
            hits += usize::from(!out.starts_with("0 bytes"));
            if hits == 2 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        for c in all {
            let out = c.wait_with_output().unwrap();
            let said = String::from_utf8_lossy(&out.stdout).trim().to_string();
            assert_eq!(
                (out.status.code(), said.as_str()),
                (Some(0), "hello"),
                "cleaning: {cleaning}, {out:?}"
            );
        }
        assert_eq!(hits > 0, cleaning, "nothing was there to clean");
        if !cleaning {
            // One program, whole, and nothing of the others is left.
            let [entry] = &p.programs()[..] else {
                panic!("{:?}", p.list("cache"));
            };
            let inside = p.list(&format!("cache/{entry}"));
            assert!(
                inside.contains(&format!("prog{}", std::env::consts::EXE_SUFFIX)),
                "{inside:?}"
            );
            assert!(
                inside
                    .iter()
                    .all(|n| !n.bytes().all(|b| b.is_ascii_digit())),
                "{inside:?}"
            );
        }
    }
}

#[test]
fn clean_deletes_what_it_says() {
    if !have_c_compiler() {
        return;
    }
    let p = Place::new("clean");
    p.write("one/a.scep", &prints("one"));
    p.write("two/a.scep", &prints("two"));
    for file in ["one/a.scep", "two/a.scep"] {
        assert_eq!(p.run(&["run", file]).0, Some(0));
    }
    let (code, out, _) = p.run(&["cache", "info"]);
    assert!(
        code == Some(0) && out.contains("programs: 2, ") && out.contains("of at most 2.00 GB"),
        "{out}"
    );
    let (code, out, err) = p.run(&["clean", "--project", "one"]);
    assert!(
        code == Some(0) && out.starts_with("1 build of "),
        "{out}{err}"
    );
    assert_eq!(p.programs().len(), 1);
    // Built again, and the rest of the cache is still there.
    assert_eq!(p.run(&["run", "one/a.scep"]).1, "one\n");
    let (_, out, _) = p.run(&["clean", "--project"]);
    assert!(out.starts_with("2 builds of "), "{out}");
    assert!(p.list("cache").iter().any(|n| n.starts_with("rt-")));

    // What is not understood deletes nothing.
    for wrong in [
        &["clean", "one"][..],
        &["clean", "--", "one"],
        &["clean", "--release"],
        &["clean", "--project", "--legacy"],
        &["clean", "--project", "nowhere"],
        &["run", "one/a.scep", "--project"],
        &["cache"],
        &["cache", "clean"],
    ] {
        assert_eq!(p.run(wrong).0, Some(2), "{wrong:?}");
    }
    assert!(p.list("cache").iter().any(|n| n.starts_with("rt-")));
    let (code, out, _) = p.run(&["clean"]);
    assert!(code == Some(0) && out.contains(" freed in "), "{out}");
    // Which C compilers work is still known, if somebody had to find out.
    let mut left = p.list("cache");
    left.retain(|n| n != "compilers");
    assert_eq!(left, ["CACHEDIR.TAG"]);

    // Not even in a folder with only one thing, which happens to have a name that Scepter uses too.
    p.write("../only/gpu/pictures.bin", "mine");
    let mut c = p.command(&["clean"]);
    let out = c.env("SCEPTER_CACHE", p.dir.join("only")).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(p.dir.join("only/gpu/pictures.bin").exists());
    // A folder with other things in it is used, but nothing is deleted there.
    p.write("../mixed/thesis.txt", "years of work");
    p.write("../mixed/gpu/pictures.txt", "mine");
    for args in [&["run", "one/a.scep"][..], &["clean"]] {
        let mut c = p.command(args);
        let out = c
            .env("SCEPTER_CACHE", p.dir.join("mixed"))
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(i32::from(args[0] == "clean")),
            "{out:?}"
        );
    }
    assert!(p.dir.join("mixed/gpu/pictures.txt").exists() && p.list("mixed").len() > 2);
    // A cache that cannot be read is not an empty one.
    p.write("../file", "");
    for args in [&["clean"][..], &["cache", "info"]] {
        let mut c = p.command(args);
        let out = c.env("SCEPTER_CACHE", p.dir.join("file")).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("error: cannot "),
            "{out:?}"
        );
    }
}

/// What `scepter doctor` says to people and to programs. Without internet: nothing is asked.
#[test]
fn the_doctor_looks_and_changes_nothing() {
    let p = Place::new("doctor");
    let mut c = p.command(&["doctor", "--json"]);
    let out = c.env("SCEPTER_FETCH", "0").output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(
        text.starts_with('{') && text.contains(r#""id":"compiler""#),
        "{text}"
    );
    // It has built a program, and nothing of that is left.
    if have_c_compiler() {
        assert!(text.contains("was built and run in"), "{text}");
        assert_eq!(p.programs(), Vec::<String>::new());
    }
    // A compiler that is there and cannot do it, although it is known as one that works
    p.write(&format!("bad/gcc{}", std::env::consts::EXE_SUFFIX), "");
    fs::copy(
        SCEPTER,
        p.dir
            .join("work/bad")
            .join(format!("gcc{}", std::env::consts::EXE_SUFFIX)),
    )
    .unwrap();
    let mut c = p.command(&["doctor"]);
    c.env("SCEPTER_FETCH", "0").env("SCEPTER_CC", "bad/gcc");
    if cfg!(windows) {
        c.env("SCEPTER_CC", "bad/gcc.exe");
    }
    let out = c.output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("could not be built and run"), "{text}");
    fs::remove_dir_all(p.dir.join("work/bad")).unwrap();
    let mut c = p.command(&["doctor"]);
    c.env("SCEPTER_FETCH", "0")
        .env("SCEPTER_CC", "no-such-compiler");
    let out = c.output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    assert_eq!(out.status.code(), Some(1), "{text}");
    assert!(text.contains("SCEPTER_CC is `no-such-compiler`"), "{text}");
    assert!(text.contains("-> remove SCEPTER_CC"), "{text}");
    assert_eq!(p.list("work"), Vec::<String>::new());
    for wrong in [
        &["doctor", "--jason"][..],
        &["toolchain"],
        &["toolchain", "remove"],
        &["toolchain", "install", "--archive"],
        &["toolchain", "install", "--again", "--if-needed"],
        &["run", "a.scep", "--again"],
        &["run", "a.scep", "--if-needed"],
        &["run", "a.scep", "--archive", "b"],
    ] {
        assert_eq!(p.run(wrong).0, Some(2), "{wrong:?}");
    }
}

/// Without a compiler: it says so if it may not fetch one, and does not take any file for zig.
#[test]
fn a_computer_without_a_compiler() {
    let p = Place::new("no compiler");
    p.write("a.scep", &prints("hello"));
    p.write("zig.zip", "PK, but nothing else");
    let bare = |args: &[&str]| {
        let mut c = p.command(args);
        c.env_remove("SCEPTER_CC").env("PATH", p.dir.join("empty"));
        c.env("SCEPTER_TOOLCHAIN", p.dir.join("toolchain"));
        c.env("SCEPTER_ZIG_URL", "http://127.0.0.1:9");
        let out = c.env("SCEPTER_FETCH", "0").output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };
    let (code, err) = bare(&["run", "a.scep"]);
    assert!(
        code == Some(101) && err.contains("SCEPTER_FETCH=0"),
        "{err}"
    );
    // Somebody has chosen one, so none is fetched, whatever that one can do.
    let mut c = p.command(&["toolchain", "install", "--if-needed"]);
    c.env("SCEPTER_CC", SCEPTER)
        .env("PATH", p.dir.join("empty"));
    c.env("SCEPTER_TOOLCHAIN", p.dir.join("toolchain"));
    let out = c
        .env("SCEPTER_ZIG_URL", "http://127.0.0.1:9")
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && text.contains("(SCEPTER_CC)"),
        "{out:?}"
    );
    // The installer asks like this; nothing is fetched, and that is no error.
    let (code, err) = bare(&["toolchain", "install", "--if-needed"]);
    assert!(code == Some(0) && err.is_empty(), "{err}");
    assert_eq!(bare(&["toolchain", "install"]).0, Some(1));
    let (code, err) = bare(&["toolchain", "install", "--archive", "zig.zip"]);
    assert!(code == Some(1) && err.contains("its SHA-256 is"), "{err}");
    assert_eq!(p.list("toolchain"), Vec::<String>::new());
}

/// The first build with zig fails, and its folder is the first thing in a new cache: that is a cache nevertheless.
#[test]
fn a_new_cache_is_marked_before_anything_is_in_it() {
    let p = Place::new("mark");
    p.write("a.scep", &prints("hello"));
    let zig = p.dir.join(format!("zig{}", std::env::consts::EXE_SUFFIX));
    fs::copy(SCEPTER, &zig).unwrap(); // knows nothing of what zig is asked
    let mut c = p.command(&["run", "a.scep"]);
    assert!(!c.env("SCEPTER_CC", &zig).output().unwrap().status.success());
    assert!(p.list("cache").contains(&"CACHEDIR.TAG".to_string()));
    let (code, out, err) = p.run(&["clean"]);
    assert_eq!(code, Some(0), "{out}{err}");
}

/// Windows does not delete a program that is running. Then `clean` says so, and does not blame anybody else.
#[test]
fn clean_while_a_program_is_running() {
    if !have_c_compiler() {
        return;
    }
    let p = Place::new("running");
    p.write(
        "wait.scep",
        "from std import io


def main():
    print(len(io.read_lines()))
",
    );
    assert_eq!(p.run(&["build", "wait.scep"]).0, Some(0));
    let exe = format!("wait{}", std::env::consts::EXE_SUFFIX);
    let entry = p.dir.join("work/old/.scepter-build/0123456789abcdef");
    fs::create_dir_all(&entry).unwrap();
    fs::rename(p.dir.join("work").join(&exe), entry.join(&exe)).unwrap();
    let mut running = Command::new(entry.join(&exe));
    running.stdin(std::process::Stdio::piped());
    running.stdout(std::process::Stdio::null());
    let mut running = running.spawn().unwrap();
    let (code, out, err) = p.run(&["clean", "--legacy", "old"]);
    if cfg!(windows) {
        assert_eq!(code, Some(1), "{out}{err}");
        assert!(
            out.contains("stays for now") && !out.contains("not a build"),
            "{out}"
        );
        assert!(
            err.contains("1 entry could not be deleted (") && err.contains("is running"),
            "{err}"
        );
    } else {
        assert_eq!(code, Some(0), "{out}{err}");
    }
    drop(running.stdin.take()); // the end of its input
    running.wait().unwrap();
    let (code, out, err) = p.run(&["clean", "--legacy", "old"]);
    assert_eq!(code, Some(0), "{out}{err}");
    assert_eq!(p.list("work/old"), Vec::<String>::new());
}

#[test]
fn old_build_folders_are_named_once_and_deleted_only_on_request() {
    if !have_c_compiler() {
        return;
    }
    let p = Place::new("legacy");
    p.write("a.scep", &prints("hello"));
    p.write(".scepter-build/0123456789abcdef/prog.c", "old");
    p.write(".scepter-build/gpu/x.bin", "old");
    p.write("in/.scepter-build/rt-0123456789abcdef/scepter_rt.o", "old");
    p.write("in/.scepter-build/mine.txt", "not from Scepter");
    p.write(".git/.scepter-build/0123456789abcdef/prog.c", "hidden");
    let (code, out, err) = p.run(&["run", "a.scep"]);
    assert_eq!((code, out.as_str()), (Some(0), "hello\n"));
    assert_eq!(err.matches("scepter clean --legacy").count(), 1, "{err}");
    assert_eq!(p.run(&["run", "a.scep"]).2, "");
    // For a program somewhere else, the advice says where.
    p.write("far/b.scep", &prints("far"));
    p.write("far/.scepter-build/0123456789abcdef/prog.c", "old");
    let (_, _, err) = p.run(&["run", "far/b.scep"]);
    assert!(err.contains("scepter clean --legacy \"far\""), "{err}");
    p.write(
        "far/.scepter-build/CACHEDIR.TAG",
        "Signature: 8a477f597d28d172789f06886806bc55\n# Finished builds of Scepter.",
    );
    let (_, out, _) = p.run(&["clean", "--legacy", "far/.scepter-build"]);
    assert!(out.contains("1 old folder, "), "{out}");
    assert_eq!(p.list("work/far"), ["b.scep"]);
    fs::remove_dir_all(p.dir.join("work/far")).unwrap();
    let (code, out, err) = p.run(&["clean"]); // the cache, not these
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(
        p.dir
            .join("work/.scepter-build/0123456789abcdef/prog.c")
            .exists()
    );

    let (code, out, err) = p.run(&["clean", "--legacy"]);
    assert_eq!(code, Some(0), "{out}{err}");
    assert!(
        out.contains("2 old folders") && out.contains("stays, because"),
        "{out}"
    );
    assert_eq!(p.list("work"), [".git", "a.scep", "in"]);
    assert_eq!(p.list("work/in/.scepter-build"), ["mine.txt"]);
    assert!(
        p.dir
            .join("work/.git/.scepter-build/0123456789abcdef")
            .exists()
    );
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
