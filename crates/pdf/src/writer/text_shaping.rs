//! OpenType (`GSUB`/`GPOS`) shaping and PDF `TJ` kerning/positioning emission for selectable
//! embedded TrueType text runs powered by `harfrust`.

use std::fmt::Write as FmtWrite;

use harfrust::{Buffer, ClusterLevel, Direction, Feature, ShapeOptions, ShaperFont, Tag};

use super::fonts::{EmbeddedFaceUsage, EmbeddedTrueTypeFace};
use super::stream_fmt::f3;
use super::{PdfError, checked_pdf_scalar};

/// Minimum `TJ` horizontal adjustment magnitude (in thousandths of an em) worth emitting.
/// Values below `0.5` (< 0.005 pt at 10 pt) are absorbed into cursor tracking without emitting
/// noisy sub-pixel adjustments, keeping unkerned runs on compact `Tj`.
const TJ_ADJ_THRESHOLD_1000: f64 = 0.5;

/// Minimum vertical glyph offset (in ems) that triggers a `Ts` text-rise shift in PDF.
const Y_OFFSET_THRESHOLD_EM: f64 = 1e-4;

/// A single OpenType-shaped glyph ready for PDF Type0 `/Identity-H` emission.
#[derive(Debug, Clone)]
pub(super) struct ShapedPdfGlyph {
    pub(super) gid: u16,
    /// Nominal `/W` advance width of `gid` in 1000-unit PDF glyph space (from `hmtx`).
    pub(super) width_1000: f64,
    /// Horizontal `TJ` adjustment (in 1000-unit text space, subtracted from cursor) emitted
    /// immediately before this glyph (`0.0` when no adjustment is needed).
    pub(super) x_adj_before_1000: f64,
    /// Vertical `GPOS` offset in ems (y-up) applied via `Ts` (`0.0` for baseline glyphs).
    pub(super) y_offset_em: f64,
    /// Unicode text mapped to this glyph's CID in `/ToUnicode` (empty for secondary glyphs of a
    /// decomposed cluster whose first glyph carries the full cluster text).
    pub(super) unicode: String,
}

/// Result of OpenType shaping a contiguous selectable text run against an embedded TrueType face.
#[derive(Debug, Clone)]
pub(super) struct ShapedPdfRun {
    pub(super) glyphs: Vec<ShapedPdfGlyph>,
    /// Optional trailing `TJ` adjustment (in 1000-unit text space) after the last glyph so the PDF
    /// text cursor lands on the exact shaped advance width before any subsequent span.
    pub(super) trailing_adj_1000: f64,
    /// Total shaped horizontal advance width of this run in points.
    pub(super) width_pt: f64,
}

/// Shape a contiguous LTR UTF-8 `run_text` using `harfrust` against `face`, computing nominal
/// `/W` glyph widths, `TJ` kerning/positioning adjustments, and `/ToUnicode` cluster strings.
///
/// Returns `None` if `face` cannot be shaped by `harfrust` if the shaping budget runs
/// out (the buffer then holds truncated text), or if shaping produces `.notdef` (GID 0) or an out-of-range GID, allowing the caller to fall back cleanly.
pub(super) fn shape_embedded_pdf_run(face: &EmbeddedTrueTypeFace<'_>, run_text: &str, size_pt: f64, tabular_nums: bool) -> Option<ShapedPdfRun> {
    if run_text.is_empty() {
        return Some(ShapedPdfRun { glyphs: Vec::new(), trailing_adj_1000: 0.0, width_pt: 0.0 });
    }
    let harf_font = face.harf_font()?;
    let upem = f64::from(harf_font.units_per_em().max(1));

    let mut buf = Buffer::new();
    buf.set_cluster_level(ClusterLevel::MonotoneCharacters);
    buf.push_str(run_text);
    buf.set_direction(Direction::LeftToRight);
    buf.guess_segment_properties();
    buf.set_direction(Direction::LeftToRight);

    let kern_feat = Feature::new(Tag::new(b"kern"), 1, ..);
    let tnum_feat = Feature::new(Tag::new(b"tnum"), 1, ..);
    let features: &[Feature] = if tabular_nums { &[kern_feat, tnum_feat] } else { &[kern_feat] };

    let shaper = ShaperFont::new(harf_font);
    if harfrust::shape(&shaper, &mut buf, ShapeOptions::new().features(features)).is_err() || !buf.allocation_successful() {
        return None;
    }

    let infos = buf.glyph_infos();
    let positions = buf.glyph_positions();
    if infos.is_empty() || infos.len() != positions.len() {
        return None;
    }

    // Validate all GIDs up front so we never emit partial .notdef runs.
    let mut raw_glyphs: Vec<(u16, usize, f64, f64, f64)> = Vec::with_capacity(infos.len());
    for (info, pos) in infos.iter().zip(positions.iter()) {
        let gid = u16::try_from(info.glyph_id).ok()?;
        if gid == 0 {
            return None;
        }
        let cluster = usize::try_from(info.cluster).ok()?;
        if cluster > run_text.len() || !run_text.is_char_boundary(cluster) {
            return None;
        }
        let x_adv_em = f64::from(pos.x_advance) / upem;
        let x_off_em = f64::from(pos.x_offset) / upem;
        let y_off_em = f64::from(pos.y_offset) / upem;
        raw_glyphs.push((gid, cluster, x_adv_em, x_off_em, y_off_em));
    }

    // Map each harfrust cluster group to exact Unicode substrings for `/ToUnicode`.
    let unicode_per_glyph = assign_cluster_unicode(run_text, &raw_glyphs);

    let mut glyphs = Vec::with_capacity(raw_glyphs.len());
    let mut pen_em = 0.0_f64;
    let mut pdf_cursor_1000 = 0.0_f64;

    for (idx, &(gid, _, x_adv_em, x_off_em, y_off_em)) in raw_glyphs.iter().enumerate() {
        let target_x_1000 = (pen_em + x_off_em) * 1000.0;
        let needed_adj = pdf_cursor_1000 - target_x_1000;
        let x_adj_before_1000 = if needed_adj.abs() >= TJ_ADJ_THRESHOLD_1000 {
            let rounded = round_tj_adj(needed_adj);
            pdf_cursor_1000 -= rounded;
            rounded
        } else {
            0.0
        };

        let width_1000 = face.width_1000_for_gid(gid).unwrap_or_else(|| quantize_fallback_width(x_adv_em));
        pdf_cursor_1000 += width_1000;
        pen_em += x_adv_em;

        let unicode = unicode_per_glyph.get(idx).cloned().unwrap_or_default();
        glyphs.push(ShapedPdfGlyph {
            gid,
            width_1000,
            x_adj_before_1000,
            y_offset_em: if y_off_em.abs() > Y_OFFSET_THRESHOLD_EM { y_off_em } else { 0.0 },
            unicode,
        });
    }

    let total_target_1000 = pen_em * 1000.0;
    let trailing_needed = pdf_cursor_1000 - total_target_1000;
    let trailing_adj_1000 = if trailing_needed.abs() >= TJ_ADJ_THRESHOLD_1000 { round_tj_adj(trailing_needed) } else { 0.0 };

    // Use the exact effective PDF cursor advance so layout anchors match viewer painting.
    let effective_cursor_1000 = pdf_cursor_1000 - trailing_adj_1000;
    let width_pt = (effective_cursor_1000 / 1000.0) * size_pt;

    Some(ShapedPdfRun { glyphs, trailing_adj_1000, width_pt })
}

/// Assign exact Unicode strings to each shaped glyph from monotone harfrust cluster byte offsets.
///
/// - 1-glyph clusters (single characters and ligatures such as `"fi"` -> 1 glyph) receive the full
///   cluster slice (`"fi"` -> `/ToUnicode <00660069>`).
/// - Multi-glyph clusters with matching char count (such as `"x\u{0304}"` -> `[gid_x, gid_macron]`)
///   assign one scalar per glyph so every CID has a valid non-empty `/ToUnicode` entry and
///   concatenation round-trips `"x\u{0304}"`.
/// - Other multi-glyph clusters (e.g. GSUB 1-to-N decomposition) assign the full cluster slice to
///   the first glyph and empty strings to secondary glyphs.
fn assign_cluster_unicode(run_text: &str, raw_glyphs: &[(u16, usize, f64, f64, f64)]) -> Vec<String> {
    let mut out = vec![String::new(); raw_glyphs.len()];
    let mut i = 0_usize;
    while let Some(&(_, cluster_start, _, _, _)) = raw_glyphs.get(i) {
        let mut group_end = i + 1;
        while raw_glyphs.get(group_end).is_some_and(|g| g.1 == cluster_start) {
            group_end += 1;
        }
        let cluster_end = raw_glyphs.get(group_end).map_or(run_text.len(), |g| g.1).max(cluster_start).min(run_text.len());
        let slice = run_text.get(cluster_start..cluster_end).unwrap_or("");
        let glyph_count = group_end - i;
        if glyph_count == 1 {
            if let Some(slot) = out.get_mut(i) {
                *slot = slice.to_owned();
            }
        } else {
            let char_count = slice.chars().count();
            if char_count == glyph_count {
                for (offset, ch) in slice.chars().enumerate() {
                    if let Some(slot) = out.get_mut(i + offset) {
                        slot.push(ch);
                    }
                }
            } else if let Some(slot) = out.get_mut(i) {
                *slot = slice.to_owned();
            }
        }
        i = group_end;
    }
    out
}

fn round_tj_adj(adj: f64) -> f64 {
    if !adj.is_finite() {
        return 0.0;
    }
    let rounded = (adj * 100.0).round() / 100.0;
    if rounded.abs() < 1e-6 { 0.0 } else { rounded }
}

fn quantize_fallback_width(adv_em: f64) -> f64 {
    use curvebook_math::SafeClamp;
    ((adv_em * 1000.0).clamp_or_lo(0.0, 65_535.0) * 1000.0).round() / 1000.0
}

fn format_tj_adj(out: &mut String, adj: f64) {
    let hundredths = (adj * 100.0).round();
    if !hundredths.is_finite() || hundredths == 0.0 {
        out.push('0');
        return;
    }
    let negative = hundredths < 0.0;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let mag = hundredths.abs() as u64;
    if negative {
        out.push('-');
    }
    let int_part = mag / 100;
    let frac_part = mag % 100;
    if frac_part == 0 {
        let _ = write!(out, "{int_part}");
    } else if frac_part.is_multiple_of(10) {
        let _ = write!(out, "{int_part}.{}", frac_part / 10);
    } else {
        let _ = write!(out, "{int_part}.{frac_part:02}");
    }
}

/// Emit a shaped Type0 `/Identity-H` glyph run into `buf` as `<hex> Tj` (when all adjustments and
/// vertical offsets are zero) or `[<hex> adj <hex> ...] TJ` (with `Ts` transitions when vertical
/// `GPOS` offsets are present).
pub(super) fn emit_shaped_identity_run(
    buf: &mut String,
    glyphs: &[ShapedPdfGlyph],
    trailing_adj_1000: f64,
    base_rise_pt: f64,
    size_pt: f64,
    usage: &mut EmbeddedFaceUsage,
) -> Result<(), PdfError> {
    if glyphs.is_empty() {
        return Ok(());
    }

    let has_any_adj = trailing_adj_1000 != 0.0 || glyphs.iter().any(|g| g.x_adj_before_1000 != 0.0);
    let has_any_y_offset = glyphs.iter().any(|g| g.y_offset_em != 0.0);

    if !has_any_adj && !has_any_y_offset {
        buf.push('<');
        for g in glyphs {
            let cid = usage.allocate(g.gid, g.width_1000, &g.unicode)?;
            let _ = write!(buf, "{cid:04X}");
        }
        buf.push_str("> Tj\n");
        return Ok(());
    }

    if !has_any_y_offset {
        emit_tj_array_slice(buf, glyphs, trailing_adj_1000, usage)?;
        return Ok(());
    }

    // Split into contiguous vertical-offset runs, emitting `Ts` transitions between them.
    let mut active_y_off = 0.0_f64;
    let mut start = 0_usize;
    while let Some(first) = glyphs.get(start) {
        let run_y = first.y_offset_em;
        let mut end = start + 1;
        while glyphs.get(end).is_some_and(|g| (g.y_offset_em - run_y).abs() <= Y_OFFSET_THRESHOLD_EM) {
            end += 1;
        }
        if (run_y - active_y_off).abs() > Y_OFFSET_THRESHOLD_EM {
            let rise = checked_pdf_scalar(base_rise_pt + run_y * size_pt, "shaped glyph text rise")?;
            let _ = writeln!(buf, "{} Ts", f3(rise));
            active_y_off = run_y;
        }
        let is_last = end == glyphs.len();
        let slice = glyphs.get(start..end).unwrap_or(&[]);
        let trail = if is_last { trailing_adj_1000 } else { 0.0 };
        emit_tj_array_slice(buf, slice, trail, usage)?;
        start = end;
    }
    if active_y_off.abs() > Y_OFFSET_THRESHOLD_EM {
        let rise = checked_pdf_scalar(base_rise_pt, "restored text rise")?;
        let _ = writeln!(buf, "{} Ts", f3(rise));
    }
    Ok(())
}

fn emit_tj_array_slice(buf: &mut String, glyphs: &[ShapedPdfGlyph], trailing_adj_1000: f64, usage: &mut EmbeddedFaceUsage) -> Result<(), PdfError> {
    let has_adj = trailing_adj_1000 != 0.0 || glyphs.iter().any(|g| g.x_adj_before_1000 != 0.0);
    if !has_adj {
        buf.push('<');
        for g in glyphs {
            let cid = usage.allocate(g.gid, g.width_1000, &g.unicode)?;
            let _ = write!(buf, "{cid:04X}");
        }
        buf.push_str("> Tj\n");
        return Ok(());
    }

    buf.push('[');
    let mut in_hex = false;
    let mut has_item = false;
    for g in glyphs {
        let cid = usage.allocate(g.gid, g.width_1000, &g.unicode)?;
        if g.x_adj_before_1000 != 0.0 {
            if in_hex {
                buf.push('>');
                in_hex = false;
            }
            if has_item {
                buf.push(' ');
            }
            format_tj_adj(buf, g.x_adj_before_1000);
            buf.push(' ');
            has_item = true;
        }
        if !in_hex {
            buf.push('<');
            in_hex = true;
            has_item = true;
        }
        let _ = write!(buf, "{cid:04X}");
    }
    if in_hex {
        buf.push('>');
    }
    if trailing_adj_1000 != 0.0 {
        if has_item {
            buf.push(' ');
        }
        format_tj_adj(buf, trailing_adj_1000);
    }
    buf.push_str("] TJ\n");
    Ok(())
}
