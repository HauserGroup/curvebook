//! Graph Inspector `Legend`, `Annotations`, and `Canvas` tabs (`R10.40`).

use curvebook_doc::{EquationDisplayMode, GraphAnnotation, GraphSheet, PairwiseDisplayMode};
use curvebook_palette::{CanvasPreviewFilter, Rgba8};
use egui::{Id, Key, Vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::egui_shell::ui_kit::{ChoiceRowSpec, TooltipMode, choice_row};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, UiIntent, widgets};
use crate::i18n::tr;
use crate::inspect::ZLayer;

use super::super::helpers::{
    MediaControlsSpec, StudioButtonSpec, StudioChipSpec, StudioTextInputSpec, render_canvas_media_buttons, studio_chip, studio_disclosure_button,
    studio_full_button, studio_text_input,
};
use super::super::{TrailingStudioContext, TrailingStudioEguiState};

const PAPER_CREAM: Rgba8 = Rgba8 { r: 255, g: 251, b: 235, a: 255 };
const PAPER_SLATE: Rgba8 = Rgba8 { r: 241, g: 245, b: 249, a: 255 };

pub(super) fn render_legends_tab(
    ui: &mut egui::Ui,
    app: &UiApp,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let gap = tokens.metrics.space_xs;
    widgets::subheader(ui, "Legend Configuration");
    let mut legend = gs.spec.legend;
    if choice_row(
        ui,
        tokens,
        meta,
        ChoiceRowSpec {
            widget_id: "inspector.graph.legend_visible",
            label: "Show legend",
            checked: legend.visible,
            is_radio: false,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::Workspace,
            value: Value::Bool(legend.visible),
            tooltip_mode: TooltipMode::Standard,
        },
    ) {
        legend.visible = !legend.visible;
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "legend": legend } }));
    }

    if choice_row(
        ui,
        tokens,
        meta,
        ChoiceRowSpec {
            widget_id: "inspector.graph.legend_border",
            label: "Legend border box",
            checked: legend.bordered,
            is_radio: false,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some("modal dialog is active"),
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::Workspace,
            value: Value::Bool(legend.bordered),
            tooltip_mode: TooltipMode::Standard,
        },
    ) {
        legend.bordered = !legend.bordered;
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "legend": legend } }));
    }

    ui.add_space(gap);
    widgets::dim_label(ui, "Legend Position");
    let cw = gs.spec.canvas_size_pt.width;
    let ch = gs.spec.canvas_size_pt.height;
    let presets = [
        ("auto", "Auto", None),
        ("top_right", "Top Right", Some(((cw - 110.0).max(20.0), 28.0))),
        ("top_left", "Top Left", Some((62.0, 28.0))),
        ("bottom_right", "Bottom Right", Some(((cw - 110.0).max(20.0), (ch - 64.0).max(32.0)))),
        ("bottom_left", "Bottom Left", Some((62.0, (ch - 64.0).max(32.0)))),
    ];
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for (slug, lbl, pos_opt) in presets {
            let selected = match (legend.position_pt, pos_opt) {
                (None, None) => true,
                (Some(cur), Some(target)) => (cur.0 - target.0).abs() < 2.0 && (cur.1 - target.1).abs() < 2.0,
                _ => false,
            };
            if studio_chip(
                row,
                tokens,
                meta,
                &StudioChipSpec {
                    label: lbl,
                    tooltip: "Set legend position on graph",
                    max_w: 96.0,
                    selected,
                    enabled: ctx_in.enabled && legend.visible,
                    border_override: None,
                    widget_id: &format!("inspector.graph.legend_pos.{slug}"),
                    role: "button",
                    command_id: Some("graph.setSpec"),
                    disabled_reason: (!legend.visible).then_some("Show legend first"),
                },
            ) {
                let mut next_leg = legend;
                next_leg.position_pt = pos_opt;
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "legend": next_leg } }));
            }
        }
    });

    // Selected series legend label editor
    let sel_idx = state.graph_series_index;
    if let Some(series) = gs.spec.series.get(sel_idx) {
        ui.add_space(gap);
        widgets::dim_label(ui, &format!("Series {} Legend Label", sel_idx + 1));
        let lbl_id = Id::unique(("inspector_legend_label", gs.id.as_str(), sel_idx));
        let sync_key = (gs.id.clone(), sel_idx, app.mutation_seq());
        if state.graph_inspector.legend_synced_key.as_ref() != Some(&sync_key) && !ui.ctx().memory(|m| m.has_focus(lbl_id)) {
            state.graph_inspector.legend_synced_key = Some(sync_key);
            state.graph_inspector.legend_label_draft = series.legend_label.clone().unwrap_or_default();
        }
        let w = ui.available_width().max(80.0);
        let resp = studio_text_input(
            ui,
            tokens,
            meta,
            &mut state.graph_inspector.legend_label_draft,
            &StudioTextInputSpec {
                id: lbl_id,
                widget_id: "inspector.graph.legend_label",
                label: "Series Legend Label",
                hint: "Auto (column title)",
                width: w,
                enabled: ctx_in.enabled,
            },
        );
        let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
        if ctx_in.enabled && (resp.lost_focus() || (enter_pressed && resp.has_focus())) {
            let trimmed = state.graph_inspector.legend_label_draft.trim();
            let next_opt = (!trimmed.is_empty()).then(|| trimmed.to_owned());
            if next_opt != series.legend_label {
                intents.push_engine("graph.setSeries", json!({ "sheet_id": gs.id.as_str(), "series_index": sel_idx, "legend_label": next_opt }));
            }
        }
    }

    ui.add_space(tokens.metrics.space_sm);
    widgets::subheader(ui, "Pairwise Significance & CLD");
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for (mode, lbl) in [
            (PairwiseDisplayMode::BracketsOnly, "Brackets"),
            (PairwiseDisplayMode::CompactLetterDisplayOnly, "CLD"),
            (PairwiseDisplayMode::BracketsAndCompactLetterDisplay, "Both"),
        ] {
            let wid = format!("inspector.graph.pw.{lbl}");
            if studio_chip(
                row,
                tokens,
                meta,
                &StudioChipSpec {
                    label: lbl,
                    tooltip: "Set pairwise significance display mode",
                    max_w: 68.0,
                    selected: gs.spec.pairwise_display_mode == mode,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: &wid,
                    role: "button",
                    command_id: Some("graph.setSpec"),
                    disabled_reason: None,
                },
            ) {
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "pairwise_display_mode": mode } }));
            }
        }
    });

    ui.add_space(tokens.metrics.space_sm);
    widgets::divider(ui);
    ui.add_space(gap);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: "Pairwise & CLD",
            tooltip: "Open Pairwise Significance & CLD dialog",
            selected: false,
            enabled: ctx_in.enabled,
            primary: false,
            widget_id: "inspector.graph.more_pairwise",
            command_id: Some("ui.graph.pairwise.open"),
            disabled_reason: None,
        },
    ) {
        intents.push_ui("ui.graph.pairwise.open", json!({ "sheet_id": gs.id.as_str() }));
    }
}

pub(super) fn render_annotations_tab(
    ui: &mut egui::Ui,
    app: &UiApp,
    gs: &GraphSheet,
    state: &mut TrailingStudioEguiState,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    let doc = app.document();

    widgets::subheader(ui, &format!("Annotations ({})", gs.spec.annotations.len()));
    if gs.spec.annotations.is_empty() {
        widgets::dim_label(ui, "No annotations on this graph yet.");
    } else {
        for (idx, ann) in gs.spec.annotations.iter().enumerate() {
            let summary = match ann {
                GraphAnnotation::TextBox { markdown, .. } => format!("Text: {markdown}"),
                GraphAnnotation::LineOrArrow { arrowhead, .. } => {
                    if *arrowhead {
                        String::from("Arrow")
                    } else {
                        String::from("Line")
                    }
                }
                GraphAnnotation::Shape { kind, .. } => format!("Shape: {kind:?}"),
                GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. } => format!("Table: {}", result_sheet_id.as_str()),
                GraphAnnotation::ModelEquation { result_sheet_id, .. } => format!("Equation: {}", result_sheet_id.as_str()),
                GraphAnnotation::EmbeddedImage { asset_id, .. } => format!("Image: {asset_id}"),
            };
            let wid = format!("inspector.graph.annot.remove.{idx}");
            if studio_full_button(
                ui,
                tokens,
                meta,
                &StudioButtonSpec {
                    label: &format!("✕ {summary}"),
                    tooltip: "Remove annotation",
                    selected: false,
                    enabled: ctx_in.enabled,
                    primary: false,
                    widget_id: &wid,
                    command_id: Some("graph.setSpec"),
                    disabled_reason: None,
                },
            ) {
                let mut next_annots = gs.spec.annotations.clone();
                next_annots.remove(idx);
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": next_annots } }));
            }
        }
    }

    ui.add_space(tokens.metrics.space_sm);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: "+ Add Model Equation",
            tooltip: "Insert live regression equation callout",
            selected: false,
            enabled: ctx_in.enabled && !doc.result_sheets.is_empty(),
            primary: false,
            widget_id: "inspector.graph.add_equation",
            command_id: Some("ui.graph.insertModelEquation"),
            disabled_reason: doc.result_sheets.is_empty().then_some("no result sheets available"),
        },
    ) {
        intents.push_ui("ui.graph.insertModelEquation", json!({ "sheet_id": gs.id.as_str() }));
    }

    ui.add_space(gap);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: "Format Selected Points",
            tooltip: "Customize individual brushed or selected data points",
            selected: false,
            enabled: ctx_in.enabled,
            primary: false,
            widget_id: "inspector.graph.format_points",
            command_id: Some("ui.formatPoints.open"),
            disabled_reason: None,
        },
    ) {
        intents.push_ui("ui.formatPoints.open", json!({ "sheet_id": gs.id.as_str() }));
    }

    // Collapsible Advanced: Series Value Annotations / Model Equation Display Mode
    ui.add_space(tokens.metrics.space_sm);
    if studio_disclosure_button(
        ui,
        tokens,
        meta,
        "inspector.graph.annotations.advanced_toggle",
        tr(locale, "inspector.advanced"),
        state.graph_inspector.annotations_advanced_open,
        ctx_in.enabled,
    ) {
        state.graph_inspector.annotations_advanced_open = !state.graph_inspector.annotations_advanced_open;
    }

    if state.graph_inspector.annotations_advanced_open {
        ui.add_space(gap);
        widgets::dim_label(ui, tr(locale, "fg.annotations.heading"));
        let cur_eq_mode = gs.spec.annotations.iter().find_map(|ann| match ann {
            GraphAnnotation::ModelEquation { mode, .. } => Some(*mode),
            _ => None,
        });
        if let Some(active_mode) = cur_eq_mode {
            ui.horizontal_wrapped(|row| {
                row.spacing_mut().item_spacing = Vec2::splat(gap);
                for (slug, lbl, mode) in
                    [("substituted", "Substituted", EquationDisplayMode::Substituted), ("symbolic", "Symbolic", EquationDisplayMode::Symbolic)]
                {
                    if studio_chip(
                        row,
                        tokens,
                        meta,
                        &StudioChipSpec {
                            label: lbl,
                            tooltip: "Switch model equation annotation display mode",
                            max_w: 96.0,
                            selected: active_mode == mode,
                            enabled: ctx_in.enabled,
                            border_override: None,
                            widget_id: &format!("inspector.graph.equation.{slug}"),
                            role: "button",
                            command_id: Some("graph.setSpec"),
                            disabled_reason: None,
                        },
                    ) {
                        let mut next_annots = gs.spec.annotations.clone();
                        for ann in &mut next_annots {
                            if let GraphAnnotation::ModelEquation { mode: m, .. } = ann {
                                *m = mode;
                            }
                        }
                        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": next_annots } }));
                    }
                }
            });
        } else {
            widgets::dim_label(ui, tr(locale, "fg.annotations.empty"));
        }
    }
}

pub(super) fn render_canvas_tab(
    ui: &mut egui::Ui,
    app: &UiApp,
    gs: &GraphSheet,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let gap = tokens.metrics.space_xs;
    widgets::subheader(ui, "Canvas & Publication Presets");
    widgets::dim_label(ui, &format!("{:.1} × {:.1} pt", gs.spec.canvas_size_pt.width, gs.spec.canvas_size_pt.height));

    ui.add_space(gap);
    widgets::dim_label(ui, "Paper Background");
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for (slug, lbl, fill_val) in [
            ("white", "White", Some(Rgba8::WHITE)),
            ("cream", "Cream", Some(PAPER_CREAM)),
            ("slate", "Slate", Some(PAPER_SLATE)),
            ("transparent", "None", None),
        ] {
            let wid = format!("inspector.graph.paper_fill.{slug}");
            let selected = gs.spec.paper_fill == fill_val;
            if studio_chip(
                row,
                tokens,
                meta,
                &StudioChipSpec {
                    label: lbl,
                    tooltip: "Set graph outer paper background fill",
                    max_w: 54.0,
                    selected,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: &wid,
                    role: "button",
                    command_id: Some("graph.setSpec"),
                    disabled_reason: None,
                },
            ) {
                let next_fill = fill_val.map_or(Value::Null, |c| json!(c));
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "paper_fill": next_fill }));
            }
        }
    });

    ui.add_space(gap);
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for (preset, lbl) in
            [("SingleColumn88mm", "88 mm"), ("ColumnAndHalf130mm", "130 mm"), ("DoubleColumn180mm", "180 mm"), ("Slide16x9", "16:9 Slide")]
        {
            let wid = format!("inspector.graph.canvas_preset.{preset}");
            if studio_chip(
                row,
                tokens,
                meta,
                &StudioChipSpec {
                    label: lbl,
                    tooltip: "Apply publication canvas preset",
                    max_w: 72.0,
                    selected: false,
                    enabled: ctx_in.enabled,
                    border_override: None,
                    widget_id: &wid,
                    role: "button",
                    command_id: Some("graph.applyCanvasPreset"),
                    disabled_reason: None,
                },
            ) {
                intents.push_engine("graph.applyCanvasPreset", json!({ "sheet_id": gs.id.as_str(), "preset": preset }));
            }
        }
    });

    ui.add_space(gap);
    let is_gray = app.preview_filter == CanvasPreviewFilter::GrayscalePrint;
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: if is_gray { "Grayscale Print Preview: On" } else { "Grayscale Print Preview: Off" },
            tooltip: "Toggle grayscale publication readability preview",
            selected: is_gray,
            enabled: ctx_in.enabled,
            primary: false,
            widget_id: "inspector.graph.grayscale_toggle",
            command_id: Some("ui.previewFilter.set"),
            disabled_reason: None,
        },
    ) {
        intents.push(UiIntent::SetPreviewFilter { filter: if is_gray { CanvasPreviewFilter::Normal } else { CanvasPreviewFilter::GrayscalePrint } });
    }

    render_graph_canvas_media_controls(ui, app, gs, ctx_in, meta, intents);

    ui.add_space(tokens.metrics.space_sm);
    widgets::divider(ui);
    ui.add_space(gap);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: "Export Figure",
            tooltip: "Open Figure Export dialog (PDF / SVG / PNG)",
            selected: false,
            enabled: ctx_in.enabled,
            primary: true,
            widget_id: "inspector.graph.export_fig",
            command_id: Some("ui.export.figure.open"),
            disabled_reason: None,
        },
    ) {
        intents.push_ui("ui.export.figure.open", json!({ "sheet_id": gs.id.as_str() }));
    }
}

fn render_graph_canvas_media_controls(
    ui: &mut egui::Ui,
    app: &UiApp,
    gs: &GraphSheet,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let sel = ctx_in.selected_graph_annotation;
    let img_idx = sel
        .filter(|&i| matches!(gs.spec.annotations.get(i), Some(GraphAnnotation::EmbeddedImage { .. })))
        .or_else(|| gs.spec.annotations.iter().position(|a| matches!(a, GraphAnnotation::EmbeddedImage { .. })));
    let table_idx = sel
        .filter(|&i| matches!(gs.spec.annotations.get(i), Some(GraphAnnotation::EmbeddedResultTable { .. })))
        .or_else(|| gs.spec.annotations.iter().position(|a| matches!(a, GraphAnnotation::EmbeddedResultTable { .. })));
    render_canvas_media_buttons(
        ui,
        app,
        MediaControlsSpec { prefix: "canvas", sheet_id: &gs.id, insert_cmd: "graph.insertImage", idx_key: "annotation_index", img_idx, table_idx },
        ctx_in,
        meta,
        intents,
    );
}
