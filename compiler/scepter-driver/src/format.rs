//! `scepter fmt`: format files in place, or only say which ones would change (`--check`).

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use scepter_syntax::fmt::{FmtError, format};
use scepter_syntax::modules::old_extension_error;
use scepter_syntax::source::Source;

use crate::{EXIT_COMPILE_ERROR, EXIT_INTERNAL, EXIT_OK, EXIT_USAGE, compile_error};

/// `--check`: at least one file is not formatted.
const EXIT_WOULD_CHANGE: u8 = 1;

pub fn run(paths: &[String], check: bool) -> u8 {
    let mut files = Vec::new();
    for path in paths {
        if path == "-" {
            files.push(PathBuf::from(path));
        } else if let Err(e) = find(Path::new(path), true, &mut files) {
            eprintln!("error: cannot read {path}: {e}");
            return EXIT_USAGE;
        }
    }
    let (mut changed, mut worst) = (0, EXIT_OK);
    for file in &files {
        match one(file, check) {
            Ok(true) => changed += 1,
            Ok(false) => {}
            Err(code) => worst = worst.max(code),
        }
    }
    if paths != ["-"] {
        let what = if check { "would change" } else { "changed" };
        eprintln!("{changed} of {} files {what}", files.len());
    }
    match worst {
        EXIT_OK if check && changed > 0 => EXIT_WOULD_CHANGE,
        code => code,
    }
}

/// The Scepter files at or below `path`, also those with the old extension, which are an error then. Hidden folders and `target`
/// are skipped.
fn find(path: &Path, given: bool, out: &mut Vec<PathBuf>) -> io::Result<()> {
    if !fs::metadata(path)?.is_dir() {
        if given || path.extension().is_some_and(|e| e == "scep" || e == "sct") {
            out.push(path.to_path_buf());
        }
        return Ok(());
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if !given && (name.starts_with('.') || name == "target") {
        return Ok(());
    }
    let mut inside: Vec<PathBuf> = fs::read_dir(path)?
        .map(|e| e.map(|e| e.path()))
        .collect::<io::Result<_>>()?;
    inside.sort();
    inside.iter().try_for_each(|p| find(p, false, out))
}

/// Format one file. Ok(true): it was not formatted. Err: the exit code, after the message.
fn one(path: &Path, check: bool) -> Result<bool, u8> {
    let stdin = path == Path::new("-");
    let name = path.display().to_string().replace('\\', "/");
    if let Some(error) = old_extension_error(&name) {
        eprintln!("{error}");
        return Err(EXIT_COMPILE_ERROR);
    }
    let mut bytes = Vec::new();
    let read = if stdin {
        io::stdin().read_to_end(&mut bytes).map(|_| ())
    } else {
        fs::read(path).map(|b| bytes = b)
    };
    let fail = |code: u8, what: String| {
        eprintln!("error: {what}");
        code
    };
    read.map_err(|e| fail(EXIT_USAGE, format!("cannot read {name}: {e}")))?;
    let old = String::from_utf8(bytes)
        .map_err(|_| fail(EXIT_USAGE, format!("cannot read {name}: not UTF-8")))?;
    let source = Source::new(&name, &old.replace("\r\n", "\n").replace('\r', "\n"));
    let mut new = match format(&source) {
        Ok(text) => text,
        Err(FmtError::Syntax(e)) => {
            compile_error(&e.diagnostics, &source);
            return Err(EXIT_COMPILE_ERROR);
        }
        Err(FmtError::Changed) => {
            let what = format!(
                "`scepter fmt` would have changed the meaning of {name}, so it did nothing (a bug in the formatter)"
            );
            return Err(fail(EXIT_INTERNAL, what));
        }
    };
    // A file keeps its kind of line ends.
    if old.contains("\r\n") {
        new = new.replace('\n', "\r\n");
    }
    let changed = new != old;
    if stdin && !check {
        let written = io::stdout().write_all(new.as_bytes());
        written.map_err(|e| fail(EXIT_USAGE, format!("cannot write: {e}")))?;
    } else if changed && check {
        println!("{name}");
    } else if changed {
        let written = fs::write(path, new);
        written.map_err(|e| fail(EXIT_USAGE, format!("cannot write {name}: {e}")))?;
    }
    Ok(changed)
}
