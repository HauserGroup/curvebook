//! Spatial 2D canvas reading order, boundary/overlap cues, and AccessKit `Live::Polite` live-region
//! announcements (`R36.11`, `docs/interface-design.md` §I9.4, §I9.6, §9.1).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};

use curvebook_chart::RectPt;
use egui::{Id, Rect, Sense, vec2};
use serde_json::{Value, json};

use crate::inspect::UiLiveAnnouncement;
use crate::tr;

/// Vertical row-band tolerance (in document points) used to group nearby canvas items into the
/// same horizontal reading row before sorting left-to-right (`I9.6`).
pub const SPATIAL_ROW_BAND_TOLERANCE_PT: f64 = 12.0;

/// Maximum number of retained live-region announcements per queue.
pub const MAX_LIVE_ANNOUNCEMENTS: usize = 16;

/// Minimum edge overshoot (in document points) before emitting a page-boundary clipping cue.
const BOUNDARY_OVERFLOW_TOLERANCE_PT: f64 = 0.5;

/// Minimum intersection width and height (in document points) before reporting sibling overlap.
const OVERLAP_MIN_EXTENT_PT: f64 = 0.5;

/// Maximum number of overlapping siblings listed in a single node's accessible cues.
const MAX_OVERLAP_CUES_PER_NODE: usize = 4;

static NEXT_LIVE_ANNOUNCEMENT_SEQ: AtomicU64 = AtomicU64::new(1);

fn next_live_announcement_seq() -> u64 {
    NEXT_LIVE_ANNOUNCEMENT_SEQ.fetch_add(1, Ordering::Relaxed)
}

/// Geometry and identity of one 2D canvas item participating in spatial reading order and
/// boundary/overlap cue computation (`I9.6`).
#[derive(Debug, Clone, PartialEq)]
pub struct SpatialCanvasItem {
    pub source_index: usize,
    pub widget_id: String,
    pub label: String,
    pub bounds_pt: RectPt,
}

/// Computed spatial reading-order rank and localized accessibility cues for one canvas item (`I9.6`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpatialNodeCues {
    pub reading_order_index: usize,
    pub relative_position: String,
    pub boundary_cues: Vec<String>,
    pub overlap_cues: Vec<String>,
}

impl SpatialNodeCues {
    /// Format a concise screen-reader accessible label combining the item's base label with its
    /// relative position, boundary/clipping cues, and sibling overlap cues.
    #[must_use]
    pub fn format_accessible_label(&self, base_label: &str) -> String {
        let mut parts = Vec::with_capacity(1 + self.boundary_cues.len() + self.overlap_cues.len());
        if !self.relative_position.is_empty() {
            parts.push(self.relative_position.as_str());
        }
        for cue in &self.boundary_cues {
            parts.push(cue.as_str());
        }
        for cue in &self.overlap_cues {
            parts.push(cue.as_str());
        }
        if parts.is_empty() { base_label.to_owned() } else { format!("{base_label} — {}", parts.join(", ")) }
    }

    /// Merge structured spatial cue fields into a JSON `UiWidgetNode.value` object so `ui.inspect`
    /// consumers and automated tests can verify reading order and cues deterministically.
    #[must_use]
    pub fn merge_into_value(&self, base_value: Value) -> Value {
        let mut obj = match base_value {
            Value::Object(map) => map,
            other => {
                let mut map = serde_json::Map::new();
                if !other.is_null() {
                    map.insert(String::from("value"), other);
                }
                map
            }
        };
        obj.insert(String::from("reading_order"), json!(self.reading_order_index));
        obj.insert(String::from("relative_position"), json!(self.relative_position));
        if !self.boundary_cues.is_empty() {
            obj.insert(String::from("boundary_cues"), json!(self.boundary_cues));
        }
        if !self.overlap_cues.is_empty() {
            obj.insert(String::from("overlap_cues"), json!(self.overlap_cues));
        }
        Value::Object(obj)
    }
}

fn sanitize_coord(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

fn sanitize_extent(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Return indices into `items` sorted in deterministic top-to-bottom (row-banded with
/// `row_band_tol_pt`), left-to-right spatial reading order, breaking exact ties by `widget_id`.
#[must_use]
pub fn spatial_reading_order(items: &[SpatialCanvasItem], row_band_tol_pt: f64) -> Vec<usize> {
    if items.is_empty() {
        return Vec::new();
    }
    let tol = if row_band_tol_pt.is_finite() && row_band_tol_pt >= 0.0 { row_band_tol_pt } else { 0.0 };

    // Step 1: initial deterministic top-to-bottom order.
    let mut by_y: Vec<usize> = (0..items.len()).collect();
    by_y.sort_by(|&a, &b| {
        let ia = &items[a];
        let ib = &items[b];
        sanitize_coord(ia.bounds_pt.y)
            .total_cmp(&sanitize_coord(ib.bounds_pt.y))
            .then_with(|| sanitize_coord(ia.bounds_pt.x).total_cmp(&sanitize_coord(ib.bounds_pt.x)))
            .then_with(|| ia.widget_id.cmp(&ib.widget_id))
            .then_with(|| ia.source_index.cmp(&ib.source_index))
    });

    // Step 2: partition into horizontal row bands and sort each band left-to-right.
    let mut ordered = Vec::with_capacity(items.len());
    let mut band_start = 0usize;
    while band_start < by_y.len() {
        let anchor_y = sanitize_coord(items[by_y[band_start]].bounds_pt.y);
        let mut band_end = band_start + 1;
        while band_end < by_y.len() {
            let next_y = sanitize_coord(items[by_y[band_end]].bounds_pt.y);
            if next_y - anchor_y <= tol {
                band_end += 1;
            } else {
                break;
            }
        }
        let band = &mut by_y[band_start..band_end];
        band.sort_by(|&a, &b| {
            let ia = &items[a];
            let ib = &items[b];
            sanitize_coord(ia.bounds_pt.x)
                .total_cmp(&sanitize_coord(ib.bounds_pt.x))
                .then_with(|| sanitize_coord(ia.bounds_pt.y).total_cmp(&sanitize_coord(ib.bounds_pt.y)))
                .then_with(|| ia.widget_id.cmp(&ib.widget_id))
                .then_with(|| ia.source_index.cmp(&ib.source_index))
        });
        ordered.extend_from_slice(band);
        band_start = band_end;
    }

    ordered
}

/// Convenience helper returning `(item_index, SpatialNodeCues)` pairs in deterministic spatial
/// reading order for direct iteration in canvas HUD emitters.
#[must_use]
pub fn order_with_cues(items: &[SpatialCanvasItem], container_size_pt: [f64; 2], locale: &str) -> Vec<(usize, SpatialNodeCues)> {
    let ordered = spatial_reading_order(items, SPATIAL_ROW_BAND_TOLERANCE_PT);
    let cues = compute_spatial_cues(items, &ordered, container_size_pt, locale);
    ordered.into_iter().zip(cues).collect()
}

/// Return `true` when `ptr_pos` falls inside `item_rect` AND is covered by a higher-Z sibling
/// (`other_idx > item_idx`), so spatial-order `ui.interact` preserves topmost Z-order pointer
/// hit-testing while emitting AccessKit nodes in deterministic spatial reading order.
#[must_use]
pub fn is_pointer_occluded_by_higher_z(ptr_pos: Option<egui::Pos2>, item_idx: usize, item_rect: Rect, z_rects: &[(usize, Rect)]) -> bool {
    let Some(p) = ptr_pos else {
        return false;
    };
    if !item_rect.contains(p) {
        return false;
    }
    z_rects.iter().any(|&(other_idx, r)| other_idx > item_idx && r.contains(p))
}

/// Surrender keyboard focus from whichever widget currently holds `egui` focus so `Escape`
/// on canvas selection never traps keyboard focus (`I9.6`).
pub fn surrender_focused_widget(ui: &egui::Ui) {
    if let Some(focused_id) = ui.ctx().memory(|m| m.focused()) {
        ui.memory_mut(|m| m.surrender_focus(focused_id));
    }
}

/// Compute concise localized relative-position, page-boundary, and sibling-overlap cues for each
/// item in `ordered_indices` (aligned 1:1 with `ordered_indices`).
#[must_use]
pub fn compute_spatial_cues(
    items: &[SpatialCanvasItem],
    ordered_indices: &[usize],
    container_size_pt: [f64; 2],
    locale: &str,
) -> Vec<SpatialNodeCues> {
    let page_w = sanitize_extent(container_size_pt[0]);
    let page_h = sanitize_extent(container_size_pt[1]);
    let mut out = Vec::with_capacity(ordered_indices.len());

    for (rank, &idx) in ordered_indices.iter().enumerate() {
        let Some(item) = items.get(idx) else {
            continue;
        };
        let x0 = sanitize_coord(item.bounds_pt.x);
        let y0 = sanitize_coord(item.bounds_pt.y);
        let w = sanitize_extent(item.bounds_pt.width);
        let h = sanitize_extent(item.bounds_pt.height);
        let x1 = x0 + w;
        let y1 = y0 + h;

        let relative_position = compute_relative_position_label(x0 + w * 0.5, y0 + h * 0.5, page_w, page_h, locale);

        let mut boundary_cues = Vec::new();
        if page_w > 0.0 && page_h > 0.0 {
            if x0 < -BOUNDARY_OVERFLOW_TOLERANCE_PT {
                boundary_cues.push(tr(locale, "a11y.canvas.boundary.left").to_owned());
            }
            if x1 > page_w + BOUNDARY_OVERFLOW_TOLERANCE_PT {
                boundary_cues.push(tr(locale, "a11y.canvas.boundary.right").to_owned());
            }
            if y0 < -BOUNDARY_OVERFLOW_TOLERANCE_PT {
                boundary_cues.push(tr(locale, "a11y.canvas.boundary.top").to_owned());
            }
            if y1 > page_h + BOUNDARY_OVERFLOW_TOLERANCE_PT {
                boundary_cues.push(tr(locale, "a11y.canvas.boundary.bottom").to_owned());
            }
        }

        let mut overlap_cues = Vec::new();
        let overlap_tmpl = tr(locale, "a11y.canvas.overlaps");
        for &other_idx in ordered_indices {
            if other_idx == idx {
                continue;
            }
            let Some(other) = items.get(other_idx) else {
                continue;
            };
            let ox0 = sanitize_coord(other.bounds_pt.x);
            let oy0 = sanitize_coord(other.bounds_pt.y);
            let ow = sanitize_extent(other.bounds_pt.width);
            let oh = sanitize_extent(other.bounds_pt.height);
            let ox1 = ox0 + ow;
            let oy1 = oy0 + oh;

            let inter_w = x1.min(ox1) - x0.max(ox0);
            let inter_h = y1.min(oy1) - y0.max(oy0);
            if inter_w > OVERLAP_MIN_EXTENT_PT && inter_h > OVERLAP_MIN_EXTENT_PT {
                overlap_cues.push(overlap_tmpl.replace("{other}", &other.label));
                if overlap_cues.len() >= MAX_OVERLAP_CUES_PER_NODE {
                    break;
                }
            }
        }

        out.push(SpatialNodeCues { reading_order_index: rank, relative_position, boundary_cues, overlap_cues });
    }

    out
}

fn compute_relative_position_label(cx: f64, cy: f64, page_w: f64, page_h: f64, locale: &str) -> String {
    if page_w <= 0.0 || page_h <= 0.0 {
        return tr(locale, "a11y.canvas.pos.center").to_owned();
    }
    let rx = cx / page_w;
    let ry = cy / page_h;
    let col = if rx < (1.0 / 3.0) {
        0u8
    } else if rx > (2.0 / 3.0) {
        2u8
    } else {
        1u8
    };
    let row = if ry < (1.0 / 3.0) {
        0u8
    } else if ry > (2.0 / 3.0) {
        2u8
    } else {
        1u8
    };
    let key = match (row, col) {
        (0, 0) => "a11y.canvas.pos.top_left",
        (0, 1) => "a11y.canvas.pos.top_center",
        (0, 2) => "a11y.canvas.pos.top_right",
        (1, 0) => "a11y.canvas.pos.middle_left",
        (1, 2) => "a11y.canvas.pos.middle_right",
        (2, 0) => "a11y.canvas.pos.bottom_left",
        (2, 1) => "a11y.canvas.pos.bottom_center",
        (2, 2) => "a11y.canvas.pos.bottom_right",
        _ => "a11y.canvas.pos.center",
    };
    tr(locale, key).to_owned()
}

/// Bounded queue of `Live::Polite` AccessKit announcements retained for both live emission and
/// deterministic `ui.inspect` verification (`I9.4`, `I9.6`, `R36.11`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveRegionQueue {
    entries: VecDeque<UiLiveAnnouncement>,
}

impl LiveRegionQueue {
    /// Push a polite live-region announcement. Blank messages are ignored.
    pub fn push_polite(&mut self, source: &str, message: impl Into<String>, target_widget_id: Option<String>) {
        let raw = message.into();
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let entry = UiLiveAnnouncement {
            seq: next_live_announcement_seq(),
            source: source.to_owned(),
            politeness: String::from("polite"),
            message: trimmed.to_owned(),
            target_widget_id,
        };
        self.entries.push_back(entry);
        while self.entries.len() > MAX_LIVE_ANNOUNCEMENTS {
            let _ = self.entries.pop_front();
        }
    }

    /// Most recent announcement in this queue, if any.
    #[must_use]
    pub fn latest(&self) -> Option<&UiLiveAnnouncement> {
        self.entries.back()
    }

    /// Borrow all retained announcements in chronological order.
    pub fn iter(&self) -> impl Iterator<Item = &UiLiveAnnouncement> {
        self.entries.iter()
    }

    /// Number of retained announcements.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` when no announcements have been recorded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Clear all retained announcements.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Duration (in `egui` input seconds) that a polite live-region announcement stays `Live::Polite`
/// in the AccessKit tree before expiring back to `Live::Off`.
pub const LIVE_REGION_TTL_SECS: f64 = 3.0;

#[derive(Debug, Clone, Copy)]
struct LiveAnnouncementFirstSeen {
    seq: u64,
    first_seen_secs: f64,
}

/// Emit an AccessKit `Live::Polite` (`Role::Status`) live-region node without stealing focus or
/// altering visual layout (`I9.4`, `I9.6`).
///
/// Active announcements are keyed by `(id_salt, announcement.seq)` so identical consecutive
/// messages produce a distinct AccessKit node ID and are re-spoken by screen readers, and expire
/// cleanly back to `Live::Off` after [`LIVE_REGION_TTL_SECS`] seconds of `egui` input time.
pub fn emit_polite_live_region(ui: &mut egui::Ui, id_salt: &str, region_label: &str, latest_announcement: Option<&UiLiveAnnouncement>) {
    let anchor = ui.min_rect().min;
    let rect = Rect::from_min_size(anchor, vec2(1.0, 1.0));
    let active_announcement = latest_announcement.and_then(|ann| {
        let trimmed = ann.message.trim();
        (!trimmed.is_empty()).then_some((ann.seq, trimmed))
    });

    let live_payload = active_announcement.and_then(|(seq, trimmed)| {
        let now_secs = ui.ctx().input(|i| i.time);
        let state_id = Id::unique(("curvebook_a11y_live_region_first_seen", id_salt));
        let first_seen_secs = ui.ctx().data_mut(|d| {
            if let Some(prev) = d.get_temp::<LiveAnnouncementFirstSeen>(state_id)
                && prev.seq == seq
            {
                return prev.first_seen_secs;
            }
            d.insert_temp(state_id, LiveAnnouncementFirstSeen { seq, first_seen_secs: now_secs });
            now_secs
        });
        let age_secs = now_secs - first_seen_secs;
        if age_secs.is_finite() && (0.0..LIVE_REGION_TTL_SECS).contains(&age_secs) {
            let remaining = (LIVE_REGION_TTL_SECS - age_secs).max(0.0);
            if let Ok(delay) = std::time::Duration::try_from_secs_f64(remaining)
                && !delay.is_zero()
            {
                ui.ctx().request_repaint_after(delay);
            }
            Some((seq, trimmed))
        } else {
            None
        }
    });

    let id = match live_payload {
        Some((seq, _)) => Id::unique(("curvebook_a11y_live_region", id_salt, seq)),
        None => Id::unique(("curvebook_a11y_live_region", id_salt)),
    };
    let resp = ui.interact(rect, id, Sense::empty());
    let is_live = live_payload.is_some();
    let text = live_payload.map_or(region_label, |(_, msg)| msg);
    let ak_widget_text = text.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, ak_widget_text.clone()));
    let ak_label = text.to_owned();
    let ak_desc = region_label.to_owned();
    ui.ctx().accesskit_node_builder(resp.id, |node| {
        node.set_role(egui::accesskit::Role::Status);
        if is_live {
            node.set_live(egui::accesskit::Live::Polite);
        } else {
            node.set_live(egui::accesskit::Live::Off);
        }
        node.set_label(ak_label);
        if is_live {
            node.set_description(ak_desc);
        }
    });
}

fn fmt_pt(v: f64) -> String {
    let safe = sanitize_coord(v);
    let rounded = (safe * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < 1e-6 { format!("{rounded:.0}") } else { format!("{rounded:.1}") }
}

fn compact_text_excerpt(raw: &str, max_chars: usize) -> String {
    let collapsed: String = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = collapsed.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() { format!("{head}…") } else { head }
}

fn layout_item_hosted_title(doc: &curvebook_doc::ProjectDocument, item: &curvebook_doc::LayoutItem) -> Option<String> {
    match item {
        curvebook_doc::LayoutItem::LiveGraph { graph_sheet_id, .. } => doc.graph_sheet(graph_sheet_id).map(|g| g.title.clone()),
        curvebook_doc::LayoutItem::LiveTable { source_sheet_id, .. } => {
            doc.result_sheet(source_sheet_id).map(|r| r.title().to_owned()).or_else(|| doc.data_sheet(source_sheet_id).map(|d| d.title.clone()))
        }
        curvebook_doc::LayoutItem::TextCallout { markdown, .. } => {
            let ex = compact_text_excerpt(markdown, 36);
            (!ex.is_empty()).then(|| format!("\"{ex}\""))
        }
        curvebook_doc::LayoutItem::EmbeddedImage { .. } => Some(String::from("Image")),
    }
}

/// Name each panel with the badge printed on the figure; items without one get `P` plus their
/// spatial position so they never borrow another panel's letter.
fn resolve_layout_visual_badges(ls: &curvebook_doc::LayoutSheet, ordered_indices: &[usize]) -> Vec<String> {
    let mut badges: Vec<String> = curvebook_chart::multivariate_layout::layout_panel_badges(ls).into_iter().map(Option::unwrap_or_default).collect();
    for (spatial_rank, &idx) in ordered_indices.iter().enumerate() {
        if let Some(slot) = badges.get_mut(idx)
            && slot.is_empty()
        {
            *slot = format!("P{}", spatial_rank + 1);
        }
    }
    badges
}

fn format_layout_panel_base_label(doc: &curvebook_doc::ProjectDocument, ls: &curvebook_doc::LayoutSheet, idx: usize, badge: &str) -> String {
    match ls.spec.items.get(idx).and_then(|item| layout_item_hosted_title(doc, item)) {
        Some(title) if !title.trim().is_empty() => format!("Layout Panel {badge} ({title})"),
        _ => format!("Layout Panel {badge}"),
    }
}

/// Build spatial reading order, visual-matching panel badges, hosted-title base labels, and cues
/// for a [`curvebook_doc::LayoutSheet`]'s panels (`I9.6`).
#[must_use]
pub fn order_layout_panels(
    doc: &curvebook_doc::ProjectDocument,
    ls: &curvebook_doc::LayoutSheet,
    bounds_list: &[curvebook_doc::RectPt],
    locale: &str,
) -> Vec<(usize, String, String, SpatialNodeCues)> {
    let mut items: Vec<SpatialCanvasItem> = bounds_list
        .iter()
        .enumerate()
        .map(|(idx, b)| SpatialCanvasItem {
            source_index: idx,
            widget_id: format!("canvas.layout_panel.{idx}"),
            label: format!("Layout Panel P{}", idx + 1),
            bounds_pt: RectPt::from(*b),
        })
        .collect();
    let ordered = spatial_reading_order(&items, SPATIAL_ROW_BAND_TOLERANCE_PT);
    let badges = resolve_layout_visual_badges(ls, &ordered);
    let mut labels = Vec::with_capacity(items.len());
    for (idx, item) in items.iter_mut().enumerate() {
        let lbl = format_layout_panel_base_label(doc, ls, idx, badges.get(idx).map_or("", String::as_str));
        item.label = lbl.clone();
        labels.push(lbl);
    }
    let page = ls.spec.page_size_pt();
    let cues = compute_spatial_cues(&items, &ordered, [page.width, page.height], locale);
    ordered.into_iter().zip(cues).map(|(i, c)| (i, badges[i].clone(), labels[i].clone(), c)).collect()
}

/// Record a localized `Live::Polite` announcement for a layout panel edit using its visual badge
/// and hosted sheet title.
pub fn announce_layout_panel(
    queue: &mut LiveRegionQueue,
    doc: &curvebook_doc::ProjectDocument,
    locale: &str,
    ls: &curvebook_doc::LayoutSheet,
    panel_idx: usize,
    msg: impl FnOnce(&str, &str) -> String,
) {
    let items: Vec<SpatialCanvasItem> = ls
        .spec
        .items
        .iter()
        .enumerate()
        .map(|(idx, it)| SpatialCanvasItem {
            source_index: idx,
            widget_id: format!("canvas.layout_panel.{idx}"),
            label: String::new(),
            bounds_pt: RectPt::from(it.bounds_pt()),
        })
        .collect();
    let ordered = spatial_reading_order(&items, SPATIAL_ROW_BAND_TOLERANCE_PT);
    let badges = resolve_layout_visual_badges(ls, &ordered);
    let badge = badges.get(panel_idx).map(String::as_str).filter(|s| !s.is_empty()).unwrap_or("P1");
    let label = format_layout_panel_base_label(doc, ls, panel_idx, badge);
    queue.push_polite("canvas", msg(locale, &label), Some(format!("canvas.layout_panel.{panel_idx}")));
}

/// Build a descriptive AccessKit base name for a [`curvebook_doc::GraphAnnotation`], naming
/// specific shape/line kinds (`Rectangle`, `Ellipse`, `Arrow`, `Line`) and including a concise
/// text excerpt for `TextBox` annotations (`I9.6`).
#[must_use]
pub fn graph_annotation_accessible_name(ann: &curvebook_doc::GraphAnnotation) -> String {
    match ann {
        curvebook_doc::GraphAnnotation::EmbeddedImage { .. } => String::from("Embedded Image"),
        curvebook_doc::GraphAnnotation::EmbeddedResultTable { .. } => String::from("Embedded Result Table"),
        curvebook_doc::GraphAnnotation::TextBox { markdown, .. } => {
            let ex = compact_text_excerpt(markdown, 48);
            if ex.is_empty() { String::from("Text Box") } else { format!("Text Box \"{ex}\"") }
        }
        curvebook_doc::GraphAnnotation::Shape { kind, .. } => match kind {
            curvebook_doc::AnnotationShapeKind::Rectangle => String::from("Rectangle"),
            curvebook_doc::AnnotationShapeKind::RoundedRectangle => String::from("Rounded Rectangle"),
            curvebook_doc::AnnotationShapeKind::Ellipse => String::from("Ellipse"),
        },
        curvebook_doc::GraphAnnotation::LineOrArrow { arrowhead, .. } => {
            if *arrowhead {
                String::from("Arrow")
            } else {
                String::from("Line")
            }
        }
        curvebook_doc::GraphAnnotation::ModelEquation { .. } => String::from("Model Equation"),
    }
}

/// Format a localized `Live::Polite` announcement for moving a canvas object.
#[must_use]
pub fn format_canvas_moved(locale: &str, object: &str, x_pt: f64, y_pt: f64) -> String {
    tr(locale, "a11y.canvas.edit.moved").replace("{object}", object).replace("{x}", &fmt_pt(x_pt)).replace("{y}", &fmt_pt(y_pt))
}

/// Format a localized `Live::Polite` announcement for placing a copy of a canvas object.
#[must_use]
pub fn format_canvas_duplicated(locale: &str, object: &str, x_pt: f64, y_pt: f64) -> String {
    tr(locale, "a11y.canvas.edit.duplicated").replace("{object}", object).replace("{x}", &fmt_pt(x_pt)).replace("{y}", &fmt_pt(y_pt))
}

/// Format a localized `Live::Polite` announcement for resizing a canvas object.
#[must_use]
pub fn format_canvas_resized(locale: &str, object: &str, w_pt: f64, h_pt: f64) -> String {
    tr(locale, "a11y.canvas.edit.resized").replace("{object}", object).replace("{w}", &fmt_pt(w_pt)).replace("{h}", &fmt_pt(h_pt))
}

/// Format a localized `Live::Polite` announcement for rotating a canvas object.
#[must_use]
pub fn format_canvas_rotated(locale: &str, object: &str, deg: f64) -> String {
    tr(locale, "a11y.canvas.edit.rotated").replace("{object}", object).replace("{deg}", &fmt_pt(deg))
}

/// Format a localized `Live::Polite` announcement for adding a canvas object.
#[must_use]
pub fn format_canvas_added(locale: &str, object: &str) -> String {
    tr(locale, "a11y.canvas.edit.added").replace("{object}", object)
}

/// Format a localized `Live::Polite` announcement for removing a canvas object.
#[must_use]
pub fn format_canvas_removed(locale: &str, object: &str) -> String {
    tr(locale, "a11y.canvas.edit.removed").replace("{object}", object)
}

/// Format a localized `Live::Polite` announcement for updating a canvas object's geometry/endpoints.
#[must_use]
pub fn format_canvas_updated(locale: &str, object: &str) -> String {
    tr(locale, "a11y.canvas.edit.updated").replace("{object}", object)
}

/// Format a localized `Live::Polite` announcement for reordering a canvas object's Z-order.
#[must_use]
pub fn format_canvas_reordered(locale: &str, object: &str) -> String {
    tr(locale, "a11y.canvas.edit.reordered").replace("{object}", object)
}

/// Format a localized `Live::Polite` announcement for updating a canvas text callout or text box.
#[must_use]
pub fn format_canvas_text_updated(locale: &str, object: &str) -> String {
    tr(locale, "a11y.canvas.edit.text_updated").replace("{object}", object)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(source_index: usize, widget_id: &str, label: &str, x: f64, y: f64, w: f64, h: f64) -> SpatialCanvasItem {
        SpatialCanvasItem { source_index, widget_id: widget_id.to_owned(), label: label.to_owned(), bounds_pt: RectPt::new(x, y, w, h) }
    }

    #[test]
    fn spatial_order_sorts_row_banded_top_to_bottom_left_to_right_over_raw_z_order() {
        // Raw Z-order: bottom-right, top-right (slightly offset y by +8 pt), top-left, bottom-left.
        let items = vec![
            item(0, "canvas.layout_panel.0", "Panel D", 320.0, 220.0, 180.0, 120.0),
            item(1, "canvas.layout_panel.1", "Panel B", 320.0, 28.0, 180.0, 120.0),
            item(2, "canvas.layout_panel.2", "Panel A", 20.0, 20.0, 180.0, 120.0),
            item(3, "canvas.layout_panel.3", "Panel C", 20.0, 224.0, 180.0, 120.0),
        ];
        let order = spatial_reading_order(&items, SPATIAL_ROW_BAND_TOLERANCE_PT);
        let ordered_labels: Vec<&str> = order.iter().map(|&i| items[i].label.as_str()).collect();
        assert_eq!(ordered_labels, vec!["Panel A", "Panel B", "Panel C", "Panel D"]);
    }

    #[test]
    fn layout_panel_names_match_letters_printed_on_the_figure() -> Result<(), curvebook_doc::DocError> {
        use curvebook_doc::{FigureStyleProfile, JournalWidthPreset, LayoutItem, LayoutSheet, LayoutSpec, ProjectDocument, SheetId};

        let live = |id: &str, x: f64, y: f64| LayoutItem::LiveGraph {
            id: id.to_owned(),
            graph_sheet_id: SheetId::new("g"),
            bounds_pt: curvebook_doc::RectPt::new(x, y, 180.0, 120.0),
            scale_percent: 100.0,
            badge_override: None,
        };
        let doc = ProjectDocument::default();
        let names = |spec: &LayoutSpec| -> Result<Vec<String>, curvebook_doc::DocError> {
            let ls = LayoutSheet::new(SheetId::new("lay"), "Page", spec.clone())?;
            let bounds: Vec<_> = ls.spec.items.iter().map(LayoutItem::bounds_pt).collect();
            let mut named = order_layout_panels(&doc, &ls, &bounds, "en");
            named.sort_by_key(|(idx, ..)| *idx);
            Ok(named.into_iter().map(|(_, badge, ..)| badge).collect())
        };
        // The right panel sits 40 pt higher but overlaps the left one, so the figure reads them as one row.
        let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
        spec.items = vec![live("left", 10.0, 50.0), live("right", 220.0, 10.0)];
        assert_eq!(names(&spec)?, ["A", "B"]);

        // Legacy pages keep stored order even when the stored first panel is drawn last.
        spec.items = vec![live("right", 220.0, 10.0), live("left", 10.0, 10.0)];
        assert_eq!(names(&spec)?, ["B", "A"]);
        spec.style_profile = FigureStyleProfile::LegacyV1;
        assert_eq!(names(&spec)?, ["A", "B"]);
        Ok(())
    }

    #[test]
    fn spatial_order_breaks_exact_coordinate_ties_deterministically_by_widget_id() {
        let items = vec![
            item(0, "canvas.graph_ann.2", "Third", 50.0, 50.0, 100.0, 40.0),
            item(1, "canvas.graph_ann.0", "First", 50.0, 50.0, 100.0, 40.0),
            item(2, "canvas.graph_ann.1", "Second", 50.0, 50.0, 100.0, 40.0),
        ];
        let order = spatial_reading_order(&items, SPATIAL_ROW_BAND_TOLERANCE_PT);
        let ordered_ids: Vec<&str> = order.iter().map(|&i| items[i].widget_id.as_str()).collect();
        assert_eq!(ordered_ids, vec!["canvas.graph_ann.0", "canvas.graph_ann.1", "canvas.graph_ann.2"]);
    }

    #[test]
    fn spatial_cues_detect_relative_position_boundary_overflow_and_sibling_overlap() {
        let items = vec![
            item(0, "canvas.layout_panel.0", "Layout Panel A", 20.0, 20.0, 200.0, 140.0),
            item(1, "canvas.layout_panel.1", "Layout Panel B", 180.0, 30.0, 460.0, 140.0),
            item(2, "canvas.layout_panel.2", "Layout Panel C", -15.0, 360.0, 120.0, 100.0),
        ];
        let order = spatial_reading_order(&items, SPATIAL_ROW_BAND_TOLERANCE_PT);
        let cues = compute_spatial_cues(&items, &order, [600.0, 400.0], "en");
        assert_eq!(cues.len(), 3);

        // Panel A: top-left, overlaps Panel B, within page bounds.
        assert_eq!(cues[0].relative_position, "top-left");
        assert!(cues[0].boundary_cues.is_empty());
        assert_eq!(cues[0].overlap_cues, vec!["overlaps Layout Panel B"]);

        // Panel B: top-right/center, extends beyond right edge, overlaps Panel A.
        assert!(cues[1].boundary_cues.iter().any(|c| c.contains("right edge")));
        assert_eq!(cues[1].overlap_cues, vec!["overlaps Layout Panel A"]);

        // Panel C: bottom-left, extends beyond left and bottom edges.
        assert_eq!(cues[2].relative_position, "bottom-left");
        assert!(cues[2].boundary_cues.iter().any(|c| c.contains("left edge")));
        assert!(cues[2].boundary_cues.iter().any(|c| c.contains("bottom edge")));
        assert!(cues[2].overlap_cues.is_empty());
    }

    #[test]
    fn live_region_queue_enforces_bound_and_monotonic_sequence() {
        let mut q = LiveRegionQueue::default();
        q.push_polite("canvas", "   ", None);
        assert!(q.is_empty());

        for i in 0..(MAX_LIVE_ANNOUNCEMENTS + 5) {
            q.push_polite("canvas", format!("Edit {i}"), Some(format!("canvas.layout_panel.{i}")));
        }
        assert_eq!(q.len(), MAX_LIVE_ANNOUNCEMENTS);
        let seqs: Vec<u64> = q.iter().map(|e| e.seq).collect();
        assert!(seqs.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(q.latest().map(|e| e.message.as_str()), Some("Edit 20"));
    }

    #[test]
    fn spatial_helpers_handle_non_finite_geometry_without_panicking() {
        let items = vec![
            item(0, "canvas.graph_ann.0", "NaN Box", f64::NAN, f64::INFINITY, f64::NEG_INFINITY, f64::NAN),
            item(1, "canvas.graph_ann.1", "Normal Box", 10.0, 10.0, 80.0, 40.0),
        ];
        let order = spatial_reading_order(&items, f64::NAN);
        assert_eq!(order.len(), 2);
        let cues = compute_spatial_cues(&items, &order, [f64::NAN, -10.0], "en");
        assert_eq!(cues.len(), 2);
        assert_eq!(cues[0].relative_position, "center");
    }

    #[test]
    fn polite_live_region_assigns_distinct_node_ids_expires_after_ttl_and_preserves_status_role() -> Result<(), &'static str> {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();

        let run_live =
            |time_secs: f64, ann: Option<&UiLiveAnnouncement>| -> Option<(egui::accesskit::NodeId, egui::accesskit::Node, std::time::Duration)> {
                let raw = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(400.0, 200.0))),
                    time: Some(time_secs),
                    ..Default::default()
                };
                let mut out = ctx.run_ui(raw, |ui| {
                    emit_polite_live_region(ui, "canvas_primary", "Canvas status", ann);
                });
                out.textures_delta.clear();
                let repaint_after = out.viewport_output.values().next().map_or(std::time::Duration::MAX, |vp| vp.repaint_delay);
                let ak = out.platform_output.accesskit_update?;
                let (node_id, node) = ak.nodes.into_iter().find(|(_, n)| n.role() == egui::accesskit::Role::Status)?;
                Some((node_id, node, repaint_after))
            };

        let mut queue = LiveRegionQueue::default();
        queue.push_polite("canvas", "Panel nudged right", None);
        let first_ann = queue.latest().cloned();

        // First announcement at t=1.0s: Live::Polite, Role::Status, repaint scheduled <= 3.0s.
        let (id1, node1, repaint1) = run_live(1.0, first_ann.as_ref()).ok_or("expected Status live region node for first announcement")?;
        assert_eq!(node1.role(), egui::accesskit::Role::Status);
        assert_eq!(node1.live(), Some(egui::accesskit::Live::Polite));
        assert_eq!(node1.label(), Some("Panel nudged right"));
        assert!(repaint1 <= std::time::Duration::from_millis(3000));

        // Still live at t=3.5s (2.5s elapsed < 3.0s TTL) with remaining repaint scheduled (~0.5s).
        let (id1_still, node1_still, repaint_mid) = run_live(3.5, first_ann.as_ref()).ok_or("expected Status live region node while within TTL")?;
        assert_eq!(id1_still, id1);
        assert_eq!(node1_still.live(), Some(egui::accesskit::Live::Polite));
        assert!(repaint_mid <= std::time::Duration::from_millis(600));

        // Expired at t=4.0s (3.0s elapsed >= 3.0s TTL): transitions cleanly to Live::Off with Role::Status.
        let (_id_expired, node_expired, _) = run_live(4.0, first_ann.as_ref()).ok_or("expected Status live region node after TTL expiry")?;
        assert_eq!(node_expired.role(), egui::accesskit::Role::Status);
        assert_eq!(node_expired.live(), Some(egui::accesskit::Live::Off));
        assert_eq!(node_expired.label(), Some("Canvas status"));

        // Second consecutive identical announcement at t=4.5s gets a distinct AccessKit node ID.
        queue.push_polite("canvas", "Panel nudged right", None);
        let second_ann = queue.latest().cloned();
        let (id2, node2, _) = run_live(4.5, second_ann.as_ref()).ok_or("expected Status live region node for second identical announcement")?;
        assert_ne!(id1, id2, "identical consecutive announcements must emit distinct AccessKit node IDs");
        assert_eq!(node2.role(), egui::accesskit::Role::Status);
        assert_eq!(node2.live(), Some(egui::accesskit::Live::Polite));
        assert_eq!(node2.label(), Some("Panel nudged right"));
        Ok(())
    }
}
