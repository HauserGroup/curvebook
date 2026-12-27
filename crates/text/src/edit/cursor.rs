//! Cluster-aware cursor with visual line-wrap / BiDi affinity (`TextAffinity`, `ClusterCursor`).
//!
//! Ensures horizontal cursor movement and deletion never split combining-mark grapheme clusters
//! (such as `x̄` = `x` + `U+0304`, `ŷ` = `y` + `U+0302`, or `α̂` = `α` + `U+0302`).

use serde::{Deserialize, Serialize};

use crate::metrics::is_combining_mark;

use super::{floor_char, line_end, line_start, next_word, prev_word};

/// Visual side of a byte offset at soft line-wrap or BiDi run boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TextAffinity {
    /// Visually attached to the preceding character/line (end of previous wrapped line).
    Upstream,
    /// Visually attached to the following character/line (start of next wrapped line).
    #[default]
    Downstream,
}

/// Byte-offset cursor with [`TextAffinity`] for grapheme-cluster-safe rich-text editing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct ClusterCursor {
    pub byte_offset: usize,
    pub affinity: TextAffinity,
}

/// Returns `true` when `ch` extends the preceding base character as part of one grapheme cluster
/// (combining marks, variation selectors, zero-width joiner, emoji skin-tone modifiers, or tag chars).
#[must_use]
fn is_cluster_extender(ch: char) -> bool {
    is_combining_mark(ch) || ch == '\u{200D}' || matches!(ch as u32, 0xFE00..=0xFE0F | 0x1F3FB..=0x1F3FF | 0xE0020..=0xE007F | 0xE0100..=0xE01EF)
}

#[must_use]
const fn is_regional_indicator(ch: char) -> bool {
    matches!(ch as u32, 0x1F1E6..=0x1F1FF)
}

/// Count consecutive Regional Indicator codepoints immediately preceding `pos` in `s` (UAX #29 GB12/GB13).
#[must_use]
fn preceding_ri_count(s: &str, pos: usize) -> usize {
    let Some(prefix) = s.get(..pos) else {
        return 0;
    };
    prefix.chars().rev().take_while(|&ch| is_regional_indicator(ch)).count()
}

/// Snap `byte` backward to the start of its enclosing grapheme cluster in `s`.
#[must_use]
pub fn floor_cluster(s: &str, byte: usize) -> usize {
    let mut pos = floor_char(s, byte);
    while pos > 0 {
        let Some(ch) = s.get(pos..).and_then(|rest| rest.chars().next()) else {
            break;
        };
        let Some(prefix) = s.get(..pos) else {
            break;
        };
        if ch == '\n' && prefix.ends_with('\r') {
            pos -= 1;
            break;
        }
        let preceded_by_zwj = prefix.ends_with('\u{200D}');
        let second_of_flag_pair = is_regional_indicator(ch) && !preceding_ri_count(s, pos).is_multiple_of(2);
        if !is_cluster_extender(ch) && !preceded_by_zwj && !second_of_flag_pair {
            break;
        }
        let Some((prev_idx, _)) = prefix.char_indices().next_back() else {
            break;
        };
        pos = prev_idx;
        if second_of_flag_pair {
            break;
        }
    }
    pos
}

/// Step backward by one grapheme cluster from `byte` in `s` without splitting combining marks,
/// emoji skin-tone modifiers, Regional Indicator flag pairs, or `\r\n` pairs.
#[must_use]
pub fn prev_cluster(s: &str, byte: usize) -> usize {
    let mut pos = floor_cluster(s, byte);
    if pos == 0 {
        return 0;
    }
    // Step back over one character, and if it is an extender, continue back to its base char.
    while pos > 0 {
        let Some((prev_idx, ch)) = s.get(..pos).and_then(|prefix| prefix.char_indices().next_back()) else {
            return 0;
        };
        pos = prev_idx;
        // Handle CRLF as a single cluster.
        if ch == '\n' && pos > 0 && s.get(..pos).is_some_and(|prefix| prefix.ends_with('\r')) {
            return pos - 1;
        }
        if is_regional_indicator(ch) {
            if !preceding_ri_count(s, pos).is_multiple_of(2)
                && let Some((pair_start, _)) = s.get(..pos).and_then(|prefix| prefix.char_indices().next_back())
            {
                return pair_start;
            }
            return pos;
        }
        if !is_cluster_extender(ch) {
            // If preceded by ZWJ, keep walking back across the joined cluster.
            if pos > 0 && s.get(..pos).is_some_and(|prefix| prefix.ends_with('\u{200D}')) {
                continue;
            }
            break;
        }
    }
    pos
}

/// Step forward by one grapheme cluster from `byte` in `s` without splitting combining marks,
/// emoji skin-tone modifiers, Regional Indicator flag pairs, or `\r\n` pairs.
#[must_use]
pub fn next_cluster(s: &str, byte: usize) -> usize {
    let start = floor_char(s, byte);
    let Some(rest) = s.get(start..) else {
        return s.len();
    };
    let mut chars = rest.char_indices();
    let Some((_, first)) = chars.next() else {
        return s.len();
    };
    let mut end = start + first.len_utf8();
    if first == '\r' && s.get(end..).is_some_and(|tail| tail.starts_with('\n')) {
        return end + 1;
    }
    let mut pair_ri = is_regional_indicator(first) && preceding_ri_count(s, start).is_multiple_of(2);
    let mut after_zwj = first == '\u{200D}';
    for (rel_idx, ch) in chars {
        if pair_ri && is_regional_indicator(ch) {
            end = start + rel_idx + ch.len_utf8();
            pair_ri = false;
            continue;
        }
        pair_ri = false;
        if after_zwj {
            end = start + rel_idx + ch.len_utf8();
            after_zwj = ch == '\u{200D}';
            continue;
        }
        if is_cluster_extender(ch) {
            end = start + rel_idx + ch.len_utf8();
            after_zwj = ch == '\u{200D}';
        } else {
            break;
        }
    }
    end
}

impl ClusterCursor {
    /// Construct a [`ClusterCursor`] clamped to a valid cluster boundary in `text`.
    #[must_use]
    pub fn new(text: &str, byte_offset: usize, affinity: TextAffinity) -> Self {
        Self { byte_offset: floor_cluster(text, byte_offset), affinity }
    }

    /// Construct a downstream [`ClusterCursor`] at `byte_offset`.
    #[must_use]
    pub const fn downstream(byte_offset: usize) -> Self {
        Self { byte_offset, affinity: TextAffinity::Downstream }
    }

    /// Move one grapheme cluster left (logical backward), setting [`TextAffinity::Downstream`].
    #[must_use]
    pub fn move_left(self, text: &str) -> Self {
        Self { byte_offset: prev_cluster(text, self.byte_offset), affinity: TextAffinity::Downstream }
    }

    /// Move one grapheme cluster right (logical forward), setting [`TextAffinity::Upstream`] when
    /// advancing onto a line break or end of text, otherwise [`TextAffinity::Downstream`].
    #[must_use]
    pub fn move_right(self, text: &str) -> Self {
        let next = next_cluster(text, self.byte_offset);
        let at_line_end = next >= text.len() || text.get(next..).is_some_and(|tail| tail.starts_with('\n'));
        let affinity = if at_line_end { TextAffinity::Upstream } else { TextAffinity::Downstream };
        Self { byte_offset: next, affinity }
    }

    /// Move one word backward, snapped to a cluster boundary.
    #[must_use]
    pub fn move_word_left(self, text: &str) -> Self {
        let target = floor_cluster(text, prev_word(text, self.byte_offset));
        Self { byte_offset: target, affinity: TextAffinity::Downstream }
    }

    /// Move one word forward, snapped to a cluster boundary (advancing past any enclosing
    /// cluster rather than snapping backward into a stall; `CB-1792`).
    #[must_use]
    pub fn move_word_right(self, text: &str) -> Self {
        let raw = next_word(text, self.byte_offset);
        let floored = floor_cluster(text, raw);
        let target = if floored < raw { next_cluster(text, floored) } else { floored };
        Self { byte_offset: target, affinity: TextAffinity::Upstream }
    }

    /// Move to the start of the current line with [`TextAffinity::Downstream`].
    #[must_use]
    pub fn move_line_start(self, text: &str) -> Self {
        Self { byte_offset: line_start(text, self.byte_offset), affinity: TextAffinity::Downstream }
    }

    /// Move to the end of the current line (before `'\n'`) with [`TextAffinity::Upstream`].
    #[must_use]
    pub fn move_line_end(self, text: &str) -> Self {
        Self { byte_offset: line_end(text, self.byte_offset), affinity: TextAffinity::Upstream }
    }
}
