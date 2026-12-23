//! Diagnostics: the error data type and the one place that turns it into text.
//!
//! Error code ranges: E01xx lexer, E02xx parser, E03xx names and scope, E04xx types, E05xx
//! runtime. The registry lives in docs/syntax-spec-v0.md, appendix "Errors". The output format is
//! pinned to the Python prototype's `render()`, byte for byte (see docs/error-showcase.md).

use crate::source::{Source, Span};

/// One problem found in a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: &'static str,
    /// Short headline, for example "mismatched types".
    pub title: String,
    pub span: Span,
    /// Text printed after the `^^^` underline.
    pub label: String,
    /// Optional one-line suggestion.
    pub help: String,
}

impl Diagnostic {
    pub fn new(
        code: &'static str,
        title: impl Into<String>,
        span: Span,
        label: impl Into<String>,
        help: impl Into<String>,
    ) -> Diagnostic {
        Diagnostic {
            code,
            title: title.into(),
            span,
            label: label.into(),
            help: help.into(),
        }
    }
}

/// Lex, parse or type errors found in a program (exit code 65).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompileError {
    pub diagnostics: Vec<Diagnostic>,
}

/// Format one diagnostic like this (the gutter is as wide as the line number):
///
/// ```text
/// error[E0401]: mismatched types
///  --> examples/16_error_types.scep:7:21
///   |
/// 7 |     total = "ten" + count
///   |                     ^^^^^ expected str, found i64
///   |
///   = help: turn the value into text with `str(x)`
/// ```
pub fn render(diag: &Diagnostic, source: &Source) -> String {
    let text = source.line_text(diag.span.line);
    let text_len = text.chars().count();
    let number = diag.span.line.to_string();
    let pad = " ".repeat(number.len());
    // Underline to the end of the first line at most; always at least one caret.
    let room = text_len.saturating_sub(diag.span.col.saturating_sub(1));
    let width = diag
        .span
        .end
        .saturating_sub(diag.span.start)
        .min(room)
        .max(1);
    let mut underline = " ".repeat(diag.span.col.saturating_sub(1)) + &"^".repeat(width);
    if !diag.label.is_empty() {
        underline.push(' ');
        underline.push_str(&diag.label);
    }

    let mut lines = vec![
        format!("error[{}]: {}", diag.code, diag.title),
        format!(
            "{pad}--> {}:{}:{}",
            source.name, diag.span.line, diag.span.col
        ),
        format!("{pad} |"),
        format!("{number} | {text}"),
        format!("{pad} | {underline}"),
    ];
    if !diag.help.is_empty() {
        lines.push(format!("{pad} |"));
        lines.push(format!("{pad} = help: {}", diag.help));
    }
    lines.join("\n")
}

/// The text printed to stderr for a failed compile: every diagnostic followed by a blank line, and
/// a summary line when there is more than one (same as the prototype's `__main__`).
pub fn render_all(diags: &[Diagnostic], source: &Source) -> String {
    let mut out = String::new();
    for d in diags {
        out.push_str(&render(d, source));
        out.push_str("\n\n");
    }
    if diags.len() > 1 {
        out.push_str(&format!(
            "error: could not run `{}` because of {} errors\n",
            source.name,
            diags.len()
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_the_documented_shape() {
        let source = Source::new("t.scep", "    total = \"ten\" + count\n");
        let diag = Diagnostic::new(
            "E0401",
            "mismatched types",
            source.span(20, 25),
            "expected str, found i64",
            "turn the value into text with `str(x)`",
        );
        let out = render(&diag, &source);
        let expected = "\
error[E0401]: mismatched types
 --> t.scep:1:21
  |
1 |     total = \"ten\" + count
  |                     ^^^^^ expected str, found i64
  |
  = help: turn the value into text with `str(x)`";
        assert_eq!(out, expected);
    }

    #[test]
    fn the_gutter_is_as_wide_as_the_line_number() {
        let text = "\n".repeat(10) + "x\n";
        let source = Source::new("t.scep", &text);
        let diag = Diagnostic::new("E0201", "t", source.span(10, 11), "", "");
        let out = render(&diag, &source);
        assert!(
            out.contains("  --> t.scep:11:1\n   |\n11 | x\n   | ^"),
            "{out}"
        );
    }
}
