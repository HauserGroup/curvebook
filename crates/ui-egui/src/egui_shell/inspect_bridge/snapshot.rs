//! `UiTreeSnapshot` (`ui.inspect`) construction from AccessKit and `FrameInspectMeta` (`R15.1`–`R15.5`).

use std::collections::{BTreeMap, HashMap, HashSet};

use curvebook_doc::TableArchetype;
use egui::{Pos2, Rect, Vec2};
use serde_json::{Value, json};

use super::{
    HybridCoexistenceArbiter, HybridCoexistenceDecision, HybridModalSurface, build_offscreen_raw_input, configure_ctx_for_app,
    configure_offscreen_egui_ctx, render_egui_shell_frame, viewport_geom_for_app,
};
use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, AssumptionDiagnosticBanner};
use crate::egui_shell::{EguiShellViewState, FrameInspectMeta, FrameInspectNodeMeta, PendingUiIntents};
use crate::grid_view::selection_cell_count;
use crate::inspect::{
    BrushedPointSnapshot, GridCoordSnapshot, GridSelectionSnapshot, MAX_INSPECT_SELECTED_COORDS, UiDialogSnapshot, UiMenuSnapshot,
    UiNavigatorSheetNode, UiTreeSnapshot, UiWidgetNode, ZLayer, active_dialog_slug,
};
use crate::interaction::ViewportMetrics;
use crate::menus::menu_bar_tooltips;
use crate::modal_predicates::evaluate_dialog_button_for_app;
use crate::tr;

/// Convert a logical coordinate `[x_pt, y_pt]` to physical pixels using `pixels_per_point`.
#[must_use]
pub fn logical_pt_to_physical_px(pt: [f64; 2], pixels_per_point: f32) -> [f64; 2] {
    let scale = if pixels_per_point.is_finite() && pixels_per_point > 0.0 { f64::from(pixels_per_point) } else { 1.0 };
    [pt[0] * scale, pt[1] * scale]
}

/// Convert a physical pixel coordinate `[x_px, y_px]` to logical points using `pixels_per_point`.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn physical_px_to_logical_pt(px: [f64; 2], pixels_per_point: f32) -> [f64; 2] {
    let scale = if pixels_per_point.is_finite() && pixels_per_point > 0.0 { f64::from(pixels_per_point) } else { 1.0 };
    [px[0] / scale, px[1] / scale]
}

/// Convert a clipped logical-point `egui::Rect` into physical `[x, y, width, height]` inspect bounds.
#[must_use]
pub fn clipped_rect_to_bounds_px(rect: egui::Rect, pixels_per_point: f32) -> Option<[f64; 4]> {
    if !rect.is_positive() {
        return None;
    }
    let min_px = logical_pt_to_physical_px([f64::from(rect.min.x), f64::from(rect.min.y)], pixels_per_point);
    let max_px = logical_pt_to_physical_px([f64::from(rect.max.x), f64::from(rect.max.y)], pixels_per_point);
    let w = (max_px[0] - min_px[0]).max(0.0);
    let h = (max_px[1] - min_px[1]).max(0.0);
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    Some([min_px[0].round(), min_px[1].round(), w.round(), h.round()])
}

/// Map an `accesskit::Role` to CurveBook's canonical `UiWidgetNode.role` string.
#[must_use]
pub const fn accesskit_role_to_inspect_role(role: egui::accesskit::Role) -> &'static str {
    use egui::accesskit::Role;
    match role {
        Role::Button | Role::DefaultButton => "button",
        Role::Link => "link",
        Role::Dialog | Role::AlertDialog => "dialog",
        Role::Menu | Role::MenuBar => "menu",
        Role::MenuItem | Role::MenuItemCheckBox | Role::MenuItemRadio => "menuitem",
        Role::ListBoxOption | Role::MenuListOption | Role::ListItem => "option",
        Role::List | Role::ListBox => "list",
        Role::Tab | Role::TabList => "tab",
        Role::CheckBox => "checkbox",
        Role::RadioButton => "radio",
        Role::TextInput | Role::MultilineTextInput | Role::SearchInput => "textbox",
        Role::ComboBox => "combobox",
        Role::Slider => "slider",
        Role::ScrollBar => "scrollbar",
        Role::Label | Role::Heading => "label",
        Role::TitleBar => "titlebar",
        Role::ScrollView => "scrollview",
        Role::Tree | Role::TreeItem => "treeitem",
        Role::Grid | Role::Table => "grid",
        Role::Row => "row",
        Role::Cell => "cell",
        Role::ColumnHeader => "columnheader",
        Role::RowHeader => "rowheader",
        Role::Status => "status",
        Role::Canvas => "canvas",
        _ => "widget",
    }
}

fn scope_wants(scope: Option<&str>, target: &str) -> bool {
    match scope.map(str::trim).filter(|s| !s.is_empty()) {
        None | Some("all" | "workspace") => true,
        Some(other) => other.eq_ignore_ascii_case(target),
    }
}

pub(super) fn entry_belongs_to_scope(entry: &FrameInspectNodeMeta, scope_tag: &str) -> bool {
    let wid = entry.widget_id.as_str();
    match scope_tag {
        "toolbar" => wid.starts_with("toolbar."),
        "menus" => wid.starts_with("menu."),
        "tabs" => wid.starts_with("tab.") || wid.contains(".tab.") || entry.role == "tab",
        "canvas" => {
            wid.starts_with("canvas.")
                || wid.starts_with("center.pane.")
                || wid == "split.divider"
                || wid.starts_with("result.diagnostic_banner")
                || wid.starts_with("info.")
                || wid.starts_with("welcome.")
        }
        "grid" => wid.starts_with("grid.") || wid.starts_with("formula_bar.") || wid.starts_with("mv_formula."),
        "dialog" => is_dialog_meta_entry(entry),
        "navigator" => wid.starts_with("nav."),
        "inspector" => wid.starts_with("inspector."),
        "status" => wid.starts_with("status."),
        _ => false,
    }
}

const DIALOG_WIDGET_PREFIXES: &[&str] = &[
    "dialog.",
    "modal.",
    "edit.",
    "palette.",
    "power.",
    "import.",
    "transform.",
    "analyze.",
    "fit.",
    "graph_type.",
    "nav.delete_confirm.",
    "mv.overwrite_confirm.",
    "unsaved.",
    "prefs.",
    "find.",
];

fn is_dialog_meta_entry(entry: &FrameInspectNodeMeta) -> bool {
    let wid = entry.widget_id.as_str();
    matches!(entry.z_layer, ZLayer::ModalDialog | ZLayer::ModalBackdrop) || DIALOG_WIDGET_PREFIXES.iter().any(|p| wid.starts_with(p))
}

struct AccessKitLookup<'a> {
    nodes: BTreeMap<egui::accesskit::NodeId, &'a egui::accesskit::Node>,
    focus: Option<egui::accesskit::NodeId>,
}

impl<'a> AccessKitLookup<'a> {
    fn from_update(update: Option<&'a egui::accesskit::TreeUpdate>) -> Self {
        let mut nodes = BTreeMap::new();
        let mut focus = None;
        if let Some(tree) = update {
            focus = Some(tree.focus);
            for (id, node) in &tree.nodes {
                nodes.insert(*id, node);
            }
        }
        Self { nodes, focus }
    }
}

fn widget_node_from_meta(entry: &FrameInspectNodeMeta, ak: &AccessKitLookup<'_>, scale_factor: f32, include_bounds: bool) -> UiWidgetNode {
    let ak_node = ak.nodes.get(&entry.accesskit_id).copied();
    let role = ak_node.map_or_else(|| entry.role.clone(), |n| String::from(accesskit_role_to_inspect_role(n.role())));
    let label = ak_node.and_then(|n| n.label()).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).unwrap_or_else(|| entry.label.clone());
    let value = entry.value.clone().or_else(|| ak_node.and_then(|n| n.value().map(|s| json!(s)).or_else(|| n.numeric_value().map(|v| json!(v)))));
    let ak_disabled = ak_node.is_some_and(egui::accesskit::Node::is_disabled);
    let enabled = entry.enabled && entry.disabled_reason.is_none() && !ak_disabled;

    #[allow(clippy::cast_possible_truncation)]
    let effective_rect = ak_node
        .and_then(egui::accesskit::Node::bounds)
        .map(|b| egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)))
        .map_or(entry.clipped_rect, |ak_rect| {
            let clipped = entry.clipped_rect.intersect(ak_rect);
            if clipped.is_positive() { clipped } else { entry.clipped_rect }
        });

    let bounds = if include_bounds { clipped_rect_to_bounds_px(effective_rect, scale_factor) } else { None };

    UiWidgetNode {
        widget_id: entry.widget_id.clone(),
        role,
        label,
        command_id: entry.command_id.clone(),
        value,
        enabled,
        disabled_reason: entry.disabled_reason.clone(),
        bounds,
    }
}

fn resolve_dialog_target_sheet_id(app: &UiApp) -> Option<String> {
    let sheet_id = match &app.canvas_dialogs.active_dialog {
        ActiveDialog::ExportFigure { sheet_id }
        | ActiveDialog::ConvertArchetype { sheet_id }
        | ActiveDialog::ExcludeWithReason { sheet_id }
        | ActiveDialog::FormatEmbeddedTable { sheet_id, .. }
        | ActiveDialog::FormatImage { sheet_id, .. } => Some(sheet_id),
        ActiveDialog::AnalyzeSheet { source_sheet_id } | ActiveDialog::DuplicateAnalysisPrompt { source_sheet_id, .. } => Some(source_sheet_id),
        ActiveDialog::EditAnalysisParameters { result_sheet_id } | ActiveDialog::ChangeDataAnalyzed { result_sheet_id } => Some(result_sheet_id),
        ActiveDialog::ConstantHookPicker { target_sheet_id } => Some(target_sheet_id),
        ActiveDialog::ChangeGraphType { graph_sheet_id }
        | ActiveDialog::PairwiseComparisons { graph_sheet_id }
        | ActiveDialog::BubblePlotInspector { graph_sheet_id }
        | ActiveDialog::FormatSelectedPoints { graph_sheet_id }
        | ActiveDialog::InsertModelEquation { graph_sheet_id } => Some(graph_sheet_id),
        ActiveDialog::ApplyStyleFrom { target_graph_id } => Some(target_graph_id),
        ActiveDialog::ApplyPipeline { target_sheet_id } => Some(target_sheet_id),
        ActiveDialog::PageLayoutComposer { layout_sheet_id } | ActiveDialog::EqualizeScaling { layout_sheet_id } => Some(layout_sheet_id),
        ActiveDialog::CreateGraph { source_sheet_id } | ActiveDialog::RandomSampleRows { source_sheet_id } => source_sheet_id.as_ref(),
        ActiveDialog::Print { sheet_id } => sheet_id.as_ref(),
        _ => app
            .egui_views
            .leading_dock
            .delete_confirm
            .as_ref()
            .map(|d| &d.sheet_id)
            .or_else(|| app.egui_views.trailing_studio.mv.overwrite_confirm.as_ref().map(|d| &d.sheet_id)),
    };
    sheet_id.map(|s| s.as_str().to_owned())
}

fn resolve_dialog_stage(app: &UiApp) -> Option<String> {
    match &app.canvas_dialogs.active_dialog {
        ActiveDialog::PowerAndSampleSize => Some(app.canvas_dialogs.power_wizard.stage.label().to_owned()),
        ActiveDialog::AnalyzeSheet { .. } => {
            let doc = app.document();
            let src_id = app.canvas_dialogs.analyze.source_sheet_id.as_ref().or(doc.active_sheet_id.as_ref())?;
            doc.result_sheet(src_id).and_then(|rs| rs.tabs.get(app.canvas_dialogs.result_view.active_tab_index)).map(|t| t.id.clone())
        }
        _ if app.grid.import.open => Some(format!("{:?}", app.grid.import.stage)),
        _ => None,
    }
}

fn resolve_dialog_slug(app: &UiApp, decision: &HybridCoexistenceDecision, dialog_entry: Option<&FrameInspectNodeMeta>) -> String {
    match decision.modal_surface {
        HybridModalSurface::HostUnsavedClose => String::from("unsaved_changes"),
        HybridModalSurface::EguiPreferences => String::from("preferences"),
        HybridModalSurface::EguiFindReplace => String::from("find_replace"),
        HybridModalSurface::EguiManageVariables => String::from("manage_variables"),
        HybridModalSurface::EguiNavDeleteConfirm => String::from("nav_delete_confirm"),
        HybridModalSurface::EguiFormulaOverwriteConfirm => String::from("mv_formula_overwrite_confirm"),
        HybridModalSurface::EguiProgressModal => String::from("progress_modal"),
        HybridModalSurface::EguiCommandPalette => String::from("command_palette"),
        _ if app.canvas_dialogs.active_dialog != ActiveDialog::None => active_dialog_slug(&app.canvas_dialogs.active_dialog),
        HybridModalSurface::EguiImportWizard => String::from("import_paste_special"),
        HybridModalSurface::EguiTransformModal => String::from("transform_modal"),
        HybridModalSurface::None => String::from("none"),
        _ => dialog_entry
            .map(|e| match e.widget_id.as_str() {
                "palette.dialog" => String::from("command_palette"),
                raw => raw.strip_prefix("dialog.").or_else(|| raw.strip_prefix("modal.")).unwrap_or(raw).to_owned(),
            })
            .unwrap_or_else(|| String::from("shell_modal")),
    }
}

const FALLBACK_DIALOG_TITLES: &[(&str, &str)] = &[
    ("command_palette", "Command Palette"),
    ("preferences", "Preferences"),
    ("find_replace", "Find & Replace"),
    ("manage_variables", "Manage Variables"),
    ("import_paste_special", "Import & Paste Special"),
    ("import_reshape", "Import & Paste Special"),
    ("transform_modal", "Transform"),
    ("power_and_sample_size", "Power & Sample Size"),
    ("analyze_sheet", "Analyze Data"),
    ("edit_analysis_parameters", "Change Analysis Parameters"),
    ("change_data_analyzed", "Change Data Analyzed"),
    ("format_selected_points", "Format Selected Points"),
    ("change_graph_type", "Change Graph Type"),
    ("create_graph", "Create New Graph"),
    ("unsaved_changes", "Unsaved Changes"),
    ("nav_delete_confirm", "Delete Sheet"),
    ("mv_formula_overwrite_confirm", "Overwrite Entered Data?"),
];

fn fallback_dialog_title(app: &UiApp, dialog_kind: &str) -> String {
    match dialog_kind {
        "about" => tr(&app.locale, "menu.help.about").to_owned(),
        "duplicate_analysis_prompt" => tr(&app.locale, "w6.view.modal.analysis_already_exists").to_owned(),
        _ => FALLBACK_DIALOG_TITLES
            .iter()
            .find_map(|(k, title)| (*k == dialog_kind).then(|| (*title).to_owned()))
            .unwrap_or_else(|| dialog_kind.replace('_', " ")),
    }
}

pub(super) const BUTTON_ACTION_ALIASES: &[(&str, &[&str])] = &[
    ("ok", &["modal.ok", "graph_type.apply", "import.commit", "transform.commit", "nav.delete_confirm.confirm", "mv.overwrite_confirm.create_new"]),
    ("cancel", &["modal.cancel", "nav.delete_confirm.cancel", "mv.overwrite_confirm.cancel"]),
    ("apply", &["modal.apply"]),
    ("create", &["modal.create", "power.commit"]),
    ("next", &["modal.next"]),
    ("back", &["modal.back"]),
    ("close", &["modal.close"]),
    ("restore", &["modal.restore"]),
    ("discard", &["modal.discard"]),
    ("preview", &["modal.preview"]),
];

fn canonical_action_for_button_widget(wid: &str) -> Option<&'static str> {
    BUTTON_ACTION_ALIASES.iter().find_map(|(action, wids)| wids.contains(&wid).then_some(*action))
}

fn build_dialog_snapshot_from_meta(
    app: &UiApp,
    views: &EguiShellViewState,
    meta: &FrameInspectMeta,
    ak: &AccessKitLookup<'_>,
    include_bounds: bool,
    host_close_dialog_open: bool,
) -> Option<UiDialogSnapshot> {
    let decision = HybridCoexistenceArbiter::evaluate_with_views(app, views, host_close_dialog_open);
    let dialog_entry = meta
        .find_by_widget_id("modal.dialog")
        .or_else(|| meta.find_by_widget_id("dialog.about"))
        .or_else(|| meta.find_by_widget_id("palette.dialog"))
        .or_else(|| meta.entries.iter().find(|e| (e.widget_id.starts_with("dialog.") || e.widget_id.starts_with("modal.")) && e.role == "dialog"));
    let has_shell_modal = dialog_entry.is_some() || decision.modal_surface != HybridModalSurface::None;
    if app.canvas_dialogs.active_dialog == ActiveDialog::None && !has_shell_modal {
        return None;
    }

    let dialog_kind = resolve_dialog_slug(app, &decision, dialog_entry);

    let title = dialog_entry
        .and_then(|e| {
            ak.nodes
                .get(&e.accesskit_id)
                .copied()
                .and_then(|n| n.label())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .or_else(|| (!e.label.trim().is_empty()).then(|| e.label.clone()))
        })
        .unwrap_or_else(|| fallback_dialog_title(app, &dialog_kind));

    let bounds = if include_bounds { dialog_entry.and_then(|e| clipped_rect_to_bounds_px(e.clipped_rect, meta.scale_factor)) } else { None };

    let mut tabs = Vec::new();
    let mut controls = Vec::new();
    let mut buttons = Vec::new();
    let mut rendered_buttons_by_action: BTreeMap<&'static str, UiWidgetNode> = BTreeMap::new();

    for entry in &meta.entries {
        let wid = entry.widget_id.as_str();
        if matches!(wid, "modal.backdrop" | "modal.dialog" | "dialog.about" | "palette.dialog" | "modal.title") || entry.role == "dialog" {
            continue;
        }
        if !is_dialog_meta_entry(entry) {
            continue;
        }
        let node = widget_node_from_meta(entry, ak, meta.scale_factor, include_bounds);
        if wid.starts_with("edit.tab.") || wid.contains(".tab.") || node.role == "tab" {
            tabs.push(node);
        } else if let Some(action) = canonical_action_for_button_widget(wid) {
            rendered_buttons_by_action.entry(action).or_insert_with(|| node.clone());
            buttons.push(node);
        } else if wid.starts_with("dialog.button.") {
            buttons.push(node);
        } else {
            controls.push(node);
        }
    }

    append_synthetic_dialog_fallbacks(app, &rendered_buttons_by_action, &mut controls, &mut buttons);

    Some(UiDialogSnapshot {
        dialog_kind,
        title,
        target_sheet_id: resolve_dialog_target_sheet_id(app),
        stage: resolve_dialog_stage(app),
        bounds,
        tabs,
        controls,
        buttons,
    })
}

struct SyntheticNodeSpec<'a> {
    widget_id: &'a str,
    role: &'a str,
    label: &'a str,
    value: Option<Value>,
    enabled: bool,
    disabled_reason: Option<String>,
    bounds: Option<[f64; 4]>,
}

fn push_synthetic_node(list: &mut Vec<UiWidgetNode>, spec: SyntheticNodeSpec<'_>) {
    if !list.iter().any(|n| n.widget_id == spec.widget_id) {
        list.push(UiWidgetNode {
            widget_id: spec.widget_id.to_owned(),
            role: spec.role.to_owned(),
            label: spec.label.to_owned(),
            command_id: None,
            value: spec.value,
            enabled: spec.enabled,
            disabled_reason: spec.disabled_reason,
            bounds: spec.bounds,
        });
    }
}

fn append_synthetic_dialog_fallbacks(
    app: &UiApp,
    rendered_buttons_by_action: &BTreeMap<&'static str, UiWidgetNode>,
    controls: &mut Vec<UiWidgetNode>,
    buttons: &mut Vec<UiWidgetNode>,
) {
    for (action, src) in rendered_buttons_by_action {
        let canon_id = format!("dialog.button.{action}");
        let eval = evaluate_dialog_button_for_app(app, action);
        let enabled = eval.as_ref().map_or(src.enabled, |e| e.enabled && src.enabled);
        let disabled_reason = eval.and_then(|e| e.disabled_reason).or_else(|| src.disabled_reason.clone());
        if !buttons.iter().any(|b| b.widget_id == canon_id) {
            buttons.push(UiWidgetNode {
                widget_id: canon_id,
                role: String::from("button"),
                label: src.label.clone(),
                command_id: src.command_id.clone(),
                value: None,
                enabled,
                disabled_reason,
                bounds: src.bounds,
            });
        }
    }

    match app.canvas_dialogs.active_dialog {
        ActiveDialog::PowerAndSampleSize => {
            if let Some(ok_src) = rendered_buttons_by_action.get("ok") {
                let eval = evaluate_dialog_button_for_app(app, "create");
                push_synthetic_node(
                    buttons,
                    SyntheticNodeSpec {
                        widget_id: "dialog.button.create",
                        role: "button",
                        label: tr(&app.locale, "w6.view.btn.create"),
                        value: None,
                        enabled: eval.as_ref().map_or(ok_src.enabled, |e| e.enabled),
                        disabled_reason: eval.and_then(|e| e.disabled_reason),
                        bounds: ok_src.bounds,
                    },
                );
            }
            for action in ["back", "next", "cancel", "create"] {
                let canon_id = format!("dialog.button.{action}");
                if let Some(eval) = evaluate_dialog_button_for_app(app, action) {
                    push_synthetic_node(
                        buttons,
                        SyntheticNodeSpec {
                            widget_id: &canon_id,
                            role: "button",
                            label: action,
                            value: None,
                            enabled: eval.enabled,
                            disabled_reason: eval.disabled_reason,
                            bounds: None,
                        },
                    );
                }
            }
        }
        ActiveDialog::DuplicateAnalysisPrompt { .. } => {
            let dup_val = match app.canvas_dialogs.analyze.duplicate_choice {
                crate::dialogs_canvas::DuplicateChoice::CreateNew => "create_new",
                crate::dialogs_canvas::DuplicateChoice::ModifyExisting => "modify_existing",
            };
            let bounds = controls
                .iter()
                .find(|c| matches!(c.widget_id.as_str(), "analyze_picker.dup.create_new" | "analyze_picker.dup.modify_existing"))
                .and_then(|c| c.bounds);
            push_synthetic_node(
                controls,
                SyntheticNodeSpec {
                    widget_id: "duplicate.choice",
                    role: "radio_group",
                    label: "Duplicate analysis choice",
                    value: Some(json!(dup_val)),
                    enabled: true,
                    disabled_reason: None,
                    bounds,
                },
            );
        }
        ActiveDialog::ChangeGraphType { .. } => {
            let bounds = controls.iter().find(|c| c.widget_id == "graph_type.preview_pane").and_then(|c| c.bounds);
            let cgt = &app.canvas_dialogs.change_graph_type;
            for (widget_id, role, label, val) in [
                ("graph_type.selected", "listbox", "Selected graph type", json!(cgt.selected_option_id)),
                ("graph_type.summary_measure", "combobox", "Summary measure", json!(cgt.summary_measure)),
                ("graph_type.error_bar_metric", "combobox", "Error bar metric", json!(cgt.error_bar_metric)),
            ] {
                push_synthetic_node(
                    controls,
                    SyntheticNodeSpec { widget_id, role, label, value: Some(val), enabled: true, disabled_reason: None, bounds },
                );
            }
        }
        _ => {}
    }
}

/// Run a settled offscreen `egui` frame (reusing cached font definitions and persistent headless
/// context when initialized) and construct a canonical [`UiTreeSnapshot`] (`ui.inspect`).
#[must_use]
pub fn inspect_live_egui_snapshot(app: &UiApp, metrics: ViewportMetrics, scope: Option<&str>, include_bounds: bool) -> UiTreeSnapshot {
    let existing_ctx = app.headless_egui.inner.lock().ok().and_then(|g| g.as_ref().map(|(c, t)| (c.clone(), *t)));
    let (ctx, geom, time_sec) = match existing_ctx {
        Some((ctx, t)) => {
            configure_ctx_for_app(&ctx, app);
            (ctx, viewport_geom_for_app(app, metrics), t)
        }
        None => {
            let (ctx, w_pt, h_pt, native_ppp) = configure_offscreen_egui_ctx(app, metrics);
            (ctx, (w_pt, h_pt, native_ppp), 0.0)
        }
    };

    let mut views = app.egui_views.clone();
    let mut meta = FrameInspectMeta::default();
    let mut last_ak = None;
    for _pass in 0..8_u32 {
        let raw_input = build_offscreen_raw_input(geom, time_sec, Vec::new());
        let mut intents = PendingUiIntents::default();
        let mut settled = false;
        let mut output = ctx.run_ui(raw_input, |ui| {
            let _ = render_egui_shell_frame(ui, app, &mut views, &mut meta, &mut intents);
            settled = !ui.ctx().will_discard();
        });
        output.textures_delta.clear();
        last_ak = output.platform_output.accesskit_update.take();
        if settled {
            break;
        }
    }
    build_ui_tree_snapshot_from_egui_with_views(app, &views, &meta, last_ak.as_ref(), scope, include_bounds, metrics)
}

fn build_meta_index(meta: &FrameInspectMeta) -> HashMap<&str, &FrameInspectNodeMeta> {
    let mut index = HashMap::with_capacity(meta.entries.len());
    for entry in &meta.entries {
        index.entry(entry.widget_id.as_str()).or_insert(entry);
    }
    index
}

fn lookup_bounds_px_indexed(
    meta_index: &HashMap<&str, &FrameInspectNodeMeta>,
    scale_factor: f32,
    wid: &str,
    include_bounds: bool,
) -> Option<[f64; 4]> {
    include_bounds.then(|| meta_index.get(wid).and_then(|e| clipped_rect_to_bounds_px(e.clipped_rect, scale_factor))).flatten()
}

fn navigator_section_slug(section: curvebook_doc::SheetSection) -> &'static str {
    match section {
        curvebook_doc::SheetSection::Data => "data",
        curvebook_doc::SheetSection::Info => "info",
        curvebook_doc::SheetSection::Analyses => "results",
        curvebook_doc::SheetSection::Graphs => "graphs",
        curvebook_doc::SheetSection::Layouts => "layouts",
    }
}

fn build_menus_snapshot(
    app: &UiApp,
    meta_index: &HashMap<&str, &FrameInspectNodeMeta>,
    scale_factor: f32,
    include_bounds: bool,
) -> Vec<UiMenuSnapshot> {
    menu_bar_tooltips(app)
        .into_iter()
        .map(|sec| {
            let bounds = lookup_bounds_px_indexed(meta_index, scale_factor, sec.menu_key, include_bounds);
            let items = sec
                .items
                .into_iter()
                .map(|item| {
                    let widget_id = format!("menu.{}", item.command_id);
                    let meta_entry = meta_index.get(widget_id.as_str()).copied();
                    let item_bounds = lookup_bounds_px_indexed(meta_index, scale_factor, &widget_id, include_bounds);
                    let enabled = meta_entry.map_or(item.enabled, |e| e.enabled);
                    let disabled_reason = if enabled {
                        None
                    } else {
                        meta_entry
                            .and_then(|e| e.disabled_reason.clone())
                            .or_else(|| Some(crate::menus::command_disabled_reason_for_app(app, item.command_id).to_owned()))
                    };
                    UiWidgetNode {
                        widget_id,
                        role: String::from("menuitem"),
                        label: item.localized_label.into_owned(),
                        command_id: Some(item.command_id.to_owned()),
                        value: None,
                        enabled,
                        disabled_reason,
                        bounds: item_bounds,
                    }
                })
                .collect();
            UiMenuSnapshot { menu_key: sec.menu_key.to_owned(), title: sec.title.to_owned(), bounds, items }
        })
        .collect()
}

fn build_navigator_snapshot(
    app: &UiApp,
    meta_index: &HashMap<&str, &FrameInspectNodeMeta>,
    scale_factor: f32,
    include_bounds: bool,
) -> Vec<UiNavigatorSheetNode> {
    let mut out = Vec::new();
    for folder in &app.nav.folders {
        let sec_slug = navigator_section_slug(folder.section);
        for entry in &folder.entries {
            let wid = format!("nav.sheet.{}", entry.sheet_id.as_str());
            let bounds = lookup_bounds_px_indexed(meta_index, scale_factor, &wid, include_bounds);
            out.push(UiNavigatorSheetNode {
                widget_id: wid,
                sheet_id: entry.sheet_id.as_str().to_owned(),
                section: sec_slug.to_owned(),
                title: entry.title.clone(),
                selected: entry.is_active,
                role: String::from("treeitem"),
                label: entry.title.clone(),
                enabled: true,
                bounds,
            });
        }
    }
    out
}

fn build_canvas_snapshot(
    app: &UiApp,
    cv: &crate::egui_shell::canvas_view::CanvasViewEguiState,
    meta: &FrameInspectMeta,
    mut nodes: Vec<UiWidgetNode>,
    include_bounds: bool,
) -> Option<Vec<UiWidgetNode>> {
    let doc = app.document();
    if let Some(active_id) = doc.active_sheet_id.as_ref()
        && let Some(gs) = doc.graph_sheet(active_id)
        && let Ok(scene) = app.session().render_sheet_scene(&gs.id)
    {
        let mut seen_ids: HashSet<String> = nodes.iter().map(|n| n.widget_id.clone()).collect();
        let desc = curvebook_chart::FigureDescription::from_graph(gs, &scene, doc);
        let desc_id = String::from("canvas.figure_description");
        if seen_ids.insert(desc_id.clone()) {
            let exact_preview: Vec<_> = desc.exact_values.iter().take(500).collect();
            nodes.push(UiWidgetNode {
                widget_id: desc_id,
                role: String::from("figure"),
                label: desc.overview.clone(),
                command_id: None,
                value: Some(json!({
                    "graph_sheet_id": desc.graph_sheet_id,
                    "title": desc.title,
                    "is_empty_view": desc.is_empty_view,
                    "empty_view_reason": desc.empty_view_reason,
                    "units": { "x": desc.x_unit, "y": desc.y_unit },
                    "omissions": desc.omissions,
                    "signed_comparisons": desc.signed_comparisons,
                    "comparison_unavailable_reason": desc.comparison_unavailable_reason,
                    "exact_values": exact_preview,
                    "exact_values_truncated": desc.exact_values.len() > exact_preview.len(),
                    "caption": desc.caption,
                })),
                enabled: true,
                disabled_reason: None,
                bounds: include_bounds.then(|| cv.last_paper_rect_pt.and_then(|r| clipped_rect_to_bounds_px(r, meta.scale_factor))).flatten(),
            });
        }
        let paper_and_scene =
            cv.last_active_paper_sheet_id.as_ref().filter(|id| *id == &gs.id).and_then(|_| cv.last_paper_rect_pt.zip(cv.last_scene_size_pt));
        for pt in scene.plotted_points.iter().take(500) {
            let wid = if pt.source_cell.subcol > 0 {
                format!("canvas.point.{}.{}.{}", pt.source_cell.col, pt.source_cell.row, pt.source_cell.subcol)
            } else {
                format!("canvas.point.{}.{}", pt.source_cell.col, pt.source_cell.row)
            };
            if !seen_ids.insert(wid.clone()) {
                continue;
            }
            let bounds = if include_bounds
                && let Some((paper_rect, [sw, sh])) = paper_and_scene
                && sw > 0.0
                && sh > 0.0
            {
                let sx = f64::from(paper_rect.left()) + (pt.center_pt.x / sw) * f64::from(paper_rect.width());
                let sy = f64::from(paper_rect.top()) + (pt.center_pt.y / sh) * f64::from(paper_rect.height());
                let r_pt = (pt.radius_pt / sw * f64::from(paper_rect.width())).max(4.0);
                #[allow(clippy::cast_possible_truncation)]
                let rect = Rect::from_center_size(Pos2::new(sx as f32, sy as f32), Vec2::splat((r_pt * 2.0) as f32));
                clipped_rect_to_bounds_px(rect, meta.scale_factor)
            } else {
                None
            };
            nodes.push(UiWidgetNode {
                widget_id: wid,
                role: String::from("point"),
                label: pt.series_label.clone(),
                command_id: Some(String::from("ui.brush.point")),
                value: Some(json!({
                    "sheet_id": pt.source_cell.sheet_id.as_str(),
                    "row": pt.source_cell.row,
                    "col": pt.source_cell.col,
                    "subcol": pt.source_cell.subcol,
                    "summary": pt.value_summary,
                })),
                enabled: true,
                disabled_reason: None,
                bounds,
            });
        }
    }
    if nodes.is_empty() { None } else { Some(nodes) }
}

fn build_grid_selection_snapshot(app: &UiApp) -> GridSelectionSnapshot {
    let doc = app.document();
    let active_ds = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id));
    let matches_active = active_ds.is_some_and(|ds| app.grid.selection_belongs_to(&ds.id));
    let selected_coords: Vec<GridCoordSnapshot> = active_ds
        .map(|ds| app.grid.all_selected_coords(ds).into_iter().take(MAX_INSPECT_SELECTED_COORDS).map(GridCoordSnapshot::from).collect())
        .unwrap_or_default();
    let sheet_coords = active_ds.map_or(&[][..], |ds| app.grid.selected_coords_for_sheet(&ds.id));
    let active_cell = active_ds.and_then(|ds| app.grid.active_cell_for_sheet(&ds.id));
    let anchor_cell = active_ds.and_then(|ds| app.grid.anchor_cell_for_sheet(&ds.id));
    let selected_cells_count = if !matches_active {
        0
    } else if !sheet_coords.is_empty() {
        sheet_coords.len()
    } else if let (Some(ds), Some(a), Some(b)) = (active_ds, anchor_cell, active_cell) {
        selection_cell_count(ds, a, b)
    } else {
        0
    };
    GridSelectionSnapshot {
        active_cell: active_cell.map(GridCoordSnapshot::from),
        anchor_cell: anchor_cell.map(GridCoordSnapshot::from),
        selected_rows: active_ds
            .map(|ds| app.grid.selected_rows_for_sheet(&ds.id).iter().copied().take(MAX_INSPECT_SELECTED_COORDS).collect())
            .unwrap_or_default(),
        selected_coords,
        selected_cells_count,
        quick_stats: matches_active.then_some(app.grid.quick_stats).flatten(),
    }
}

/// Build a [`UiTreeSnapshot`] (`ui.inspect`) directly from settled `egui` AccessKit output and
/// [`FrameInspectMeta`].
#[must_use]
pub fn build_ui_tree_snapshot_from_egui(
    app: &UiApp,
    meta: &FrameInspectMeta,
    accesskit_update: Option<&egui::accesskit::TreeUpdate>,
    scope: Option<&str>,
    include_bounds: bool,
    metrics: ViewportMetrics,
) -> UiTreeSnapshot {
    build_ui_tree_snapshot_from_egui_with_views(app, &app.egui_views, meta, accesskit_update, scope, include_bounds, metrics)
}

/// Input bundle for building a [`UiTreeSnapshot`] from a live settled `egui` window frame.
pub struct LiveInspectSnapshotInput<'a> {
    pub app: &'a UiApp,
    pub views: &'a EguiShellViewState,
    pub meta: &'a FrameInspectMeta,
    pub focused_egui_id: Option<egui::Id>,
    pub host_close_dialog_open: bool,
    pub scope: Option<&'a str>,
    pub include_bounds: bool,
    pub metrics: ViewportMetrics,
}

/// Build a [`UiTreeSnapshot`] (`ui.inspect`) directly from a live settled window's
/// [`FrameInspectMeta`], [`EguiShellViewState`], and active `egui::Context` focus.
#[must_use]
pub fn build_live_ui_tree_snapshot(input: LiveInspectSnapshotInput<'_>) -> UiTreeSnapshot {
    build_ui_tree_snapshot_inner(UiTreeSnapshotInput {
        app: input.app,
        views: input.views,
        meta: input.meta,
        accesskit_update: None,
        live_focused_egui_id: input.focused_egui_id,
        host_close_dialog_open: input.host_close_dialog_open,
        scope: input.scope,
        include_bounds: input.include_bounds,
    })
}

/// Build a [`UiTreeSnapshot`] (`ui.inspect`) using the freshly rendered [`EguiShellViewState`]
/// alongside [`FrameInspectMeta`] and AccessKit output.
#[must_use]
pub fn build_ui_tree_snapshot_from_egui_with_views(
    app: &UiApp,
    views: &EguiShellViewState,
    meta: &FrameInspectMeta,
    accesskit_update: Option<&egui::accesskit::TreeUpdate>,
    scope: Option<&str>,
    include_bounds: bool,
    _metrics: ViewportMetrics,
) -> UiTreeSnapshot {
    build_ui_tree_snapshot_inner(UiTreeSnapshotInput {
        app,
        views,
        meta,
        accesskit_update,
        live_focused_egui_id: None,
        host_close_dialog_open: false,
        scope,
        include_bounds,
    })
}

struct UiTreeSnapshotInput<'a> {
    app: &'a UiApp,
    views: &'a EguiShellViewState,
    meta: &'a FrameInspectMeta,
    accesskit_update: Option<&'a egui::accesskit::TreeUpdate>,
    live_focused_egui_id: Option<egui::Id>,
    host_close_dialog_open: bool,
    scope: Option<&'a str>,
    include_bounds: bool,
}

fn build_ui_tree_snapshot_inner(input: UiTreeSnapshotInput<'_>) -> UiTreeSnapshot {
    let UiTreeSnapshotInput { app, views, meta, accesskit_update, live_focused_egui_id, host_close_dialog_open, scope, include_bounds } = input;
    let doc = app.document();
    let ak = AccessKitLookup::from_update(accesskit_update);

    let mut focus_widget_id = app.focus_widget_id.clone();
    if let Some(focused_ak_id) = ak.focus
        && let Some(entry) = meta.find_by_accesskit_id(focused_ak_id)
    {
        focus_widget_id = Some(entry.widget_id.clone());
    } else if let Some(focused_egui_id) = live_focused_egui_id
        && let Some(entry) = meta.find_by_egui_id(focused_egui_id)
    {
        focus_widget_id = Some(entry.widget_id.clone());
    }

    let collect_scope = |tag: &str| -> Vec<UiWidgetNode> {
        meta.entries
            .iter()
            .filter(|e| entry_belongs_to_scope(e, tag))
            .map(|e| widget_node_from_meta(e, &ak, meta.scale_factor, include_bounds))
            .collect()
    };

    let meta_index = build_meta_index(meta);
    let toolbar = scope_wants(scope, "toolbar").then(|| collect_scope("toolbar"));

    let dialog = build_dialog_snapshot_from_meta(app, views, meta, &ak, include_bounds, host_close_dialog_open);
    let active_dialog = dialog.as_ref().map_or_else(|| String::from("none"), |d| d.dialog_kind.clone());

    let tabs = if scope_wants(scope, "tabs") {
        let mut combined = collect_scope("tabs");
        let mut seen_tabs: HashSet<String> = combined.iter().map(|n| n.widget_id.clone()).collect();
        if let Some(rs) = doc.active_sheet_id.as_ref().and_then(|id| doc.result_sheet(id)) {
            let active_idx = if rs.tabs.is_empty() { 0 } else { app.canvas_dialogs.result_view.active_tab_index.min(rs.tabs.len() - 1) };
            let modal_active = dialog.is_some();
            for (idx, tab) in rs.tabs.iter().enumerate() {
                let wid = format!("result.tab.{}", tab.id);
                if seen_tabs.insert(wid.clone()) {
                    let bounds = lookup_bounds_px_indexed(&meta_index, meta.scale_factor, &wid, include_bounds);
                    combined.push(UiWidgetNode {
                        widget_id: wid,
                        role: String::from("tab"),
                        label: tab.title.clone(),
                        command_id: None,
                        value: Some(json!({ "selected": idx == active_idx, "index": idx, "tab_id": tab.id })),
                        enabled: !modal_active,
                        disabled_reason: modal_active.then(|| String::from("modal dialog is active")),
                        bounds,
                    });
                }
            }
        }
        if let Some(ref dlg) = dialog {
            for dt in &dlg.tabs {
                if seen_tabs.insert(dt.widget_id.clone()) {
                    combined.push(dt.clone());
                }
            }
        }
        if combined.is_empty() { None } else { Some(combined) }
    } else {
        None
    };

    let dialog_out = if scope_wants(scope, "dialog") { dialog } else { None };

    let grid_cells = scope_wants(scope, "grid")
        .then(|| build_egui_grid_cells_snapshot(app, &meta_index, meta.scale_factor, include_bounds, collect_scope("grid")))
        .flatten();

    let menus: Option<Vec<UiMenuSnapshot>> =
        scope_wants(scope, "menus").then(|| build_menus_snapshot(app, &meta_index, meta.scale_factor, include_bounds));
    let navigator_sheets: Option<Vec<UiNavigatorSheetNode>> =
        scope_wants(scope, "navigator").then(|| build_navigator_snapshot(app, &meta_index, meta.scale_factor, include_bounds));

    let canvas_elements = if scope_wants(scope, "canvas") {
        build_canvas_snapshot(app, &views.canvas_view, meta, collect_scope("canvas"), include_bounds)
    } else {
        None
    };

    let active_sheet_id = doc.active_sheet_id.as_ref().map(|id| id.as_str().to_owned());
    let active_sheet_kind = doc.active_sheet_id.as_ref().and_then(|id| {
        if doc.data_sheet(id).is_some() {
            Some(String::from("data"))
        } else if doc.info_sheet(id).is_some() {
            Some(String::from("info"))
        } else if doc.result_sheet(id).is_some() {
            Some(String::from("result"))
        } else if doc.graph_sheet(id).is_some() {
            Some(String::from("graph"))
        } else if doc.layout_sheet(id).is_some() {
            Some(String::from("layout"))
        } else {
            None
        }
    });

    let egui_or_ak_focused =
        ak.focus.and_then(|id| meta.find_by_accesskit_id(id)).is_some() || live_focused_egui_id.and_then(|id| meta.find_by_egui_id(id)).is_some();
    if !egui_or_ak_focused
        && focus_widget_id.as_deref().is_some_and(|wid| wid.starts_with("grid."))
        && (active_dialog != "none" || active_sheet_kind.as_deref() != Some("data"))
    {
        focus_widget_id = None;
    }

    let cursor_readout = if matches!(active_sheet_kind.as_deref(), Some("graph" | "layout")) { app.interaction.last_logical_pos } else { None };

    let brushed_points = app
        .brushed_points
        .iter()
        .map(|p| BrushedPointSnapshot { sheet_id: p.sheet_id.as_str().to_owned(), row: p.row, col: p.col, subcol: p.subcol })
        .collect();

    let result_diagnostic_banner = doc.active_sheet_id.as_ref().and_then(|id| doc.result_sheet(id)).and_then(AssumptionDiagnosticBanner::from_result);
    let import_warnings_open = app.import_warnings.panel_open || app.canvas_dialogs.active_dialog == ActiveDialog::ImportWarnings;
    let import_warnings = if !app.import_warnings.warnings.is_empty() || import_warnings_open {
        Some(crate::inspect::ImportWarningsSnapshot {
            open: import_warnings_open,
            command_id: app.import_warnings.command_id.clone(),
            source_label: app.import_warnings.source_label.clone(),
            warnings: app.import_warnings.warnings.clone(),
        })
    } else {
        None
    };

    let mut live_announcements: Vec<crate::inspect::UiLiveAnnouncement> = views
        .center_stage
        .live_announcements
        .iter()
        .chain(views.canvas_view.live_announcements.iter())
        .chain(views.center_stage.secondary_canvas_view.live_announcements.iter())
        .cloned()
        .collect();
    live_announcements.sort_by_key(|a| a.seq);

    UiTreeSnapshot {
        active_sheet_id,
        active_sheet_kind,
        active_dialog,
        focus_widget_id,
        zoom: app.canvas_dialogs.effective_zoom_and_pan().0,
        undo_depth: app.session().undo_depth(),
        redo_depth: app.session().redo_depth(),
        dirty: app.session().is_dirty(),
        cursor_readout,
        grid_selection: if scope_wants(scope, "grid") {
            build_grid_selection_snapshot(app)
        } else {
            GridSelectionSnapshot {
                active_cell: None,
                anchor_cell: None,
                selected_rows: Vec::new(),
                selected_coords: Vec::new(),
                selected_cells_count: 0,
                quick_stats: None,
            }
        },
        brushed_points,
        status_banner: app.canvas_dialogs.active_notice().map(|n| n.message.clone()).or_else(|| app.canvas_dialogs.status_banner.clone()),
        context_menu_target: app.interaction.context_menu_target.clone(),
        result_diagnostic_banner,
        import_warnings,
        menus,
        toolbar,
        navigator_sheets,
        tabs,
        canvas_elements,
        grid_cells,
        dialog: dialog_out,
        live_announcements,
    }
}

fn build_egui_grid_cells_snapshot(
    app: &UiApp,
    meta_index: &HashMap<&str, &FrameInspectNodeMeta>,
    scale_factor: f32,
    include_bounds: bool,
    mut egui_grid: Vec<UiWidgetNode>,
) -> Option<Vec<UiWidgetNode>> {
    let ds = app.document().active_sheet_id.as_ref().and_then(|id| app.document().data_sheet(id))?;

    let mut seen_ids: HashSet<String> = egui_grid.iter().map(|n| n.widget_id.clone()).collect();

    // Alias `grid.xcell.{r}.{s}` -> `grid.x.{r}.{s}` when absent so legacy callers resolve bounds.
    let mut x_aliases = Vec::new();
    for node in &egui_grid {
        if let Some(rest) = node.widget_id.strip_prefix("grid.xcell.") {
            let alias_id = format!("grid.x.{rest}");
            if seen_ids.insert(alias_id.clone()) {
                let mut alias = node.clone();
                alias.widget_id = alias_id;
                x_aliases.push(alias);
            }
        }
    }
    egui_grid.extend(x_aliases);

    if let TableArchetype::MultipleVariables(mv) = &ds.archetype {
        for (col_idx, var) in mv.variables.iter().enumerate() {
            let wid = format!("formula_bar.open_col.{col_idx}");
            if seen_ids.insert(wid.clone()) {
                let bounds = lookup_bounds_px_indexed(meta_index, scale_factor, &format!("mv_formula.role_badge.{col_idx}"), include_bounds);
                egui_grid.push(UiWidgetNode {
                    widget_id: wid,
                    role: String::from("button"),
                    label: format!("Formula Bar ({})", var.title),
                    command_id: Some(String::from("ui.table.openFormulaBar")),
                    value: None,
                    enabled: !ds.frozen,
                    disabled_reason: ds.frozen.then_some(String::from("sheet is frozen")),
                    bounds,
                });
            }
        }
    }

    if app.grid.formula_bar.active || matches!(ds.archetype, TableArchetype::MultipleVariables(_)) {
        let fb = &app.grid.formula_bar;
        let base_enabled = !ds.frozen && fb.active;
        let base_reason = if ds.frozen {
            Some(String::from("sheet is frozen"))
        } else if !fb.active {
            Some(String::from("Formula bar is inactive"))
        } else {
            None
        };
        let commit_reason =
            base_reason.clone().or_else(|| (!fb.is_valid).then(|| fb.parse_error.clone().unwrap_or_else(|| String::from("Formula is invalid"))));
        let fb_nodes = [
            ("formula_bar.input", "textbox", "Formula Bar Input", Some(json!(fb.input)), base_enabled, base_reason.clone()),
            ("formula_bar.commit", "button", "Apply Formula", None, base_enabled && fb.is_valid, commit_reason),
            ("formula_bar.cancel", "button", "Cancel Formula", None, base_enabled, base_reason),
        ];
        for (wid, role, label, val, enabled, disabled_reason) in fb_nodes {
            if seen_ids.contains(wid) {
                if let Some(existing) = egui_grid.iter_mut().find(|n| n.widget_id == wid) {
                    existing.enabled = enabled;
                    existing.disabled_reason = disabled_reason;
                }
            } else {
                seen_ids.insert(String::from(wid));
                egui_grid.push(UiWidgetNode {
                    widget_id: String::from(wid),
                    role: String::from(role),
                    label: String::from(label),
                    command_id: None,
                    value: val,
                    enabled,
                    disabled_reason,
                    bounds: lookup_bounds_px_indexed(meta_index, scale_factor, wid, include_bounds),
                });
            }
        }
    }

    Some(egui_grid)
}
