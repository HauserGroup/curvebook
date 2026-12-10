//! Structured 2D equation segmentation for stacked fraction vinculum layout.

use serde::{Deserialize, Serialize};

use super::parser::{StyleState, extract_frac_args, match_balanced_math_delimiters, parse_segment, push_rich_span, trim_horiz_ws_nonempty};
use super::{MAX_MARKUP_DEPTH, RichText};

/// A segment of a structured 2D mathematical equation supporting stacked fractions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum EquationSegment {
    /// An inline styled rich-text run (variables, operators, scripts, Greek/math symbols).
    Inline(RichText),
    /// A stacked 2D fraction with a horizontal vinculum bar between `numerator` and `denominator`.
    Fraction { numerator: Vec<EquationSegment>, denominator: Vec<EquationSegment> },
}

/// Parse a TeX-subset equation into structured [`EquationSegment`] nodes for 2D layout.
///
/// Unwraps enclosing balanced `$...$` / `$$...$$` math delimiters (preserving currency literals
/// such as `"$100"` or `"Costs $5 to $10"`), splits top-level `\frac{num}{den}` sequences into
/// recursive [`EquationSegment::Fraction`] nodes, and parses inline runs via [`super::parse_markup`].
/// Empty inline segments are omitted.
#[must_use]
pub fn parse_equation_segments(input: &str) -> Vec<EquationSegment> {
    let mut out = Vec::new();
    let trimmed = input.trim();
    let (source, outer_in_math) = match unwrap_outer_math_delimiters(trimmed) {
        Some(inner) => (inner, true),
        None => (input, false),
    };
    let mut state = StyleState::from_script(super::SpanScript::Baseline);
    state.in_math = outer_in_math;
    parse_equation_segments_inner(source, &mut out, 0, &mut state);
    out
}

/// Unwrap enclosing balanced `$...$` or `$$...$$` math delimiters when they span the entire `trimmed` string.
#[must_use]
pub fn unwrap_outer_math_delimiters(trimmed: &str) -> Option<&str> {
    if trimmed.starts_with("$$") {
        let (inner, consumed) = match_balanced_math_delimiters(trimmed, 2)?;
        return (consumed == trimmed.len()).then_some(inner);
    }
    if trimmed.starts_with('$') {
        let (inner, consumed) = match_balanced_math_delimiters(trimmed, 1)?;
        return (consumed == trimmed.len()).then_some(inner);
    }
    None
}

fn match_math_for_segments(rest: &str) -> Option<(&str, usize)> {
    let delim_len = if rest.starts_with("$$") { 2 } else { 1 };
    match_balanced_math_delimiters(rest, delim_len)
}

fn ends_with_unescaped_script_marker(prefix: &str) -> bool {
    let Some(before) = prefix.strip_suffix(['^', '_']) else {
        return false;
    };
    before.bytes().rev().take_while(|&b| b == b'\\').count().is_multiple_of(2)
}

fn parse_inline_with_state(slice: &str, state: &mut StyleState, depth: usize) -> RichText {
    let mut spans = Vec::new();
    parse_segment(slice, state, &mut spans, depth);
    RichText { spans }
}

fn parse_equation_segments_inner(input: &str, out: &mut Vec<EquationSegment>, depth: usize, state: &mut StyleState) {
    if depth >= MAX_MARKUP_DEPTH {
        push_inline_segment(out, parse_inline_with_state(input, state, depth));
        return;
    }
    let mut idx = 0usize;
    let mut inline_start = 0usize;
    let mut brace_depth = 0usize;

    while let Some(rest) = input.get(idx..) {
        if rest.is_empty() {
            break;
        }
        if !state.in_math
            && brace_depth == 0
            && rest.starts_with('$')
            && let Some((inner, consumed)) = match_math_for_segments(rest)
        {
            if let Some(inline_slice) = input.get(inline_start..idx) {
                push_inline_segment(out, parse_inline_with_state(inline_slice, state, depth));
            }
            let mut math_state = state.with_math();
            parse_equation_segments_inner(inner, out, depth + 1, &mut math_state);
            idx += consumed;
            inline_start = idx;
            continue;
        }

        if rest.starts_with('\\') {
            let preceded_by_script = input.get(inline_start..idx).is_some_and(ends_with_unescaped_script_marker);
            if brace_depth == 0
                && !preceded_by_script
                && let Some((frac_seg, consumed)) = {
                    if let Some(inline_slice) = input.get(inline_start..idx)
                        && is_frac_prefix(rest)
                    {
                        push_inline_segment(out, parse_inline_with_state(inline_slice, state, depth));
                        inline_start = idx;
                    }
                    try_parse_frac_segment(rest, depth, state)
                }
            {
                out.push(frac_seg);
                idx += consumed;
                inline_start = idx;
                continue;
            }
            idx += step_backslash_in_segment(rest);
            continue;
        }

        let Some(ch) = rest.chars().next() else {
            break;
        };
        if ch == '{' {
            brace_depth = brace_depth.saturating_add(1);
        } else if ch == '}' {
            brace_depth = brace_depth.saturating_sub(1);
        }
        idx += ch.len_utf8();
    }

    if inline_start < input.len()
        && let Some(tail) = input.get(inline_start..)
    {
        push_inline_segment(out, parse_inline_with_state(tail, state, depth));
    }
}

fn is_frac_prefix(rest: &str) -> bool {
    let Some(after) = rest.get(1..) else {
        return false;
    };
    let name_len = after.bytes().take_while(u8::is_ascii_alphabetic).count();
    let Some((name, tail)) = after.split_at_checked(name_len) else {
        return false;
    };
    matches!(name, "frac" | "dfrac" | "tfrac") && extract_frac_args(tail).is_some()
}

fn try_parse_frac_segment(rest: &str, depth: usize, state: &StyleState) -> Option<(EquationSegment, usize)> {
    let after = rest.get(1..)?;
    let name_len = after.bytes().take_while(u8::is_ascii_alphabetic).count();
    let (name, tail) = after.split_at_checked(name_len)?;
    if !matches!(name, "frac" | "dfrac" | "tfrac") {
        return None;
    }
    let (num, den, args_consumed) = extract_frac_args(tail)?;
    let mut num_state = state.with_math();
    let mut numerator = Vec::new();
    parse_equation_segments_inner(trim_horiz_ws_nonempty(num), &mut numerator, depth + 1, &mut num_state);
    let mut den_state = state.with_math();
    let mut denominator = Vec::new();
    parse_equation_segments_inner(trim_horiz_ws_nonempty(den), &mut denominator, depth + 1, &mut den_state);
    Some((EquationSegment::Fraction { numerator, denominator }, 1 + name_len + args_consumed))
}

fn step_backslash_in_segment(rest: &str) -> usize {
    let Some(after) = rest.get(1..) else {
        return rest.len();
    };
    let name_len = after.bytes().take_while(u8::is_ascii_alphabetic).count();
    if name_len > 0 {
        return 1 + name_len;
    }
    match after.chars().next() {
        Some(ch) => 1 + ch.len_utf8(),
        None => 1,
    }
}

fn push_inline_segment(out: &mut Vec<EquationSegment>, rich: RichText) {
    if rich.is_empty() {
        return;
    }
    if let Some(EquationSegment::Inline(prev)) = out.last_mut() {
        for span in rich.spans {
            push_rich_span(&mut prev.spans, span);
        }
        return;
    }
    out.push(EquationSegment::Inline(rich));
}
