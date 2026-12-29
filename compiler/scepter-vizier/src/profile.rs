//! Profiles (docs/profiles.md): which parts of a program run often.
//!
//! `scepter build --profile` puts a counter into every block, and the program writes them to a file when it ends.
//! `--use-profile` reads them again: branches, loops and functions then have weights, for the C compiler and LLVM.
//!
//! The counters are given out after `grad` has made its functions and before anything is inlined, so the blocks are the same
//! in both builds. The passes after that copy the number of a block along with it.

use std::collections::HashMap;
use std::fmt::Write as _;

use scepter_ir::profile::{UNKNOWN, calls};
use scepter_ir::validate::successors;
use scepter_ir::{Counted, Func, Program, Term};

const FIRST_LINE: &str = "scepter-profile 1";

/// What a function looks like, without its places in the source: moving it, or changing a comment, changes nothing.
fn hash(f: &Func) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut add = |text: &str| {
        for b in text.bytes().chain([0]) {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    for b in &f.blocks {
        for i in &b.insts {
            let text = format!("{i:?}");
            let kind: &str = text
                .split(|c: char| !c.is_alphanumeric())
                .next()
                .unwrap_or("");
            add(kind);
        }
        add(match b.term {
            Term::Jump(_) => "jump",
            Term::Branch { .. } => "branch",
            Term::Switch { .. } => "switch",
            Term::Return(_) => "return",
            Term::Trap { .. } => "trap",
            Term::Unreachable => "none",
        });
        add(&format!("{:?}", successors(&b.term)));
    }
    h
}

/// Give every block its counter.
pub(crate) fn number(program: &mut Program) {
    let mut next = 0;
    program.counted.clear();
    for f in &mut program.funcs {
        program.counted.push(Counted {
            name: f.name.replace(['\t', '\n', '"', '\\'], " "),
            hash: hash(f),
            blocks: f.blocks.len() as u32,
        });
        for b in &mut f.blocks {
            b.origin = Some(next);
            next += 1;
        }
    }
}

/// What the program writes in front of the counters of each function.
pub fn names(program: &Program) -> String {
    let mut out = String::new();
    for c in &program.counted {
        let _ = writeln!(out, "{}\t{:016x}\t{}", c.name, c.hash, c.blocks);
    }
    out
}

/// Read the file of one or several runs. Functions that have changed since then are left out.
/// Returns how many of the functions that ran were found again, and how many there are in the file.
pub(crate) fn read(program: &mut Program, text: &str) -> Result<(usize, usize), String> {
    let mut lines = text.lines();
    if lines.next() != Some(FIRST_LINE) {
        return Err("this is not a profile of Scepter".to_string());
    }
    // The same name twice (a generic function for two types) has the same key: then their order counts.
    let mut measured: HashMap<(String, u64, usize), Vec<u64>> = HashMap::new();
    let mut seen: HashMap<(String, u64), usize> = HashMap::new();
    for line in lines {
        if line == FIRST_LINE {
            seen.clear(); // another run
            continue;
        }
        let parts: Vec<&str> = line.split('\t').collect();
        let [name, hash, counts] = parts.as_slice() else {
            return Err("the profile is damaged".to_string());
        };
        let hash = u64::from_str_radix(hash, 16).map_err(|_| "the profile is damaged")?;
        let counts: Vec<u64> = counts
            .split(' ')
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| "the profile is damaged")?;
        let place = seen.entry((name.to_string(), hash)).or_insert(0);
        let sum = measured
            .entry((name.to_string(), hash, *place))
            .or_insert_with(|| vec![0; counts.len()]);
        *place += 1;
        for (s, c) in sum.iter_mut().zip(&counts) {
            *s = s.saturating_add(*c);
        }
    }
    let ran = measured
        .values()
        .filter(|c| c.first().is_some_and(|n| *n > 0))
        .count();
    let mut found = 0;
    let mut profile = Vec::new();
    let mut seen: HashMap<(String, u64), usize> = HashMap::new();
    for c in &program.counted {
        let place = seen.entry((c.name.clone(), c.hash)).or_insert(0);
        let counts = measured.get(&(c.name.clone(), c.hash, *place));
        *place += 1;
        match counts.filter(|v| v.len() == c.blocks as usize) {
            Some(v) => {
                found += usize::from(v[0] > 0);
                profile.extend(v);
            }
            None => profile.extend(std::iter::repeat_n(UNKNOWN, c.blocks as usize)),
        }
    }
    program.profile = profile;
    Ok((found, ran))
}

/// The functions that ran most, for `--vizier-report`.
pub(crate) fn report(program: &Program) -> String {
    if program.profile.is_empty() {
        return String::new();
    }
    let work = |f: &Func| -> u128 {
        let known = |b| program.count(b).filter(|c| *c != UNKNOWN).unwrap_or(0);
        f.blocks
            .iter()
            .map(|b| u128::from(known(b)) * (b.insts.len() as u128 + 1))
            .sum()
    };
    let mut all: Vec<(u128, &Func)> = program.funcs.iter().map(|f| (work(f), f)).collect();
    let total: u128 = all.iter().map(|a| a.0).sum::<u128>().max(1);
    all.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    let mut out =
        String::from("profile: the part of all instructions, and how often each was called\n");
    for (n, f) in all.iter().take(12).filter(|a| a.0 > 0) {
        let part = (*n * 1000 / total) as f64 / 10.0;
        let _ = writeln!(
            out,
            "  {part:5.1}%  {:>12}  {}",
            calls(program, f).unwrap_or(0),
            f.name
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use scepter_ir::{Block, Runs};

    fn block(term: Term, origin: u32) -> Block {
        Block {
            insts: vec![],
            term,
            origin: Some(origin),
        }
    }

    fn program(counts: &[u64]) -> Program {
        let branch = Term::Branch {
            cond: 0,
            then_block: 1,
            else_block: 2,
        };
        // 0 -> 1 or 2; 1 -> 2: block 2 has two ways in.
        let blocks = vec![
            block(branch, 0),
            block(Term::Jump(2), 1),
            block(Term::Return(None), 2),
        ];
        let mut p = Program {
            structs: vec![],
            enums: vec![],
            globals: vec![],
            funcs: vec![],
            init: None,
            main: 0,
            exports: None,
            runs: false,
            kernels: vec![],
            counted: vec![],
            profile: counts.to_vec(),
        };
        p.funcs.push(Func {
            name: "f".to_string(),
            params: vec![],
            ret: scepter_sema::Type::Error,
            locals: vec![],
            blocks,
            span: scepter_syntax::source::Span::default(),
            par_body: false,
            runs: Runs::Loop,
            fast_loops: vec![],
            grad_of: None,
        });
        p
    }

    #[test]
    fn runs_add_up_and_changed_functions_are_left_out() {
        let mut p = program(&[]);
        number(&mut p);
        let h = p.counted[0].hash;
        let run = |a: u64| format!("{FIRST_LINE}\nf\t{h:016x}\t{a} 1 {a}\nold\t{h:016x}\t9 9\n");
        assert_eq!(read(&mut p, &(run(5) + &run(7))), Ok((1, 2)));
        assert_eq!(p.profile, [12, 2, 12]);
        let other = format!("{FIRST_LINE}\nf\t{:016x}\t1 1 1\n", h ^ 1);
        assert_eq!(read(&mut p, &other), Ok((0, 1)));
        assert_eq!(calls(&p, &p.funcs[0]), None);
    }

    #[test]
    fn damaged_files_are_errors() {
        let mut p = program(&[]);
        number(&mut p);
        for text in [
            "",
            "hello",
            "scepter-profile 1\nf",
            "scepter-profile 1\nf\tx\t1",
            "scepter-profile 1\nf\t1\t1 x",
        ] {
            assert!(read(&mut p, text).is_err(), "{text}");
        }
        assert_eq!(read(&mut p, FIRST_LINE), Ok((0, 0)));
    }
}
