//! Graph Inspector `Legend`, `Annotations`, and `Canvas` tabs (`R10.40`).

use curvebook_doc::{EquationDisplayMode, GraphAnnotation, GraphSheet, PairwiseDisplayMode};
use curvebook_palette::{CanvasPreviewFilter, Rgba8};
use egui::{Id, Key, Vec2};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::{build_auto_add_brackets_intent, resolve_compatible_pairwise_results};
use crate::egui_shell::results_view::disambiguated_sheet_choice_labels;
use crate::egui_shell::ui_kit::{
    ActionMenuAnchor, ActionMenuEntry, ActionMenuItem, ActionMenuSpec, SegmentedOption, SwitchRowSpec, TooltipMode, action_menu_popup,
    segmented_control, switch_row,
};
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
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    widgets::subheader_name(ui, tr(locale, "inspector.legend.heading"));
    let mut legend = gs.spec.legend;
    if switch_row(
        ui,
        tokens,
        meta,
        SwitchRowSpec {
            widget_id: "inspector.graph.legend_visible",
            label: tr(locale, "inspector.legend.show"),
            checked: legend.visible,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            tooltip: None,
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

    if switch_row(
        ui,
        tokens,
        meta,
        SwitchRowSpec {
            widget_id: "inspector.graph.legend_border",
            label: tr(locale, "inspector.legend.border_box"),
            checked: legend.bordered,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            tooltip: None,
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
    widgets::dim_name(ui, tr(locale, "inspector.legend.position"));
    let cw = gs.spec.canvas_size_pt.width;
    let ch = gs.spec.canvas_size_pt.height;
    let presets = [
        ("auto", tr(locale, "axes.auto"), None),
        ("top_right", tr(locale, "inspector.legend.pos.top_right"), Some(((cw - 110.0).max(20.0), 28.0))),
        ("top_left", tr(locale, "inspector.legend.pos.top_left"), Some((62.0, 28.0))),
        ("bottom_right", tr(locale, "inspector.legend.pos.bottom_right"), Some(((cw - 110.0).max(20.0), (ch - 64.0).max(32.0)))),
        ("bottom_left", tr(locale, "inspector.legend.pos.bottom_left"), Some((62.0, (ch - 64.0).max(32.0)))),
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
                    tooltip: tr(locale, "studio.tip.legend_pos"),
                    max_w: 120.0,
                    selected,
                    pick_one: true,
                    enabled: ctx_in.enabled && legend.visible,
                    border_override: None,
                    widget_id: &format!("inspector.graph.legend_pos.{slug}"),
                    role: "button",
                    command_id: Some("graph.setSpec"),
                    disabled_reason: (!legend.visible).then_some(tr(locale, "studio.tip.legend_show_first")),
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
        widgets::dim_name(ui, &format!("{} ({} {})", tr(locale, "inspector.legend.series_label"), tr(locale, "inspector.graph.series"), sel_idx + 1));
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
                label: tr(locale, "inspector.legend.series_label"),
                hint: tr(locale, "inspector.legend.label_hint"),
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

    widgets::subheader_name(ui, &format!("{} ({})", tr(locale, "inspector.graph.tab.annotations"), gs.spec.annotations.len()));
    if gs.spec.annotations.is_empty() {
        widgets::dim_name(ui, tr(locale, "inspector.annotations.empty"));
    } else {
        for (idx, ann) in gs.spec.annotations.iter().enumerate() {
            let summary = match ann {
                GraphAnnotation::TextBox { markdown, .. } => format!("{}: {markdown}", tr(locale, "inspector.text")),
                GraphAnnotation::LineOrArrow { arrowhead, .. } => {
                    if *arrowhead {
                        tr(locale, "inspector.annotations.kind.arrow").to_owned()
                    } else {
                        tr(locale, "inspector.graph.line").to_owned()
                    }
                }
                GraphAnnotation::Shape { kind, .. } => format!("{}: {kind:?}", tr(locale, "inspector.annotations.kind.shape")),
                GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. } => {
                    format!("{}: {}", tr(locale, "import_preview.table_generic"), result_sheet_id.as_str())
                }
                GraphAnnotation::ModelEquation { result_sheet_id, .. } => {
                    format!("{}: {}", tr(locale, "inspector.annotations.kind.equation"), result_sheet_id.as_str())
                }
                GraphAnnotation::EmbeddedImage { asset_id, .. } => format!("{}: {asset_id}", tr(locale, "inspector.annotations.kind.image")),
            };
            let wid = format!("inspector.graph.annot.remove.{idx}");
            if studio_full_button(
                ui,
                tokens,
                meta,
                &StudioButtonSpec {
                    label: &format!("✕ {summary}"),
                    tooltip: tr(locale, "studio.tip.remove_annotation"),
                    selected: false,
                    pick_one: false,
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
            label: tr(locale, "inspector.annotations.add_equation"),
            tooltip: tr(locale, "studio.tip.insert_model_eq"),
            selected: false,
            pick_one: false,
            enabled: ctx_in.enabled && !doc.result_sheets.is_empty(),
            primary: false,
            widget_id: "inspector.graph.add_equation",
            command_id: Some("ui.graph.insertModelEquation"),
            disabled_reason: doc.result_sheets.is_empty().then_some(tr(locale, "studio.disabled.no_result_sheets")),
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
            label: tr(locale, "cmd.ui.formatPoints.open"),
            tooltip: tr(locale, "studio.tip.format_points"),
            selected: false,
            pick_one: false,
            enabled: ctx_in.enabled,
            primary: false,
            widget_id: "inspector.graph.format_points",
            command_id: Some("ui.formatPoints.open"),
            disabled_reason: None,
        },
    ) {
        intents.push_ui("ui.formatPoints.open", json!({ "sheet_id": gs.id.as_str() }));
    }

    // Pairwise Significance & CLD (`R10.51`)
    ui.add_space(tokens.metrics.space_sm);
    widgets::divider(ui);
    ui.add_space(gap);
    widgets::subheader_name(ui, tr(locale, "inspector.annotations.pairwise_heading"));
    let pw_modes = [
        (PairwiseDisplayMode::BracketsOnly, "inspector.graph.pw.Brackets", tr(locale, "inspector.annotations.pw.brackets")),
        (PairwiseDisplayMode::CompactLetterDisplayOnly, "inspector.graph.pw.CLD", "CLD"),
        (PairwiseDisplayMode::BracketsAndCompactLetterDisplay, "inspector.graph.pw.Both", tr(locale, "inspector.annotations.pw.both")),
    ];
    let pw_opts: Vec<SegmentedOption<'_>> = pw_modes
        .iter()
        .map(|&(_, wid, lbl)| SegmentedOption { widget_id: wid, label: lbl, tooltip: Some(tr(locale, "studio.tip.pairwise_mode")), value: None })
        .collect();
    let active_pw = pw_modes.iter().position(|(m, _, _)| gs.spec.pairwise_display_mode == *m).unwrap_or(usize::MAX);
    if let Some(chosen) = segmented_control(ui, tokens, meta, &pw_opts, active_pw, ctx_in.enabled, ZLayer::Workspace) {
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "pairwise_display_mode": pw_modes[chosen].0 } }));
    }

    let compat_results = resolve_compatible_pairwise_results(doc, gs);
    if (!ctx_in.enabled || compat_results.len() <= 1) && state.graph_inspector.auto_brackets_picker_open.as_ref() == Some(&gs.id) {
        state.graph_inspector.auto_brackets_picker_open = None;
    }
    if let Some((prompt_gs_id, prompt_rs_id)) = state.graph_inspector.auto_brackets_no_sig_prompt.as_ref() {
        let still_valid = ctx_in.enabled
            && prompt_gs_id == &gs.id
            && compat_results.contains(prompt_rs_id)
            && doc.result_sheet(prompt_rs_id).is_some_and(|rs| !rs.pairwise_comparisons.iter().any(|c| c.significant));
        if !still_valid {
            state.graph_inspector.auto_brackets_no_sig_prompt = None;
        }
    }

    ui.add_space(gap);
    let picker_open = state.graph_inspector.auto_brackets_picker_open.as_ref() == Some(&gs.id);
    let auto_lbl = tr(locale, "inspector.graph.auto_add_brackets");
    let auto_tip = tr(locale, "inspector.graph.auto_add_brackets.tooltip");
    let no_compat_reason = tr(locale, "inspector.graph.auto_add_brackets.no_compatible");
    let auto_btn_out = ui.scope(|ui| {
        studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: auto_lbl,
                tooltip: auto_tip,
                selected: picker_open,
                pick_one: false,
                enabled: ctx_in.enabled && !compat_results.is_empty(),
                primary: false,
                widget_id: "inspector.graph.auto_add_brackets",
                command_id: Some("graph.addComparisonBrackets"),
                disabled_reason: compat_results.is_empty().then_some(no_compat_reason),
            },
        )
    });
    if auto_btn_out.inner {
        if compat_results.len() == 1 {
            state.graph_inspector.auto_brackets_picker_open = None;
            if let Some(rs) = doc.result_sheet(&compat_results[0]) {
                if rs.pairwise_comparisons.iter().any(|c| c.significant) {
                    state.graph_inspector.auto_brackets_no_sig_prompt = None;
                    intents.push(build_auto_add_brackets_intent(gs, rs, true));
                } else {
                    state.graph_inspector.auto_brackets_no_sig_prompt = Some((gs.id.clone(), rs.id.clone()));
                }
            }
        } else if compat_results.len() > 1 {
            state.graph_inspector.auto_brackets_no_sig_prompt = None;
            state.graph_inspector.auto_brackets_picker_open = (!picker_open).then(|| gs.id.clone());
        }
    }

    if ctx_in.enabled && state.graph_inspector.auto_brackets_picker_open.as_ref() == Some(&gs.id) && compat_results.len() > 1 {
        let labels = disambiguated_sheet_choice_labels(doc, &compat_results, locale);
        let wids: Vec<String> = compat_results.iter().map(|id| format!("inspector.graph.auto_add_brackets.opt.{}", id.as_str())).collect();
        let entries: Vec<ActionMenuEntry<'_>> = compat_results
            .iter()
            .zip(labels.iter())
            .zip(wids.iter())
            .map(|((id, lbl), wid)| {
                ActionMenuEntry::Item(
                    ActionMenuItem::menu_item(wid, lbl)
                        .command_id(Some("graph.addComparisonBrackets"))
                        .value(Some(json!({ "result_sheet_id": id.as_str() }))),
                )
            })
            .collect();
        let max_h = tokens.metrics.min_hit_target_pt * 10.0;
        let out = action_menu_popup(
            ui.ctx(),
            tokens,
            Some(meta),
            ActionMenuSpec::dropdown(
                Id::unique(("egui_shell.inspector.auto_brackets_picker", gs.id.as_str())),
                "popup.inspector.graph.auto_add_brackets",
                auto_lbl,
                ActionMenuAnchor::Trigger(auto_btn_out.response.rect),
            )
            .max_height(max_h),
            &entries,
        );
        if let Some(hit) = out.clicked_entry
            && let Some(res_id) = compat_results.get(hit)
        {
            state.graph_inspector.auto_brackets_picker_open = None;
            if let Some(rs) = doc.result_sheet(res_id) {
                if rs.pairwise_comparisons.iter().any(|c| c.significant) {
                    state.graph_inspector.auto_brackets_no_sig_prompt = None;
                    intents.push(build_auto_add_brackets_intent(gs, rs, true));
                } else {
                    state.graph_inspector.auto_brackets_no_sig_prompt = Some((gs.id.clone(), rs.id.clone()));
                }
            }
        } else if out.dismissed {
            state.graph_inspector.auto_brackets_picker_open = None;
        }
    }

    if let Some((_, prompt_rs_id)) = state.graph_inspector.auto_brackets_no_sig_prompt.clone()
        && let Some(rs) = doc.result_sheet(&prompt_rs_id)
    {
        ui.add_space(gap);
        widgets::dim_name(ui, tr(locale, "inspector.graph.pairwise_no_significant"));
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: tr(locale, "inspector.graph.pairwise_show_all_ns"),
                tooltip: tr(locale, "inspector.graph.pairwise_no_significant"),
                selected: false,
                pick_one: false,
                enabled: ctx_in.enabled,
                primary: false,
                widget_id: "inspector.graph.auto_add_brackets.show_all_ns",
                command_id: Some("graph.addComparisonBrackets"),
                disabled_reason: None,
            },
        ) {
            state.graph_inspector.auto_brackets_no_sig_prompt = None;
            intents.push(build_auto_add_brackets_intent(gs, rs, false));
        }
    }

    ui.add_space(gap);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec {
            label: tr(locale, "inspector.annotations.pairwise_cld"),
            tooltip: tr(locale, "studio.tip.pairwise_dialog"),
            selected: false,
            pick_one: false,
            enabled: ctx_in.enabled,
            primary: false,
            widget_id: "inspector.graph.more_pairwise",
            command_id: Some("ui.graph.pairwise.open"),
            disabled_reason: None,
        },
    ) {
        intents.push_ui("ui.graph.pairwise.open", json!({ "sheet_id": gs.id.as_str() }));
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
        render_annotations_advanced_section(ui, gs, ctx_in, meta, intents);
    }
}

fn render_annotations_advanced_section(
    ui: &mut egui::Ui,
    gs: &GraphSheet,
    ctx_in: TrailingStudioContext<'_>,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let tokens = ctx_in.tokens;
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "fg.annotations.heading"));
    let cur_eq_mode = gs.spec.annotations.iter().find_map(|ann| match ann {
        GraphAnnotation::ModelEquation { mode, .. } => Some(*mode),
        _ => None,
    });
    if let Some(active_mode) = cur_eq_mode {
        let eq_modes = [
            ("inspector.graph.equation.substituted", tr(locale, "inspector.annotations.eq.substituted"), EquationDisplayMode::Substituted),
            ("inspector.graph.equation.symbolic", tr(locale, "inspector.annotations.eq.symbolic"), EquationDisplayMode::Symbolic),
        ];
        let eq_opts: Vec<SegmentedOption<'_>> = eq_modes
            .iter()
            .map(|&(wid, lbl, _)| SegmentedOption {
                widget_id: wid,
                label: lbl,
                tooltip: Some(tr(locale, "studio.tip.eq_display_mode")),
                value: None,
            })
            .collect();
        let active_eq = eq_modes.iter().position(|(_, _, m)| active_mode == *m).unwrap_or(usize::MAX);
        if let Some(chosen) = segmented_control(ui, tokens, meta, &eq_opts, active_eq, ctx_in.enabled, ZLayer::Workspace) {
            let mut next_annots = gs.spec.annotations.clone();
            for ann in &mut next_annots {
                if let GraphAnnotation::ModelEquation { mode: m, .. } = ann {
                    *m = eq_modes[chosen].2;
                }
            }
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": next_annots } }));
        }
    } else {
        widgets::dim_name(ui, tr(locale, "fg.annotations.empty"));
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
    let locale = tokens.locale;
    let gap = tokens.metrics.space_xs;
    widgets::subheader_name(ui, tr(locale, "inspector.canvas.heading"));
    widgets::dim_name(ui, &format!("{:.1} × {:.1} pt", gs.spec.canvas_size_pt.width, gs.spec.canvas_size_pt.height));

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "inspector.canvas.paper_background"));
    let paper_fills = [
        ("inspector.graph.paper_fill.white", tr(locale, "r13.fg.paper_white"), Some(Rgba8::WHITE)),
        ("inspector.graph.paper_fill.cream", tr(locale, "r13.fg.paper_cream"), Some(PAPER_CREAM)),
        ("inspector.graph.paper_fill.slate", tr(locale, "inspector.canvas.paper_slate"), Some(PAPER_SLATE)),
        ("inspector.graph.paper_fill.transparent", tr(locale, "r13.common.none"), None),
    ];
    let fill_opts: Vec<SegmentedOption<'_>> = paper_fills
        .iter()
        .map(|&(wid, lbl, _)| SegmentedOption { widget_id: wid, label: lbl, tooltip: Some(tr(locale, "studio.tip.paper_bg")), value: None })
        .collect();
    let active_fill = paper_fills.iter().position(|(_, _, f)| gs.spec.paper_fill == *f).unwrap_or(usize::MAX);
    if let Some(chosen) = segmented_control(ui, tokens, meta, &fill_opts, active_fill, ctx_in.enabled, ZLayer::Workspace) {
        let next_fill = paper_fills[chosen].2.map_or(Value::Null, |c| json!(c));
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "paper_fill": next_fill }));
    }

    ui.add_space(gap);
    ui.horizontal_wrapped(|row| {
        row.spacing_mut().item_spacing = Vec2::splat(gap);
        for (preset, lbl) in [
            ("SingleColumn88mm", "88 mm"),
            ("ColumnAndHalf130mm", "130 mm"),
            ("DoubleColumn180mm", "180 mm"),
            ("Slide16x9", tr(locale, "inspector.canvas.preset.slide_16x9")),
        ] {
            let wid = format!("inspector.graph.canvas_preset.{preset}");
            if studio_chip(
                row,
                tokens,
                meta,
                &StudioChipSpec {
                    label: lbl,
                    tooltip: tr(locale, "studio.tip.canvas_preset"),
                    max_w: 104.0,
                    selected: false,
                    pick_one: false,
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
    if switch_row(
        ui,
        tokens,
        meta,
        SwitchRowSpec {
            widget_id: "inspector.graph.grayscale_toggle",
            label: tr(locale, "inspector.canvas.grayscale_off"),
            checked: is_gray,
            enabled: ctx_in.enabled,
            disabled_reason: (!ctx_in.enabled).then_some(tr(locale, "studio.disabled.modal_dialog_active")),
            tooltip: Some(tr(locale, "studio.tip.grayscale_preview")),
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::Workspace,
            value: Value::Bool(is_gray),
            tooltip_mode: TooltipMode::Standard,
        },
    ) {
        intents.push(UiIntent::SetPreviewFilter { filter: if is_gray { CanvasPreviewFilter::Normal } else { CanvasPreviewFilter::GrayscalePrint } });
    }

    render_graph_canvas_media_controls(ui, app, gs, ctx_in, meta, intents);

    // R27.3: Keep toolbar.export_figure as the single on-screen Export Figure trigger when the
    // inspector targets the active graph; retain the inspector button only when pinned to a different graph.
    if app.document().active_sheet_id.as_ref() != Some(&gs.id) {
        ui.add_space(tokens.metrics.space_sm);
        widgets::divider(ui);
        ui.add_space(gap);
        if studio_full_button(
            ui,
            tokens,
            meta,
            &StudioButtonSpec {
                label: tr(locale, "cmd.ui.export.figure.open"),
                tooltip: tr(locale, "studio.tip.export_figure"),
                selected: false,
                pick_one: false,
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
