//! **Vizier**, Scepter's optimizer: every pass between the lowering and the back ends, behind one
//! pipeline (docs/vizier.md).
//!
//! ```text
//! SIR --simplify--> --grad--> --fuse--> --memory (Atom Economy)--> --loops--> SIR for the C or LLVM back end
//! ```
//!
//! - `simplify`: constants, dead code, jump threading;
//! - `ad`: the derivatives that `grad` asks for (docs/grad.md);
//! - `inline`: small tensor functions into their callers;
//! - `profile`: how often each part ran the last time (docs/profiles.md);
//! - `fuse`: chains of tensor operations become kernels;
//! - `gpu`: the same kernels as compute shaders (docs/gpu.md);
//! - `rc`, `rc_opt`: reference counting and the passes that remove most of it (docs/memory-model.md);
//! - `loops`: bounds-check hoisting and aliasing proofs.
//!
//! The validator of `scepter-ir` runs after every stage, so a pass that breaks the program is found
//! here and not in the generated code.

pub mod ad;
pub mod fuse;
pub mod gpu;
pub mod inline;
pub mod loops;
pub mod overflow;
pub mod profile;
pub mod python;
pub mod rc;
pub mod rc_opt;
pub mod report;
mod short;
pub mod simplify;

use scepter_ir::{Program, validate};
use scepter_syntax::diagnostics::Diagnostic;

pub use rc::insert_rc;
pub use rc_opt::atom_economy;
pub use report::Report;
pub use simplify::optimize;

pub struct Options {
    /// Also run the passes that remove reference counting (off: `--no-rc-opt`).
    pub memory: bool,
    /// Fuse tensor operations (off: `--no-fuse`, every operation runs the reference code).
    pub fuse: bool,
    /// `--release --overflow-checks`: loops that check many numbers at once (overflow.rs).
    pub overflow: bool,
    /// The text of a profile (`--use-profile`).
    pub profile: Option<String>,
}

pub enum Error {
    /// A bug in the compiler: what the validator found, with the stage that caused it.
    Internal(Vec<String>),
    /// The program asks for a derivative that does not exist.
    NoDerivative(Vec<Diagnostic>),
    /// The profile cannot be used.
    Profile(String),
}

impl From<Vec<String>> for Error {
    fn from(problems: Vec<String>) -> Error {
        Error::Internal(problems)
    }
}

/// Run the whole pipeline.
pub fn run(program: &mut Program, opts: &Options) -> Result<Report, Error> {
    let check = |p: &Program, stage: &str| {
        validate(p).map_err(|mut e| {
            e.insert(0, format!("the SIR is invalid after {stage}:"));
            e
        })
    };
    check(program, "lowering")?;
    optimize(program)?;
    if program.funcs.iter().any(|f| f.grad_of.is_some()) {
        let python = python::Calls::of(program);
        rc_opt::share_snapshots(program, &python);
        ad::differentiate(program).map_err(Error::NoDerivative)?;
        check(program, "differentiation")?;
    }
    inline::drop_unused(program);
    profile::number(program);
    let mut found = None;
    if let Some(text) = &opts.profile {
        found = Some(profile::read(program, text).map_err(Error::Profile)?);
    }
    if opts.fuse {
        inline::inline_small(program);
    }
    if opts.fuse {
        fuse::fuse(program);
        check(program, "tensor fusion")?;
    }
    let plain = report::plain_counts(program);
    atom_economy(program, opts.memory);
    check(program, "the memory passes")?;
    if opts.overflow {
        overflow::fast_checks(program);
        check(program, "the checks for overflow")?;
    }
    short::keep_the_lock(program);
    python::hold_together(program);
    check(program, "the locks of Python")?;
    let mut report = Report::of(program, plain);
    report.profile = profile::report(program);
    report.found = found;
    Ok(report)
}
