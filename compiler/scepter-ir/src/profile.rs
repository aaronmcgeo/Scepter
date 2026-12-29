//! What a profile says about the control flow of a function (scepter_vizier::profile reads the file).

use crate::validate::successors;
use crate::{Func, Program};

/// What a program that counts needs to know.
#[derive(Clone, Debug)]
pub struct Counting {
    /// A line for every function (`scepter_vizier::profile::names`).
    pub names: String,
    /// Where the counts go, unless SCEPTER_PROFILE says something else.
    pub file: String,
}

/// The count of a block that is not in the profile.
pub const UNKNOWN: u64 = u64::MAX;

/// How often the ways out of the blocks of a function were taken.
pub struct Weights<'a> {
    program: &'a Program,
    f: &'a Func,
    /// For each block: from how many places it can be reached.
    ways: Vec<u32>,
}

impl<'a> Weights<'a> {
    /// None without a profile.
    pub fn new(program: &'a Program, f: &'a Func) -> Option<Weights<'a>> {
        if program.profile.is_empty() {
            return None;
        }
        let mut ways = vec![0; f.blocks.len()];
        for to in f.blocks.iter().flat_map(|b| successors(&b.term)) {
            ways[to as usize] += 1;
        }
        Some(Weights { program, f, ways })
    }

    fn known(&self, block: usize) -> Option<u64> {
        let count = self.program.count(&self.f.blocks[block]);
        count.filter(|c| *c != UNKNOWN)
    }

    /// The ways out of block `b`, if the counts say it: a block that can be reached from one place only was reached from there
    /// each time. If one way is not known, it is what the others leave over.
    pub fn out_of(&self, b: usize) -> Option<Vec<u64>> {
        let out = successors(&self.f.blocks[b].term);
        if out.len() < 2 {
            return None;
        }
        let alone = |t: &u32| self.ways[*t as usize] == 1;
        let mut counts: Vec<Option<u64>> = out
            .iter()
            .map(|t| self.known(*t as usize).filter(|_| alone(t)))
            .collect();
        if counts.iter().filter(|c| c.is_none()).count() == 1 {
            let rest = self.known(b)?.saturating_sub(counts.iter().flatten().sum());
            counts.iter_mut().for_each(|c| *c = c.or(Some(rest)));
        }
        let counts: Vec<u64> = counts.into_iter().collect::<Option<_>>()?;
        counts.iter().any(|c| *c > 0).then_some(counts)
    }
}

/// How often a function was called.
pub fn calls(program: &Program, f: &Func) -> Option<u64> {
    program.count(f.blocks.first()?).filter(|c| *c != UNKNOWN)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Block, Runs, Term};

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

    fn ways(p: &Program, b: usize) -> Option<Vec<u64>> {
        Weights::new(p, &p.funcs[0])?.out_of(b)
    }

    #[test]
    fn a_way_that_is_not_known_is_what_is_left() {
        let p = program(&[100, 30, 100]);
        assert_eq!(ways(&p, 0), Some(vec![30, 70]));
        assert_eq!(ways(&p, 1), None); // only one way out
        assert_eq!(calls(&p, &p.funcs[0]), Some(100));
        let none = program(&[]);
        assert_eq!(ways(&none, 0), None);
        assert_eq!(calls(&none, &none.funcs[0]), None);
        let never = program(&[0, 0, 0]);
        assert_eq!(ways(&never, 0), None);
    }
}
