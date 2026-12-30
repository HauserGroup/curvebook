//! AccessKit interactive-node, scrollbar non-overlap, WCAG 2.5.8 target size,
//! clickable partial non-overlap, single-primary-per-region, and duplicate-control parity checks.

use curvebook_math::SafeClamp;
use egui::accesskit::{Node as AccessKitNode, NodeId as AccessKitNodeId, Role as AccessKitRole};
use egui::{Pos2, Rect};

use crate::egui_shell::{ActionRank, FrameInspectMeta, FrameInspectNodeMeta, LayoutMetrics};
use crate::inspect::{ParityViolation, ZLayer};

use super::geometry_and_popups::rects_intersect_beyond;
use super::layout_and_split::{ShellRegion, classify_entry_region};
use super::text_and_ellipsis::{accesskit_accessible_name, accesskit_rect_to_egui};

const SCROLLBAR_OVERLAP_TOLERANCE_PT: f32 = 0.5;
const INTERACTIVE_OVERLAP_TOL_PT: f32 = 1.0;
const WCAG_258_TARGET_MIN_PT: f32 = 24.0;
const WCAG_258_FLOAT_TOL_PT: f32 = 0.5;

const fn is_interactive_accesskit_role(role: AccessKitRole) -> bool {
    matches!(
        role,
        AccessKitRole::Button
            | AccessKitRole::DefaultButton
            | AccessKitRole::CheckBox
            | AccessKitRole::RadioButton
            | AccessKitRole::TextInput
            | AccessKitRole::MultilineTextInput
            | AccessKitRole::SearchInput
            | AccessKitRole::ComboBox
            | AccessKitRole::Slider
            | AccessKitRole::SpinButton
            | AccessKitRole::Switch
            | AccessKitRole::Tab
            | AccessKitRole::MenuItem
            | AccessKitRole::MenuListOption
            | AccessKitRole::Link
            | AccessKitRole::TreeItem
            | AccessKitRole::ListBoxOption
            | AccessKitRole::DisclosureTriangle
    )
}

const fn is_scrollbar_overlap_candidate_role(role: AccessKitRole) -> bool {
    is_interactive_accesskit_role(role)
        || matches!(
            role,
            AccessKitRole::Label | AccessKitRole::Cell | AccessKitRole::RowHeader | AccessKitRole::ColumnHeader | AccessKitRole::ListItem
        )
}

/// Visible AccessKit node geometry used to verify [`AccessKitRole::ScrollBar`] non-overlap.
#[derive(Debug, Clone, PartialEq)]
pub struct AccessKitRoleBounds {
    pub id: AccessKitNodeId,
    pub role: AccessKitRole,
    pub label: String,
    pub rect: Rect,
}

fn collect_accesskit_subtree(
    node_map: &std::collections::HashMap<AccessKitNodeId, &AccessKitNode>,
    seed_ids: Vec<AccessKitNodeId>,
) -> std::collections::HashSet<AccessKitNodeId> {
    let mut set: std::collections::HashSet<AccessKitNodeId> = seed_ids.iter().copied().collect();
    let mut queue = seed_ids;
    while let Some(cur) = queue.pop() {
        if let Some(node) = node_map.get(&cur) {
            for &child in node.children() {
                if set.insert(child) {
                    queue.push(child);
                }
            }
        }
    }
    set
}

/// Assert zero [`AccessKitRole::ScrollBar`] intersections with interactive controls, rows, or labels,
/// isolating foreground modal (`ZLayer::ModalDialog`+), dropdown/context popup (`ZLayer::DropdownMenu`+),
/// and floating tooltip (`AccessKitRole::Tooltip` / `ZLayer::Tooltip`) layers from occluded workspace layers behind them.
#[must_use]
pub fn check_accesskit_scrollbar_non_overlap_with_meta(nodes: &[(AccessKitNodeId, AccessKitNode)], meta: &FrameInspectMeta) -> Vec<ParityViolation> {
    let has_modal = meta.entries.iter().any(|e| matches!(e.z_layer, ZLayer::ModalBackdrop | ZLayer::ModalDialog | ZLayer::ModalDropdown));
    let has_popup = meta.entries.iter().any(|e| matches!(e.z_layer, ZLayer::DropdownMenu | ZLayer::ContextMenu));
    let has_tooltip_meta = meta.entries.iter().any(|e| e.z_layer == ZLayer::Tooltip);
    if !has_modal && !has_popup && !has_tooltip_meta {
        return check_accesskit_scrollbar_non_overlap(nodes);
    }

    let dialog_rects: Vec<Rect> = meta
        .entries
        .iter()
        .filter(|e| matches!(e.z_layer, ZLayer::ModalDialog | ZLayer::ModalDropdown) && e.clipped_rect.is_positive())
        .map(|e| e.clipped_rect)
        .collect();
    let popup_rects: Vec<Rect> = meta
        .entries
        .iter()
        .filter(|e| {
            matches!(e.z_layer, ZLayer::DropdownMenu | ZLayer::ContextMenu)
                && matches!(e.role.as_str(), "menu" | "listbox")
                && e.clipped_rect.is_positive()
        })
        .map(|e| e.clipped_rect)
        .collect();

    let node_map: std::collections::HashMap<AccessKitNodeId, &AccessKitNode> = nodes.iter().map(|(id, n)| (*id, n)).collect();
    let mut parent_of: std::collections::HashMap<AccessKitNodeId, AccessKitNodeId> = std::collections::HashMap::with_capacity(nodes.len());
    for (pid, node) in nodes {
        for &cid in node.children() {
            parent_of.insert(cid, *pid);
        }
    }
    let area_container_of = |mut cur: AccessKitNodeId| -> Option<AccessKitNodeId> {
        let mut hops = 0usize;
        while let Some(&parent) = parent_of.get(&cur) {
            hops += 1;
            if hops > nodes.len() {
                return None;
            }
            if node_map.get(&parent).is_some_and(|n| n.role() == AccessKitRole::Window) || !parent_of.contains_key(&parent) {
                return Some(cur);
            }
            cur = parent;
        }
        None
    };
    let mut modal_seeds: Vec<AccessKitNodeId> = meta
        .entries
        .iter()
        .filter(|e| matches!(e.z_layer, ZLayer::ModalBackdrop | ZLayer::ModalDialog | ZLayer::ModalDropdown))
        .map(|e| e.accesskit_id)
        .collect();
    let mut tooltip_seeds: Vec<AccessKitNodeId> = meta.entries.iter().filter(|e| e.z_layer == ZLayer::Tooltip).map(|e| e.accesskit_id).collect();
    for (id, node) in nodes {
        match node.role() {
            AccessKitRole::Dialog => modal_seeds.push(*id),
            AccessKitRole::Tooltip => tooltip_seeds.push(*id),
            _ => {}
        }
    }
    let modal_subtree_ids = collect_accesskit_subtree(&node_map, modal_seeds);
    let tooltip_subtree_ids = collect_accesskit_subtree(&node_map, tooltip_seeds);

    let popup_seeds: Vec<AccessKitNodeId> =
        meta.entries.iter().filter(|e| matches!(e.z_layer, ZLayer::DropdownMenu | ZLayer::ContextMenu)).map(|e| e.accesskit_id).collect();
    let popup_containers: std::collections::HashSet<AccessKitNodeId> = popup_seeds.iter().filter_map(|&id| area_container_of(id)).collect();
    let workspace_containers: std::collections::HashSet<AccessKitNodeId> =
        meta.entries.iter().filter(|e| e.z_layer == ZLayer::Workspace).filter_map(|e| area_container_of(e.accesskit_id)).collect();
    let popup_subtree_ids = collect_accesskit_subtree(&node_map, popup_seeds);

    let is_rtl = meta.locale.as_deref().is_some_and(crate::i18n::is_rtl_locale);
    let is_popup_edge_scrollbar = |popup: Rect, sb: Rect| -> bool {
        if !popup.expand(0.5).contains_rect(sb) {
            return false;
        }
        if sb.height() >= sb.width() {
            if is_rtl { (sb.left() - popup.left()).abs() <= 16.0 } else { (popup.right() - sb.right()).abs() <= 16.0 }
        } else {
            (popup.bottom() - sb.bottom()).abs() <= 16.0
        }
    };

    let mut tooltip_items = Vec::new();
    let mut modal_items = Vec::new();
    let mut popup_items = Vec::new();
    let mut background_items = Vec::new();
    for (id, node) in nodes {
        if node.is_hidden() {
            continue;
        }
        let Some(bounds) = node.bounds() else {
            continue;
        };
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            continue;
        }
        let rect = accesskit_rect_to_egui(bounds);
        let item = AccessKitRoleBounds { id: *id, role: node.role(), label: accesskit_accessible_name(node).unwrap_or("<unnamed>").to_owned(), rect };
        let meta_entry = meta.find_by_accesskit_id(*id);
        if tooltip_subtree_ids.contains(id) || meta_entry.is_some_and(|e| e.z_layer == ZLayer::Tooltip) {
            tooltip_items.push(item);
            continue;
        }
        let sb_container = (item.role == AccessKitRole::ScrollBar).then(|| area_container_of(*id)).flatten();
        let workspace_only_sb = sb_container.is_some_and(|c| workspace_containers.contains(&c) && !popup_containers.contains(&c));
        let popup_owned_sb = sb_container.is_some_and(|c| popup_containers.contains(&c) && !workspace_containers.contains(&c));

        let in_popup = popup_subtree_ids.contains(id)
            || meta_entry.is_some_and(|e| matches!(e.z_layer, ZLayer::DropdownMenu | ZLayer::ContextMenu))
            || popup_owned_sb
            || (meta_entry.is_none()
                && !workspace_only_sb
                && item.role != AccessKitRole::Label
                && !node.is_disabled()
                && popup_rects
                    .iter()
                    .any(|&r| r.expand(4.0).contains_rect(rect) && (item.role != AccessKitRole::ScrollBar || is_popup_edge_scrollbar(r, rect))));

        let in_modal = !in_popup
            && (modal_subtree_ids.contains(id)
                || meta_entry.is_some_and(|e| matches!(e.z_layer, ZLayer::ModalBackdrop | ZLayer::ModalDialog | ZLayer::ModalDropdown))
                || (meta_entry.is_none()
                    && !workspace_only_sb
                    && item.role != AccessKitRole::Label
                    && !node.is_disabled()
                    && dialog_rects
                        .iter()
                        .any(|&r| r.expand(4.0).contains_rect(rect) && (item.role != AccessKitRole::ScrollBar || is_popup_edge_scrollbar(r, rect)))));

        if in_popup {
            popup_items.push(item);
        } else if in_modal {
            modal_items.push(item);
        } else if !dialog_rects.iter().any(|r| r.contains(item.rect.center())) && !popup_rects.iter().any(|r| r.contains(item.rect.center())) {
            background_items.push(item);
        }
    }

    let mut violations = check_role_bounds_scrollbar_non_overlap(&tooltip_items);
    violations.extend(check_role_bounds_scrollbar_non_overlap(&modal_items));
    violations.extend(check_role_bounds_scrollbar_non_overlap(&popup_items));
    violations.extend(check_role_bounds_scrollbar_non_overlap(&background_items));
    violations
}

/// Assert zero [`AccessKitRole::ScrollBar`] intersections with interactive controls, rows, or labels,
/// isolating floating [`AccessKitRole::Tooltip`] subtrees from underlying scrollbars.
#[must_use]
pub fn check_accesskit_scrollbar_non_overlap(nodes: &[(AccessKitNodeId, AccessKitNode)]) -> Vec<ParityViolation> {
    let node_map: std::collections::HashMap<AccessKitNodeId, &AccessKitNode> = nodes.iter().map(|(id, n)| (*id, n)).collect();
    let tooltip_seeds: Vec<AccessKitNodeId> = nodes.iter().filter(|(_, node)| node.role() == AccessKitRole::Tooltip).map(|(id, _)| *id).collect();
    let tooltip_subtree_ids = collect_accesskit_subtree(&node_map, tooltip_seeds);

    let mut tooltip_items = Vec::new();
    let mut workspace_items = Vec::new();
    for (id, node) in nodes {
        if node.is_hidden() {
            continue;
        }
        let Some(bounds) = node.bounds() else {
            continue;
        };
        if bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            continue;
        }
        let item = AccessKitRoleBounds {
            id: *id,
            role: node.role(),
            label: accesskit_accessible_name(node).unwrap_or("<unnamed>").to_owned(),
            rect: accesskit_rect_to_egui(bounds),
        };
        if tooltip_subtree_ids.contains(id) {
            tooltip_items.push(item);
        } else {
            workspace_items.push(item);
        }
    }
    let mut violations = check_role_bounds_scrollbar_non_overlap(&tooltip_items);
    violations.extend(check_role_bounds_scrollbar_non_overlap(&workspace_items));
    violations
}

/// Shared [`AccessKitRole::ScrollBar`] non-overlap check operating on extracted logical-point bounds.
#[must_use]
pub fn check_role_bounds_scrollbar_non_overlap(nodes: &[AccessKitRoleBounds]) -> Vec<ParityViolation> {
    let scrollbars: Vec<&AccessKitRoleBounds> =
        nodes.iter().filter(|item| item.role == AccessKitRole::ScrollBar && item.rect.width() > 0.0 && item.rect.height() > 0.0).collect();

    if scrollbars.is_empty() {
        return Vec::new();
    }

    let mut violations = Vec::new();
    for sb in &scrollbars {
        for ctrl in nodes {
            if ctrl.id == sb.id || !is_scrollbar_overlap_candidate_role(ctrl.role) || ctrl.rect.width() <= 0.0 || ctrl.rect.height() <= 0.0 {
                continue;
            }
            if rects_intersect_beyond(sb.rect, ctrl.rect, SCROLLBAR_OVERLAP_TOLERANCE_PT) {
                violations.push(ParityViolation {
                    widget_id: format!("accesskit:{:?}", ctrl.id),
                    check: String::from("scrollbar_overlap"),
                    detail: format!("Role::ScrollBar ({:?}) overlaps {:?} `{}` ({:?})", sb.rect, ctrl.role, ctrl.label, ctrl.rect),
                });
            }
        }
    }
    violations
}

pub(super) fn is_clickable_meta_role(role: &str) -> bool {
    matches!(
        role.to_ascii_lowercase().as_str(),
        "button"
            | "textbox"
            | "textinput"
            | "searchbox"
            | "radio"
            | "radiobutton"
            | "tab"
            | "menuitem"
            | "checkbox"
            | "treeitem"
            | "option"
            | "spinbutton"
            | "combobox"
            | "slider"
            | "link"
            | "gridcell"
            | "splitter"
    )
}

fn is_target_size_exempt_entry(entry: &FrameInspectNodeMeta) -> bool {
    if matches!(entry.role.to_ascii_lowercase().as_str(), "gridcell" | "splitter") {
        return true;
    }
    if is_canvas_manipulation_handle(entry.widget_id.as_str()) {
        return true;
    }
    is_compact_toolbar_split_chevron(entry)
}

/// Narrow WCAG 2.2 SC 2.5.8 **Equivalent** exception strictly for compact `16 × 36 pt` Mode 2
/// paired split-button chevrons inside the Tier-2 Uniform 2×N Swiss Grid toolbar (`V7.6`, `R36.3`).
///
/// The same dropdown menu is reachable via right-click on the adjacent `28 × 36 pt` primary half,
/// `Alt+Down` keyboard activation, the Tier-1 menu bar, and the `Ctrl+K` command palette. Any
/// split chevron narrower than `15.5 pt` or shorter than `27.5 pt` still fails the gate.
fn is_compact_toolbar_split_chevron(entry: &FrameInspectNodeMeta) -> bool {
    let id = entry.widget_id.as_str();
    let is_split_trigger =
        id.starts_with("toolbar.") && (id.ends_with(".options") || matches!(id, "toolbar.paste_special" | "toolbar.graph_options"));
    is_split_trigger && entry.unclipped_rect.width() >= 15.5 && entry.unclipped_rect.height() >= 27.5
}

fn is_canvas_manipulation_handle(id: &str) -> bool {
    id.starts_with("canvas.image.handle.")
        || id.starts_with("canvas.line.handle.")
        || (id.starts_with("canvas.layout_panel.") && id.contains(".resize_"))
}

fn is_canvas_scene_overlay(entry: &FrameInspectNodeMeta) -> bool {
    entry.z_layer == ZLayer::FloatingOverlay && entry.widget_id.starts_with("canvas.")
}

pub(super) fn rect_contains_with_tol(outer: Rect, inner: Rect, tol: f32) -> bool {
    inner.left() >= outer.left() - tol
        && inner.right() <= outer.right() + tol
        && inner.top() >= outer.top() - tol
        && inner.bottom() <= outer.bottom() + tol
}

fn is_scroll_edge_clipped_slice(entry: &FrameInspectNodeMeta, min_pt: f32) -> bool {
    let thresh = min_pt - WCAG_258_FLOAT_TOL_PT;
    let unclipped_ok = entry.unclipped_rect.width() >= thresh && entry.unclipped_rect.height() >= thresh;
    let clipped_smaller = entry.clipped_rect.width() + WCAG_258_FLOAT_TOL_PT < entry.unclipped_rect.width()
        || entry.clipped_rect.height() + WCAG_258_FLOAT_TOL_PT < entry.unclipped_rect.height();
    unclipped_ok && clipped_smaller
}

fn circle_intersects_rect(center: Pos2, radius: f32, rect: Rect) -> bool {
    let closest_x = center.x.clamp_or_lo(rect.left(), rect.right());
    let closest_y = center.y.clamp_or_lo(rect.top(), rect.bottom());
    let dx = center.x - closest_x;
    let dy = center.y - closest_y;
    dx * dx + dy * dy < radius * radius
}

/// Assert that no two enabled clickable controls on the same [`ZLayer`] partially overlap
/// (`> 1.0 x 1.0 pt`), while allowing nested parent/child containment (`F4.1`).
#[must_use]
pub fn check_clickable_partial_non_overlap(meta: &FrameInspectMeta) -> Vec<ParityViolation> {
    let modal_active = meta.entries.iter().any(|e| matches!(e.z_layer, ZLayer::ModalBackdrop | ZLayer::ModalDialog | ZLayer::ModalDropdown));
    let active: Vec<&FrameInspectNodeMeta> = meta
        .entries
        .iter()
        .filter(|e| {
            e.enabled
                && e.clipped_rect.is_positive()
                && is_clickable_meta_role(&e.role)
                && (!modal_active || matches!(e.z_layer, ZLayer::ModalDialog | ZLayer::ModalDropdown | ZLayer::ContextMenu))
        })
        .collect();

    let mut violations = Vec::new();
    for i in 0..active.len() {
        let a = active[i];
        for &b in &active[i + 1..] {
            if a.z_layer != b.z_layer || a.egui_id == b.egui_id {
                continue;
            }
            if is_canvas_scene_overlay(a) && is_canvas_scene_overlay(b) {
                continue;
            }
            let ra = a.clipped_rect;
            let rb = b.clipped_rect;
            let inter = ra.intersect(rb);
            if inter.width() <= INTERACTIVE_OVERLAP_TOL_PT || inter.height() <= INTERACTIVE_OVERLAP_TOL_PT {
                continue;
            }
            if rect_contains_with_tol(ra, rb, INTERACTIVE_OVERLAP_TOL_PT) || rect_contains_with_tol(rb, ra, INTERACTIVE_OVERLAP_TOL_PT) {
                continue;
            }
            violations.push(ParityViolation {
                widget_id: a.widget_id.clone(),
                check: String::from("interactive_partial_overlap"),
                detail: format!(
                    "enabled control `{}` ({:?}) partially overlaps `{}` ({:?}) on {:?} by {:.1}x{:.1} pt",
                    a.widget_id,
                    ra,
                    b.widget_id,
                    rb,
                    a.z_layer,
                    inter.width(),
                    inter.height()
                ),
            });
        }
    }
    violations
}

/// Assert WCAG 2.2 SC 2.5.8 Target Size (Minimum) across enabled clickable controls (`F4.2`):
/// every non-exempt control is either `>= 24 x 24 pt` or maintains a `24 pt`-diameter (`12 pt`
/// radius) spacing circle free of neighbouring enabled controls and undersized-target circles.
#[must_use]
pub fn check_wcag_258_target_size(meta: &FrameInspectMeta) -> Vec<ParityViolation> {
    let min_pt = LayoutMetrics::CANONICAL.min_hit_target_pt.max(WCAG_258_TARGET_MIN_PT);
    let thresh = min_pt - WCAG_258_FLOAT_TOL_PT;
    let radius = min_pt * 0.5 - WCAG_258_FLOAT_TOL_PT * 0.5;
    let min_center_dist = min_pt - WCAG_258_FLOAT_TOL_PT;

    let modal_active = meta.entries.iter().any(|e| matches!(e.z_layer, ZLayer::ModalBackdrop | ZLayer::ModalDialog | ZLayer::ModalDropdown));
    let peers: Vec<&FrameInspectNodeMeta> = meta
        .entries
        .iter()
        .filter(|e| {
            e.enabled
                && e.clipped_rect.is_positive()
                && is_clickable_meta_role(&e.role)
                && (!modal_active || matches!(e.z_layer, ZLayer::ModalDialog | ZLayer::ModalDropdown | ZLayer::ContextMenu))
        })
        .collect();

    let mut violations = Vec::new();
    for (i, &a) in peers.iter().enumerate() {
        if is_target_size_exempt_entry(a) || is_scroll_edge_clipped_slice(a, min_pt) {
            continue;
        }
        let ra = a.clipped_rect;
        if ra.width() >= thresh && ra.height() >= thresh {
            continue;
        }
        let ca = ra.center();
        for (j, &b) in peers.iter().enumerate() {
            if i == j || a.z_layer != b.z_layer || a.egui_id == b.egui_id {
                continue;
            }
            let rb = b.clipped_rect;
            if rect_contains_with_tol(rb, ra, INTERACTIVE_OVERLAP_TOL_PT) || rect_contains_with_tol(ra, rb, INTERACTIVE_OVERLAP_TOL_PT) {
                continue;
            }
            if circle_intersects_rect(ca, radius, rb) {
                violations.push(ParityViolation {
                    widget_id: a.widget_id.clone(),
                    check: String::from("wcag_258_target_size"),
                    detail: format!(
                        "undersized control `{}` ({:.1}x{:.1} pt at {:?}) violates WCAG 2.5.8 24pt spacing against `{}` ({:?})",
                        a.widget_id,
                        ra.width(),
                        ra.height(),
                        ra,
                        b.widget_id,
                        rb
                    ),
                });
                break;
            }
            let b_undersized =
                !is_target_size_exempt_entry(b) && !is_scroll_edge_clipped_slice(b, min_pt) && (rb.width() < thresh || rb.height() < thresh);
            if b_undersized && ca.distance(rb.center()) < min_center_dist {
                violations.push(ParityViolation {
                    widget_id: a.widget_id.clone(),
                    check: String::from("wcag_258_target_size"),
                    detail: format!(
                        "undersized controls `{}` ({:.1}x{:.1} pt) and `{}` ({:.1}x{:.1} pt) have centres {:.1} pt apart (< 24 pt)",
                        a.widget_id,
                        ra.width(),
                        ra.height(),
                        b.widget_id,
                        rb.width(),
                        rb.height(),
                        ca.distance(rb.center())
                    ),
                });
                break;
            }
        }
    }
    violations
}

/// Assert that each [`ShellRegion`] exposes at most one enabled [`ActionRank::Primary`] action (`F5.3`).
#[must_use]
pub fn check_single_primary_per_region(meta: &FrameInspectMeta) -> Vec<ParityViolation> {
    let modal_active = meta.entries.iter().any(|e| matches!(e.z_layer, ZLayer::ModalBackdrop | ZLayer::ModalDialog | ZLayer::ModalDropdown));
    let mut primaries_by_region: std::collections::BTreeMap<ShellRegion, Vec<&str>> = std::collections::BTreeMap::new();
    for entry in &meta.entries {
        if !entry.enabled || !entry.clipped_rect.is_positive() || entry.action_rank != Some(ActionRank::Primary) {
            continue;
        }
        if modal_active && !matches!(entry.z_layer, ZLayer::ModalDialog | ZLayer::ModalDropdown | ZLayer::ContextMenu) {
            continue;
        }
        let region = classify_entry_region(entry);
        let list = primaries_by_region.entry(region).or_default();
        if !list.contains(&entry.widget_id.as_str()) {
            list.push(entry.widget_id.as_str());
        }
    }

    let mut violations = Vec::new();
    for (region, ids) in primaries_by_region {
        if ids.len() > 1 {
            violations.push(ParityViolation {
                widget_id: String::from(ids[0]),
                check: String::from("single_primary_action"),
                detail: format!("region {region:?} exposes {} Primary actions (expected <= 1): {ids:?}", ids.len()),
            });
        }
    }
    violations
}

/// Explicitly documented U10 intentional exceptions (`docs/evidence/user-interface.md`, `R27.1` 1b).
///
/// Each entry pairs `(widget_id_or_prefix, command_id, is_prefix, reason)` for a control that
/// intentionally shares a command ID with another visible control on the same workspace surface.
const DUPLICATE_CONTROL_EXEMPTIONS: &[(&str, &str, bool, &str)] = &[
    (
        "result.diagnostic_banner.constraints",
        "ui.editParams.open",
        false,
        "contextual remediation trigger routing directly to parameter constraints on nonlinear identifiability warning (R27.1/R27.2)",
    ),
    (
        "result.ambiguity_callout.constraints",
        "ui.editParams.open",
        false,
        "contextual remediation trigger routing to constraints on non-nonlinear ambiguity callout (R27.1/R27.2)",
    ),
    ("result.failed.edit_params", "ui.editParams.open", false, "inline failure-recovery action next to failed-analysis error message (R27.1/R27.2)"),
    (
        "result.imported.rerun_analysis",
        "ui.analyze.open",
        false,
        "inline remediation action on read-only imported result snapshots to re-run as a CurveBook analysis (R27.1/R27.2)",
    ),
    ("welcome.", "sheet.createData", true, "Welcome Hub archetype onboarding cards alongside the empty-workspace top toolbar (U10)"),
    ("welcome.", "project.open", true, "Welcome Hub Open Project card alongside the empty-workspace top toolbar (U10)"),
    ("welcome.", "ui.import.data.open", true, "Welcome Hub Import Data card alongside the empty-workspace top toolbar (U10)"),
    (
        "split.header.archetype.",
        "ui.table.convertArchetype.open",
        true,
        "split-pane header archetype badge triggers (XY/COL/GRP) that open table format conversion on click (R29.8, U10)",
    ),
    (
        "inspector.table.format_table",
        "ui.table.convertArchetype.open",
        false,
        "Data Inspector Table Format button alongside toolbar Format Table (not consolidated in R27.2-R27.4)",
    ),
    (
        "status.gallery",
        "ui.gallery.toggle",
        false,
        "footer navigation cluster Gallery toggle alongside View menu and Gallery header (R31.4, I4.4, U10)",
    ),
    ("status.kind.", "sheet.select", true, "footer navigation cluster per-kind MRU buttons alongside Navigator (R31.4, I4.4, U10)"),
    ("status.sheet_switcher", "sheet.select", false, "footer navigation cluster permanent sheet selector alongside Navigator (R31.4, I4.4, U10)"),
    ("status.sheet_picker", "sheet.select", false, "footer navigation cluster permanent sheet selector alias alongside Navigator (R31.4, I4.4, U10)"),
];

/// Workspace commands governed by the U10 one-home-per-action duplicate-control gate (`R27.1` 1b).
fn is_u10_guarded_workspace_command(command_id: &str) -> bool {
    matches!(
        command_id,
        "ui.editParams.open"
            | "ui.analyze.open"
            | "ui.export.figure.open"
            | "ui.layout.composer.open"
            | "ui.rulers.toggle"
            | "ui.inspector.open"
            | "sheet.createData"
            | "graph.create"
            | "layout.create"
            | "ui.result.copyMethodsReport"
            | "ui.result.inspectDiagnostics"
            | "edit.undo"
            | "edit.redo"
            | "project.open"
            | "project.save"
            | "ui.import.data.open"
            | "ui.palette.open"
            | "sheet.addFloatingNote"
            | "ui.table.convertArchetype.open"
            | "ui.table.openFormulaBar"
            | "ui.changeGraphType.open"
            | "ui.canvas.applyPreset"
    )
}

fn is_duplicate_control_exempt(widget_id: &str, command_id: &str) -> bool {
    DUPLICATE_CONTROL_EXEMPTIONS
        .iter()
        .any(|&(pattern, cmd, is_prefix, _reason)| cmd == command_id && if is_prefix { widget_id.starts_with(pattern) } else { widget_id == pattern })
}

fn extract_explicit_target_key(value: Option<&serde_json::Value>) -> Option<String> {
    let val = value?;
    if let Some(s) = val.as_str() {
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            return Some(trimmed.to_owned());
        }
    }
    if let Some(obj) = val.as_object() {
        for key in ["sheet_id", "result_sheet_id", "target_sheet_id", "graph_sheet_id", "layout_sheet_id"] {
            if let Some(s) = obj.get(key).and_then(serde_json::Value::as_str) {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_owned());
                }
            }
        }
    }
    None
}

fn duplicate_control_option_key(entry: &FrameInspectNodeMeta, command_id: &str) -> String {
    if command_id == "ui.analyze.open" && entry.widget_id == "toolbar.change_data" {
        return String::from("retarget_data");
    }
    if command_id == "ui.table.openFormulaBar" && entry.widget_id == "inspector.mv.manage_vars" {
        return String::from("manage_vars");
    }
    if command_id == "graph.create"
        && matches!(
            entry.widget_id.as_str(),
            "result.create_pca_biplot"
                | "result.create_dendrogram"
                | "result.graph_result"
                | "result.create_diag_normal_qq"
                | "result.create_diag_residuals"
                | "result.create_diag_abs_residuals"
                | "result.create_diag_actual_vs_pred"
        )
    {
        return entry.widget_id.clone();
    }
    if command_id == "ui.canvas.applyPreset" {
        if let Some(val) = entry.value.as_ref() {
            if let Some(s) = val.as_str() {
                return s.trim().to_ascii_lowercase();
            }
            if let Some(p) = val.as_object().and_then(|o| o.get("preset").or_else(|| o.get("width_mm"))) {
                return p.to_string();
            }
        }
        return entry.label.trim().to_ascii_lowercase();
    }
    if command_id == "ui.analyze.quick" {
        return entry.label.trim().to_ascii_lowercase();
    }
    if matches!(command_id, "transform.run" | "graph.addAnnotation") && entry.widget_id.starts_with("toolbar.") {
        return entry.widget_id.clone();
    }
    String::new()
}

fn duplicate_control_target_key(entry: &FrameInspectNodeMeta, split_active: bool) -> String {
    // Each Multiple-Variables column role chip (`mv_formula.role_badge.<col>`) targets that specific column.
    if entry.widget_id.starts_with("mv_formula.role_badge.") {
        return entry.widget_id.clone();
    }
    if let Some(explicit) = extract_explicit_target_key(entry.value.as_ref()) {
        return explicit;
    }
    // In Split Comparison view, pane-local and pinned-Inspector fallback controls are suppressed
    // whenever the toolbar targets the same sheet, so a surviving split/pinned control acts on
    // a distinct target pane.
    if split_active
        && matches!(
            entry.widget_id.as_str(),
            "result.edit_params"
                | "inspector.results.edit_params"
                | "inspector.graph.export_fig"
                | "inspector.layout.export_fig"
                | "inspector.layout.more_composer"
        )
    {
        return format!("split_or_pinned:{}", entry.widget_id);
    }
    String::from("active")
}

/// Verify U10 one-home-per-action uniqueness on a rendered frame (`R27.1` 1b, `R31.3` `U10`):
///
/// 1. Cross-surface guard (`Navigator`, `CenterStage`, `Inspector`): governed workspace commands
///    appear in one primary non-catalogue home, exempting `toolbar.*` (catalogue band, `I4.4`),
///    menu bar items, footer navigation cluster, modal dialogs, and explicit exemptions.
/// 2. Intra-band toolbar guard: no `command_id` (+ target/option key) may appear more than once
///    across controls inside the captioned-group toolbar band in the same frame.
#[must_use]
pub fn check_duplicate_workspace_controls(meta: &FrameInspectMeta) -> Vec<ParityViolation> {
    let split_active = meta.entries.iter().any(|e| e.widget_id == "split.header.secondary" && e.clipped_rect.is_positive());
    let mut workspace_seen: std::collections::BTreeMap<(String, String, String), Vec<&str>> = std::collections::BTreeMap::new();
    let mut toolbar_seen: std::collections::BTreeMap<(String, String, String), Vec<&str>> = std::collections::BTreeMap::new();

    for entry in &meta.entries {
        if !entry.enabled || !entry.clipped_rect.is_positive() || entry.z_layer != ZLayer::Workspace {
            continue;
        }
        if !is_clickable_meta_role(&entry.role) {
            continue;
        }
        if entry.widget_id.starts_with("menu.")
            || entry.role.eq_ignore_ascii_case("menuitem")
            || matches!(entry.role.as_str(), "gridcell" | "columnheader" | "rowheader" | "tab" | "treeitem")
        {
            continue;
        }
        let Some(cmd) = entry.command_id.as_deref() else {
            continue;
        };
        let target_key = duplicate_control_target_key(entry, split_active);
        let option_key = duplicate_control_option_key(entry, cmd);
        if entry.widget_id.starts_with("toolbar.") {
            let list = toolbar_seen.entry((cmd.to_owned(), target_key, option_key)).or_default();
            if !list.contains(&entry.widget_id.as_str()) {
                list.push(entry.widget_id.as_str());
            }
            continue;
        }
        if !is_u10_guarded_workspace_command(cmd) || is_duplicate_control_exempt(&entry.widget_id, cmd) {
            continue;
        }
        let list = workspace_seen.entry((cmd.to_owned(), target_key, option_key)).or_default();
        if !list.contains(&entry.widget_id.as_str()) {
            list.push(entry.widget_id.as_str());
        }
    }

    let mut violations = Vec::new();
    for ((cmd, target_key, option_key), ids) in workspace_seen {
        if ids.len() > 1 {
            let opt_note = if option_key.is_empty() { String::new() } else { format!(" option=`{option_key}`") };
            violations.push(ParityViolation {
                widget_id: String::from(ids[0]),
                check: String::from("duplicate_workspace_control"),
                detail: format!("U10 duplicate controls for command `{cmd}` (target=`{target_key}`{opt_note}): {ids:?}"),
            });
        }
    }
    for ((cmd, target_key, option_key), ids) in toolbar_seen {
        if ids.len() > 1 {
            let opt_note = if option_key.is_empty() { String::new() } else { format!(" option=`{option_key}`") };
            violations.push(ParityViolation {
                widget_id: String::from(ids[0]),
                check: String::from("duplicate_toolbar_control"),
                detail: format!("U10 intra-band duplicate toolbar command `{cmd}` (target=`{target_key}`{opt_note}): {ids:?}"),
            });
        }
    }
    violations
}

pub(super) fn check_frame_inspect_meta(
    meta: &FrameInspectMeta,
    nodes: &[(AccessKitNodeId, AccessKitNode)],
    viewport_rect: Rect,
    violations: &mut Vec<ParityViolation>,
) -> usize {
    let mut checked = 0usize;
    for entry in &meta.entries {
        checked += 1;
        if entry.clipped_rect.width() <= 0.0 || entry.clipped_rect.height() <= 0.0 {
            violations.push(ParityViolation {
                widget_id: entry.widget_id.clone(),
                check: String::from("clipped_rect_nonzero"),
                detail: format!("recorded widget `{}` has empty clipped rect {:?}", entry.widget_id, entry.clipped_rect),
            });
        }
        if !viewport_rect.expand(1.5).intersects(entry.clipped_rect) {
            violations.push(ParityViolation {
                widget_id: entry.widget_id.clone(),
                check: String::from("viewport_containment"),
                detail: format!("widget `{}` clipped rect {:?} lies outside viewport {:?}", entry.widget_id, entry.clipped_rect, viewport_rect),
            });
        }
        let Some((_, ak_node)) = nodes.iter().find(|(id, _)| *id == entry.accesskit_id) else {
            violations.push(ParityViolation {
                widget_id: entry.widget_id.clone(),
                check: String::from("accesskit_node_present"),
                detail: format!("FrameInspectMeta entry `{}` lacks an AccessKit node", entry.widget_id),
            });
            continue;
        };
        if ak_node.is_hidden() {
            violations.push(ParityViolation {
                widget_id: entry.widget_id.clone(),
                check: String::from("accesskit_visible"),
                detail: format!("FrameInspectMeta entry `{}` is marked hidden in AccessKit", entry.widget_id),
            });
        }
        if entry.ellipsized {
            let expected_full = entry.full_label.as_deref().unwrap_or(&entry.label);
            let ak_name = accesskit_accessible_name(ak_node).unwrap_or("");
            if ak_name != expected_full {
                violations.push(ParityViolation {
                    widget_id: entry.widget_id.clone(),
                    check: String::from("ellipsis_accesskit_name"),
                    detail: format!("ellipsized label `{}` exposed `{ak_name}` in AccessKit instead of `{expected_full}`", entry.widget_id),
                });
            }
        }
    }
    checked
}

pub(super) fn check_accesskit_interactive_nodes(
    nodes: &[(AccessKitNodeId, AccessKitNode)],
    viewport_rect: Rect,
    violations: &mut Vec<ParityViolation>,
) {
    for (id, node) in nodes {
        if node.is_hidden() || !is_interactive_accesskit_role(node.role()) {
            continue;
        }
        let Some(bounds) = node.bounds() else {
            violations.push(ParityViolation {
                widget_id: format!("accesskit:{id:?}"),
                check: String::from("accesskit_bounds"),
                detail: format!("interactive {:?} node lacks bounding box", node.role()),
            });
            continue;
        };
        let rect = accesskit_rect_to_egui(bounds);
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            violations.push(ParityViolation {
                widget_id: format!("accesskit:{id:?}"),
                check: String::from("accesskit_nonzero_bounds"),
                detail: format!("interactive {:?} node has empty bounds {rect:?}", node.role()),
            });
        }
        if !viewport_rect.expand(1.5).intersects(rect) {
            violations.push(ParityViolation {
                widget_id: format!("accesskit:{id:?}"),
                check: String::from("accesskit_viewport_bounds"),
                detail: format!("interactive {:?} node bounds {rect:?} fall outside viewport {viewport_rect:?}", node.role()),
            });
        }
        let has_name = accesskit_accessible_name(node).is_some_and(|s| !s.trim().is_empty()) || !node.labelled_by().is_empty();
        if !has_name {
            violations.push(ParityViolation {
                widget_id: format!("accesskit:{id:?}"),
                check: String::from("accesskit_name"),
                detail: format!("interactive {:?} node at {rect:?} has empty accessible name", node.role()),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::accesskit::Rect as AccessKitRect;

    use super::*;

    fn node_with_bounds(role: AccessKitRole, label: &str, rect: (f64, f64, f64, f64)) -> AccessKitNode {
        let mut node = AccessKitNode::new(role);
        node.set_label(label);
        node.set_bounds(AccessKitRect { x0: rect.0, y0: rect.1, x1: rect.2, y1: rect.3 });
        node
    }

    #[test]
    fn scrollbar_non_overlap_isolates_tooltip_subtree_labels() {
        let sb_id = AccessKitNodeId(1);
        let ws_label_id = AccessKitNodeId(2);
        let tip_id = AccessKitNodeId(3);
        let tip_label_id = AccessKitNodeId(4);

        let sb = node_with_bounds(AccessKitRole::ScrollBar, "Family scroll", (228.0, 321.0, 237.0, 575.0));
        let ws_label = node_with_bounds(AccessKitRole::Label, "Workspace label", (15.0, 330.0, 240.0, 348.0));
        let mut tip = node_with_bounds(AccessKitRole::Tooltip, "Summary", (15.0, 296.0, 275.0, 344.0));
        tip.set_children(vec![tip_label_id]);
        let tip_label = node_with_bounds(AccessKitRole::Label, "Page Layout (3 panels)", (15.0, 296.0, 275.0, 344.0));

        let overlapping_ws = vec![(sb_id, sb.clone()), (ws_label_id, ws_label)];
        let ws_violations = check_accesskit_scrollbar_non_overlap(&overlapping_ws);
        assert_eq!(ws_violations.len(), 1);
        assert_eq!(ws_violations.first().map(|v| v.check.as_str()), Some("scrollbar_overlap"));

        let overlapping_tip = vec![(sb_id, sb), (tip_id, tip), (tip_label_id, tip_label)];
        assert!(check_accesskit_scrollbar_non_overlap(&overlapping_tip).is_empty());
        assert!(check_accesskit_scrollbar_non_overlap_with_meta(&overlapping_tip, &FrameInspectMeta::default()).is_empty());
    }
}
