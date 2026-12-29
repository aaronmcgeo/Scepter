//! Source files and spans, the positions every stage and every diagnostic use.
//!
//! Like the Python prototype, offsets and columns count *characters* (Unicode scalar values), not
//! bytes. That keeps the `^^^` underline under the right characters for any input, and makes the
//! Rust front end print exactly what the prototype prints.

/// A region of source text. `line` and `col` are 1-based; `start` and `end` are character offsets
/// into the whole file (`end` is exclusive).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Span {
    pub line: usize,
    pub col: usize,
    pub start: usize,
    pub end: usize,
}

impl Span {
    /// The span from the start of `self` to the end of `other`.
    pub fn join(self, other: Span) -> Span {
        Span {
            line: self.line,
            col: self.col,
            start: self.start,
            end: other.end,
        }
    }
}

/// One source file: its name (as shown in error messages) and its characters.
#[derive(Debug)]
pub struct Source {
    pub name: String,
    chars: Vec<char>,
    /// Character offset where each line starts (line 1 starts at offset 0).
    line_starts: Vec<usize>,
}

impl Source {
    /// The `##` lines directly above a line, and above the decorators that stand there: the documentation of what is defined in it.
    pub fn doc_above(&self, line: usize) -> String {
        let text = |n: usize| self.line_text(n).trim().to_string();
        let mut above = (1..line).rev().map(text).peekable();
        while above.next_if(|l| l.starts_with('@')).is_some() {}
        let mut lines: Vec<String> = above.take_while(|l| l.starts_with("##")).collect();
        lines.reverse();
        let text = |l: &String| l.trim_start_matches('#').trim().to_string();
        lines.iter().map(text).collect::<Vec<_>>().join("\n")
    }

    pub fn new(name: &str, text: &str) -> Source {
        let chars: Vec<char> = text.chars().collect();
        let mut line_starts = vec![0];
        for (i, c) in chars.iter().enumerate() {
            if *c == '\n' {
                line_starts.push(i + 1);
            }
        }
        Source {
            name: name.to_string(),
            chars,
            line_starts,
        }
    }

    pub fn chars(&self) -> &[char] {
        &self.chars
    }

    pub fn len(&self) -> usize {
        self.chars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// The number of lines (a final line without a newline counts; so does the empty last line
    /// after a trailing newline, like Python's `text.split("\n")`).
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    /// The character offset where 1-based `line` starts (the end of the file if out of range).
    pub fn line_start(&self, line: usize) -> usize {
        match line {
            0 => 0,
            _ => self
                .line_starts
                .get(line - 1)
                .copied()
                .unwrap_or(self.chars.len()),
        }
    }

    /// The characters of 1-based `line`, without its newline and without trailing `\r`.
    pub fn line_chars(&self, line: usize) -> &[char] {
        if line == 0 || line > self.line_starts.len() {
            return &[];
        }
        let start = self.line_starts[line - 1];
        let mut end = self
            .line_starts
            .get(line)
            .map_or(self.chars.len(), |next| next - 1);
        while end > start && self.chars[end - 1] == '\r' {
            end -= 1;
        }
        &self.chars[start..end]
    }

    /// The text of 1-based `line` ("" if out of range).
    pub fn line_text(&self, line: usize) -> String {
        self.line_chars(line).iter().collect()
    }

    /// Build a `Span` from two offsets, working out the line and column of `start`.
    pub fn span(&self, start: usize, end: usize) -> Span {
        // The last line whose start is <= `start`.
        let line = self.line_starts.partition_point(|&s| s <= start).max(1);
        let col = start - self.line_starts[line - 1] + 1;
        Span {
            line,
            col,
            start,
            end,
        }
    }

    /// The source text covered by `span`.
    pub fn slice(&self, span: Span) -> String {
        let end = span.end.min(self.chars.len());
        let start = span.start.min(end);
        self.chars[start..end].iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_and_columns_count_characters() {
        let s = Source::new("t.scep", "ab\nçd\r\n\nx");
        assert_eq!(s.line_count(), 4);
        assert_eq!(s.line_text(1), "ab");
        assert_eq!(s.line_text(2), "çd");
        assert_eq!(s.line_text(3), "");
        assert_eq!(s.line_text(9), "");
        let sp = s.span(4, 5); // the `d`
        assert_eq!((sp.line, sp.col), (2, 2));
        let end = s.span(s.len(), s.len());
        assert_eq!((end.line, end.col), (4, 2));
    }

    #[test]
    fn an_offset_after_a_trailing_newline_is_on_a_new_line() {
        let s = Source::new("t.scep", "x\n");
        let end = s.span(2, 2);
        assert_eq!((end.line, end.col), (2, 1));
    }
}
