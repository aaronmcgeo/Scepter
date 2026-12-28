//! Lexer: source text to tokens. A port of `prototype/scepter_proto/lexer.py`.
//!
//! The lexer turns characters into tokens: names, numbers, strings, operators, and the three
//! structural tokens NEWLINE, INDENT and DEDENT. The rules are the spec's (docs/syntax-spec-v0.md):
//!
//! - DQ-01 spaces only, any consistent width: a stack of the widths of the open blocks.
//! - DQ-02 `#` starts a comment that runs to the end of the line.
//! - DQ-03 numbers: `1_000`, `0xFF`, `0b101`, `0o17`, `3.14`, `1e-3`, with an optional type suffix.
//! - DQ-04 strings: double quotes, escapes `\n \t \\ \" \0`, raw strings `r"..."`, one line only.
//! - DQ-05 newlines and indentation are ignored inside `( )`, `[ ]` and `{ }`.
//! - DQ-06 keywords, and reserved words that may not be used as names.
//!
//! Errors are E01xx and stop the lexer at the first problem.

use crate::diagnostics::{CompileError, Diagnostic};
use crate::pyrepr::repr_char;
use crate::source::{Source, Span};
use crate::tokens::{
    FLOAT_SUFFIXES, INT_SUFFIXES, OPERATORS, RESERVED, Token, TokenKind, TokenValue, keyword,
};

type LexResult<T> = Result<T, Diagnostic>;

/// Turn `source` into tokens, ending with EOF.
pub fn lex(source: &Source) -> Result<Vec<Token>, CompileError> {
    Lexer::new(source).run().map_err(|d| CompileError {
        diagnostics: vec![d],
    })
}

/// For editors: tokens even when there are errors. The part of a line that the lexer rejects is read as
/// if it were blank, so that one unfinished string or bracket does not hide the rest of the file.
pub fn lex_tolerant(source: &Source) -> (Vec<Token>, Vec<Diagnostic>) {
    let mut chars = source.chars().to_vec();
    let mut errors: Vec<Diagnostic> = Vec::new();
    loop {
        let text: String = chars.iter().collect();
        let error = match Lexer::new(&Source::new(&source.name, &text)).run() {
            Ok(tokens) => return (tokens, errors),
            Err(d) => d,
        };
        let line = source.line_start(error.span.line);
        let end = line + source.line_chars(error.span.line).len();
        // Indentation and brackets are about the line as a whole.
        let whole = matches!(error.code, "E0101" | "E0102" | "E0107");
        let from = error.span.start.clamp(line, end);
        let is_blank = chars[from..end].iter().all(|c| c.is_whitespace());
        let from = if whole || is_blank { line } else { from };
        // After many errors this is not Scepter: give up on the rest of the file.
        let to = if errors.len() < 100 { end } else { chars.len() };
        for c in &mut chars[from..to] {
            if *c != '\n' {
                *c = ' ';
            }
        }
        errors.push(error);
    }
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn closer(open: char) -> char {
    match open {
        '(' => ')',
        '[' => ']',
        _ => '}',
    }
}

fn escape(c: char) -> Option<char> {
    match c {
        'n' => Some('\n'),
        't' => Some('\t'),
        '\\' => Some('\\'),
        '"' => Some('"'),
        '0' => Some('\0'),
        _ => None,
    }
}

/// Which numeric base a prefix letter selects, with its display name.
fn prefix_base(c: char) -> Option<(u32, &'static str)> {
    match c {
        'x' => Some((16, "hexadecimal")),
        'b' => Some((2, "binary")),
        'o' => Some((8, "octal")),
        _ => None,
    }
}

/// Digits and `_` groups: `\d+(_\d+)*` starting at `i`; returns the end, or None if no digit.
fn digit_groups(s: &[char], mut i: usize, base: u32) -> Option<usize> {
    let is_digit = |c: char| c.is_digit(base);
    if i >= s.len() || !is_digit(s[i]) {
        return None;
    }
    while i < s.len() && is_digit(s[i]) {
        i += 1;
    }
    while i + 1 < s.len() && s[i] == '_' && is_digit(s[i + 1]) {
        i += 1;
        while i < s.len() && is_digit(s[i]) {
            i += 1;
        }
    }
    Some(i)
}

/// Does `body` match `\d+(_\d+)*(\.\d+(_\d+)*)?([eE][+-]?\d+(_\d+)*)?` completely?
fn valid_decimal(body: &[char]) -> bool {
    let Some(mut i) = digit_groups(body, 0, 10) else {
        return false;
    };
    if i < body.len() && body[i] == '.' {
        match digit_groups(body, i + 1, 10) {
            Some(end) => i = end,
            None => return false,
        }
    }
    if i < body.len() && (body[i] == 'e' || body[i] == 'E') {
        let mut j = i + 1;
        if j < body.len() && (body[j] == '+' || body[j] == '-') {
            j += 1;
        }
        match digit_groups(body, j, 10) {
            Some(end) => i = end,
            None => return false,
        }
    }
    i == body.len()
}

/// Parse digits (with `_`) in `base`, saturating at `u128::MAX`.
fn parse_int(digits: &[char], base: u32) -> u128 {
    let mut value: u128 = 0;
    for c in digits.iter().filter(|c| **c != '_') {
        let d = u128::from(c.to_digit(base).unwrap_or(0));
        value = match value
            .checked_mul(u128::from(base))
            .and_then(|v| v.checked_add(d))
        {
            Some(v) => v,
            None => return u128::MAX,
        };
    }
    value
}

struct Lexer<'a> {
    source: &'a Source,
    tokens: Vec<Token>,
    /// The width of every open block. The bottom entry, 0, is the top level and is never popped.
    indents: Vec<usize>,
    /// Open brackets, innermost last: the bracket character and where it was opened.
    brackets: Vec<(char, Span)>,
    /// True while the current logical line has produced tokens but no NEWLINE yet.
    pending_newline: bool,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a Source) -> Self {
        Lexer {
            source,
            tokens: Vec::new(),
            indents: vec![0],
            brackets: Vec::new(),
            pending_newline: false,
        }
    }

    fn emit(&mut self, token: Token) {
        self.tokens.push(token);
        self.pending_newline = true;
    }

    fn run(mut self) -> LexResult<Vec<Token>> {
        let total_lines = self.source.line_count();
        let last_is_empty = self.source.chars().last().is_none_or(|c| *c == '\n');
        // A file that ends with "\n" has no phantom last line.
        let lines = if last_is_empty && total_lines > 0 {
            total_lines - 1
        } else {
            total_lines
        };
        for line_no in 1..=lines {
            let offset = self.source.line_start(line_no);
            let line: Vec<char> = self.source.line_chars(line_no).to_vec();
            self.lex_line(line_no, offset, &line)?;
        }

        if let Some(&(c, span)) = self.brackets.last() {
            return Err(Diagnostic::new(
                "E0107",
                format!("unclosed '{c}'"),
                span,
                "this bracket is never closed",
                "",
            ));
        }
        let len = self.source.len();
        let end = self.source.span(len, len);
        // End of file: close every block that is still open (one DEDENT each), then EOF.
        while self.indents.len() > 1 {
            self.indents.pop();
            self.tokens.push(Token::new(TokenKind::DEDENT, "", end));
        }
        self.tokens.push(Token::new(TokenKind::EOF, "", end));
        Ok(self.tokens)
    }

    fn lex_line(&mut self, line_no: usize, start: usize, line: &[char]) -> LexResult<()> {
        let n = line.len();
        let mut j = 0;
        while j < n && (line[j] == ' ' || line[j] == '\t') {
            j += 1;
        }
        // Blank, whitespace-only and comment-only lines produce no tokens and never change the
        // indentation. (We skip them BEFORE looking at the indentation.)
        if j == n || line[j] == '#' {
            return Ok(());
        }

        if self.brackets.is_empty() {
            // Only the first line of a logical line has meaningful indentation.
            if let Some(col) = line[..j].iter().position(|c| *c == '\t') {
                return Err(Diagnostic::new(
                    "E0101",
                    "tab in indentation",
                    Span {
                        line: line_no,
                        col: col + 1,
                        start: start + col,
                        end: start + col + 1,
                    },
                    "tabs are not allowed here",
                    "indent with spaces",
                ));
            }
            self.handle_indent(line_no, start, j)?;
        }

        self.scan(line, line_no, start, j)?;

        if self.brackets.is_empty() && self.pending_newline {
            // The logical line is complete.
            let last = self.tokens[self.tokens.len() - 1].span;
            let width = last.end - last.start;
            let end = Span {
                line: last.line,
                col: last.col + width,
                start: last.end,
                end: last.end,
            };
            self.tokens.push(Token::new(TokenKind::NEWLINE, "", end));
            self.pending_newline = false;
        }
        Ok(())
    }

    /// Compare this line's indentation with the stack and emit INDENT / DEDENT tokens.
    fn handle_indent(&mut self, line_no: usize, start: usize, width: usize) -> LexResult<()> {
        let span = Span {
            line: line_no,
            col: 1,
            start,
            end: start + width,
        };
        let top = self.indents[self.indents.len() - 1];
        if width > top {
            self.indents.push(width); // deeper: one INDENT, however many spaces deeper
            self.tokens.push(Token::new(TokenKind::INDENT, "", span));
            return Ok(());
        }
        while width < self.indents[self.indents.len() - 1] {
            // shallower: one DEDENT per block closed
            self.indents.pop();
            self.tokens.push(Token::new(TokenKind::DEDENT, "", span));
        }
        if width != self.indents[self.indents.len() - 1] {
            // it must land on a block that is still open
            return Err(Diagnostic::new(
                "E0102",
                "unindent does not match any outer indentation level",
                span,
                "this indentation was never opened",
                "use the same indentation as an enclosing block",
            ));
        }
        Ok(())
    }

    fn span(&self, line_no: usize, start: usize, a: usize, b: usize) -> Span {
        Span {
            line: line_no,
            col: a + 1,
            start: start + a,
            end: start + b,
        }
    }

    // ---- scanning the tokens of one line ----

    fn scan(&mut self, line: &[char], line_no: usize, start: usize, mut j: usize) -> LexResult<()> {
        let n = line.len();
        while j < n {
            let c = line[j];
            if c == ' ' || c == '\t' {
                j += 1;
            } else if c == '#' {
                break; // the rest of the line is a comment
            } else if c.is_ascii_digit() {
                j = self.number(line, line_no, start, j)?;
            } else if c == '"' {
                j = self.string(line, line_no, start, j, false)?;
            } else if c == 'r' && j + 1 < n && line[j + 1] == '"' {
                j = self.string(line, line_no, start, j, true)?;
            } else if is_ident_start(c) {
                j = self.name(line, line_no, start, j)?;
            } else {
                j = self.operator(line, line_no, start, j)?;
            }
        }
        Ok(())
    }

    /// Is the next thing after `at` an `=`? Blanks, comments and ends of lines do not count.
    fn assigned(&self, mut at: usize) -> bool {
        let text = self.source.chars();
        while let Some(c) = text.get(at) {
            match c {
                ' ' | '\r' | '\n' => at += 1,
                '#' => at += text[at..].iter().take_while(|c| **c != '\n').count(),
                _ => return *c == '=' && text.get(at + 1) != Some(&'='),
            }
        }
        false
    }

    fn name(&mut self, line: &[char], line_no: usize, start: usize, j: usize) -> LexResult<usize> {
        let mut k = j;
        while k < line.len() && is_ident_char(line[k]) {
            k += 1;
        }
        let word: String = line[j..k].iter().collect();
        let span = self.span(line_no, start, j, k);
        // `re.match(...)` and `parser.add_argument(type=int)`: Python has other words, and there they can only be names.
        let last = self.tokens.last().map(|t| t.kind);
        let is_name = last == Some(TokenKind::DOT)
            || matches!(last, Some(TokenKind::LPAREN | TokenKind::COMMA))
                && self.assigned(start + k);
        if is_name {
            self.emit(Token::new(TokenKind::NAME, word, span));
        } else if let Some(kind) = keyword(&word) {
            self.emit(Token::new(kind, word, span));
        } else if RESERVED.contains(&word.as_str()) {
            return Err(Diagnostic::new(
                "E0108",
                format!("`{word}` is a reserved word"),
                span,
                "reserved for a future version of Scepter",
                "choose another name",
            ));
        } else {
            self.emit(Token::new(TokenKind::NAME, word, span));
        }
        Ok(k)
    }

    fn operator(
        &mut self,
        line: &[char],
        line_no: usize,
        start: usize,
        j: usize,
    ) -> LexResult<usize> {
        for length in [3, 2, 1] {
            // longest match first: "**=" before "**" before "*"
            if j + length > line.len() {
                continue;
            }
            let text: String = line[j..j + length].iter().collect();
            if let Some((_, kind)) = OPERATORS.iter().find(|(t, _)| *t == text) {
                let span = self.span(line_no, start, j, j + length);
                self.track_brackets(&text, span)?;
                self.emit(Token::new(*kind, text, span));
                return Ok(j + length);
            }
        }
        Err(Diagnostic::new(
            "E0106",
            format!("unexpected character {}", repr_char(line[j])),
            self.span(line_no, start, j, j + 1),
            "Scepter does not use this character here",
            "",
        ))
    }

    /// Keep the stack of open brackets (DQ-05: no NEWLINE or INDENT while it is not empty).
    fn track_brackets(&mut self, text: &str, span: Span) -> LexResult<()> {
        match text {
            "(" | "[" | "{" => self
                .brackets
                .push((text.chars().next().unwrap_or('('), span)),
            ")" | "]" | "}" => {
                let Some((opener, _)) = self.brackets.pop() else {
                    return Err(Diagnostic::new(
                        "E0107",
                        format!("unmatched '{text}'"),
                        span,
                        "there is nothing to close",
                        "",
                    ));
                };
                if closer(opener).to_string() != text {
                    return Err(Diagnostic::new(
                        "E0107",
                        format!("mismatched '{text}'"),
                        span,
                        format!("expected '{}' here", closer(opener)),
                        "",
                    ));
                }
            }
            _ => {}
        }
        Ok(())
    }

    // ---- strings (DQ-04) ----

    fn string(
        &mut self,
        line: &[char],
        line_no: usize,
        start: usize,
        j: usize,
        raw: bool,
    ) -> LexResult<usize> {
        let n = line.len();
        let mut k = j + if raw { 2 } else { 1 }; // skip the opening quote (and the `r`)
        let mut chars = String::new();
        while k < n {
            let c = line[k];
            if c == '"' {
                let text: String = line[j..=k].iter().collect();
                let mut token =
                    Token::new(TokenKind::STRING, text, self.span(line_no, start, j, k + 1));
                token.value = TokenValue::Str(chars);
                self.emit(token);
                return Ok(k + 1);
            }
            if c == '\\' && !raw {
                if k + 1 >= n {
                    break; // a backslash at the end of the line: unterminated
                }
                let esc = line[k + 1];
                let Some(decoded) = escape(esc) else {
                    return Err(Diagnostic::new(
                        "E0104",
                        format!("unknown escape `\\{esc}`"),
                        self.span(line_no, start, k, k + 2),
                        "valid escapes are \\n \\t \\\\ \\\" \\0",
                        "use r\"...\" if you want backslashes kept as they are",
                    ));
                };
                chars.push(decoded);
                k += 2;
            } else {
                chars.push(c); // in a raw string a backslash is just a character
                k += 1;
            }
        }
        Err(Diagnostic::new(
            "E0103",
            "unterminated string",
            self.span(line_no, start, j, n),
            "this string has no closing quote on its line",
            "strings must end on the line where they start",
        ))
    }

    // ---- numbers (DQ-03) ----

    fn number(
        &mut self,
        line: &[char],
        line_no: usize,
        start: usize,
        j: usize,
    ) -> LexResult<usize> {
        let n = line.len();
        let mut base = 10;
        let mut base_name = "decimal";
        let mut is_float = false;
        let k;
        let mut int_value: u128 = 0;
        let mut float_value: f64 = 0.0;

        let prefix = if line[j] == '0' && j + 1 < n {
            prefix_base(line[j + 1])
        } else {
            None
        };
        if let Some((b, name)) = prefix {
            // 0x..., 0b... or 0o...
            base = b;
            base_name = name;
            let mut m = j + 2;
            let body_start = m;
            while m < n && (line[m].is_digit(base) || line[m] == '_') {
                m += 1;
            }
            let body = &line[body_start..m];
            if digit_groups(body, 0, base) != Some(body.len()) {
                return Err(Diagnostic::new(
                    "E0105",
                    format!("invalid {base_name} literal"),
                    self.span(line_no, start, j, m.max(j + 2)),
                    "expected digits, with single `_` between groups",
                    "",
                ));
            }
            if m < n && line[m].is_ascii_digit() {
                // for example 0b102
                return Err(Diagnostic::new(
                    "E0105",
                    format!(
                        "invalid digit {} in {base_name} literal",
                        repr_char(line[m])
                    ),
                    self.span(line_no, start, j, m + 1),
                    "",
                    "",
                ));
            }
            int_value = parse_int(body, base);
            k = m;
        } else {
            let mut m = j;
            while m < n && (line[m].is_ascii_digit() || line[m] == '_') {
                m += 1;
            }
            if m + 1 < n && line[m] == '.' && line[m + 1].is_ascii_digit() {
                // a fraction
                is_float = true;
                m += 1;
                while m < n && (line[m].is_ascii_digit() || line[m] == '_') {
                    m += 1;
                }
            }
            if m < n && (line[m] == 'e' || line[m] == 'E') {
                // an exponent, only if digits really follow
                let mut e = m + 1;
                if e < n && (line[e] == '+' || line[e] == '-') {
                    e += 1;
                }
                if e < n && line[e].is_ascii_digit() {
                    is_float = true;
                    m = e;
                    while m < n && (line[m].is_ascii_digit() || line[m] == '_') {
                        m += 1;
                    }
                }
            }
            let body = &line[j..m];
            if !valid_decimal(body) {
                return Err(Diagnostic::new(
                    "E0105",
                    "invalid number literal",
                    self.span(line_no, start, j, m),
                    "`_` may only sit between digits, one at a time",
                    "",
                ));
            }
            let clean: String = body.iter().filter(|c| **c != '_').collect();
            if is_float {
                float_value = clean.parse().unwrap_or(f64::INFINITY);
            } else {
                int_value = parse_int(body, 10);
            }
            k = m;
        }

        // An optional type suffix, written directly after the digits: 10u8, 1.0f32.
        let mut suffix = String::new();
        let mut k = k;
        if k < n && is_ident_start(line[k]) {
            let mut m = k;
            while m < n && is_ident_char(line[m]) {
                m += 1;
            }
            suffix = line[k..m].iter().collect();
            let span = self.span(line_no, start, j, m);
            let is_int_suffix = INT_SUFFIXES.contains(&suffix.as_str());
            let is_float_suffix = FLOAT_SUFFIXES.contains(&suffix.as_str());
            if !is_int_suffix && !is_float_suffix {
                return Err(Diagnostic::new(
                    "E0105",
                    format!("invalid suffix `{suffix}` on a number"),
                    span,
                    "valid suffixes: i8 i16 i32 i64 u8 u16 u32 u64 f32 f64",
                    "",
                ));
            }
            if is_int_suffix && is_float {
                return Err(Diagnostic::new(
                    "E0105",
                    format!("integer suffix `{suffix}` on a float literal"),
                    span,
                    "a number with a fraction or exponent can only be f32 or f64",
                    "",
                ));
            }
            if is_float_suffix && base != 10 {
                return Err(Diagnostic::new(
                    "E0105",
                    format!("float suffix `{suffix}` on a {base_name} literal"),
                    span,
                    "float suffixes only follow decimal numbers",
                    "",
                ));
            }
            k = m;
        }

        let text: String = line[j..k].iter().collect();
        let span = self.span(line_no, start, j, k);
        let mut token;
        if is_float || FLOAT_SUFFIXES.contains(&suffix.as_str()) {
            token = Token::new(TokenKind::FLOAT, text, span);
            token.value = TokenValue::Float(if is_float {
                float_value
            } else {
                int_value as f64
            });
        } else {
            token = Token::new(TokenKind::INT, text, span);
            token.value = TokenValue::Int(int_value);
        }
        token.suffix = suffix;
        self.emit(token);
        Ok(k)
    }
}
