#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

//! Settled `FrameInspectMeta` and AccessKit parity tests for the 5 `FormCtx`-migrated modal
//! screens (`import_wizard.rs`, `plate_editor.rs`, `manage_vars_modal.rs`, `transform_modals.rs`,
//! `import_preview.rs`) (`R16.23`).

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, MultipleVariablesTable, OneWayAnovaSpec, ProjectDocument, SheetId,
    TableArchetype, TwoGroupSpec,
};
use curvebook_engine::ExternalPathPolicy;
use curvebook_ui_egui::dialogs_canvas::{ActiveDialog, EditAnalysisParametersState};
use curvebook_ui_egui::egui_shell::driver::EguiHumanPathDriver;
use curvebook_ui_egui::egui_shell::transform_modals::TransformModalKind;
use curvebook_ui_egui::egui_shell::{ActionRank, FrameInspectNodeMeta};
use curvebook_ui_egui::grid_view::ImportReshapeMode;

use crate::common::{ShellTestState, TestRes, fill_col_values, make_doc_driver};

fn make_parity_doc() -> ProjectDocument {
    let mut doc = ProjectDocument::new("R16.23 FormCtx Parity").expect("project");
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).expect("col");
    fill_col_values(&mut col.data_sets[0], "Control", &[10.0, 11.0, 12.0, 13.0]);
    fill_col_values(&mut col.data_sets[1], "Treated", &[15.0, 16.0, 17.0, 18.0]);
    doc.add_data_sheet(DataSheet::new("ds-col", "Column Assay", TableArchetype::Column(col)).unwrap()).unwrap();

    let mv = MultipleVariablesTable::new(3, 4).expect("mv");
    doc.add_data_sheet(DataSheet::new("ds-mv", "MV Table", TableArchetype::MultipleVariables(mv)).unwrap()).unwrap();
    doc
}

fn assert_entry_contract<'a>(
    driver: &'a EguiHumanPathDriver<'_, ShellTestState>,
    widget_id: &str,
    expected_role: &str,
    expected_enabled: bool,
    expected_rank: Option<ActionRank>,
) -> &'a FrameInspectNodeMeta {
    let entry = driver.frame_meta().find_by_widget_id(widget_id).unwrap_or_else(|| panic!("missing settled FrameInspectMeta entry `{widget_id}`"));
    assert_eq!(entry.role, expected_role, "role mismatch for `{widget_id}`");
    assert_eq!(entry.enabled, expected_enabled, "enabled mismatch for `{widget_id}`");
    if expected_enabled {
        assert!(entry.disabled_reason.is_none(), "enabled `{widget_id}` must not have disabled_reason");
    } else {
        assert!(entry.disabled_reason.is_some(), "disabled `{widget_id}` must expose disabled_reason");
    }
    assert_eq!(entry.action_rank, expected_rank, "action_rank mismatch for `{widget_id}`");
    assert!(
        entry.clipped_rect.is_positive() && entry.clipped_rect.width() >= 0.5 && entry.clipped_rect.height() >= 0.5,
        "`{widget_id}` must have positive clipped_rect, got {:?}",
        entry.clipped_rect
    );
    if let Some(tree) = driver.accesskit_tree() {
        assert!(tree.nodes.iter().any(|(id, _)| *id == entry.accesskit_id), "AccessKit tree missing node {:?} for `{widget_id}`", entry.accesskit_id);
    }
    entry
}

#[test]
fn r16_23_pilot_import_wizard_settled_meta_and_accesskit_parity() -> TestRes {
    let mut driver = make_doc_driver(make_parity_doc(), 1280.0, 800.0);
    {
        let app = &mut driver.state_mut().app;
        app.grid.import.open = true;
        app.grid.import.raw_text = String::from("GroupA\tGroupB\n1.0\t2.0\n3.0\t4.0\n");
    }
    driver.run_settled();

    assert!(driver.accesskit_tree().is_some(), "egui driver must expose AccessKit tree snapshot");
    // Step tabs (nested horizontal_wrapped via FormCtx)
    assert_entry_contract(&driver, "import_paste.tab.source", "tab", true, None);
    assert_entry_contract(&driver, "import_paste.tab.view", "tab", true, None);
    assert_entry_contract(&driver, "import_paste.tab.filter", "tab", true, None);
    assert_entry_contract(&driver, "import_paste.tab.placement", "tab", true, None);
    assert_entry_contract(&driver, "import_paste.tab.notes", "tab", true, None);

    // Source step controls (nested scroll area + horizontal rows)
    assert_entry_contract(&driver, "import_paste.source.clipboard", "radio", true, None);
    assert_entry_contract(&driver, "import_paste.opt.live_link", "checkbox", false, None);
    assert_entry_contract(&driver, "import_paste.input.csv", "textbox", true, None);

    // Footer buttons (nested right-to-left layout + action ranks)
    assert_entry_contract(&driver, "modal.cancel", "button", true, Some(ActionRank::Secondary));
    assert_entry_contract(&driver, "modal.ok", "button", true, Some(ActionRank::Primary));
    assert_entry_contract(&driver, "modal.next", "button", true, None);
    assert_entry_contract(&driver, "modal.back", "button", false, None);
    Ok(())
}

#[test]
fn r16_23_plate_editor_settled_meta_and_accesskit_parity() -> TestRes {
    let mut driver = make_doc_driver(make_parity_doc(), 1280.0, 800.0);
    {
        let st = driver.state_mut();
        st.app.canvas_dialogs.active_dialog = ActiveDialog::ImportReshape;
        st.app.grid.import_reshape.mode = ImportReshapeMode::Plate96;
    }
    driver.run_settled();

    assert!(driver.accesskit_tree().is_some());
    assert_entry_contract(&driver, "import_paste.source.plate96", "radio", true, None);
    assert_entry_contract(&driver, "import_plate.subtab.values", "tab", true, None);
    assert_entry_contract(&driver, "import_plate.subtab.layout", "tab", true, None);
    assert_entry_contract(&driver, "import_plate.subtab.grids_io", "tab", true, None);
    assert_entry_contract(&driver, "import_paste.input.plate_values", "textbox", true, None);
    assert_entry_contract(&driver, "modal.cancel", "button", true, Some(ActionRank::Secondary));
    Ok(())
}

#[test]
fn r16_23_manage_vars_modal_settled_meta_and_accesskit_parity() -> TestRes {
    let mut driver = make_doc_driver(make_parity_doc(), 1280.0, 800.0);
    {
        let app = &mut driver.state_mut().app;
        let _ = app.execute_command("sheet.select", serde_json::json!({ "sheet_id": "ds-mv" }));
        let mv_ds = app.document().data_sheet(&curvebook_doc::SheetId::new("ds-mv")).unwrap().clone();
        app.grid.variables_dialog.open_for_column(&mv_ds, 0);
    }
    driver.run_settled();

    assert!(driver.accesskit_tree().is_some());
    assert_entry_contract(&driver, "mv_formula.vars.close", "button", true, None);
    assert_entry_contract(&driver, "mv_formula.vars.search", "searchbox", true, None);
    assert_entry_contract(&driver, "mv_formula.vars.title_input", "textbox", true, None);
    assert_entry_contract(&driver, "mv_formula.vars.unit_input", "textbox", true, None);
    assert_entry_contract(&driver, "modal.cancel", "button", true, Some(ActionRank::Secondary));
    assert_entry_contract(&driver, "modal.ok", "button", true, Some(ActionRank::Primary));
    Ok(())
}

#[test]
fn r16_23_transform_modals_settled_meta_and_accesskit_parity() -> TestRes {
    let mut driver = make_doc_driver(make_parity_doc(), 1280.0, 800.0);
    {
        let st = driver.state_mut();
        st.views.transform_modals.open_kind = Some(TransformModalKind::TransformValues);
    }
    driver.run_settled();

    assert!(driver.accesskit_tree().is_some());
    assert_entry_contract(&driver, "edit.transform.mode.pharmacology", "tab", true, None);
    assert_entry_contract(&driver, "modal.cancel", "button", true, Some(ActionRank::Secondary));
    assert_entry_contract(&driver, "modal.ok", "button", true, Some(ActionRank::Primary));
    Ok(())
}

#[test]
fn r16_23_import_preview_settled_meta_and_accesskit_parity() -> TestRes {
    let mut driver = make_doc_driver(make_parity_doc(), 1280.0, 800.0);
    {
        let app = &mut driver.state_mut().app;
        app.grid.import.open_empty(&ExternalPathPolicy::RejectExternal, true);
        app.grid.import.file_name = String::from("sample.csv");
        app.grid.import.raw_text = String::from("Control,Treated\n1.0,2.0\n3.0,4.0\n");
        app.canvas_dialogs.active_dialog = ActiveDialog::ImportDataPreview;
    }
    driver.run_settled();

    assert!(driver.accesskit_tree().is_some());
    assert_entry_contract(&driver, "import_preview.dest.add", "radio", true, None);
    assert_entry_contract(&driver, "import_preview.dest.new", "radio", true, None);
    assert_entry_contract(&driver, "import_preview.kind.auto", "radio", true, None);
    assert_entry_contract(&driver, "modal.cancel", "button", true, Some(ActionRank::Secondary));
    assert_entry_contract(&driver, "modal.ok", "button", true, Some(ActionRank::Primary));
    Ok(())
}

#[test]
fn two_group_modal_settled_meta_and_accesskit_parity() -> TestRes {
    let mut driver = make_doc_driver(make_parity_doc(), 1280.0, 800.0);
    let res_id = SheetId::new("res-tg-parity");
    let spec =
        AnalysisSpec::new(res_id.clone(), SheetId::new("ds-col"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).expect("two-group spec");
    {
        let app = &mut driver.state_mut().app;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id.clone() };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState {
            draft: Some(spec),
            active_tab: String::from("experimental_design"),
            assume_gaussian: true,
            paired_or_matched: false,
            pending_create: true,
            ..Default::default()
        };
    }
    driver.run_settled();

    assert!(driver.accesskit_tree().is_some());
    assert_entry_contract(&driver, "edit.assume_gaussian", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.paired_or_matched", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.tg.unpaired_t", "radio", true, None);
    assert_entry_contract(&driver, "edit.tg.welch_t", "radio", true, None);
    assert_entry_contract(&driver, "edit.tg.one_sample_t", "radio", true, None);
    assert_entry_contract(&driver, "edit.tg.alt.two_sided", "radio", true, None);
    assert_entry_contract(&driver, "edit.tg.alt.greater", "radio", true, None);
    assert_entry_contract(&driver, "edit.tg.alt.less", "radio", true, None);
    assert_entry_contract(&driver, "edit.compute_effect_sizes", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.two_group.welch", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.two_group.graph_differences", "checkbox", false, None);
    assert_entry_contract(&driver, "edit.dataset.all", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.dataset.0", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.dataset.1", "checkbox", true, None);
    assert_entry_contract(&driver, "modal.cancel", "button", true, Some(ActionRank::Secondary));
    assert_entry_contract(&driver, "modal.ok", "button", true, Some(ActionRank::Primary));

    // Selecting One-sample t reveals the explicit hypothetical textbox + FormCtx::stepper_row.
    driver.click_widget_id("edit.tg.one_sample_t")?;
    driver.run_settled();
    assert_entry_contract(&driver, "edit.two_group.hypothetical", "textbox", true, None);
    assert_entry_contract(&driver, "edit.two_group.hypothetical.step.dec", "button", true, None);
    assert_entry_contract(&driver, "edit.two_group.hypothetical.step.val", "textbox", true, None);
    assert_entry_contract(&driver, "edit.two_group.hypothetical.step.inc", "button", true, None);

    // Switching to a Multiple Variables source sheet exposes MV Grp/Y segmented_row controls.
    let mv_spec = AnalysisSpec::new(res_id.clone(), SheetId::new("ds-mv"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()))
        .expect("mv two-group spec");
    driver.state_mut().app.canvas_dialogs.edit_params.draft = Some(mv_spec);
    driver.run_settled();
    assert_entry_contract(&driver, "edit.two_group.group.0", "button", true, None);
    assert_entry_contract(&driver, "edit.two_group.resp.0", "button", true, None);
    Ok(())
}

#[test]
fn one_way_anova_modal_settled_meta_and_accesskit_parity() -> TestRes {
    let mut doc = make_parity_doc();
    let mut col3 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).expect("col3");
    fill_col_values(&mut col3.data_sets[0], "Ctrl", &[10.0, 11.0, 12.0, 13.0]);
    fill_col_values(&mut col3.data_sets[1], "Low", &[14.0, 15.0, 16.0, 17.0]);
    fill_col_values(&mut col3.data_sets[2], "High", &[20.0, 21.0, 22.0, 23.0]);
    doc.add_data_sheet(DataSheet::new("ds-anova", "ANOVA Assay", TableArchetype::Column(col3)).unwrap()).unwrap();

    let mut driver = make_doc_driver(doc, 1280.0, 800.0);
    let res_id = SheetId::new("res-anova-parity");
    let spec = AnalysisSpec::new(res_id.clone(), SheetId::new("ds-anova"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))
        .expect("one-way anova spec");
    {
        let app = &mut driver.state_mut().app;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState {
            draft: Some(spec),
            active_tab: String::from("experimental_design"),
            assume_gaussian: true,
            paired_or_matched: false,
            pending_create: true,
            ..Default::default()
        };
    }
    driver.run_settled();

    assert!(driver.accesskit_tree().is_some());
    // Header, banner, tabs, and footer
    assert_entry_contract(&driver, "modal.close", "button", true, Some(ActionRank::Secondary));
    assert_entry_contract(&driver, "edit.resolved_test_banner", "status", true, None);
    assert_entry_contract(&driver, "edit.tab.experimental_design", "tab", true, None);
    assert_entry_contract(&driver, "edit.tab.repeated_measures", "tab", false, None);
    assert_entry_contract(&driver, "edit.tab.multiple_comparisons", "tab", true, None);
    assert_entry_contract(&driver, "edit.tab.options", "tab", true, None);
    assert_entry_contract(&driver, "edit.tab.diagnostics", "tab", true, None);
    assert_entry_contract(&driver, "modal.cancel", "button", true, Some(ActionRank::Secondary));
    assert_entry_contract(&driver, "modal.ok", "button", true, Some(ActionRank::Primary));

    // Experimental Design tab controls
    assert_entry_contract(&driver, "edit.assume_gaussian", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.paired_or_matched", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.anova.lognormal", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.anova.ordinary", "button", true, None);
    assert_entry_contract(&driver, "edit.anova.welch", "button", true, None);
    assert_entry_contract(&driver, "edit.anova.kruskal", "button", true, None);
    assert_entry_contract(&driver, "edit.multiplicity_method", "combobox", true, None);
    assert_entry_contract(&driver, "edit.post_hoc.tukey", "radio", true, None);
    assert_entry_contract(&driver, "edit.post_hoc.dunn", "radio", false, None);
    assert_entry_contract(&driver, "edit.alpha.dec", "button", true, None);
    assert_entry_contract(&driver, "edit.alpha.val", "textbox", true, None);
    assert_entry_contract(&driver, "edit.alpha.inc", "button", true, None);
    assert_entry_contract(&driver, "edit.design.schematic", "button", true, None);
    assert_entry_contract(&driver, "edit.dataset.all", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.dataset.0", "checkbox", true, None);

    // Enable paired/matched to unlock Repeated Measures tab and verify controls
    driver.click_widget_id("edit.paired_or_matched")?;
    driver.run_settled();
    assert_entry_contract(&driver, "edit.tab.repeated_measures", "tab", true, None);
    driver.click_widget_id("edit.tab.repeated_measures")?;
    driver.run_settled();
    assert_entry_contract(&driver, "edit.sphericity.geisser_greenhouse", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.rm.assume_sphericity", "radio", true, None);
    assert_entry_contract(&driver, "edit.rm.mixed_effects_reml", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.rm.df_kenward_roger", "button", true, None);
    assert_entry_contract(&driver, "edit.reml.cov.cs", "button", true, None);
    assert_entry_contract(&driver, "edit.rm.block_info", "label", true, None);

    // Multiple Comparisons tab
    driver.click_widget_id("edit.tab.multiple_comparisons")?;
    driver.run_settled();
    assert_entry_contract(&driver, "edit.post_hoc.tukey", "radio", true, None);
    assert_entry_contract(&driver, "edit.post_hoc.dunnett", "radio", true, None);
    assert_entry_contract(&driver, "edit.post_hoc.more_toggle", "button", true, None);
    driver.click_widget_id("edit.post_hoc.more_toggle")?;
    driver.run_settled();
    assert_entry_contract(&driver, "edit.post_hoc.bonferroni", "radio", true, None);
    let scroll_to = |driver: &mut EguiHumanPathDriver<'_, ShellTestState>, wid: &str| -> TestRes {
        if let Some(dlg_rect) = driver.state().dialog_rect_pt {
            for _ in 0..8 {
                if driver.frame_meta().find_by_widget_id(wid).is_some() {
                    break;
                }
                driver.wheel_at(dlg_rect.center(), egui::vec2(0.0, -180.0))?;
            }
        }
        Ok(())
    };
    scroll_to(&mut driver, "edit.mult_threshold.val")?;
    assert_entry_contract(&driver, "edit.mult_threshold.val", "textbox", true, None);
    scroll_to(&mut driver, "edit.compare_against_control")?;
    assert_entry_contract(&driver, "edit.compare_against_control", "checkbox", true, None);
    scroll_to(&mut driver, "edit.compare_selected_pairs")?;
    assert_entry_contract(&driver, "edit.compare_selected_pairs", "checkbox", true, None);
    scroll_to(&mut driver, "edit.mult_report_ci")?;
    assert_entry_contract(&driver, "edit.mult_report_ci", "checkbox", true, None);
    scroll_to(&mut driver, "edit.mc.cld_status")?;
    assert_entry_contract(&driver, "edit.mc.cld_status", "label", true, None);

    // Options tab
    driver.click_widget_id("edit.tab.options")?;
    driver.run_settled();
    assert_entry_contract(&driver, "edit.conf.95", "radio", true, None);
    assert_entry_contract(&driver, "edit.compute_effect_sizes", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.pval.apa", "button", true, None);
    assert_entry_contract(&driver, "edit.pvalue.digits.val", "textbox", false, None);

    // Diagnostics / Residuals tab
    driver.click_widget_id("edit.tab.diagnostics")?;
    driver.run_settled();
    assert_entry_contract(&driver, "edit.diag.qq_plot", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.diag.residuals_table", "checkbox", true, None);
    assert_entry_contract(&driver, "edit.diag.schematic", "image", true, None);
    assert_entry_contract(&driver, "edit.diag.tabs_preview", "label", true, None);
    Ok(())
}

#[test]
fn two_group_tost_toggle_has_no_prefill_disables_ok_and_exposes_reason_field() -> TestRes {
    let mut driver = make_doc_driver(make_parity_doc(), 1280.0, 800.0);
    let res_id = SheetId::new("res-tg-tost-noprefill");
    let spec =
        AnalysisSpec::new(res_id.clone(), SheetId::new("ds-col"), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).expect("two-group spec");
    {
        let app = &mut driver.state_mut().app;
        app.canvas_dialogs.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: res_id.clone() };
        app.canvas_dialogs.edit_params = EditAnalysisParametersState {
            draft: Some(spec),
            active_tab: String::from("experimental_design"),
            assume_gaussian: true,
            paired_or_matched: false,
            pending_create: true,
            ..Default::default()
        };
    }
    driver.run_settled();

    // Enabling TOST equivalence must NOT prefill -0.5 / +0.5; bounds start empty, reason field appears, and OK is disabled.
    driver.click_widget_id("edit.tg.advanced_options_toggle")?;
    driver.click_widget_id("edit.tg.tost_enable")?;
    driver.run_settled();

    let lo_entry = driver.frame_meta().find_by_widget_id("edit.tg.tost_lower").expect("tost lower textbox");
    let hi_entry = driver.frame_meta().find_by_widget_id("edit.tg.tost_upper").expect("tost upper textbox");
    assert_eq!(lo_entry.value, Some(serde_json::json!("")), "TOST lower bound must start empty (no -0.5 prefill)");
    assert_eq!(hi_entry.value, Some(serde_json::json!("")), "TOST upper bound must start empty (no +0.5 prefill)");
    assert_entry_contract(&driver, "edit.tg.tost_reason", "textbox", true, None);
    assert_entry_contract(&driver, "modal.ok", "button", false, Some(ActionRank::Primary));
    Ok(())
}
