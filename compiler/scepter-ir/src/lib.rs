//! Scepter SIR: the intermediate representation, the lowering from the checked AST, a validator
//! and a few simple passes. The C back end reads only this crate's output.
//!
//! ```text
//! AST + Checked --lower--> Program --passes (validated after each)--> Program --> C
//! ```

pub mod lower;
pub mod passes;
pub mod rc;
pub mod sir;
pub mod validate;

pub use lower::lower;
pub use passes::optimize;
pub use rc::{insert_rc, needs_rc};
pub use sir::*;
pub use validate::validate;
