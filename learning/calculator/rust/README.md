# Calculator (Rust)

**Goal:** the same calculator as `../python`, in Rust: enums for tokens and the AST, `Box` for
recursion, `Result` and `?` for errors, `match` everywhere.

- **Study guide:** Module 5. **Book:** The Rust Programming Language, chapters 1 to 10
  (enums and `match` are chapter 6, errors are chapter 9).
- **You write:** the four `todo!()` functions in `src/lib.rs`. `tests/calculator.rs` is the spec.
- **Run the tests:** `cargo test -p calc` runs the tests you've un-ignored;
  `cargo test -p calc -- --include-ignored` runs all of them.
- Remove each `#[ignore = ...]` line as you make that test pass, and delete the
  `#[allow(unused_variables)]` lines once the bodies are real.

**Done when:** every test passes and no `#[ignore]` is left.

**Status:** a reference solution is in place and every test passes (written in autonomous mode, see CLAUDE.md). Read `STUDY.md` for how it works and 3 changes to try. To practise from scratch, replace the function bodies with `TODO(human)` stubs in a scratch copy and use the tests as the spec.
