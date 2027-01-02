//! Bounded per-sheet contextual Uniform 2×N Swiss Grid middle-zone toolbar groups
//! (`MiddleContextual`; `V4.8`, `V7.6`, `V7.7`, `R36.2`, `R36.3`).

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
/// start with `Sheet` followed by usage-sorted 2×N sheet-specific groups), never shifting
/// `LeftGlobal` or `RightGlobal`.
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

fn quick_analysis_shortcuts_for_sheet(ds: &DataSheet, locale: &str) -> Vec<(&'static str, &'static str, &'static str, IconId)> {
    match ds.kind() {
        TableKind::Xy => {
            vec![
                ("nonlinear", tr(locale, "toolbar.quick.fit"), "nonlinear", IconId::ScatterCurve),
                ("linear_reg", tr(locale, "toolbar.quick.linear"), "linear_regression", IconId::CurveFit),
            ]
        }
        TableKind::Column => {
            let is_paired = matches!(&ds.archetype, TableArchetype::Column(t) if t.is_matched());
            if ds.archetype.column_count() == 2 {
                let (t_label, t_preset) =
                    if is_paired { (tr(locale, "toolbar.quick.paired_t"), "paired_t") } else { (tr(locale, "toolbar.quick.unpaired_t"), "welch_t") };
                vec![
                    ("t_test", t_label, t_preset, IconId::BarChart),
                    ("descriptive", tr(locale, "toolbar.quick.desc"), "descriptive_stats", IconId::Histogram),
                ]
            } else if ds.archetype.column_count() >= 3 {
                let preset = if is_paired { "rm_one_way_anova" } else { "one_way_anova" };
                vec![
                    ("one_way_anova", tr(locale, "toolbar.quick.anova"), preset, IconId::BarChart),
                    ("descriptive", tr(locale, "toolbar.quick.desc"), "descriptive_stats", IconId::Histogram),
                ]
            } else {
                vec![("descriptive", tr(locale, "toolbar.quick.desc"), "descriptive_stats", IconId::Histogram)]
            }
        }
        TableKind::Grouped => {
            vec![
                ("two_way_anova", tr(locale, "toolbar.quick.two_way"), "two_way_anova", IconId::BarChart),
                ("descriptive", tr(locale, "toolbar.quick.desc"), "descriptive_stats", IconId::Histogram),
            ]
        }
        TableKind::Contingency | TableKind::PartsOfWhole => {
            vec![("contingency", tr(locale, "toolbar.quick.chi_sq"), "contingency", IconId::ContingencyGrid)]
        }
        TableKind::Survival => vec![("kaplan_meier", tr(locale, "toolbar.quick.survival"), "kaplan_meier", IconId::SurvivalSteps)],
        TableKind::Nested => {
            if ds.archetype.column_count() == 2 {
                vec![("nested_t", tr(locale, "toolbar.quick.nested_t"), "nested_t", IconId::BoxWhisker)]
            } else {
                vec![("nested_anova", tr(locale, "toolbar.quick.nested"), "nested_anova", IconId::BoxWhisker)]
            }
        }
        TableKind::MultipleVariables => {
            let cont_count = match &ds.archetype {
                TableArchetype::MultipleVariables(mv) => mv.variables.iter().filter(|v| v.role == VariableRole::Continuous).count(),
                _ => 0,
            };
            if cont_count >= 2 {
                vec![
                    ("pca", tr(locale, "toolbar.quick.pca"), "pca", IconId::PcaBiplot),
                    ("correlation", tr(locale, "toolbar.quick.corr"), "correlation_matrix", IconId::HeatmapGrid),
                ]
            } else {
                vec![
                    ("pca", tr(locale, "toolbar.quick.pca"), "pca", IconId::PcaBiplot),
                    ("descriptive", tr(locale, "toolbar.quick.desc"), "descriptive_stats", IconId::Histogram),
                ]
            }
        }
    }
}

/// `Sheet` (`3×2`, usage-sorted with destructive `Delete` bottom-right):
/// - Data: Row 0 `+Sheet ▾` (Cyan), `Rename`, `Transpose`; Row 1 `Info/Note`, `Freeze`, `Delete`
/// - Graph/Results/Layout/Info: Row 0 `+Sheet ▾` (Cyan), `Rename`, `Duplicate`; Row 1 `Info/Note`, `Freeze`, `Delete`
fn sheet_group(ctx: &GroupBuildCtx<'_>) -> CaptionedGroupDef {
    let b = &ctx.b;
    let locale = ctx.locale;
    let doc = ctx.app.document();
    let stage_visible = !ctx.live.is_stage_hidden(ctx.app);
    let is_data = matches!(ctx.context, Tier2SheetContext::DataStructured | Tier2SheetContext::DataMultipleVariables);

    let new_sheet_btn = b.ui_act("toolbar.new_sheet", IconId::StackPlus, tr(locale, "toolbar.group.sheet"), "", true, false).with_dropdown(vec![
        b.cmd_opt(
            "toolbar.new_sheet.data",
            tr(locale, "toolbar.new_data_table"),
            "sheet.createData",
            true,
            json!({ "kind": "column", "cols": 3, "rows": 8 }),
            None,
        ),
        b.cmd_opt("toolbar.new_sheet.info", tr(locale, "menu.insert.new_info_sheet"), "ui.info.create", false, json!({}), None),
        b.cmd_opt("toolbar.new_sheet.analysis", tr(locale, "menu.insert.new_analysis"), "ui.analyze.open", false, json!({}), None),
        b.cmd_opt("toolbar.new_sheet.graph", tr(locale, "menu.insert.new_graph"), "ui.graph.create.open", false, json!({}), None),
        b.cmd_opt("toolbar.new_sheet.layout", tr(locale, "menu.insert.new_layout"), "layout.create", true, json!({}), None),
    ]);
    let rename_btn = b.ui_act(
        "toolbar.sheet_rename",
        IconId::PencilSimple,
        tr(locale, "toolbar.rename"),
        "ui.sheet.rename.open",
        stage_visible && !ctx.active_id_str.is_empty(),
        false,
    );
    let col2_top = if is_data {
        b.eng_act(
            "toolbar.sheet_transpose",
            IconId::SwapVertical,
            tr(locale, "transform.title.transpose"),
            "transform.run",
            EngActOpts::new(stage_visible && !ctx.active_id_str.is_empty(), json!({ "sheet_id": ctx.active_id_str })),
        )
    } else {
        b.eng_act(
            "toolbar.sheet_duplicate",
            IconId::CopySimple,
            tr(locale, "cmd.sheet.duplicate"),
            "sheet.duplicate",
            EngActOpts::new(stage_visible && !ctx.active_id_str.is_empty(), json!({ "sheet_id": ctx.active_id_str })),
        )
    };

    let note_btn = b.eng_act(
        "toolbar.add_floating_note",
        IconId::Sticker,
        tr(locale, "toolbar.note"),
        "sheet.addFloatingNote",
        EngActOpts::new(stage_visible && !ctx.active_id_str.is_empty() && !ctx.active_frozen, json!({ "sheet_id": ctx.active_id_str })),
    );
    let freeze_cmd = if ctx.active_frozen { "sheet.unfreeze" } else { "sheet.freeze" };
    let freeze_lbl = if ctx.active_frozen { tr(locale, "toolbar.unfreeze") } else { tr(locale, "toolbar.freeze") };
    let can_freeze = stage_visible && doc.active_sheet_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some() || doc.result_sheet(id).is_some());
    let freeze_reason = (!can_freeze).then_some(if !stage_visible {
        tr(locale, "toolbar.command_unavailable")
    } else {
        match ctx.context {
            Tier2SheetContext::GraphSheet | Tier2SheetContext::LayoutSheet => "Graph and layout sheets cannot be frozen",
            Tier2SheetContext::InfoSheet => "Info sheets cannot be frozen",
            _ => "Select a data or result sheet to freeze",
        }
    });
    let freeze_btn = b
        .eng_act(
            "toolbar.sheet_freeze",
            IconId::Snowflake,
            freeze_lbl,
            freeze_cmd,
            EngActOpts::new(can_freeze, json!({ "sheet_id": ctx.active_id_str })).reason(freeze_reason),
        )
        .with_active_fill(ctx.active_frozen);
    let del_btn = b.eng_act(
        "toolbar.sheet_delete",
        IconId::Trash,
        tr(locale, "gallery.batch.delete"),
        "sheet.delete",
        EngActOpts::new(stage_visible && !ctx.active_id_str.is_empty() && !ctx.active_frozen, json!({ "sheet_id": ctx.active_id_str })),
    );

    CaptionedGroupDef::grid(
        CaptionedGroupId::Sheet,
        "toolbar.group.sheet",
        tr(locale, "toolbar.group.sheet").to_owned(),
        IconId::StackPlus,
        [vec![new_sheet_btn, rename_btn, col2_top], vec![note_btn, freeze_btn, del_btn]],
    )
}

/// `Import` (`1×2`, caption literally `"Import"`):
/// - Row 0: `Import ▾` (Cyan pure corner-pip picker)
/// - Row 1: `Refresh Links` (Neutral, `project.recalculate`)
fn import_group(ctx: &GroupBuildCtx<'_>) -> CaptionedGroupDef {
    let b = &ctx.b;
    let locale = ctx.locale;
    let import_btn = b.ui_act("toolbar.import", IconId::ImportTable, tr(locale, "menu.file.import"), "", true, false).with_dropdown(vec![
        b.cmd_opt("toolbar.import.data", tr(locale, "cmd.ui.import.data.open"), "ui.import.data.open", false, json!({}), None),
        b.cmd_opt("toolbar.import.pzfx", tr(locale, "menu.file.import_pzfx"), "table.importPzfx", false, json!({}), None),
        b.cmd_opt("toolbar.import.prism", tr(locale, "menu.file.import_archive"), "table.importPrism", false, json!({}), None),
        b.cmd_opt("toolbar.import.reshape", tr(locale, "menu.file.import_reshape"), "ui.import.reshape.open", false, json!({}), None),
    ]);
    let refresh_btn = b.eng_act(
        "toolbar.refresh_links",
        IconId::ArrowsClockwise,
        tr(locale, "menu.analyze.run_all"),
        "project.recalculate",
        EngActOpts::new(true, json!({})),
    );
    CaptionedGroupDef::grid(
        CaptionedGroupId::Import,
        "toolbar.group.import",
        tr(locale, "menu.file.import").to_owned(),
        IconId::ImportTable,
        [vec![import_btn], vec![refresh_btn]],
    )
}

fn analysis_group(ctx: &GroupBuildCtx<'_>, primary_analyze: bool) -> CaptionedGroupDef {
    let b = &ctx.b;
    let app = ctx.app;
    let doc = app.document();
    let locale = ctx.locale;
    let stage_visible = !ctx.live.is_stage_hidden(app);
    let rs_id = resolve_result_sheet_for_shortcut(app, true);
    let on_result_sheet = rs_id.is_some();
    let rs_is_imported = rs_id.as_ref().and_then(|id| doc.result_sheet(id)).is_some_and(curvebook_doc::ResultSheet::is_imported);
    let rs_is_frozen = rs_id.as_ref().and_then(|id| doc.result_sheet(id)).is_some_and(|rs| rs.frozen);
    let edit_en = ctx.modal_enabled && on_result_sheet && !rs_is_imported && !rs_is_frozen;
    let edit_reason = if !ctx.modal_enabled {
        Some("modal dialog is active")
    } else if !on_result_sheet {
        Some(tr(locale, "toolbar.result.edit_params_need_result"))
    } else if rs_is_imported {
        Some(tr(locale, "toolbar.result.imported_readonly"))
    } else if rs_is_frozen {
        Some(tr(locale, "toolbar.result.frozen_readonly"))
    } else {
        None
    };

    let analyze_opts =
        b.ui_act("toolbar.analyze.options", IconId::CurvePlus, tr(locale, "toolbar.analyze_options"), "", true, false).with_dropdown(vec![
            b.cmd_opt("toolbar.analyze.dialog", tr(locale, "menu.analyze"), "ui.analyze.open", false, json!({}), None),
            b.cmd_opt("toolbar.analyze.apply_pipeline", tr(locale, "toolbar.apply_pipeline"), "ui.applyPipeline.open", false, json!({}), None),
            b.cmd_opt("toolbar.analyze.clone_pipeline", tr(locale, "toolbar.clone"), "ui.clonePipeline.open", false, json!({}), None),
            b.cmd_opt("toolbar.analyze.power", tr(locale, "cmd.ui.powerWizard.open"), "ui.powerWizard.open", false, json!({}), None),
        ]);
    let analyze_split =
        b.ui_act("toolbar.analyze", IconId::CurvePlus, tr(locale, "menu.analyze"), "ui.analyze.open", true, primary_analyze).split_with(analyze_opts);

    if matches!(ctx.context, Tier2SheetContext::ResultSheet) {
        // Results Analysis (`3×2`, Col 0 paired splits):
        // Row 0: `Analyze ▾` (Purple), `Parameters`, `Change Data`
        // Row 1: `Recalculate ▾`, `Clone Pipeline`, `Power & Sample Size`
        let params_btn = BandItemSpec::flat(make_ui_action(
            app,
            Tier2ActionInput::new("toolbar.edit_params", IconId::Sliders, tr(locale, "toolbar.parameters_short"), "ui.editParams.open", edit_en)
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
                ctx.modal_enabled && stage_visible && on_result_sheet && !rs_is_frozen,
            ),
        );
        retarget_spec.retarget_sheet_id = rs_id.clone();
        let retarget_btn = BandItemSpec::flat(retarget_spec);

        let recalc_enabled = stage_visible && on_result_sheet && !rs_is_imported && !rs_is_frozen;
        let recalc_opts = b
            .ui_act_with(
                "toolbar.recalculate.options",
                IconId::ArrowsClockwise,
                tr(locale, "toolbar.recalculate_options"),
                "",
                UiActOpts::enabled(recalc_enabled).reason(edit_reason),
            )
            .with_dropdown(vec![
                b.cmd_opt(
                    "toolbar.recalculate.active",
                    tr(locale, "cmd.analysis.run"),
                    "analysis.run",
                    true,
                    json!({ "sheet_id": rs_id.as_ref().map(SheetId::as_str) }),
                    None,
                ),
                b.cmd_opt("toolbar.recalculate.all", tr(locale, "menu.analyze.run_all"), "project.recalculate", true, json!({}), None),
                b.cmd_opt("toolbar.recalculate.pipeline", tr(locale, "toolbar.apply_pipeline"), "ui.applyPipeline.open", false, json!({}), None),
            ]);
        let recalc_split = b
            .eng_act(
                "toolbar.recalculate",
                IconId::ArrowsClockwise,
                tr(locale, "cmd.analysis.run"),
                "analysis.run",
                EngActOpts::new(recalc_enabled, json!({ "sheet_id": rs_id.as_ref().map(SheetId::as_str) })).reason(edit_reason),
            )
            .split_with(recalc_opts);
        let clone_btn = b.ui_act("toolbar.clone_pipeline", IconId::FlowArrow, tr(locale, "toolbar.clone"), "ui.clonePipeline.open", true, false);
        let power_btn = b.ui_act("toolbar.power_wizard", IconId::Bolt, tr(locale, "cmd.ui.powerWizard.open"), "ui.powerWizard.open", true, false);
        return CaptionedGroupDef::grid(
            CaptionedGroupId::Analysis,
            "toolbar.group.analysis",
            tr(locale, "toolbar.group.analysis").to_owned(),
            IconId::CurvePlus,
            [vec![analyze_split, params_btn, retarget_btn], vec![recalc_split, clone_btn, power_btn]],
        );
    }

    if matches!(ctx.context, Tier2SheetContext::GraphSheet) {
        // Graph Analysis (`1×2`, paired splits):
        // Row 0: `Analyze / Add Fit ▾` (Purple)
        // Row 1: `Source Data / Graph Options ▾` (Neutral)
        let go_source_btn =
            b.ui_act("toolbar.go_to_source_data", IconId::Table, tr(locale, "toolbar.source_data"), "ui.graph.goToSourceData", true, false);
        let graph_options =
            b.ui_act("toolbar.graph_options", IconId::Ruler, tr(locale, "toolbar.source_data_options"), "", true, false).with_dropdown(
                [
                    band_item_to_dropdown_opt(&go_source_btn),
                    b.cmd_opt(
                        "toolbar.graph_change_data.bubble",
                        tr(locale, "cmd.ui.graph.bubblePlot.open"),
                        "ui.graph.bubblePlot.open",
                        false,
                        json!({}),
                        None,
                    ),
                    b.cmd_opt("toolbar.graph_options.grid", tr(locale, "cmd.ui.gridOverlay.toggle"), "ui.gridOverlay.toggle", false, json!({}), None),
                    b.cmd_opt("toolbar.graph_options.rulers", tr(locale, "cmd.ui.rulers.toggle"), "ui.rulers.toggle", false, json!({}), None),
                    b.cmd_opt(
                        "toolbar.graph_options.update_figure_style",
                        tr(locale, "cmd.ui.graph.updateFigureStyle"),
                        "ui.graph.updateFigureStyle",
                        false,
                        json!({}),
                        None,
                    ),
                ]
                .into_iter()
                .chain(size_dropdown_btn(ctx).dropdown_items)
                .collect(),
            );
        let change_data_split = b
            .ui_act("toolbar.graph_change_data", IconId::GitFork, tr(locale, "toolbar.source_data"), "ui.graph.goToSourceData", true, false)
            .split_with(graph_options);
        return CaptionedGroupDef::grid(
            CaptionedGroupId::Analysis,
            "toolbar.group.analysis",
            tr(locale, "toolbar.group.analysis").to_owned(),
            IconId::CurvePlus,
            [vec![analyze_split], vec![change_data_split]],
        );
    }

    // Data Analysis (`3×2`, Col 0 paired splits):
    // Row 0: `Analyze ▾` (Purple), quick #1 (e.g. Nonlinear Fit), quick #2 (e.g. Linear Regression / Power)
    // Row 1: `Apply Pipeline / Compare ▾`, `Transform` (or `Clone Pipeline` on MV), `Normalize / Simulate ▾`
    let quick_btns: Vec<BandItemSpec> = if let Some(active_ds) = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)) {
        quick_analysis_shortcuts_for_sheet(active_ds, locale)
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
    let power_btn = b.ui_act("toolbar.power_wizard", IconId::Bolt, tr(locale, "cmd.ui.powerWizard.open"), "ui.powerWizard.open", true, false);
    let clone_btn = b.ui_act("toolbar.clone_pipeline", IconId::FlowArrow, tr(locale, "toolbar.clone"), "ui.clonePipeline.open", true, false);

    let mut it = quick_btns.into_iter();
    let col1_top = it.next().unwrap_or_else(|| clone_btn.clone());
    let col2_top = it.next().unwrap_or(power_btn);

    let apply_pipe_opts = b
        .ui_act(
            "toolbar.apply_pipeline.options",
            IconId::WizardHat,
            tr(locale, "toolbar.apply_pipeline_options"),
            "",
            !doc.data_sheets.is_empty(),
            false,
        )
        .with_dropdown(vec![
            b.cmd_opt("toolbar.apply_pipeline.apply", tr(locale, "toolbar.apply_pipeline"), "ui.applyPipeline.open", false, json!({}), None),
            b.cmd_opt("toolbar.apply_pipeline.clone", tr(locale, "toolbar.clone"), "ui.clonePipeline.open", false, json!({}), None),
            b.cmd_opt("toolbar.apply_pipeline.compare", tr(locale, "menu.analyze"), "ui.analyze.open", false, json!({}), None),
            b.cmd_opt("toolbar.apply_pipeline.power", tr(locale, "cmd.ui.powerWizard.open"), "ui.powerWizard.open", false, json!({}), None),
        ]);
    let apply_pipe_split = b
        .ui_act(
            "toolbar.apply_pipeline",
            IconId::WizardHat,
            tr(locale, "toolbar.apply_pipeline"),
            "ui.applyPipeline.open",
            !doc.data_sheets.is_empty(),
            false,
        )
        .split_with(apply_pipe_opts);

    let col1_bot = if matches!(ctx.context, Tier2SheetContext::DataMultipleVariables) {
        clone_btn
    } else {
        b.eng_act(
            "toolbar.transform_run",
            IconId::Funnel,
            tr(locale, "toolbar.extract_rearrange"),
            "transform.run",
            EngActOpts::new(stage_visible && !ctx.active_id_str.is_empty(), json!({ "sheet_id": ctx.active_id_str })),
        )
    };
    let normalize_sim_btn = b
        .ui_act(
            "toolbar.normalize_simulate",
            IconId::TransformArrow,
            tr(locale, "toolbar.transform"),
            "",
            stage_visible && !ctx.active_id_str.is_empty(),
            false,
        )
        .with_dropdown(vec![
            b.cmd_opt(
                "toolbar.normalize_simulate.normalize",
                tr(locale, "toolbar.transform.normalize"),
                "transform.run",
                true,
                json!({ "sheet_id": ctx.active_id_str }),
                None,
            ),
            b.cmd_opt(
                "toolbar.normalize_simulate.baseline",
                tr(locale, "toolbar.transform.remove_baseline"),
                "transform.run",
                true,
                json!({ "sheet_id": ctx.active_id_str }),
                None,
            ),
            b.cmd_opt(
                "toolbar.normalize_simulate.transform",
                tr(locale, "toolbar.transform.values"),
                "transform.run",
                true,
                json!({ "sheet_id": ctx.active_id_str }),
                None,
            ),
            b.cmd_opt(
                "toolbar.normalize_simulate.simulate",
                tr(locale, "menu.insert.simulate_distributions"),
                "ui.table.simulateDistributions",
                false,
                json!({}),
                None,
            ),
        ]);

    CaptionedGroupDef::grid(
        CaptionedGroupId::Analysis,
        "toolbar.group.analysis",
        tr(locale, "toolbar.group.analysis").to_owned(),
        IconId::CurvePlus,
        [vec![analyze_split, col1_top, col2_top], vec![apply_pipe_split, col1_bot, normalize_sim_btn]],
    )
}

/// `Text` (`3×2`, 100% Neutral):
/// - Row 0: `Bold`, `Italic`, `Aa ▾`
/// - Row 1: `Underline`, `Align ▾`, `Color ▾`
fn text_group(ctx: &GroupBuildCtx<'_>) -> CaptionedGroupDef {
    let b = &ctx.b;
    let locale = ctx.locale;
    let text_sel = ctx.live.text_selection;
    let text_selected = text_sel.enabled;
    let align_enabled = text_sel.align_enabled;
    let need_text_reason = tr(locale, "tooltip.disabled.need_text_selection");
    let align_reason = if text_selected && !align_enabled { tr(locale, "toolbar.text.align_disabled_reason") } else { need_text_reason };
    let font_btn = b
        .ui_act_with(
            "toolbar.text_font",
            IconId::TextAa,
            tr(locale, "toolbar.text.font"),
            "",
            UiActOpts::enabled(text_selected).reason(Some(need_text_reason)),
        )
        .with_dropdown(vec![
            b.cmd_opt(
                "toolbar.text_font.sans",
                tr(locale, "toolbar.text.font_sans"),
                "ui.text.setFont",
                false,
                json!({ "font_family": "ChartSans" }),
                None,
            ),
            b.cmd_opt(
                "toolbar.text_font.serif",
                tr(locale, "toolbar.text.font_serif"),
                "ui.text.setFont",
                false,
                json!({ "font_family": "ChartSerif" }),
                None,
            ),
            b.cmd_opt(
                "toolbar.text_font.mono",
                tr(locale, "toolbar.text.font_mono"),
                "ui.text.setFont",
                false,
                json!({ "font_family": "ChartMono" }),
                None,
            ),
        ]);
    let size_btn = b
        .ui_act_with(
            "toolbar.text_size",
            IconId::TextAa,
            tr(locale, "toolbar.size"),
            "",
            UiActOpts::enabled(text_selected).reason(Some(need_text_reason)),
        )
        .with_dropdown(vec![
            b.cmd_opt("toolbar.text_size.10", "10 pt", "ui.text.setSize", false, json!({ "font_size_pt": 10.0 }), None),
            b.cmd_opt("toolbar.text_size.14", "14 pt", "ui.text.setSize", false, json!({ "font_size_pt": 14.0 }), None),
        ]);
    let larger_btn = b.ui_act("toolbar.text_larger", IconId::TextIncrease, tr(locale, "toolbar.text.larger"), "ui.text.larger", text_selected, false);
    let smaller_btn =
        b.ui_act("toolbar.text_smaller", IconId::TextDecrease, tr(locale, "toolbar.text.smaller"), "ui.text.smaller", text_selected, false);
    let bold_btn = b
        .ui_act("toolbar.text_bold", IconId::TextB, tr(locale, "toolbar.text.bold"), "ui.text.toggleBold", text_selected, false)
        .with_active_fill(text_sel.bold_active);
    let italic_btn = b
        .ui_act("toolbar.text_italic", IconId::TextItalic, tr(locale, "toolbar.text.italic"), "ui.text.toggleItalic", text_selected, false)
        .with_active_fill(text_sel.italic_active);
    let underline_btn = b
        .ui_act(
            "toolbar.text_underline",
            IconId::TextUnderline,
            tr(locale, "toolbar.text.underline"),
            "ui.text.toggleUnderline",
            text_selected,
            false,
        )
        .with_active_fill(text_sel.underline_active);
    let color_btn = b
        .ui_act_with(
            "toolbar.text_color",
            IconId::TextColor,
            tr(locale, "inspector.graph.color"),
            "",
            UiActOpts::enabled(text_selected).reason(Some(need_text_reason)),
        )
        .with_dropdown(vec![
            b.cmd_opt(
                "toolbar.text_color.black",
                tr(locale, "toolbar.text.color_black"),
                "ui.text.setColor",
                false,
                json!({ "color": "#000000" }),
                None,
            ),
            b.cmd_opt(
                "toolbar.text_color.blue",
                tr(locale, "toolbar.text.color_blue"),
                "ui.text.setColor",
                false,
                json!({ "color": "#0072B2" }),
                None,
            ),
            b.cmd_opt(
                "toolbar.text_color.vermilion",
                tr(locale, "toolbar.text.color_vermilion"),
                "ui.text.setColor",
                false,
                json!({ "color": "#D55E00" }),
                None,
            ),
        ]);
    let align_btn = b
        .ui_act_with(
            "toolbar.text_align",
            IconId::TextAlignLeft,
            tr(locale, "toolbar.align"),
            "",
            UiActOpts::enabled(align_enabled).reason(Some(align_reason)),
        )
        .with_dropdown(vec![
            b.cmd_opt("toolbar.text_align.left", tr(locale, "toolbar.text.align_left"), "ui.text.setAlign", false, json!({ "align": "left" }), None),
            b.cmd_opt(
                "toolbar.text_align.center",
                tr(locale, "toolbar.text.align_center"),
                "ui.text.setAlign",
                false,
                json!({ "align": "center" }),
                None,
            ),
            b.cmd_opt(
                "toolbar.text_align.right",
                tr(locale, "toolbar.text.align_right"),
                "ui.text.setAlign",
                false,
                json!({ "align": "right" }),
                None,
            ),
        ]);
    let text_options = b
        .ui_act_with(
            "toolbar.text_options",
            IconId::TextAa,
            tr(locale, "toolbar.text.font_and_size"),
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

fn exclude_dropdown_btn(ctx: &GroupBuildCtx<'_>) -> BandItemSpec {
    let b = &ctx.b;
    let locale = ctx.locale;
    let stage_visible = !ctx.live.is_stage_hidden(ctx.app);
    b.ui_act("toolbar.exclude", IconId::ExcludeCell, tr(locale, "toolbar.exclude"), "", stage_visible && !ctx.active_frozen, false).with_dropdown(
        vec![
            b.cmd_opt(
                "toolbar.exclude.cells",
                tr(locale, "cmd.table.excludeCells"),
                "table.excludeCells",
                true,
                json!({ "sheet_id": ctx.active_id_str }),
                None,
            ),
            b.cmd_opt("toolbar.exclude.reason", tr(locale, "cmd.ui.grid.excludeWithReason"), "ui.grid.excludeWithReason", false, json!({}), None),
            b.cmd_opt(
                "toolbar.exclude.audit",
                tr(locale, "toolbar.exclude.audit_report"),
                "table.exclusionAuditReport",
                true,
                json!({ "sheet_id": ctx.active_id_str }),
                None,
            ),
        ],
    )
}

fn sample_prune_dropdown_btn(ctx: &GroupBuildCtx<'_>) -> BandItemSpec {
    let b = &ctx.b;
    let locale = ctx.locale;
    let stage_visible = !ctx.live.is_stage_hidden(ctx.app);
    let active_data = ctx.app.document().active_sheet_id.as_ref().is_some_and(|id| ctx.app.document().data_sheet(id).is_some());
    b.ui_act("toolbar.sample", IconId::Shuffle, tr(locale, "toolbar.sample"), "", stage_visible && active_data, false).with_dropdown(vec![
        b.cmd_opt(
            "toolbar.sample.prune",
            tr(locale, "toolbar.transform.prune_rows"),
            "transform.run",
            true,
            json!({ "sheet_id": ctx.active_id_str }),
            None,
        ),
        b.cmd_opt("toolbar.sample.rows", tr(locale, "menu.data.random_sample"), "ui.table.randomSampleRows", false, json!({}), None),
        b.cmd_opt("toolbar.sample.randomize", tr(locale, "menu.data.randomize_groups"), "ui.table.randomizeGroups", false, json!({}), None),
    ])
}

/// Structured Data middle groups: `Sheet` (`3×2`), `Analysis` (`3×2`), `Change` (`4×2`), `Import` (`1×2`).
fn build_data_structured_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    let b = &ctx.b;
    let locale = ctx.locale;
    let stage_visible = !ctx.live.is_stage_hidden(ctx.app);
    let exclude_btn = exclude_dropdown_btn(ctx);
    let sort_btn = sort_dropdown_btn(ctx);
    let insert_btn = b.ui_act(
        "toolbar.insert_col_or_rows",
        IconId::ColumnsPlusRight,
        tr(locale, "toolbar.insert"),
        "ui.table.insertColumnOrRows.open",
        true,
        false,
    );
    let decimal_btn =
        b.ui_act("toolbar.decimal_format", IconId::DecimalZero, tr(locale, "toolbar.decimals"), "ui.table.decimalFormat.open", true, false);

    let convert_btn = b.ui_act(
        "toolbar.convert_archetype",
        IconId::Swap,
        tr(locale, "toolbar.convert"),
        "ui.table.convertArchetype.open",
        stage_visible && !ctx.active_frozen,
        false,
    );
    let sample_btn = sample_prune_dropdown_btn(ctx);
    let randomize_btn =
        b.ui_act("toolbar.randomize_groups", IconId::Dice, tr(locale, "menu.data.randomize_groups"), "ui.table.randomizeGroups", true, false);
    let format_points_btn = b.ui_act("toolbar.format_points", IconId::ScatterDots, tr(locale, "toolbar.points"), "ui.formatPoints.open", true, false);

    let change_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Change,
        "toolbar.group.change",
        tr(locale, "menu.change").to_owned(),
        IconId::ExcludeCell,
        [vec![exclude_btn, sort_btn, insert_btn, decimal_btn], vec![convert_btn, sample_btn, randomize_btn, format_points_btn]],
    );
    vec![sheet_group(ctx), analysis_group(ctx, true), change_group, import_group(ctx)]
}

/// Multiple-Variables Data middle groups: `Sheet` (`3×2`), `Analysis` (`3×2`), `Change` (`2×2`), `Data` (`3×2`), `Import` (`1×2`).
fn build_data_mv_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    let b = &ctx.b;
    let locale = ctx.locale;
    let exclude_btn = exclude_dropdown_btn(ctx);
    let insert_btn = b.ui_act(
        "toolbar.insert_col_or_rows",
        IconId::ColumnsPlusRight,
        tr(locale, "toolbar.insert"),
        "ui.table.insertColumnOrRows.open",
        true,
        false,
    );
    let decimal_btn =
        b.ui_act("toolbar.decimal_format", IconId::DecimalZero, tr(locale, "toolbar.decimals"), "ui.table.decimalFormat.open", true, false);
    let format_points_btn = b.ui_act("toolbar.format_points", IconId::ScatterDots, tr(locale, "toolbar.points"), "ui.formatPoints.open", true, false);
    let change_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Change,
        "toolbar.group.change",
        tr(locale, "menu.change").to_owned(),
        IconId::ExcludeCell,
        [vec![exclude_btn, insert_btn], vec![decimal_btn, format_points_btn]],
    );
    let fx_btn = b.ui_act("toolbar.formula_bar", IconId::Function, "fx", "ui.table.openFormulaBar", true, false);
    let recode_btn = b.ui_act("toolbar.recode_levels", IconId::Tag, tr(locale, "toolbar.recode"), "ui.table.recodeLevels.open", true, false);
    let stage_visible = !ctx.live.is_stage_hidden(ctx.app);
    let extract_btn = b.eng_act(
        "toolbar.extract_rearrange",
        IconId::Funnel,
        tr(locale, "toolbar.extract_rearrange"),
        "transform.run",
        EngActOpts::new(stage_visible && !ctx.active_id_str.is_empty(), json!({ "sheet_id": ctx.active_id_str })),
    );
    let sample_btn = sample_prune_dropdown_btn(ctx);
    let simulate_btn =
        b.ui_act("toolbar.table_simulate", IconId::Dice, tr(locale, "toolbar.simulate"), "ui.table.simulateDistributions", true, false);
    let data_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Data,
        "toolbar.group.data",
        tr(locale, "menu.data").to_owned(),
        IconId::Function,
        [vec![fx_btn, sort_dropdown_btn(ctx), recode_btn], vec![extract_btn, sample_btn, simulate_btn]],
    );
    vec![sheet_group(ctx), analysis_group(ctx, true), change_group, data_group, import_group(ctx)]
}

/// Info middle groups: `Sheet` (`3×2`), `Change` (`1×2`).
fn build_info_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    let b = &ctx.b;
    let locale = ctx.locale;
    let doc = ctx.app.document();
    let stage_visible = !ctx.live.is_stage_hidden(ctx.app);
    let info_opt = doc.active_sheet_id.as_ref().and_then(|id| doc.info_sheet(id));
    let info_id = info_opt.map(|s| s.id.as_str()).unwrap_or_default();
    let const_name = info_opt.map(next_unused_constant_name).unwrap_or_else(|| String::from("Constant 1"));
    let add_const = b.eng_act(
        "toolbar.info_add_constant",
        IconId::PlusCircle,
        tr(locale, "toolbar.add_constant"),
        "info.setConstant",
        EngActOpts::new(stage_visible && info_opt.is_some(), json!({ "sheet_id": info_id, "name": const_name, "value": Value::Null })).primary(true),
    );
    let remove_const =
        b.ui_act("toolbar.info_remove_constant", IconId::MinusCircle, tr(locale, "toolbar.remove_constant"), "ui.info.removeConstant", true, false);
    let change_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Change,
        "toolbar.group.change",
        tr(locale, "menu.change").to_owned(),
        IconId::PlusCircle,
        [vec![add_const], vec![remove_const]],
    );
    vec![sheet_group(ctx), change_group]
}

/// Results middle groups: `Sheet` (`3×2`), `Analysis` (`3×2`), `Interpret` (`2×2`), `Change` (`1×2`),
/// plus a trailing `Data` (`1×2`) group on clustering results so `Change` keeps pixel-identical
/// coordinates across every Result sheet (`DP2.2`).
fn build_result_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    let b = &ctx.b;
    let app = ctx.app;
    let doc = app.document();
    let locale = ctx.locale;
    let stage_visible = !ctx.live.is_stage_hidden(app);
    let rs_id = resolve_result_sheet_for_shortcut(app, true);
    let on_result_sheet = rs_id.is_some();

    let mut interpret_btn = b.ui_act_with(
        "toolbar.interpret",
        IconId::ListChecks,
        tr(locale, "results.interpret"),
        "ui.result.inspectDiagnostics",
        UiActOpts::enabled(true).params(json!({ "preserve_tab": true })),
    );
    interpret_btn.action.tooltip = String::from("Open the Interpret panel for assumption checks and methods report");
    let save_report_btn = b.eng_act(
        "toolbar.save_methods_report",
        IconId::InfoCircleDoc,
        tr(locale, "menu.file.save_methods_report"),
        "result.generateReport",
        EngActOpts::new(stage_visible && on_result_sheet, json!({ "result_sheet_id": rs_id.as_ref().map_or("", SheetId::as_str) })),
    );
    let copy_report_btn = b.ui_act(
        "toolbar.copy_methods_report",
        IconId::FileText,
        tr(locale, "cmd.ui.result.copyMethodsReport"),
        "ui.result.copyMethodsReport",
        true,
        false,
    );
    let copy_ai_btn = b.ui_act("toolbar.copy_for_ai", IconId::Robot, tr(locale, "toolbar.copy_for_ai"), "ui.result.copyAiBundle", true, false);
    let interpret_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Interpret,
        "toolbar.group.interpret",
        tr(locale, "results.interpret").to_owned(),
        IconId::ListChecks,
        [vec![interpret_btn, save_report_btn], vec![copy_report_btn, copy_ai_btn]],
    );
    let tab_btn = b.eng_act(
        "toolbar.table_from_tab",
        IconId::Table,
        tr(locale, "toolbar.extract_tab"),
        "sheet.extractResultTab",
        EngActOpts::new(stage_visible && on_result_sheet, json!({ "result_sheet_id": rs_id.as_ref().map_or("", SheetId::as_str) })),
    );
    let decimal_btn =
        b.ui_act("toolbar.decimal_format", IconId::DecimalZero, tr(locale, "toolbar.decimals"), "ui.table.decimalFormat.open", true, false);
    let is_clustering = rs_id
        .as_ref()
        .and_then(|id| doc.result_sheet(id))
        .is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Clustering { .. })));
    let change_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Change,
        "toolbar.group.change",
        tr(locale, "menu.change").to_owned(),
        IconId::Table,
        [vec![tab_btn], vec![decimal_btn]],
    );
    let mut groups = vec![sheet_group(ctx), analysis_group(ctx, false), interpret_group, change_group];
    if is_clustering {
        let append_cluster = b.ui_act(
            "toolbar.append_cluster",
            IconId::CirclesThreePlus,
            tr(locale, "cmd.ui.result.appendClusterColumn"),
            "ui.result.appendClusterColumn",
            true,
            false,
        );
        let find_btn = b.ui_act("toolbar.sheet_find", IconId::MagnifyingGlass, tr(locale, "menu.edit.find"), "ui.sheet.find", true, false);
        groups.push(CaptionedGroupDef::grid(
            CaptionedGroupId::Data,
            "toolbar.group.data",
            tr(locale, "menu.data").to_owned(),
            IconId::CirclesThreePlus,
            [vec![append_cluster], vec![find_btn]],
        ));
    }
    groups
}

/// Graph middle groups: `Sheet` (`3×2`), `Analysis` (`1×2`), `Change` (`3×2`), `Draw` (`1×2`), `Insert` (`2×2`), `Text` (`3×2`).
fn build_graph_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    let b = &ctx.b;
    let app = ctx.app;
    let locale = ctx.locale;
    let stage_visible = !ctx.live.is_stage_hidden(app);
    let can_edit_graph = stage_visible && !ctx.active_id_str.is_empty() && !ctx.active_frozen;
    let mut graph_type_btn =
        b.ui_act("toolbar.graph_type", IconId::ChartLineUp, tr(locale, "toolbar.graph_type"), "ui.changeGraphType.open", true, false);
    graph_type_btn.opens_graph_type_gallery = true;

    let format_axes_btn = b.ui_act("toolbar.format_axes", IconId::Axes, tr(locale, "toolbar.format_axes"), "ui.inspector.openAxes", true, false);
    let mut palette_btn = BandItemSpec::flat(make_ui_action(
        app,
        Tier2ActionInput::new(
            "toolbar.graph_palette",
            IconId::Palette,
            tr(locale, "inspector.graph.palette"),
            "",
            ctx.modal_enabled && can_edit_graph,
        ),
    ));
    palette_btn.action.rank = ActionRank::Secondary;
    palette_btn.action.tooltip = tr(locale, "studio.tip.palette_choose").to_owned();
    palette_btn.opens_palette_gallery = true;

    let apply_style_btn =
        b.ui_act("toolbar.apply_style_from", IconId::PaintRoller, tr(locale, "btn.apply_style_from"), "ui.applyStyleFrom.open", true, false);
    let format_points_btn = b.ui_act("toolbar.format_points", IconId::ScatterDots, tr(locale, "toolbar.points"), "ui.formatPoints.open", true, false);
    let format_graph_btn = b.ui_act("toolbar.format", IconId::LineStyle, tr(locale, "toolbar.format"), "ui.inspector.open", true, false);

    let change_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Change,
        "toolbar.group.change",
        tr(locale, "menu.change").to_owned(),
        IconId::ChartLineUp,
        [vec![graph_type_btn, format_axes_btn, palette_btn], vec![format_points_btn, format_graph_btn, apply_style_btn]],
    );

    // Draw (`1×2`, paired splits):
    // Row 0: `Pairwise Brackets ▾`
    // Row 1: `Shapes & Arrows ▾`
    let cld_btn = b.ui_act("toolbar.compact_letter_display", IconId::LettersAbc, "Letters", "ui.graph.compactLetterDisplay", true, false);
    let pairwise_opts = b
        .ui_act("toolbar.pairwise.options", IconId::PairwiseBrackets, tr(locale, "toolbar.pairwise_options"), "", stage_visible, false)
        .with_dropdown(vec![
            b.cmd_opt("toolbar.pairwise.brackets", tr(locale, "toolbar.pairwise"), "ui.graph.pairwise.open", false, json!({}), None),
            band_item_to_dropdown_opt(&cld_btn),
        ]);
    let pairwise_split = b
        .ui_act("toolbar.pairwise", IconId::PairwiseBrackets, tr(locale, "toolbar.pairwise"), "ui.graph.pairwise.open", stage_visible, false)
        .split_with(pairwise_opts);

    let shape_opts =
        b.ui_act("toolbar.draw_shape.options", IconId::Shapes, tr(locale, "toolbar.draw_options"), "", can_edit_graph, false).with_dropdown(vec![
            b.cmd_opt(
                "toolbar.draw_shape.arrow",
                "Arrow",
                "graph.addAnnotation",
                true,
                json!({ "sheet_id": ctx.active_id_str, "kind": "arrow" }),
                None,
            ),
            b.cmd_opt("toolbar.draw_shape.line", "Line", "graph.addAnnotation", true, json!({ "sheet_id": ctx.active_id_str, "kind": "line" }), None),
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
    let shape_split = b
        .eng_act(
            "toolbar.draw_shape",
            IconId::Shapes,
            tr(locale, "toolbar.group.draw"),
            "graph.addAnnotation",
            EngActOpts::new(can_edit_graph, json!({ "sheet_id": ctx.active_id_str, "kind": "arrow" })),
        )
        .split_with(shape_opts);
    let draw_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Draw,
        "toolbar.group.draw",
        tr(locale, "toolbar.group.draw").to_owned(),
        IconId::Shapes,
        [vec![pairwise_split], vec![shape_split]],
    );

    let text_box_btn = b.eng_act(
        "toolbar.write_text_box",
        IconId::Textbox,
        tr(locale, "toolbar.text_box"),
        "graph.addAnnotation",
        EngActOpts::new(can_edit_graph, json!({ "sheet_id": ctx.active_id_str, "kind": "text", "text": "Annotation", "x_pt": 72.0, "y_pt": 72.0 })),
    );
    let image_btn =
        b.eng_act("toolbar.write_image", IconId::Image, tr(locale, "toolbar.image"), "graph.insertImage", EngActOpts::new(can_edit_graph, json!({})));
    let equation_btn = b.ui_act("toolbar.write_equation", IconId::Sigma, tr(locale, "toolbar.equation"), "ui.graph.insertModelEquation", true, false);
    let link_const_btn = b.ui_act("toolbar.link_constant", IconId::Link, tr(locale, "toolbar.link_const"), "ui.graph.linkConstant.open", true, false);
    let write_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Write,
        "toolbar.group.write",
        tr(locale, "toolbar.group.write").to_owned(),
        IconId::Textbox,
        [vec![text_box_btn, image_btn], vec![equation_btn, link_const_btn]],
    );

    vec![sheet_group(ctx), analysis_group(ctx, false), change_group, draw_group, write_group, text_group(ctx)]
}

/// Layout middle groups: `Sheet` (`3×2`), `Change` (`2×2`), `Arrange` (`1×2`), `Insert` (`2×2`), `Text` (`3×2`).
fn build_layout_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    let b = &ctx.b;
    let locale = ctx.locale;
    let composer_btn =
        b.ui_act("toolbar.layout_composer", IconId::LayoutMosaic, tr(locale, "cmd.ui.layout.composer.open"), "ui.layout.composer.open", true, false);
    let eq_btn = b.ui_act("toolbar.layout_equalize", IconId::Scales, tr(locale, "toolbar.equalize"), "ui.layout.equalizeScaling.open", true, false);
    let format_img_btn =
        b.ui_act("toolbar.layout_format_image", IconId::Crop, tr(locale, "cmd.ui.image.format.open"), "ui.image.format.open", true, false);
    let change_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Change,
        "toolbar.group.change",
        tr(locale, "menu.change").to_owned(),
        IconId::LayoutMosaic,
        [vec![composer_btn, size_dropdown_btn(ctx)], vec![eq_btn, format_img_btn]],
    );

    let stage_visible = !ctx.live.is_stage_hidden(ctx.app);
    let can_edit_layout = stage_visible && !ctx.active_id_str.is_empty() && !ctx.active_frozen;
    let align_btn = b.eng_act(
        "toolbar.layout_align",
        IconId::AlignLeft,
        tr(locale, "toolbar.align"),
        "layout.alignOrigins",
        EngActOpts::new(can_edit_layout, json!({ "sheet_id": ctx.active_id_str })),
    );
    let order_btn = b.ui_act("toolbar.layout_order", IconId::Stack, tr(locale, "toolbar.order"), "", can_edit_layout, false).with_dropdown(vec![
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
        tr(locale, "toolbar.text_box"),
        "layout.addPanel",
        EngActOpts::new(can_edit_layout, json!({ "sheet_id": ctx.active_id_str, "kind": "text", "markdown": "Annotation" })),
    );
    let image_btn = b.eng_act(
        "toolbar.write_image",
        IconId::Image,
        tr(locale, "toolbar.image"),
        "layout.insertImage",
        EngActOpts::new(can_edit_layout, json!({})),
    );
    let link_const_btn = b.ui_act("toolbar.link_constant", IconId::Link, tr(locale, "toolbar.link_const"), "ui.graph.linkConstant.open", true, false);
    let grid_btn = b
        .ui_act("toolbar.grid_overlay", IconId::HeatmapGrid, tr(locale, "cmd.ui.gridOverlay.toggle"), "ui.gridOverlay.toggle", true, false)
        .with_active_fill(ctx.app.canvas_dialogs.grid_overlay_visible);
    let write_group = CaptionedGroupDef::grid(
        CaptionedGroupId::Write,
        "toolbar.group.write",
        tr(locale, "toolbar.group.write").to_owned(),
        IconId::Textbox,
        [vec![text_box_btn, image_btn], vec![link_const_btn, grid_btn]],
    );

    vec![sheet_group(ctx), change_group, arrange_group, write_group, text_group(ctx)]
}
