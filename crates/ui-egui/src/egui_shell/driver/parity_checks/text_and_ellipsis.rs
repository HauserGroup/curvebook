//! Text run extraction, ellipsis tracking, bleed checks, and toolbar/button truncation parity.

use egui::accesskit::{Node as AccessKitNode, NodeId as AccessKitNodeId, Role as AccessKitRole};
use egui::epaint::{ClippedShape, Shape};
use egui::{Pos2, Rect, Response, Ui, WidgetInfo};

use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta};
use crate::inspect::{ParityViolation, ZLayer};

const BLEED_TOLERANCE_PT: f32 = 1.5;

/// Vertical clipping policy applied when checking rendered text runs for unclipped bleed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextBleedPolicy {
    /// Require all four edges of non-ellipsized text to stay within both `clip_rect` and the viewport.
    #[default]
    StrictAllEdges,
    /// Require horizontal containment within `clip_rect` while permitting vertical clipping inside scroll containers.
    AllowVerticalScrollClip,
}

/// Rendered text run extracted from a settled `egui` frame's [`ClippedShape`] output.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderedTextRun {
    pub full_text: String,
    pub ellipsized: bool,
    pub rows: usize,
    pub text_rect: Rect,
    pub clip_rect: Rect,
}

/// Observed ellipsis and accessibility metadata for a rendered label or widget.
#[derive(Debug, Clone, PartialEq)]
pub struct EllipsisRecord {
    pub widget_id: Option<String>,
    pub accesskit_id: Option<AccessKitNodeId>,
    pub full_text: String,
    pub ellipsized: bool,
    pub text_rect: Rect,
    pub clip_rect: Rect,
    pub accesskit_name: Option<String>,
    pub accesskit_description: Option<String>,
}

/// Input configuration for [`render_tracked_label`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EllipsisLabelInput<'a> {
    pub widget_id: &'a str,
    pub text: &'a str,
    pub truncate: bool,
    pub z_layer: ZLayer,
}

/// Rendered outcome of [`render_tracked_label`], including live `galley.elided` status.
#[derive(Debug, Clone)]
pub struct EllipsisLabelOutput {
    pub response: Response,
    pub ellipsized: bool,
    pub full_label: String,
}

pub(super) fn non_empty_str(opt: Option<&str>) -> Option<&str> {
    opt.filter(|s| !s.trim().is_empty())
}

/// Extract the primary accessible name exposed by an AccessKit node (handling `Role::Label` `value()` vs `label()`).
#[must_use]
pub fn accesskit_accessible_name(node: &AccessKitNode) -> Option<&str> {
    if matches!(node.role(), AccessKitRole::Label) {
        non_empty_str(node.value()).or_else(|| non_empty_str(node.label()))
    } else {
        non_empty_str(node.label()).or_else(|| non_empty_str(node.placeholder())).or_else(|| non_empty_str(node.value()))
    }
}

/// Render an `egui::Label` with optional truncation (`…`), hover tooltip for full un-truncated
/// text, AccessKit label exposure, and [`FrameInspectMeta`] registration including `ellipsized`.
pub fn render_tracked_label(ui: &mut Ui, meta: &mut FrameInspectMeta, input: EllipsisLabelInput<'_>) -> EllipsisLabelOutput {
    let mut label = egui::Label::new(input.text).selectable(false).show_tooltip_when_elided(true);
    if input.truncate {
        label = label.truncate();
    }
    let (galley_pos, galley, mut response) = label.layout_in_ui(ui);
    let ellipsized = galley.elided;
    let full_label = galley.text().to_owned();
    let is_enabled = ui.is_enabled();
    let accessible = full_label.clone();
    response.widget_info(move || WidgetInfo::labeled(egui::Role::Label, is_enabled, accessible.clone()));

    if ui.is_rect_visible(response.rect) {
        if ellipsized {
            let tokens = crate::egui_shell::Tokens::get(ui.ctx());
            response = crate::egui_shell::ui_kit::show_tooltip(&response, &tokens, crate::egui_shell::ui_kit::TooltipSpec::new(full_label.as_str()));
        }
        let color = ui.style().visuals.text_color();
        ui.painter().add(egui::epaint::TextShape::new(galley_pos, galley, color));
    }

    meta.record_response(
        ui,
        &response,
        FrameInspectEntryInput {
            widget_id: input.widget_id,
            role: "Label",
            label: &full_label,
            command_id: None,
            value: Some(serde_json::json!(full_label)),
            enabled: is_enabled,
            disabled_reason: None,
            z_layer: input.z_layer,
            ellipsized,
            full_label: ellipsized.then_some(full_label.as_str()),
        },
    );

    EllipsisLabelOutput { response, ellipsized, full_label }
}

/// Extract all painted [`RenderedTextRun`] entries recursively from settled [`ClippedShape`]s.
#[must_use]
pub fn extract_rendered_text_runs(shapes: &[ClippedShape]) -> Vec<RenderedTextRun> {
    let mut out = Vec::new();
    for clipped in shapes {
        collect_text_runs_from_shape(clipped.clip_rect, &clipped.shape, &mut out);
    }
    out
}

fn collect_text_runs_from_shape(clip_rect: Rect, shape: &Shape, out: &mut Vec<RenderedTextRun>) {
    match shape {
        Shape::Text(text_shape) => {
            let text_rect = text_shape.galley.rect.translate(text_shape.pos.to_vec2());
            out.push(RenderedTextRun {
                full_text: text_shape.galley.text().to_owned(),
                ellipsized: text_shape.galley.elided,
                rows: text_shape.galley.rows.len(),
                text_rect,
                clip_rect,
            });
        }
        Shape::Vec(children) => {
            for child in children {
                collect_text_runs_from_shape(clip_rect, child, out);
            }
        }
        Shape::Noop
        | Shape::Clear(_)
        | Shape::Circle(_)
        | Shape::Ellipse(_)
        | Shape::LineSegment { .. }
        | Shape::Path(_)
        | Shape::Band(_)
        | Shape::Rect(_)
        | Shape::Mesh(_)
        | Shape::QuadraticBezier(_)
        | Shape::CubicBezier(_)
        | Shape::Callback(_) => {}
    }
}

/// Collect visible tooltip label strings emitted under `Role::Tooltip` in an AccessKit [`AccessKitTreeUpdate`].
#[must_use]
pub fn collect_tooltip_texts_from_accesskit(nodes: &[(AccessKitNodeId, AccessKitNode)]) -> Vec<String> {
    let mut texts = Vec::new();
    for (_, node) in nodes {
        if node.role() != AccessKitRole::Tooltip || node.is_hidden() {
            continue;
        }
        collect_subtree_texts(node, nodes, &mut texts);
    }
    texts
}

fn collect_subtree_texts(node: &AccessKitNode, all_nodes: &[(AccessKitNodeId, AccessKitNode)], out: &mut Vec<String>) {
    if let Some(name) = accesskit_accessible_name(node).map(str::trim).filter(|s| !s.is_empty()) {
        out.push(name.to_owned());
    }
    for child_id in node.children() {
        if let Some((_, child)) = all_nodes.iter().find(|(id, _)| *id == *child_id)
            && !child.is_hidden()
        {
            collect_subtree_texts(child, all_nodes, out);
        }
    }
}

/// Build [`EllipsisRecord`] items cross-referencing painted text runs, [`FrameInspectMeta`], and AccessKit nodes.
#[must_use]
pub fn collect_ellipsis_records(shapes: &[ClippedShape], meta: &FrameInspectMeta, nodes: &[(AccessKitNodeId, AccessKitNode)]) -> Vec<EllipsisRecord> {
    let runs = extract_rendered_text_runs(shapes);
    let mut records = Vec::new();
    for run in runs {
        let matched_meta = meta.entries.iter().find(|entry| {
            entry.clipped_rect.intersects(run.text_rect)
                && (entry.label == run.full_text || entry.full_label.as_deref() == Some(run.full_text.as_str()))
        });
        let matched_ak = matched_meta
            .and_then(|m| nodes.iter().find(|(id, _)| *id == m.accesskit_id))
            .or_else(|| nodes.iter().find(|(_, node)| accesskit_node_matches_run(node, &run)));

        let meta_ellipsized = matched_meta.is_some_and(|m| m.ellipsized);
        records.push(EllipsisRecord {
            widget_id: matched_meta.map(|m| m.widget_id.clone()),
            accesskit_id: matched_ak.map(|(id, _)| *id),
            full_text: run.full_text,
            ellipsized: run.ellipsized || meta_ellipsized,
            text_rect: run.text_rect,
            clip_rect: run.clip_rect,
            accesskit_name: matched_ak.and_then(|(_, n)| accesskit_accessible_name(n).map(str::to_owned)),
            accesskit_description: matched_ak.and_then(|(_, n)| n.description().map(str::to_owned)),
        });
    }
    for entry in &meta.entries {
        if entry.ellipsized && !records.iter().any(|r| r.widget_id.as_deref() == Some(entry.widget_id.as_str())) {
            let matched_ak = nodes.iter().find(|(id, _)| *id == entry.accesskit_id);
            records.push(EllipsisRecord {
                widget_id: Some(entry.widget_id.clone()),
                accesskit_id: Some(entry.accesskit_id),
                full_text: entry.full_label.clone().unwrap_or_else(|| entry.label.clone()),
                ellipsized: true,
                text_rect: entry.clipped_rect,
                clip_rect: entry.clipped_rect,
                accesskit_name: matched_ak.and_then(|(_, n)| accesskit_accessible_name(n).map(str::to_owned)),
                accesskit_description: matched_ak.and_then(|(_, n)| n.description().map(str::to_owned)),
            });
        }
    }
    records
}

fn accesskit_node_matches_run(node: &AccessKitNode, run: &RenderedTextRun) -> bool {
    if node.is_hidden() {
        return false;
    }
    let Some(bounds) = node.bounds() else {
        return false;
    };
    let ak_rect = accesskit_rect_to_egui(bounds);
    ak_rect.intersects(run.text_rect) && accesskit_accessible_name(node) == Some(run.full_text.as_str())
}

pub(super) const fn accesskit_rect_to_egui(rect: egui::accesskit::Rect) -> Rect {
    #[allow(clippy::cast_possible_truncation)]
    Rect::from_min_max(Pos2::new(rect.x0 as f32, rect.y0 as f32), Pos2::new(rect.x1 as f32, rect.y1 as f32))
}

pub fn check_rendered_text_bleed(runs: &[RenderedTextRun], viewport_rect: Rect, policy: TextBleedPolicy) -> Vec<ParityViolation> {
    check_rendered_text_bleed_with_meta(runs, None, viewport_rect, policy)
}

pub(super) fn check_rendered_text_bleed_with_meta(
    runs: &[RenderedTextRun],
    meta: Option<&FrameInspectMeta>,
    viewport_rect: Rect,
    policy: TextBleedPolicy,
) -> Vec<ParityViolation> {
    let mut violations = Vec::new();
    for run in runs {
        if run.ellipsized || run.text_rect.width() <= 0.0 || run.text_rect.height() <= 0.0 {
            continue;
        }
        let mut h_bleed = run.text_rect.left() < run.clip_rect.left() - BLEED_TOLERANCE_PT
            || run.text_rect.right() > run.clip_rect.right() + BLEED_TOLERANCE_PT
            || run.text_rect.left() < viewport_rect.left() - BLEED_TOLERANCE_PT
            || run.text_rect.right() > viewport_rect.right() + BLEED_TOLERANCE_PT;
        // R27.5: numeric and CI `gridcell` values never elide with `"…"`; instead, when a column
        // straddles or exceeds a horizontal `ScrollArea` viewport, the text stays strictly inside
        // its own `unclipped_rect` while the GPU clips it to `clipped_rect` for smooth panning.
        if h_bleed
            && policy == TextBleedPolicy::AllowVerticalScrollClip
            && let Some(m) = meta
            && m.entries.iter().any(|e| {
                e.role == "gridcell"
                    && e.clipped_rect.expand(BLEED_TOLERANCE_PT).contains_rect(run.clip_rect)
                    && e.unclipped_rect.expand(BLEED_TOLERANCE_PT).contains_rect(run.text_rect)
            })
        {
            h_bleed = false;
        }
        let v_bleed = match policy {
            TextBleedPolicy::StrictAllEdges => {
                run.text_rect.top() < run.clip_rect.top() - BLEED_TOLERANCE_PT
                    || run.text_rect.bottom() > run.clip_rect.bottom() + BLEED_TOLERANCE_PT
                    || run.text_rect.top() < viewport_rect.top() - BLEED_TOLERANCE_PT
                    || run.text_rect.bottom() > viewport_rect.bottom() + BLEED_TOLERANCE_PT
            }
            TextBleedPolicy::AllowVerticalScrollClip => false,
        };
        if h_bleed || v_bleed {
            violations.push(ParityViolation {
                widget_id: String::from("text_run"),
                check: String::from("text_unclipped_bleed"),
                detail: format!(
                    "non-ellipsized text `{}` rect {:?} overflows clip {:?} / viewport {:?}",
                    run.full_text, run.text_rect, run.clip_rect, viewport_rect
                ),
            });
        }
    }
    violations
}

/// Enforce `docs/design-language.md` V5.7: toolbar action labels wrap to at most two lines and
/// never truncate with an ellipsis (`ellipsized == false`).
#[must_use]
pub fn check_toolbar_labels_never_truncate(meta: &FrameInspectMeta, text_runs: &[RenderedTextRun]) -> Vec<ParityViolation> {
    let mut violations = Vec::new();
    for entry in &meta.entries {
        if entry.z_layer != ZLayer::Workspace
            || entry.role != "button"
            || !entry.widget_id.starts_with("toolbar.")
            || !entry.clipped_rect.is_positive()
        {
            continue;
        }
        if entry.ellipsized {
            violations.push(ParityViolation {
                widget_id: entry.widget_id.clone(),
                check: String::from("toolbar_label_truncated"),
                detail: format!("toolbar action `{}` truncated its label `{}` (`V5.7`)", entry.widget_id, entry.label),
            });
            continue;
        }
        if text_runs.iter().any(|run| {
            let matches_label = run.full_text == entry.label || entry.full_label.as_deref() == Some(run.full_text.as_str());
            // Action-strip labels are painted with a clip rect scoped to the tile.
            // An overlapping menu can use the same label with a different clip rect.
            matches_label
                && run.clip_rect.is_positive()
                && entry.unclipped_rect.contains_rect(run.clip_rect)
                && (run.ellipsized || run.rows > 2 || !entry.clipped_rect.intersect(run.clip_rect).expand(1.0).contains_rect(run.text_rect))
        }) {
            violations.push(ParityViolation {
                widget_id: entry.widget_id.clone(),
                check: String::from("toolbar_label_truncated"),
                detail: format!(
                    "toolbar action `{}` rendered clipped text, an ellipsis, or more than two lines for `{}` (`V5.7`)",
                    entry.widget_id, entry.label
                ),
            });
        }
    }
    violations
}

fn is_in_progress_ellipsis_label(label: &str) -> bool {
    let trimmed = label.trim();
    matches!(trimmed, "Listening…" | "Listening..." | "Solving…" | "Solving..." | "Solving design parameters…" | "Solving design parameters...")
}

/// Enforce `docs/interface-design.md` I6.3: non-ellipsized action buttons and menu items must
/// never end in ASCII `"..."`, and may end in Unicode `"…"` (U+2026) only when:
/// - runtime text truncation occurred (`ellipsized == true`),
/// - the label is an overflow trigger (`"⋯"`) or active progress copy (`"Listening…"`, `"Solving…"`), or
/// - the control invokes a dialog/input-gathering command (`command_needs_more_input`).
#[must_use]
pub fn check_button_no_trailing_ellipsis(meta: &FrameInspectMeta) -> Vec<ParityViolation> {
    let mut violations = Vec::new();
    for entry in &meta.entries {
        let role_low = entry.role.to_ascii_lowercase();
        if !matches!(role_low.as_str(), "button" | "menuitem") {
            continue;
        }
        if entry.ellipsized {
            continue;
        }
        let trimmed = entry.label.trim();
        if trimmed.starts_with('⋯') || is_in_progress_ellipsis_label(trimmed) {
            continue;
        }
        if trimmed.ends_with("...") {
            violations.push(ParityViolation {
                widget_id: entry.widget_id.clone(),
                check: String::from("button_trailing_ellipsis"),
                detail: format!(
                    "non-ellipsized {} `{}` uses ASCII `...` instead of Unicode `…` in label `{}` (`I6.3`)",
                    entry.role, entry.widget_id, entry.label
                ),
            });
            continue;
        }
        if trimmed.ends_with('…') {
            let opens_dialog = entry.command_id.as_deref().is_some_and(crate::menus::command_needs_more_input);
            if !opens_dialog {
                violations.push(ParityViolation {
                    widget_id: entry.widget_id.clone(),
                    check: String::from("button_trailing_ellipsis"),
                    detail: format!(
                        "non-ellipsized {} `{}` has spurious trailing ellipsis in label `{}` (`I6.3`)",
                        entry.role, entry.widget_id, entry.label
                    ),
                });
            }
        }
    }
    violations
}

/// Returns `true` when `widget_id` identifies a user-content or dynamic-data slot (sheet titles,
/// recent file names, column headers, constant values, status notices) rather than fixed UI chrome.
#[must_use]
pub fn is_user_content_widget(widget_id: &str) -> bool {
    const USER_CONTENT_PREFIXES: &[&str] = &[
        "nav.sheet.",
        "nav.item.",
        "nav.row.",
        "family.scope.target",
        "status.sheet",
        "status.banner_notice",
        "status.figure_export_warning",
        "result.tabs.",
        "gallery.card.",
        "welcome.recent.",
        "split.pane.",
        "split.primary_selector",
        "split.secondary_selector",
        "studio.layout.add_panel.",
        "canvas.tab.",
        "grid.col_hdr.",
        "grid.col_title.",
        "grid.link_badge.",
        "inspector.graph.overlay.attach.",
        "inspector.info.ref.",
        "inspector.mv.insert_var.",
        "info.const.",
        "info.paired_data_table",
        "info.paired_table.opt.",
    ];
    USER_CONTENT_PREFIXES.iter().any(|p| widget_id.starts_with(p))
}

/// Enforce `docs/design-language.md` V5.7 universally on standard desktop viewports (`width >= 1024 pt`):
/// visible interactive UI controls (`button`, `tab`, `radio`, `spinbutton`, `combobox`) must not
/// silently truncate their labels (user-content rows such as sheet/file names are excluded).
#[must_use]
pub fn check_interactive_controls_never_truncate(meta: &FrameInspectMeta, viewport_rect: Rect) -> Vec<ParityViolation> {
    if viewport_rect.width() < 1024.0 || meta.locale.as_deref().is_some_and(|l| l != "en") {
        return Vec::new();
    }
    let mut violations = Vec::new();
    for entry in &meta.entries {
        if !entry.ellipsized || !entry.clipped_rect.is_positive() || !viewport_rect.contains(entry.clipped_rect.center()) {
            continue;
        }
        let role_lc = entry.role.to_ascii_lowercase();
        if !matches!(role_lc.as_str(), "button" | "tab" | "radio" | "spinbutton" | "combobox") {
            continue;
        }
        if is_user_content_widget(&entry.widget_id) {
            continue;
        }
        violations.push(ParityViolation {
            widget_id: entry.widget_id.clone(),
            check: String::from("interactive_control_truncated"),
            detail: format!("{} `{}` truncated its label `{}` (`V5.7`)", entry.role, entry.widget_id, entry.label),
        });
    }
    violations
}

/// Enforce consistent form/inspector control label punctuation: interactive field controls must not
/// carry trailing ASCII `:` or CJK `：` colons.
#[must_use]
pub fn check_control_labels_no_trailing_colon(meta: &FrameInspectMeta) -> Vec<ParityViolation> {
    let mut violations = Vec::new();
    for entry in &meta.entries {
        if !entry.clipped_rect.is_positive() {
            continue;
        }
        let role_lc = entry.role.to_ascii_lowercase();
        if !matches!(role_lc.as_str(), "spinbutton" | "combobox" | "slider" | "switch" | "checkbox" | "radio") {
            continue;
        }
        let trimmed = entry.label.trim();
        if trimmed.ends_with(':') || trimmed.ends_with('：') {
            violations.push(ParityViolation {
                widget_id: entry.widget_id.clone(),
                check: String::from("control_label_trailing_colon"),
                detail: format!("{} `{}` label `{}` must not end with a trailing colon", entry.role, entry.widget_id, entry.label),
            });
        }
    }
    violations
}
