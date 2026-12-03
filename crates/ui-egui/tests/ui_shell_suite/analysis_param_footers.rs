#![forbid(unsafe_code)]

//! Unified analysis parameter dialog footer contract (`R10.45`):
//! verifies all four analysis parameter dialogs (`fit_modal`, `stat_anova_modal`,
//! `stat_params`, and `transform_modals`) share one canonical button order,
//! two-mode label contract (**Run Analysis** on create; **Apply** + **OK** on edit),
//! compact/wide layout parity, and zero overlap violations.

use curvebook_doc::{AnalysisKind, AnalysisSpec, ColumnDesignHint, NonlinearFitSpec, OneWayAnovaSpec, SheetId, TransformAnalysisSpec, TwoGroupSpec};
use curvebook_engine::Session;
use curvebook_ui_egui::UiApp;
use curvebook_ui_egui::egui_shell::transform_modals::TransformModalKind;
use curvebook_ui_egui::interaction::ViewportMetrics;
use serde_json::json;

use crate::common::{assert_clean_parity, make_shell_driver, seed_column_doc, seed_xy_doc};

type DynRes = Result<(), Box<dyn std::error::Error>>;

const RETIRED_LABELS: &[&str] = &["Fit Curve", "Update Fit", "Update Analysis"];

struct FooterExpectation {
    dialog_name: &'static str,
    is_create_mode: bool,
    has_save_default: bool,
    has_method_ref: bool,
}

fn verify_footer_contract(app: UiApp, exp: FooterExpectation) -> DynRes {
    for (vp_name, metrics, check_single_row_order) in
        [("wide", ViewportMetrics::new(1280.0, 760.0, 1.0), true), ("compact", ViewportMetrics::new(560.0, 520.0, 1.0), false)]
    {
        let label = format!("{} ({}, {vp_name})", exp.dialog_name, if exp.is_create_mode { "create" } else { "edit" });
        let driver = make_shell_driver(app.clone(), metrics);
        assert_clean_parity(&driver, &label)?;

        let meta = driver.frame_meta();
        for retired in RETIRED_LABELS {
            assert!(
                !meta.entries.iter().any(|e| e.role == "button" && e.label == *retired),
                "{label}: retired footer button label `{retired}` must not appear"
            );
        }

        let cancel = meta.find_by_widget_id("modal.cancel").ok_or_else(|| format!("{label}: missing modal.cancel"))?;
        assert_eq!(cancel.label, "Cancel", "{label}: modal.cancel label");

        let save_default = meta.find_by_widget_id("dialog.button.save_default");
        if exp.has_save_default {
            let btn = save_default.ok_or_else(|| format!("{label}: missing dialog.button.save_default"))?;
            assert_eq!(btn.label, "Save as Default", "{label}: save_default label");
        } else {
            assert!(save_default.is_none(), "{label}: unexpected dialog.button.save_default");
        }

        let method_ref = meta.find_by_widget_id("dialog.button.method_ref");
        if exp.has_method_ref {
            let btn = method_ref.ok_or_else(|| format!("{label}: missing dialog.button.method_ref"))?;
            assert_eq!(btn.label, "Method Reference", "{label}: method_ref label");
        } else {
            assert!(method_ref.is_none(), "{label}: unexpected dialog.button.method_ref");
        }

        let apply = meta.find_by_widget_id("modal.apply");
        let ok = meta.find_by_widget_id("modal.ok").ok_or_else(|| format!("{label}: missing modal.ok"))?;
        if exp.is_create_mode {
            assert!(apply.is_none(), "{label}: modal.apply must be hidden in create mode");
            assert_eq!(ok.label, "Run Analysis", "{label}: create-mode modal.ok label");
        } else {
            let apply_btn = apply.ok_or_else(|| format!("{label}: missing modal.apply in edit mode"))?;
            assert_eq!(apply_btn.label, "Apply", "{label}: edit-mode modal.apply label");
            assert_eq!(ok.label, "OK", "{label}: edit-mode modal.ok label");
        }

        if check_single_row_order {
            let mut ordered: Vec<(&str, egui::Rect)> = vec![("modal.cancel", cancel.clipped_rect)];
            if let Some(btn) = save_default {
                ordered.push(("dialog.button.save_default", btn.clipped_rect));
            }
            if let Some(btn) = method_ref {
                ordered.push(("dialog.button.method_ref", btn.clipped_rect));
            }
            if let Some(btn) = apply {
                ordered.push(("modal.apply", btn.clipped_rect));
            }
            ordered.push(("modal.ok", ok.clipped_rect));

            for pair in ordered.windows(2) {
                let (lhs_id, lhs_rect) = pair[0];
                let (rhs_id, rhs_rect) = pair[1];
                assert!(
                    lhs_rect.right() <= rhs_rect.left() + 0.5,
                    "{label}: expected `{lhs_id}` (right={:.1}) left of `{rhs_id}` (left={:.1})",
                    lhs_rect.right(),
                    rhs_rect.left()
                );
                assert!(
                    (lhs_rect.center().y - rhs_rect.center().y).abs() <= 4.0,
                    "{label}: expected `{lhs_id}` and `{rhs_id}` on the same wide footer row"
                );
            }
        }
    }
    Ok(())
}

fn seed_xy_app() -> Result<(UiApp, SheetId), Box<dyn std::error::Error>> {
    let (doc, sid) = seed_xy_doc(
        "Footer XY",
        "xy-footer",
        "Dose Response",
        "Log[M]",
        &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0],
        &[("Response", &[5.0, 12.0, 48.0, 86.0, 96.0, 99.0])],
    )?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    Ok((app, sid))
}

fn seed_column_app() -> Result<(UiApp, SheetId), Box<dyn std::error::Error>> {
    let (doc, sid) = seed_column_doc(
        "Footer Column",
        "col-footer",
        "Groups",
        ColumnDesignHint::UnpairedReplicates,
        &[("Control", &[10.1, 10.4, 9.9, 10.2]), ("Treated", &[15.2, 15.8, 14.9, 15.5]), ("High", &[20.1, 20.5, 19.8, 20.3])],
    )?;
    let mut app = UiApp::from_session(Session::from_document(doc));
    app.sync_views();
    Ok((app, sid))
}

#[test]
fn unified_analysis_param_footers_enforce_labels_order_and_compact_wide_parity() -> DynRes {
    // 1. fit_modal (Nonlinear Regression): create + edit
    let (mut fit_create, xy_id) = seed_xy_app()?;
    let fit_spec = AnalysisSpec::new(
        SheetId::try_new("pending-fit-footer")?,
        xy_id.clone(),
        AnalysisKind::NonlinearRegression(NonlinearFitSpec::new("log_agonist_vs_response_variable_slope")),
    )?;
    let doc = fit_create.document().clone();
    let _ = fit_create.canvas_dialogs.open_edit_parameters_for_create(&doc, fit_spec, None);
    fit_create.sync_views();
    verify_footer_contract(
        fit_create,
        FooterExpectation { dialog_name: "fit_modal", is_create_mode: true, has_save_default: true, has_method_ref: false },
    )?;

    let (mut fit_edit, xy_id) = seed_xy_app()?;
    let _ = fit_edit.execute_command(
        "analysis.run",
        json!({ "sheet_id": "res-fit-footer", "source_sheet_id": xy_id.as_str(), "kind": "nonlinear_regression", "equation_id": "log_agonist_vs_response_variable_slope" }),
    )?;
    let rs_fit = SheetId::try_new("res-fit-footer")?;
    let doc = fit_edit.document().clone();
    assert!(fit_edit.canvas_dialogs.open_edit_parameters(&doc, &rs_fit));
    fit_edit.sync_views();
    verify_footer_contract(
        fit_edit,
        FooterExpectation { dialog_name: "fit_modal", is_create_mode: false, has_save_default: true, has_method_ref: false },
    )?;

    // 2. stat_anova_modal (One-Way ANOVA): create + edit
    let (mut anova_create, col_id) = seed_column_app()?;
    let anova_spec =
        AnalysisSpec::new(SheetId::try_new("pending-anova-footer")?, col_id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))?;
    let doc = anova_create.document().clone();
    let _ = anova_create.canvas_dialogs.open_edit_parameters_for_create(&doc, anova_spec, None);
    anova_create.sync_views();
    verify_footer_contract(
        anova_create,
        FooterExpectation { dialog_name: "stat_anova_modal", is_create_mode: true, has_save_default: true, has_method_ref: true },
    )?;

    let (mut anova_edit, col_id) = seed_column_app()?;
    let _ = anova_edit.execute_command(
        "analysis.run",
        json!({ "sheet_id": "res-anova-footer", "source_sheet_id": col_id.as_str(), "kind": "one_way_anova", "multiplicity": "tukey" }),
    )?;
    let rs_anova = SheetId::try_new("res-anova-footer")?;
    let doc = anova_edit.document().clone();
    assert!(anova_edit.canvas_dialogs.open_edit_parameters(&doc, &rs_anova));
    anova_edit.sync_views();
    verify_footer_contract(
        anova_edit,
        FooterExpectation { dialog_name: "stat_anova_modal", is_create_mode: false, has_save_default: true, has_method_ref: true },
    )?;

    // 3. stat_params (Two-Group t-test): create + edit
    let (mut tg_create, col_id) = seed_column_app()?;
    let tg_spec =
        AnalysisSpec::new(SheetId::try_new("pending-twogroup-footer")?, col_id.clone(), AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()))?;
    let doc = tg_create.document().clone();
    let _ = tg_create.canvas_dialogs.open_edit_parameters_for_create(&doc, tg_spec, None);
    tg_create.sync_views();
    verify_footer_contract(
        tg_create,
        FooterExpectation { dialog_name: "stat_params", is_create_mode: true, has_save_default: true, has_method_ref: true },
    )?;

    let (mut tg_edit, col_id) = seed_column_app()?;
    let _ = tg_edit
        .execute_command("analysis.run", json!({ "sheet_id": "res-twogroup-footer", "source_sheet_id": col_id.as_str(), "kind": "unpaired_t" }))?;
    let rs_tg = SheetId::try_new("res-twogroup-footer")?;
    let doc = tg_edit.document().clone();
    assert!(tg_edit.canvas_dialogs.open_edit_parameters(&doc, &rs_tg));
    tg_edit.sync_views();
    verify_footer_contract(
        tg_edit,
        FooterExpectation { dialog_name: "stat_params", is_create_mode: false, has_save_default: true, has_method_ref: true },
    )?;

    // 4. transform_modals: standalone create + EditAnalysisParameters create + edit
    let (mut tr_standalone, _) = seed_xy_app()?;
    tr_standalone.egui_views.transform_modals.open_kind = Some(TransformModalKind::TransformValues);
    tr_standalone.sync_views();
    verify_footer_contract(
        tr_standalone,
        FooterExpectation { dialog_name: "transform_modals_standalone", is_create_mode: true, has_save_default: false, has_method_ref: false },
    )?;

    let (mut tr_create, xy_id) = seed_xy_app()?;
    let tr_spec = AnalysisSpec::new(
        SheetId::try_new("pending-transform-footer")?,
        xy_id.clone(),
        AnalysisKind::Transform(TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false }),
    )?;
    let doc = tr_create.document().clone();
    let _ = tr_create.canvas_dialogs.open_edit_parameters_for_create(&doc, tr_spec, None);
    tr_create.sync_views();
    verify_footer_contract(
        tr_create,
        FooterExpectation { dialog_name: "transform_modals", is_create_mode: true, has_save_default: false, has_method_ref: false },
    )?;

    let (mut tr_edit, xy_id) = seed_xy_app()?;
    let _ = tr_edit
        .execute_command("analysis.run", json!({ "sheet_id": "res-transform-footer", "source_sheet_id": xy_id.as_str(), "kind": "transpose" }))?;
    let rs_tr = SheetId::try_new("res-transform-footer")?;
    let doc = tr_edit.document().clone();
    assert!(tr_edit.canvas_dialogs.open_edit_parameters(&doc, &rs_tr));
    tr_edit.sync_views();
    verify_footer_contract(
        tr_edit,
        FooterExpectation { dialog_name: "transform_modals", is_create_mode: false, has_save_default: false, has_method_ref: false },
    )?;

    Ok(())
}
