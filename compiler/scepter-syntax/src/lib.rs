//! Scepter front end: source files and spans, diagnostics, tokens, the lexer, the AST and the
//! parser. Everything downstream (sema, SIR, codegen) starts from the `ast::Module` built here.
//!
//! ```
//! use scepter_syntax::{lexer::lex, parser::parse, source::Source};
//! let source = Source::new("t.scep", "def main():\n    print(1 + 2)\n");
//! let tokens = lex(&source).unwrap();
//! let module = parse(tokens).unwrap();
//! assert_eq!(module.items.len(), 1);
//! ```

pub mod ast;
pub mod beginners;
pub mod diagnostics;
pub mod dump;
pub mod fmt;
pub mod lexer;
pub mod modules;
pub mod parser;
pub mod pyrepr;
pub mod source;
pub mod stdlib;
pub mod tokens;
