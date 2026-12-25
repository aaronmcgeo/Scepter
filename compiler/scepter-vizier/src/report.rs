//! What the passes did, for `--vizier-report`.

use std::fmt;

use scepter_ir::{Func, Inst, Program};

/// `dup` and `drop` instructions per function with plain reference counting (the baseline).
pub(crate) fn plain_counts(program: &Program) -> Vec<usize> {
    let mut plain = program.clone();
    crate::insert_rc(&mut plain);
    plain.funcs.iter().map(counts).collect()
}

fn counts(f: &Func) -> usize {
    let is_count = |i: &&Inst| matches!(i, Inst::Dup { .. } | Inst::Drop { .. });
    f.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(is_count)
        .count()
}

fn kernel_text(program: &Program, i: &Inst) -> Option<(usize, String)> {
    let Inst::Kernel { kernel, reduce, .. } = i else {
        return None;
    };
    let k = &program.kernels[*kernel as usize];
    let end = reduce.map_or(String::new(), |r| {
        let axis = r.axis.map_or(String::new(), |a| a.to_string());
        format!(" then {}({axis})", r.op)
    });
    Some((k.ops() + usize::from(reduce.is_some()), k.text() + &end))
}

pub struct FuncReport {
    pub name: String,
    /// `dup` and `drop` instructions: with plain counting, and now.
    pub counts: (usize, usize),
    pub on_stack: usize,
    pub appends: usize,
    pub fast_loops: usize,
    /// Buffers the back ends may treat as not overlapping.
    pub proven_buffers: usize,
    /// The fused kernels: number of operations, and the text of each.
    pub kernels: Vec<(usize, String)>,
}

pub struct Report {
    pub funcs: Vec<FuncReport>,
    /// The functions that ran most, as text.
    pub profile: String,
    /// With a profile: how many of the functions that ran are still the same, and how many ran.
    pub found: Option<(usize, usize)>,
}

impl Report {
    pub(crate) fn of(program: &Program, plain: Vec<usize>) -> Report {
        let funcs = program.funcs.iter().zip(plain).map(|(f, before)| {
            let count = |what: fn(&Inst) -> bool| {
                f.blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .filter(|i| what(i))
                    .count()
            };
            FuncReport {
                name: f.name.clone(),
                counts: (before, counts(f)),
                on_stack: count(|i| matches!(i, Inst::NewStruct { on_stack: true, .. })),
                appends: count(|i| matches!(i, Inst::StrAppend { .. })),
                fast_loops: f.fast_loops.len(),
                kernels: f
                    .blocks
                    .iter()
                    .flat_map(|b| &b.insts)
                    .filter_map(|i| kernel_text(program, i))
                    .collect(),
                proven_buffers: f.fast_loops.iter().map(|l| l.buffers.len()).sum(),
            }
        });
        Report {
            funcs: funcs.collect(),
            profile: String::new(),
            found: None,
        }
    }
}

impl fmt::Display for Report {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{}", self.profile)?;
        writeln!(out, "Vizier report")?;
        let mut quiet = 0;
        for f in &self.funcs {
            let mut lines = Vec::new();
            let (before, after) = f.counts;
            if before != after {
                lines.push(format!("reference counting: {before} dup/drop -> {after}"));
            }
            let mut add = |n: usize, what: &str| {
                if n > 0 {
                    lines.push(format!("{n} {what}"));
                }
            };
            add(f.on_stack, "struct(s) moved to the stack");
            add(f.appends, "string concatenation(s) made in place");
            add(
                f.fast_loops,
                "loop(s) with the bounds checks hoisted in front",
            );
            add(f.proven_buffers, "buffer(s) proven not to overlap");
            for (n, text) in &f.kernels {
                lines.push(format!("kernel of {n} operation(s): {text}"));
            }
            if lines.is_empty() {
                quiet += 1;
                continue;
            }
            writeln!(out, "  {}", f.name)?;
            for l in lines {
                writeln!(out, "    {l}")?;
            }
        }
        let sum = |k: fn(&FuncReport) -> usize| self.funcs.iter().map(k).sum::<usize>();
        writeln!(
            out,
            "  in all: {} functions ({quiet} unchanged), dup/drop {} -> {}, {} on the stack, {} loops hoisted, {} tensor kernels",
            self.funcs.len(),
            sum(|f| f.counts.0),
            sum(|f| f.counts.1),
            sum(|f| f.on_stack),
            sum(|f| f.fast_loops),
            sum(|f| f.kernels.len()),
        )
    }
}
