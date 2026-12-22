//! The C back end: SIR to C11, plus the runtime that every compiled program is linked with.
//!
//! The runtime (`runtime/scepter_rt.h` and `runtime/scepter_rt.c`) is embedded in the compiler with
//! `include_str!`, so a `scepter` binary needs nothing next to it: the driver writes both files
//! beside the generated C and calls the C compiler.

mod ctypes;
mod emit;

pub use emit::{Helpers, Options, generate};

/// The runtime header, included by every generated program.
pub const RUNTIME_H: &str = include_str!("../../../runtime/scepter_rt.h");

/// The runtime source: errors, the allocator, text formatting.
pub const RUNTIME_C: &str = include_str!("../../../runtime/scepter_rt.c");
