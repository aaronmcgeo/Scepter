//! Calculator: lexer, parser, AST and evaluator in Rust (study guide Module 5).
//!
//! Same behaviour as `learning/calculator/python`. Precedence, lowest to highest:
//! assignment, `+ -`, `* / %`, unary `-`, `**` (right-associative), atoms.
//! The tests in `tests/calculator.rs` are the spec.

use std::collections::HashMap;

/// One token of input. There is no end-of-input token: the slice just ends.
#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Num(f64),
    Name(String),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    /// `**`
    StarStar,
    LParen,
    RParen,
    /// `=`
    Equals,
}

/// Binary operators.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
}

/// The AST. `Box` puts a child node on the heap: an enum can't contain itself directly,
/// because its size would be infinite (like a C struct that contains itself, not a pointer to itself).
#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Num(f64),
    Var(String),
    /// Unary minus: `-x`.
    Neg(Box<Expr>),
    Binary {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Assign {
        name: String,
        value: Box<Expr>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum CalcError {
    /// A character that can't start a token, like `$`.
    Lex(String),
    /// Tokens that don't fit the grammar, like `2 3` or `(1 + 2`.
    Parse(String),
    /// A variable used before it was assigned.
    UndefinedVariable(String),
    /// `x / 0`.
    DivisionByZero,
}

/// Turn source text into tokens. Numbers may have a fractional part (`3.25`).
/// Names start with a letter or `_`. Spaces are skipped. Anything else is `CalcError::Lex`.
#[allow(unused_variables)] // parameters are unused until you implement the body
pub fn tokenize(src: &str) -> Result<Vec<Token>, CalcError> {
    todo!("TODO(human)")
}

/// Build the AST for exactly one statement (an assignment or an expression).
/// Missing, unexpected or leftover tokens are `CalcError::Parse`.
#[allow(unused_variables)] // parameters are unused until you implement the body
pub fn parse(tokens: &[Token]) -> Result<Expr, CalcError> {
    todo!("TODO(human)")
}

/// Compute the value of `expr`. `Assign` stores the value in `env` and returns it.
#[allow(unused_variables)] // parameters are unused until you implement the body
pub fn eval(expr: &Expr, env: &mut HashMap<String, f64>) -> Result<f64, CalcError> {
    todo!("TODO(human)")
}

/// `tokenize`, then `parse`, then `eval`. Hint: the `?` operator.
#[allow(unused_variables)] // parameters are unused until you implement the body
pub fn run(src: &str, env: &mut HashMap<String, f64>) -> Result<f64, CalcError> {
    todo!("TODO(human)")
}
