//! Modular `egui` frame parity checkers: text/ellipsis, popup geometry, AccessKit/controls, and layout/split.

mod accessibility_and_controls;
mod geometry_and_popups;
mod layout_and_split;
mod text_and_ellipsis;

pub use accessibility_and_controls::{
    AccessKitRoleBounds, check_accesskit_scrollbar_non_overlap, check_accesskit_scrollbar_non_overlap_with_meta, check_clickable_partial_non_overlap,
    check_duplicate_workspace_controls, check_role_bounds_scrollbar_non_overlap, check_single_primary_per_region, check_wcag_258_target_size,
};
pub use geometry_and_popups::{check_popup_geometry_invariants, check_popup_two_frame_stability};
pub use layout_and_split::{
    RegionBudgets, RegionControlCounts, ShellRegion, check_region_control_budgets, classify_entry_region, count_controls_by_region,
    panel_header_baseline_parity, split_targeting_parity, split_unified_datagrid_parity,
};
pub use text_and_ellipsis::{
    EllipsisLabelInput, EllipsisLabelOutput, EllipsisRecord, RenderedTextRun, TextBleedPolicy, accesskit_accessible_name,
    check_button_no_trailing_ellipsis, check_control_labels_no_trailing_colon, check_interactive_controls_never_truncate, check_rendered_text_bleed,
    check_toolbar_labels_never_truncate, collect_ellipsis_records, collect_tooltip_texts_from_accesskit, extract_rendered_text_runs,
    is_user_content_widget, render_tracked_label,
};

use egui::Rect;
use egui::accesskit::{Node as AccessKitNode, NodeId as AccessKitNodeId, TreeUpdate as AccessKitTreeUpdate};
use egui::epaint::ClippedShape;

use crate::egui_shell::FrameInspectMeta;
use crate::inspect::{ParityReport, ParityViolation};

use accessibility_and_controls::{check_accesskit_interactive_nodes, check_frame_inspect_meta};
use text_and_ellipsis::check_rendered_text_bleed_with_meta;

/// Verify settled `egui` frame parity across [`FrameInspectMeta`], AccessKit [`AccessKitTreeUpdate`],
/// [`Role::ScrollBar`](AccessKitRole::ScrollBar) non-overlap, and rendered text clip bounds.
#[must_use]
pub fn verify_egui_frame_parity(
    accesskit_update: Option<&AccessKitTreeUpdate>,
    meta: &FrameInspectMeta,
    shapes: &[ClippedShape],
    viewport_rect: Rect,
    policy: TextBleedPolicy,
) -> ParityReport {
    let mut violations = Vec::new();
    let nodes: &[(AccessKitNodeId, AccessKitNode)] = accesskit_update.map_or(&[], |u| u.nodes.as_slice());

    if accesskit_update.is_none() {
        violations.push(ParityViolation {
            widget_id: String::from("accesskit_root"),
            check: String::from("accesskit_enabled"),
            detail: String::from("settled frame emitted no AccessKit TreeUpdate"),
        });
    }

    let checked_nodes = check_frame_inspect_meta(meta, nodes, viewport_rect, &mut violations);
    check_accesskit_interactive_nodes(nodes, viewport_rect, &mut violations);
    violations.extend(check_accesskit_scrollbar_non_overlap_with_meta(nodes, meta));
    violations.extend(check_clickable_partial_non_overlap(meta));
    violations.extend(check_wcag_258_target_size(meta));
    violations.extend(check_single_primary_per_region(meta));
    violations.extend(check_duplicate_workspace_controls(meta));

    let text_runs = extract_rendered_text_runs(shapes);
    let checked_text_runs = text_runs.len();
    violations.extend(check_rendered_text_bleed_with_meta(&text_runs, Some(meta), viewport_rect, policy));
    violations.extend(check_popup_geometry_invariants(meta, &text_runs, viewport_rect));
    violations.extend(check_button_no_trailing_ellipsis(meta));
    violations.extend(check_toolbar_labels_never_truncate(meta, &text_runs));
    violations.extend(check_interactive_controls_never_truncate(meta, viewport_rect));
    violations.extend(check_control_labels_no_trailing_colon(meta));

    ParityReport { checked_nodes, checked_text_runs, violations }
}
