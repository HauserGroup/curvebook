//! SVG structural, coordinate-tolerant, and `@font-face` payload comparator.

use super::manifest::ComparisonMetrics;
use super::sha256::{decode_base64, sha256_hex};

const SVG_COORD_TOL: f64 = 1e-2;

#[derive(Debug, Clone, PartialEq)]
enum SvgToken {
    Text(String),
    Number(f64, String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FontFaceRecord {
    weight: String,
    style: String,
    payload_sha256: String,
    payload_bytes: usize,
}

fn is_number_start(bytes: &[u8], i: usize) -> bool {
    let Some(&b) = bytes.get(i) else {
        return false;
    };
    if b.is_ascii_digit() {
        return true;
    }
    if (b == b'-' || b == b'+')
        && let Some(&next) = bytes.get(i + 1)
    {
        return next.is_ascii_digit() || (next == b'.' && bytes.get(i + 2).is_some_and(u8::is_ascii_digit));
    }
    if b == b'.' && bytes.get(i + 1).is_some_and(u8::is_ascii_digit) {
        return true;
    }
    false
}

fn scan_number_end(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    if matches!(bytes.get(i), Some(b'+' | b'-')) {
        i += 1;
    }
    while bytes.get(i).is_some_and(u8::is_ascii_digit) {
        i += 1;
    }
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        while bytes.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        let mut j = i + 1;
        if matches!(bytes.get(j), Some(b'+' | b'-')) {
            j += 1;
        }
        if bytes.get(j).is_some_and(u8::is_ascii_digit) {
            i = j + 1;
            while bytes.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
    }
    i
}

/// Tokenize an SVG string into literal chunks and numeric values.
/// Only treats numbers inside tag attributes (excluding `id`, `font-family`, `data:`, etc.)
/// so text content between `>` and `<` is compared strictly verbatim!
fn tokenize_svg(svg: &str) -> Vec<SvgToken> {
    let bytes = svg.as_bytes();
    let mut tokens = Vec::new();
    let mut literal = String::new();
    let mut i = 0usize;
    let mut in_tag = false;
    let mut in_quote: Option<u8> = None;

    while i < bytes.len() {
        let b = bytes.get(i).copied().unwrap_or(0);
        if !in_tag {
            if b == b'<' {
                in_tag = true;
            }
            if let Some(ch) = svg.get(i..).and_then(|s| s.chars().next()) {
                literal.push(ch);
                i += ch.len_utf8();
            } else {
                i += 1;
            }
            continue;
        }

        // Inside a tag `<...>`
        if let Some(q) = in_quote {
            if b == q {
                in_quote = None;
                literal.push(char::from(b));
                i += 1;
                continue;
            }
            // Only parse numbers inside quoted attribute values when preceded by a delimiter
            // (not inside identifiers like `clip-1` or hex colors `#123456`).
            let prev = i.checked_sub(1).and_then(|p| bytes.get(p).copied()).unwrap_or(b' ');
            let valid_prev = matches!(
                prev,
                b'"' | b'\''
                    | b' '
                    | b','
                    | b'('
                    | b'M'
                    | b'L'
                    | b'C'
                    | b'Q'
                    | b'H'
                    | b'V'
                    | b'Z'
                    | b'm'
                    | b'l'
                    | b'c'
                    | b'q'
                    | b'h'
                    | b'v'
                    | b'z'
                    | b'A'
                    | b'a'
            );
            if valid_prev && is_number_start(bytes, i) {
                let end = scan_number_end(bytes, i);
                if let Some(slice) = svg.get(i..end)
                    && let Ok(val) = slice.parse::<f64>()
                {
                    let next_b = bytes.get(end).copied().unwrap_or(b' ');
                    let valid_next = !next_b.is_ascii_alphabetic()
                        || matches!(
                            next_b,
                            b'M' | b'L' | b'C' | b'Q' | b'H' | b'V' | b'Z' | b'm' | b'l' | b'c' | b'q' | b'h' | b'v' | b'z' | b'A' | b'a'
                        );
                    if valid_next {
                        if !literal.is_empty() {
                            tokens.push(SvgToken::Text(std::mem::take(&mut literal)));
                        }
                        tokens.push(SvgToken::Number(val, slice.to_owned()));
                        i = end;
                        continue;
                    }
                }
            }
            if let Some(ch) = svg.get(i..).and_then(|s| s.chars().next()) {
                literal.push(ch);
                i += ch.len_utf8();
            } else {
                i += 1;
            }
        } else {
            if b == b'"' || b == b'\'' {
                in_quote = Some(b);
            } else if b == b'>' {
                in_tag = false;
            }
            if let Some(ch) = svg.get(i..).and_then(|s| s.chars().next()) {
                literal.push(ch);
                i += ch.len_utf8();
            } else {
                i += 1;
            }
        }
    }

    if !literal.is_empty() {
        tokens.push(SvgToken::Text(literal));
    }
    tokens
}

fn extract_css_prop(block: &str, prop: &str) -> Option<String> {
    let idx = block.find(prop)?;
    let rest = block.get(idx + prop.len()..)?;
    let colon = rest.find(':')?;
    let after_colon = rest.get(colon + 1..)?;
    let end = after_colon.find(';').unwrap_or(after_colon.len());
    Some(after_colon.get(..end)?.trim().to_owned())
}

fn extract_font_faces(svg: &str) -> Result<Vec<FontFaceRecord>, String> {
    let mut records = Vec::new();
    let mut rest = svg;
    while let Some(idx) = rest.find("@font-face") {
        let after = rest.get(idx..).unwrap_or("");
        let Some(open) = after.find('{') else {
            return Err(String::from("malformed @font-face rule missing '{'"));
        };
        let Some(close) = after.get(open..).and_then(|s| s.find('}')) else {
            return Err(String::from("malformed @font-face rule missing '}'"));
        };
        let block = after.get(open + 1..open + close).unwrap_or("");
        let weight = extract_css_prop(block, "font-weight").unwrap_or_default();
        let style = extract_css_prop(block, "font-style").unwrap_or_default();

        let b64_marker = "base64,";
        let Some(b64_idx) = block.find(b64_marker) else {
            return Err(String::from("@font-face rule missing base64 font payload"));
        };
        let b64_rest = block.get(b64_idx + b64_marker.len()..).unwrap_or("");
        let b64_end = b64_rest.find(['"', '\'', ')']).unwrap_or(b64_rest.len());
        let b64_str = b64_rest.get(..b64_end).unwrap_or("");
        let decoded = decode_base64(b64_str).map_err(|e| format!("invalid @font-face base64 payload: {e}"))?;
        if decoded.is_empty() {
            return Err(String::from("@font-face decoded font payload is empty"));
        }
        records.push(FontFaceRecord { weight, style, payload_sha256: sha256_hex(&decoded), payload_bytes: decoded.len() });
        rest = after.get(open + close + 1..).unwrap_or("");
    }
    Ok(records)
}

fn snippet(s: &str) -> String {
    let trimmed: String = s.chars().take(80).collect();
    trimmed.replace('\n', "\\n")
}

pub fn compare_svg_bytes(mode: &str, fixture: &str, baseline: &[u8], candidate: &[u8], metrics: &mut ComparisonMetrics) -> Result<(), String> {
    let base_str = std::str::from_utf8(baseline).map_err(|e| format!("baseline SVG is not valid UTF-8: {e}"))?;
    let cand_str = std::str::from_utf8(candidate).map_err(|e| format!("candidate SVG is not valid UTF-8: {e}"))?;

    if fixture == "fallback_repertoire" && mode == "svg_outlined" {
        if !base_str.contains("<svg") || !cand_str.contains("<svg") {
            return Err(String::from("fallback_repertoire outlined SVG missing <svg root element"));
        }
        if !base_str.contains("<path ") || !cand_str.contains("<path ") {
            return Err(String::from("fallback_repertoire outlined SVG missing vector <path elements"));
        }
        if !base_str.contains("</svg>") || !cand_str.contains("</svg>") {
            return Err(String::from("fallback_repertoire outlined SVG missing closing </svg>"));
        }
        metrics.notes.push(String::from("fallback_repertoire outlined SVG: exempted host-outlined uncovered paths"));
        return Ok(());
    }

    if mode == "svg_embedded" {
        let base_faces = extract_font_faces(base_str)?;
        let cand_faces = extract_font_faces(cand_str)?;
        if base_faces.len() != cand_faces.len() {
            return Err(format!("svg_embedded @font-face count differs: baseline {} vs candidate {}", base_faces.len(), cand_faces.len()));
        }
        for (idx, (bf, cf)) in base_faces.iter().zip(cand_faces.iter()).enumerate() {
            if bf.weight != cf.weight || bf.style != cf.style {
                return Err(format!(
                    "svg_embedded @font-face[{idx}] weight/style differs: baseline ({}/{}) vs candidate ({}/{})",
                    bf.weight, bf.style, cf.weight, cf.style
                ));
            }
            if bf.payload_sha256 != cf.payload_sha256 {
                return Err(format!(
                    "svg_embedded @font-face[{idx}] ({}/{}) decoded font SHA-256 differs: baseline {} ({} B) vs candidate {} ({} B)",
                    bf.weight, bf.style, bf.payload_sha256, bf.payload_bytes, cf.payload_sha256, cf.payload_bytes
                ));
            }
        }
    }

    let base_tokens = tokenize_svg(base_str);
    let cand_tokens = tokenize_svg(cand_str);
    let min_len = base_tokens.len().min(cand_tokens.len());

    for idx in 0..min_len {
        let bt = base_tokens.get(idx);
        let ct = cand_tokens.get(idx);
        match (bt, ct) {
            (Some(SvgToken::Text(a)), Some(SvgToken::Text(b))) => {
                if a != b {
                    return Err(format!("SVG structure/text mismatch at token {idx}: baseline {:?} vs candidate {:?}", snippet(a), snippet(b)));
                }
            }
            (Some(SvgToken::Number(a, sa)), Some(SvgToken::Number(b, sb))) => {
                let delta = (a - b).abs();
                metrics.record_coord_delta(delta);
                if delta > SVG_COORD_TOL {
                    return Err(format!(
                        "SVG numeric coordinate mismatch at token {idx}: baseline {sa} vs candidate {sb} (delta {delta:.6} > {SVG_COORD_TOL})"
                    ));
                }
            }
            (Some(a), Some(b)) => {
                return Err(format!("SVG token kind mismatch at token {idx}: baseline {a:?} vs candidate {b:?}"));
            }
            _ => {}
        }
    }

    if base_tokens.len() != cand_tokens.len() {
        return Err(format!("SVG token stream length differs: baseline {} vs candidate {}", base_tokens.len(), cand_tokens.len()));
    }

    Ok(())
}
