//! Lexer tests, ported from `prototype/tests/test_lexer.py`.

use scepter_syntax::lexer::lex;
use scepter_syntax::source::Source;
use scepter_syntax::tokens::{Token, TokenKind as K, TokenValue};

fn tokens(text: &str) -> Vec<Token> {
    lex(&Source::new("t.scep", text)).expect("lexing should succeed")
}

fn kinds(text: &str) -> Vec<K> {
    tokens(text).iter().map(|t| t.kind).collect()
}

fn error(text: &str) -> scepter_syntax::diagnostics::Diagnostic {
    let err = lex(&Source::new("t.scep", text)).expect_err("lexing should fail");
    assert_eq!(
        err.diagnostics.len(),
        1,
        "the lexer stops at the first error"
    );
    err.diagnostics.into_iter().next().unwrap()
}

fn error_code(text: &str) -> &'static str {
    error(text).code
}

// ---- names, keywords, reserved words (DQ-06) ----

#[test]
fn empty_source_is_only_eof() {
    assert_eq!(kinds(""), [K::EOF]);
}

#[test]
fn names_and_keywords() {
    assert_eq!(
        kinds("def foo_1 True None\n"),
        [K::DEF, K::NAME, K::TRUE, K::NONE, K::NEWLINE, K::EOF]
    );
}

#[test]
fn keywords_are_case_sensitive() {
    assert_eq!(kinds("true\n")[0], K::NAME);
}

#[test]
fn reserved_words_cannot_be_used() {
    for word in ["class", "lambda", "fn", "unsafe", "let"] {
        assert_eq!(error_code(&format!("{word} = 1\n")), "E0108", "{word}");
    }
}

#[test]
fn keywords_are_names_where_python_has_other_ones() {
    use K::{ASSIGN, COMMA, DOT, INT, LPAREN, MATCH, NAME, NEWLINE, RPAREN};
    let k = |text: &str| kinds(text)[..kinds(text).len() - 1].to_vec();
    assert_eq!(k("re.match\n"), [NAME, DOT, NAME, NEWLINE]);
    assert_eq!(
        k("f(type=1, match = 2)\n"),
        [
            NAME, LPAREN, NAME, ASSIGN, INT, COMMA, NAME, ASSIGN, INT, RPAREN, NEWLINE
        ]
    );
    assert_eq!(k("match x\n"), [MATCH, NAME, NEWLINE]);
    // Not an argument: `==` is a comparison, and there the word is still reserved.
    assert_eq!(error_code("f(type == 1)\n"), "E0108");
    assert_eq!(error_code("type = 1\n"), "E0108");
}

#[test]
fn unexpected_characters() {
    assert_eq!(error_code("x = $\n"), "E0106");
    assert_eq!(error_code("x = é\n"), "E0106"); // identifiers are ASCII only
    assert_eq!(error("x = $\n").title, "unexpected character '$'");
    assert_eq!(error_code("!x\n"), "E0106");
}

// ---- numbers (DQ-03) ----

#[test]
fn number_literals() {
    use TokenValue::{Float, Int};
    let cases: Vec<(&str, K, TokenValue, &str)> = vec![
        ("42", K::INT, Int(42), ""),
        ("1_000_000", K::INT, Int(1_000_000), ""),
        ("0xFF", K::INT, Int(255), ""),
        ("0b1010", K::INT, Int(10), ""),
        ("0o17", K::INT, Int(15), ""),
        ("0xDEAD_BEEF", K::INT, Int(0xDEAD_BEEF), ""),
        ("3.25", K::FLOAT, Float(3.25), ""),
        ("1e-3", K::FLOAT, Float(0.001), ""),
        ("2.5e3", K::FLOAT, Float(2500.0), ""),
        ("10u8", K::INT, Int(10), "u8"),
        ("0xFFu8", K::INT, Int(255), "u8"),
        ("5i64", K::INT, Int(5), "i64"),
        ("1.0f32", K::FLOAT, Float(1.0), "f32"),
        ("1e-3f64", K::FLOAT, Float(0.001), "f64"),
        ("2f32", K::FLOAT, Float(2.0), "f32"), // an integer with a float suffix is a float
    ];
    for (text, kind, value, suffix) in cases {
        let tok = &tokens(&format!("{text}\n"))[0];
        assert_eq!(
            (tok.kind, &tok.value, tok.suffix.as_str(), tok.text.as_str()),
            (kind, &value, suffix, text)
        );
    }
}

#[test]
fn bad_number_literals() {
    for text in [
        "1_", "1__0", "0x", "0b102", "0xFFFF_", "1.5u8", "10u9", "0b1f32", "12abc", "1e5i32",
    ] {
        assert_eq!(error_code(&format!("{text}\n")), "E0105", "{text}");
    }
}

#[test]
fn huge_integers_saturate_instead_of_crashing() {
    let t = tokens("340282366920938463463374607431768211456\n"); // 2**128
    assert_eq!(t[0].value, TokenValue::Int(u128::MAX));
}

#[test]
fn a_dot_without_digits_is_not_part_of_the_number() {
    assert_eq!(&kinds("1.x\n")[..3], [K::INT, K::DOT, K::NAME]);
}

// ---- strings (DQ-04) ----

#[test]
fn string_with_escapes() {
    let t = tokens("\"a\\tb\\n\\\"q\\\"\\\\\\0\"\n");
    assert_eq!(t[0].kind, K::STRING);
    assert_eq!(t[0].value, TokenValue::Str("a\tb\n\"q\"\\\0".to_string()));
}

#[test]
fn raw_string_keeps_backslashes() {
    let t = tokens("r\"C:\\data\\x.bin\"\n");
    assert_eq!(t[0].value, TokenValue::Str("C:\\data\\x.bin".to_string()));
}

#[test]
fn a_name_ending_in_r_is_not_a_raw_string_prefix() {
    assert_eq!(&kinds("bar \"x\"\n")[..2], [K::NAME, K::STRING]);
}

#[test]
fn string_errors() {
    assert_eq!(error_code("\"abc\n"), "E0103");
    assert_eq!(error_code("\"abc\\\n"), "E0103"); // backslash at the end of the line
    assert_eq!(error_code("\"a\\qb\"\n"), "E0104");
    assert_eq!(error("\"a\\qb\"\n").title, "unknown escape `\\q`");
}

#[test]
fn hash_inside_a_string_is_text() {
    let t = tokens("\"item #3\"  # real comment\n");
    assert_eq!(
        t.iter().map(|t| t.kind).collect::<Vec<_>>(),
        [K::STRING, K::NEWLINE, K::EOF]
    );
    assert_eq!(t[0].value, TokenValue::Str("item #3".to_string()));
}

// ---- operators ----

#[test]
fn longest_operator_wins() {
    let got = kinds("** **= // //= |> -> == != <= >= << >> += -= *= /= %=\n");
    assert_eq!(
        &got[..got.len() - 2],
        [
            K::STARSTAR,
            K::STARSTAREQ,
            K::SLASHSLASH,
            K::SLASHSLASHEQ,
            K::PIPEGT,
            K::ARROW,
            K::EQEQ,
            K::NOTEQ,
            K::LE,
            K::GE,
            K::LSHIFT,
            K::RSHIFT,
            K::PLUSEQ,
            K::MINUSEQ,
            K::STAREQ,
            K::SLASHEQ,
            K::PERCENTEQ,
        ]
    );
}

// ---- comments (DQ-02) ----

#[test]
fn comment_only_and_blank_lines_produce_nothing() {
    assert_eq!(
        kinds("# hi\n\n   \n  # indented\nx\n"),
        [K::NAME, K::NEWLINE, K::EOF]
    );
}

#[test]
fn trailing_and_double_hash_comments_are_dropped() {
    assert_eq!(
        kinds("x = 1  # note\n"),
        [K::NAME, K::ASSIGN, K::INT, K::NEWLINE, K::EOF]
    );
    assert_eq!(
        kinds("## not a doc comment\nx\n"),
        [K::NAME, K::NEWLINE, K::EOF]
    );
}

// ---- indentation (DQ-01) ----

#[test]
fn block_gives_indent_and_dedent() {
    assert_eq!(
        kinds("if x:\n    y\nz\n"),
        [
            K::IF,
            K::NAME,
            K::COLON,
            K::NEWLINE,
            K::INDENT,
            K::NAME,
            K::NEWLINE,
            K::DEDENT,
            K::NAME,
            K::NEWLINE,
            K::EOF,
        ]
    );
}

#[test]
fn any_consistent_width_is_fine() {
    for width in [1, 2, 3, 4, 8] {
        let pad = " ".repeat(width);
        let ks = kinds(&format!("if a:\n{pad}if b:\n{pad}{pad}c\nd\n"));
        assert_eq!(ks.iter().filter(|k| **k == K::INDENT).count(), 2);
        assert_eq!(ks.iter().filter(|k| **k == K::DEDENT).count(), 2);
    }
}

#[test]
fn closing_two_blocks_gives_two_dedents() {
    let ks = kinds("a:\n    b:\n        c\nd\n");
    let i = ks.iter().position(|k| *k == K::DEDENT).unwrap();
    assert_eq!(&ks[i..i + 3], [K::DEDENT, K::DEDENT, K::NAME]);
}

#[test]
fn end_of_file_closes_open_blocks() {
    let ks = kinds("a:\n    b:\n        c\n");
    assert_eq!(&ks[ks.len() - 3..], [K::DEDENT, K::DEDENT, K::EOF]);
}

#[test]
fn last_line_without_newline_still_gets_a_newline_token() {
    let ks = kinds("a:\n    b");
    assert_eq!(
        &ks[ks.len() - 4..],
        [K::NAME, K::NEWLINE, K::DEDENT, K::EOF]
    );
}

#[test]
fn blank_and_comment_lines_do_not_change_the_level() {
    let ks = kinds("if x:\n    y\n\n        \n  # odd comment\n    z\n");
    assert_eq!(ks.iter().filter(|k| **k == K::INDENT).count(), 1);
    assert_eq!(ks.iter().filter(|k| **k == K::DEDENT).count(), 1);
}

#[test]
fn indentation_errors() {
    assert_eq!(error_code("a:\n\tb\n"), "E0101");
    assert_eq!(error_code("a:\n        b\n    c\n"), "E0102");
}

#[test]
fn crlf_line_endings_are_not_part_of_the_text() {
    assert_eq!(
        kinds("a:\r\n    b\r\n"),
        [
            K::NAME,
            K::COLON,
            K::NEWLINE,
            K::INDENT,
            K::NAME,
            K::NEWLINE,
            K::DEDENT,
            K::EOF
        ]
    );
}

// ---- line continuation inside brackets (DQ-05) ----

#[test]
fn no_newline_or_indent_inside_brackets() {
    let ks = kinds("f(\n    1,\n        2,   # comment\n)\nx\n");
    assert_eq!(
        ks,
        [
            K::NAME,
            K::LPAREN,
            K::INT,
            K::COMMA,
            K::INT,
            K::COMMA,
            K::RPAREN,
            K::NEWLINE,
            K::NAME,
            K::NEWLINE,
            K::EOF,
        ]
    );
}

#[test]
fn bracket_errors() {
    assert_eq!(error_code("f(1,\n"), "E0107");
    assert_eq!(error_code("x)\n"), "E0107");
    assert_eq!(error_code("(1]\n"), "E0107");
    assert_eq!(error("(1]\n").title, "mismatched ']'");
}

#[test]
fn backslash_is_not_a_continuation() {
    assert_eq!(error_code("x = 1 + \\\n  2\n"), "E0106");
}

// ---- spans ----

#[test]
fn spans_have_line_and_column() {
    let t = tokens("x = 12\n  # c\ny\n");
    assert_eq!((t[0].span.line, t[0].span.col), (1, 1));
    assert_eq!((t[1].span.line, t[1].span.col), (1, 3));
    assert_eq!(
        (
            t[2].span.line,
            t[2].span.col,
            t[2].span.end - t[2].span.start
        ),
        (1, 5, 2)
    );
    let y = t.iter().find(|t| t.text == "y").unwrap();
    assert_eq!((y.span.line, y.span.col), (3, 1));
}

#[test]
fn error_reports_the_right_position() {
    let d = error("a = 1\nb = $\n");
    assert_eq!((d.span.line, d.span.col), (2, 5));
}

#[test]
fn columns_count_characters_not_bytes() {
    let d = error("s = \"é\" + $\n");
    assert_eq!((d.span.line, d.span.col), (1, 11));
}
