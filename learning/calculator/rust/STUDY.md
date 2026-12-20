# Rust calculator: study notes

Study guide: Module 5. Code: [src/lib.rs](src/lib.rs). Tests: `tests/calculator.rs`.
Same behaviour and grammar as the Python version (read `../python/STUDY.md` first); this one is
about how Rust expresses it.

## How it works, step by step

**1. `tokenize`.** `src.chars().collect::<Vec<char>>()` lets us index characters (a `&str` can
only be sliced by *bytes*). The loop is the same as in Python. `chars.get(i + 1) == Some(&'*')`
looks one character ahead without panicking at the end (`get` returns an `Option`).

**2. `Parser`** is a struct with the token slice and a position, with one method per grammar rule.
- `struct Parser<'a> { tokens: &'a [Token], pos: usize }`: the parser **borrows** the tokens and
  doesn't own them. `'a` says "the parser can't outlive the token slice".
- `peek()` returns `Option<&'a Token>`. Tying the reference to `'a` instead of to `&self` lets us
  look at a token and then do `self.pos += 1` without the borrow checker objecting.
- `Box<Expr>`: a tree node holds its children on the heap. Without `Box` the enum would contain
  itself and have infinite size.

**3. `eval`** is one `match` on the node kind. The compiler forces you to handle every variant.
Floats don't panic when dividing by zero (they give `inf` or `NaN`), so we check explicitly and
return `CalcError::DivisionByZero`.

**4. `run`** chains the stages with `?`:
```rust
let tokens = tokenize(src)?;   // on Err, return it from run() right away
let expr = parse(&tokens)?;
eval(&expr, env)
```

## Key ideas

- **`Result<T, E>` instead of exceptions.** Errors are values in the return type, so you can't
  forget to handle one. `?` is the shorthand for "propagate the error upwards".
- **Enums with data** (`Token::Num(f64)`, `Expr::Binary { .. }`) replace Python's classes.
  `match` takes them apart, and non-exhaustive matches don't compile.
- **Ownership and borrowing:** `&Expr` borrows, `Box<Expr>` owns. `name.clone()` makes a copy when
  we need to keep a `String` that lives inside a borrowed token.
- **No end-of-input token.** The slice just ends, so "no more tokens" is `peek() == None`.

## Three changes to try yourself

1. **Display for errors.** Implement `std::fmt::Display for CalcError` so
   `println!("{err}")` prints "division by zero" instead of `DivisionByZero`.
2. **Floor division `//`.** Add `Token::SlashSlash`, `BinOp::FloorDiv`, handle it in `tokenize`,
   `term` and `eval` (`(l / r).floor()`). The compiler will tell you every `match` you forgot.
3. **Exponent notation.** Make `1e3` and `2.5e-2` valid numbers in `tokenize`. After the digits,
   look for `e` followed by an optional `-` or `+` and digits.

Run: `cargo test -p calc` and `cargo clippy -p calc -- -D warnings`
