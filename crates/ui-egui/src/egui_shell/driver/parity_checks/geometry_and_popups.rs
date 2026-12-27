//! Popup geometry, anchor proximity, containment, dead-space, and two-frame stability checks.

use curvebook_math::SafeClamp;
use egui::{Pos2, Rect};

use crate::egui_shell::{FrameInspectMeta, FrameInspectNodeMeta};
use crate::inspect::{ParityViolation, ZLayer};

use super::accessibility_and_controls::rect_contains_with_tol;
use super::text_and_ellipsis::RenderedTextRun;

pub(super) fn rects_intersect_beyond(a: Rect, b: Rect, tol: f32) -> bool {
    let inter = a.intersect(b);
    inter.width() > tol && inter.height() > tol
}

const POPUP_WIDTH_BLOAT_PAD_PT: f32 = 96.0;
const POPUP_WIDTH_BLOAT_FLOOR_PT: f32 = 180.0;
const POPUP_BOTTOM_DEAD_SPACE_MAX_PT: f32 = 24.0;
const POPUP_NEEDLESS_ELLIPSIS_VIEWPORT_MARGIN_PT: f32 = 48.0;
const POPUP_ROW_WIDTH_TOL_PT: f32 = 2.0;
const POPUP_CHILD_CONTAINMENT_TOL_PT: f32 = 2.0;
const POPUP_ANCHOR_VERTICAL_MAX_GAP_PT: f32 = 12.0;
const POPUP_TWO_FRAME_STABILITY_TOL_PT: f32 = 0.5;

fn point_to_rect_dist_sq(p: Pos2, r: Rect) -> f32 {
    let cx = p.x.clamp_or_lo(r.left(), r.right());
    let cy = p.y.clamp_or_lo(r.top(), r.bottom());
    let dx = p.x - cx;
    let dy = p.y - cy;
    dx * dx + dy * dy
}

fn parse_menu_anchor_rect(menu: &FrameInspectNodeMeta, meta: &FrameInspectMeta) -> Option<Rect> {
    if let Some(arr) = menu.value.as_ref().and_then(|v| v.get("anchor_rect")).and_then(serde_json::Value::as_array)
        && arr.len() == 4
    {
        #[allow(clippy::cast_possible_truncation)]
        let vals: Option<[f32; 4]> =
            (|| Some([arr.first()?.as_f64()? as f32, arr.get(1)?.as_f64()? as f32, arr.get(2)?.as_f64()? as f32, arr.get(3)?.as_f64()? as f32]))();
        if let Some([x0, y0, x1, y1]) = vals {
            let rect = Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
            if rect.is_positive() {
                return Some(rect);
            }
        }
    }
    if menu.z_layer != ZLayer::DropdownMenu {
        return None;
    }
    let trigger_id = if menu.widget_id == "toolbar.search_dropdown" { "toolbar.search_input" } else { menu.widget_id.strip_prefix("popup.")? };
    let trigger = meta.find_by_widget_id(trigger_id)?;
    (trigger.z_layer == ZLayer::Workspace && trigger.clipped_rect.is_positive()).then_some(trigger.clipped_rect)
}

fn partition_menu_children<'a>(menus: &[&'a FrameInspectNodeMeta], meta: &'a FrameInspectMeta) -> Vec<Vec<&'a FrameInspectNodeMeta>> {
    let mut grouped: Vec<Vec<&'a FrameInspectNodeMeta>> = vec![Vec::new(); menus.len()];
    for entry in &meta.entries {
        if entry.role == "menu" || !matches!(entry.z_layer, ZLayer::DropdownMenu | ZLayer::ContextMenu) || !entry.clipped_rect.is_positive() {
            continue;
        }
        let same_layer: Vec<usize> =
            menus.iter().enumerate().filter(|(_, m)| m.z_layer == entry.z_layer && m.egui_id != entry.egui_id).map(|(i, _)| i).collect();
        let owner = match same_layer.as_slice() {
            [] => None,
            [only] => Some(*only),
            many => {
                let center = entry.clipped_rect.center();
                many.iter().copied().find(|&idx| menus.get(idx).is_some_and(|m| m.unclipped_rect.expand(2.0).contains(center))).or_else(|| {
                    many.iter().copied().min_by(|&a, &b| {
                        let da = menus.get(a).map_or(f32::INFINITY, |m| point_to_rect_dist_sq(center, m.unclipped_rect));
                        let db = menus.get(b).map_or(f32::INFINITY, |m| point_to_rect_dist_sq(center, m.unclipped_rect));
                        da.total_cmp(&db)
                    })
                })
            }
        };
        if let Some(idx) = owner
            && let Some(bucket) = grouped.get_mut(idx)
        {
            bucket.push(entry);
        }
    }
    grouped
}

fn max_popup_text_width(
    menu_idx: usize,
    menus: &[&FrameInspectNodeMeta],
    children: &[&FrameInspectNodeMeta],
    text_runs: &[RenderedTextRun],
) -> Option<f32> {
    let menu = *menus.get(menu_idx)?;
    let popup_rect = menu.unclipped_rect;
    let menu_runs: Vec<&RenderedTextRun> = text_runs
        .iter()
        .filter(|run| {
            let center = run.text_rect.center();
            if !popup_rect.expand(2.0).contains(center) {
                return false;
            }
            !menus.iter().enumerate().any(|(other_idx, other)| {
                other_idx != menu_idx
                    && other.z_layer == menu.z_layer
                    && other.unclipped_rect.contains(center)
                    && !other.unclipped_rect.contains_rect(popup_rect)
            })
        })
        .collect();
    if menu_runs.is_empty() {
        return None;
    }
    let mut max_w = 0.0_f32;
    let mut matched = vec![false; menu_runs.len()];
    for child in children {
        let mut row_text_w = 0.0_f32;
        for (ri, run) in menu_runs.iter().enumerate() {
            if child.clipped_rect.expand(2.0).contains(run.text_rect.center()) {
                row_text_w += run.text_rect.width();
                if let Some(flag) = matched.get_mut(ri) {
                    *flag = true;
                }
            }
        }
        max_w = max_w.max(row_text_w);
    }
    for (ri, run) in menu_runs.iter().enumerate() {
        if !matched.get(ri).copied().unwrap_or(false) {
            max_w = max_w.max(run.text_rect.width());
        }
    }
    Some(max_w)
}

fn check_single_popup_geometry(
    menu_idx: usize,
    menus: &[&FrameInspectNodeMeta],
    children: &[&FrameInspectNodeMeta],
    meta: &FrameInspectMeta,
    text_runs: &[RenderedTextRun],
    viewport_rect: Rect,
    violations: &mut Vec<ParityViolation>,
) {
    let Some(&menu) = menus.get(menu_idx) else {
        return;
    };
    let popup_rect = menu.unclipped_rect;

    // 1a. No runaway width bloat: popup_w <= max(max_child_text_w + 96.0, 180.0).
    if let Some(max_child_text_w) = max_popup_text_width(menu_idx, menus, children, text_runs) {
        let max_allowed_w = (max_child_text_w + POPUP_WIDTH_BLOAT_PAD_PT).max(POPUP_WIDTH_BLOAT_FLOOR_PT);
        if popup_rect.width() > max_allowed_w + 0.5 {
            violations.push(ParityViolation {
                widget_id: menu.widget_id.clone(),
                check: String::from("popup_width_bloat"),
                detail: format!(
                    "popup `{}` width {:.1} pt exceeds max(max_child_text_w {:.1} + {:.0}, {:.0}) = {:.1} pt",
                    menu.widget_id,
                    popup_rect.width(),
                    max_child_text_w,
                    POPUP_WIDTH_BLOAT_PAD_PT,
                    POPUP_WIDTH_BLOAT_FLOOR_PT,
                    max_allowed_w,
                ),
            });
        }
    }

    // 1b. No bottom dead space > 24.0 pt.
    if !children.is_empty() {
        let last_bottom = children.iter().map(|c| c.clipped_rect.bottom()).fold(f32::NEG_INFINITY, f32::max);
        let dead_space = popup_rect.bottom() - last_bottom;
        if dead_space > POPUP_BOTTOM_DEAD_SPACE_MAX_PT {
            violations.push(ParityViolation {
                widget_id: menu.widget_id.clone(),
                check: String::from("popup_bottom_dead_space"),
                detail: format!(
                    "popup `{}` has {:.1} pt bottom dead space below last item (max {:.1} pt)",
                    menu.widget_id, dead_space, POPUP_BOTTOM_DEAD_SPACE_MAX_PT,
                ),
            });
        }
    }

    // 2. No needless item ellipsization when viewport width permits wider popup.
    if viewport_rect.is_positive() && popup_rect.width() < viewport_rect.width() - POPUP_NEEDLESS_ELLIPSIS_VIEWPORT_MARGIN_PT {
        for child in children {
            if child.ellipsized {
                violations.push(ParityViolation {
                    widget_id: child.widget_id.clone(),
                    check: String::from("popup_needless_ellipsis"),
                    detail: format!(
                        "popup `{}` item `{}` (`{}`) ellipsized at popup_w {:.1} pt < viewport_w {:.1} - {:.0} pt",
                        menu.widget_id,
                        child.widget_id,
                        child.label,
                        popup_rect.width(),
                        viewport_rect.width(),
                        POPUP_NEEDLESS_ELLIPSIS_VIEWPORT_MARGIN_PT,
                    ),
                });
            }
        }
    }

    // 3. Child-in-container containment & uniform visual row widths (+/- 2 pt).
    // Multi-column horizontal rows (such as an inline colour-swatch strip) are grouped by
    // their shared vertical band so the combined row span is checked against sibling rows.
    let mut row_bands: Vec<(f32, f32, f32)> = Vec::new();
    for child in children {
        if !rect_contains_with_tol(popup_rect, child.clipped_rect, POPUP_CHILD_CONTAINMENT_TOL_PT) {
            violations.push(ParityViolation {
                widget_id: child.widget_id.clone(),
                check: String::from("popup_child_containment"),
                detail: format!(
                    "popup item `{}` ({:?}) extends outside container `{}` ({:?})",
                    child.widget_id, child.clipped_rect, menu.widget_id, popup_rect,
                ),
            });
        }
        let r = child.unclipped_rect;
        if r.width() > 0.0 {
            let cy = r.center().y;
            if let Some((_, min_x, max_x)) = row_bands.iter_mut().find(|(band_y, _, _)| (*band_y - cy).abs() <= 2.0) {
                *min_x = min_x.min(r.left());
                *max_x = max_x.max(r.right());
            } else {
                row_bands.push((cy, r.left(), r.right()));
            }
        }
    }
    let mut min_row_w = f32::INFINITY;
    let mut max_row_w = 0.0_f32;
    for (_, min_x, max_x) in &row_bands {
        let rw = (*max_x - *min_x).max(0.0);
        min_row_w = min_row_w.min(rw);
        max_row_w = max_row_w.max(rw);
    }
    if row_bands.len() >= 2 && (max_row_w - min_row_w) > POPUP_ROW_WIDTH_TOL_PT {
        violations.push(ParityViolation {
            widget_id: menu.widget_id.clone(),
            check: String::from("popup_uniform_row_width"),
            detail: format!(
                "popup `{}` child row widths span {:.1}..{:.1} pt (spread {:.1} pt > {:.1} pt)",
                menu.widget_id,
                min_row_w,
                max_row_w,
                max_row_w - min_row_w,
                POPUP_ROW_WIDTH_TOL_PT,
            ),
        });
    }

    // 4. Viewport containment & trigger-anchor attachment.
    if viewport_rect.is_positive() && !rect_contains_with_tol(viewport_rect, popup_rect, 1.5) {
        violations.push(ParityViolation {
            widget_id: menu.widget_id.clone(),
            check: String::from("popup_viewport_containment"),
            detail: format!("popup `{}` unclipped rect {:?} overflows viewport {:?}", menu.widget_id, popup_rect, viewport_rect),
        });
    }
    if let Some(anchor) = parse_menu_anchor_rect(menu, meta) {
        let v_gap = if popup_rect.top() >= anchor.bottom() {
            popup_rect.top() - anchor.bottom()
        } else if popup_rect.bottom() <= anchor.top() {
            anchor.top() - popup_rect.bottom()
        } else {
            0.0
        };
        if v_gap > POPUP_ANCHOR_VERTICAL_MAX_GAP_PT {
            violations.push(ParityViolation {
                widget_id: menu.widget_id.clone(),
                check: String::from("popup_anchor_vertical_attachment"),
                detail: format!(
                    "dropdown `{}` sits {:.1} pt vertically from trigger anchor {:?} (max {:.1} pt)",
                    menu.widget_id, v_gap, anchor, POPUP_ANCHOR_VERTICAL_MAX_GAP_PT,
                ),
            });
        }
        let h_overlap = popup_rect.right().min(anchor.right()) - popup_rect.left().max(anchor.left());
        if h_overlap < -0.5 {
            violations.push(ParityViolation {
                widget_id: menu.widget_id.clone(),
                check: String::from("popup_anchor_horizontal_overlap"),
                detail: format!("dropdown `{}` ({:?}) does not horizontally overlap its trigger anchor {:?}", menu.widget_id, popup_rect, anchor,),
            });
        }
    }
}

/// Enforce the generic `R20.16` popup geometry invariants across every recorded `role == "menu"`
/// node on [`ZLayer::DropdownMenu`] or [`ZLayer::ContextMenu`]:
/// 1. No runaway width bloat (`popup_w <= max(max_child_text_w + 96, 180)`) or bottom dead space (`> 24 pt`).
/// 2. No needless child ellipsization while `popup_w < viewport_w - 48 pt`.
/// 3. Child-in-container containment and uniform row widths (`±2 pt`).
/// 4. Viewport containment and trigger-anchor vertical (`<= 12 pt`) / horizontal overlap attachment.
#[must_use]
pub fn check_popup_geometry_invariants(meta: &FrameInspectMeta, text_runs: &[RenderedTextRun], viewport_rect: Rect) -> Vec<ParityViolation> {
    let menus: Vec<&FrameInspectNodeMeta> = meta
        .entries
        .iter()
        .filter(|e| e.role == "menu" && matches!(e.z_layer, ZLayer::DropdownMenu | ZLayer::ContextMenu) && e.unclipped_rect.is_positive())
        .collect();
    if menus.is_empty() {
        return Vec::new();
    }
    let grouped = partition_menu_children(&menus, meta);
    let mut violations = Vec::new();
    for (idx, children) in grouped.iter().enumerate() {
        check_single_popup_geometry(idx, &menus, children, meta, text_runs, viewport_rect, &mut violations);
    }
    violations
}

/// Verify two-frame popup rect stability (`|rect_frame1 - rect_frame2| <= 0.5 pt` on all four edges) (`R20.16` #5).
#[must_use]
pub fn check_popup_two_frame_stability(widget_id: &str, frame1: Rect, frame2: Rect) -> Option<ParityViolation> {
    let dx0 = (frame1.min.x - frame2.min.x).abs();
    let dy0 = (frame1.min.y - frame2.min.y).abs();
    let dx1 = (frame1.max.x - frame2.max.x).abs();
    let dy1 = (frame1.max.y - frame2.max.y).abs();
    let max_delta = dx0.max(dy0).max(dx1).max(dy1);
    (max_delta > POPUP_TWO_FRAME_STABILITY_TOL_PT).then(|| ParityViolation {
        widget_id: widget_id.to_owned(),
        check: String::from("popup_two_frame_stability"),
        detail: format!(
            "popup `{widget_id}` shifted by {max_delta:.2} pt between Frame 1 ({frame1:?}) and Frame 2 ({frame2:?}) (max {:.1} pt)",
            POPUP_TWO_FRAME_STABILITY_TOL_PT,
        ),
    })
}
