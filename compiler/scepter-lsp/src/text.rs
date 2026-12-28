//! Positions and file names: what the protocol calls them, and what the compiler does.
//!
//! The compiler counts characters; the protocol counts lines from 0 and, within a line, UTF-16 code
//! units. Files are known by a normalised absolute path with forward slashes.

use std::str::FromStr;

use lsp_types::{Position, Range, Uri};
use scepter_syntax::source::{Source, Span};
use scepter_syntax::stdlib;

/// The position of a character offset.
pub fn position(source: &Source, offset: usize) -> Position {
    let offset = offset.min(source.len());
    let at = source.span(offset, offset);
    let before = &source.chars()[offset - (at.col - 1)..offset];
    let column: usize = before.iter().map(|c| c.len_utf16()).sum();
    Position::new(at.line as u32 - 1, column as u32)
}

/// The character offset of a position. One outside the text becomes the nearest one inside.
pub fn offset(source: &Source, at: Position) -> usize {
    let line = at.line as usize + 1;
    if line > source.line_count() {
        return source.len();
    }
    let mut units = 0;
    let before = source.line_chars(line).iter().take_while(|c| {
        units += c.len_utf16();
        units <= at.character as usize
    });
    source.line_start(line) + before.count()
}

pub fn range(source: &Source, span: Span) -> Range {
    Range::new(position(source, span.start), position(source, span.end))
}

/// Replace a range of `text`. Without a range: all of it.
pub fn replace(text: &str, range: Option<Range>, new: &str) -> String {
    let new = clean(new);
    let Some(range) = range else {
        return new;
    };
    let source = Source::new("", text);
    let (a, b) = (offset(&source, range.start), offset(&source, range.end));
    let (from, to) = (a.min(b), a.max(b));
    let mut out: String = source.chars()[..from].iter().collect();
    out.push_str(&new);
    out.extend(&source.chars()[to..]);
    out
}

/// Text as the compiler reads it: every line ends with `\n`.
pub fn clean(text: &str) -> String {
    // The mark that some editors put in front of UTF-8 is no part of the program.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// The path of a document: `file:///d%3A/a%20b.scep` is `d:/a b.scep`. Something that is not a file (an
/// unsaved document) keeps its URI as its name.
pub fn path_of(uri: &Uri) -> String {
    let Some(rest) = uri.as_str().strip_prefix("file://") else {
        return uri.as_str().to_string();
    };
    let mut bytes = Vec::new();
    let mut chars = rest.bytes();
    while let Some(b) = chars.next() {
        let hex = |b: Option<u8>| b.and_then(|b| char::from(b).to_digit(16));
        if b != b'%' {
            bytes.push(b);
        } else if let (Some(high), Some(low)) = (hex(chars.next()), hex(chars.next())) {
            bytes.push((high * 16 + low) as u8);
        }
    }
    normal(&String::from_utf8_lossy(&bytes))
}

/// One spelling for a path: forward slashes, and on Windows a small drive letter without a slash.
pub fn normal(path: &str) -> String {
    let path = path.replace('\\', "/");
    let bare = path.strip_prefix('/').unwrap_or(&path);
    let mut letters = bare.chars();
    match (letters.next(), letters.next()) {
        (Some(drive), Some(':')) if drive.is_ascii_alphabetic() => {
            format!("{}{}", drive.to_ascii_lowercase(), &bare[1..])
        }
        _ => path,
    }
}

/// What to look a file up by: Windows does not distinguish upper and lower case.
pub fn key(path: &str) -> String {
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.to_string()
    }
}

pub fn uri_of(path: &str) -> Option<Uri> {
    let is_path = path.starts_with('/') || path.get(1..3) == Some(":/");
    if !is_path {
        return Uri::from_str(path).ok(); // an unsaved document
    }
    let mut out = String::from(if path.starts_with('/') {
        "file://"
    } else {
        "file:///"
    });
    for b in path.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    Uri::from_str(&out).ok()
}

/// `orb/nn.scep` for a file of the standard library: one in a folder called `stdlib`.
pub fn library_name(path: &str) -> Option<&'static str> {
    let mut names = stdlib::FILES.iter().map(|(name, _)| *name);
    names.find(|n| path.ends_with(&format!("/stdlib/{n}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn columns_count_utf16_units() {
        let source = Source::new("t", "a\n\"é😀\" x\n");
        let x = source.chars().iter().position(|c| *c == 'x').unwrap();
        assert_eq!(position(&source, x), Position::new(1, 6));
        assert_eq!(offset(&source, Position::new(1, 6)), x);
        // Beyond the line, beyond the text, and in the middle of a character.
        assert_eq!(offset(&source, Position::new(0, 99)), 1);
        assert_eq!(offset(&source, Position::new(99, 0)), source.len());
        assert_eq!(offset(&source, Position::new(1, 3)), 4);
    }

    #[test]
    fn edits_replace_ranges() {
        let r = |a, b, c, d| Some(Range::new(Position::new(a, b), Position::new(c, d)));
        assert_eq!(replace("ab\ncd\n", r(0, 1, 1, 1), "X\r\nY"), "aX\nYd\n");
        assert_eq!(replace("ab", r(5, 5, 9, 9), "!"), "ab!");
        assert_eq!(replace("ab", r(0, 2, 0, 0), ""), "");
        assert_eq!(replace("ab", None, "new"), "new");
    }

    #[test]
    fn uris_and_paths() {
        let uri = Uri::from_str("file:///d%3A/T3%20Code/%C3%A9.scep").unwrap();
        assert_eq!(path_of(&uri), "d:/T3 Code/é.scep");
        assert_eq!(uri_of("d:/T3 Code/é.scep").unwrap(), uri);
        let unix = Uri::from_str("file:///home/a/b.scep").unwrap();
        assert_eq!(path_of(&unix), "/home/a/b.scep");
        assert_eq!(uri_of("/home/a/b.scep").unwrap(), unix);
        let unsaved = Uri::from_str("untitled:Untitled-1").unwrap();
        assert_eq!(uri_of(&path_of(&unsaved)).unwrap(), unsaved);
        assert_eq!(normal(r"D:\a\b"), "d:/a/b");
    }

    #[test]
    fn library_files_are_recognised() {
        assert_eq!(library_name("d:/x/stdlib/orb/nn.scep"), Some("orb/nn.scep"));
        assert_eq!(library_name("d:/x/orb/nn.scep"), None);
    }
}
