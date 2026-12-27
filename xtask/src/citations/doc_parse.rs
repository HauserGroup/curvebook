//! Rust doc-comment lexing and published literature citation matching.

use super::{CitationViolation, push_cit};
use crate::rust_lex::{RustLexer, is_cfg_test_only, parse_string_literal};

/// Strictly sorted list of non-author capitalized words (`binary_search` in `CB-576`).
const NON_AUTHOR_CAPITALIZED_WORDS: &[&str] = &[
    "Algorithm",
    "Audit",
    "Chapter",
    "Column",
    "Columns",
    "Computes",
    "Default",
    "Equation",
    "Error",
    "Example",
    "Examples",
    "Figure",
    "Item",
    "Layer",
    "Maximum",
    "Minimum",
    "Mode",
    "Model",
    "Module",
    "Note",
    "Notes",
    "Option",
    "Output",
    "Part",
    "Phase",
    "Port",
    "Returns",
    "Row",
    "Rows",
    "Rule",
    "Rules",
    "Section",
    "See",
    "Sheet",
    "Stage",
    "Step",
    "Supports",
    "Table",
    "Tables",
    "Test",
    "Tests",
    "Value",
    "Values",
    "Version",
    "Wave",
];

const EXPLICIT_REFERENCE_MARKERS: &str = "doi:10.|doi.org/10.|dlmf.nist.gov|nist digital library of mathematical functions|nist strd|statistical reference datasets|itl.nist.gov/div898/strd|abramowitz & stegun|abramowitz and stegun";

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ModuleScanReport {
    pub module_cited: bool,
    pub public_routines: usize,
    pub public_routine_names: Vec<String>,
    pub violations: Vec<CitationViolation>,
}

#[derive(Debug, Clone)]
enum Token {
    InnerDoc(String),
    OuterDoc(String),
    OuterAttr { is_cfg_test: bool },
    Ident { text: String, line: usize },
    Punct(u8),
    Other,
}

#[must_use]
pub fn scan_module_source(rel_path: &str, source: &str) -> ModuleScanReport {
    let tokens = lex_module(source);
    let module_doc: Vec<&str> = tokens.iter().map_while(|t| if let Token::InnerDoc(s) = t { Some(s.as_str()) } else { None }).collect();
    let mut report = ModuleScanReport { module_cited: cites_published_reference(&module_doc.join("\n")), ..ModuleScanReport::default() };
    parse_container_items(&tokens, 0, tokens.len(), rel_path, &mut report);
    report
}

fn parse_container_items(tokens: &[Token], mut idx: usize, end: usize, rel_path: &str, report: &mut ModuleScanReport) {
    let (mut pending_doc, mut cfg_test_item) = (String::new(), false);
    while let Some(tok) = tokens.get(idx).filter(|_| idx < end) {
        match tok {
            Token::InnerDoc(_) => idx += 1,
            Token::OuterDoc(doc) => {
                if !pending_doc.is_empty() {
                    pending_doc.push('\n');
                }
                pending_doc.push_str(doc);
                idx += 1;
            }
            Token::OuterAttr { is_cfg_test } => (cfg_test_item, idx) = (cfg_test_item | *is_cfg_test, idx + 1),
            Token::Punct(b';' | b'}') => (pending_doc.clear(), cfg_test_item = false, idx += 1).0,
            _ if cfg_test_item => (idx = skip_item(tokens, idx, end), pending_doc.clear(), cfg_test_item = false).1,
            _ => (idx = inspect_item(tokens, idx, end, &pending_doc, rel_path, report), pending_doc.clear()).1,
        }
    }
}

fn inspect_item(tokens: &[Token], idx: usize, end: usize, item_doc: &str, rel_path: &str, report: &mut ModuleScanReport) -> usize {
    let (is_bare_pub, kw_idx) = parse_visibility(tokens, idx, end);
    let Some(Token::Ident { text: kw, .. }) = tokens.get(kw_idx) else { return skip_item(tokens, idx, end) };
    if is_bare_pub && let Some((fn_name, fn_line, after)) = match_fn_signature(tokens, kw_idx, end) {
        report.public_routines += 1;
        report.public_routine_names.push(fn_name.clone());
        if !report.module_cited && !cites_published_reference(item_doc) {
            push_cit(
                &mut report.violations,
                rel_path,
                fn_line,
                format!("public routine `{fn_name}` lacks a published D1 literature citation in its `///` doc comment or module `//!` header"),
            );
        }
        return skip_item(tokens, after, end);
    }
    if matches!(kw.as_str(), "mod" | "impl") {
        enter_or_skip_container(tokens, kw_idx + 1, end, kw == "impl", rel_path, report)
    } else {
        skip_item(tokens, idx, end)
    }
}

fn parse_visibility(tokens: &[Token], idx: usize, end: usize) -> (bool, usize) {
    if !matches!(tokens.get(idx), Some(Token::Ident { text, .. }) if text == "pub") {
        return (false, idx);
    }
    if matches!(tokens.get(idx + 1), Some(Token::Punct(b'('))) {
        let next = ((idx + 2)..end).find(|&cur| matches!(tokens.get(cur), Some(Token::Ident { text: w, .. }) if matches!(w.as_str(), "fn" | "const" | "async" | "unsafe" | "extern" | "struct" | "enum" | "union" | "type" | "trait" | "mod" | "use" | "static")));
        return (false, next.unwrap_or(end));
    }
    (true, idx + 1)
}

fn match_fn_signature(tokens: &[Token], mut idx: usize, end: usize) -> Option<(String, usize, usize)> {
    while let Some(Token::Ident { text, .. }) = tokens.get(idx).filter(|_| idx < end) {
        match text.as_str() {
            "const" | "async" | "unsafe" => idx += 1,
            "extern" => idx += 1 + usize::from(matches!(tokens.get(idx + 1), Some(Token::Other))),
            "fn" => {
                return match tokens.get(idx + 1) {
                    Some(Token::Ident { text: name, line }) => Some((name.clone(), *line, idx + 2)),
                    _ => None,
                };
            }
            _ => return None,
        }
    }
    None
}

fn enter_or_skip_container(
    tokens: &[Token],
    mut idx: usize,
    end: usize,
    reject_trait_for: bool,
    rel_path: &str,
    report: &mut ModuleScanReport,
) -> usize {
    let (mut saw_for, mut in_where, mut p, mut b, mut a) = (false, false, 0usize, 0usize, 0usize);
    while let Some(tok) = tokens.get(idx).filter(|_| idx < end) {
        let flat = p == 0 && b == 0 && a == 0;
        match tok {
            Token::Punct(b';') if p == 0 && b == 0 => return idx + 1,
            Token::Punct(b'(') => p += 1,
            Token::Punct(b')') => p = p.saturating_sub(1),
            Token::Punct(b'[') => b += 1,
            Token::Punct(b']') => b = b.saturating_sub(1),
            Token::Punct(b'<') => a += 1,
            Token::Punct(b'>') => a = a.saturating_sub(1),
            Token::Ident { text, .. } if reject_trait_for && flat && text == "where" => in_where = true,
            Token::Ident { text, .. } if reject_trait_for && flat && !in_where && text == "for" => saw_for = true,
            Token::Punct(b'{') => {
                let close = find_matching_rbrace(tokens, idx, end);
                if flat {
                    if !saw_for {
                        parse_container_items(tokens, idx + 1, close, rel_path, report);
                    }
                    return (close + 1).min(end);
                }
                idx = (close + 1).min(end);
                continue;
            }
            _ => {}
        }
        idx += 1;
    }
    end
}

fn skip_item(tokens: &[Token], mut idx: usize, end: usize) -> usize {
    let (mut p, mut b) = (0usize, 0usize);
    while let Some(tok) = tokens.get(idx).filter(|_| idx < end) {
        match tok {
            Token::Punct(b'(') => p += 1,
            Token::Punct(b')') => p = p.saturating_sub(1),
            Token::Punct(b'[') => b += 1,
            Token::Punct(b']') => b = b.saturating_sub(1),
            Token::Punct(b';') if p == 0 && b == 0 => return idx + 1,
            Token::Punct(b'{') => {
                let close = find_matching_rbrace(tokens, idx, end);
                if p == 0 && b == 0 && !matches!(tokens.get(close + 1), Some(Token::Punct(b'>'))) {
                    return (close + 1).min(end);
                }
                idx = (close + 1).min(end);
                continue;
            }
            _ => {}
        }
        idx += 1;
    }
    end
}

fn find_matching_rbrace(tokens: &[Token], open_idx: usize, end: usize) -> usize {
    let (mut depth, mut cur) = (0usize, open_idx);
    while let Some(tok) = tokens.get(cur).filter(|_| cur < end) {
        match tok {
            Token::Punct(b'{') => depth += 1,
            Token::Punct(b'}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return cur;
                }
            }
            _ => {}
        }
        cur += 1;
    }
    end
}

#[must_use]
pub fn cites_published_reference(doc: &str) -> bool {
    if doc.trim().is_empty() {
        return false;
    }
    let lower = doc.to_ascii_lowercase();
    EXPLICIT_REFERENCE_MARKERS.split('|').any(|m| lower.contains(m))
        || lower.match_indices("isbn").any(|(pos, _)| {
            pos.checked_sub(1).and_then(|k| lower.as_bytes().get(k)).is_none_or(|b| !b.is_ascii_alphanumeric())
                && lower.get(pos + 4..).is_some_and(|r| {
                    r.strip_prefix("-13")
                        .or_else(|| r.strip_prefix("-10"))
                        .unwrap_or(r)
                        .trim_start_matches([' ', ':', '-'])
                        .as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_digit)
                })
        })
        || contains_author_year_citation(doc)
}

fn contains_author_year_citation(doc: &str) -> bool {
    let bytes = doc.as_bytes();
    if bytes.len() < 4 {
        return false;
    }
    for idx in 0..=bytes.len() - 4 {
        if !is_publication_year_at(bytes, idx) {
            continue;
        }
        let mut ws = idx.saturating_sub(56);
        while ws > 0 && !doc.is_char_boundary(ws) {
            ws -= 1;
        }
        let Some(mut prefix) = doc.get(ws..idx) else { continue };
        if let Some((_, after)) = prefix.rsplit_once(['<', '>', '=', '[', ']', '`', '\n']) {
            prefix = after;
        }
        let trimmed = prefix.trim_end();
        let next_after = bytes.get(idx + 4 + usize::from(bytes.get(idx + 4).is_some_and(|b| matches!(b, b'a'..=b'd')))).copied();
        if trimmed.strip_suffix('(').or_else(|| trimmed.strip_suffix(',')).is_some_and(author_clause_ends_with_surname)
            || (matches!(next_after, Some(b')' | b';' | b',' | b']'))
                && trimmed.rsplit_once(['(', ';']).is_some_and(|(_, inside)| author_clause_ends_with_surname(inside)))
            || (matches!(next_after, None | Some(b')' | b';' | b',' | b'.' | b':' | b']' | b'\n' | b'\r'))
                && (trimmed.ends_with("et al.") || trimmed.ends_with("et al") || trimmed.contains('&'))
                && author_clause_ends_with_surname(trimmed))
        {
            return true;
        }
    }
    false
}

fn author_clause_ends_with_surname(clause: &str) -> bool {
    const CONN: &str = "and et al de van von di la le del der den ed eds";
    let tail = clause.rsplit_once(['.', '!', '?', ':']).map_or(clause, |(h, a)| {
        if a.trim().is_empty() || h.trim_end().ends_with("al") || h.trim_end().chars().last().is_some_and(char::is_uppercase) { clause } else { a }
    });
    for w in tail.split(|c: char| !(c.is_alphabetic() || matches!(c, '\'' | '\u{2019}' | '-' | '&'))).filter(|w| !w.is_empty()).rev() {
        let wl = w.to_ascii_lowercase();
        if w == "&" || CONN.split_ascii_whitespace().any(|c| c == wl) {
            continue;
        }
        let t = w.trim_matches(['\'', '\u{2019}', '-']);
        if t.len() == 1 && t.chars().all(char::is_uppercase) {
            continue;
        }
        let mut chars = t.chars();
        return chars.next().is_some_and(char::is_uppercase)
            && chars.any(char::is_lowercase)
            && NON_AUTHOR_CAPITALIZED_WORDS.binary_search(&t).is_err();
    }
    false
}

fn is_publication_year_at(bytes: &[u8], idx: usize) -> bool {
    let Some([d0, d1, d2, d3]) = bytes.get(idx..idx + 4).and_then(|s| <[u8; 4]>::try_from(s).ok()).filter(|s| s.iter().all(u8::is_ascii_digit))
    else {
        return false;
    };
    let year = usize::from(d0 - b'0') * 1000 + usize::from(d1 - b'0') * 100 + usize::from(d2 - b'0') * 10 + usize::from(d3 - b'0');
    if !(1700..=2035).contains(&year)
        || idx
            .checked_sub(1)
            .and_then(|k| bytes.get(k))
            .is_some_and(|&b| b.is_ascii_alphanumeric() || matches!(b, b'<' | b'>' | b'=' | b'+' | b'-' | b'*' | b'/' | b'.' | b'_'))
    {
        return false;
    }
    bytes.get(idx + 4).is_none_or(|&next| {
        !(next.is_ascii_digit()
            || matches!(next, b'.' | b'_')
            || (next.is_ascii_alphabetic() && !(matches!(next, b'a'..=b'd') && !bytes.get(idx + 5).is_some_and(u8::is_ascii_alphanumeric)))
            || (next == b'-'
                && bytes.get(idx + 5).is_some_and(u8::is_ascii_digit)
                && bytes.get(idx + 6).is_some_and(u8::is_ascii_digit)
                && !bytes.get(idx + 7).is_some_and(u8::is_ascii_digit)))
    })
}

fn lex_module(source: &str) -> Vec<Token> {
    let (mut lex, mut tokens) = (RustLexer::new(source), Vec::new());
    while !lex.is_eof() {
        if lex.skip_whitespace() {
            continue;
        }
        if let Some(doc) = lex.try_read_doc_or_skip_comment() {
            if let Some((is_inner, body)) = doc {
                tokens.push(if is_inner { Token::InnerDoc(body.to_owned()) } else { Token::OuterDoc(body.to_owned()) });
            }
        } else if let Some((is_inner, inside)) = lex.try_read_attribute() {
            if let Some(doc_val) = inside.strip_prefix("doc").and_then(|r| r.trim_start().strip_prefix('=')).and_then(parse_string_literal) {
                tokens.push(if is_inner { Token::InnerDoc(doc_val) } else { Token::OuterDoc(doc_val) });
            } else if !is_inner {
                let compact: String = inside.chars().filter(|c| !c.is_whitespace()).collect();
                tokens.push(Token::OuterAttr { is_cfg_test: is_cfg_test_only(&compact) });
            }
        } else if let Some(is_string) = lex.try_skip_string_or_char() {
            if is_string {
                tokens.push(Token::Other);
            }
        } else if let Some((line, ident)) = lex.try_read_identifier() {
            tokens.push(Token::Ident { text: ident.to_owned(), line });
        } else if matches!(lex.peek_bytes(2), Some(b"->" | b"=>" | b"<=" | b">=")) {
            tokens.push(Token::Other);
            lex.advance_one();
            lex.advance_one();
        } else if let Some(b) = lex.advance_char()
            && matches!(b, b'(' | b')' | b'[' | b']' | b'<' | b'>' | b'{' | b'}' | b';')
        {
            tokens.push(Token::Punct(b));
        }
    }
    tokens
}
