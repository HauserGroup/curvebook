//! Rich-text editing, UTF-8 boundary clamping, navigation, and lossless markup round-trip tests.

use curvebook_palette::Rgba8;
use curvebook_text::edit::{
    StyleToggle, ceil_char, floor_char, line_col, line_end, line_start, next_char, next_line_offset, next_word, normalize, paragraph_at, prev_char,
    prev_line_offset, prev_word, range_has_style, replace_range, rich_len, serialize_markup, slice_spans, toggle_range_style, word_at,
};
use curvebook_text::{RichSpan, RichText, SpanScript, SpanSlope, SpanWeight, parse_markup};
use proptest::prelude::*;

fn rich_span_strategy() -> impl Strategy<Value = RichSpan> {
    (
        prop_oneof!["[a-zA-Z0-9 .,()+-]{0,16}", "[αβγδεμΩ±≤≥×÷]{1,8}", "[日本語テスト中文한국어]{1,6}", "[<>&*^_\\\\$%#]{1,8}",],
        prop_oneof![Just(SpanScript::Baseline), Just(SpanScript::Superscript), Just(SpanScript::Subscript)],
        prop_oneof![Just(SpanWeight::Regular), Just(SpanWeight::Bold)],
        prop_oneof![Just(SpanSlope::Upright), Just(SpanSlope::Italic)],
        any::<bool>(),
        prop_oneof![Just(None), Just(Some(Rgba8::rgb(200, 30, 40))), Just(Some(Rgba8::rgba(10, 80, 160, 128)))],
    )
        .prop_map(|(text, script, weight, slope, underline, color)| {
            let scale = match script {
                SpanScript::Baseline => 1.0,
                SpanScript::Superscript | SpanScript::Subscript => 0.7,
            };
            RichSpan { text, script, weight, slope, underline, color, font_family: None, scale }
        })
}

fn rich_text_strategy() -> impl Strategy<Value = RichText> {
    prop::collection::vec(rich_span_strategy(), 0..6).prop_map(|spans| {
        let mut rich = RichText::new(spans);
        normalize(&mut rich);
        rich
    })
}

proptest! {
    #[test]
    fn floor_and_ceil_char_always_land_on_valid_boundaries(
        s in "[a-zA-Z0-9 αβγμΩ 日本語 🧬]{0,32}",
        idx in 0usize..128,
    ) {
        let f = floor_char(&s, idx);
        let c = ceil_char(&s, idx);
        prop_assert!(f <= s.len());
        prop_assert!(c <= s.len());
        prop_assert!(s.is_char_boundary(f));
        prop_assert!(s.is_char_boundary(c));
        prop_assert!(f <= c);
        if idx <= s.len() {
            prop_assert!(f <= idx);
            prop_assert!(c >= idx);
        }
    }

    #[test]
    fn serialize_markup_losslessly_roundtrips_with_parse_markup(rich in rich_text_strategy()) {
        let markup = serialize_markup(&rich);
        let mut reparsed = parse_markup(&markup);
        normalize(&mut reparsed);
        prop_assert_eq!(rich, reparsed, "markup: {}", markup);
    }

    #[test]
    fn replace_range_never_panics_and_preserves_length(
        mut rich in rich_text_strategy(),
        start in 0usize..96,
        end in 0usize..96,
        insert in "[a-zαβ日本<>_*]{0,12}",
    ) {
        let plain_before = rich.plain_text();
        let a = floor_char(&plain_before, start).min(floor_char(&plain_before, end));
        let b = floor_char(&plain_before, start).max(floor_char(&plain_before, end));
        let caret = replace_range(&mut rich, start, end, &insert);
        let plain_after = rich.plain_text();
        prop_assert_eq!(caret, a + insert.len());
        prop_assert!(plain_after.is_char_boundary(caret));
        prop_assert_eq!(plain_after.len(), plain_before.len() - (b - a) + insert.len());
        prop_assert_eq!(rich_len(&rich), plain_after.len());
    }

    #[test]
    fn double_toggle_bold_or_italic_restores_uniform_range(
        base in "[a-zA-Z0-9 αβγ 日本語]{1,24}",
        raw_a in 0usize..48,
        raw_b in 0usize..48,
    ) {
        let mut rich = RichText::plain(&base);
        let a = floor_char(&base, raw_a);
        let b = floor_char(&base, raw_b);
        let (lo, hi) = (a.min(b), a.max(b));
        if lo < hi {
            prop_assert!(toggle_range_style(&mut rich, lo, hi, StyleToggle::Bold));
            prop_assert!(range_has_style(&rich, lo, hi, StyleToggle::Bold));
            prop_assert!(!toggle_range_style(&mut rich, lo, hi, StyleToggle::Bold));
            prop_assert_eq!(rich, RichText::plain(&base));
        }
    }
}

#[test]
fn navigation_handles_greek_cjk_and_multiline() {
    let text = "Dose (μM)\n日本語 alpha_1 + β\nLine 3";
    assert_eq!(prev_char(text, 0), 0);
    let mu_start = text.find('μ').unwrap();
    let mu_end = next_char(text, mu_start);
    assert_eq!(text.get(mu_start..mu_end), Some("μ"));
    assert_eq!(prev_char(text, mu_end), mu_start);

    // Word selection on "Dose" and "alpha_1"
    let w0 = word_at(text, 2);
    assert_eq!(text.get(w0), Some("Dose"));
    let alpha_pos = text.find("alpha_1").unwrap() + 3;
    let w1 = word_at(text, alpha_pos);
    assert_eq!(text.get(w1), Some("alpha_1"));

    // Word jumping forward & backward
    let after_dose = next_word(text, 0);
    assert_eq!(text.get(..after_dose), Some("Dose"));
    assert_eq!(prev_word(text, after_dose), 0);

    // Line & paragraph navigation
    let line2_start = text.find("日本語").unwrap();
    assert_eq!(line_start(text, alpha_pos), line2_start);
    assert_eq!(text.get(paragraph_at(text, alpha_pos)), Some("日本語 alpha_1 + β"));
    assert_eq!(line_end(text, 0), "Dose (μM)".len());

    // Vertical line navigation preserves column
    let col = line_col(text, line2_start + "日本語".len());
    assert_eq!(col, 3);
    let up = prev_line_offset(text, line2_start + "日本語".len(), col);
    assert_eq!(line_col(text, up), 3);
    let down = next_line_offset(text, up, col);
    assert_eq!(down, line2_start + "日本語".len());
}

#[test]
fn slice_spans_extracts_styled_subrange_with_multibyte_clamping() {
    let rich = parse_markup("<b>αβγ</b> <i>IC<sub>50</sub></i>");
    let sliced = slice_spans(&rich, 1, 8);
    assert!(!sliced.plain_text().is_empty());
    assert_eq!(sliced.spans.first().map(|s| s.weight), Some(SpanWeight::Bold));
}

proptest! {
    #[test]
    fn styled_text_buffer_roundtrips_rich_text_and_markup(
        a in "[a-zA-Z0-9 μ±αβ]{1,16}",
        b in "[a-zA-Z0-9 μ±αβ]{1,16}",
        c in "[a-zA-Z0-9 μ±αβ]{1,16}",
    ) {
        let rich = RichText::new(vec![
            RichSpan { weight: SpanWeight::Bold, ..RichSpan::plain(a) },
            RichSpan { script: SpanScript::Subscript, scale: 0.7, ..RichSpan::plain(b) },
            RichSpan { slope: SpanSlope::Italic, underline: true, ..RichSpan::plain(c) },
        ]);
        let buf = curvebook_text::StyledTextBuffer::from(&rich);
        prop_assert_eq!(buf.text(), rich.plain_text());
        prop_assert_eq!(buf.to_rich_text().plain_text(), rich.plain_text());
        let markup = buf.to_markup();
        let reparsed = curvebook_text::StyledTextBuffer::from_markup(&markup);
        prop_assert_eq!(reparsed.to_rich_text(), buf.to_rich_text());
    }
}

#[test]
fn styled_text_buffer_interns_styles_and_supports_edits() {
    let mut buf = curvebook_text::StyledTextBuffer::from_markup("<b>Alpha</b> plain <b>Beta</b>");
    assert_eq!(buf.styles().len(), 2, "identical bold runs must share one interned style");
    assert_eq!(buf.runs().len(), 3);

    // Toggle bold on "plain" -> entire buffer coalesces to 1 run & 1 interned style.
    let active = buf.toggle_range_style(6..11, StyleToggle::Bold);
    assert!(active);
    let _ = buf.toggle_range_style(5..12, StyleToggle::Bold);
    let _ = buf.toggle_range_style(0..buf.len(), StyleToggle::Bold);
    let _ = buf.toggle_range_style(0..buf.len(), StyleToggle::Bold);
    assert_eq!(buf.runs().len(), 1);
    assert_eq!(buf.styles().len(), 1);

    let caret = buf.replace_range(5..5, " +");
    assert_eq!(caret, 7);
    assert!(buf.text().starts_with("Alpha +"));
}

#[test]
fn cluster_cursor_never_splits_combining_marks_and_tracks_affinity() {
    let s = "x\u{0304} y\u{0302}\nα\u{0302} שלום";
    let mut cur = curvebook_text::ClusterCursor::downstream(0);

    // Move right across "x\u{0304}" in one step (1 byte 'x' + 2 bytes U+0304 = 3 bytes).
    cur = cur.move_right(s);
    assert_eq!(cur.byte_offset, "x\u{0304}".len());
    assert_eq!(cur.affinity, curvebook_text::TextAffinity::Downstream);

    // Move left returns directly to 0 without landing inside U+0304.
    cur = cur.move_left(s);
    assert_eq!(cur.byte_offset, 0);

    // Snapping from mid-cluster (after 'x', before U+0304) snaps back to 0.
    assert_eq!(curvebook_text::floor_cluster(s, 1), 0);

    // Move to end of first line sets Upstream affinity.
    cur = cur.move_line_end(s);
    assert_eq!(cur.byte_offset, "x\u{0304} y\u{0302}".len());
    assert_eq!(cur.affinity, curvebook_text::TextAffinity::Upstream);

    // Move to start of first line sets Downstream affinity.
    cur = cur.move_line_start(s);
    assert_eq!(cur.byte_offset, 0);
    assert_eq!(cur.affinity, curvebook_text::TextAffinity::Downstream);

    // Walk across entire string including Greek combining mark + Hebrew RTL without panic.
    let mut offsets = vec![0usize];
    while cur.byte_offset < s.len() {
        let next = cur.move_right(s);
        assert!(next.byte_offset > cur.byte_offset);
        assert!(s.is_char_boundary(next.byte_offset));
        offsets.push(next.byte_offset);
        cur = next;
    }
    while cur.byte_offset > 0 {
        let prev = cur.move_left(s);
        assert!(prev.byte_offset < cur.byte_offset);
        assert!(s.is_char_boundary(prev.byte_offset));
        cur = prev;
    }
    assert_eq!(cur.byte_offset, 0);
}

#[test]
fn inline_box_expands_line_metrics_and_places_multiline_boxes() {
    let typo = curvebook_text::ExportTypography::from_export_faces(&[]).without_fallbacks();
    let rich = RichText::plain("Fit: \nLine 2 ");
    let boxes = [
        curvebook_text::InlineBox { id: 1, byte_index: 5, width_pt: 24.0, height_pt: 18.0, baseline_offset_pt: -4.0 },
        curvebook_text::InlineBox { id: 2, byte_index: rich.plain_text().len(), width_pt: 12.0, height_pt: 10.0, baseline_offset_pt: 1.0 },
    ];
    let layout = curvebook_text::measure_rich_text_with_inline_boxes(&rich, 10.0, &boxes, &typo);
    assert_eq!(layout.placements.len(), 2);
    // Box 1 has ascent = 18 + (-4) = 14 pt, descent = 4 pt -> expands line ascent & descent.
    assert!(layout.ascent_pt >= 14.0 - 1e-9);
    assert!(layout.line_height_pt >= 18.0 - 1e-9);
    assert_eq!(layout.placements[0].id, 1);
    assert!(layout.placements[0].x_pt > 0.0);
    assert!((layout.placements[0].y_pt - (-14.0)).abs() < 1e-9, "box 1 top_y must sit 14pt above baseline");
    assert_eq!(layout.placements[1].id, 2);
    assert!(layout.placements[1].y_pt > 0.0, "box 2 on line 2 must sit below line 1 baseline");
}

#[test]
fn floor_cluster_never_splits_crlf_or_zwj_clusters() {
    use curvebook_text::{ClusterCursor, TextAffinity, floor_cluster};

    assert_eq!(floor_cluster("\r\n", 1), 0, "CRLFs must not split at '\\n'");
    assert_eq!(floor_cluster("a\r\nb", 2), 1, "inner CRLF must snap to '\\r'");
    assert_eq!(floor_cluster("a\u{200D}b", 4), 0, "ZWJ-joined base 'b' must snap to 'a'");
    assert_eq!(floor_cluster("a\u{200D}b\u{0301}", 5), 0, "combining mark after ZWJ-joined base must snap to 'a'");
    assert_eq!(floor_cluster("a\u{200D}b", 5), 5, "end-of-string remains at end");
    assert_eq!(ClusterCursor::new("\r\n", 1, TextAffinity::Downstream).byte_offset, 0);
    assert_eq!(ClusterCursor::new("a\u{200D}b", 4, TextAffinity::Downstream).byte_offset, 0);
}
