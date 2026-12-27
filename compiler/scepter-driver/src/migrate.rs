//! `scepter migrate`: renames the files of v0.4 (`.sct`) to `.scep`, below a folder.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use scepter_syntax::modules::is_old_name;

use crate::{EXIT_OK, EXIT_USAGE};

/// Some file could not be renamed.
const EXIT_LEFT: u8 = 1;

pub fn run(paths: &[String], dry_run: bool) -> u8 {
    let here = [".".to_string()];
    let given = if paths.is_empty() { &here } else { paths };
    if let Some(path) = given.iter().find(|p| !Path::new(p).exists()) {
        eprintln!("error: cannot find {path}");
        return EXIT_USAGE;
    }
    let mut files = Vec::new();
    let mut left = 0;
    for path in given {
        left += find(Path::new(path), true, &mut files);
    }
    // Folders that are given may contain each other.
    let mut seen = HashSet::new();
    files.retain(|f| seen.insert(fs::canonicalize(f).unwrap_or_else(|_| f.clone())));
    let mut done = 0;
    for old in &files {
        let new = old.with_extension("scep");
        let (from, to) = (shown(old), shown(&new));
        // `rename` would replace what is there, also a link that leads nowhere.
        let result = if fs::symlink_metadata(&new).is_ok() {
            Err("there is a file with the new name already".to_string())
        } else if dry_run {
            Ok(())
        } else {
            fs::rename(old, &new).map_err(|e| e.to_string())
        };
        match result {
            Ok(()) => {
                done += 1;
                println!("{from} -> {to}");
            }
            Err(why) => {
                left += 1;
                eprintln!("error: {from} was not renamed: {why}");
            }
        }
    }
    let what = if dry_run {
        "would be renamed"
    } else {
        "renamed"
    };
    println!("{done} of {} files {what}", files.len());
    if left > 0 { EXIT_LEFT } else { EXIT_OK }
}

/// The old files at or below `path`, in order. Hidden folders, `target` and links are left alone, unless they are given. The
/// answer is how many folders could not be read.
fn find(path: &Path, given: bool, out: &mut Vec<PathBuf>) -> usize {
    let info = if given {
        fs::metadata(path)
    } else {
        fs::symlink_metadata(path)
    };
    let Ok(info) = info else { return 0 };
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    if info.is_file() && is_old_name(&name) {
        out.push(path.to_path_buf());
    }
    if !info.is_dir() || !given && (name.starts_with('.') || name == "target") {
        return 0;
    }
    match fs::read_dir(path) {
        Ok(all) => {
            let mut inside: Vec<PathBuf> = all.flatten().map(|e| e.path()).collect();
            inside.sort();
            inside.iter().map(|p| find(p, false, out)).sum()
        }
        Err(e) => {
            eprintln!("error: cannot read {}: {e}", shown(path));
            1
        }
    }
}

fn shown(path: &Path) -> String {
    let path = path.strip_prefix(".").unwrap_or(path);
    path.display().to_string().replace('\\', "/")
}
