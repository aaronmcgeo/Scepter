//! The LLVM back end: SIR to textual LLVM IR, compiled by clang (no LLVM libraries are linked).
//!
//! An LLVM build has two halves (docs/compiler-architecture.md):
//!
//! - **the IR** (`prog.ll`): every function's control flow, calls, scalar arithmetic with the
//!   debug-build overflow checks, comparisons, struct fields, list items with bounds checks,
//!   `range` loops and reference counting. Locals are stack slots with the exact C size and
//!   alignment; LLVM's optimizer turns the scalar ones into registers.
//! - **the helpers** (`helpers.c`, from `scepter_codegen_c::Helpers`): the type declarations, and a
//!   C function for every other instruction (printing, strings, enums, list and dict methods,
//!   conversions, intrinsics), made from the C back end's own code for it. Only pointers cross
//!   between the halves. With LTO (release builds, when `lld` is there) clang inlines them.
//!
//! Both halves and the runtime are compiled by the same clang, so they agree on layout; the
//! helper file asserts every size and offset the IR assumes.

mod emit;
mod layout;

pub use emit::{Options, Output, generate};
