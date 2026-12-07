//! Built-in complete, editable example projects constructed through live engine commands.
//!
//! Each example builds a fresh, untitled, clean [`Session`] with realistic clean-room synthetic
//! data, an up-to-date statistical/curve-fitting `ResultSheet`, and a styled `GraphSheet` selected
//! as the active sheet on open so users can inspect the finished figure and edit source cells to
//! watch the analysis and plot recalculate live.

use curvebook_doc::{AnalysisKind, MultiplicitySpec, NonlinearFitSpec, SubcolumnMode, SurvivalAnalysisSpec, TableKind, XColumnMode};
use serde_json::{Value, json};

use crate::{EngineError, Session};

/// Identifier for a built-in complete example project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExampleProjectId {
    /// Two-compound 4PL dose-response inhibition assay with live curve fits and styled XY plot.
    DoseResponse4pl,
    /// Two-cohort Kaplan-Meier survival study with log-rank comparison and number-at-risk table.
    KaplanMeierSurvival,
}

impl ExampleProjectId {
    /// Stable kebab-case slug identifying this example project.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::DoseResponse4pl => "dose-response-4pl",
            Self::KaplanMeierSurvival => "kaplan-meier-survival",
        }
    }

    /// Resolve an [`ExampleProjectId`] from its kebab-case slug.
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim() {
            "dose-response-4pl" => Some(Self::DoseResponse4pl),
            "kaplan-meier-survival" => Some(Self::KaplanMeierSurvival),
            _ => None,
        }
    }
}

/// Metadata describing a built-in complete example project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExampleProjectSpec {
    pub id: ExampleProjectId,
    pub slug: &'static str,
    pub title: &'static str,
    pub summary: &'static str,
}

/// Ordered catalog of built-in complete example projects.
pub const EXAMPLE_PROJECTS: &[ExampleProjectSpec] = &[
    ExampleProjectSpec {
        id: ExampleProjectId::DoseResponse4pl,
        slug: "dose-response-4pl",
        title: "Dose-Response 4PL Inhibition",
        summary: "Two-compound inhibition assay in triplicate with live 4PL nonlinear regression and styled curve plot.",
    },
    ExampleProjectSpec {
        id: ExampleProjectId::KaplanMeierSurvival,
        slug: "kaplan-meier-survival",
        title: "Kaplan-Meier Survival",
        summary: "Two-cohort time-to-event study with Mantel-Cox log-rank test, Greenwood CI, and number-at-risk table.",
    },
];

/// Build a fresh, untitled, clean [`Session`] for the requested built-in example project.
///
/// The project is constructed through canonical [`Session::execute`] commands so the resulting
/// `DataSheet`, `ResultSheet`, `GraphSheet`, and `InfoSheet` exercise the exact same reactive
/// pipeline as user-authored documents.
///
/// # Errors
/// Returns [`EngineError`] if any underlying engine command fails.
pub fn build_example_session(id: ExampleProjectId) -> Result<Session, EngineError> {
    match id {
        ExampleProjectId::DoseResponse4pl => build_dose_response_4pl_example(),
        ExampleProjectId::KaplanMeierSurvival => build_kaplan_meier_survival_example(),
    }
}

fn build_dose_response_4pl_example() -> Result<Session, EngineError> {
    let mut session = Session::new();

    // 1. Create the XY data table (2 compounds x 3 technical replicates, 9 half-log concentrations).
    session.execute(
        "sheet.createData",
        json!({
            "sheet_id": "data-1",
            "title": "Inhibitor Dose-Response",
            "kind": TableKind::Xy,
            "cols": 2,
            "rows": 9,
            "x_mode": XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
            "x_title": "Log[Inhibitor] (M)",
            "subcolumn_mode": SubcolumnMode::RawReplicates(3),
            "auto_graph": false,
            "auto_info": true,
        }),
    )?;

    // 2. Populate realistic clean-room synthetic concentrations and triplicate normalized responses.
    let log_concentrations: [f64; 9] = [-10.0, -9.5, -9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0];
    let compound_a_reps: [[f64; 3]; 9] = [
        [98.4, 101.2, 97.6],
        [95.8, 98.1, 96.2],
        [88.5, 91.0, 87.9],
        [71.2, 68.4, 70.1],
        [39.1, 42.3, 40.2],
        [17.6, 20.1, 18.5],
        [8.7, 10.4, 9.1],
        [5.8, 6.9, 6.1],
        [4.9, 5.8, 5.3],
    ];
    let compound_b_reps: [[f64; 3]; 9] = [
        [99.1, 101.8, 98.7],
        [98.5, 100.4, 99.2],
        [97.8, 99.9, 98.4],
        [95.2, 97.9, 96.1],
        [88.4, 91.3, 89.2],
        [72.1, 75.6, 74.0],
        [46.9, 50.4, 48.5],
        [25.1, 28.0, 26.3],
        [13.9, 15.8, 14.6],
    ];

    session.execute("table.setXCells", json!({ "sheet_id": "data-1", "values": log_concentrations }))?;
    session.execute("table.setTitles", json!({ "sheet_id": "data-1", "titles": ["Compound A", "Compound B"] }))?;

    let mut edits: Vec<Value> = Vec::with_capacity(9 * 2 * 3);
    for (row, (a_row, b_row)) in compound_a_reps.iter().zip(compound_b_reps.iter()).enumerate() {
        for (subcol, &val) in a_row.iter().enumerate() {
            edits.push(json!({ "row": row, "col": 0, "subcol": subcol, "value": val }));
        }
        for (subcol, &val) in b_row.iter().enumerate() {
            edits.push(json!({ "row": row, "col": 1, "subcol": subcol, "value": val }));
        }
    }
    session.execute("table.setCells", json!({ "sheet_id": "data-1", "edits": edits }))?;

    // 3. Add a brief Info note pointing users to live refitting.
    session.execute(
        "info.setNote",
        json!({
            "sheet_id": "data-1",
            "text": "Synthetic two-compound inhibition assay (triplicate normalized response vs. log10 molar concentration).\n\nTry editing any response cell in the Inhibitor Dose-Response table to watch the 4PL fit parameters and curve plot update live.",
        }),
    )?;

    // 4. Run 4PL nonlinear regression (`log_inhibitor_vs_response_4pl`) across both compounds.
    let fit_kind = AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_inhibitor_vs_response_4pl")));
    let fit_out = session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "data-1",
            "title": "4PL Dose-Response Fit",
            "kind": fit_kind,
        }),
    )?;
    let result_sheet_id = fit_out
        .payload
        .get("sheet_id")
        .or_else(|| fit_out.payload.get("result_sheet_id"))
        .and_then(Value::as_str)
        .or_else(|| session.document().result_sheets.last().map(|rs| rs.id.as_str()))
        .unwrap_or("result-1")
        .to_owned();

    // 5. Create and style the linked XY graph with overlaid 4PL curves and 95% CI ribbons.
    session.execute(
        "graph.create",
        json!({
            "sheet_id": "graph-1",
            "data_sheet_id": "data-1",
            "title": "Dose-Response 4PL Inhibition",
            "kind": "xy",
            "option_id": "xy.scatter",
        }),
    )?;
    session.execute(
        "graph.setRegressionOverlay",
        json!({
            "sheet_id": "graph-1",
            "result_sheet_id": result_sheet_id,
            "all_series": true,
            "show_confidence_band": true,
            "shaded_ribbon": true,
        }),
    )?;
    session.execute(
        "graph.setAxes",
        json!({
            "sheet_id": "graph-1",
            "frame_preset": "open_l",
            "x_axis": {
                "title": "Log[Inhibitor] (M)",
            },
            "y_axis": {
                "title": "Normalized Response (%)",
            },
        }),
    )?;

    // 6. Focus the finished graph on open and wrap in a clean, untitled Session.
    session.execute("sheet.select", json!({ "sheet_id": "graph-1" }))?;

    let mut doc = session.document().clone();
    doc.title = String::from("Dose-Response 4PL Inhibition (Example)");
    Ok(Session::from_document(doc))
}

fn build_kaplan_meier_survival_example() -> Result<Session, EngineError> {
    let mut session = Session::new();

    // 1. Create the Survival data table (2 cohorts, 24 subjects total; 1 = event, 0 = censored).
    // (time_days, cohort_index, status_code)
    let observations: [(f64, usize, i64); 24] = [
        (6.0, 0, 1),
        (9.0, 0, 1),
        (12.0, 0, 1),
        (15.0, 0, 0),
        (17.0, 0, 1),
        (18.0, 1, 1),
        (20.0, 0, 1),
        (22.0, 0, 1),
        (24.0, 1, 0),
        (26.0, 0, 1),
        (28.0, 1, 1),
        (30.0, 0, 0),
        (33.0, 1, 0),
        (34.0, 0, 1),
        (38.0, 1, 1),
        (39.0, 0, 1),
        (42.0, 1, 0),
        (45.0, 0, 1),
        (48.0, 1, 1),
        (52.0, 1, 0),
        (56.0, 1, 0),
        (60.0, 1, 1),
        (65.0, 1, 0),
        (70.0, 1, 0),
    ];

    session.execute(
        "sheet.createData",
        json!({
            "sheet_id": "data-1",
            "title": "Cohort Survival Follow-Up",
            "kind": TableKind::Survival,
            "cols": 2,
            "rows": observations.len(),
            "time_title": "Time (Days)",
            "event_code": 1,
            "censored_code": 0,
            "auto_graph": false,
            "auto_info": true,
        }),
    )?;

    // 2. Populate follow-up times, cohort headers, and event/censoring indicators.
    let times: Vec<f64> = observations.iter().map(|(t, _, _)| *t).collect();
    session.execute("table.setXCells", json!({ "sheet_id": "data-1", "values": times }))?;
    session.execute("table.setTitles", json!({ "sheet_id": "data-1", "titles": ["Control", "Treatment"] }))?;

    let edits: Vec<Value> =
        observations.iter().enumerate().map(|(row, (_, col, status))| json!({ "row": row, "col": col, "subcol": 0, "value": status })).collect();
    session.execute("table.setCells", json!({ "sheet_id": "data-1", "edits": edits }))?;

    // 3. Add an Info note pointing users to live survival recomputation.
    session.execute(
        "info.setNote",
        json!({
            "sheet_id": "data-1",
            "text": "Synthetic two-cohort time-to-event study (1 = event, 0 = right-censored).\n\nTry editing an event code or follow-up time in the Cohort Survival Follow-Up table to watch the Kaplan-Meier step curves, log-rank P value, and number-at-risk table update live.",
        }),
    )?;

    // 4. Run Kaplan-Meier survival analysis with Mantel-Cox log-rank test and Greenwood CI.
    let survival_kind = AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        multiplicity: MultiplicitySpec::default(),
        asymmetrical_greenwood_ci: true,
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        event_code: None,
        censored_code: None,
        treat_other_as: Default::default(),
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
    });
    session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "data-1",
            "title": "Kaplan-Meier Survival Analysis",
            "kind": survival_kind,
        }),
    )?;

    // 5. Create and style the linked Survival graph with the number-at-risk table enabled.
    session.execute(
        "graph.create",
        json!({
            "sheet_id": "graph-1",
            "data_sheet_id": "data-1",
            "title": "Kaplan-Meier Survival",
            "kind": "survival",
            "initialized": true,
        }),
    )?;
    session.execute(
        "graph.setSpec",
        json!({
            "sheet_id": "graph-1",
            "survival_number_at_risk": true,
        }),
    )?;
    session.execute(
        "graph.setAxes",
        json!({
            "sheet_id": "graph-1",
            "frame_preset": "open_l",
            "x_axis": {
                "title": "Time (Days)",
            },
            "y_axis": {
                "title": "Survival Probability",
            },
        }),
    )?;

    // 6. Focus the finished graph on open and wrap in a clean, untitled Session.
    session.execute("sheet.select", json!({ "sheet_id": "graph-1" }))?;

    let mut doc = session.document().clone();
    doc.title = String::from("Kaplan-Meier Survival (Example)");
    Ok(Session::from_document(doc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{ResultStatus, SheetId};

    #[test]
    fn dose_response_4pl_example_builds_clean_and_refits_on_edit() {
        let mut session = build_example_session(ExampleProjectId::DoseResponse4pl).expect("4PL example recipe should succeed");
        assert!(!session.is_dirty(), "newly opened example should start clean");
        assert!(session.file_path().is_none(), "example should have no backing file path");
        assert_eq!(session.undo_depth(), 0, "example should start with an empty undo stack");

        let doc = session.document();
        assert_eq!(doc.active_sheet_id.as_ref().map(SheetId::as_str), Some("graph-1"));
        let graph = doc.graph_sheet(&SheetId::from("graph-1")).expect("graph-1 must exist");
        assert!(graph.initialized, "example graph must be initialized");
        assert_eq!(graph.spec.series.len(), 2, "example graph must bind both compounds");
        assert!(
            graph.spec.series.iter().all(|s| s.regression_overlay.is_some()),
            "every series on the 4PL example graph must have a regression overlay"
        );

        let res = doc.result_sheets.first().expect("4PL result sheet must exist");
        let res_id = res.id.clone();
        assert!(matches!(res.status, ResultStatus::UpToDate), "4PL fit must be UpToDate");
        assert_eq!(res.fitted_curves.len(), 2, "4PL fit must produce curves for both compounds");
        assert!(res.fitted_curves.iter().all(|c| c.converged), "both 4PL curves must converge");

        let find_log_ic50 = |session: &Session, ds_idx: usize| -> f64 {
            let rs = session.document().result_sheet(&res_id).expect("4PL result sheet must exist");
            rs.scalars
                .iter()
                .find(|s| s.data_set_index == Some(ds_idx) && s.key.eq_ignore_ascii_case("LogIC50"))
                .map(|s| s.value)
                .expect("LogIC50 scalar must be present")
        };

        let ic50_a_before = find_log_ic50(&session, 0);
        let ic50_b_before = find_log_ic50(&session, 1);
        assert!((-8.5..=-7.9).contains(&ic50_a_before), "Compound A LogIC50 should be near -8.2, got {ic50_a_before}");
        assert!((-7.4..=-6.8).contains(&ic50_b_before), "Compound B LogIC50 should be near -7.1, got {ic50_b_before}");
        assert!(ic50_a_before < ic50_b_before, "Compound A should be more potent than Compound B");

        let svg_before = session
            .execute("graph.exportSvg", json!({ "sheet_id": "graph-1" }))
            .expect("graph.exportSvg before edit")
            .payload
            .get("svg")
            .and_then(Value::as_str)
            .expect("svg string")
            .to_owned();
        assert!(svg_before.contains("<svg"), "example graph must export valid SVG");

        // Live-edit a mid-curve response cell for Compound A and confirm the fit and plot update.
        session
            .execute(
                "table.setCell",
                json!({
                    "sheet_id": "data-1",
                    "row": 4,
                    "col": 0,
                    "subcol": 0,
                    "value": 92.0,
                }),
            )
            .expect("live cell edit must succeed");
        assert!(session.is_dirty(), "editing the example should mark the session dirty");

        let res_after = session.document().result_sheet(&res_id).expect("4PL result sheet after edit");
        assert!(matches!(res_after.status, ResultStatus::UpToDate), "4PL fit must stay UpToDate after edit");
        let ic50_a_after = find_log_ic50(&session, 0);
        assert!(
            (ic50_a_after - ic50_a_before).abs() > 0.05,
            "editing mid-curve response should shift Compound A LogIC50 (before={ic50_a_before}, after={ic50_a_after})"
        );

        let svg_after = session
            .execute("graph.exportSvg", json!({ "sheet_id": "graph-1" }))
            .expect("graph.exportSvg after edit")
            .payload
            .get("svg")
            .and_then(Value::as_str)
            .expect("svg string")
            .to_owned();
        assert_ne!(svg_before, svg_after, "rendered plot SVG must update after editing a source value");
    }

    #[test]
    fn kaplan_meier_survival_example_builds_clean_and_recomputes_on_edit() {
        let mut session = build_example_session(ExampleProjectId::KaplanMeierSurvival).expect("KM example recipe should succeed");
        assert!(!session.is_dirty(), "newly opened KM example should start clean");
        assert!(session.file_path().is_none(), "KM example should have no backing file path");
        assert_eq!(session.undo_depth(), 0, "KM example should start with an empty undo stack");

        let doc = session.document();
        assert_eq!(doc.active_sheet_id.as_ref().map(SheetId::as_str), Some("graph-1"));
        let graph = doc.graph_sheet(&SheetId::from("graph-1")).expect("graph-1 must exist");
        assert!(graph.initialized, "KM example graph must be initialized");
        assert!(graph.spec.survival_number_at_risk, "KM example graph must enable number-at-risk table");

        let res = doc.result_sheets.first().expect("KM result sheet must exist");
        let res_id = res.id.clone();
        assert!(matches!(res.status, ResultStatus::UpToDate), "KM analysis must be UpToDate");
        assert_eq!(res.fitted_curves.len(), 2, "KM analysis must produce survival curves for both cohorts");

        let find_log_rank_p = |session: &Session| -> f64 {
            let rs = session.document().result_sheet(&res_id).expect("KM result sheet must exist");
            rs.scalars.iter().find(|s| s.key == "Log-rank P value").map(|s| s.value).expect("Log-rank P value scalar must be present")
        };

        let p_before = find_log_rank_p(&session);
        assert!(p_before.is_finite() && p_before > 0.0 && p_before < 0.05, "expected significant log-rank P < 0.05, got {p_before}");

        let svg_before = session
            .execute("graph.exportSvg", json!({ "sheet_id": "graph-1" }))
            .expect("graph.exportSvg before edit")
            .payload
            .get("svg")
            .and_then(Value::as_str)
            .expect("svg string")
            .to_owned();
        assert!(svg_before.contains("<svg"), "KM example graph must export valid SVG");

        // Live-edit an early Control event (row 0, day 6: 1 -> 0 censored) and verify recomputation.
        session
            .execute(
                "table.setCell",
                json!({
                    "sheet_id": "data-1",
                    "row": 0,
                    "col": 0,
                    "subcol": 0,
                    "value": 0,
                }),
            )
            .expect("live cell edit on survival table must succeed");
        assert!(session.is_dirty(), "editing the KM example should mark the session dirty");

        let res_after = session.document().result_sheet(&res_id).expect("KM result sheet after edit");
        assert!(matches!(res_after.status, ResultStatus::UpToDate), "KM analysis must stay UpToDate after edit");
        let p_after = find_log_rank_p(&session);
        assert!((p_after - p_before).abs() > 1e-4, "censoring an early Control event should change log-rank P (before={p_before}, after={p_after})");

        let svg_after = session
            .execute("graph.exportSvg", json!({ "sheet_id": "graph-1" }))
            .expect("graph.exportSvg after edit")
            .payload
            .get("svg")
            .and_then(Value::as_str)
            .expect("svg string")
            .to_owned();
        assert_ne!(svg_before, svg_after, "rendered KM SVG must update after editing a source value");
    }
}
