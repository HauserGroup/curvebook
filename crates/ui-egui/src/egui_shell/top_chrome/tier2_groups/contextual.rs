//! Bounded per-sheet contextual middle-zone toolbar groups (`MiddleContextual`; `V4.8`, `V7.7`, `R36.2`).

use serde_json::{Value, json};

use crate::egui_shell::ActionRank;
use crate::egui_shell::icons::IconId;
use crate::egui_shell::top_bar_fit::CaptionedGroupId;
use crate::interaction::resolve_result_sheet_for_shortcut;
use crate::tr;
use curvebook_doc::{AnalysisKind, DataSheet, MultivariateSpec, SheetId, TableArchetype, TableKind, VariableRole};

use super::super::dropdowns::make_ui_action;
use super::super::menu_parity::next_unused_constant_name;
use super::super::tier2_ribbon::{BandItemSpec, CaptionedGroupDef, band_item_to_dropdown_opt};
use super::super::{Tier2ActionInput, Tier2SheetContext};
use super::shared::{size_dropdown_btn, sort_dropdown_btn};
use super::{EngActOpts, GroupBuildCtx, UiActOpts};

/// Build the single bounded per-sheet contextual middle zone (`MiddleContextual`).
///
/// Swaps as one unit per sheet kind (`EmptyWorkspace` yields an empty zone; active sheet kinds
/// start with `Sheet` followed by sheet-specific groups), never shifting `LeftGlobal` or `RightGlobal`.
pub(super) fn build_middle_contextual_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    match ctx.context {
        Tier2SheetContext::EmptyWorkspace => Vec::new(),
        Tier2SheetContext::DataStructured => build_data_structured_groups(ctx),
        Tier2SheetContext::DataMultipleVariables => build_data_mv_groups(ctx),
        Tier2SheetContext::InfoSheet => build_info_groups(ctx),
        Tier2SheetContext::ResultSheet => build_result_groups(ctx),
        Tier2SheetContext::GraphSheet => build_graph_groups(ctx),
        Tier2SheetContext::LayoutSheet => build_layout_groups(ctx),
    }
}

fn quick_analysis_shortcuts_for_sheet(ds: &DataSheet) -> Vec<(&'static str, &'static str, &'static str, IconId)> {
    match ds.kind() {
        TableKind::Xy => {
            vec![("linear_reg", "Linear", "linear_regression", IconId::CurveFit), ("nonlinear", "Fit", "nonlinear", IconId::ScatterCurve)]
        }
        TableKind::Column => {
            let is_paired = matches!(
                &ds.archetype,
                TableArchetype::Column(t)
                    if t.design_hint == curvebook_doc::ColumnDesignHint::PairedRepeatedMeasures
                        && t.subcolumn_mode == curvebook_doc::SubcolumnMode::Single
            );
            if ds.archetype.column_count() == 2 {
                let (t_label, t_preset) = if is_paired { ("Paired t", "paired_t") } else { ("Unpaired t", "unpaired_t") };
                vec![("descriptive", "Desc", "descriptive_stats", IconId::Histogram), ("t_test", t_label, t_preset, IconId::BarChart)]
            } else if ds.archetype.column_count() >= 3 {
                vec![("descriptive", "Desc", "descriptive_stats", IconId::Histogram), ("one_way_anova", "ANOVA", "one_way_anova", IconId::BarChart)]
            } else {
                vec![("descriptive", "Desc", "descriptive_stats", IconId::Histogram)]
            }
        }
        TableKind::Grouped => {
            vec![("two_way_anova", "2-Way", "two_way_anova", IconId::BarChart), ("descriptive", "Desc", "descriptive_stats", IconId::Histogram)]
        }
        TableKind::Contingency | TableKind::PartsOfWhole => {
            vec![("contingency", "Chi-Sq", "contingency", IconId::ContingencyGrid)]
        }
        TableKind::Survival => vec![("kaplan_meier", "Survival", "kaplan_meier", IconId::SurvivalSteps)],
        TableKind::Nested => {
            if ds.archetype.column_count() == 2 {
                vec![("nested_t", "Nested t", "nested_t", IconId::BoxWhisker)]
            } else {
                vec![("nested_anova", "Nested", "nested_anova", IconId::BoxWhisker)]
            }
        }
        TableKind::MultipleVariables => {
            let cont_count = match &ds.archetype {
                TableArchetype::MultipleVariables(mv) => mv.variables.iter().filter(|v| v.role == VariableRole::Continuous).count(),
                _ => 0,
            };
            if cont_count >= 2 {
                vec![("pca", "PCA", "pca", IconId::PcaBiplot), ("correlation", "Corr", "correlation_matrix", IconId::HeatmapGrid)]
            } else {
                vec![("pca", "PCA", "pca", IconId::PcaBiplot), ("descriptive", "Desc", "descriptive_stats", IconId::Histogram)]
            }
        }
    }
}

fn sheet_group(ctx: &GroupBuildCtx<'_>) -> CaptionedGroupDef {
    let b = &ctx.b;
    let locale = ctx.locale;
    let doc = ctx.app.document();
    let new_sheet_btn = b.ui_act("toolbar.new_sheet", IconId::StackPlus, tr(locale, "toolbar.group.sheet"), "", true, false).with_dropdown(vec![
        b.cmd_opt(
            "toolbar.new_sheet.data",
            tr(locale, "menu.insert.new_data_table"),
            "sheet.createData",
            true,
            json!({ "kind": "column", "cols": 3, "rows": 8 }),
            None,
        ),
        b.cmd_opt("toolbar.new_sheet.analysis", tr(locale, "menu.insert.new_analysis"), "ui.analyze.open", false, json!({}), None),
        b.cmd_opt("toolbar.new_sheet.graph", tr(locale, "menu.insert.new_graph"), "ui.graph.create.open", false, json!({}), None),
        b.cmd_opt("toolbar.new_sheet.layout", tr(locale, "menu.insert.new_layout"), "layout.create", true, json!({}), None),
    ]);
    let del_btn = b.eng_act(
        "toolbar.sheet_delete",
        IconId::Trash,
        "Delete",
        "sheet.delete",
        EngActOpts::new(!ctx.active_id_str.is_empty(), json!({ "sheet_id": ctx.active_id_str })),
    );
    let freeze_cmd = if ctx.active_frozen { "sheet.unfreeze" } else { "sheet.freeze" };
    let freeze_lbl = if ctx.active_frozen { "Unfreeze" } else { "Freeze" };
    let freeze_btn = b
        .eng_act(
            "toolbar.sheet_freeze",
            IconId::Snowflake,
            freeze_lbl,
            freeze_cmd,
            EngActOpts::new(doc.active_sheet_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some()), json!({ "sheet_id": ctx.active_id_str })),
        )
        .with_active_fill(ctx.active_frozen);
    let rename_btn = b.ui_act("toolbar.sheet_rename", IconId::PencilSimple, "Rename", "ui.sheet.rename.open", !ctx.active_id_str.is_empty(), false);
    let reorder_btn = b.ui_act("toolbar.sheet_reorder", IconId::SwapVertical, "Reorder", "ui.sheet.reorder.open", doc.total_sheet_count() > 1, false);
    let note_btn = b.eng_act(
        "toolbar.add_floating_note",
        IconId::Sticker,
        "Note",
        "sheet.addFloatingNote",
        EngActOpts::new(!ctx.active_id_str.is_empty() && !ctx.active_frozen, json!({ "sheet_id": ctx.active_id_str })),
    );
    CaptionedGroupDef::grid(
        CaptionedGroupId::Sheet,
        "toolbar.group.sheet",
        tr(locale, "toolbar.group.sheet").to_owned(),
        IconId::StackPlus,
        [vec![new_sheet_btn, rename_btn, note_btn], vec![del_btn, freeze_btn, reorder_btn]],
    )
}

fn import_group(ctx: &GroupBuildCtx<'_>) -> CaptionedGroupDef {
    let b = &ctx.b;
    let locale = ctx.locale;
    let import_btn = b.ui_act("toolbar.import", IconId::ImportTable, tr(locale, "menu.file.import"), "", true, false).with_dropdown(vec![
        b.cmd_opt("toolbar.import.data", tr(locale, "cmd.ui.import.data.open"), "ui.import.data.open", false, json!({}), None),
        b.cmd_opt("toolbar.import.pzfx", tr(locale, "menu.file.import_pzfx"), "table.importPzfx", false, json!({}), None),
        b.cmd_opt("toolbar.import.prism", tr(locale, "menu.file.import_archive"), "table.importPrism", false, json!({}), None),
        b.cmd_opt("toolbar.import.reshape", tr(locale, "menu.file.import_reshape"), "ui.import.reshape.open", false, json!({}), None),
    ]);
    CaptionedGroupDef::grid(
        CaptionedGroupId::Import,
        "toolbar.group.import",
        tr(locale, "menu.file.import").to_owned(),
        IconId::ImportTable,
        [vec![import_btn], vec![]],
    )
}

fn analysis_group(ctx: &GroupBuildCtx<'_>, primary_analyze: bool) -> CaptionedGroupDef {
    let b = &ctx.b;
    let app = ctx.app;
    let doc = app.document();
    let locale = ctx.locale;
    let rs_id = resolve_result_sheet_for_shortcut(app, true);
    let on_result_sheet = rs_id.is_some();
    let rs_is_imported = rs_id.as_ref().and_then(|id| doc.result_sheet(id)).is_some_and(curvebook_doc::ResultSheet::is_imported);
    let edit_en = ctx.modal_enabled && on_result_sheet && !rs_is_imported;
    let edit_reason = if !ctx.modal_enabled {
        Some("modal dialog is active")
    } else if !on_result_sheet {
        Some("Open a ResultSheet to edit analysis parameters")
    } else if rs_is_imported {
        Some("imported result snapshots are read-only")
    } else {
        None
    };

    let analyze_btn = b.ui_act("toolbar.analyze", IconId::CurvePlus, tr(locale, "menu.analyze"), "ui.analyze.open", true, primary_analyze);
    if matches!(ctx.context, Tier2SheetContext::ResultSheet) {
        let params_btn = BandItemSpec::flat(make_ui_action(
            app,
            Tier2ActionInput::new("toolbar.edit_params", IconId::Sliders, "Parameters", "ui.editParams.open", edit_en)
                .disabled_reason(edit_reason)
                .primary(true),
        ));
        let mut retarget_spec = make_ui_action(
            app,
            Tier2ActionInput::new(
                "toolbar.change_data",
                IconId::GitFork,
                tr(locale, "toolbar.data_analyzed"),
                "analysis.retargetData",
                ctx.modal_enabled && on_result_sheet,
            ),
        );
        retarget_spec.retarget_sheet_id = rs_id.clone();
        let retarget_btn = BandItemSpec::flat(retarget_spec);
        let recalculate_btn = b.eng_act(
            "toolbar.recalculate",
            IconId::ArrowsClockwise,
            tr(locale, "cmd.analysis.run"),
            "analysis.run",
            EngActOpts::new(on_result_sheet && !rs_is_imported, json!({ "sheet_id": rs_id.as_ref().map(SheetId::as_str) })),
        );
        let clone_btn = b.ui_act("toolbar.clone_pipeline", IconId::FlowArrow, "Clone", "ui.clonePipeline.open", true, false);
        let apply_pipe_btn = b.ui_act(
            "toolbar.apply_pipeline",
            IconId::WizardHat,
            tr(locale, "toolbar.apply_pipeline"),
            "ui.applyPipeline.open",
            !doc.data_sheets.is_empty(),
            false,
        );
        let power_btn = b.ui_act("toolbar.power_wizard", IconId::Bolt, tr(locale, "cmd.ui.powerWizard.open"), "ui.powerWizard.open", true, false);
        CaptionedGroupDef::grid(
            CaptionedGroupId::Analysis,
            "toolbar.group.analysis",
            tr(locale, "toolbar.group.analysis").to_owned(),
            IconId::CurvePlus,
            [
                vec![params_btn.clone(), retarget_btn.clone(), recalculate_btn.clone()],
                vec![clone_btn.clone(), apply_pipe_btn.clone(), power_btn.clone()],
            ],
        )
        .with_anchor(analyze_btn.clone(), [vec![params_btn, retarget_btn, analyze_btn], vec![recalculate_btn, clone_btn, apply_pipe_btn, power_btn]])
    } else {
        let clone_btn = b.ui_act("toolbar.clone_pipeline", IconId::FlowArrow, "Clone", "ui.clonePipeline.open", true, false);
        let apply_pipe_btn = b.ui_act(
            "toolbar.apply_pipeline",
            IconId::WizardHat,
            tr(locale, "toolbar.apply_pipeline"),
            "ui.applyPipeline.open",
            !doc.data_sheets.is_empty(),
            false,
        );
        let mut quick_btns: Vec<BandItemSpec> = if matches!(ctx.context, Tier2SheetContext::DataStructured | Tier2SheetContext::DataMultipleVariables)
            && let Some(active_ds) = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id))
        {
            quick_analysis_shortcuts_for_sheet(active_ds)
                .into_iter()
                .map(|(suffix, label, preset, icon)| {
                    b.ui_act_with(
                        &format!("toolbar.quick_analyze.{suffix}"),
                        icon,
                        label,
                        "ui.analyze.quick",
                        UiActOpts::enabled(true).params(json!({ "sheet_id": active_ds.id.as_str(), "preset": preset })),
                    )
                })
                .collect()
        } else {
            Vec::new()
        };
        let transform_btn = b.eng_act(
            "toolbar.transform_run",
            IconId::Funnel,
            tr(locale, "toolbar.extract_rearrange"),
            "transform.run",
            EngActOpts::new(!ctx.active_id_str.is_empty(), json!({ "sheet_id": ctx.active_id_str })),
        );
        let power_btn = b.ui_act("toolbar.power_wizard", IconId::Bolt, tr(locale, "cmd.ui.powerWizard.open"), "ui.powerWizard.open", true, false);
        let include_transform = primary_analyze && !matches!(ctx.context, Tier2SheetContext::DataMultipleVariables);
        let (anchor_rows, icon_rows) = if primary_analyze && quick_btns.len() >= 2 {
            let mut q: Vec<BandItemSpec> = quick_btns.drain(..2).collect();
            let mut icon_top = vec![analyze_btn.clone()];
            icon_top.extend(q.iter().cloned());
            q.push(apply_pipe_btn.clone());
            let mut bottom = Vec::new();
            if include_transform {
                bottom.push(transform_btn);
            }
            bottom.push(clone_btn);
            bottom.push(power_btn);
            let mut icon_bottom = bottom.clone();
            icon_bottom.push(apply_pipe_btn);
            ([q, bottom], [icon_top, icon_bottom])
        } else if primary_analyze && quick_btns.len() == 1 {
            let q0 = quick_btns.remove(0);
            let mut top = vec![q0.clone(), apply_pipe_btn.clone()];
            let mut bottom = Vec::new();
            if include_transform {
                bottom.push(transform_btn.clone());
                top.push(power_btn.clone());
            } else {
                bottom.push(power_btn.clone());
            }
            bottom.push(clone_btn.clone());
            let mut icon_bottom = Vec::new();
            if include_transform {
                icon_bottom.push(transform_btn);
            }
            icon_bottom.push(clone_btn);
            if !include_transform {
                icon_bottom.push(power_btn);
            }
            ([top, bottom], [vec![analyze_btn.clone(), q0, apply_pipe_btn], icon_bottom])
        } else if primary_analyze {
            let mut bottom = Vec::new();
            if include_transform {
                bottom.push(transform_btn);
            }
            bottom.push(clone_btn);
            ([vec![apply_pipe_btn.clone(), power_btn.clone()], bottom.clone()], [vec![analyze_btn.clone(), apply_pipe_btn, power_btn], bottom])
        } else {
            ([vec![clone_btn.clone()], vec![apply_pipe_btn.clone()]], [vec![analyze_btn.clone(), apply_pipe_btn], vec![clone_btn]])
        };
        CaptionedGroupDef::grid(
            CaptionedGroupId::Analysis,
            "toolbar.group.analysis",
            tr(locale, "toolbar.group.analysis").to_owned(),
            IconId::CurvePlus,
            anchor_rows,
        )
        .with_anchor(analyze_btn, icon_rows)
    }
}

fn text_group(ctx: &GroupBuildCtx<'_>) -> CaptionedGroupDef {
    let b = &ctx.b;
    let locale = ctx.locale;
    let text_sel = ctx.live.text_selection;
    let text_selected = text_sel.enabled;
    let align_enabled = text_sel.align_enabled;
    let need_text_reason = tr(locale, "tooltip.disabled.need_text_selection");
    let align_reason =
        if text_selected && !align_enabled { "Alignment applies to graph titles, text boxes, and layout callouts." } else { need_text_reason };
    let font_btn = b
        .ui_act_with("toolbar.text_font", IconId::TextAa, "Font", "", UiActOpts::enabled(text_selected).reason(Some(need_text_reason)))
        .with_dropdown(vec![
            b.cmd_opt("toolbar.text_font.sans", "Sans (ChartSans)", "ui.text.setFont", false, json!({ "font_family": "ChartSans" }), None),
            b.cmd_opt("toolbar.text_font.serif", "Serif (ChartSerif)", "ui.text.setFont", false, json!({ "font_family": "ChartSerif" }), None),
            b.cmd_opt("toolbar.text_font.mono", "Mono (ChartMono)", "ui.text.setFont", false, json!({ "font_family": "ChartMono" }), None),
        ]);
    let size_btn = b
        .ui_act_with("toolbar.text_size", IconId::TextAa, "Size", "", UiActOpts::enabled(text_selected).reason(Some(need_text_reason)))
        .with_dropdown(vec![
            b.cmd_opt("toolbar.text_size.10", "10 pt", "ui.text.setSize", false, json!({ "font_size_pt": 10.0 }), None),
            b.cmd_opt("toolbar.text_size.14", "14 pt", "ui.text.setSize", false, json!({ "font_size_pt": 14.0 }), None),
        ]);
    let larger_btn = b.ui_act("toolbar.text_larger", IconId::TextIncrease, "Larger", "ui.text.larger", text_selected, false);
    let smaller_btn = b.ui_act("toolbar.text_smaller", IconId::TextDecrease, "Smaller", "ui.text.smaller", text_selected, false);
    let bold_btn =
        b.ui_act("toolbar.text_bold", IconId::TextB, "Bold", "ui.text.toggleBold", text_selected, false).with_active_fill(text_sel.bold_active);
    let italic_btn = b
        .ui_act("toolbar.text_italic", IconId::TextItalic, "Italic", "ui.text.toggleItalic", text_selected, false)
        .with_active_fill(text_sel.italic_active);
    let underline_btn = b
        .ui_act("toolbar.text_underline", IconId::TextUnderline, "Underline", "ui.text.toggleUnderline", text_selected, false)
        .with_active_fill(text_sel.underline_active);
    let color_btn = b
        .ui_act_with("toolbar.text_color", IconId::TextColor, "Color", "", UiActOpts::enabled(text_selected).reason(Some(need_text_reason)))
        .with_dropdown(vec![
            b.cmd_opt("toolbar.text_color.black", "Black (#000000)", "ui.text.setColor", false, json!({ "color": "#000000" }), None),
            b.cmd_opt("toolbar.text_color.blue", "Blue (#0072B2)", "ui.text.setColor", false, json!({ "color": "#0072B2" }), None),
            b.cmd_opt("toolbar.text_color.vermilion", "Vermilion (#D55E00)", "ui.text.setColor", false, json!({ "color": "#D55E00" }), None),
        ]);
    let align_btn = b
        .ui_act_with("toolbar.text_align", IconId::TextAlignLeft, "Align", "", UiActOpts::enabled(align_enabled).reason(Some(align_reason)))
        .with_dropdown(vec![
            b.cmd_opt("toolbar.text_align.left", "Align Left", "ui.text.setAlign", false, json!({ "align": "left" }), None),
            b.cmd_opt("toolbar.text_align.center", "Align Center", "ui.text.setAlign", false, json!({ "align": "center" }), None),
            b.cmd_opt("toolbar.text_align.right", "Align Right", "ui.text.setAlign", false, json!({ "align": "right" }), None),
        ]);
    let text_options = b
        .ui_act_with(
            "toolbar.text_options",
            IconId::TextAa,
            tr(locale, "toolbar.overflow"),
            "",
            UiActOpts::enabled(text_selected).reason(Some(need_text_reason)),
        )
        .with_dropdown(
            font_btn
                .dropdown_items
                .into_iter()
                .chain(size_btn.dropdown_items)
                .chain([band_item_to_dropdown_opt(&larger_btn), band_item_to_dropdown_opt(&smaller_btn)])
                .collect(),
        );
    CaptionedGroupDef::grid(
        CaptionedGroupId::Text,
        "toolbar.group.text",
        tr(locale, "toolbar.group.text").to_owned(),
        IconId::TextAa,
        [vec![bold_btn, italic_btn, text_options], vec![underline_btn, align_btn, color_btn]],
    )
}

fn build_data_structured_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    let b = &ctx.b;
    let locale = ctx.locale;
    let convert_btn = b.ui_act("toolbar.convert_archetype", IconId::Swap, "Convert", "ui.table.convertArchetype.open", true, false);
    let insert_btn = b.ui_act("toolbar.insert_col_or_rows", IconId::ColumnsPlusRight, "Insert", "ui.table.insertColumnOrRows.open", true, false);
    let clear_btn = b.ui_act("toolbar.table_clear", IconId::MinusCircle, "Clear Cells", "ui.table.clear", !ctx.active_id_str.is_empty(), false);
    let simulate_btn = b.ui_act("toolbar.table_simulate", IconId::Dice, "Simulate", "ui.table.simulateDistributions", true, false);
    let decimal_btn = b.ui_act("toolbar.decimal_format", IconId::DecimalZero, "Decimal", "ui.table.decimalFormat.open", true, false);
    let exclude_btn = b.ui_act("toolbar.exclude", IconId::ExcludeCell, "Exclude", "", true, false).with_dropdown(vec![
        b.cmd_opt("toolbar.exclude.cells", "Exclude Cells", "table.excludeCells", true, json!({ "sheet_id": ctx.active_id_str }), None),
        b.cmd_opt("toolbar.exclude.reason", "Exclude with Reason…", "ui.grid.excludeWithReason", false, json!({}), None),
        b.cmd_opt(
            "toolbar.exclude.audit",
            "Exclusion Audit Report",
            "table.exclusionAuditReport",
            true,
            json!({ "sheet_id": ctx.active_id_str }),
            None,
        ),
    ]);
    let format_points_btn = b.ui_act("toolbar.format_points", IconId::ScatterDots, "Points", "ui.formatPoints.open", true, false);
    let change_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Change,
        "toolbar.group.change",
        tr(locale, "menu.change").to_owned(),
        IconId::Swap,
        [vec![insert_btn, clear_btn, sort_dropdown_btn(ctx), simulate_btn], vec![convert_btn, decimal_btn, exclude_btn, format_points_btn]],
    );
    vec![sheet_group(ctx), analysis_group(ctx, true), change_group, import_group(ctx)]
}

fn build_data_mv_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    let b = &ctx.b;
    let locale = ctx.locale;
    let insert_btn = b.ui_act("toolbar.insert_col_or_rows", IconId::ColumnsPlusRight, "Insert", "ui.table.insertColumnOrRows.open", true, false);
    let decimal_btn = b.ui_act("toolbar.decimal_format", IconId::DecimalZero, "Decimal", "ui.table.decimalFormat.open", true, false);
    let format_points_btn = b.ui_act("toolbar.format_points", IconId::ScatterDots, "Points", "ui.formatPoints.open", true, false);
    let clear_btn = b.ui_act("toolbar.table_clear", IconId::MinusCircle, "Clear Cells", "ui.table.clear", !ctx.active_id_str.is_empty(), false);
    let change_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Change,
        "toolbar.group.change",
        tr(locale, "menu.change").to_owned(),
        IconId::ColumnsPlusRight,
        [vec![insert_btn, clear_btn], vec![format_points_btn, decimal_btn]],
    );
    let fx_btn = b.ui_act("toolbar.formula_bar", IconId::Function, "fx", "ui.table.openFormulaBar", true, false);
    let extract_btn = b.eng_act(
        "toolbar.extract_rearrange",
        IconId::Funnel,
        tr(locale, "toolbar.extract_rearrange"),
        "transform.run",
        EngActOpts::new(!ctx.active_id_str.is_empty(), json!({ "sheet_id": ctx.active_id_str })),
    );
    let sample_btn = b.ui_act("toolbar.sample", IconId::Shuffle, "Sample", "", true, false).with_dropdown(vec![
        b.cmd_opt("toolbar.sample.randomize", tr(locale, "menu.data.randomize_groups"), "ui.table.randomizeGroups", false, json!({}), None),
        b.cmd_opt("toolbar.sample.rows", tr(locale, "menu.data.random_sample"), "ui.table.randomSampleRows", false, json!({}), None),
    ]);
    let recode_btn = b.ui_act("toolbar.recode_levels", IconId::Tag, "Recode", "ui.table.recodeLevels.open", true, false);
    let simulate_btn = b.ui_act("toolbar.table_simulate", IconId::Dice, "Simulate", "ui.table.simulateDistributions", true, false);
    let data_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Data,
        "toolbar.group.data",
        tr(locale, "menu.data").to_owned(),
        IconId::Function,
        [vec![fx_btn, sort_dropdown_btn(ctx), recode_btn], vec![extract_btn, sample_btn, simulate_btn]],
    );
    vec![sheet_group(ctx), analysis_group(ctx, true), change_group, data_group, import_group(ctx)]
}

fn build_info_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    let b = &ctx.b;
    let locale = ctx.locale;
    let doc = ctx.app.document();
    let info_opt = doc.active_sheet_id.as_ref().and_then(|id| doc.info_sheet(id));
    let info_id = info_opt.map(|s| s.id.as_str()).unwrap_or_default();
    let const_name = info_opt.map(next_unused_constant_name).unwrap_or_else(|| String::from("Constant 1"));
    let add_const = b.eng_act(
        "toolbar.info_add_constant",
        IconId::PlusCircle,
        "+ Constant",
        "info.setConstant",
        EngActOpts::new(info_opt.is_some(), json!({ "sheet_id": info_id, "name": const_name, "value": Value::Null })).primary(true),
    );
    let remove_const = b.ui_act("toolbar.info_remove_constant", IconId::MinusCircle, "- Constant", "ui.info.removeConstant", true, false);
    let change_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Change,
        "toolbar.group.change",
        tr(locale, "menu.change").to_owned(),
        IconId::PlusCircle,
        [vec![add_const], vec![remove_const]],
    );
    vec![sheet_group(ctx), change_group]
}

fn build_result_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    let b = &ctx.b;
    let app = ctx.app;
    let doc = app.document();
    let locale = ctx.locale;
    let rs_id = resolve_result_sheet_for_shortcut(app, true);
    let on_result_sheet = rs_id.is_some();

    let interpret_btn = b.ui_act("toolbar.interpret", IconId::ListChecks, "Interpret", "ui.result.inspectDiagnostics", true, false);
    let copy_report_btn = b.ui_act(
        "toolbar.copy_methods_report",
        IconId::FileText,
        tr(locale, "cmd.ui.result.copyMethodsReport"),
        "ui.result.copyMethodsReport",
        true,
        false,
    );
    let interpret_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Interpret,
        "toolbar.group.interpret",
        tr(locale, "results.interpret").to_owned(),
        IconId::ListChecks,
        [vec![interpret_btn], vec![copy_report_btn]],
    );
    let decimal_btn = b.ui_act("toolbar.decimal_format", IconId::DecimalZero, "Decimals", "ui.table.decimalFormat.open", true, false);
    let tab_btn = b.eng_act(
        "toolbar.table_from_tab",
        IconId::Table,
        "Table from Tab",
        "sheet.extractResultTab",
        EngActOpts::new(on_result_sheet, json!({ "result_sheet_id": rs_id.as_ref().map_or("", SheetId::as_str) })),
    );
    let is_clustering = rs_id
        .as_ref()
        .and_then(|id| doc.result_sheet(id))
        .is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Clustering { .. })));
    let cluster_reason = (!(ctx.modal_enabled && is_clustering)).then_some(if ctx.modal_enabled {
        tr(locale, "tooltip.disabled.need_clustering")
    } else {
        "modal dialog is active"
    });
    let append_cluster = BandItemSpec::flat(make_ui_action(
        app,
        Tier2ActionInput::new(
            "toolbar.append_cluster",
            IconId::CirclesThreePlus,
            tr(locale, "cmd.ui.result.appendClusterColumn"),
            "ui.result.appendClusterColumn",
            ctx.modal_enabled && is_clustering,
        )
        .disabled_reason(cluster_reason),
    ));
    let change_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Change,
        "toolbar.group.change",
        tr(locale, "menu.change").to_owned(),
        IconId::Table,
        [vec![tab_btn, decimal_btn], vec![sort_dropdown_btn(ctx), append_cluster]],
    );
    vec![sheet_group(ctx), analysis_group(ctx, false), interpret_group, change_group]
}

fn build_graph_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    let b = &ctx.b;
    let app = ctx.app;
    let locale = ctx.locale;
    let mut graph_type_btn =
        b.ui_act("toolbar.graph_type", IconId::ChartLineUp, tr(locale, "toolbar.graph_type"), "ui.changeGraphType.open", true, false);
    graph_type_btn.opens_graph_type_gallery = true;

    let format_graph_btn = b.ui_act("toolbar.format", IconId::SlidersHorizontal, tr(locale, "toolbar.format"), "ui.inspector.open", true, false);
    let format_axes_btn = b.ui_act("toolbar.format_axes", IconId::Axes, "Format Axes", "ui.inspector.openAxes", true, false);
    let format_points_btn = b.ui_act("toolbar.format_points", IconId::ScatterDots, "Points", "ui.formatPoints.open", true, false);
    let apply_style_btn = b.ui_act("toolbar.apply_style_from", IconId::Palette, "Style", "ui.applyStyleFrom.open", true, false);
    let go_source_btn = b.ui_act("toolbar.go_to_source_data", IconId::Table, "Source Data", "ui.graph.goToSourceData", true, false);
    let mut palette_btn = BandItemSpec::flat(make_ui_action(
        app,
        Tier2ActionInput::new("toolbar.graph_palette", IconId::Palette, tr(locale, "inspector.graph.palette"), "", ctx.modal_enabled),
    ));
    palette_btn.action.rank = ActionRank::Secondary;
    palette_btn.action.tooltip = tr(locale, "studio.tip.palette_choose").to_owned();
    palette_btn.opens_palette_gallery = true;
    let graph_options = b.ui_act("toolbar.graph_options", IconId::Ruler, tr(locale, "toolbar.overflow"), "", true, false).with_dropdown(
        size_dropdown_btn(ctx)
            .dropdown_items
            .into_iter()
            .chain([band_item_to_dropdown_opt(&apply_style_btn), band_item_to_dropdown_opt(&go_source_btn)])
            .collect(),
    );

    let change_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Change,
        "toolbar.group.change",
        tr(locale, "menu.change").to_owned(),
        IconId::ChartLineUp,
        [vec![graph_type_btn, format_axes_btn, format_graph_btn], vec![format_points_btn, palette_btn, graph_options]],
    );

    let pairwise_btn = b.ui_act("toolbar.pairwise", IconId::PairwiseBrackets, "Pairwise", "ui.graph.pairwise.open", true, false);
    let cld_btn = b.ui_act("toolbar.compact_letter_display", IconId::LettersAbc, "Letters", "ui.graph.compactLetterDisplay", true, false);
    let shape_btn = b
        .ui_act("toolbar.draw_shape", IconId::Shapes, tr(locale, "toolbar.group.draw"), "", !ctx.active_id_str.is_empty(), false)
        .with_dropdown(vec![
            b.cmd_opt("toolbar.draw_shape.line", "Line", "graph.addAnnotation", true, json!({ "sheet_id": ctx.active_id_str, "kind": "line" }), None),
            b.cmd_opt(
                "toolbar.draw_shape.arrow",
                "Arrow",
                "graph.addAnnotation",
                true,
                json!({ "sheet_id": ctx.active_id_str, "kind": "arrow" }),
                None,
            ),
            b.cmd_opt(
                "toolbar.draw_shape.rect",
                "Rectangle",
                "graph.addAnnotation",
                true,
                json!({ "sheet_id": ctx.active_id_str, "kind": "rect", "shape": "rectangle" }),
                None,
            ),
            b.cmd_opt(
                "toolbar.draw_shape.ellipse",
                "Ellipse",
                "graph.addAnnotation",
                true,
                json!({ "sheet_id": ctx.active_id_str, "kind": "ellipse", "shape": "ellipse" }),
                None,
            ),
            band_item_to_dropdown_opt(&cld_btn),
        ]);
    let draw_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Draw,
        "toolbar.group.draw",
        tr(locale, "toolbar.group.draw").to_owned(),
        IconId::Shapes,
        [vec![shape_btn], vec![pairwise_btn]],
    );

    let text_box_btn = b.eng_act(
        "toolbar.write_text_box",
        IconId::Textbox,
        "Text Box",
        "graph.addAnnotation",
        EngActOpts::new(
            !ctx.active_id_str.is_empty(),
            json!({ "sheet_id": ctx.active_id_str, "kind": "text", "text": "Annotation", "x_pt": 72.0, "y_pt": 72.0 }),
        ),
    );
    let equation_btn = b.ui_act("toolbar.write_equation", IconId::Sigma, "Equation", "ui.graph.insertModelEquation", true, false);
    let image_btn =
        b.eng_act("toolbar.write_image", IconId::Image, "Image", "graph.insertImage", EngActOpts::new(!ctx.active_id_str.is_empty(), json!({})));
    let link_const_btn = b.ui_act("toolbar.link_constant", IconId::Link, "Link Const", "ui.graph.linkConstant.open", true, false);
    let write_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Write,
        "toolbar.group.write",
        tr(locale, "toolbar.group.write").to_owned(),
        IconId::Textbox,
        [vec![text_box_btn, image_btn], vec![equation_btn, link_const_btn]],
    );

    // `Arrange` on GraphSheet remains omitted until annotation alignment/order commands exist.
    vec![sheet_group(ctx), analysis_group(ctx, false), change_group, draw_group, write_group, text_group(ctx)]
}

fn build_layout_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    let b = &ctx.b;
    let locale = ctx.locale;
    let composer_btn =
        b.ui_act("toolbar.layout_composer", IconId::LayoutMosaic, tr(locale, "cmd.ui.layout.composer.open"), "ui.layout.composer.open", true, false);
    let eq_btn = b.ui_act("toolbar.layout_equalize", IconId::Scales, "Equalize", "ui.layout.equalizeScaling.open", true, false);
    let format_img_btn =
        b.ui_act("toolbar.layout_format_image", IconId::Crop, tr(locale, "cmd.ui.image.format.open"), "ui.image.format.open", true, false);
    let change_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Change,
        "toolbar.group.change",
        tr(locale, "menu.change").to_owned(),
        IconId::LayoutMosaic,
        [vec![composer_btn, size_dropdown_btn(ctx)], vec![eq_btn, format_img_btn]],
    );

    let align_btn = b.eng_act(
        "toolbar.layout_align",
        IconId::AlignLeft,
        "Align",
        "layout.alignOrigins",
        EngActOpts::new(!ctx.active_id_str.is_empty(), json!({ "sheet_id": ctx.active_id_str })),
    );
    let order_btn = b.ui_act("toolbar.layout_order", IconId::Stack, "Order", "", !ctx.active_id_str.is_empty(), false).with_dropdown(vec![
        b.cmd_opt("toolbar.layout_order.front", tr(locale, "cmd.ui.layout.bringToFront"), "ui.layout.bringToFront", false, json!({}), None),
        b.cmd_opt("toolbar.layout_order.forward", tr(locale, "cmd.ui.layout.bringForward"), "ui.layout.bringForward", false, json!({}), None),
        b.cmd_opt("toolbar.layout_order.backward", tr(locale, "cmd.ui.layout.sendBackward"), "ui.layout.sendBackward", false, json!({}), None),
        b.cmd_opt("toolbar.layout_order.back", tr(locale, "cmd.ui.layout.sendToBack"), "ui.layout.sendToBack", false, json!({}), None),
    ]);
    let arrange_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Arrange,
        "toolbar.group.arrange",
        tr(locale, "menu.arrange").to_owned(),
        IconId::AlignLeft,
        [vec![align_btn], vec![order_btn]],
    );

    let text_box_btn = b.eng_act(
        "toolbar.write_text_box",
        IconId::Textbox,
        "Text Box",
        "layout.addPanel",
        EngActOpts::new(!ctx.active_id_str.is_empty(), json!({ "sheet_id": ctx.active_id_str, "kind": "text", "markdown": "Annotation" })),
    );
    let image_btn =
        b.eng_act("toolbar.write_image", IconId::Image, "Image", "layout.insertImage", EngActOpts::new(!ctx.active_id_str.is_empty(), json!({})));
    let link_const_btn = b.ui_act("toolbar.link_constant", IconId::Link, "Link Const", "ui.graph.linkConstant.open", true, false);
    let write_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Write,
        "toolbar.group.write",
        tr(locale, "toolbar.group.write").to_owned(),
        IconId::Textbox,
        [vec![text_box_btn, image_btn], vec![link_const_btn]],
    );

    // `Draw` on LayoutSheet remains omitted until layout shape/annotation commands exist.
    vec![sheet_group(ctx), change_group, arrange_group, write_group, text_group(ctx)]
}
