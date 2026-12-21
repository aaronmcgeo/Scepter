"""Token kinds and the Token type.

Every kind of token the lexer can produce is one member of `TokenKind`. Keywords and operators get
their own kind (instead of one generic KEYWORD or OP kind), so the parser can write
`self.at(TokenKind.DEF)` and not compare strings.
"""

from __future__ import annotations

from dataclasses import dataclass
from enum import Enum, auto

from .source import Span


class TokenKind(Enum):
    # -- structure --
    NEWLINE = auto()  # end of a logical line (not produced inside brackets)
    INDENT = auto()  # a block opens (like "{")
    DEDENT = auto()  # a block closes (like "}")
    EOF = auto()

    # -- literals and names --
    NAME = auto()
    INT = auto()
    FLOAT = auto()
    STRING = auto()

    # -- keywords (DQ-06) --
    DEF = auto()
    RETURN = auto()
    IF = auto()
    ELIF = auto()
    ELSE = auto()
    WHILE = auto()
    FOR = auto()
    IN = auto()
    BREAK = auto()
    CONTINUE = auto()
    PASS = auto()
    AND = auto()
    OR = auto()
    NOT = auto()
    MATCH = auto()
    CASE = auto()
    STRUCT = auto()
    ENUM = auto()
    MODEL = auto()
    PAR = auto()
    COMPTIME = auto()
    TRUE = auto()
    FALSE = auto()
    NONE = auto()
    IMPORT = auto()
    FROM = auto()

    # -- brackets and punctuation --
    LPAREN = auto()
    RPAREN = auto()
    LBRACKET = auto()
    RBRACKET = auto()
    LBRACE = auto()
    RBRACE = auto()
    COMMA = auto()
    COLON = auto()
    DOT = auto()
    ARROW = auto()  # ->

    # -- operators (DQ-10) --
    PLUS = auto()
    MINUS = auto()
    STAR = auto()
    SLASH = auto()
    SLASHSLASH = auto()  # //  floor division
    PERCENT = auto()
    STARSTAR = auto()  # **  power
    AT = auto()  # @   matrix multiply (tensors only)
    AMP = auto()  # &
    PIPE = auto()  # |
    CARET = auto()  # ^
    TILDE = auto()  # ~
    LSHIFT = auto()  # <<
    RSHIFT = auto()  # >>
    EQEQ = auto()  # ==
    NOTEQ = auto()  # !=
    LT = auto()
    LE = auto()
    GT = auto()
    GE = auto()
    PIPEGT = auto()  # |>  pipe

    # -- assignment --
    ASSIGN = auto()  # =
    PLUSEQ = auto()
    MINUSEQ = auto()
    STAREQ = auto()
    SLASHEQ = auto()
    SLASHSLASHEQ = auto()
    PERCENTEQ = auto()
    STARSTAREQ = auto()


# Keyword text -> kind. A name equal to one of these is a keyword, not a NAME.
KEYWORDS: dict[str, TokenKind] = {
    "def": TokenKind.DEF,
    "return": TokenKind.RETURN,
    "if": TokenKind.IF,
    "elif": TokenKind.ELIF,
    "else": TokenKind.ELSE,
    "while": TokenKind.WHILE,
    "for": TokenKind.FOR,
    "in": TokenKind.IN,
    "break": TokenKind.BREAK,
    "continue": TokenKind.CONTINUE,
    "pass": TokenKind.PASS,
    "and": TokenKind.AND,
    "or": TokenKind.OR,
    "not": TokenKind.NOT,
    "match": TokenKind.MATCH,
    "case": TokenKind.CASE,
    "struct": TokenKind.STRUCT,
    "enum": TokenKind.ENUM,
    "model": TokenKind.MODEL,
    "par": TokenKind.PAR,
    "comptime": TokenKind.COMPTIME,
    "True": TokenKind.TRUE,
    "False": TokenKind.FALSE,
    "None": TokenKind.NONE,
    "import": TokenKind.IMPORT,
    "from": TokenKind.FROM,
}

# Words that may become keywords later. Using one as a name is an error today (DQ-06).
RESERVED = frozenset(
    "as impl trait const mut var let class try except raise with yield async "
    "await global lambda del is assert fn type unsafe".split()
)

# Operators and punctuation, written out so the lexer can match the LONGEST one first
# ("**=" before "**" before "*").
OPERATORS: dict[str, TokenKind] = {
    "//=": TokenKind.SLASHSLASHEQ,
    "**=": TokenKind.STARSTAREQ,
    "//": TokenKind.SLASHSLASH,
    "**": TokenKind.STARSTAR,
    "<<": TokenKind.LSHIFT,
    ">>": TokenKind.RSHIFT,
    "==": TokenKind.EQEQ,
    "!=": TokenKind.NOTEQ,
    "<=": TokenKind.LE,
    ">=": TokenKind.GE,
    "+=": TokenKind.PLUSEQ,
    "-=": TokenKind.MINUSEQ,
    "*=": TokenKind.STAREQ,
    "/=": TokenKind.SLASHEQ,
    "%=": TokenKind.PERCENTEQ,
    "|>": TokenKind.PIPEGT,
    "->": TokenKind.ARROW,
    "+": TokenKind.PLUS,
    "-": TokenKind.MINUS,
    "*": TokenKind.STAR,
    "/": TokenKind.SLASH,
    "%": TokenKind.PERCENT,
    "@": TokenKind.AT,
    "&": TokenKind.AMP,
    "|": TokenKind.PIPE,
    "^": TokenKind.CARET,
    "~": TokenKind.TILDE,
    "<": TokenKind.LT,
    ">": TokenKind.GT,
    "=": TokenKind.ASSIGN,
    "(": TokenKind.LPAREN,
    ")": TokenKind.RPAREN,
    "[": TokenKind.LBRACKET,
    "]": TokenKind.RBRACKET,
    "{": TokenKind.LBRACE,
    "}": TokenKind.RBRACE,
    ",": TokenKind.COMMA,
    ":": TokenKind.COLON,
    ".": TokenKind.DOT,
}

# Numeric literal suffixes (DQ-03, DQ-14).
INT_SUFFIXES = frozenset({"i8", "i16", "i32", "i64", "u8", "u16", "u32", "u64"})
FLOAT_SUFFIXES = frozenset({"f32", "f64"})


@dataclass(frozen=True)
class Token:
    kind: TokenKind
    text: str  # the exact source text ("" for INDENT, DEDENT, NEWLINE and EOF)
    span: Span
    value: int | float | str | None = None  # the decoded value of INT, FLOAT and STRING
    suffix: str = ""  # the type suffix of a number: "u8", "f32", or "" for none
