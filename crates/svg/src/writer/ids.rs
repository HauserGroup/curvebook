//! XML/SVG `id` sanitization and document-wide uniqueness tracking for semantic `<g id="...">` groups.

use std::collections::HashSet;

/// Sanitize an arbitrary logical group name into a valid ASCII XML/SVG `id` token.
///
/// Allowed characters are ASCII `[A-Za-z0-9_-]`. Non-allowed characters are collapsed into single
/// `-` separators, leading/trailing `-` are stripped, a leading ASCII digit is prefixed with `_`,
/// and empty results fall back to `"group"`.
#[must_use]
pub fn sanitize_svg_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_dash = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch);
            prev_dash = false;
        } else if ch == '-' {
            if !out.is_empty() && !prev_dash {
                out.push('-');
                prev_dash = true;
            }
        } else if !out.is_empty() && !prev_dash {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        return String::from("group");
    }
    if out.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        out.insert(0, '_');
    }
    out
}

/// Produce a document-unique SVG `id` derived from `raw`, recording it in `used`.
///
/// The first occurrence of a sanitized base `id` returns `base` unchanged; subsequent duplicates
/// receive numeric suffixes `base-2`, `base-3`, and so on until an unused identifier is found.
pub fn unique_group_id(used: &mut HashSet<String>, raw: &str) -> String {
    let base = sanitize_svg_id(raw);
    if used.insert(base.clone()) {
        return base;
    }
    let mut suffix: usize = 2;
    loop {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix = suffix.saturating_add(1);
    }
}
