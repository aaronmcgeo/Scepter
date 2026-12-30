//! Scepter SIR: the intermediate representation, the lowering from the checked AST and a validator.
//!
//! ```text
//! AST + Checked --lower--> Program --Vizier (crate scepter-vizier)--> Program --> C or LLVM IR
//! ```

pub mod heap;
pub mod lower;
pub mod profile;
pub mod sir;
pub mod validate;

pub use heap::{erase, needs_rc, same_type};
pub use lower::{Docs, lower, lower_module, lower_tests};
pub use sir::*;
pub use validate::{successors, validate};
