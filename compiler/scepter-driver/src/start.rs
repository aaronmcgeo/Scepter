//! Reading the source, and starting the finished program: what can go wrong there has little to do with Scepter, so the messages
//! say what the system meant, and what helps.

use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, ExitStatus};

use scepter_sema::suggest::suggest;

use crate::cache;

/// The text of a source file. Err: the message, with a line of help if there is one.
pub fn read_text(path: &str) -> Result<String, String> {
    let file = Path::new(path);
    if file.is_dir() {
        return Err(format!(
            "{path} is a folder\n  = help: name a file, for example {}",
            file.join("main.scep").display()
        ));
    }
    let bytes = fs::read(file).map_err(|e| {
        let help = if e.kind() == io::ErrorKind::NotFound {
            others_like(file)
        } else {
            online_only(&e).unwrap_or_default().to_string()
        };
        with_help(format!("cannot read {path}: {e}"), &help)
    })?;
    match bytes.as_slice() {
        // Some editors, and Windows PowerShell, put a mark in front of UTF-8.
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8(rest.to_vec()),
        [0xff, 0xfe, ..] | [0xfe, 0xff, ..] => {
            return Err(with_help(
                format!("cannot read {path}: it is UTF-16, and has to be UTF-8"),
                "`>` of Windows PowerShell writes such files. Save it as UTF-8 in your editor",
            ));
        }
        _ => String::from_utf8(bytes),
    }
    .map_err(|e| {
        let good = e.as_bytes()[..e.utf8_error().valid_up_to()].iter();
        let line = 1 + good.filter(|b| **b == b'\n').count();
        with_help(
            format!("cannot read {path}: line {line} is not UTF-8"),
            "save it as UTF-8 in your editor",
        )
    })
}

fn with_help(message: String, help: &str) -> String {
    if help.is_empty() {
        message
    } else {
        format!("{message}\n  = help: {help}")
    }
}

/// OneDrive and the like: the name is there, and the file is not.
fn online_only(e: &io::Error) -> Option<&'static str> {
    let cloud = cfg!(windows) && matches!(e.raw_os_error(), Some(358..=404 | 426 | 434 | 475));
    cloud.then_some(
        "it is only in the cloud, and OneDrive cannot fetch it now. In the Explorer: right click, `Always keep on this device`",
    )
}

/// For a file that is not there: one with almost the same name.
fn others_like(file: &Path) -> String {
    if file.extension().is_none() && file.with_extension("scep").is_file() {
        return format!("did you mean {}?", file.with_extension("scep").display());
    }
    let folder = match file.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    if !folder.is_dir() {
        return format!("there is no folder {}", folder.display());
    }
    let names = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut there: Vec<String> = names
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.ends_with(".scep"))
        .collect();
    there.sort();
    let wanted = file.file_name().and_then(|n| n.to_str()).unwrap_or("");
    // Without the ending, which makes all of them alike.
    let stem = |n: &str| n.trim_end_matches(".scep").to_string();
    let stems: Vec<String> = there.iter().map(|n| stem(n)).collect();
    if let Some(close) = suggest(&stem(wanted), &stems) {
        let near = file.with_file_name(format!("{close}.scep"));
        return format!("did you mean {}?", near.display());
    }
    match there.as_slice() {
        [] => "there are no .scep files in this folder".to_string(),
        [one] => format!("in this folder there is {one}"),
        many => {
            let more = if many.len() > 5 { " ..." } else { "" };
            let first = many.iter().take(5).cloned().collect::<Vec<_>>();
            format!("in this folder there are {}{more}", first.join(", "))
        }
    }
}

const SCANNER: &str = "\n  A virus scanner does that with programs that it has never seen, and every program that you build is new. This is a false alarm.
  = help: exclude the folder of finished builds from the scan. In Windows: Windows Security > Virus & threat protection >
          Manage settings > Exclusions > Add an exclusion > Folder:
          ";
const REPORT: &str = "
  = help: Microsoft corrects false alarms that are reported: https://www.microsoft.com/wdsi/filesubmission";

/// A program that was just built does not start, or is not there any more.
pub fn cannot_start(exe: &Path, e: &io::Error) -> String {
    let scanner = |what: &str| {
        format!(
            "{what}: {}{SCANNER}{}{REPORT}",
            exe.display(),
            cache::root().display()
        )
    };
    match e.raw_os_error() {
        // ERROR_VIRUS_INFECTED, ERROR_VIRUS_DELETED
        Some(225 | 226) if cfg!(windows) => {
            scanner("Windows has blocked the program that was just built")
        }
        // Smart App Control, or a rule of a company
        Some(1260 | 4551) if cfg!(windows) => format!(
            "Windows does not allow programs that nobody has signed, and what you build yourself is not signed: {}
  = help: look at Windows Security > App & browser control > Smart App Control. While it is on, no compiler can make programs that
          start on this computer. On a computer of a company, ask who takes care of it",
            exe.display()
        ),
        _ if !exe.exists() => scanner("the program that was just built has disappeared"),
        Some(5) if cfg!(windows) => {
            scanner("Windows does not let the program start that was just built")
        }
        Some(13) if !cfg!(windows) => format!(
            "cannot run {}: {e}\n  = help: programs may not be started from this folder (`noexec`). Set SCEPTER_CACHE to another one",
            exe.display()
        ),
        _ => format!("cannot run {}: {e}", exe.display()),
    }
}

/// `scepter build` cannot put the program where it belongs.
pub fn cannot_copy(exe: &Path, to: &Path, e: &io::Error) -> String {
    let said = format!("cannot write {}: {e}", to.display());
    if !exe.exists() {
        return cannot_start(exe, &io::Error::from(io::ErrorKind::NotFound));
    }
    match e.raw_os_error() {
        // ERROR_SHARING_VIOLATION, and what a program that is running gives
        Some(5 | 32) if cfg!(windows) && to.is_file() => with_help(
            said,
            "is it running? End it first, or name another file with `-o`",
        ),
        Some(26) if !cfg!(windows) => with_help(
            said,
            "it is running. End it first, or name another file with `-o`",
        ),
        _ if to.is_dir() => with_help(
            said,
            "there is a folder with this name; name another file with `-o`",
        ),
        _ => with_help(said, "`-o` puts it somewhere else"),
    }
}

/// The exit code for `scepter run`, and a word about it if the program had no chance to say one.
pub fn ended(status: ExitStatus) -> i32 {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            match signal {
                9 => eprintln!(
                    "error: the program was killed (signal 9)\n  = help: the system does that when there is not enough memory"
                ),
                // Ctrl+C, the end of a terminal, `| head`, and a polite request
                1 | 2 | 13 | 15 => {}
                n => eprintln!("error: the program has crashed (signal {n})"),
            }
            return 128 + signal;
        }
    }
    let code = status.code().unwrap_or(1);
    if !cfg!(windows) {
        return code;
    }
    match code as u32 {
        0xc000_013a => 130, // Ctrl+C, as in other systems
        // Larger ones are negative numbers that a program gives itself: exit(-1).
        n @ 0xc000_0000..=0xcfff_ffff => {
            let why = match n {
                0xc000_0135 => ": a .dll file is missing",
                0xc000_0017 => ": there is not enough memory",
                0xc000_0005 => ": it used memory that is not its own",
                0xc000_001d => ": this processor does not have one of its instructions",
                0xc000_0409 | 0xc000_0374 => ": its memory was damaged",
                _ => "",
            };
            eprintln!("error: the program has crashed (0x{n:08x}){why}");
            70
        }
        _ => code,
    }
}

/// `--pause`: the window belongs to this process alone and closes with it. The words are those of Windows, in the user's language.
pub fn wait_for_a_key() {
    if cfg!(windows) {
        let system = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
        let cmd = std::path::Path::new(&system)
            .join("System32")
            .join("cmd.exe");
        let _ = Command::new(cmd).args(["/d", "/c", "pause"]).status();
    } else {
        eprint!("Press Enter to go on.");
        let _ = io::stdin().read_line(&mut String::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scanner_is_named_with_what_helps() {
        let here = std::env::current_exe().unwrap();
        let gone = here.with_file_name("not there.exe");
        let missing = io::Error::from(io::ErrorKind::NotFound);
        let said = cannot_start(&gone, &missing);
        assert!(said.contains("has disappeared") && said.contains("Exclusions"));
        assert!(
            said.contains(&cache::root().display().to_string()),
            "{said}"
        );
        if cfg!(windows) {
            for (code, word) in [
                (225, "has blocked"),
                (226, "has blocked"),
                (5, "does not let"),
                (4551, "Smart App Control"),
            ] {
                let said = cannot_start(&here, &io::Error::from_raw_os_error(code));
                assert!(said.contains(word), "{code}: {said}");
            }
        }
        // Something else is not a virus scanner.
        let said = cannot_start(&here, &io::Error::other("strange"));
        assert!(
            said.starts_with("cannot run") && !said.contains("virus"),
            "{said}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn exit_codes_of_windows() {
        use std::os::windows::process::ExitStatusExt;
        for (code, want) in [
            (0, 0),
            (3, 3),
            (256, 256),
            (0xffff_ffff, -1),
            (0xc000_013a, 130),
            (0xc000_0005, 70),
        ] {
            assert_eq!(ended(ExitStatus::from_raw(code)), want);
        }
    }

    #[cfg(unix)]
    #[test]
    fn exit_codes_of_signals() {
        use std::os::unix::process::ExitStatusExt;
        for (raw, want) in [(0, 0), (3 << 8, 3), (2, 130), (9, 137), (11, 139)] {
            assert_eq!(ended(ExitStatus::from_raw(raw)), want);
        }
    }

    #[test]
    fn source_files_in_other_letters() {
        let folder = std::env::temp_dir().join(format!("scepter read {}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let read = |name: &str, bytes: &[u8]| {
            let file = folder.join(name);
            fs::write(&file, bytes).unwrap();
            read_text(&file.display().to_string())
        };
        assert_eq!(read("mark.scep", b"\xef\xbb\xbfx").as_deref(), Ok("x"));
        let said = read("wide.scep", b"\xff\xfex\0").unwrap_err();
        assert!(
            said.contains("UTF-16") && said.contains("PowerShell"),
            "{said}"
        );
        let said = read("old.scep", b"a\nb\n\xfcber\n").unwrap_err();
        assert!(said.contains("line 3 is not UTF-8"), "{said}");

        let ask = |name: &str| read_text(&folder.join(name).display().to_string()).unwrap_err();
        assert!(ask("mark").contains("did you mean"), "{}", ask("mark"));
        assert!(
            ask("marc.scep").contains("mark.scep?"),
            "{}",
            ask("marc.scep")
        );
        assert!(ask("zzzzzz.scep").contains("there are mark.scep, old.scep"));
        assert!(ask("no/a.scep").contains("there is no folder"));
        assert!(ask("").contains("is a folder"));
        fs::remove_dir_all(&folder).unwrap();
    }
}
