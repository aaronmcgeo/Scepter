//! Calculator: lexer, parser, AST and evaluator in Rust (study guide Module 5).
//!
//! Same behaviour as `learning/calculator/python`. Precedence, lowest to highest:
//! assignment, `+ -`, `* / %`, unary `-`, `**` (right-associative), atoms.
//! The tests in `tests/calculator.rs` are the spec. Read `STUDY.md` for a walk-through.
//!
//! Pipeline: `tokenize` (text to tokens), `parse` (tokens to a tree), `eval` (tree to a number).
//! Every stage returns `Result`, so a failure travels up with the `?` operator instead of
//! panicking.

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
    /// `x / 0`, `x % 0` and `0 ** -1`.
    DivisionByZero,
    /// The result is not a finite number, for example `(-8) ** 0.5` or `10 ** 1000`.
    NotFinite,
}

// ---- stage 1: the lexer ----

/// Turn source text into tokens. Numbers may have a fractional part (`3.25`).
/// Names start with a letter or `_`. Spaces are skipped. Anything else is `CalcError::Lex`.
pub fn tokenize(src: &str) -> Result<Vec<Token>, CalcError> {
    // A Vec<char> lets us look at any position by index, including one ahead. (Indexing a &str
    // would give bytes, which breaks on non-ASCII text.)
    let chars: Vec<char> = src.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0; // index of the character we are looking at

    while i < chars.len() {
        let c = chars[i];

        if c.is_whitespace() {
            i += 1; // spaces only separate tokens
        } else if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_digit() {
                i += 1;
            }
            // A '.' belongs to the number only if a digit follows it ("3.25", not "3.").
            if i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                i += 1; // the '.'
                while i < chars.len() && chars[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let text: String = chars[start..i].iter().collect();
            let value = text
                .parse::<f64>()
                .map_err(|_| CalcError::Lex(format!("bad number {text:?}")))?;
            tokens.push(Token::Num(value));
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                i += 1;
            }
            tokens.push(Token::Name(chars[start..i].iter().collect()));
        } else if c == '*' && chars.get(i + 1) == Some(&'*') {
            // Look for the two-character operator before the one-character '*'.
            tokens.push(Token::StarStar);
            i += 2;
        } else {
            let token = match c {
                '+' => Token::Plus,
                '-' => Token::Minus,
                '*' => Token::Star,
                '/' => Token::Slash,
                '%' => Token::Percent,
                '(' => Token::LParen,
                ')' => Token::RParen,
                '=' => Token::Equals,
                other => return Err(CalcError::Lex(format!("unexpected character {other:?}"))),
            };
            tokens.push(token);
            i += 1;
        }
    }
    Ok(tokens)
}

// ---- stage 2: the parser (recursive descent) ----
//
// Grammar. One method below per rule; a rule calls the rule of the next HIGHER precedence.
//
//   statement  = NAME "=" expression | expression
//   expression = term   (("+" | "-") term)*
//   term       = unary  (("*" | "/" | "%") unary)*
//   unary      = "-" unary | power
//   power      = atom ["**" unary]
//   atom       = NUM | NAME | "(" expression ")"
//
// `(...)*` becomes a loop, which makes + - * / % LEFT-associative: 10 - 4 - 3 is (10 - 4) - 3.
// `power` calls `unary` for its right side: that makes ** RIGHT-associative
// (2 ** 3 ** 2 is 2 ** (3 ** 2)) and allows a minus sign in the exponent (2 ** -1).

/// The tokens plus our position in them. `'a` is the lifetime of the token slice: the tokens
/// live outside the parser, and the parser only borrows them.
struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    /// The current token, or `None` at the end. The returned reference is tied to the token
    /// slice (`'a`), not to `&self`, so we can keep it while moving `self.pos` forward.
    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn statement(&mut self) -> Result<Expr, CalcError> {
        // An assignment starts with a name and then "=". One token of look-ahead can't tell it
        // from the expression `x`, so we also look at the token after it.
        let expr = if let (Some(Token::Name(name)), Some(Token::Equals)) =
            (self.tokens.get(self.pos), self.tokens.get(self.pos + 1))
        {
            self.pos += 2; // the name and the "="
            Expr::Assign {
                name: name.clone(),
                value: Box::new(self.expression()?),
            }
        } else {
            self.expression()?
        };
        match self.peek() {
            None => Ok(expr),
            // Leftover tokens, like the `3` in "2 3".
            Some(token) => Err(CalcError::Parse(format!("unexpected {token:?}"))),
        }
    }

    fn expression(&mut self) -> Result<Expr, CalcError> {
        let mut node = self.term()?;
        loop {
            let op = match self.peek() {
                Some(Token::Plus) => BinOp::Add,
                Some(Token::Minus) => BinOp::Sub,
                _ => break,
            };
            self.pos += 1;
            let right = self.term()?;
            // The old tree becomes the LEFT child: that is what "left-associative" means.
            node = Expr::Binary {
                op,
                left: Box::new(node),
                right: Box::new(right),
            };
        }
        Ok(node)
    }

    fn term(&mut self) -> Result<Expr, CalcError> {
        let mut node = self.unary()?;
        loop {
            let op = match self.peek() {
                Some(Token::Star) => BinOp::Mul,
                Some(Token::Slash) => BinOp::Div,
                Some(Token::Percent) => BinOp::Rem,
                _ => break,
            };
            self.pos += 1;
            let right = self.unary()?;
            node = Expr::Binary {
                op,
                left: Box::new(node),
                right: Box::new(right),
            };
        }
        Ok(node)
    }

    fn unary(&mut self) -> Result<Expr, CalcError> {
        if let Some(Token::Minus) = self.peek() {
            self.pos += 1;
            return Ok(Expr::Neg(Box::new(self.unary()?))); // recursion allows "--4"
        }
        self.power()
    }

    fn power(&mut self) -> Result<Expr, CalcError> {
        let base = self.atom()?;
        if let Some(Token::StarStar) = self.peek() {
            self.pos += 1;
            // The right side is a whole `unary`, not an `atom`: right-associative, and the
            // exponent may be negative.
            return Ok(Expr::Binary {
                op: BinOp::Pow,
                left: Box::new(base),
                right: Box::new(self.unary()?),
            });
        }
        Ok(base)
    }

    fn atom(&mut self) -> Result<Expr, CalcError> {
        match self.peek() {
            Some(Token::Num(n)) => {
                self.pos += 1;
                Ok(Expr::Num(*n))
            }
            Some(Token::Name(name)) => {
                self.pos += 1;
                Ok(Expr::Var(name.clone()))
            }
            Some(Token::LParen) => {
                self.pos += 1;
                let inner = self.expression()?;
                if let Some(Token::RParen) = self.peek() {
                    self.pos += 1;
                    Ok(inner)
                } else {
                    Err(CalcError::Parse("expected ')'".to_string()))
                }
            }
            Some(token) => Err(CalcError::Parse(format!(
                "expected a number, a name or '(', found {token:?}"
            ))),
            None => Err(CalcError::Parse("unexpected end of input".to_string())),
        }
    }
}

/// Build the AST for exactly one statement (an assignment or an expression).
/// Missing, unexpected or leftover tokens are `CalcError::Parse`.
pub fn parse(tokens: &[Token]) -> Result<Expr, CalcError> {
    Parser { tokens, pos: 0 }.statement()
}

// ---- stage 3: the evaluator ----

/// Compute the value of `expr`. `Assign` stores the value in `env` and returns it.
pub fn eval(expr: &Expr, env: &mut HashMap<String, f64>) -> Result<f64, CalcError> {
    // A tree is evaluated bottom-up: to know a node's value, first evaluate its children.
    match expr {
        Expr::Num(n) => Ok(*n),
        Expr::Var(name) => env
            .get(name)
            .copied()
            .ok_or_else(|| CalcError::UndefinedVariable(name.clone())),
        Expr::Neg(inner) => Ok(-eval(inner, env)?),
        Expr::Assign { name, value } => {
            let v = eval(value, env)?;
            env.insert(name.clone(), v);
            Ok(v)
        }
        Expr::Binary { op, left, right } => {
            let l = eval(left, env)?;
            let r = eval(right, env)?;
            // Floats don't panic on division by zero (they give inf or NaN), so we check
            // ourselves to report a proper error.
            let result = match op {
                BinOp::Add => l + r,
                BinOp::Sub => l - r,
                BinOp::Mul => l * r,
                BinOp::Div | BinOp::Rem if r == 0.0 => return Err(CalcError::DivisionByZero),
                BinOp::Div => l / r,
                BinOp::Rem => l % r,
                BinOp::Pow if l == 0.0 && r < 0.0 => return Err(CalcError::DivisionByZero),
                BinOp::Pow => l.powf(r),
            };
            // NaN (for example (-8) ** 0.5) and infinity (overflow) are not usable answers.
            if result.is_finite() {
                Ok(result)
            } else {
                Err(CalcError::NotFinite)
            }
        }
    }
}

/// `tokenize`, then `parse`, then `eval`. Hint: the `?` operator.
pub fn run(src: &str, env: &mut HashMap<String, f64>) -> Result<f64, CalcError> {
    // `?` means: if this is an Err, return it from this function right now; otherwise unwrap
    // the Ok value and continue.
    let tokens = tokenize(src)?;
    let expr = parse(&tokens)?;
    eval(&expr, env)
}
