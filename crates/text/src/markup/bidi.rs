//! Bidirectional (BiDi) and RTL text shaping (UAX #9 subset + bracket mirroring).

use serde::{Deserialize, Serialize};

/// Base or resolved run text direction for bidirectional scientific text layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TextDirection {
    #[default]
    Ltr,
    Rtl,
}

/// A contiguous visually ordered run produced by [`shape_bidi_runs`].
///
/// `start_byte..end_byte` records the corresponding logical UTF-8 byte slice in the original
/// input string, while `text` contains the visually ordered (and for [`TextDirection::Rtl`],
/// bracket-mirrored) UTF-8 characters ready for left-to-right glyph emission.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BidiRun {
    pub text: String,
    pub direction: TextDirection,
    pub start_byte: usize,
    pub end_byte: usize,
}

/// Return `true` when BCP-47 locale `code` denotes a right-to-left language
/// (`"ar"`, `"he"`, `"iw"`, `"fa"`, `"ur"`), including region or script subtags such as `"ar-SA"`.
#[must_use]
pub fn is_rtl_locale(code: &str) -> bool {
    let mut parts = code.trim().split(['-', '_']);
    let Some(lang) = parts.next() else {
        return false;
    };
    let is_rtl_lang = lang.eq_ignore_ascii_case("ar")
        || lang.eq_ignore_ascii_case("he")
        || lang.eq_ignore_ascii_case("iw")
        || lang.eq_ignore_ascii_case("fa")
        || lang.eq_ignore_ascii_case("ur");
    if !is_rtl_lang {
        return false;
    }
    !parts.any(|sub| sub.eq_ignore_ascii_case("latn"))
}

/// Return `true` if `text` contains any strong right-to-left script character
/// (`BidiClass::R` or `BidiClass::AL`, covering Hebrew, Arabic, Syriac, Thaana, NKo, etc.).
#[must_use]
pub fn contains_rtl_script(text: &str) -> bool {
    text.chars().any(|ch| matches!(unicode_bidi::bidi_class(ch), unicode_bidi::BidiClass::R | unicode_bidi::BidiClass::AL))
}

/// Shape `text` into visually ordered (left-to-right) [`BidiRun`] segments under `base_dir`.
///
/// Handles mixed Arabic/Hebrew text with embedded ASCII/numbers/math identifiers (`IC50`, `12.4`,
/// `α + β`), multi-line paragraph breaks, combining marks, and Unicode bracket mirroring
/// (`()`, `[]`, `{}`, `<>`, etc.) inside RTL runs.
#[must_use]
pub fn shape_bidi_runs(text: &str, base_dir: TextDirection) -> Vec<BidiRun> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut runs = Vec::new();
    let mut line_start = 0usize;

    while let Some(rest) = text.get(line_start..) {
        if rest.is_empty() {
            break;
        }
        let (line_rel_end, sep_rel_end) = find_paragraph_break(rest);
        let line_end = line_start + line_rel_end;
        let sep_end = line_start + sep_rel_end;

        if line_end > line_start
            && let Some(line_slice) = text.get(line_start..line_end)
        {
            shape_bidi_line(line_slice, line_start, base_dir, &mut runs);
        }
        if sep_end > line_end
            && let Some(sep_slice) = text.get(line_end..sep_end)
        {
            push_merged_run(
                &mut runs,
                BidiRun { text: sep_slice.to_owned(), direction: TextDirection::Ltr, start_byte: line_end, end_byte: sep_end },
            );
        }
        line_start = sep_end;
    }

    runs
}

/// Return `text` reordered into visual left-to-right display order under `base_dir`.
#[must_use]
pub fn reorder_visual_bidi(text: &str, base_dir: TextDirection) -> String {
    let runs = shape_bidi_runs(text, base_dir);
    let mut out = String::with_capacity(text.len());
    for run in runs {
        out.push_str(&run.text);
    }
    out
}

fn find_paragraph_break(rest: &str) -> (usize, usize) {
    for (idx, ch) in rest.char_indices() {
        if ch == '\r' {
            let next_len = if rest.get(idx + 1..).is_some_and(|s| s.starts_with('\n')) { 2 } else { 1 };
            return (idx, idx + next_len);
        }
        if matches!(ch, '\n' | '\u{0085}' | '\u{2029}') {
            return (idx, idx + ch.len_utf8());
        }
    }
    (rest.len(), rest.len())
}

fn shape_bidi_line(line: &str, base_offset: usize, base_dir: TextDirection, out: &mut Vec<BidiRun>) {
    // Pure-ASCII LTR fast path skips `BidiInfo::new` and `visual_runs` allocations (`CB-634`).
    if base_dir == TextDirection::Ltr && line.is_ascii() {
        push_merged_run(
            out,
            BidiRun { text: line.to_owned(), direction: TextDirection::Ltr, start_byte: base_offset, end_byte: base_offset + line.len() },
        );
        return;
    }
    let para_level = match base_dir {
        TextDirection::Ltr => unicode_bidi::Level::ltr(),
        TextDirection::Rtl => unicode_bidi::Level::rtl(),
    };
    let bidi_info = unicode_bidi::BidiInfo::new(line, Some(para_level));
    if base_dir == TextDirection::Ltr && !bidi_info.has_rtl() {
        push_merged_run(
            out,
            BidiRun { text: line.to_owned(), direction: TextDirection::Ltr, start_byte: base_offset, end_byte: base_offset + line.len() },
        );
        return;
    }
    for para in &bidi_info.paragraphs {
        let (levels, runs) = bidi_info.visual_runs(para, para.range.clone());
        for run_range in runs {
            let Some(slice) = line.get(run_range.clone()) else {
                continue;
            };
            if slice.is_empty() {
                continue;
            }
            let is_rtl = levels.get(run_range.start).is_some_and(unicode_bidi::Level::is_rtl);
            let (text, direction) = if is_rtl {
                (reverse_rtl_run_with_combining_and_mirroring(slice, &bidi_info.original_classes, run_range.start), TextDirection::Rtl)
            } else {
                (slice.to_owned(), TextDirection::Ltr)
            };
            push_merged_run(out, BidiRun { text, direction, start_byte: base_offset + run_range.start, end_byte: base_offset + run_range.end });
        }
    }
}

fn reverse_clusters_and_mirror(slice: &str, is_nsm: impl Fn(usize, char) -> bool) -> String {
    // Store byte spans per grapheme/combining cluster rather than allocating a `String` per char (`CB-562`).
    let mut clusters: Vec<(usize, usize)> = Vec::new();
    for (rel_idx, ch) in slice.char_indices() {
        let end = rel_idx + ch.len_utf8();
        if is_nsm(rel_idx, ch)
            && let Some(prev) = clusters.last_mut()
        {
            prev.1 = end;
        } else {
            clusters.push((rel_idx, end));
        }
    }
    let mut out = String::with_capacity(slice.len());
    for (start, end) in clusters.into_iter().rev() {
        if let Some(cluster_slice) = slice.get(start..end) {
            for ch in cluster_slice.chars() {
                out.push(mirror_bidi_char(ch));
            }
        }
    }
    out
}

fn reverse_rtl_run_with_combining_and_mirroring(slice: &str, original_classes: &[unicode_bidi::BidiClass], run_start_byte: usize) -> String {
    reverse_clusters_and_mirror(slice, |rel_idx, _| original_classes.get(run_start_byte + rel_idx) == Some(&unicode_bidi::BidiClass::NSM))
}

/// Recover the logical UTF-8 text of a visual RTL sub-slice produced by [`shape_bidi_runs`] (`CB-1313`).
#[must_use]
pub fn logical_rtl_slice(visual_sub: &str) -> String {
    reverse_clusters_and_mirror(visual_sub, |_, ch| unicode_bidi::bidi_class(ch) == unicode_bidi::BidiClass::NSM)
}

fn push_merged_run(runs: &mut Vec<BidiRun>, next: BidiRun) {
    if next.text.is_empty() {
        return;
    }
    if let Some(prev) = runs.last_mut()
        && prev.direction == next.direction
    {
        match prev.direction {
            TextDirection::Ltr if prev.end_byte == next.start_byte => {
                prev.text.push_str(&next.text);
                prev.end_byte = next.end_byte;
                return;
            }
            TextDirection::Rtl if next.end_byte == prev.start_byte => {
                prev.text.push_str(&next.text);
                prev.start_byte = next.start_byte;
                return;
            }
            _ => {}
        }
    }
    runs.push(next);
}

const fn mirror_bidi_char(ch: char) -> char {
    match ch {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '\u{00AB}' => '\u{00BB}',
        '\u{00BB}' => '\u{00AB}',
        '\u{2039}' => '\u{203A}',
        '\u{203A}' => '\u{2039}',
        '\u{2264}' => '\u{2265}',
        '\u{2265}' => '\u{2264}',
        '\u{226A}' => '\u{226B}',
        '\u{226B}' => '\u{226A}',
        '\u{2282}' => '\u{2283}',
        '\u{2283}' => '\u{2282}',
        '\u{2286}' => '\u{2287}',
        '\u{2287}' => '\u{2286}',
        '\u{27E8}' => '\u{27E9}',
        '\u{27E9}' => '\u{27E8}',
        '\u{3008}' => '\u{3009}',
        '\u{3009}' => '\u{3008}',
        '\u{300A}' => '\u{300B}',
        '\u{300B}' => '\u{300A}',
        '\u{300C}' => '\u{300D}',
        '\u{300D}' => '\u{300C}',
        '\u{300E}' => '\u{300F}',
        '\u{300F}' => '\u{300E}',
        '\u{3010}' => '\u{3011}',
        '\u{3011}' => '\u{3010}',
        '\u{FF08}' => '\u{FF09}',
        '\u{FF09}' => '\u{FF08}',
        '\u{FF1C}' => '\u{FF1E}',
        '\u{FF1E}' => '\u{FF1C}',
        '\u{FF3B}' => '\u{FF3D}',
        '\u{FF3D}' => '\u{FF3B}',
        '\u{FF5B}' => '\u{FF5D}',
        '\u{FF5D}' => '\u{FF5B}',
        _ => ch,
    }
}
