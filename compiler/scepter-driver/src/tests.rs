//! `scepter test`: runs the program with the tests, and goes on behind a test that has ended it.
//!
//! A test that fails says so itself (runtime/testing/sct_test.c). One that crashes, or whose case takes too long, ends the
//! whole program. Before each test the program writes down where it is, so the rest can still run: in a new program.

use std::path::Path;
use std::process::Command;

use crate::{Options, start};

/// What the program has written down: which test, how many ran and failed before it ended, and what it did.
struct State {
    number: String,
    tests: u64,
    failures: u64,
    what: String,
    name: String,
    token: String,
}

fn read(file: &Path) -> Option<State> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut lines = text.lines().map(str::to_string);
    Some(State {
        number: lines.next()?,
        tests: lines.next()?.parse().ok()?,
        failures: lines.next()?.parse().ok()?,
        what: lines.next()?,
        name: lines.next()?,
        token: lines.next().unwrap_or_default(),
    })
}

/// `again`: the file and the options for the line that says how to run one test again.
pub fn run(program: &mut Command, exe: &Path, again: &str, opts: &Options) -> Result<i32, String> {
    let file = std::env::temp_dir().join(format!("scepter-test-{}.txt", std::process::id()));
    program.env("SCEPTER_TEST_STATE", &file);
    let given = |name: &str| opts.test.iter().find(|(n, _)| *n == name).map(|(_, v)| v);
    let result = loop {
        let _ = std::fs::remove_file(&file);
        let status = match program.status() {
            Ok(s) => s,
            Err(e) => break Err(start::cannot_start(exe, &e)),
        };
        let code = start::ended(status);
        // Without a state it did not come to the first test. Then there is nothing to go on with.
        let Some(s) = read(&file).filter(|s| s.what != "done") else {
            break Ok(code);
        };
        let replays = given("SCEPTER_TEST_REPLAY").is_some();
        let start = if replays { "" } else { "FAIL  " };
        if s.what == "time" {
            let limit = given("SCEPTER_TEST_TIMEOUT").map_or("10", String::as_str);
            println!(
                "{start}{}: a case takes longer than {limit} s (`--timeout`)",
                s.name
            );
        } else {
            println!("{start}{}: a case has ended the program", s.name);
        }
        if replays {
            break Ok(1);
        }
        if s.what == "time" {
            println!("  again: scepter test {again} --replay {}", s.token);
        } else {
            println!("  again: scepter test {again} --only {}", s.name);
        }
        let behind = format!("{} {} {}", s.number, s.tests, s.failures + 1);
        program.env("SCEPTER_TEST_BEHIND", behind);
    };
    let _ = std::fs::remove_file(&file);
    result
}
