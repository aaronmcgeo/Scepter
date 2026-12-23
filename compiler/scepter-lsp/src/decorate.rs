//! What the editor draws around the text: inlay hints, colours by meaning, and what can be folded.

use lsp_types::{
    FoldingRange, FoldingRangeKind, InlayHint, InlayHintKind, InlayHintLabel, Range, SemanticToken,
    SemanticTokenModifier, SemanticTokenType, SemanticTokens, SemanticTokensLegend,
};
use scepter_sema::Type;
use scepter_syntax::ast::Item;
use scepter_syntax::tokens::TokenKind as K;

use crate::analysis::Analysis;
use crate::index::{Kind, Sym, Use};
use crate::text;

// ---- inlay hints ----

/// What the user wants to see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hints {
    pub types: bool,
    pub shapes: bool,
}

/// The types of new variables, and the shapes of tensors wherever one is stored or returned.
pub fn inlay_hints(a: &Analysis, within: Range, wanted: Hints) -> Vec<InlayHint> {
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for h in &a.index.hints {
        let is_tensor = matches!(h.ty, Type::Tensor { .. });
        // Only a tensor changes its type when it is assigned again; for the others once is enough.
        let first = {
            let name = a.index.uses.iter().find(|u| u.span.end == h.at);
            let is_new = name.is_some_and(|u| u.sym == Sym::Local(u.span.start));
            is_new && !seen.contains(&h.at)
        };
        seen.push(h.at);
        let show = if is_tensor {
            wanted.shapes
        } else {
            wanted.types && first && !h.returned
        };
        let position = text::position(a.source(), h.at - a.global(0));
        if !show || position < within.start || position > within.end {
            continue;
        }
        out.push(InlayHint {
            position,
            label: InlayHintLabel::String(match h.returned {
                true => format!("  {}", h.ty),
                false => format!(": {}", h.ty),
            }),
            kind: Some(InlayHintKind::TYPE),
            text_edits: None,
            tooltip: None,
            padding_left: None,
            padding_right: None,
            data: None,
        });
    }
    out
}

// ---- semantic tokens ----

const TYPES: [SemanticTokenType; 12] = [
    SemanticTokenType::NAMESPACE,
    SemanticTokenType::TYPE,
    SemanticTokenType::STRUCT,
    SemanticTokenType::ENUM,
    SemanticTokenType::ENUM_MEMBER,
    SemanticTokenType::TYPE_PARAMETER,
    SemanticTokenType::PARAMETER,
    SemanticTokenType::VARIABLE,
    SemanticTokenType::PROPERTY,
    SemanticTokenType::FUNCTION,
    SemanticTokenType::METHOD,
    SemanticTokenType::KEYWORD,
];
const DECLARATION: u32 = 1;
const READONLY: u32 = 2;
const LIBRARY: u32 = 4;

pub fn legend() -> SemanticTokensLegend {
    SemanticTokensLegend {
        token_types: TYPES.to_vec(),
        token_modifiers: vec![
            SemanticTokenModifier::DECLARATION,
            SemanticTokenModifier::READONLY,
            SemanticTokenModifier::DEFAULT_LIBRARY,
        ],
    }
}

fn colour(a: &Analysis, u: &Use) -> (SemanticTokenType, u32) {
    let Some(def) = a.index.defs.get(&u.sym) else {
        return match &u.sym {
            Sym::Method(..) => (SemanticTokenType::METHOD, LIBRARY),
            Sym::Builtin(name) if name == "Nothing" => (SemanticTokenType::ENUM_MEMBER, LIBRARY),
            Sym::Builtin(name) => {
                let is_type = crate::builtins::names().any(|(n, t)| n == name && t);
                let kind = if is_type {
                    SemanticTokenType::TYPE
                } else {
                    SemanticTokenType::FUNCTION
                };
                (kind, LIBRARY)
            }
            _ => (SemanticTokenType::VARIABLE, 0),
        };
    };
    let declared = if def.span == u.span { DECLARATION } else { 0 };
    let (kind, more) = match def.kind {
        Kind::Variable => (SemanticTokenType::VARIABLE, 0),
        Kind::Parameter => (SemanticTokenType::PARAMETER, 0),
        Kind::Dimension => (SemanticTokenType::TYPE_PARAMETER, 0),
        Kind::Function => (SemanticTokenType::FUNCTION, 0),
        Kind::Struct => (SemanticTokenType::STRUCT, 0),
        Kind::Enum => (SemanticTokenType::ENUM, 0),
        Kind::Const => (SemanticTokenType::VARIABLE, READONLY),
        Kind::Field => (SemanticTokenType::PROPERTY, 0),
        Kind::Method => (SemanticTokenType::METHOD, 0),
        Kind::Variant => (SemanticTokenType::ENUM_MEMBER, 0),
        Kind::Module => (SemanticTokenType::NAMESPACE, 0),
    };
    (kind, declared | more)
}

/// A colour for every name. Keywords, numbers and strings are left to the grammar of the editor.
pub fn semantic_tokens(a: &Analysis) -> SemanticTokens {
    let mut data = Vec::new();
    let (mut line, mut column) = (0, 0);
    let mut end = 0;
    for u in &a.index.uses {
        let range = a.range(u.span);
        // Tokens may not overlap and may not go over the end of a line.
        if u.span.start < end || range.start.line != range.end.line {
            continue;
        }
        end = u.span.end;
        let (kind, modifiers) = colour(a, u);
        let kind = TYPES.iter().position(|t| *t == kind).unwrap_or(0);
        let at = range.start;
        data.push(SemanticToken {
            delta_line: at.line - line,
            delta_start: if at.line == line {
                at.character - column
            } else {
                at.character
            },
            length: range.end.character - at.character,
            token_type: kind as u32,
            token_modifiers_bitset: modifiers,
        });
        (line, column) = (at.line, at.character);
    }
    SemanticTokens {
        result_id: None,
        data,
    }
}

// ---- folding ----

/// Blocks, brackets over several lines, runs of comments, and the imports.
pub fn folding(a: &Analysis) -> Vec<FoldingRange> {
    let mut out: Vec<FoldingRange> = Vec::new();
    let mut add = |from: usize, to: usize, kind: Option<FoldingRangeKind>| {
        if to > from {
            out.push(FoldingRange {
                start_line: from as u32 - 1,
                end_line: to as u32 - 1,
                kind,
                ..Default::default()
            });
        }
    };
    let mut open = Vec::new(); // the lines on which blocks and brackets begin
    let mut line = 1; // of the last word
    for t in &a.tokens {
        match t.kind {
            K::INDENT => open.push(line),
            K::DEDENT => {
                if let Some(from) = open.pop() {
                    add(from, line, None);
                }
            }
            K::LPAREN | K::LBRACKET => {
                open.push(t.span.line);
                line = t.span.line;
            }
            K::RPAREN | K::RBRACKET => {
                if let Some(from) = open.pop() {
                    add(from, t.span.line - 1, None); // the closing bracket stays in sight
                }
                line = t.span.line;
            }
            K::NEWLINE | K::EOF => {}
            _ => line = t.span.line,
        }
    }
    let imports = a.outline.iter();
    let imports = imports.filter(|i| matches!(i, Item::Import { .. }));
    let lines: Vec<usize> = imports.map(|i| i.span().line).collect();
    if let (Some(first), Some(last)) = (lines.first(), lines.last()) {
        add(*first, *last, Some(FoldingRangeKind::Imports));
    }
    let source = a.source();
    let mut from = None;
    for n in 1..=source.line_count() + 1 {
        let is_comment = source.line_text(n).trim_start().starts_with('#');
        match (is_comment, from) {
            (true, None) => from = Some(n),
            (false, Some(first)) => {
                add(first, n - 1, Some(FoldingRangeKind::Comment));
                from = None;
            }
            _ => {}
        }
    }
    out
}
