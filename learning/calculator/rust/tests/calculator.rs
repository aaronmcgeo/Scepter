//! The spec for the Rust calculator. Remove each `#[ignore]` line as you make that test pass.
//! Run: cargo test -p calc        (add `-- --include-ignored` to run everything)

use std::collections::HashMap;

use calc::{BinOp, CalcError, Expr, Token, parse, run, tokenize};

/// Run one line of input in a fresh, empty environment.
fn calc(src: &str) -> Result<f64, CalcError> {
    run(src, &mut HashMap::new())
}

// ---- values ----

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn adds_two_numbers() {
    assert_eq!(calc("1 + 2"), Ok(3.0));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn multiplication_binds_tighter_than_addition() {
    assert_eq!(calc("2 + 3 * 4"), Ok(14.0));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn parentheses_override_precedence() {
    assert_eq!(calc("(2 + 3) * 4"), Ok(20.0));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn subtraction_is_left_associative() {
    assert_eq!(calc("10 - 4 - 3"), Ok(3.0));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn division_gives_a_fraction() {
    assert_eq!(calc("10 / 4"), Ok(2.5));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn remainder() {
    assert_eq!(calc("10 % 4"), Ok(2.0));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn unary_minus() {
    assert_eq!(calc("-3 + 5"), Ok(2.0));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn double_negation() {
    assert_eq!(calc("--4"), Ok(4.0));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn power_is_right_associative() {
    assert_eq!(calc("2 ** 3 ** 2"), Ok(512.0));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn power_binds_tighter_than_unary_minus_on_its_left() {
    assert_eq!(calc("-2 ** 2"), Ok(-4.0));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn power_accepts_a_negative_exponent() {
    assert_eq!(calc("2 ** -1"), Ok(0.5));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn mixed_expression() {
    assert_eq!(calc("(2 + 3) * -4 + 10 / 4"), Ok(-17.5));
}

// ---- variables ----

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn assignment_returns_the_value_and_stores_it() {
    let mut env = HashMap::new();
    assert_eq!(run("x = 5", &mut env), Ok(5.0));
    assert_eq!(run("x * 2", &mut env), Ok(10.0));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn undefined_variable_is_an_error() {
    assert_eq!(
        calc("y + 1"),
        Err(CalcError::UndefinedVariable("y".to_string()))
    );
}

// ---- errors ----

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn leftover_tokens_are_a_parse_error() {
    assert!(matches!(calc("2 3"), Err(CalcError::Parse(_))));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn missing_close_paren_is_a_parse_error() {
    assert!(matches!(calc("(1 + 2"), Err(CalcError::Parse(_))));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn division_by_zero_is_an_error() {
    assert_eq!(calc("1 / 0"), Err(CalcError::DivisionByZero));
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn unknown_character_is_a_lex_error() {
    assert!(matches!(calc("2 $ 3"), Err(CalcError::Lex(_))));
}

// ---- structure ----

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn tokenize_splits_names_operators_and_numbers() {
    assert_eq!(
        tokenize("x = 2 ** 3.5"),
        Ok(vec![
            Token::Name("x".to_string()),
            Token::Equals,
            Token::Num(2.0),
            Token::StarStar,
            Token::Num(3.5),
        ])
    );
}

#[test]
#[ignore = "TODO(human): remove when implemented"]
fn precedence_lives_in_the_tree_shape() {
    // 2 + 3 * 4 is 2 + (3 * 4): the multiplication is a CHILD of the addition.
    let tokens = tokenize("2 + 3 * 4").unwrap();
    let expected = Expr::Binary {
        op: BinOp::Add,
        left: Box::new(Expr::Num(2.0)),
        right: Box::new(Expr::Binary {
            op: BinOp::Mul,
            left: Box::new(Expr::Num(3.0)),
            right: Box::new(Expr::Num(4.0)),
        }),
    };
    assert_eq!(parse(&tokens), Ok(expected));
}
