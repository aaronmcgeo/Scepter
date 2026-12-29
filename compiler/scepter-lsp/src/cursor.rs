//! Where the cursor is, found from the characters alone: while a line is being typed it seldom parses, and
//! then there are no tokens and no tree to ask.

use scepter_syntax::source::Source;

/// A bracket that is open at the cursor.
#[derive(Clone, Debug, PartialEq)]
pub struct Open {
    pub bracket: char,
    pub at: usize,
    /// How many commas came after it, not counting those inside other brackets.
    pub commas: usize,
}

#[derive(Debug, PartialEq)]
pub struct Cursor {
    pub offset: usize,
    /// Inside a string or a comment.
    pub in_text: bool,
    /// The open brackets, the innermost last.
    pub open: Vec<Open>,
    /// Where the statement starts (it can go on over several lines inside a bracket).
    pub statement: usize,
    /// Where the word that ends at the cursor starts; the cursor itself when there is none.
    pub word: usize,
    /// The dot directly before that word.
    pub dot: Option<usize>,
}

pub fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Words that start a statement and cannot stand inside a bracket. After an unclosed bracket further up,
/// they tell that a new statement begins. (`if`, `else` and `for` are not among them: expressions that
/// are broken into lines can start a line with them.)
const STARTS: [&str; 20] = [
    "def", "struct", "model", "enum", "import", "from", "elif", "while", "par", "return", "match",
    "case", "with", "try", "except", "comptime", "pass", "break", "continue", "in",
];

impl Cursor {
    pub fn new(source: &Source, offset: usize) -> Cursor {
        let chars = source.chars();
        let offset = offset.min(chars.len());
        let (mut open, mut statement, mut in_text) = (Vec::<Open>::new(), 0, false);
        let mut i = 0;
        while i < offset {
            // At the start of a line.
            in_text = false;
            let end = (i..chars.len()).find(|k| chars[*k] == '\n');
            let end = end.unwrap_or(chars.len());
            let first = (i..end).find(|k| chars[*k] != ' ').unwrap_or(end);
            let word: String = chars[first..end]
                .iter()
                .take_while(|c| is_word(**c))
                .collect();
            if open.is_empty() || STARTS[..17].contains(&word.as_str()) {
                open.clear();
                statement = i;
            }
            let mut quote = None; // Some(raw) in a string
            let mut k = i;
            while k < end.min(offset) {
                let c = chars[k];
                match (quote, c) {
                    (Some(false), '\\') => k += 1,
                    (Some(_), '"') => quote = None,
                    (Some(_), _) => {}
                    (None, '"') => {
                        let raw = k > i && chars[k - 1] == 'r';
                        quote = Some(raw && !(k > i + 1 && is_word(chars[k - 2])));
                    }
                    (None, '#') => {
                        in_text = true;
                        break;
                    }
                    (None, '(' | '[' | '{') => open.push(Open {
                        bracket: c,
                        at: k,
                        commas: 0,
                    }),
                    (None, ')' | ']' | '}') => {
                        open.pop();
                    }
                    (None, ',') => {
                        if let Some(o) = open.last_mut() {
                            o.commas += 1;
                        }
                    }
                    _ => {}
                }
                k += 1;
            }
            in_text |= quote.is_some();
            i = end + 1;
        }
        if offset > 0 && chars[offset - 1] == '\n' {
            in_text = false;
            if open.is_empty() {
                statement = offset;
            }
        }
        let before = |mut at: usize, f: fn(char) -> bool| {
            while at > 0 && f(chars[at - 1]) {
                at -= 1;
            }
            at
        };
        let word = before(offset, is_word);
        let dot = (word > 0 && chars[word - 1] == '.').then(|| word - 1);
        Cursor {
            offset,
            in_text,
            open,
            statement,
            word,
            dot,
        }
    }
}

/// Where the value that ends at `end` starts: `a.b(c)[0]` in `x + a.b(c)[0]`.
pub fn value_start(source: &Source, end: usize) -> usize {
    let chars = source.chars();
    let mut at = end;
    loop {
        let Some(last) = at.checked_sub(1).map(|k| chars[k]) else {
            return at;
        };
        if is_word(last) {
            while at > 0 && is_word(chars[at - 1]) {
                at -= 1;
            }
        } else if matches!(last, ')' | ']') {
            // Back to the bracket that opens it.
            let mut depth = 0;
            loop {
                let Some(k) = at.checked_sub(1) else {
                    return end; // it is never opened
                };
                at = k;
                match chars[k] {
                    ')' | ']' => depth += 1,
                    '(' | '[' => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    break;
                }
            }
            // `f(x)` and `xs[0]` go on to the left; `(a + b)` does not.
            if at > 0 && (is_word(chars[at - 1]) || matches!(chars[at - 1], ')' | ']')) {
                continue;
            }
        } else if last == '"' && at >= 2 {
            at -= 1;
            while at > 0 && chars[at - 1] != '"' && chars[at - 1] != '\n' {
                at -= 1;
            }
            return at.saturating_sub(1);
        } else {
            return at;
        }
        if at > 0 && chars[at - 1] == '.' {
            at -= 1;
        } else {
            return at;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cursor at the `|` of a text.
    fn cursor(text: &str) -> (Source, Cursor) {
        let at = text.chars().position(|c| c == '|').unwrap();
        let source = Source::new("t", &text.replacen('|', "", 1));
        let cursor = Cursor::new(&source, at);
        (source, cursor)
    }

    #[test]
    fn words_dots_and_brackets() {
        let c = cursor("def f():\n    x = g(1, [a, b], p.le|").1;
        assert_eq!((c.word, c.dot), (32, Some(31)));
        assert_eq!(c.statement, 9);
        assert_eq!(c.open.len(), 1);
        assert_eq!((c.open[0].at, c.open[0].commas), (18, 2));
        let c = cursor("f(\n    a,\n    |").1;
        assert_eq!((c.open.len(), c.open[0].commas, c.statement), (1, 1, 0));
        let c = cursor("f()\n|").1;
        assert_eq!((c.open.len(), c.statement), (0, 4));
    }

    #[test]
    fn strings_and_comments() {
        for (text, inside) in [
            ("x = \"a|", true),
            ("x = \"a\"|", false),
            ("x = \"a\\\"|", true),
            ("x = r\"a\\\"|", false),
            ("x = 1  # wh|", true),
            ("x = \"#\" + |", false),
            ("# one\n|", false),
            ("x = f(\"(,\", |", false),
        ] {
            assert_eq!(cursor(text).1.in_text, inside, "{text}");
        }
        assert_eq!(cursor("x = f(\"(,\", |").1.open[0].commas, 1);
    }

    #[test]
    fn an_unclosed_bracket_ends_where_a_statement_starts() {
        assert_eq!(cursor("x = f(1,\ndef g():\n    y|").1.open, vec![]);
        assert_eq!(cursor("x = f(1,\n    if_|").1.open.len(), 1);
    }

    #[test]
    fn values_are_found_backwards() {
        for (text, value) in [
            ("x + a.b(c, (d))[0].e|", "a.b(c, (d))[0].e"),
            ("f(p|", "p"),
            ("-(a + b)|", "(a + b)"),
            ("print(\"a b\"|", "\"a b\""),
            ("x + |", ""),
            (")|", ""),
        ] {
            let (source, c) = cursor(text);
            let start = value_start(&source, c.offset);
            let found: String = source.chars()[start..c.offset].iter().collect();
            assert_eq!(found, value, "{text}");
        }
    }
}
