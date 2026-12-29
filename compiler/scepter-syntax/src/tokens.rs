//! Token kinds and the `Token` type. Same kinds, same names as the prototype's `tokens.py`, so the
//! `--dump-tokens` output of both compilers can be compared byte for byte.

use crate::source::Span;

macro_rules! token_kinds {
    ($($kind:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum TokenKind { $($kind),* }

        impl TokenKind {
            /// The upper-case name used by the token dump (`NEWLINE`, `SLASHSLASH`, ...).
            pub fn name(self) -> &'static str {
                match self { $(TokenKind::$kind => stringify!($kind)),* }
            }
        }
    };
}

token_kinds! {
    // structure
    NEWLINE, INDENT, DEDENT, EOF,
    // literals and names
    NAME, INT, FLOAT, STRING,
    // keywords (DQ-06)
    DEF, RETURN, IF, ELIF, ELSE, WHILE, FOR, IN, BREAK, CONTINUE, PASS, AND, OR, NOT, MATCH, CASE,
    STRUCT, ENUM, MODEL, PAR, COMPTIME, TRUE, FALSE, NONE, IMPORT, FROM, AS,
    // brackets and punctuation
    LPAREN, RPAREN, LBRACKET, RBRACKET, LBRACE, RBRACE, COMMA, COLON, DOT, ARROW,
    // operators (DQ-10)
    QUESTION, WITH, TRY, EXCEPT, PLUS, MINUS, STAR, SLASH, SLASHSLASH, PERCENT, STARSTAR, AT, AMP, PIPE, CARET, TILDE, LSHIFT,
    RSHIFT, EQEQ, NOTEQ, LT, LE, GT, GE, PIPEGT,
    // assignment
    ASSIGN, PLUSEQ, MINUSEQ, STAREQ, SLASHEQ, SLASHSLASHEQ, PERCENTEQ, STARSTAREQ,
}

/// Keyword text to kind. A name equal to one of these is a keyword, not a NAME.
pub fn keyword(word: &str) -> Option<TokenKind> {
    use TokenKind as K;
    Some(match word {
        "def" => K::DEF,
        "return" => K::RETURN,
        "if" => K::IF,
        "elif" => K::ELIF,
        "else" => K::ELSE,
        "while" => K::WHILE,
        "for" => K::FOR,
        "in" => K::IN,
        "break" => K::BREAK,
        "continue" => K::CONTINUE,
        "pass" => K::PASS,
        "and" => K::AND,
        "or" => K::OR,
        "not" => K::NOT,
        "match" => K::MATCH,
        "case" => K::CASE,
        "struct" => K::STRUCT,
        "enum" => K::ENUM,
        "model" => K::MODEL,
        "par" => K::PAR,
        "comptime" => K::COMPTIME,
        "with" => K::WITH,
        "try" => K::TRY,
        "except" => K::EXCEPT,
        "True" => K::TRUE,
        "False" => K::FALSE,
        "None" => K::NONE,
        "import" => K::IMPORT,
        "from" => K::FROM,
        "as" => K::AS,
        _ => return None,
    })
}

/// Words that may become keywords later. Using one as a name is an error today (DQ-06).
pub const RESERVED: &[&str] = &[
    "impl", "trait", "const", "mut", "var", "let", "class", "raise", "yield", "async", "await",
    "global", "lambda", "del", "is", "assert", "fn", "type", "unsafe",
];

/// Operators and punctuation, longest first so the lexer can match the longest one ("**=" before
/// "**" before "*").
pub const OPERATORS: &[(&str, TokenKind)] = {
    use TokenKind as K;
    &[
        ("//=", K::SLASHSLASHEQ),
        ("**=", K::STARSTAREQ),
        ("//", K::SLASHSLASH),
        ("**", K::STARSTAR),
        ("<<", K::LSHIFT),
        (">>", K::RSHIFT),
        ("==", K::EQEQ),
        ("!=", K::NOTEQ),
        ("<=", K::LE),
        (">=", K::GE),
        ("+=", K::PLUSEQ),
        ("-=", K::MINUSEQ),
        ("*=", K::STAREQ),
        ("/=", K::SLASHEQ),
        ("%=", K::PERCENTEQ),
        ("|>", K::PIPEGT),
        ("->", K::ARROW),
        ("+", K::PLUS),
        ("-", K::MINUS),
        ("*", K::STAR),
        ("/", K::SLASH),
        ("%", K::PERCENT),
        ("@", K::AT),
        ("&", K::AMP),
        ("|", K::PIPE),
        ("?", K::QUESTION),
        ("^", K::CARET),
        ("~", K::TILDE),
        ("<", K::LT),
        (">", K::GT),
        ("=", K::ASSIGN),
        ("(", K::LPAREN),
        (")", K::RPAREN),
        ("[", K::LBRACKET),
        ("]", K::RBRACKET),
        ("{", K::LBRACE),
        ("}", K::RBRACE),
        (",", K::COMMA),
        (":", K::COLON),
        (".", K::DOT),
    ]
};

pub const INT_SUFFIXES: &[&str] = &["i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64"];
pub const FLOAT_SUFFIXES: &[&str] = &["f32", "f64"];

/// The decoded value of an INT, FLOAT or STRING token.
#[derive(Clone, Debug, PartialEq)]
pub enum TokenValue {
    None,
    /// Integers wider than 128 bits saturate to `u128::MAX` (they are out of range for every type).
    Int(u128),
    Float(f64),
    Str(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    /// The exact source text ("" for INDENT, DEDENT, NEWLINE and EOF).
    pub text: String,
    pub span: Span,
    pub value: TokenValue,
    /// The type suffix of a number: "u8", "f32", or "" for none.
    pub suffix: String,
}

impl Token {
    pub fn new(kind: TokenKind, text: impl Into<String>, span: Span) -> Token {
        Token {
            kind,
            text: text.into(),
            span,
            value: TokenValue::None,
            suffix: String::new(),
        }
    }
}
