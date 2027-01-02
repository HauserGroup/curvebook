//! Graph Inspector `Legend`, `Annotations`, and `Canvas` tabs (`R10.40`).

use curvebook_doc::{
    AnnotationShapeKind, BracketLabelMode, EquationDisplayMode, GraphAnnotation, GraphSheet, ImageMimeKind, LegendMode, PairwiseDisplayMode,
    ResultSheet,
};
use curvebook_palette::{CanvasPreviewFilter, Rgba8};
use egui::{Id, Key};
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::{build_auto_add_brackets_intent, resolve_compatible_pairwise_results};
use crate::egui_shell::results_view::disambiguated_sheet_choice_labels;
use crate::egui_shell::ui_kit::{ActionMenuAnchor, ActionMenuEntry, ActionMenuItem, ActionMenuSpec, action_menu_popup};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, UiIntent, widgets};
use crate::i18n::tr;

use super::super::helpers::{
    MediaControlsSpec, StudioButtonSpec, StudioChipOption, StudioCtx, StudioDropdownOption, StudioMenuPatchSpec, StudioSegmentedOption,
    StudioSwitchPatchSpec, StudioTextInputSpec, render_canvas_media_buttons, studio_action_grid, studio_dim_label_with_tooltip,
    studio_disclosure_button_with_tooltip, studio_full_button, studio_menu_patch_row, studio_segmented_patch_row, studio_subheader_with_tooltip,
    studio_switch_patch_row, studio_text_input,
};
use super::super::{TrailingStudioContext, TrailingStudioEguiState};
use super::GraphInspectorPopup;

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
    studio_subheader_with_tooltip(ui, tokens, tr(locale, "inspector.legend.heading"), tr(locale, "tooltip.studio.legend.heading"));
    let mut legend = gs.spec.legend;
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new("inspector.graph.legend_visible", tr(locale, "inspector.legend.show"), legend.visible, ctx_in.enabled)
            .with_tooltip(tr(locale, "tooltip.studio.legend.show")),
        |next| {
            legend.visible = next;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "legend": legend } }));
        },
    );
    let legend_hidden_reason = (ctx_in.enabled && !legend.visible).then_some(tr(locale, "studio.tip.legend_show_first"));
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.graph.legend_border",
            tr(locale, "inspector.legend.border_box"),
            legend.bordered,
            ctx_in.enabled && legend.visible,
        )
        .with_tooltip(tr(locale, "tooltip.studio.legend.border"))
        .with_disabled_reason(legend_hidden_reason),
        |next| {
            legend.bordered = next;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "legend": legend } }));
        },
    );
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new(
            "inspector.graph.legend_reverse_order",
            tr(locale, "inspector.legend.reverse_order"),
            legend.reverse_order,
            ctx_in.enabled && legend.visible,
        )
        .with_tooltip(tr(locale, "studio.tip.legend_reverse_order"))
        .with_disabled_reason(legend_hidden_reason),
        |next| {
            legend.reverse_order = next;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "legend": legend } }));
        },
    );

    ui.add_space(gap);
    studio_dim_label_with_tooltip(ui, tokens, tr(locale, "inspector.graph.legend_mode"), tr(locale, "inspector.graph.legend_mode.tooltip"));
    let mode_opts = [
        StudioSegmentedOption::new("inspector.graph.legend_mode.direct", tr(locale, "inspector.graph.legend_mode.direct"), LegendMode::DirectIfFits),
        StudioSegmentedOption::new(
            "inspector.graph.legend_mode.box_only",
            tr(locale, "inspector.graph.legend_mode.box_only"),
            LegendMode::LegendOnly,
        ),
    ];
    studio_segmented_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &mode_opts,
        Some(legend.mode),
        (Some(tr(locale, "inspector.graph.legend_mode.tooltip")), legend_hidden_reason),
        ctx_in.enabled && legend.visible,
        |next_mode| {
            let mut next_leg = legend;
            next_leg.mode = next_mode;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "legend": next_leg } }));
        },
    );

    ui.add_space(gap);
    let cw = gs.spec.canvas_size_pt.width;
    let ch = gs.spec.canvas_size_pt.height;
    let presets = [
        ("inspector.graph.legend_pos.auto", tr(locale, "axes.auto"), None),
        ("inspector.graph.legend_pos.top_right", tr(locale, "inspector.legend.pos.top_right"), Some(((cw - 110.0).max(20.0), 28.0))),
        ("inspector.graph.legend_pos.top_left", tr(locale, "inspector.legend.pos.top_left"), Some((62.0, 28.0))),
        (
            "inspector.graph.legend_pos.bottom_right",
            tr(locale, "inspector.legend.pos.bottom_right"),
            Some(((cw - 110.0).max(20.0), (ch - 64.0).max(32.0))),
        ),
        ("inspector.graph.legend_pos.bottom_left", tr(locale, "inspector.legend.pos.bottom_left"), Some((62.0, (ch - 64.0).max(32.0)))),
    ];
    let pos_tip = if legend.visible { tr(locale, "studio.tip.legend_pos") } else { tr(locale, "studio.tip.legend_show_first") };
    let cur_pos_lbl = presets
        .iter()
        .find_map(|(_, lbl, pos_opt)| {
            let matched = match (legend.position_pt, *pos_opt) {
                (None, None) => true,
                (Some(cur), Some(target)) => (cur.0 - target.0).abs() < 2.0 && (cur.1 - target.1).abs() < 2.0,
                _ => false,
            };
            matched.then_some(*lbl)
        })
        .unwrap_or_else(|| if legend.position_pt.is_some() { tr(locale, "inspector.legend.pos.custom") } else { tr(locale, "axes.auto") });
    let pos_opts: Vec<StudioDropdownOption<'_, Option<(f64, f64)>>> = presets
        .into_iter()
        .map(|(wid, lbl, pos_opt)| {
            let selected = match (legend.position_pt, pos_opt) {
                (None, None) => true,
                (Some(cur), Some(target)) => (cur.0 - target.0).abs() < 2.0 && (cur.1 - target.1).abs() < 2.0,
                _ => false,
            };
            StudioDropdownOption::new(wid, lbl, selected, pos_opt)
        })
        .collect();
    studio_menu_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &mut state.graph_inspector.active_popup,
        &StudioMenuPatchSpec {
            popup_tag: GraphInspectorPopup::LegendPosition,
            widget_id: "inspector.graph.legend_pos",
            label: tr(locale, "inspector.legend.position"),
            value_text: cur_pos_lbl,
            is_mixed: false,
            tooltip: pos_tip,
            swatch: None,
            enabled: ctx_in.enabled && legend.visible,
            command_id: Some("graph.setSpec"),
            popup_id: Id::unique(("inspector_graph_legend_pos_popup", gs.id.as_str())),
            popup_widget_id: "popup.inspector.graph.legend_pos",
            popup_title: tr(locale, "inspector.legend.position"),
        },
        &pos_opts,
        (ctx_in.enabled && !legend.visible).then_some(tr(locale, "studio.tip.legend_show_first")),
        |pos_opt| {
            let mut next_leg = legend;
            next_leg.position_pt = pos_opt;
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "legend": next_leg } }));
        },
    );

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
            None,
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

    let bracket_count = gs.spec.comparisons.len();
    let has_cld = gs.spec.compact_letter_display.is_some();
    let has_pairwise = bracket_count > 0 || has_cld;

    let manual_heading = format!("{} ({})", tr(locale, "inspector.graph.tab.annotations"), gs.spec.annotations.len());
    studio_subheader_with_tooltip(ui, tokens, &manual_heading, tr(locale, "tooltip.studio.annotations.custom"));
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
                GraphAnnotation::Shape { kind, .. } => {
                    let kind_label = match kind {
                        AnnotationShapeKind::Rectangle => tr(locale, "inspector.annotations.shape.rectangle"),
                        AnnotationShapeKind::RoundedRectangle => tr(locale, "inspector.annotations.shape.rounded_rectangle"),
                        AnnotationShapeKind::Ellipse => tr(locale, "inspector.annotations.shape.ellipse"),
                    };
                    format!("{}: {kind_label}", tr(locale, "inspector.annotations.kind.shape"))
                }
                GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. } => {
                    let prefix = tr(locale, "import_preview.table_generic");
                    doc.result_sheet(result_sheet_id).map(ResultSheet::title).map_or_else(|| prefix.to_owned(), |title| format!("{prefix}: {title}"))
                }
                GraphAnnotation::ModelEquation { result_sheet_id, .. } => {
                    let prefix = tr(locale, "inspector.annotations.kind.equation");
                    doc.result_sheet(result_sheet_id).map(ResultSheet::title).map_or_else(|| prefix.to_owned(), |title| format!("{prefix}: {title}"))
                }
                GraphAnnotation::EmbeddedImage { asset_id, .. } => {
                    let prefix = tr(locale, "inspector.annotations.kind.image");
                    doc.image_assets.iter().find(|a| a.asset_id == *asset_id).map_or_else(
                        || prefix.to_owned(),
                        |asset| {
                            let fmt = match asset.media_type {
                                ImageMimeKind::Png => "PNG",
                                ImageMimeKind::Jpeg => "JPEG",
                                ImageMimeKind::Tiff => "TIFF",
                            };
                            let (pw, ph) = asset.pixel_size;
                            format!("{prefix} ({fmt}, {pw}×{ph} px)")
                        },
                    )
                }
            };
            let wid = format!("inspector.graph.annot.remove.{idx}");
            if studio_full_button(
                ui,
                tokens,
                meta,
                &StudioButtonSpec::new(&wid, &format!("✕ {summary}"), tr(locale, "studio.tip.remove_annotation"), ctx_in.enabled)
                    .with_command_id(Some("graph.setSpec")),
            ) {
                intents.push(UiIntent::RemoveGraphAnnotation { sheet_id: gs.id.clone(), removed_idx: idx });
            }
        }
    }

    ui.add_space(tokens.metrics.space_sm);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.add_equation",
            tr(locale, "inspector.annotations.add_equation"),
            tr(locale, "studio.tip.insert_model_eq"),
            ctx_in.enabled && !doc.result_sheets.is_empty(),
        )
        .with_command_id(Some("ui.graph.insertModelEquation"))
        .with_disabled_reason(doc.result_sheets.is_empty().then_some(tr(locale, "studio.disabled.no_result_sheets"))),
    ) {
        intents.push_ui("ui.graph.insertModelEquation", json!({ "sheet_id": gs.id.as_str() }));
    }

    ui.add_space(gap);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.format_points",
            tr(locale, "cmd.ui.formatPoints.open"),
            tr(locale, "studio.tip.format_points"),
            ctx_in.enabled,
        )
        .with_command_id(Some("ui.formatPoints.open")),
    ) {
        intents.push_ui("ui.formatPoints.open", json!({ "sheet_id": gs.id.as_str() }));
    }

    super::caption_section::render_live_caption_section(ui, app, gs, &mut state.graph_inspector.live_caption, ctx_in, meta, intents);

    // Pairwise Significance & CLD (`R10.51`)
    ui.add_space(tokens.metrics.space_sm);
    widgets::divider(ui);
    ui.add_space(gap);
    let pw_base = tr(locale, "inspector.annotations.pairwise_heading");
    let pw_heading = match (bracket_count, has_cld) {
        (0, false) => pw_base.to_owned(),
        (n, false) => format!("{pw_base} ({n})"),
        (0, true) => format!("{pw_base} (CLD)"),
        (n, true) => format!("{pw_base} ({n} + CLD)"),
    };
    studio_subheader_with_tooltip(ui, tokens, &pw_heading, tr(locale, "tooltip.studio.annotations.pairwise"));
    if has_pairwise {
        let brackets_lbl = tr(locale, "pairwise.active_brackets");
        let cld_lbl = tr(locale, "cmd.graph.setCompactLetterDisplay");
        let pw_summary = match (bracket_count, has_cld) {
            (0, true) => cld_lbl.to_owned(),
            (n, false) => format!("{brackets_lbl}: {n}"),
            (n, true) => format!("{brackets_lbl}: {n} · {cld_lbl}"),
        };
        widgets::dim_name(ui, &pw_summary);
        ui.add_space(gap);
    }
    let pw_opts = [
        StudioSegmentedOption::new("inspector.graph.pw.Brackets", tr(locale, "inspector.annotations.pw.brackets"), PairwiseDisplayMode::BracketsOnly),
        StudioSegmentedOption::new(
            "inspector.graph.pw.CLD",
            tr(locale, "inspector.annotations.pw.letters"),
            PairwiseDisplayMode::CompactLetterDisplayOnly,
        )
        .with_tooltip("Group Letters (CLD)"),
        StudioSegmentedOption::new(
            "inspector.graph.pw.Both",
            tr(locale, "inspector.annotations.pw.both"),
            PairwiseDisplayMode::BracketsAndCompactLetterDisplay,
        ),
    ];
    studio_segmented_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &pw_opts,
        Some(gs.spec.pairwise_display_mode),
        (Some(tr(locale, "studio.tip.pairwise_mode")), None),
        ctx_in.enabled,
        |mode| intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "pairwise_display_mode": mode } })),
    );

    render_bracket_label_mode_controls(ui, app, gs, state, ctx_in, meta, intents);

    let compat_results = resolve_compatible_pairwise_results(doc, gs);
    if (!ctx_in.enabled || compat_results.len() <= 1) && state.graph_inspector.auto_brackets_picker_open.as_ref() == Some(&gs.id) {
        state.graph_inspector.auto_brackets_picker_open = None;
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
            &StudioButtonSpec::new("inspector.graph.auto_add_brackets", auto_lbl, auto_tip, ctx_in.enabled && !compat_results.is_empty())
                .with_selected(picker_open)
                .with_command_id(Some("graph.addComparisonBrackets"))
                .with_disabled_reason(compat_results.is_empty().then_some(no_compat_reason)),
        )
    });
    if auto_btn_out.inner {
        if compat_results.len() == 1 {
            state.graph_inspector.auto_brackets_picker_open = None;
            if let Some(rs) = doc.result_sheet(&compat_results[0]) {
                intents.push(build_auto_add_brackets_intent(gs, rs, false));
            }
        } else if compat_results.len() > 1 {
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
                intents.push(build_auto_add_brackets_intent(gs, rs, false));
            }
        } else if out.dismissed {
            state.graph_inspector.auto_brackets_picker_open = None;
        }
    }

    ui.add_space(gap);
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.more_pairwise",
            tr(locale, "inspector.annotations.pairwise_cld"),
            tr(locale, "studio.tip.pairwise_dialog"),
            ctx_in.enabled,
        )
        .with_command_id(Some("ui.graph.pairwise.open")),
    ) {
        intents.push_ui("ui.graph.pairwise.open", json!({ "sheet_id": gs.id.as_str() }));
    }

    // Collapsible Advanced: Series Value Annotations / Model Equation Display Mode
    ui.add_space(tokens.metrics.space_sm);
    if studio_disclosure_button_with_tooltip(
        ui,
        tokens,
        meta,
        ("inspector.graph.annotations.advanced_toggle", tr(locale, "inspector.advanced"), Some(tr(locale, "tooltip.studio.annotations.advanced"))),
        state.graph_inspector.annotations_advanced_open,
        ctx_in.enabled,
    ) {
        state.graph_inspector.annotations_advanced_open = !state.graph_inspector.annotations_advanced_open;
    }

    if state.graph_inspector.annotations_advanced_open {
        render_annotations_advanced_section(ui, gs, ctx_in, meta, intents);
    }
}

fn render_bracket_label_mode_controls(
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
    let bracket_count = gs.spec.comparisons.len();

    ui.add_space(gap);
    studio_dim_label_with_tooltip(
        ui,
        tokens,
        tr(locale, "inspector.graph.bracket_label.heading"),
        tr(locale, "inspector.graph.bracket_label.tooltip"),
    );
    let custom_lbl_id = Id::unique(("inspector_bracket_custom_label", gs.id.as_str()));
    let all_stars = bracket_count > 0 && gs.spec.comparisons.iter().all(|b| matches!(b.label_mode, BracketLabelMode::SummaryStars));
    let all_numeric = bracket_count > 0 && gs.spec.comparisons.iter().all(|b| matches!(b.label_mode, BracketLabelMode::NumericPOrQ));
    let first_custom = gs.spec.comparisons.iter().find_map(|b| match &b.label_mode {
        BracketLabelMode::Custom(s) => Some(s.as_str()),
        _ => None,
    });
    let all_same_custom = first_custom
        .filter(|first| bracket_count > 0 && gs.spec.comparisons.iter().all(|b| matches!(&b.label_mode, BracketLabelMode::Custom(s) if s == first)));
    let is_mixed = bracket_count > 0 && !all_stars && !all_numeric && all_same_custom.is_none();

    let entry = state.graph_inspector.bracket_custom_labels.entry(gs.id.clone()).or_default();
    if entry.synced_seq != Some(app.mutation_seq()) && !ui.ctx().memory(|m| m.has_focus(custom_lbl_id)) {
        entry.synced_seq = Some(app.mutation_seq());
        entry.dirty = false;
        if let Some(s) = all_same_custom {
            entry.draft = s.to_owned();
            entry.custom_mode = true;
        } else if first_custom.is_some() {
            // Mixed bracket labels (multiple custom strings or custom + auto): keep the custom
            // input visible with an empty draft so visiting it does not overwrite all brackets.
            entry.draft.clear();
            entry.custom_mode = true;
        } else {
            entry.draft.clear();
            entry.custom_mode = false;
        }
    }
    let active_label_kind: Option<u8> = if bracket_count == 0 {
        None
    } else if all_same_custom.is_some() || (entry.custom_mode && !is_mixed) {
        Some(2)
    } else if all_stars {
        Some(0)
    } else if all_numeric {
        Some(1)
    } else {
        None
    };
    let no_brackets_reason = (ctx_in.enabled && bracket_count == 0).then_some(tr(locale, "inspector.graph.bracket_label.no_brackets"));
    let label_mode_opts = [
        StudioSegmentedOption::new("inspector.graph.bracket_label.stars", tr(locale, "inspector.graph.bracket_label.stars"), 0u8),
        StudioSegmentedOption::new("inspector.graph.bracket_label.numeric", tr(locale, "inspector.graph.bracket_label.numeric"), 1u8),
        StudioSegmentedOption::new("inspector.graph.bracket_label.custom", tr(locale, "inspector.graph.bracket_label.custom"), 2u8),
    ];
    let emit_all_brackets = |mode: BracketLabelMode, intents: &mut PendingUiIntents| {
        let mut next_cmps = gs.spec.comparisons.clone();
        for cmp in &mut next_cmps {
            cmp.label_mode = mode.clone();
        }
        intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "comparisons": next_cmps } }));
    };
    studio_segmented_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &label_mode_opts,
        active_label_kind,
        (Some(tr(locale, "inspector.graph.bracket_label.tooltip")), no_brackets_reason),
        ctx_in.enabled && bracket_count > 0,
        |picked| match picked {
            0 => {
                entry.custom_mode = false;
                entry.dirty = false;
                emit_all_brackets(BracketLabelMode::SummaryStars, intents);
            }
            1 => {
                entry.custom_mode = false;
                entry.dirty = false;
                emit_all_brackets(BracketLabelMode::NumericPOrQ, intents);
            }
            _ => {
                entry.custom_mode = true;
                let trimmed = entry.draft.trim();
                if entry.dirty && !trimmed.is_empty() {
                    entry.dirty = false;
                    emit_all_brackets(BracketLabelMode::Custom(trimmed.to_owned()), intents);
                }
            }
        },
    );
    if bracket_count > 0 && (entry.custom_mode || first_custom.is_some()) {
        ui.add_space(gap);
        let w = ui.available_width().max(80.0);
        let hint = if is_mixed && entry.draft.is_empty() {
            tr(locale, "inspector.bracket.custom_text_mixed_hint")
        } else {
            tr(locale, "inspector.graph.bracket_label.custom_hint")
        };
        let resp = studio_text_input(
            ui,
            tokens,
            meta,
            &mut entry.draft,
            &StudioTextInputSpec {
                id: custom_lbl_id,
                widget_id: "inspector.graph.bracket_label.custom_text",
                label: tr(locale, "inspector.graph.bracket_label.custom"),
                hint,
                width: w,
                enabled: ctx_in.enabled,
            },
            None,
        );
        if resp.changed() {
            entry.dirty = true;
        }
        let enter_pressed = ui.input(|i| i.key_pressed(Key::Enter));
        if ctx_in.enabled && entry.dirty && (resp.lost_focus() || (enter_pressed && resp.has_focus())) {
            entry.dirty = false;
            let trimmed = entry.draft.trim();
            if !trimmed.is_empty() {
                let target_mode = BracketLabelMode::Custom(trimmed.to_owned());
                if gs.spec.comparisons.iter().any(|c| c.label_mode != target_mode) {
                    emit_all_brackets(target_mode, intents);
                }
            }
        }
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
        let eq_opts = [
            StudioSegmentedOption::new(
                "inspector.graph.equation.substituted",
                tr(locale, "inspector.annotations.eq.substituted"),
                EquationDisplayMode::Substituted,
            ),
            StudioSegmentedOption::new(
                "inspector.graph.equation.symbolic",
                tr(locale, "inspector.annotations.eq.symbolic"),
                EquationDisplayMode::Symbolic,
            ),
        ];
        studio_segmented_patch_row(
            ui,
            &mut StudioCtx::new(tokens, meta),
            &eq_opts,
            Some(active_mode),
            (Some(tr(locale, "studio.tip.eq_display_mode")), None),
            ctx_in.enabled,
            |next_mode| {
                let mut next_annots = gs.spec.annotations.clone();
                for ann in &mut next_annots {
                    if let GraphAnnotation::ModelEquation { mode: m, .. } = ann {
                        *m = next_mode;
                    }
                }
                intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "spec": { "annotations": next_annots } }));
            },
        );
    } else {
        widgets::dim_name(ui, tr(locale, "fg.annotations.empty"));
    }
}

pub(super) fn render_canvas_tab(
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
    studio_subheader_with_tooltip(ui, tokens, tr(locale, "inspector.canvas.heading"), tr(locale, "tooltip.studio.canvas.heading"));
    let dims = crate::grid_view::localize_decimal_str(
        format!("{:.1} × {:.1} pt", gs.spec.canvas_size_pt.width, gs.spec.canvas_size_pt.height),
        &app.locale_preset,
    );
    widgets::dim_name(ui, &dims);

    ui.add_space(gap);
    widgets::dim_name(ui, tr(locale, "inspector.canvas.paper_background"));
    let fill_opts = [
        StudioSegmentedOption::new("inspector.graph.paper_fill.white", tr(locale, "r13.fg.paper_white"), Some(Rgba8::WHITE)),
        StudioSegmentedOption::new("inspector.graph.paper_fill.cream", tr(locale, "r13.fg.paper_cream"), Some(PAPER_CREAM)),
        StudioSegmentedOption::new("inspector.graph.paper_fill.slate", tr(locale, "inspector.canvas.paper_slate"), Some(PAPER_SLATE)),
        StudioSegmentedOption::new("inspector.graph.paper_fill.transparent", tr(locale, "r13.common.none"), None),
    ];
    studio_segmented_patch_row(
        ui,
        &mut StudioCtx::new(tokens, meta),
        &fill_opts,
        Some(gs.spec.paper_fill),
        (Some(tr(locale, "studio.tip.paper_bg")), None),
        ctx_in.enabled,
        |fill| {
            let next_fill = fill.map_or(Value::Null, |c| json!(c));
            intents.push_engine("graph.setSpec", json!({ "sheet_id": gs.id.as_str(), "paper_fill": next_fill }));
        },
    );

    ui.add_space(gap);
    let preset_tip = tr(locale, "studio.tip.canvas_preset");
    studio_action_grid(
        ui,
        &mut StudioCtx::new(tokens, meta),
        2,
        false,
        Some("graph.applyCanvasPreset"),
        [
            ("inspector.graph.canvas_preset.SingleColumn88mm", "88 mm", "SingleColumn88mm"),
            ("inspector.graph.canvas_preset.ColumnAndHalf130mm", "130 mm", "ColumnAndHalf130mm"),
            ("inspector.graph.canvas_preset.DoubleColumn180mm", "180 mm", "DoubleColumn180mm"),
            ("inspector.graph.canvas_preset.Slide16x9", tr(locale, "inspector.canvas.preset.slide_16x9"), "Slide16x9"),
        ]
        .into_iter()
        .map(|(wid, lbl, preset)| StudioChipOption::new(wid, lbl, preset_tip, false, ctx_in.enabled, preset)),
        |preset| intents.push_engine("graph.applyCanvasPreset", json!({ "sheet_id": gs.id.as_str(), "preset": preset })),
    );

    ui.add_space(gap);
    let is_gray = app.preview_filter == CanvasPreviewFilter::GrayscalePrint;
    studio_switch_patch_row(
        ui,
        tokens,
        meta,
        &StudioSwitchPatchSpec::new("inspector.graph.grayscale_toggle", tr(locale, "inspector.canvas.grayscale_preview"), is_gray, ctx_in.enabled)
            .with_tooltip(tr(locale, "studio.tip.grayscale_preview")),
        |next_gray| {
            intents.push(UiIntent::SetPreviewFilter {
                filter: if next_gray { CanvasPreviewFilter::GrayscalePrint } else { CanvasPreviewFilter::Normal },
            });
        },
    );

    render_graph_canvas_media_controls(ui, app, gs, ctx_in, meta, intents);

    super::figure_style_section::render_figure_style_section(ui, app, gs, state, ctx_in, meta, intents);

    // Restore dismissed chart advisories (`graph.restoreAdvisories`, `F5.10`).
    ui.add_space(gap);
    let dismissed_count = gs.spec.dismissed_advisories.len();
    let restore_lbl = if dismissed_count > 0 {
        format!("{} ({dismissed_count})", tr(locale, "inspector.graph.restore_advisories"))
    } else {
        tr(locale, "inspector.graph.restore_advisories").to_owned()
    };
    if studio_full_button(
        ui,
        tokens,
        meta,
        &StudioButtonSpec::new(
            "inspector.graph.restore_advisories",
            &restore_lbl,
            tr(locale, "inspector.graph.restore_advisories.tooltip"),
            ctx_in.enabled && dismissed_count > 0,
        )
        .with_command_id(Some("graph.restoreAdvisories"))
        .with_disabled_reason((ctx_in.enabled && dismissed_count == 0).then_some(tr(locale, "inspector.graph.restore_advisories.disabled"))),
    ) {
        intents.push_engine("graph.restoreAdvisories", json!({ "sheet_id": gs.id.as_str() }));
    }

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
            &StudioButtonSpec::new(
                "inspector.graph.export_fig",
                tr(locale, "cmd.ui.export.figure.open"),
                tr(locale, "studio.tip.export_figure"),
                ctx_in.enabled,
            )
            .with_primary(true)
            .with_command_id(Some("ui.export.figure.open")),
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

#[cfg(test)]
mod tests {
    use super::render_bracket_label_mode_controls;
    use crate::UiApp;
    use crate::egui_shell::trailing_studio::{TrailingStudioContext, TrailingStudioEguiState};
    use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};
    use curvebook_doc::{
        BracketLabelMode, BracketStyle, ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, PairwiseBracketSpec, ProjectDocument, SheetId,
        TableArchetype,
    };
    use curvebook_engine::Session;

    fn mk_bracket(a: usize, b: usize, mode: BracketLabelMode) -> PairwiseBracketSpec {
        PairwiseBracketSpec {
            result_sheet_id: SheetId::new("res-1"),
            group_a: a,
            group_b: b,
            style: BracketStyle::Square,
            label_mode: mode,
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 9.0,
            bracket_step_pt: None,
            cells: None,
        }
    }

    #[test]
    fn cb_1519_bracket_custom_draft_isolated_per_graph_and_non_destructive_on_blur() {
        let mut doc = ProjectDocument::new("Brackets").unwrap();
        let ds =
            DataSheet::new("ds-1", "Groups", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).unwrap())).unwrap();
        let mut g1 = GraphSheet::new_uninitialized_for_data("g-1", &ds).unwrap();
        g1.initialized = true;
        g1.spec.comparisons = vec![
            mk_bracket(0, 1, BracketLabelMode::Custom(String::from("p < 0.01"))),
            mk_bracket(1, 2, BracketLabelMode::Custom(String::from("p < 0.05"))),
        ];
        let mut g2 = GraphSheet::new_uninitialized_for_data("g-2", &ds).unwrap();
        g2.initialized = true;
        g2.spec.comparisons = vec![mk_bracket(0, 1, BracketLabelMode::Custom(String::from("ns")))];
        doc.add_data_sheet(ds).unwrap();
        doc.add_graph_sheet(g1.clone()).unwrap();
        doc.add_graph_sheet(g2.clone()).unwrap();

        let app = UiApp::from_session(Session::from_document(doc));
        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let mut state = TrailingStudioEguiState::default();

        let run_frame = |gs: &GraphSheet, state: &mut TrailingStudioEguiState, events: Vec<egui::Event>| -> (FrameInspectMeta, PendingUiIntents) {
            let mut meta = FrameInspectMeta::default();
            let mut intents = PendingUiIntents::default();
            let ctx_in = TrailingStudioContext {
                tokens: &tokens,
                layout: tokens.metrics.solve_shell_layout(curvebook_ui_kit::ShellLayoutInput {
                    viewport_w_pt: 1280.0,
                    viewport_h_pt: 800.0,
                    empty_workspace: false,
                    navigator_open: true,
                    inspector_open: true,
                    family_open: false,
                    leading_user_collapsed: false,
                    trailing_user_collapsed: false,
                    leading_width_override_pt: None,
                    trailing_width_override_pt: None,
                    host_draws_menu_bar: false,
                    is_rtl: false,
                }),
                enabled: true,
                focused: true,
                selected_panel_index: None,
                selected_graph_annotation: None,
            };
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::new(360.0, 240.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    render_bracket_label_mode_controls(ui, &app, gs, state, ctx_in, &mut meta, &mut intents);
                },
            );
            out.textures_delta.clear();
            (meta, intents)
        };

        // 1. Mixed custom labels on g-1 start with an empty draft and emit no overwrite intent.
        let (meta1, intents1) = run_frame(&g1, &mut state, Vec::new());
        assert!(intents1.is_empty());
        assert_eq!(state.graph_inspector.bracket_custom_labels.get(&g1.id).map(|e| e.draft.as_str()), Some(""));
        let rect = meta1.find_by_widget_id("inspector.graph.bracket_label.custom_text").expect("custom input on g1").clipped_rect;

        // 2. Focus and blur g-1's custom input without typing: must NOT overwrite existing brackets.
        let center = rect.center();
        let (_, intents_focus) = run_frame(
            &g1,
            &mut state,
            vec![
                egui::Event::PointerMoved(center),
                egui::Event::PointerButton { pos: center, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                egui::Event::PointerButton { pos: center, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ],
        );
        assert!(intents_focus.is_empty());
        let outside = egui::pos2(340.0, 220.0);
        let (_, intents_blur) = run_frame(
            &g1,
            &mut state,
            vec![
                egui::Event::PointerMoved(outside),
                egui::Event::PointerButton { pos: outside, button: egui::PointerButton::Primary, pressed: true, modifiers: egui::Modifiers::NONE },
                egui::Event::PointerButton { pos: outside, button: egui::PointerButton::Primary, pressed: false, modifiers: egui::Modifiers::NONE },
            ],
        );
        assert!(intents_blur.is_empty(), "unedited focus/blur on mixed bracket input must not emit graph.setSpec");

        // 3. Switching to g-2 loads g-2's own custom draft ("ns") without touching g-1's entry.
        let (_, intents_g2) = run_frame(&g2, &mut state, Vec::new());
        assert!(intents_g2.is_empty());
        assert_eq!(state.graph_inspector.bracket_custom_labels.get(&g2.id).map(|e| e.draft.as_str()), Some("ns"));
        assert_eq!(state.graph_inspector.bracket_custom_labels.get(&g1.id).map(|e| e.draft.as_str()), Some(""));
    }
}
