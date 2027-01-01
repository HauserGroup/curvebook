//! PDF Form XObject (`/Subtype /Form`) deduplication for repeated small vector markers.
//!
//! Pre-scans each page's path primitives (skipping selectively rasterized layer spans),
//! translates candidate marker geometries to local `(0, 0)` PDF coordinates, promotes
//! repeated shapes into deterministic document-wide Form XObjects, pads each `/BBox` to
//! cover CurveBook's `4 M` miter limit on the widest stroke referencing that form, and
//! accounts compressed/uncompressed Form XObject stream bytes against PDF export budgets.

use std::collections::BTreeMap;
use std::fmt::Write as FmtWrite;

use curvebook_chart::{ChartScene, FillPaint, FillRule, Path2D, PathCmd, PointPt, ScenePrimitive, StrokePaint};

use super::stream_fmt::f3;
use super::{PageEncodeBudgets, PdfError, PdfExportOptions, compress_slice_bounded, norm_zero, write_pdf_stream_obj};

const MIN_FORM_COMMANDS: usize = 3;
const MAX_FORM_COMMANDS: usize = 24;
const MIN_FORM_REPEAT_COUNT: usize = 3;
const MIN_FORM_LOCAL_OPS_BYTES: usize = 32;
const MAX_FORM_CANDIDATE_KEYS: usize = 1024;
const MAX_PDF_FORMS: usize = 512;
const MAX_FORM_STROKE_PT: f64 = 10_000.0;
const MAX_FORM_EXTENT_PT: f64 = 1.0e7;

/// Resolved Form XObject stamp placement in quantized PDF page coordinates.
#[derive(Debug, Clone, Copy)]
pub(super) struct FormStamp {
    pub(super) form_idx: usize,
    pub(super) ox: f64,
    pub(super) oy: f64,
}

#[derive(Debug, Clone, Copy, Default)]
struct LocalBounds {
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl LocalBounds {
    fn expand(&mut self, x: f64, y: f64) {
        if x < self.min_x {
            self.min_x = x;
        }
        if x > self.max_x {
            self.max_x = x;
        }
        if y < self.min_y {
            self.min_y = y;
        }
        if y > self.max_y {
            self.max_y = y;
        }
    }

    fn union(&mut self, other: Self) {
        self.expand(other.min_x, other.min_y);
        self.expand(other.max_x, other.max_y);
    }

    fn within_extent(self) -> bool {
        self.min_x.abs() <= MAX_FORM_EXTENT_PT
            && self.max_x.abs() <= MAX_FORM_EXTENT_PT
            && self.min_y.abs() <= MAX_FORM_EXTENT_PT
            && self.max_y.abs() <= MAX_FORM_EXTENT_PT
    }
}

/// One deduplicated PDF Form XObject entry stored in deterministic insertion order.
pub(super) struct PdfFormEntry {
    local_stream: String,
    encoded_stream: Vec<u8>,
    local_bbox: LocalBounds,
    max_stroke_w: f64,
}

impl PdfFormEntry {
    fn union_bounds(&mut self, bbox: LocalBounds, stroke_w: f64) {
        self.local_bbox.union(bbox);
        if stroke_w > self.max_stroke_w {
            self.max_stroke_w = stroke_w;
        }
    }

    /// Compute the clipped `/BBox [llx lly urx ury]` padded on every side by
    /// `2.0 * max_stroke_w + 0.5` (covering CurveBook's `4 M` miter limit on sharp
    /// `Triangle`/`Star`/`Diamond` corners, or `0.5` pt for fill-only forms).
    pub(super) fn padded_bbox(&self) -> [f64; 4] {
        let pad = 2.0 * self.max_stroke_w + 0.5;
        let b = self.local_bbox;
        [norm_zero(b.min_x - pad), norm_zero(b.min_y - pad), norm_zero(b.max_x + pad), norm_zero(b.max_y + pad)]
    }
}

/// Document-wide deterministic registry of promoted PDF Form XObjects.
#[derive(Default)]
pub(super) struct PdfFormRegistry {
    by_key: BTreeMap<&'static str, BTreeMap<String, usize>>,
    pub(super) entries: Vec<PdfFormEntry>,
    scratch_ops: String,
}

impl PdfFormRegistry {
    /// Total encoded stream byte length across all finalized Form XObjects.
    pub(super) fn encoded_stream_bytes(&self) -> usize {
        self.entries.iter().fold(0_usize, |acc, e| acc.saturating_add(e.encoded_stream.len()))
    }

    /// Match a single path primitive against promoted Form XObjects, updating bounds/stroke
    /// padding on hit and returning the quantized PDF stamp origin.
    pub(super) fn match_path(&mut self, path: &Path2D, fill: Option<FillPaint>, stroke: Option<StrokePaint>, page_h: f64) -> Option<FormStamp> {
        if self.entries.is_empty() {
            return None;
        }
        let cand = format_local_candidate(path, fill, stroke, page_h, &mut self.scratch_ops)?;
        let &form_idx = self.by_key.get(cand.paint_op)?.get(self.scratch_ops.as_str())?;
        if let Some(entry) = self.entries.get_mut(form_idx) {
            entry.union_bounds(cand.local_bbox, cand.stroke_w);
        }
        Some(FormStamp { form_idx, ox: cand.ox, oy: cand.oy })
    }

    /// Pre-scan `scene.primitives` (skipping `resolved_layers` spans) and promote any
    /// repeated local marker geometry meeting the count and size thresholds.
    pub(super) fn scan_page(&mut self, scene: &ChartScene, resolved_layers: &[curvebook_render::ResolvedRasterLayer]) {
        let mut counts: BTreeMap<&'static str, BTreeMap<String, CandidateAccum>> = BTreeMap::new();
        let mut distinct_keys = 0_usize;
        let mut seen_order = 0_usize;
        let mut idx = 0_usize;
        let mut layer_cursor = 0_usize;

        while let Some(prim) = scene.primitives.get(idx) {
            if let Some(layer) = resolved_layers.get(layer_cursor)
                && idx == layer.primitive_start
            {
                layer_cursor += 1;
                if layer.primitive_start < layer.primitive_end {
                    idx = layer.primitive_end;
                    continue;
                }
            }

            if let ScenePrimitive::Path { path, fill, stroke, .. } = prim
                && let Some(cand) = format_local_candidate(path, *fill, *stroke, scene.height_pt, &mut self.scratch_ops)
            {
                self.record_scanned_candidate(&cand, &mut counts, &mut distinct_keys, &mut seen_order);
            }
            idx += 1;
        }

        self.promote_counted_candidates(counts);
    }

    fn record_scanned_candidate(
        &mut self,
        cand: &NormalizedCandidate,
        counts: &mut BTreeMap<&'static str, BTreeMap<String, CandidateAccum>>,
        distinct_keys: &mut usize,
        seen_order: &mut usize,
    ) {
        if let Some(&form_idx) = self.by_key.get(cand.paint_op).and_then(|m| m.get(self.scratch_ops.as_str())) {
            if let Some(entry) = self.entries.get_mut(form_idx) {
                entry.union_bounds(cand.local_bbox, cand.stroke_w);
            }
            return;
        }
        if let Some(acc) = counts.get_mut(cand.paint_op).and_then(|m| m.get_mut(self.scratch_ops.as_str())) {
            acc.record(cand.local_bbox, cand.stroke_w);
            return;
        }
        if *distinct_keys < MAX_FORM_CANDIDATE_KEYS {
            counts.entry(cand.paint_op).or_default().insert(
                self.scratch_ops.clone(),
                CandidateAccum { count: 1, first_order: *seen_order, local_bbox: cand.local_bbox, max_stroke_w: cand.stroke_w },
            );
            *distinct_keys += 1;
            *seen_order += 1;
        }
    }

    fn promote_counted_candidates(&mut self, counts: BTreeMap<&'static str, BTreeMap<String, CandidateAccum>>) {
        let mut promoted: Vec<(usize, &'static str, String, LocalBounds, f64)> = Vec::new();
        for (paint_op, bucket) in counts {
            for (local_ops, acc) in bucket {
                if acc.count >= MIN_FORM_REPEAT_COUNT {
                    promoted.push((acc.first_order, paint_op, local_ops, acc.local_bbox, acc.max_stroke_w));
                }
            }
        }
        promoted.sort_by_key(|item| item.0);

        for (_, paint_op, local_ops, local_bbox, max_stroke_w) in promoted {
            if self.entries.len() >= MAX_PDF_FORMS {
                break;
            }
            let form_idx = self.entries.len();
            let mut local_stream = String::with_capacity(local_ops.len() + paint_op.len() + 1);
            local_stream.push_str(&local_ops);
            local_stream.push_str(paint_op);
            local_stream.push('\n');
            self.entries.push(PdfFormEntry { local_stream, encoded_stream: Vec::new(), local_bbox, max_stroke_w });
            self.by_key.entry(paint_op).or_default().insert(local_ops, form_idx);
        }
    }

    /// Compress (when `options.compress_streams` is set) or copy each promoted Form XObject
    /// content stream while accounting bytes against the PDF raw and encoded stream budgets.
    pub(super) fn finalize_streams(&mut self, options: &PdfExportOptions, budgets: &mut PageEncodeBudgets<'_>) -> Result<(), PdfError> {
        for entry in &mut self.entries {
            *budgets.cumulative_raw_stream_bytes = budgets.cumulative_raw_stream_bytes.checked_add(entry.local_stream.len()).ok_or_else(|| {
                PdfError::ResourceLimit { message: format!("PDF Form XObject raw stream size overflows limit {}", budgets.raw_stream_limit) }
            })?;
            if *budgets.cumulative_raw_stream_bytes > budgets.raw_stream_limit {
                return Err(PdfError::ResourceLimit {
                    message: format!("PDF uncompressed content size exceeds maximum {} bytes", budgets.raw_stream_limit),
                });
            }

            let remaining_out = budgets.max_output_bytes.saturating_sub(*budgets.cumulative_stream_bytes);
            let encoded = if options.compress_streams {
                compress_slice_bounded(entry.local_stream.as_bytes(), remaining_out, "PDF Form XObject stream")?
            } else {
                if entry.local_stream.len() > remaining_out {
                    return Err(PdfError::ResourceLimit {
                        message: format!("PDF Form XObject stream size exceeds maximum {} bytes", budgets.max_output_bytes),
                    });
                }
                entry.local_stream.as_bytes().to_vec()
            };
            *budgets.cumulative_stream_bytes = budgets.cumulative_stream_bytes.checked_add(encoded.len()).ok_or_else(|| PdfError::ResourceLimit {
                message: format!("PDF Form XObject stream byte count overflows limit {}", budgets.max_output_bytes),
            })?;
            if *budgets.cumulative_stream_bytes > budgets.max_output_bytes {
                return Err(PdfError::ResourceLimit {
                    message: format!("PDF Form XObject stream size exceeds maximum {} bytes", budgets.max_output_bytes),
                });
            }
            entry.encoded_stream = encoded;
        }
        Ok(())
    }
}

struct CandidateAccum {
    count: usize,
    first_order: usize,
    local_bbox: LocalBounds,
    max_stroke_w: f64,
}

impl CandidateAccum {
    fn record(&mut self, bbox: LocalBounds, stroke_w: f64) {
        self.count = self.count.saturating_add(1);
        self.local_bbox.union(bbox);
        if stroke_w > self.max_stroke_w {
            self.max_stroke_w = stroke_w;
        }
    }
}

struct NormalizedCandidate {
    ox: f64,
    oy: f64,
    paint_op: &'static str,
    local_bbox: LocalBounds,
    stroke_w: f64,
}

struct LocalCursor {
    origin: PointPt,
    page_h: f64,
    cur: (f64, f64),
    start: (f64, f64),
    bounds: LocalBounds,
}

impl LocalCursor {
    fn local_delta(&self, pt: PointPt) -> Option<(f64, f64)> {
        if !pt.x.is_finite() || !pt.y.is_finite() || !(self.page_h - pt.y).is_finite() {
            return None;
        }
        let lx = pt.x - self.origin.x;
        let ly = self.origin.y - pt.y;
        (lx.is_finite() && ly.is_finite()).then_some((lx, ly))
    }

    fn push_cmd(&mut self, cmd: PathCmd, out_ops: &mut String) -> Option<()> {
        match cmd {
            PathCmd::MoveTo(pt) => {
                let (lx, ly) = self.local_delta(pt)?;
                let _ = writeln!(out_ops, "{} {} m", f3(norm_zero(lx)), f3(norm_zero(ly)));
                self.cur = (lx, ly);
                self.start = (lx, ly);
                self.bounds.expand(lx, ly);
            }
            PathCmd::LineTo(pt) => {
                let (lx, ly) = self.local_delta(pt)?;
                let _ = writeln!(out_ops, "{} {} l", f3(norm_zero(lx)), f3(norm_zero(ly)));
                self.cur = (lx, ly);
                self.bounds.expand(lx, ly);
            }
            PathCmd::QuadTo { control, to } => {
                let (ctrl_x, ctrl_y) = self.local_delta(control)?;
                let (to_x, to_y) = self.local_delta(to)?;
                let (cur_x, cur_y) = self.cur;
                let c1x = (1.0 / 3.0) * cur_x + (2.0 / 3.0) * ctrl_x;
                let c1y = (1.0 / 3.0) * cur_y + (2.0 / 3.0) * ctrl_y;
                let c2x = (1.0 / 3.0) * to_x + (2.0 / 3.0) * ctrl_x;
                let c2y = (1.0 / 3.0) * to_y + (2.0 / 3.0) * ctrl_y;
                if !c1x.is_finite() || !c1y.is_finite() || !c2x.is_finite() || !c2y.is_finite() {
                    return None;
                }
                let _ = writeln!(
                    out_ops,
                    "{} {} {} {} {} {} c",
                    f3(norm_zero(c1x)),
                    f3(norm_zero(c1y)),
                    f3(norm_zero(c2x)),
                    f3(norm_zero(c2y)),
                    f3(norm_zero(to_x)),
                    f3(norm_zero(to_y)),
                );
                self.cur = (to_x, to_y);
                self.bounds.expand(c1x, c1y);
                self.bounds.expand(c2x, c2y);
                self.bounds.expand(to_x, to_y);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                let (c1x, c1y) = self.local_delta(c1)?;
                let (c2x, c2y) = self.local_delta(c2)?;
                let (tx, ty) = self.local_delta(to)?;
                let _ = writeln!(
                    out_ops,
                    "{} {} {} {} {} {} c",
                    f3(norm_zero(c1x)),
                    f3(norm_zero(c1y)),
                    f3(norm_zero(c2x)),
                    f3(norm_zero(c2y)),
                    f3(norm_zero(tx)),
                    f3(norm_zero(ty)),
                );
                self.cur = (tx, ty);
                self.bounds.expand(c1x, c1y);
                self.bounds.expand(c2x, c2y);
                self.bounds.expand(tx, ty);
            }
            PathCmd::Close => {
                out_ops.push_str("h\n");
                self.cur = self.start;
            }
        }
        Some(())
    }
}

fn quantize_f3(v: f64) -> Option<f64> {
    if !v.is_finite() {
        return None;
    }
    let scaled = v * 1000.0;
    if !scaled.is_finite() {
        return None;
    }
    let q = scaled.round() / 1000.0;
    q.is_finite().then_some(norm_zero(q))
}

fn classify_paint(fill: Option<FillPaint>, stroke: Option<StrokePaint>) -> Option<(&'static str, f64)> {
    if let Some(st) = stroke
        && (!st.width_pt.is_finite() || st.width_pt < 0.0 || st.width_pt > MAX_FORM_STROKE_PT)
    {
        return None;
    }
    let active_fill = fill.filter(|f| f.color.a > 0);
    let active_stroke = stroke.filter(|s| s.color.a > 0 && s.width_pt > 0.0);
    let even_odd = active_fill.is_some_and(|f| f.fill_rule == FillRule::EvenOdd);
    let paint_op = match (active_fill.is_some(), active_stroke.is_some(), even_odd) {
        (true, true, true) => "B*",
        (true, true, false) => "B",
        (true, false, true) => "f*",
        (true, false, false) => "f",
        (false, true, _) => "S",
        (false, false, _) => return None,
    };
    Some((paint_op, active_stroke.map_or(0.0, |s| s.width_pt)))
}

fn format_local_candidate(
    path: &Path2D,
    fill: Option<FillPaint>,
    stroke: Option<StrokePaint>,
    page_h: f64,
    out_ops: &mut String,
) -> Option<NormalizedCandidate> {
    if path.commands.len() < MIN_FORM_COMMANDS || path.commands.len() > MAX_FORM_COMMANDS {
        return None;
    }
    let (paint_op, stroke_w) = classify_paint(fill, stroke)?;
    let Some(&PathCmd::MoveTo(origin)) = path.commands.first() else {
        return None;
    };
    if !origin.x.is_finite() || !origin.y.is_finite() {
        return None;
    }
    let ox = quantize_f3(origin.x)?;
    let oy = quantize_f3(page_h - origin.y)?;

    out_ops.clear();
    out_ops.push_str("0 0 m\n");
    let mut cursor = LocalCursor { origin, page_h, cur: (0.0, 0.0), start: (0.0, 0.0), bounds: LocalBounds::default() };
    for &cmd in path.commands.iter().skip(1) {
        cursor.push_cmd(cmd, out_ops)?;
    }

    let local_stream_len = out_ops.len().saturating_add(paint_op.len()).saturating_add(1);
    if local_stream_len <= MIN_FORM_LOCAL_OPS_BYTES || !cursor.bounds.within_extent() {
        return None;
    }

    Some(NormalizedCandidate { ox, oy, paint_op, local_bbox: cursor.bounds, stroke_w })
}

/// Emit all promoted PDF Form XObject stream objects in deterministic registration order.
pub(super) fn write_pdf_form_objects(pdf: &mut Vec<u8>, offsets: &mut [usize], entries: &[PdfFormEntry], form_obj_ids: &[usize], filter_tag: &str) {
    for (entry, &obj_id) in entries.iter().zip(form_obj_ids.iter()) {
        let [llx, lly, urx, ury] = entry.padded_bbox();
        let header = format!(
            "<< /Type /XObject /Subtype /Form /FormType 1 /BBox [{} {} {} {}] /Matrix [1 0 0 1 0 0] /Resources << >>{filter_tag} /Length {} >>\nstream\n",
            f3(llx),
            f3(lly),
            f3(urx),
            f3(ury),
            entry.encoded_stream.len(),
        );
        write_pdf_stream_obj(pdf, offsets, obj_id, &header, &entry.encoded_stream);
    }
}
