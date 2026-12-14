//! Context-sensitive Tier-2 captioned-group definitions and command dropdown builders.

use serde_json::{Value, json};

use crate::UiApp;
use crate::egui_shell::ActionRank;
use crate::egui_shell::icons::IconId;
use crate::egui_shell::top_bar_fit::CaptionedGroupId;
use crate::interaction::resolve_result_sheet_for_shortcut;
use crate::menus::{command_disabled_reason_for_app, command_tooltip};
use crate::tr;
use curvebook_doc::{AnalysisKind, DataSheet, MultivariateSpec, SheetId, TableArchetype, TableKind, VariableRole};

use super::dropdowns::{format_command_tooltip, make_engine_action, make_ui_action, resolve_command_shortcut_for_platform};
use super::menu_parity::{localized_submenu_variant_label, next_unused_constant_name, submenu_variants_for_command};
use super::tier2_ribbon::{BandItemSpec, CaptionedGroupDef, DropdownOptionSpec, band_item_to_dropdown_opt, landmark_ink_for_widget};
use super::{Tier2ActionInput, Tier2SheetContext, TopChromeLiveViews};

pub(super) fn detect_tier2_context(app: &UiApp) -> Tier2SheetContext {
    let doc = app.document();
    if doc.total_sheet_count() == 0 {
        return Tier2SheetContext::EmptyWorkspace;
    }
    let Some(active_id) = doc.active_sheet_id.as_ref() else {
        return Tier2SheetContext::EmptyWorkspace;
    };
    if let Some(ds) = doc.data_sheet(active_id) {
        return if matches!(ds.archetype, TableArchetype::MultipleVariables(_)) {
            Tier2SheetContext::DataMultipleVariables
        } else {
            Tier2SheetContext::DataStructured
        };
    }
    if doc.info_sheet(active_id).is_some() {
        return Tier2SheetContext::InfoSheet;
    }
    if doc.result_sheet(active_id).is_some() {
        return Tier2SheetContext::ResultSheet;
    }
    if doc.graph_sheet(active_id).is_some() {
        return Tier2SheetContext::GraphSheet;
    }
    if doc.layout_sheet(active_id).is_some() {
        return Tier2SheetContext::LayoutSheet;
    }
    Tier2SheetContext::EmptyWorkspace
}

impl<'a> Tier2ActionInput<'a> {
    fn new(widget_id: &'a str, icon: IconId, label: &'a str, command_id: &'a str, enabled: bool) -> Self {
        Self { widget_id, icon, label, command_id, params: json!({}), enabled, disabled_reason: None, primary: false }
    }

    fn params(mut self, params: Value) -> Self {
        self.params = params;
        self
    }

    const fn primary(mut self, primary: bool) -> Self {
        self.primary = primary;
        self
    }

    const fn disabled_reason(mut self, reason: Option<&'a str>) -> Self {
        self.disabled_reason = reason;
        self
    }
}

struct CommandDropdownBuilder<'a> {
    app: &'a UiApp,
    modal_enabled: bool,
    live: TopChromeLiveViews,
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

impl<'a> CommandDropdownBuilder<'a> {
    fn cmd_opt(&self, wid: &str, label: &str, command_id: &str, is_engine: bool, params: Value, variant: Option<&str>) -> DropdownOptionSpec {
        let doc_enabled = self.live.ui_command_enabled(self.app, command_id);
        let eff_enabled = self.modal_enabled && doc_enabled;
        let disabled_reason = if !self.modal_enabled {
            Some(String::from("modal dialog is active"))
        } else if !doc_enabled {
            Some(command_disabled_reason_for_app(self.app, command_id).to_owned())
        } else {
            None
        };
        let tip = command_tooltip(self.app, command_id);
        let shortcut = resolve_command_shortcut_for_platform(self.app, command_id, tip.as_ref());
        DropdownOptionSpec {
            widget_id: wid.to_owned(),
            label: label.to_owned(),
            command_id: command_id.to_owned(),
            variant: variant.map(str::to_owned),
            params,
            is_engine,
            enabled: eff_enabled,
            disabled_reason,
            tooltip: format_command_tooltip(tip.as_ref()),
            shortcut,
            retarget_sheet_id: None,
        }
    }

    fn ui_act(&self, wid: &str, icon: IconId, label: &str, cmd: &str, enabled: bool, primary: bool) -> BandItemSpec {
        self.ui_act_params(wid, icon, label, cmd, json!({}), enabled, primary, None)
    }

    #[allow(clippy::too_many_arguments)]
    fn ui_act_params(
        &self,
        wid: &str,
        icon: IconId,
        label: &str,
        cmd: &str,
        params: Value,
        enabled: bool,
        primary: bool,
        disabled_reason_override: Option<&'a str>,
    ) -> BandItemSpec {
        let doc_en = cmd.is_empty() || self.live.ui_command_enabled(self.app, cmd);
        let eff = self.modal_enabled && enabled && doc_en;
        let reason = (!eff).then(|| {
            if !self.modal_enabled {
                "modal dialog is active"
            } else if let Some(override_reason) = disabled_reason_override {
                override_reason
            } else if !cmd.is_empty() && !doc_en {
                command_disabled_reason_for_app(self.app, cmd)
            } else {
                "Command unavailable"
            }
        });
        BandItemSpec::flat(make_ui_action(
            self.app,
            Tier2ActionInput::new(wid, icon, label, cmd, eff).params(params).disabled_reason(reason).primary(primary),
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn eng_act(&self, wid: &str, icon: IconId, label: &str, cmd: &str, enabled: bool, params: Value, primary: bool) -> BandItemSpec {
        let doc_en = cmd.is_empty() || self.live.ui_command_enabled(self.app, cmd);
        let eff = self.modal_enabled && enabled && doc_en;
        let reason = (!eff).then(|| {
            if !self.modal_enabled {
                "modal dialog is active"
            } else if !cmd.is_empty() && !doc_en {
                command_disabled_reason_for_app(self.app, cmd)
            } else {
                "Command unavailable"
            }
        });
        BandItemSpec::flat(make_engine_action(
            self.app,
            Tier2ActionInput::new(wid, icon, label, cmd, eff).params(params).disabled_reason(reason).primary(primary),
            true,
        ))
    }
}

pub(super) fn collect_captioned_groups(
    app: &UiApp,
    modal_enabled: bool,
    has_pending_edit: bool,
    host_draws_menu_bar: bool,
    layout_dpi: u16,
    live: TopChromeLiveViews,
) -> Vec<CaptionedGroupDef> {
    let doc = app.document();
    let locale = app.locale.as_str();
    let context = detect_tier2_context(app);
    let b = CommandDropdownBuilder { app, modal_enabled, live };
    let has_pending = has_pending_edit || app.egui_views.trailing_studio.has_effective_pending_edit(doc);
    let can_undo = app.session().undo_depth() > 0 || has_pending;
    let can_redo = !has_pending && app.session().redo_depth() > 0;
    let active_id_str = doc.active_sheet_id.as_ref().map_or("", SheetId::as_str);
    let active_frozen = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| ds.frozen);

    let file_group = || {
        let new_btn = b.eng_act(
            "toolbar.new",
            IconId::FilePlus,
            tr(locale, "toolbar.new"),
            "project.new",
            true,
            json!({}),
            matches!(context, Tier2SheetContext::EmptyWorkspace),
        );
        let new_options = b.ui_act("toolbar.new.options", IconId::FilePlus, tr(locale, "toolbar.new_options"), "", true, false).with_dropdown(vec![
            b.cmd_opt("toolbar.new.project", tr(locale, "toolbar.new"), "project.new", true, json!({}), None),
            b.cmd_opt("toolbar.new.template", tr(locale, "menu.file.new_from_template"), "project.instantiateTemplate", true, json!({}), None),
            b.cmd_opt("toolbar.new.example", tr(locale, "menu.file.open_example"), "ui.project.openExample", false, json!({}), None),
        ]);
        let open_btn = b.ui_act("toolbar.open", IconId::FolderOpen, tr(locale, "toolbar.open"), "project.open", true, false);
        let save_options =
            b.ui_act("toolbar.save.options", IconId::FloppyDisk, tr(locale, "toolbar.save_options"), "", true, false).with_dropdown(vec![
                b.cmd_opt("toolbar.save.default", tr(locale, "toolbar.save"), "project.save", false, json!({}), None),
                b.cmd_opt("toolbar.save_as", tr(locale, "menu.file.save_as"), "file.save_as", false, json!({}), None),
                b.cmd_opt("toolbar.save_template", tr(locale, "menu.file.save_template"), "project.saveTemplate", false, json!({}), None),
            ]);
        let save_btn = b.ui_act("toolbar.save", IconId::FloppyDisk, tr(locale, "toolbar.save"), "project.save", true, false).split_with(save_options);
        let example_btn =
            b.ui_act("toolbar.open_example", IconId::BookOpen, tr(locale, "menu.file.open_example"), "ui.project.openExample", true, false);
        let new_split = new_btn.split_with(new_options);
        CaptionedGroupDef::grid(
            CaptionedGroupId::File,
            "toolbar.group.file",
            tr(locale, "menu.file").to_owned(),
            IconId::FolderOpen,
            [vec![new_split.clone()], vec![open_btn.clone(), example_btn.clone()]],
        )
        .with_anchor(save_btn.clone(), [vec![new_split, open_btn], vec![save_btn, example_btn]])
    };

    let sheet_group = || {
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
            !active_id_str.is_empty(),
            json!({ "sheet_id": active_id_str }),
            false,
        );
        let freeze_cmd = if active_frozen { "sheet.unfreeze" } else { "sheet.freeze" };
        let freeze_lbl = if active_frozen { "Unfreeze" } else { "Freeze" };
        let freeze_btn = b
            .eng_act(
                "toolbar.sheet_freeze",
                IconId::Snowflake,
                freeze_lbl,
                freeze_cmd,
                doc.active_sheet_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some()),
                json!({ "sheet_id": active_id_str }),
                false,
            )
            .with_active_fill(active_frozen);
        let rename_btn = b.ui_act("toolbar.sheet_rename", IconId::PencilSimple, "Rename", "ui.sheet.rename.open", !active_id_str.is_empty(), false);
        let reorder_btn =
            b.ui_act("toolbar.sheet_reorder", IconId::SwapVertical, "Reorder", "ui.sheet.reorder.open", doc.total_sheet_count() > 1, false);
        let note_btn = b.eng_act(
            "toolbar.add_floating_note",
            IconId::Sticker,
            "Note",
            "sheet.addFloatingNote",
            !active_id_str.is_empty() && !active_frozen,
            json!({ "sheet_id": active_id_str }),
            false,
        );
        CaptionedGroupDef::grid(
            CaptionedGroupId::Sheet,
            "toolbar.group.sheet",
            tr(locale, "toolbar.group.sheet").to_owned(),
            IconId::StackPlus,
            [vec![new_sheet_btn, rename_btn, note_btn], vec![del_btn, freeze_btn, reorder_btn]],
        )
    };

    let undo_group = || {
        let mut undo_spec = make_engine_action(
            app,
            Tier2ActionInput::new("toolbar.undo", IconId::ArrowUUpLeft, tr(locale, "toolbar.undo"), "edit.undo", modal_enabled && can_undo)
                .disabled_reason((!(modal_enabled && can_undo)).then_some(if modal_enabled {
                    tr(locale, "tooltip.disabled.nothing_undo")
                } else {
                    "modal dialog is active"
                })),
            can_undo,
        );
        undo_spec.rank = ActionRank::Overflow;
        let mut redo_spec = make_engine_action(
            app,
            Tier2ActionInput::new("toolbar.redo", IconId::ArrowUUpRight, tr(locale, "toolbar.redo"), "edit.redo", modal_enabled && can_redo)
                .disabled_reason((!(modal_enabled && can_redo)).then_some(if modal_enabled {
                    tr(locale, "tooltip.disabled.nothing_redo")
                } else {
                    "modal dialog is active"
                })),
            can_redo,
        );
        redo_spec.rank = ActionRank::Overflow;
        CaptionedGroupDef::grid(
            CaptionedGroupId::Undo,
            "toolbar.group.undo",
            tr(locale, "menu.edit.undo").to_owned(),
            IconId::ArrowUUpLeft,
            [vec![BandItemSpec::flat(undo_spec)], vec![BandItemSpec::flat(redo_spec)]],
        )
    };

    let clipboard_group = || {
        let cut_btn = b.ui_act("toolbar.cut", IconId::Scissors, tr(locale, "menu.edit.cut"), "edit.cut", true, false);
        let copy_btn = b.ui_act("toolbar.copy", IconId::Copy, tr(locale, "menu.edit.copy"), "edit.copy", true, false);
        let paste_btn = b.ui_act("toolbar.paste", IconId::ClipboardText, tr(locale, "menu.edit.paste"), "edit.paste", true, false);
        let paste_sp_btn =
            b.ui_act("toolbar.paste_special", IconId::ClipboardText, tr(locale, "menu.edit.paste_special"), "", true, false).with_dropdown(vec![
                b.cmd_opt("toolbar.paste_special.default", tr(locale, "menu.edit.paste"), "edit.paste", false, json!({}), None),
                b.cmd_opt("toolbar.paste_special.paste", tr(locale, "menu.edit.paste_special"), "table.paste", false, json!({}), None),
                b.cmd_opt("toolbar.paste_special.transpose", tr(locale, "menu.edit.paste_transpose"), "table.pasteTranspose", false, json!({}), None),
                b.cmd_opt("toolbar.paste_special.link", tr(locale, "menu.edit.paste_link"), "table.pasteLink", true, json!({}), None),
                b.cmd_opt("toolbar.paste_special.result", "Paste Result Table", "edit.pasteResultTable", true, json!({}), None),
                b.cmd_opt("toolbar.paste_special.image", "Paste Image", "edit.pasteImage", true, json!({}), None),
            ]);
        let paste_split = paste_btn.split_with(paste_sp_btn);
        CaptionedGroupDef::grid(
            CaptionedGroupId::Clipboard,
            "toolbar.group.clipboard",
            tr(locale, "toolbar.group.clipboard").to_owned(),
            IconId::ClipboardText,
            [vec![cut_btn.clone()], vec![copy_btn.clone()]],
        )
        .with_anchor(paste_split.clone(), [vec![cut_btn, copy_btn], vec![paste_split]])
    };

    let rs_id = resolve_result_sheet_for_shortcut(app, true);
    let on_result_sheet = rs_id.is_some();
    let rs_is_imported = rs_id.as_ref().and_then(|id| doc.result_sheet(id)).is_some_and(curvebook_doc::ResultSheet::is_imported);
    let edit_en = modal_enabled && on_result_sheet && !rs_is_imported;
    let edit_reason = if !modal_enabled {
        Some("modal dialog is active")
    } else if !on_result_sheet {
        Some("Open a ResultSheet to edit analysis parameters")
    } else if rs_is_imported {
        Some("imported result snapshots are read-only")
    } else {
        None
    };

    let analysis_group = |primary_analyze: bool| {
        let analyze_btn = b.ui_act("toolbar.analyze", IconId::CurvePlus, tr(locale, "menu.analyze"), "ui.analyze.open", true, primary_analyze);
        if matches!(context, Tier2SheetContext::ResultSheet) {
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
                    modal_enabled && on_result_sheet,
                ),
            );
            retarget_spec.retarget_sheet_id = rs_id.clone();
            let retarget_btn = BandItemSpec::flat(retarget_spec);
            let recalculate_btn = b.eng_act(
                "toolbar.recalculate",
                IconId::ArrowsClockwise,
                tr(locale, "cmd.analysis.run"),
                "analysis.run",
                on_result_sheet && !rs_is_imported,
                json!({ "sheet_id": rs_id.as_ref().map(SheetId::as_str) }),
                false,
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
            .with_anchor(
                analyze_btn.clone(),
                [vec![params_btn, retarget_btn, analyze_btn], vec![recalculate_btn, clone_btn, apply_pipe_btn, power_btn]],
            )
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
            let mut quick_btns: Vec<BandItemSpec> = if matches!(context, Tier2SheetContext::DataStructured | Tier2SheetContext::DataMultipleVariables)
                && let Some(active_ds) = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id))
            {
                quick_analysis_shortcuts_for_sheet(active_ds)
                    .into_iter()
                    .map(|(suffix, label, preset, icon)| {
                        b.ui_act_params(
                            &format!("toolbar.quick_analyze.{suffix}"),
                            icon,
                            label,
                            "ui.analyze.quick",
                            json!({ "sheet_id": active_ds.id.as_str(), "preset": preset }),
                            true,
                            false,
                            None,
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
                !active_id_str.is_empty(),
                json!({ "sheet_id": active_id_str }),
                false,
            );
            let power_btn = b.ui_act("toolbar.power_wizard", IconId::Bolt, tr(locale, "cmd.ui.powerWizard.open"), "ui.powerWizard.open", true, false);
            let include_transform = primary_analyze && !matches!(context, Tier2SheetContext::DataMultipleVariables);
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
    };

    let import_export_group = || {
        let import_btn = b.ui_act("toolbar.import", IconId::ImportTable, tr(locale, "menu.file.import"), "", true, false).with_dropdown(vec![
            b.cmd_opt("toolbar.import.data", tr(locale, "cmd.ui.import.data.open"), "ui.import.data.open", false, json!({}), None),
            b.cmd_opt("toolbar.import.pzfx", tr(locale, "menu.file.import_pzfx"), "table.importPzfx", false, json!({}), None),
            b.cmd_opt("toolbar.import.prism", tr(locale, "menu.file.import_archive"), "table.importPrism", false, json!({}), None),
            b.cmd_opt("toolbar.import.reshape", tr(locale, "menu.file.import_reshape"), "ui.import.reshape.open", false, json!({}), None),
        ]);
        let mut opts = Vec::new();
        if matches!(context, Tier2SheetContext::ResultSheet) {
            opts.push(b.cmd_opt(
                "toolbar.export.res_csv",
                tr(locale, "menu.file.export_results_csv"),
                "ui.export.resultsCsv.open",
                false,
                json!({}),
                None,
            ));
            opts.push(b.cmd_opt(
                "toolbar.export.res_json",
                tr(locale, "menu.file.export_results_json"),
                "analysis.exportJson",
                false,
                json!({}),
                None,
            ));
            opts.push(b.cmd_opt(
                "toolbar.export.report",
                tr(locale, "menu.file.save_methods_report"),
                "result.generateReport",
                false,
                json!({}),
                None,
            ));
        } else {
            opts.push(b.cmd_opt(
                "toolbar.export.csv",
                tr(locale, "menu.file.export_data_table_csv"),
                "ui.export.tableCsv.open",
                false,
                json!({}),
                None,
            ));
        }
        opts.push(b.cmd_opt(
            "toolbar.export.all_csv",
            tr(locale, "menu.file.export_all_tables_csv"),
            "ui.export.allTablesCsv.open",
            false,
            json!({}),
            None,
        ));
        opts.push(b.cmd_opt("toolbar.export.pzfx", ".pzfx file…", "ui.export.pzfx.open", false, json!({}), None));
        opts.push(b.cmd_opt("toolbar.export.prism", ".prism file…", "ui.export.archive.open", false, json!({}), None));
        let export_btn = b.ui_act("toolbar.export", IconId::ExportTable, tr(locale, "menu.file.export"), "", true, false).with_dropdown(opts);
        let print_btn = b.ui_act("toolbar.print", IconId::Printer, tr(locale, "toolbar.print"), "ui.print.open", true, false);
        let (caption, row1, row2) = if matches!(context, Tier2SheetContext::ResultSheet) {
            (tr(locale, "menu.file.export").to_owned(), vec![export_btn], vec![print_btn])
        } else {
            (String::from("Transfer"), vec![import_btn], vec![export_btn])
        };
        CaptionedGroupDef::grid(CaptionedGroupId::Export, "toolbar.group.export", caption, IconId::ExportTable, [row1, row2])
    };

    let export_figure_group = || {
        let export_fig = BandItemSpec::flat(make_ui_action(
            app,
            Tier2ActionInput::new("toolbar.export_figure", IconId::Export, tr(locale, "toolbar.export_svg"), "ui.export.figure.open", modal_enabled)
                .params(json!({ "dpi": layout_dpi }))
                .primary(true),
        ));
        let preflight = b.ui_act("toolbar.preflight", IconId::SealCheck, "Preflight", "ui.canvas.preflight", true, false);
        let print_btn = b.ui_act("toolbar.print", IconId::Printer, tr(locale, "toolbar.print"), "ui.print.open", true, false);
        let cvd_btn = b.ui_act("toolbar.preview_filter", IconId::Eye, "Color Vision Preview", "", true, false).with_dropdown(vec![
            b.cmd_opt("toolbar.cvd.normal", "Normal Vision", "ui.previewFilter.set", false, json!({ "filter": "normal" }), None),
            b.cmd_opt("toolbar.cvd.deut", "Deuteranopia", "ui.previewFilter.set", false, json!({ "filter": "deuteranopia" }), None),
            b.cmd_opt("toolbar.cvd.prot", "Protanopia", "ui.previewFilter.set", false, json!({ "filter": "protanopia" }), None),
            b.cmd_opt("toolbar.cvd.trit", "Tritanopia", "ui.previewFilter.set", false, json!({ "filter": "tritanopia" }), None),
            b.cmd_opt("toolbar.cvd.gray", "Grayscale Print", "ui.previewFilter.set", false, json!({ "filter": "grayscale" }), None),
        ]);
        CaptionedGroupDef::grid(
            CaptionedGroupId::Export,
            "toolbar.group.export",
            tr(locale, "menu.file.export").to_owned(),
            IconId::Export,
            [vec![export_fig, preflight], vec![print_btn, cvd_btn]],
        )
    };

    let pane_group = || {
        let nav_open = app.nav.navigator_open && !live.leading_collapsed_rail;
        let insp_open = app.nav.inspector_open && !live.trailing_collapsed_rail;
        let family_open = app.family_open;
        let nav_btn = b
            .ui_act("toolbar.pane_navigator", IconId::SidebarSimple, tr(locale, "cmd.ui.navigator.toggle"), "ui.navigator.toggle", true, false)
            .with_active_fill(nav_open);
        let insp_btn = b
            .ui_act("toolbar.pane_inspector", IconId::SidebarRight, tr(locale, "cmd.ui.inspector.toggle"), "ui.inspector.toggle", true, false)
            .with_active_fill(insp_open);
        let split_enabled = doc.total_sheet_count() > 0;
        let split_reason = (!split_enabled).then_some("Open or create a sheet to split the workspace");
        let mut split_btn = b
            .ui_act_params("toolbar.split", IconId::SquareSplitHorizontal, "Split", "ui.split.toggle", json!({}), split_enabled, false, split_reason)
            .with_active_fill(app.split.enabled);
        split_btn.opens_split_menu = true;
        let family_btn = b
            .ui_act("toolbar.pane_family", IconId::TreeStructure, tr(locale, "cmd.ui.family.toggle"), "ui.family.toggle", true, false)
            .with_active_fill(family_open);
        CaptionedGroupDef::grid(
            CaptionedGroupId::Pane,
            "toolbar.group.pane",
            tr(locale, "toolbar.group.pane").to_owned(),
            IconId::SquareSplitHorizontal,
            [vec![nav_btn, insp_btn], vec![split_btn, family_btn]],
        )
    };

    let help_group = || {
        let mut help_opts = vec![
            b.cmd_opt("toolbar.help.cite", tr(locale, "menu.help.cite"), "app.cite", false, json!({}), None),
            b.cmd_opt("toolbar.help.manual", tr(locale, "cmd.app.manual"), "app.manual", false, json!({}), None),
            b.cmd_opt("toolbar.help.feedback", tr(locale, "menu.help.feedback"), "app.feedback", false, json!({}), None),
        ];
        if !host_draws_menu_bar {
            help_opts.push(b.cmd_opt("toolbar.help.about", tr(locale, "menu.help.about"), "app.about", false, json!({}), None));
        }
        let help_btn = b.ui_act("toolbar.help", IconId::Question, tr(locale, "menu.help"), "", true, false).with_dropdown(help_opts);
        CaptionedGroupDef::grid(
            CaptionedGroupId::Help,
            "toolbar.group.help",
            tr(locale, "menu.help").to_owned(),
            IconId::Question,
            [vec![help_btn], vec![]],
        )
    };

    let size_dropdown_btn = || {
        let preset_opts = submenu_variants_for_command("ui.canvas.applyPreset")
            .unwrap_or(&[])
            .iter()
            .map(|&(fallback, var)| {
                let lbl = localized_submenu_variant_label(locale, "ui.canvas.applyPreset", var, fallback);
                b.cmd_opt(&format!("toolbar.canvas_size.{var}"), lbl, "ui.canvas.applyPreset", false, json!({}), Some(var))
            })
            .collect();
        b.ui_act("toolbar.canvas_size", IconId::Ruler, "Size", "", true, false).with_dropdown(preset_opts)
    };

    let sort_dropdown_btn = || {
        b.ui_act("toolbar.sort", IconId::SortAz, "Sort", "", true, false).with_dropdown(vec![
            b.cmd_opt("toolbar.sort.asc", "Sort Rows Ascending", "ui.table.sortRowsAsc", false, json!({}), None),
            b.cmd_opt("toolbar.sort.desc", "Sort Rows Descending", "ui.table.sortRowsDesc", false, json!({}), None),
            b.cmd_opt("toolbar.sort.titles", "Sort by Row Titles", "ui.table.sortByRowTitles", false, json!({}), None),
        ])
    };

    let text_group = || {
        let text_sel = live.text_selection;
        let text_selected = text_sel.enabled;
        let align_enabled = text_sel.align_enabled;
        let need_text_reason = tr(locale, "tooltip.disabled.need_text_selection");
        let align_reason =
            if text_selected && !align_enabled { "Alignment applies to graph titles, text boxes, and layout callouts." } else { need_text_reason };
        let font_btn = b
            .ui_act_params("toolbar.text_font", IconId::TextAa, "Font", "", json!({}), text_selected, false, Some(need_text_reason))
            .with_dropdown(vec![
                b.cmd_opt("toolbar.text_font.sans", "Sans (ChartSans)", "ui.text.setFont", false, json!({ "font_family": "ChartSans" }), None),
                b.cmd_opt("toolbar.text_font.serif", "Serif (ChartSerif)", "ui.text.setFont", false, json!({ "font_family": "ChartSerif" }), None),
                b.cmd_opt("toolbar.text_font.mono", "Mono (ChartMono)", "ui.text.setFont", false, json!({ "font_family": "ChartMono" }), None),
            ]);
        let size_btn = b
            .ui_act_params("toolbar.text_size", IconId::TextAa, "Size", "", json!({}), text_selected, false, Some(need_text_reason))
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
            .ui_act_params("toolbar.text_color", IconId::TextColor, "Color", "", json!({}), text_selected, false, Some(need_text_reason))
            .with_dropdown(vec![
                b.cmd_opt("toolbar.text_color.black", "Black (#000000)", "ui.text.setColor", false, json!({ "color": "#000000" }), None),
                b.cmd_opt("toolbar.text_color.blue", "Blue (#0072B2)", "ui.text.setColor", false, json!({ "color": "#0072B2" }), None),
                b.cmd_opt("toolbar.text_color.vermilion", "Vermilion (#D55E00)", "ui.text.setColor", false, json!({ "color": "#D55E00" }), None),
            ]);
        let align_btn = b
            .ui_act_params("toolbar.text_align", IconId::TextAlignLeft, "Align", "", json!({}), align_enabled, false, Some(align_reason))
            .with_dropdown(vec![
                b.cmd_opt("toolbar.text_align.left", "Align Left", "ui.text.setAlign", false, json!({ "align": "left" }), None),
                b.cmd_opt("toolbar.text_align.center", "Align Center", "ui.text.setAlign", false, json!({ "align": "center" }), None),
                b.cmd_opt("toolbar.text_align.right", "Align Right", "ui.text.setAlign", false, json!({ "align": "right" }), None),
            ]);
        let text_options = b
            .ui_act_params(
                "toolbar.text_options",
                IconId::TextAa,
                tr(locale, "toolbar.overflow"),
                "",
                json!({}),
                text_selected,
                false,
                Some(need_text_reason),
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
    };

    let mut groups = match context {
        Tier2SheetContext::EmptyWorkspace => vec![file_group(), undo_group(), pane_group(), help_group()],
        Tier2SheetContext::DataStructured => {
            let convert_btn = b.ui_act("toolbar.convert_archetype", IconId::Swap, "Convert", "ui.table.convertArchetype.open", true, false);
            let insert_btn =
                b.ui_act("toolbar.insert_col_or_rows", IconId::ColumnsPlusRight, "Insert", "ui.table.insertColumnOrRows.open", true, false);
            let clear_btn = b.ui_act("toolbar.table_clear", IconId::MinusCircle, "Clear Cells", "ui.table.clear", !active_id_str.is_empty(), false);
            let simulate_btn = b.ui_act("toolbar.table_simulate", IconId::Dice, "Simulate", "ui.table.simulateDistributions", true, false);
            let decimal_btn = b.ui_act("toolbar.decimal_format", IconId::DecimalZero, "Decimal", "ui.table.decimalFormat.open", true, false);
            let exclude_btn = b.ui_act("toolbar.exclude", IconId::ExcludeCell, "Exclude", "", true, false).with_dropdown(vec![
                b.cmd_opt("toolbar.exclude.cells", "Exclude Cells", "table.excludeCells", true, json!({ "sheet_id": active_id_str }), None),
                b.cmd_opt("toolbar.exclude.reason", "Exclude with Reason…", "ui.grid.excludeWithReason", false, json!({}), None),
                b.cmd_opt(
                    "toolbar.exclude.audit",
                    "Exclusion Audit Report",
                    "table.exclusionAuditReport",
                    true,
                    json!({ "sheet_id": active_id_str }),
                    None,
                ),
            ]);
            let format_points_btn = b.ui_act("toolbar.format_points", IconId::ScatterDots, "Points", "ui.formatPoints.open", true, false);
            let change_group = CaptionedGroupDef::grid(
                CaptionedGroupId::Change,
                "toolbar.group.change",
                tr(locale, "menu.change").to_owned(),
                IconId::Swap,
                [vec![insert_btn, clear_btn, sort_dropdown_btn(), simulate_btn], vec![convert_btn, decimal_btn, exclude_btn, format_points_btn]],
            );
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                analysis_group(true),
                change_group,
                import_export_group(),
                pane_group(),
                help_group(),
            ]
        }
        Tier2SheetContext::DataMultipleVariables => {
            let insert_btn =
                b.ui_act("toolbar.insert_col_or_rows", IconId::ColumnsPlusRight, "Insert", "ui.table.insertColumnOrRows.open", true, false);
            let decimal_btn = b.ui_act("toolbar.decimal_format", IconId::DecimalZero, "Decimal", "ui.table.decimalFormat.open", true, false);
            let format_points_btn = b.ui_act("toolbar.format_points", IconId::ScatterDots, "Points", "ui.formatPoints.open", true, false);
            let clear_btn = b.ui_act("toolbar.table_clear", IconId::MinusCircle, "Clear Cells", "ui.table.clear", !active_id_str.is_empty(), false);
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
                !active_id_str.is_empty(),
                json!({ "sheet_id": active_id_str }),
                false,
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
                [vec![fx_btn, sort_dropdown_btn(), recode_btn], vec![extract_btn, sample_btn, simulate_btn]],
            );
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                analysis_group(true),
                change_group,
                data_group,
                import_export_group(),
                pane_group(),
                help_group(),
            ]
        }
        Tier2SheetContext::InfoSheet => {
            let info_opt = doc.active_sheet_id.as_ref().and_then(|id| doc.info_sheet(id));
            let info_id = info_opt.map(|s| s.id.as_str()).unwrap_or_default();
            let const_name = info_opt.map(next_unused_constant_name).unwrap_or_else(|| String::from("Constant 1"));
            let add_const = b.eng_act(
                "toolbar.info_add_constant",
                IconId::PlusCircle,
                "+ Constant",
                "info.setConstant",
                info_opt.is_some(),
                json!({ "sheet_id": info_id, "name": const_name, "value": Value::Null }),
                true,
            );
            let remove_const = b.ui_act("toolbar.info_remove_constant", IconId::MinusCircle, "- Constant", "ui.info.removeConstant", true, false);
            let change_group = CaptionedGroupDef::grid(
                CaptionedGroupId::Change,
                "toolbar.group.change",
                tr(locale, "menu.change").to_owned(),
                IconId::PlusCircle,
                [vec![add_const], vec![remove_const]],
            );
            vec![file_group(), sheet_group(), undo_group(), clipboard_group(), change_group, pane_group(), help_group()]
        }
        Tier2SheetContext::ResultSheet => {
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
                on_result_sheet,
                json!({ "result_sheet_id": rs_id.as_ref().map_or("", SheetId::as_str) }),
                false,
            );
            let is_clustering = rs_id
                .as_ref()
                .and_then(|id| doc.result_sheet(id))
                .is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::Clustering { .. })));
            let cluster_reason = (!(modal_enabled && is_clustering)).then_some(if modal_enabled {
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
                    modal_enabled && is_clustering,
                )
                .disabled_reason(cluster_reason),
            ));
            let change_group = CaptionedGroupDef::grid(
                CaptionedGroupId::Change,
                "toolbar.group.change",
                tr(locale, "menu.change").to_owned(),
                IconId::Table,
                [vec![tab_btn, decimal_btn], vec![sort_dropdown_btn(), append_cluster]],
            );
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                analysis_group(false),
                interpret_group,
                change_group,
                import_export_group(),
                pane_group(),
                help_group(),
            ]
        }
        Tier2SheetContext::GraphSheet => {
            let mut graph_type_btn =
                b.ui_act("toolbar.graph_type", IconId::ChartLineUp, tr(locale, "toolbar.graph_type"), "ui.changeGraphType.open", true, false);
            graph_type_btn.opens_graph_type_gallery = true;

            let format_graph_btn =
                b.ui_act("toolbar.format", IconId::SlidersHorizontal, tr(locale, "toolbar.format"), "ui.inspector.open", true, false);
            let format_axes_btn = b.ui_act("toolbar.format_axes", IconId::Axes, "Format Axes", "ui.inspector.openAxes", true, false);
            let format_points_btn = b.ui_act("toolbar.format_points", IconId::ScatterDots, "Points", "ui.formatPoints.open", true, false);
            let apply_style_btn = b.ui_act("toolbar.apply_style_from", IconId::Palette, "Style", "ui.applyStyleFrom.open", true, false);
            let go_source_btn = b.ui_act("toolbar.go_to_source_data", IconId::Table, "Source Data", "ui.graph.goToSourceData", true, false);
            let mut palette_btn = BandItemSpec::flat(make_ui_action(
                app,
                Tier2ActionInput::new("toolbar.graph_palette", IconId::Palette, tr(locale, "inspector.graph.palette"), "", modal_enabled),
            ));
            palette_btn.action.rank = ActionRank::Secondary;
            palette_btn.action.tooltip = tr(locale, "studio.tip.palette_choose").to_owned();
            palette_btn.opens_palette_gallery = true;
            let graph_options = b.ui_act("toolbar.graph_options", IconId::Ruler, tr(locale, "toolbar.overflow"), "", true, false).with_dropdown(
                size_dropdown_btn()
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
                .ui_act("toolbar.draw_shape", IconId::Shapes, tr(locale, "toolbar.group.draw"), "", !active_id_str.is_empty(), false)
                .with_dropdown(vec![
                    b.cmd_opt(
                        "toolbar.draw_shape.line",
                        "Line",
                        "graph.addAnnotation",
                        true,
                        json!({ "sheet_id": active_id_str, "kind": "line" }),
                        None,
                    ),
                    b.cmd_opt(
                        "toolbar.draw_shape.arrow",
                        "Arrow",
                        "graph.addAnnotation",
                        true,
                        json!({ "sheet_id": active_id_str, "kind": "arrow" }),
                        None,
                    ),
                    b.cmd_opt(
                        "toolbar.draw_shape.rect",
                        "Rectangle",
                        "graph.addAnnotation",
                        true,
                        json!({ "sheet_id": active_id_str, "kind": "rect", "shape": "rectangle" }),
                        None,
                    ),
                    b.cmd_opt(
                        "toolbar.draw_shape.ellipse",
                        "Ellipse",
                        "graph.addAnnotation",
                        true,
                        json!({ "sheet_id": active_id_str, "kind": "ellipse", "shape": "ellipse" }),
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
                !active_id_str.is_empty(),
                json!({ "sheet_id": active_id_str, "kind": "text", "text": "Annotation", "x_pt": 72.0, "y_pt": 72.0 }),
                false,
            );
            let equation_btn = b.ui_act("toolbar.write_equation", IconId::Sigma, "Equation", "ui.graph.insertModelEquation", true, false);
            let image_btn =
                b.eng_act("toolbar.write_image", IconId::Image, "Image", "graph.insertImage", !active_id_str.is_empty(), json!({}), false);
            let link_const_btn = b.ui_act("toolbar.link_constant", IconId::Link, "Link Const", "ui.graph.linkConstant.open", true, false);
            let write_group = CaptionedGroupDef::grid(
                CaptionedGroupId::Write,
                "toolbar.group.write",
                tr(locale, "toolbar.group.write").to_owned(),
                IconId::Textbox,
                [vec![text_box_btn, image_btn], vec![equation_btn, link_const_btn]],
            );

            // `Arrange` on GraphSheet remains omitted until annotation alignment/order commands exist.
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                analysis_group(false),
                change_group,
                draw_group,
                write_group,
                text_group(),
                export_figure_group(),
                pane_group(),
                help_group(),
            ]
        }
        Tier2SheetContext::LayoutSheet => {
            let composer_btn = b.ui_act(
                "toolbar.layout_composer",
                IconId::LayoutMosaic,
                tr(locale, "cmd.ui.layout.composer.open"),
                "ui.layout.composer.open",
                true,
                false,
            );
            let eq_btn = b.ui_act("toolbar.layout_equalize", IconId::Scales, "Equalize", "ui.layout.equalizeScaling.open", true, false);
            let format_img_btn =
                b.ui_act("toolbar.layout_format_image", IconId::Crop, tr(locale, "cmd.ui.image.format.open"), "ui.image.format.open", true, false);
            let change_group = CaptionedGroupDef::grid(
                CaptionedGroupId::Change,
                "toolbar.group.change",
                tr(locale, "menu.change").to_owned(),
                IconId::LayoutMosaic,
                [vec![composer_btn, size_dropdown_btn()], vec![eq_btn, format_img_btn]],
            );

            let align_btn = b.eng_act(
                "toolbar.layout_align",
                IconId::AlignLeft,
                "Align",
                "layout.alignOrigins",
                !active_id_str.is_empty(),
                json!({ "sheet_id": active_id_str }),
                false,
            );
            let order_btn = b.ui_act("toolbar.layout_order", IconId::Stack, "Order", "", !active_id_str.is_empty(), false).with_dropdown(vec![
                b.cmd_opt("toolbar.layout_order.front", tr(locale, "cmd.ui.layout.bringToFront"), "ui.layout.bringToFront", false, json!({}), None),
                b.cmd_opt("toolbar.layout_order.forward", tr(locale, "cmd.ui.layout.bringForward"), "ui.layout.bringForward", false, json!({}), None),
                b.cmd_opt(
                    "toolbar.layout_order.backward",
                    tr(locale, "cmd.ui.layout.sendBackward"),
                    "ui.layout.sendBackward",
                    false,
                    json!({}),
                    None,
                ),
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
                !active_id_str.is_empty(),
                json!({ "sheet_id": active_id_str, "kind": "text", "markdown": "Annotation" }),
                false,
            );
            let image_btn =
                b.eng_act("toolbar.write_image", IconId::Image, "Image", "layout.insertImage", !active_id_str.is_empty(), json!({}), false);
            let link_const_btn = b.ui_act("toolbar.link_constant", IconId::Link, "Link Const", "ui.graph.linkConstant.open", true, false);
            let write_group = CaptionedGroupDef::grid(
                CaptionedGroupId::Write,
                "toolbar.group.write",
                tr(locale, "toolbar.group.write").to_owned(),
                IconId::Textbox,
                [vec![text_box_btn, image_btn], vec![link_const_btn]],
            );

            // `Draw` on LayoutSheet remains omitted until layout shape/annotation commands exist.
            vec![
                file_group(),
                sheet_group(),
                undo_group(),
                clipboard_group(),
                change_group,
                arrange_group,
                write_group,
                text_group(),
                export_figure_group(),
                pane_group(),
                help_group(),
            ]
        }
    };
    apply_landmark_inks(&mut groups);
    groups
}

/// Assign 3-tone landmark inks (`Cyan` create, `Purple` analysis, `Blue` export) across the
/// captioned toolbar band, leaving ~80% of glyphs `Neutral` (`docs/design-language.md` §2, §8).
pub(super) fn apply_landmark_inks(groups: &mut [CaptionedGroupDef]) {
    for group in groups {
        for item in group.anchor.iter_mut().chain(group.rows.iter_mut().flatten()).chain(group.icon_only_rows.iter_mut().flatten()) {
            for act in std::iter::once(&mut item.action).chain(item.split_trigger.as_mut()) {
                act.ink = landmark_ink_for_widget(&act.widget_id);
            }
        }
    }
}
