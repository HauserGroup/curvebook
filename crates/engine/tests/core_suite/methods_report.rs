//! Domain tests for clean-room ICMJE/ARRIVE methods & results reporting
//! (`crates/engine/src/methods_report.rs` and `result.generateReport`), covering
//! format parsing, Markdown/LaTeX structural escaping, effective multiplicity & estimator
//! accuracy, alpha-aware significance legends, hook formatting, and power analysis descriptions.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::fs;
use std::process::Command;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AncovaSpec, BlandAltmanSpec, Cell, CellCoord, CellExclusionNote, CiBound, ColumnDesignHint, ColumnTable,
    CompetingRisksSpec, ConfidenceLevel, ConstantValue, ContingencyMethod, ContingencySpec, CoxTieMethod, DataSheet, DescriptiveMetricVisibility,
    DescriptiveSpec, ErrorCode, FactorialAnovaSpec, FitMethod, FrequencyBinningRule, FrequencyDistributionSpec, GlmDispersionMode, GlmFamily,
    GlmSpec, HookSource, InfoSheet, LinearRegressionSpec, LognormalRowTestMode, ModelComparisonSpec, MultipleRowTestsSpec, MultiplicityMethod,
    MultiplicitySpec, MultivariateSpec, NestedAnalysisSpec, NestedTable, NonlinearFitSpec, NormalizeAnchor, OneWayAnovaSpec, OneWayMethod,
    PValueFormat, ParameterRule, ParameterScope, PassingBablokSpec, PowerAnalysisSpec, PowerEffectSpec, PowerSolveTarget, PowerTailMode,
    PowerTestFamily, ProjectDocument, RegressionCiMethod, RemlZeroVariancePolicy, RepeatedMeasuresDesign, ResidualCovariance, ResultCell,
    ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, RmSphericityCorrection, RowStatisticsSpec, RowSummaryKind, SheetId,
    SubcolumnMode, SumOfSquaresType, SurvivalAnalysisSpec, SurvivalTable, TableArchetype, TransformAnalysisSpec, TwoGroupMethod, TwoGroupSpec,
    VariableRole, WeightingScheme, WeightingSource, XyTable,
};
use curvebook_engine::Session;
use curvebook_engine::methods_report::{
    ReportFormat, ReportScope, describe_power_analysis_spec, generate_methods_report, generate_methods_report_with_scope,
};
use curvebook_testkit::{TempDirGuard, find_tool_on_path, rm_three_group_column_sheet, three_group_column_sheet, two_dataset_4pl_xy_sheet};
use serde_json::json;

use super::common::{
    assert_clean_room_prose, assert_report_contains, col_sheet, col_sheet_hint, contingency_sheet, err_cmd, grouped_rep_sheet, mv_sheet, ok_cmd,
    pow_sheet, rs, run_analysis, run_cmds, run_spec, run_wire_as_typed, session_with, survival_sheet, xy_4pl_sheet, xy_sheet,
};

fn rep_txt(doc: &ProjectDocument, id: &str) -> String {
    generate_methods_report(doc, &SheetId::new(id), ReportFormat::PlainText).unwrap()
}

fn sample_mv(id: &str) -> DataSheet {
    let rows = [
        (1.2, 10.5, 24.0, 4.0, 1.0, "Ctrl"),
        (2.1, 14.2, 31.0, 7.0, 1.0, "Ctrl"),
        (3.4, 18.8, 39.0, 10.0, 0.0, "Treat"),
        (4.5, 22.1, 46.0, 13.0, 1.0, "Treat"),
        (5.8, 27.9, 54.0, 18.0, 0.0, "Treat"),
        (6.9, 31.3, 62.0, 22.0, 1.0, "Ctrl"),
        (7.4, 34.0, 67.0, 26.0, 0.0, "Treat"),
        (8.2, 37.5, 73.0, 30.0, 1.0, "Ctrl"),
    ];
    let rts: Vec<String> = (1..=8).map(|i| format!("Pt_{i}")).collect();
    let rt_refs: Vec<&str> = rts.iter().map(String::as_str).collect();
    type MvRow = (f64, f64, f64, f64, f64, &'static str);
    let col = |f: fn(&MvRow) -> f64| rows.iter().map(|r| Cell::number(f(r))).collect::<Vec<_>>();
    let arm: Vec<Cell> = rows.iter().map(|r| Cell::text(r.5)).collect();
    mv_sheet(
        id,
        "Multivariate Cohort",
        &rt_refs,
        &[
            ("Marker_X", None, &col(|r| r.0)),
            ("Marker_Y", None, &col(|r| r.1)),
            ("Marker_Z", None, &col(|r| r.2)),
            ("Time_Months", None, &col(|r| r.3)),
            ("Event_Status", None, &col(|r| r.4)),
            ("Arm", Some(VariableRole::Categorical), &arm),
        ],
    )
}

fn build_xy_sheet(id: &str, x_title: &str, y_titles: &[&str]) -> DataSheet {
    let ys: Vec<(&str, Vec<f64>)> = y_titles
        .iter()
        .enumerate()
        .map(|(c, &t)| (t, (0..4).map(|r| (r + 1) as f64 + (c as f64 + 1.0) * 0.5 + (r % 2) as f64 * 0.1).collect()))
        .collect();
    let refs: Vec<(&str, &[f64])> = ys.iter().map(|(t, v)| (*t, v.as_slice())).collect();
    xy_sheet(id, "Method XY", x_title, &[1.0, 2.0, 3.0, 4.0], &refs)
}

// ---------------------------------------------------------------------------
// Format parsing, command surface & basic multi-format rendering
// ---------------------------------------------------------------------------

#[test]
fn format_parsing_and_error_handling() {
    for (name, expected) in [
        ("plain", Some(ReportFormat::PlainText)),
        ("PLAINTEXT", Some(ReportFormat::PlainText)),
        ("text", Some(ReportFormat::PlainText)),
        ("plain_text", Some(ReportFormat::PlainText)),
        ("plain-text", Some(ReportFormat::PlainText)),
        ("markdown", Some(ReportFormat::Markdown)),
        ("md", Some(ReportFormat::Markdown)),
        ("latex", Some(ReportFormat::Latex)),
        ("TeX", Some(ReportFormat::Latex)),
        ("html", None),
    ] {
        assert_eq!(ReportFormat::from_name(name), expected);
    }
    assert_eq!((ReportFormat::PlainText.as_str(), ReportFormat::Markdown.as_str(), ReportFormat::Latex.as_str()), ("plain", "markdown", "latex"));
    let doc = ProjectDocument::new("Empty Doc").unwrap();
    assert!(generate_methods_report(&doc, &SheetId::new(""), ReportFormat::PlainText).is_err());
    assert_eq!(generate_methods_report(&doc, &SheetId::new("missing-result"), ReportFormat::Markdown).unwrap_err().code, ErrorCode::NotFound);
}

#[test]
fn result_generate_report_command_renders_all_formats_read_only() {
    let anova_col = col_sheet(
        "col-1",
        "Treatment Response",
        &[("Vehicle", &[10.2, 11.0, 9.8, 10.5, 10.1]), ("Low Dose", &[14.5, 15.2, 13.9, 14.8, 15.1]), ("High Dose", &[22.4, 23.1, 21.8, 22.9, 23.0])],
    );
    let mut session = session_with("Methods Report Project", vec![xy_4pl_sheet("xy-1"), anova_col]);
    run_cmds(
        &mut session,
        &[
            ("stats.run", json!({ "sheet_id": "res-anova", "source_sheet_id": "col-1", "kind": "one_way_anova" })),
            ("fit.run", json!({ "sheet_id": "res-4pl", "source_sheet_id": "xy-1", "kind": "four_parameter_logistic" })),
        ],
    );
    let (undo_before, redo_before) = (session.undo_depth(), session.redo_depth());

    let default_rep = ok_cmd(&mut session, "result.generateReport", json!({ "result_sheet_id": "res-anova" }));
    assert_eq!((&default_rep.payload["sheet_id"], &default_rep.payload["format"]), (&json!("res-anova"), &json!("markdown")));
    let md = default_rep.payload["report"].as_str().unwrap();
    assert!(!md.trim().is_empty() && (md.contains('#') || md.contains("**")));

    let plain_rep = ok_cmd(&mut session, "result.generateReport", json!({ "result_sheet_id": "res-anova", "format": "plain" }));
    let plain = plain_rep.payload["report"].as_str().unwrap();
    assert_eq!(plain_rep.payload["format"], "plain");
    assert!(!plain.trim().is_empty() && !plain.contains("\\section"));

    let latex_rep = ok_cmd(&mut session, "result.generateReport", json!({ "result_sheet_id": "res-4pl", "format": "latex" }));
    let latex = latex_rep.payload["report"].as_str().unwrap();
    assert_eq!(latex_rep.payload["format"], "latex");
    assert!(!latex.trim().is_empty() && latex.contains('\\'));

    let _ = err_cmd(&mut session, "result.generateReport", json!({ "result_sheet_id": "missing-res" }));
    let _ = err_cmd(&mut session, "result.generateReport", json!({ "result_sheet_id": "res-anova", "format": "docx" }));
    assert_eq!((session.undo_depth(), session.redo_depth()), (undo_before, redo_before));
}

#[test]
fn t_test_and_anova_reports_all_formats_and_preserve_stored_numbers() {
    let two_col =
        col_sheet("two-col", "Two-Group Study", &[("Control", &[10.1, 11.4, 9.8, 10.7, 11.2]), ("Treatment_Alpha", &[16.2, 17.5, 15.9, 18.1, 16.8])]);
    let rm_col = col_sheet_hint(
        "rm-col",
        "Longitudinal Biomarker",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("Baseline", &[12.0, 13.5, 11.8, 14.1, 12.6]), ("Week_4", &[16.4, 17.8, 15.9, 18.5, 17.0]), ("Week_8", &[21.2, 23.0, 20.5, 24.1, 22.4])],
    );
    let mut session = session_with("Parametric & Multiplicity Study", vec![two_col, rm_col]);

    let welch_spec = AnalysisSpec::new(
        "res-welch",
        "two-col",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, ..Default::default() }),
    )
    .unwrap();
    let anova_spec = AnalysisSpec::new(
        "res-rm-anova",
        "rm-col",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
            compute_effect_sizes: true,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();
    run_cmds(&mut session, &[("analysis.run", json!({ "spec": welch_spec })), ("analysis.run", json!({ "spec": anova_spec }))]);

    let doc_snap = session.document();
    for res_id in ["res-welch", "res-rm-anova"] {
        let sid = SheetId::new(res_id);
        let original = doc_snap.result_sheet(&sid).unwrap().clone();
        assert_eq!(original.status, ResultStatus::UpToDate);
        let plain = generate_methods_report(doc_snap, &sid, ReportFormat::PlainText).unwrap();
        assert_eq!(plain, generate_methods_report(doc_snap, &sid, ReportFormat::PlainText).unwrap());
        let md = generate_methods_report(doc_snap, &sid, ReportFormat::Markdown).unwrap();
        let tex = generate_methods_report(doc_snap, &sid, ReportFormat::Latex).unwrap();
        for r in [&plain, &md, &tex] {
            assert_clean_room_prose(r);
        }
        assert!(
            plain.contains("Statistical and Mathematical Methods")
                && md.starts_with("# ")
                && md.contains("## Statistical and Mathematical Methods")
                && md.contains("| ")
        );
        assert!(
            tex.contains("\\section*{")
                && tex.contains("\\subsection*{Statistical and Mathematical Methods}")
                && tex.contains("95\\%")
                && tex.contains("exact P values")
                && !tex.contains("$p < \\alpha$")
                && tex.contains("\\begin{tabular}")
        );
        assert_eq!(doc_snap.result_sheet(&sid).unwrap(), &original);
    }

    let welch_plain = rep_txt(doc_snap, "res-welch");
    assert!(welch_plain.contains("Welch's unequal-variance t-test") && welch_plain.contains("Cohen's d"));
    let anova_plain = rep_txt(doc_snap, "res-rm-anova");
    assert!(
        anova_plain.contains("repeated-measures one-way ANOVA")
            && anova_plain.contains("Geisser-Greenhouse")
            && anova_plain.contains("Tukey's honestly significant difference")
    );
}

#[test]
fn survival_km_and_cox_reports() {
    let surv = survival_sheet(
        "surv-1",
        "Survival Cohort",
        &["Placebo", "Active Drug"],
        &[
            (4.0, &[Some(1.0), None]),
            (7.0, &[Some(1.0), None]),
            (10.0, &[Some(0.0), None]),
            (13.0, &[Some(1.0), None]),
            (18.0, &[Some(1.0), None]),
            (6.0, &[None, Some(1.0)]),
            (11.0, &[None, Some(0.0)]),
            (16.0, &[None, Some(1.0)]),
            (22.0, &[None, Some(0.0)]),
            (28.0, &[None, Some(1.0)]),
        ],
    );
    let mut session = session_with("Oncology Time-to-Event Study", vec![surv, sample_mv("mv-1")]);
    let km_spec = AnalysisSpec::new(
        "res-km",
        "surv-1",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec::default(),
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
        }),
    )
    .unwrap();
    let cox_spec = AnalysisSpec::new(
        "res-cox",
        "mv-1",
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 3,
            status_column: 4,
            predictor_columns: vec![0, 1],
            reference_levels: Vec::new(),
            tie_method: CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: Default::default(),
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
        }),
    )
    .unwrap();
    run_cmds(&mut session, &[("analysis.run", json!({ "spec": km_spec })), ("analysis.run", json!({ "spec": cox_spec }))]);

    let km_md = generate_methods_report(session.document(), &SheetId::new("res-km"), ReportFormat::Markdown).unwrap();
    assert!(km_md.contains("Kaplan-Meier product-limit") && km_md.contains("Log-rank") && km_md.contains("hazard ratio"));
    assert_clean_room_prose(&km_md);

    let cox_tex = generate_methods_report(session.document(), &SheetId::new("res-cox"), ReportFormat::Latex).unwrap();
    assert!(
        cox_tex.contains("Cox proportional hazards")
            && cox_tex.contains("Efron")
            && cox_tex.contains("Time\\_Months")
            && cox_tex.contains("Event\\_Status")
    );
    assert_clean_room_prose(&cox_tex);
}

#[test]
fn nonlinear_regression_formula_rout_weighting_global_comparison_and_latex_escaping() {
    let mut session =
        session_with("IC50_Project & 100% $Test$", vec![two_dataset_4pl_xy_sheet("xy-4pl", "Dose_Response_100% & $Assay$", true).unwrap()]);
    let mut fit_f = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    fit_f.method = FitMethod::RoutOutlierElimination { fdr_q_percent: 1.0 };
    fit_f.weighting = WeightingScheme::RelativeSquare;
    fit_f.profile_likelihood_ci = true;
    fit_f.parameter_rules.push(ParameterRule {
        name: String::from("HillSlope"),
        scope: ParameterScope::SharedGlobal,
        initial_override: None,
        lower_bound: Some(0.1),
        upper_bound: Some(10.0),
    });
    fit_f.comparison = Some(ModelComparisonSpec::ExtraSumOfSquaresF { alternative_equation_id: String::from("log_agonist_vs_response_3pl") });

    let mut fit_aicc = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    fit_aicc.comparison = Some(ModelComparisonSpec::Aicc { alternative_equation_id: String::from("log_agonist_vs_response_3pl") });

    run_cmds(
        &mut session,
        &[
            (
                "analysis.run",
                json!({ "spec": AnalysisSpec::new("res-4pl-f", "xy-4pl", AnalysisKind::NonlinearRegression(Box::new(fit_f))).unwrap() }),
            ),
            (
                "analysis.run",
                json!({ "spec": AnalysisSpec::new("res-4pl-aicc", "xy-4pl", AnalysisKind::NonlinearRegression(Box::new(fit_aicc))).unwrap() }),
            ),
        ],
    );

    let doc_snap = session.document();
    let sid_f = SheetId::new("res-4pl-f");
    let plain = generate_methods_report(doc_snap, &sid_f, ReportFormat::PlainText).unwrap();
    let md = generate_methods_report(doc_snap, &sid_f, ReportFormat::Markdown).unwrap();
    let tex = generate_methods_report(doc_snap, &sid_f, ReportFormat::Latex).unwrap();

    assert!(plain.contains("Bottom + (Top - Bottom)") && md.contains("Bottom + (Top - Bottom)"));
    assert!(tex.contains("\\mathrm{Bottom} + \\frac{\\mathrm{Top} - \\mathrm{Bottom}}{1 + 10^{(\\mathrm{LogEC50} - X)\\cdot \\mathrm{HillSlope}}}"));
    for report in [&plain, &md, &tex] {
        assert_clean_room_prose(report);
        for needle in [
            "ROUT",
            "Venzon-Moolgavkar profile-likelihood",
            "Box-constrained parameter estimation",
            "HillSlope",
            "shared globally across all datasets",
            "extra-sum-of-squares F-test",
            "1 / Y^2",
        ] {
            assert!(report.contains(needle), "missing `{needle}`");
        }
        assert!(!report.contains("Fixed parameters (a priori)") && !report.contains("Parameter constraints and"));
    }
    for needle in [
        "$Q = 1\\%$",
        "$\\ge 0.1$",
        "$\\le 10$",
        "95\\%",
        "exact P values",
        "IC50\\_Project \\& 100\\% \\$Test\\$",
        "Dose\\_Response\\_100\\% \\& \\$Assay\\$",
    ] {
        assert!(tex.contains(needle), "missing LaTeX `{needle}`");
    }
    assert!(generate_methods_report(doc_snap, &SheetId::new("res-4pl-aicc"), ReportFormat::Markdown).unwrap().contains("AICc"));
    assert!(generate_methods_report(doc_snap, &SheetId::new("res-4pl-aicc"), ReportFormat::Latex).unwrap().contains("$\\mathrm{AIC}_c$"));
}

#[test]
fn contingency_regression_and_multivariate_methods_reports() {
    let xs = [10.0, 20.0, 30.0, 40.0, 50.0, 60.0];
    let (ma, mb): (Vec<f64>, Vec<f64>) = (xs.iter().map(|x| x * 1.04 + 0.5).collect(), xs.iter().map(|x| x * 0.98 - 0.3).collect());
    let grp = grouped_rep_sheet(
        "grp-1",
        "Two-Way Assay",
        &["Low", "High"],
        &[("Placebo", &[&[10.0, 10.4, 10.8], &[15.0, 15.4, 15.8]]), ("Drug", &[&[14.0, 14.4, 14.8], &[19.0, 19.4, 19.8]])],
    );
    let mut mv_mi = sample_mv("mv-mi");
    if let TableArchetype::MultipleVariables(ref mut tbl) = mv_mi.archetype {
        tbl.variables[0].cells[1] = Cell::empty();
        tbl.variables[2].cells[4] = Cell::empty();
    }
    let mut session = session_with(
        "Comprehensive Analytics",
        vec![
            contingency_sheet("cont-1", "2x2 Responder Matrix", &[], &["Responder", "Nonresponder"], &[&[18.0, 4.0], &[5.0, 15.0]]),
            xy_sheet("xy-method", "Method Comparison", "X", &xs, &[("Method A", &ma), ("Method B", &mb)]),
            sample_mv("mv-1"),
            grp,
            mv_mi,
        ],
    );

    let mut pca_spec = AnalysisSpec::new(
        "res-pca",
        "mv-1",
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            parallel_analysis_seed: Some(42),
            pcr_outcome_column: None,
            retention_rule: Default::default(),
            emit_extra_matrices: false,
        }),
    )
    .unwrap();
    pca_spec.selected_data_sets = vec![0, 1, 2];
    let mut mi_spec = AnalysisSpec::new(
        "res-mi",
        "mv-mi",
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
            imputations_m: 5,
            max_iters: 10,
            seed: 42,
            response_column: Some(1),
            predictor_columns: vec![0, 2],
        }),
    )
    .unwrap();
    mi_spec.selected_data_sets = vec![0, 1, 2];

    for (id, src, kind) in [
        (
            "res-cont",
            "cont-1",
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::FisherExact,
                compute_odds_and_risk_ratios: true,
                compute_sensitivity_specificity: true,
                compute_phi_and_cramers_v: true,
                ..Default::default()
            }),
        ),
        (
            "res-barnard",
            "cont-1",
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::BarnardExact,
                compute_odds_and_risk_ratios: true,
                compute_sensitivity_specificity: false,
                compute_phi_and_cramers_v: false,
                ..Default::default()
            }),
        ),
        (
            "res-ba",
            "xy-method",
            AnalysisKind::BlandAltman(BlandAltmanSpec { column_a: 0, column_b: 1, percent_difference: false, ..Default::default() }),
        ),
        ("res-pb", "xy-method", AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 })),
        (
            "res-deming",
            "xy-method",
            AnalysisKind::LinearRegression(LinearRegressionSpec {
                force_through_origin: false,
                confidence_bands: false,
                prediction_bands: false,
                deming_model_ii: true,
                ..Default::default()
            }),
        ),
        ("res-2way", "grp-1", AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())),
    ] {
        run_analysis(&mut session, id, src, kind);
    }
    run_spec(&mut session, pca_spec);
    run_spec(&mut session, mi_spec);

    for (id, needles) in [
        ("res-cont", &["Fisher's exact conditional hypergeometric test", "Koopman asymptotic score CI"][..]),
        ("res-barnard", &["Barnard's unconditional exact score test"]),
        ("res-ba", &["Bland-Altman"]),
        ("res-pb", &["Passing-Bablok"]),
        ("res-deming", &["Deming"]),
        ("res-pca", &["Principal component analysis (PCA)"]),
        ("res-mi", &["Multiple Imputation by Chained Equations"]),
        ("res-2way", &["two-way factorial ANOVA"]),
    ] {
        assert_report_contains(session.document(), id, ReportFormat::PlainText, needles, &[]);
    }
}

// ---------------------------------------------------------------------------
// LaTeX/Markdown structural safety, escaping & external compiler checks
// ---------------------------------------------------------------------------

#[test]
fn latex_structural_and_unicode_infinity_compile() {
    let ct = contingency_sheet("ct-nnt", "NNT Infinity", &["Event", "NoEvent"], &["Arm A", "Arm B"], &[&[10.0, 12.0], &[11.0, 10.0]]);
    let mut session = session_with("TeX Compile Audit", vec![three_group_column_sheet("col-3").unwrap(), ct]);

    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "col-3", "sheet_id": "res-aov", "kind": "one_way_anova", "multiplicity": "tukey" }));
    let nnt_spec = AnalysisSpec::new(
        "res-nnt",
        "ct-nnt",
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::FisherExact,
            compute_odds_and_risk_ratios: true,
            compute_sensitivity_specificity: true,
            compute_phi_and_cramers_v: true,
            ..ContingencySpec::default()
        }),
    )
    .unwrap();
    ok_cmd(&mut session, "analysis.run", json!({ "spec": nnt_spec }));

    let mut synth_doc = session.document().clone();
    let mut synth_res =
        ResultSheet::new(AnalysisSpec::new("res-synth", "col-3", AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
    synth_res.status = ResultStatus::UpToDate;
    synth_res.tabs.push(ResultTab {
        id: String::from("sym-tab"),
        title: String::from("Unicode & Bracket Safety"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Estimate"), String::from("Interval")],
        row_labels: vec![String::from("[Agonist]"), String::from(" [-inf, 2.5]"), String::from("Stats Symbols")],
        rows: vec![
            vec![
                ResultCell::Number { value: 1.25, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.5) },
            ],
            vec![
                ResultCell::Number { value: 3.5, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.0), upper: CiBound::Open },
            ],
            vec![
                ResultCell::Text(String::from("R² = 0.99; θ = 90°; κ = 0.8; ν = 4; Σ, Ω")),
                ResultCell::Text(String::from("x ≠ y; a ≈ b; u − v; c · d; e ÷ f; ∞")),
            ],
        ],
        footnotes: vec![String::from("Leading [bracket] row and ∞ symbol check.")],
    });
    synth_doc.add_result_sheet(synth_res).unwrap();

    let tex_aov = generate_methods_report(&synth_doc, &SheetId::new("res-aov"), ReportFormat::Latex).unwrap();
    let tex_nnt = generate_methods_report(&synth_doc, &SheetId::new("res-nnt"), ReportFormat::Latex).unwrap();
    let tex_synth = generate_methods_report(&synth_doc, &SheetId::new("res-synth"), ReportFormat::Latex).unwrap();

    for tex in [&tex_aov, &tex_nnt, &tex_synth] {
        assert!(!tex.contains("\\\\\\relax") && tex.contains(" \\\\\n\\hline") && !tex.contains('∞') && !tex.contains('²') && !tex.contains('°'));
        assert_eq!(tex.matches("\\begin{tabular}").count(), tex.matches("\\end{tabular}").count());
        assert_eq!(tex.matches("\\begin{itemize}").count(), tex.matches("\\end{itemize}").count());
        assert_clean_room_prose(tex);
    }
    assert!(
        tex_nnt.contains("$\\infty$")
            && tex_synth.contains("{[}Agonist]")
            && tex_synth.contains(" {[}-inf, 2.5]")
            && tex_synth.contains("\\textsuperscript{2}")
            && tex_synth.contains("$\\infty$")
    );

    let scratch = TempDirGuard::new("tex-compile").unwrap();
    let tex_path = scratch.child("report.tex");
    fs::write(&tex_path, format!("\\documentclass{{article}}\n\\begin{{document}}\n{tex_aov}\n{tex_nnt}\n{tex_synth}\n\\end{{document}}\n")).unwrap();
    for engine in ["pdflatex", "lualatex"] {
        let Some(bin) = find_tool_on_path(engine) else { continue };
        let mut cmd = Command::new(&bin);
        cmd.arg("-interaction=nonstopmode").arg("-halt-on-error").arg(format!("-output-directory={}", scratch.path().display())).arg(&tex_path);
        if engine == "lualatex" {
            let cache_dir = scratch.child("texmf-var");
            fs::create_dir_all(&cache_dir).unwrap();
            cmd.env("TEXMFVAR", &cache_dir).env("TEXMFCACHE", &cache_dir).env("HOME", scratch.path());
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{engine} failed:\n{}", String::from_utf8_lossy(&out.stdout));
        let pdf_path = scratch.child("report.pdf");
        assert!(fs::metadata(&pdf_path).is_ok_and(|m| m.len() > 0));
        let _ = fs::remove_file(&pdf_path);
    }
}

#[test]
fn markdown_and_latex_escaping_newlines_and_bold_labels() {
    let ds = col_sheet(
        "col-xss",
        "Data `ticks` ~tilde~ [link](url)\nSecondLine",
        &[("Dose | [uM] <b\n> & *10*", &[10.0, 11.0, 12.0, 13.0]), ("Resp `tick` ~wave~ #tag", &[15.0, 16.0, 17.0, 18.0])],
    );
    let mut session = session_with("Proj *star* _em_ <img src=x onerror=alert(1)> & #1\n\n# FakeProj", vec![ds]);
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "col-xss", "sheet_id": "res-xss", "kind": "unpaired_t" }));

    let mut dirty_doc = session.document().clone();
    dirty_doc.result_sheet_mut(&SheetId::new("res-xss")).unwrap().analysis.custom_title =
        Some(String::from("Res\n\n<script>alert(1)</script>\n# Injected heading\n---"));
    let md = generate_methods_report(&dirty_doc, &SheetId::new("res-xss"), ReportFormat::Markdown).unwrap();
    let tex = generate_methods_report(&dirty_doc, &SheetId::new("res-xss"), ReportFormat::Latex).unwrap();

    assert!(md.contains("\\<script\\>") && !md.contains(" <script>") && md.contains("\\<img") && !md.contains(" <img"));
    assert!(!md.lines().any(|l| l.starts_with("# Injected") || l.trim() == "---") && md.contains("\\*star\\*") && md.contains("\\_em\\_"));
    assert!(!md.contains(" :**") && !md.contains(": **"));
    for expected in [
        "**Project:** ",
        "**Analysis sheet:** ",
        "**Procedure:** ",
        "**Recalculation status:** ",
        "**Source table:** ",
        "**Observation exclusions:** ",
        "**Key scalar outputs:**",
    ] {
        assert!(md.contains(expected), "missing `{expected}`");
    }
    for line in tex.lines().filter(|l| l.starts_with("\\section*{") || l.starts_with("\\subsection*{") || l.starts_with("\\paragraph*{")) {
        assert!(line.ends_with('}'), "multi-line LaTeX heading: {line}");
    }

    if let Some(pandoc) = find_tool_on_path("pandoc") {
        use std::io::Write as _;
        for fmt in ["commonmark", "gfm"] {
            let mut child = Command::new(&pandoc)
                .args(["-f", fmt, "-t", "html"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .spawn()
                .unwrap();
            child.stdin.as_mut().unwrap().write_all(md.as_bytes()).unwrap();
            let rendered = child.wait_with_output().unwrap();
            let html = String::from_utf8_lossy(&rendered.stdout);
            assert!(
                rendered.status.success()
                    && !html.contains("<script")
                    && !html.contains("<img")
                    && !html.contains("<em>star</em>")
                    && html.contains("<strong>Project:</strong>")
                    && html.contains("<strong>Analysis sheet:</strong>")
            );
        }
    }
    if let Some(pdflatex) = find_tool_on_path("pdflatex") {
        let scratch = TempDirGuard::new("tex-xss").unwrap();
        let tex_path = scratch.child("xss.tex");
        fs::write(&tex_path, format!("\\documentclass{{article}}\n\\begin{{document}}\n{tex}\n\\end{{document}}\n")).unwrap();
        let out = Command::new(&pdflatex)
            .arg("-interaction=nonstopmode")
            .arg("-halt-on-error")
            .arg(format!("-output-directory={}", scratch.path().display()))
            .arg(&tex_path)
            .output()
            .unwrap();
        assert!(out.status.success());
    }
}

// ---------------------------------------------------------------------------
// Effective multiplicity plans, CIs, control-vs-all & selected-pairs
// ---------------------------------------------------------------------------

#[test]
fn survival_multiplicity_plans() {
    let srv3 = survival_sheet(
        "srv-3",
        "Surv3",
        &["Ctrl", "LowDose", "HighDose"],
        &[
            (5.0, &[Some(1.0), Some(1.0), Some(0.0)]),
            (10.0, &[Some(1.0), Some(0.0), Some(0.0)]),
            (15.0, &[Some(1.0), Some(1.0), Some(0.0)]),
            (20.0, &[Some(1.0), Some(0.0), Some(1.0)]),
        ],
    );
    let srv2 = survival_sheet(
        "srv-2",
        "Surv2",
        &["Ctrl", "Drug"],
        &[(4.0, &[Some(1.0), Some(0.0)]), (8.0, &[Some(1.0), Some(1.0)]), (12.0, &[Some(1.0), Some(1.0)]), (16.0, &[Some(1.0), Some(1.0)])],
    );
    let mut session = session_with("Survival Plans", vec![srv3, srv2]);

    for (sid, src, mult) in [
        ("km-tuk", "srv-3", MultiplicityMethod::TukeyHsd),
        ("km-dun", "srv-3", MultiplicityMethod::Dunnett { control_column: 0 }),
        ("km-lsd", "srv-3", MultiplicityMethod::FisherLsd),
        ("km-2", "srv-2", MultiplicityMethod::TukeyHsd),
    ] {
        run_analysis(
            &mut session,
            sid,
            src,
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: MultiplicitySpec { method: mult, ..Default::default() },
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
            }),
        );
    }
    let methods_of = |id: &str| rep_txt(session.document(), id).split("Stored Results Summary").next().unwrap().to_owned();
    assert!(methods_of("km-tuk").contains("Bonferroni FWER adjustment") && !methods_of("km-tuk").contains("Tukey"));
    assert!(
        methods_of("km-dun").contains("against control cohort Ctrl")
            && methods_of("km-dun").contains("Bonferroni FWER adjustment")
            && !methods_of("km-dun").contains("Dunnett")
    );
    assert!(rep_txt(session.document(), "km-lsd").contains("unadjusted Fisher's LSD P values"));
    assert!(methods_of("km-2").contains("pairwise log-rank post-hoc comparisons were not computed") && !methods_of("km-2").contains("Tukey"));
}

#[test]
fn nested_welch_friedman_and_row_t_multiplicity_plans() {
    let mut nest = NestedTable::new(3, 3, 3).unwrap();
    for g in 0..3 {
        nest.groups[g].title = format!("Grp{}", g + 1);
        for u in 0..3 {
            for r in 0..3 {
                nest.groups[g].cells[u][r] = Cell::number(10.0 + (g as f64) * 4.0 + (u as f64) * 0.5 + (r as f64) * 0.1);
            }
        }
    }
    let grp_mr = grouped_rep_sheet(
        "grp-mr",
        "MultiRow",
        &["Gene_1", "Gene_2", "Gene_3", "Gene_4"],
        &[
            ("Ctrl", &[&[10.0, 10.2, 10.4], &[10.0, 10.2, 10.4], &[10.0, 10.2, 10.4], &[10.0, 10.2, 10.4]]),
            ("Treated", &[&[13.0, 13.2, 13.4], &[14.0, 14.2, 14.4], &[15.0, 15.2, 15.4], &[16.0, 16.2, 16.4]]),
        ],
    );
    let mut session = session_with(
        "Effective Plans",
        vec![
            DataSheet::new("nest-3", "Nested3", TableArchetype::Nested(nest)).unwrap(),
            three_group_column_sheet("col-3").unwrap(),
            rm_three_group_column_sheet("rm-3").unwrap(),
            grp_mr,
        ],
    );

    for (sid, two_group, expected) in
        [("nest-t", true, "Post-hoc pairwise comparisons were not computed"), ("nest-a2", false, "fewer than three groups were analyzed")]
    {
        let mut spec = AnalysisSpec::new(
            sid,
            "nest-3",
            AnalysisKind::NestedComparison(NestedAnalysisSpec {
                two_group_t_test: two_group,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..Default::default() },
                ..Default::default()
            }),
        )
        .unwrap();
        spec.selected_data_sets = vec![0, 1];
        run_spec(&mut session, spec);
        assert_report_contains(session.document(), sid, ReportFormat::PlainText, &[expected], &["Tukey"]);
    }
    for (sid, mult, expected, forbidden) in [
        ("bf-none", MultiplicityMethod::None, "not requested (none computed)", "Games-Howell"),
        ("bf-bonf", MultiplicityMethod::Bonferroni, "Welch unequal-variance t tests", "Games-Howell"),
        ("bf-dun", MultiplicityMethod::Dunnett { control_column: 0 }, "heteroscedastic Dunnett loadings", "Games-Howell"),
        ("bf-trend", MultiplicityMethod::LinearTrend, "heteroscedastic polynomial test", "Tukey"),
    ] {
        run_analysis(
            &mut session,
            sid,
            "col-3",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::BrownForsytheAndWelch,
                multiplicity: MultiplicitySpec { method: mult, ..Default::default() },
                ..Default::default()
            }),
        );
        assert_report_contains(session.document(), sid, ReportFormat::PlainText, &[expected], &[forbidden]);
    }
    ok_cmd(&mut session, "stats.run", json!({ "source_sheet_id": "rm-3", "sheet_id": "fr-dunn", "kind": "friedman", "multiplicity": "dunn" }));
    assert_report_contains(session.document(), "fr-dunn", ReportFormat::PlainText, &["within-block mean rank pairwise z-tests", "Bonferroni"], &[]);

    for (sid, mult, expected) in [
        ("mr-bh", MultiplicityMethod::BenjaminiHochbergFdr, "Benjamini-Hochberg"),
        ("mr-lsd", MultiplicityMethod::FisherLsd, "Fisher's unprotected LSD; no multiplicity correction"),
    ] {
        run_analysis(
            &mut session,
            sid,
            "grp-mr",
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                multiplicity: MultiplicitySpec {
                    method: mult,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            }),
        );
        assert_report_contains(session.document(), sid, ReportFormat::PlainText, &[expected], &["multiplicity-adjusted confidence intervals"]);
    }

    let mut legacy_doc = session.document().clone();
    let mut legacy_mr = ResultSheet::new(
        AnalysisSpec::new(
            "mr-legacy-tuk",
            "grp-mr",
            AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::TukeyHsd,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            }),
        )
        .unwrap(),
    )
    .unwrap();
    legacy_mr.status = ResultStatus::UpToDate;
    legacy_doc.add_result_sheet(legacy_mr).unwrap();
    assert_report_contains(&legacy_doc, "mr-legacy-tuk", ReportFormat::PlainText, &["Bonferroni FWER correction"], &["Tukey"]);
}

#[test]
fn post_test_confidence_intervals_disclosure() {
    let mut session = session_with("PostTest CIs", vec![three_group_column_sheet("col-3").unwrap()]);
    for (sid, mult, need, ban) in [
        ("aov-hs", MultiplicityMethod::HolmSidak, None, Some("confidence intervals were")),
        ("aov-bh", MultiplicityMethod::BenjaminiHochbergFdr, None, Some("confidence intervals")),
        ("aov-nk", MultiplicityMethod::NewmanKeuls, None, Some("confidence intervals")),
        ("aov-lsd", MultiplicityMethod::FisherLsd, Some("with unadjusted confidence intervals"), Some("multiplicity-adjusted confidence intervals")),
        ("aov-tuk", MultiplicityMethod::TukeyHsd, Some("with multiplicity-adjusted confidence intervals"), None),
        ("aov-bonf", MultiplicityMethod::Bonferroni, Some("with multiplicity-adjusted confidence intervals"), None),
    ] {
        run_analysis(
            &mut session,
            sid,
            "col-3",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::OrdinaryAnova,
                multiplicity: MultiplicitySpec {
                    method: mult,
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: None,
                    selected_pairs: None,
                },
                ..Default::default()
            }),
        );
        let rep = rep_txt(session.document(), sid);
        let mc_line = rep.lines().find(|l| l.contains("Multiple comparisons")).unwrap();
        if let Some(n) = need {
            assert!(mc_line.contains(n), "{sid}: {mc_line}");
        }
        if let Some(b) = ban {
            assert!(!mc_line.contains(b), "{sid}: {mc_line}");
        }
    }
}

#[test]
fn issue_78_engine_control_vs_all_commands_methods_report_and_conversion() {
    let mut gt = curvebook_doc::GroupedTable::new(SubcolumnMode::RawReplicates(2), 3, 2).unwrap();
    gt.row_titles = vec![String::from("R0"), String::from("R1")];
    for (c, title) in ["Ctrl", "Low", "High"].iter().enumerate() {
        gt.data_sets[c].title = (*title).to_owned();
    }
    let vals = [[[10.0, 10.5], [14.0, 14.5], [18.0, 18.5]], [[20.0, 20.5], [22.0, 22.5], [27.0, 27.5]]];
    for (r, row) in vals.iter().enumerate() {
        for (c, reps) in row.iter().enumerate() {
            for (s, &v) in reps.iter().enumerate() {
                gt.data_sets[c].cells[r][s] = Cell::number(v);
            }
        }
    }
    let mut session = session_with(
        "Issue78 ControlVsAll",
        vec![three_group_column_sheet("col-3").unwrap(), DataSheet::new("grp-2w", "TwoWay", TableArchetype::Grouped(gt)).unwrap()],
    );

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "sheet_id": "aov-bonf-ctrl", "source_sheet_id": "col-3", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
    );
    let r_bonf = rs(&session, "aov-bonf-ctrl");
    assert_eq!(r_bonf.pairwise_comparisons.len(), 2);
    assert!(r_bonf.pairwise_comparisons.iter().all(|p| p.group_b == 1));
    let rep_bonf = rep_txt(session.document(), "aov-bonf-ctrl");
    assert!(rep_bonf.contains("Bonferroni") && rep_bonf.contains("Control column"), "{rep_bonf}");

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "sheet_id": "kw-dunn-ctrl", "source_sheet_id": "col-3", "kind": "kruskal_wallis", "multiplicity": "dunn_rank_sum", "control_column": 2 }),
    );
    let r_kw = rs(&session, "kw-dunn-ctrl");
    assert_eq!(r_kw.pairwise_comparisons.len(), 2);
    assert!(r_kw.pairwise_comparisons.iter().all(|p| p.group_b == 2));
    let rep_kw = rep_txt(session.document(), "kw-dunn-ctrl");
    assert!(rep_kw.contains("Control column") && rep_kw.contains("against the control group"), "{rep_kw}");

    let err = err_cmd(
        &mut session,
        "analysis.run",
        json!({ "sheet_id": "aov-bad-ctrl", "source_sheet_id": "col-3", "kind": "one_way_anova", "multiplicity": "tukey_hsd", "control_column": 0 }),
    );
    assert_eq!(err.code, ErrorCode::BadInput);

    for (sid, mult, control_factor, expected_pairs, expected_needle, expected_level) in
        [("fac-col-ctrl", "dunnett", 1, 4, "Control column-factor level", "Ctrl"), ("fac-row-ctrl", "sidak", 0, 3, "Control row-factor level", "R0")]
    {
        ok_cmd(
            &mut session,
            "analysis.run",
            json!({
                "sheet_id": sid,
                "source_sheet_id": "grp-2w",
                "kind": "two_way_anova",
                "multiplicity": mult,
                "control_column": 0,
                "control_factor": control_factor,
                "comparison_family_mode": "per_slice_families",
            }),
        );
        assert_eq!(rs(&session, sid).pairwise_comparisons.len(), expected_pairs, "{sid}");
        let rep = rep_txt(session.document(), sid);
        assert!(rep.contains(expected_needle) && rep.contains(expected_level), "{sid}:\n{rep}");
    }

    let mut conv_doc = session_with(
        "RemapNonDunnett",
        vec![xy_sheet("xy-cv", "XY", "X", &[1.0, 2.0, 3.0], &[("Y0", &[10.0, 20.0, 30.0]), ("Y1", &[12.0, 22.0, 32.0])])],
    )
    .document()
    .clone();
    conv_doc
        .add_result_sheet(
            ResultSheet::new(
                AnalysisSpec::new(
                    "res-mrow-ctrl",
                    "xy-cv",
                    AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
                        multiplicity: MultiplicitySpec { method: MultiplicityMethod::HolmSidak, control_column: Some(0), ..Default::default() },
                        ..Default::default()
                    }),
                )
                .unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
    let mut s_conv = Session::from_document(conv_doc);
    ok_cmd(&mut s_conv, "table.convertArchetype", json!({ "sheet_id": "xy-cv", "target_kind": "MultipleVariables", "allow_lossy": true }));
    if let AnalysisKind::MultipleRowTTests(spec) = &rs(&s_conv, "res-mrow-ctrl").analysis.kind {
        assert_eq!(spec.multiplicity.control_column, Some(1), "Y[0] shifted to MV col 1 past X");
    } else {
        panic!("expected MultipleRowTTests");
    }
}

#[test]
fn issue_76_engine_selected_pairs_commands_report_and_table_convert() {
    let mut session = session_with(
        "SelectedPairsEngine",
        vec![
            col_sheet(
                "col-4",
                "FourGroups",
                &[
                    ("Ctrl", &[10.0, 11.0, 9.5, 10.5]),
                    ("Low", &[13.0, 13.5, 12.5, 13.0]),
                    ("Mid", &[16.0, 16.5, 15.5, 16.0]),
                    ("High", &[22.0, 23.0, 21.5, 22.5]),
                ],
            ),
            grouped_rep_sheet(
                "grp-2w",
                "TwoWay",
                &["R0", "R1"],
                &[
                    ("C0", &[&[10.0, 11.0, 9.0], &[12.0, 13.0, 11.0]]),
                    ("C1", &[&[14.0, 15.0, 13.0], &[18.0, 19.0, 17.0]]),
                    ("C2", &[&[20.0, 21.0, 19.0], &[26.0, 27.0, 25.0]]),
                ],
            ),
        ],
    );

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "sheet_id": "aov-sel", "source_sheet_id": "col-4", "kind": "one_way_anova", "multiplicity": "sidak", "selected_pairs": [[0, 1], [0, 3]] }),
    );
    let r_sel = rs(&session, "aov-sel");
    assert_eq!(r_sel.pairwise_comparisons.len(), 2);
    assert_eq!((r_sel.pairwise_comparisons[0].group_a, r_sel.pairwise_comparisons[0].group_b), (0, 1));
    assert_eq!((r_sel.pairwise_comparisons[1].group_a, r_sel.pairwise_comparisons[1].group_b), (0, 3));
    let rep_sel = rep_txt(session.document(), "aov-sel");
    assert!(rep_sel.contains("2 selected pair(s)") && rep_sel.contains("Ctrl") && rep_sel.contains("High"), "{rep_sel}");

    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "aov-sel", "selected_pairs": [[1, 2]] }));
    assert_eq!(rs(&session, "aov-sel").pairwise_comparisons.len(), 1);
    ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "aov-sel", "selected_pairs": null }));
    assert_eq!(rs(&session, "aov-sel").pairwise_comparisons.len(), 6);

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "sheet_id": "kw-sel", "source_sheet_id": "col-4", "kind": "kruskal_wallis", "multiplicity": "dunn_rank_sum", "selected_pairs": [[0, 2], [2, 3]] }),
    );
    assert_eq!(rs(&session, "kw-sel").pairwise_comparisons.len(), 2);
    assert!(rep_txt(session.document(), "kw-sel").contains("2 selected pair(s)"));

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "fac-sel",
            "source_sheet_id": "grp-2w",
            "kind": "two_way_anova",
            "multiplicity": "bonferroni",
            "control_factor": 1,
            "comparison_family_mode": "per_slice_families",
            "selected_pairs": [[0, 1], [1, 2]],
        }),
    );
    assert_eq!(rs(&session, "fac-sel").pairwise_comparisons.len(), 4);
    assert!(rep_txt(session.document(), "fac-sel").contains("2 selected column-factor pair(s)"));

    for bad_params in [
        json!({ "sheet_id": "b1", "source_sheet_id": "col-4", "kind": "one_way_anova", "multiplicity": "bonferroni", "selected_pairs": [] }),
        json!({ "sheet_id": "b2", "source_sheet_id": "col-4", "kind": "one_way_anova", "multiplicity": "bonferroni", "selected_pairs": [[1, 1]] }),
        json!({ "sheet_id": "b3", "source_sheet_id": "col-4", "kind": "one_way_anova", "multiplicity": "bonferroni", "selected_pairs": [[0, 1], [1, 0]] }),
        json!({ "sheet_id": "b4", "source_sheet_id": "col-4", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 0, "selected_pairs": [[0, 1]] }),
        json!({ "sheet_id": "b5", "source_sheet_id": "col-4", "kind": "one_way_anova", "multiplicity": "tukey_hsd", "selected_pairs": [[0, 1]] }),
        json!({ "sheet_id": "b6", "source_sheet_id": "col-4", "kind": "multiple_row_t_tests", "multiplicity": "bonferroni", "selected_pairs": [[0, 1]] }),
    ] {
        assert_eq!(err_cmd(&mut session, "analysis.run", bad_params).code, ErrorCode::BadInput);
    }

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "sheet_id": "aov-cv", "source_sheet_id": "col-4", "kind": "one_way_anova", "multiplicity": "sidak", "selected_pairs": [[0, 2], [1, 3]] }),
    );
    ok_cmd(&mut session, "table.convertArchetype", json!({ "sheet_id": "col-4", "target_kind": "MultipleVariables", "allow_lossy": true }));
    if let AnalysisKind::OneWayAnova(spec) = &rs(&session, "aov-cv").analysis.kind {
        assert_eq!(spec.multiplicity.selected_pairs.as_deref(), Some(&[(0, 2), (1, 3)][..]));
    } else {
        panic!("expected OneWayAnova");
    }
}

// ---------------------------------------------------------------------------
// Significance stars, estimator/fallback accuracy, hooks & power descriptions
// ---------------------------------------------------------------------------

#[test]
fn alpha_aware_stars_and_legend() {
    let col2 = col_sheet("col-2", "TwoGroup", &[("Ctrl", &[10.0, 10.5, 11.0, 9.5, 10.2]), ("Treated", &[11.0, 11.5, 12.0, 10.5, 11.2])]);
    let col3p = col_sheet(
        "col-3p",
        "ThreeGroupP",
        &[("A", &[10.0, 11.0, 12.0, 9.0, 10.5]), ("B", &[10.9, 12.0, 12.8, 10.2, 11.5]), ("C", &[11.9, 13.0, 13.7, 11.3, 12.5])],
    );
    let mut session = session_with("Alpha Stars", vec![col2, col3p]);

    let mut spec_t = AnalysisSpec::new("res-t99", "col-2", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    spec_t.confidence_level = ConfidenceLevel::from_percent(99.0).unwrap();
    spec_t.show_significance_stars = true;
    let mut spec_aov = AnalysisSpec::new(
        "res-aov99",
        "col-3p",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, threshold: 0.01, ..Default::default() },
            ..Default::default()
        }),
    )
    .unwrap();
    spec_aov.confidence_level = ConfidenceLevel::from_percent(99.0).unwrap();
    spec_aov.show_significance_stars = true;
    run_cmds(&mut session, &[("analysis.run", json!({ "spec": spec_t })), ("analysis.run", json!({ "spec": spec_aov }))]);

    for id in ["res-t99", "res-aov99"] {
        let rep = rep_txt(session.document(), id);
        assert!(
            rep.contains("alpha = 0.01")
                && rep.contains("p <= alpha")
                && rep.contains("ns for p > 0.01, * for p <= 0.01, ** for p <= 0.002, *** for p <= 0.0002, **** for p <= 0.00002")
        );
    }
    let t_p = rs(&session, "res-t99").lookup_scalar("PValue", None).unwrap();
    let t_rep = rep_txt(session.document(), "res-t99");
    assert!(t_p > 0.01 && t_p < 0.05 && t_rep.contains("(ns)") && !t_rep.contains("(*)"));

    let p_val = rs(&session, "res-aov99").lookup_scalar("P value", None).unwrap();
    let aov_rep = rep_txt(session.document(), "res-aov99");
    assert!(
        p_val > 0.01
            && p_val < 0.05
            && aov_rep.contains("0.0309 (ns)")
            && !aov_rep.contains("0.0309 (*)")
            && aov_rep.contains("0.0097 (*)")
            && !aov_rep.contains("0.0097 (**)")
    );

    let mut boundary_doc = session.document().clone();
    let mut b_spec = AnalysisSpec::new("res-apa99", "col-2", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).unwrap();
    b_spec.confidence_level = ConfidenceLevel::from_percent(99.0).unwrap();
    b_spec.p_value_format = PValueFormat::Apa;
    b_spec.show_significance_stars = true;
    let mut b_res = ResultSheet::new(b_spec).unwrap();
    b_res.status = ResultStatus::UpToDate;
    b_res.tabs.push(ResultTab {
        id: String::from("b-tab"),
        title: String::from("Boundary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("P value")],
        row_labels: vec![String::from("Exact boundary"), String::from("Above alpha")],
        rows: vec![
            vec![ResultCell::PValue { raw: 0.01, formatted: String::from(".010"), stars: String::from("ns") }],
            vec![ResultCell::PValue { raw: 0.0369, formatted: String::from(".037"), stars: String::from("*") }],
        ],
        footnotes: Vec::new(),
    });
    boundary_doc.add_result_sheet(b_res).unwrap();
    let b_rep = rep_txt(&boundary_doc, "res-apa99");
    assert!(!b_rep.contains("****") && b_rep.contains(".010 (*)") && b_rep.contains(".037 (ns)"));
}

#[test]
fn factorial_rm_estimator_and_effect_sizes() {
    let grp = grouped_rep_sheet(
        "grp-rm",
        "Rm2Way",
        &["Pre", "Post"],
        &[
            ("T0", &[&[10.0, 10.5, 11.0], &[13.0, 13.5, 14.0]]),
            ("T1", &[&[12.0, 12.5, 13.0], &[15.0, 15.5, 16.0]]),
            ("T2", &[&[14.0, 14.5, 15.0], &[17.0, 17.5, 18.0]]),
        ],
    );
    let mut session = session_with("Factorial RM Estimator", vec![grp]);

    let rm_spec = AnalysisSpec::new(
        "res-rm-complete",
        "grp-rm",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            fit_reml_on_missing: true,
            compute_effect_sizes: true,
            ..Default::default()
        }),
    )
    .unwrap();
    let un_spec = AnalysisSpec::new(
        "res-rm-un",
        "grp-rm",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::ColumnFactorMatched,
            residual_covariance: ResidualCovariance::Unstructured,
            compute_effect_sizes: true,
            ..Default::default()
        }),
    )
    .unwrap();
    run_cmds(&mut session, &[("analysis.run", json!({ "spec": rm_spec })), ("analysis.run", json!({ "spec": un_spec }))]);

    let rep_c = rep_txt(session.document(), "res-rm-complete");
    assert!(
        rep_c.contains("classical balanced repeated-measures ANOVA (OLS)")
            && !rep_c.contains("REML")
            && rep_c.contains("Partial eta-squared and eta-squared effect sizes were calculated")
            && !rep_c.contains("omega-squared")
    );

    let rep_u = rep_txt(session.document(), "res-rm-un");
    assert!(
        rep_u.contains("unstructured residual covariance matrix")
            && rep_u.contains("Partial eta-squared effect sizes were calculated")
            && !rep_u.contains("Partial eta-squared and eta-squared")
            && !rep_u.contains("omega-squared")
    );

    ok_cmd(&mut session, "table.clearCells", json!({ "sheet_id": "grp-rm", "cells": [{ "row": 0, "col": 1, "subcol": 2 }] }));
    let rep_r = rep_txt(session.document(), "res-rm-complete");
    assert!(
        rep_r.contains("compound-symmetry")
            && rep_r.contains("REML")
            && !rep_r.contains("classical balanced")
            && rep_r.contains("Partial eta-squared effect sizes were calculated")
            && !rep_r.contains("Partial eta-squared and eta-squared")
            && !rep_r.contains("omega-squared")
    );

    ok_cmd(
        &mut session,
        "analysis.run",
        json!({
            "sheet_id": "res-rm-ar1",
            "source_sheet_id": "grp-rm",
            "kind": "two_way_anova",
            "repeated_measures": "column",
            "residual_covariance": "ar1",
            "compute_effect_sizes": true
        }),
    );
    let rep_ar1 = rep_txt(session.document(), "res-rm-ar1");
    assert!(
        rep_ar1.contains("AR(1)")
            && rep_ar1.contains("REML")
            && rep_ar1.contains("Partial eta-squared effect sizes were calculated")
            && !rep_ar1.contains("Partial eta-squared and eta-squared")
    );
}

#[test]
fn power_analysis_effective_info_values_and_spec_description() {
    let text = describe_power_analysis_spec(&PowerAnalysisSpec {
        family: PowerTestFamily::Correlation,
        solve_target: PowerSolveTarget::DetectableEffect,
        tail_mode: PowerTailMode::TwoSided,
        alpha: 0.05,
        target_power: Some(0.85),
        sample_size: Some(64.0),
        effect: PowerEffectSpec::Unspecified,
        ..PowerAnalysisSpec::default()
    });
    assert!(text.contains("minimum detectable effect") && text.contains("Pearson correlation") && text.contains("0.85"));
    assert_clean_room_prose(&text);

    let mut doc = ProjectDocument::new("Power Info Effective").unwrap();
    doc.add_data_sheet(three_group_column_sheet("col-src").unwrap()).unwrap();
    doc.add_info_sheet(InfoSheet::new_preseeded("info-pwr", "Power Constants").unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    let p_spec = PowerAnalysisSpec {
        family: PowerTestFamily::TwoSampleUnpairedT,
        solve_target: PowerSolveTarget::SampleSize,
        tail_mode: PowerTailMode::TwoSided,
        alpha: 0.05,
        target_power: Some(0.80),
        effect: PowerEffectSpec::Standardized(0.5),
        info_sheet_id: Some(SheetId::new("info-pwr")),
        ..PowerAnalysisSpec::default()
    };
    run_cmds(
        &mut session,
        &[
            ("info.setConstant", json!({ "sheet_id": "info-pwr", "name": "Alpha", "value": 0.01, "kind": "number" })),
            ("info.setConstant", json!({ "sheet_id": "info-pwr", "name": "Target Power", "value": 0.95, "kind": "number" })),
            ("info.setConstant", json!({ "sheet_id": "info-pwr", "name": "Effect Size", "value": 0.5, "kind": "number" })),
            ("analysis.run", json!({ "source_sheet_id": "col-src", "sheet_id": "res-pwr-info", "kind": { "PowerAnalysis": p_spec } })),
        ],
    );
    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        let rep = generate_methods_report(session.document(), &SheetId::new("res-pwr-info"), fmt).unwrap();
        assert!(
            rep.contains("0.01")
                && rep.contains("target power = 0.95")
                && !rep.contains("alpha = 0.05")
                && !rep.contains("target power = 0.8")
                && !rep.contains("confidence intervals and exact P values"),
            "unexpected power report ({fmt:?}):\n{rep}"
        );
    }
}

#[test]
fn power_analysis_design_analysis_methods_report_and_engine_wiring() {
    let mut doc = ProjectDocument::new("Power Design Analysis").unwrap();
    doc.add_data_sheet(three_group_column_sheet("col-src").unwrap()).unwrap();
    let mut session = Session::from_document(doc);

    run_cmds(
        &mut session,
        &[(
            "analysis.run",
            json!({
                "source_sheet_id": "col-src",
                "sheet_id": "res-pwr-da",
                "kind": "power",
                "family": "TwoSampleUnpairedT",
                "solve_target": "Power",
                "sample_size": 20.0,
                "effect_size": 0.5,
                "assumed_true_effect": 0.25,
                "assumed_true_effect_range": [0.1, 0.5],
                "assumed_effect_source": "External pilot meta-analysis"
            }),
        )],
    );

    let res = session.document().result_sheet(&SheetId::new("res-pwr-da")).unwrap();
    assert!(res.lookup_scalar("TypeSErrorRate", None).is_some());
    assert!(res.lookup_scalar("ExaggerationRatio", None).is_some());
    assert!(res.tabs.iter().any(|t| t.id == "design-analysis-range"));
    assert!(res.tabs.iter().any(|t| t.id == "design-analysis-curve"));

    let rep = generate_methods_report(session.document(), &SheetId::new("res-pwr-da"), ReportFormat::PlainText).unwrap();
    assert!(rep.contains("External pilot meta-analysis"), "missing source:\n{rep}");
    assert!(rep.contains("if the true difference is 0.25"), "missing required sentence form:\n{rep}");
    assert!(rep.contains("a significant result would have the wrong sign with probability"), "missing Type S prose:\n{rep}");
    assert!(rep.contains("and would overstate the difference by about"), "missing exaggeration prose:\n{rep}");
    assert!(rep.contains("on average"), "missing 'on average':\n{rep}");
    assert_clean_room_prose(&rep);

    // D = 0 reports undefined Type S & exaggeration cleanly.
    let zero_text = describe_power_analysis_spec(&PowerAnalysisSpec {
        family: PowerTestFamily::TwoSampleUnpairedT,
        solve_target: PowerSolveTarget::Power,
        sample_size: Some(20.0),
        effect: PowerEffectSpec::Standardized(0.5),
        assumed_true_effect: Some(0.0),
        assumed_effect_source: Some(String::from("Null hypothesis check")),
        ..PowerAnalysisSpec::default()
    });
    assert!(zero_text.contains("Null hypothesis check"));
    assert!(zero_text.contains("undefined"));

    // Inverted assumed_true_effect_range rejected cleanly via engine command.
    let bad = session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "col-src",
            "sheet_id": "res-pwr-bad",
            "kind": "power",
            "family": "TwoSampleUnpairedT",
            "solve_target": "Power",
            "sample_size": 20.0,
            "effect_size": 0.5,
            "assumed_true_effect_range": [0.5, 0.1]
        }),
    );
    assert!(bad.is_err());
}

#[test]
fn mi_clamping_nonlinear_rules_pb_deming_and_power_dirty_fallback() {
    let xy = xy_sheet(
        "xy-pb",
        "PB",
        "X",
        &[10.0, 20.0, 30.0, 40.0, 50.0, 60.0],
        &[("Method A", &[13.0, 24.0, 35.0, 46.0, 57.0, 68.0]), ("Method B", &[8.5, 18.0, 27.5, 37.0, 46.5, 56.0])],
    );
    let mut session = session_with("MI Rules PB", vec![xy]);
    ok_cmd(
        &mut session,
        "analysis.run",
        json!({ "spec": AnalysisSpec::new("res-pb", "xy-pb", AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 })).unwrap() }),
    );
    let pb_rep = rep_txt(session.document(), "res-pb");
    assert!(pb_rep.contains("against the fitted regression line") && !pb_rep.contains("against the identity line"));

    let mut synth_doc = session.document().clone();
    let mut mi_res = ResultSheet::new(
        AnalysisSpec::new(
            "res-mi-clamp",
            "xy-pb",
            AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
                imputations_m: 1,
                max_iters: 0,
                seed: 7,
                response_column: None,
                predictor_columns: Vec::new(),
            }),
        )
        .unwrap(),
    )
    .unwrap();
    mi_res.status = ResultStatus::UpToDate;
    mi_res.scalars.push(ResultScalarEntry { key: String::from("Imputations (m)"), data_set_index: None, value: 2.0, units: None });
    mi_res.scalars.push(ResultScalarEntry { key: String::from("Max iterations"), data_set_index: None, value: 1.0, units: None });
    synth_doc.add_result_sheet(mi_res).unwrap();
    let mi_rep = rep_txt(&synth_doc, "res-mi-clamp");
    assert!(mi_rep.contains("m = 2 imputed datasets, max_iters = 1") && mi_rep.contains("clamped from requested m = 1, max_iters = 0"));

    let const_rule = |name: &str, v: f64| ParameterRule {
        name: name.to_owned(),
        scope: ParameterScope::Constant(v),
        initial_override: None,
        lower_bound: None,
        upper_bound: None,
    };
    let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl.parameter_rules = vec![const_rule("EC50", 1e-7), const_rule("hillslope", 1.0), const_rule("HillSlope", 2.0)];
    let mut nl_res = ResultSheet::new(AnalysisSpec::new("res-nl-legacy", "xy-pb", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap()).unwrap();
    nl_res.status = ResultStatus::UpToDate;
    synth_doc.add_result_sheet(nl_res).unwrap();
    let nl_rep = rep_txt(&synth_doc, "res-nl-legacy");
    assert!(
        nl_rep.contains("Fixed parameters (a priori):") && nl_rep.contains("HillSlope: fixed constant 1") && !nl_rep.contains("fixed constant 2")
    );
    assert!(!nl_rep.contains("Box-constrained parameter estimation:") && !nl_rep.contains("1e-7"));
    assert!(nl_rep.contains("Ignored 1 unrecognized and 1 superseded duplicate parameter rule(s)"));

    let mut dsl_nl = NonlinearFitSpec::new("custom_hill");
    dsl_nl.custom_dsl = Some(String::from("Y = Top * X / (Kd + X)"));
    dsl_nl.parameter_rules = vec![const_rule("kd", 5.0), const_rule("BogusParam", 9.0)];
    let mut dsl_res =
        ResultSheet::new(AnalysisSpec::new("res-dsl-rules", "xy-pb", AnalysisKind::NonlinearRegression(Box::new(dsl_nl))).unwrap()).unwrap();
    dsl_res.status = ResultStatus::UpToDate;
    synth_doc.add_result_sheet(dsl_res).unwrap();
    let dsl_rep = rep_txt(&synth_doc, "res-dsl-rules");
    assert!(dsl_rep.contains("Fixed parameters (a priori):") && dsl_rep.contains("Kd: fixed constant 5") && !dsl_rep.contains("BogusParam"));
    assert!(dsl_rep.contains("Ignored 1 unrecognized and 0 superseded duplicate"));

    assert_eq!(generate_methods_report(&synth_doc, &SheetId::new("missing-res"), ReportFormat::PlainText).unwrap_err().code, ErrorCode::NotFound);

    let mut s_pwr = Session::new();
    ok_cmd(&mut s_pwr, "sheet.createData", json!({ "sheet_id": "col-1", "kind": "column", "cols": 2, "rows": 2, "auto_info": true }));
    let info_id = s_pwr.document().data_sheet(&SheetId::new("col-1")).unwrap().info_sheet_id.clone().unwrap();
    run_cmds(
        &mut s_pwr,
        &[
            ("info.setConstant", json!({ "sheet_id": info_id.as_str(), "name": "Alpha", "value": 0.05 })),
            ("info.setConstant", json!({ "sheet_id": info_id.as_str(), "name": "N per group", "value": 25.0 })),
            (
                "stats.run",
                json!({ "sheet_id": "pwr-1", "source_sheet_id": "col-1", "kind": "power", "solve_target": "Power", "info_sheet_id": info_id.as_str(), "sample_size": 10, "effect_size": 0.8 }),
            ),
        ],
    );
    let mut dirty_doc = s_pwr.document().clone();
    dirty_doc.result_sheet_mut(&SheetId::new("pwr-1")).unwrap().status = ResultStatus::Dirty;
    assert!(rep_txt(&dirty_doc, "pwr-1").contains("25"));
    ok_cmd(&mut s_pwr, "info.setConstant", json!({ "sheet_id": info_id.as_str(), "name": "Alpha", "value": 1.5 }));
    assert!(matches!(rs(&s_pwr, "pwr-1").status, ResultStatus::Failed { .. }));

    let mut s_dem = session_with("Dem", vec![xy_sheet("xy-1", "D", "X", &[2.0, 4.0, 6.0, 8.0, 10.0], &[("A", &[5.1, 8.9, 13.2, 16.8, 21.1])])]);
    ok_cmd(
        &mut s_dem,
        "fit.run",
        json!({ "sheet_id": "dem-1", "source_sheet_id": "xy-1", "kind": "deming", "extend_line_to_x_intercept": true, "plot_x_min": 0.0, "plot_x_max": 25.0 }),
    );
    let dem_rep = rep_txt(s_dem.document(), "dem-1");
    assert!(dem_rep.contains("X-intercept") && dem_rep.contains("25"), "{dem_rep}");
}

#[test]
fn bland_altman_xy_x_vs_y0_methods_report_labels() {
    let mut session = session_with(
        "BA XY Report",
        vec![
            build_xy_sheet("xy-1", "Reference", &["Assay"]),
            build_xy_sheet("xy-2", "Reference", &["AssayA", "AssayB"]),
            build_xy_sheet("xy-blank", "   ", &["  "]),
        ],
    );
    for (id, src, mode) in
        [("ba-1", "xy-1", None), ("ba-2-xy", "xy-2", Some(true)), ("ba-2-yy", "xy-2", Some(false)), ("ba-blank", "xy-blank", Some(true))]
    {
        let spec = AnalysisSpec::new(
            id,
            src,
            AnalysisKind::BlandAltman(BlandAltmanSpec { column_a: 0, column_b: 1, percent_difference: false, xy_compare_x_vs_y: mode }),
        )
        .unwrap();
        ok_cmd(&mut session, "analysis.run", json!({ "spec": spec }));
    }
    assert_eq!(rs(&session, "ba-1").tabs[0].column_headers, vec!["Reference vs. Assay"]);
    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        let rep = generate_methods_report(session.document(), &SheetId::new("ba-1"), fmt).unwrap();
        assert!(rep.contains("Reference") && rep.contains("Assay") && !rep.contains("Column 2"));
    }
    let rep2 = rep_txt(session.document(), "ba-2-xy");
    assert!(rep2.contains("Method agreement between Reference and AssayA") && !rep2.contains("Method agreement between AssayA"));
    assert!(rep_txt(session.document(), "ba-2-yy").contains("Method agreement between AssayA and AssayB"));
    assert!(rep_txt(session.document(), "ba-blank").contains("Method agreement between X and Column 1"));
}

#[test]
fn hook_sources_format_without_debug_prose() {
    let mut doc = ProjectDocument::new("Hook Formatting").unwrap();
    let mut info1 = InfoSheet::new_preseeded("info-1", "Assay Info").unwrap();
    info1.set_constant("IC50", ConstantValue::Number(5.0), None).unwrap();
    info1.set_constant("Top", ConstantValue::Number(100.0), None).unwrap();
    info1.linked_data_sheets.push(SheetId::new("xy-1"));
    doc.add_info_sheet(info1).unwrap();
    let mut xy = build_xy_sheet("xy-1", "Dose", &["10.0"]);
    xy.info_sheet_id = Some(SheetId::new("info-1"));
    doc.add_data_sheet(xy).unwrap();

    let mut lin_res =
        ResultSheet::new(AnalysisSpec::new("lin-1", "xy-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap()).unwrap();
    lin_res.status = ResultStatus::UpToDate;
    doc.add_result_sheet(lin_res).unwrap();

    let hook_rule = |name: &str, h: HookSource| ParameterRule {
        name: name.to_owned(),
        scope: ParameterScope::HookedConstant(h),
        lower_bound: None,
        upper_bound: None,
        initial_override: None,
    };
    let mut nl_fit = NonlinearFitSpec::new("four_pl");
    nl_fit.parameter_rules = vec![
        hook_rule("IC50", HookSource::InfoConstant { info_sheet_id: Some(SheetId::new("info-1")), constant_name: String::from("IC50") }),
        hook_rule("Top", HookSource::InfoConstant { info_sheet_id: None, constant_name: String::from("Top") }),
        hook_rule("Bottom", HookSource::ColumnTitleValue { data_sheet_id: SheetId::new("xy-1"), data_set_index: 0 }),
    ];
    let mut nl_res = ResultSheet::new(AnalysisSpec::new("fit-hook", "xy-1", AnalysisKind::NonlinearRegression(Box::new(nl_fit))).unwrap()).unwrap();
    nl_res.status = ResultStatus::UpToDate;
    doc.add_result_sheet(nl_res).unwrap();

    let mut norm_res = ResultSheet::new(
        AnalysisSpec::new(
            "norm-hook",
            "xy-1",
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::Hooked(HookSource::ResultScalar {
                    result_sheet_id: SheetId::new("lin-1"),
                    parameter_key: String::from("Slope"),
                    data_set_index: Some(0),
                }),
                hundred_anchor: NormalizeAnchor::Hooked(HookSource::ResultScalar {
                    result_sheet_id: SheetId::new("lin-1"),
                    parameter_key: String::from("YIntercept"),
                    data_set_index: None,
                }),
                output_percent: true,
                per_data_set: false,
            }),
        )
        .unwrap(),
    )
    .unwrap();
    norm_res.status = ResultStatus::UpToDate;
    doc.add_result_sheet(norm_res).unwrap();

    for res_id in ["fit-hook", "norm-hook"] {
        for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
            let report = generate_methods_report(&doc, &SheetId::new(res_id), fmt).unwrap();
            assert!(["InfoConstant", "ResultScalar", "ColumnTitleValue", "SheetId(", "Some("].iter().all(|t| !report.contains(t)));
        }
    }
    let nl_plain = rep_txt(&doc, "fit-hook");
    assert!(
        nl_plain.contains("info constant 'IC50' on sheet 'info-1'")
            && nl_plain.contains("info constant 'Top' on paired info sheet")
            && nl_plain.contains("column 1 title on sheet 'xy-1'")
    );
    let norm_plain = rep_txt(&doc, "norm-hook");
    assert!(norm_plain.contains("fitted scalar 'Slope' (dataset 1) from 'lin-1'") && norm_plain.contains("fitted scalar 'YIntercept' from 'lin-1'"));
}

#[test]
fn report_accuracy_coercions_latex_safety_and_exclusion_audit_parity() {
    let two_group = col_sheet("col-2g", "TwoGroup", &[("Ctrl", &[10.0, 11.2, 9.8, 10.5, 11.0]), ("Drug", &[15.2, 16.0, 14.8, 17.1, 15.9])]);
    let three_group = col_sheet_hint(
        "col-3g",
        "ThreeGroup",
        ColumnDesignHint::PairedRepeatedMeasures,
        &[("Baseline", &[10.0, 11.0, 12.0, 13.0, 14.0]), ("Low", &[14.0, 15.1, 16.2, 17.3, 18.4]), ("High", &[22.0, 23.2, 24.4, 25.6, 26.8])],
    );
    let mut session = session_with(
        "Methods Accuracy",
        vec![
            two_group,
            three_group,
            contingency_sheet("cont-3x3", "3x3 Table", &[], &[], &[&[5.0, 6.0, 7.0], &[8.0, 9.0, 10.0], &[11.0, 12.0, 13.0]]),
            pow_sheet("pow-1", "Parts", &[], &[20.0, 30.0, 50.0]),
            xy_sheet("xy-tr", "Dose", "X", &[1.0, 2.0, 3.0, 4.0], &[("Y", &[20.0, 30.0, 40.0, 50.0])]),
        ],
    );

    let mut tmp_doc = session.document().clone();
    let mut ba_spec = AnalysisSpec::new("res-ba", "col-2g", AnalysisKind::BlandAltman(BlandAltmanSpec::default())).unwrap();
    ba_spec.confidence_level = ConfidenceLevel::from_percent(99.0).unwrap();
    for spec in [
        AnalysisSpec::new(
            "res-ks",
            "col-2g",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                method: TwoGroupMethod::KolmogorovSmirnov,
                two_tailed: false,
                ..TwoGroupSpec::default()
            }),
        )
        .unwrap(),
        AnalysisSpec::new(
            "res-mw",
            "col-2g",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, ..TwoGroupSpec::default() }),
        )
        .unwrap(),
        ba_spec,
        AnalysisSpec::new(
            "res-c3",
            "cont-3x3",
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::FisherExact,
                compute_odds_and_risk_ratios: true,
                compute_sensitivity_specificity: true,
                ..Default::default()
            }),
        )
        .unwrap(),
        AnalysisSpec::new(
            "res-pow",
            "pow-1",
            AnalysisKind::Contingency(ContingencySpec {
                method: ContingencyMethod::PearsonChiSquare { yates_continuity: false },
                compute_odds_and_risk_ratios: true,
                ..Default::default()
            }),
        )
        .unwrap(),
    ] {
        tmp_doc.add_result_sheet(ResultSheet::new(spec).unwrap()).unwrap();
    }
    for (id, have, omit) in [
        ("res-ks", &["two-tailed"][..], &["Cohen's d", "verbatim without numerical rounding overrides"][..]),
        ("res-mw", &[], &["Cohen's d"]),
        ("res-ba", &["99% limits of agreement"], &["95% limits"]),
        ("res-c3", &[], &["E >= 5", "odds ratio", "Diagnostic accuracy"]),
        ("res-pow", &["goodness-of-fit"], &["odds ratio"]),
    ] {
        assert_report_contains(&tmp_doc, id, ReportFormat::PlainText, have, omit);
    }

    run_wire_as_typed(
        &mut session,
        &[
            ("stats.run", json!({ "source_sheet_id": "col-3g", "sheet_id": "kw-tuk", "kind": "kruskal_wallis", "multiplicity": "tukey" })),
            ("stats.run", json!({ "source_sheet_id": "col-3g", "sheet_id": "bf-tuk", "kind": "welch_anova", "multiplicity": "tukey" })),
            ("stats.run", json!({ "source_sheet_id": "col-3g", "sheet_id": "fr-tuk", "kind": "friedman", "multiplicity": "tukey" })),
            (
                "transform.run",
                json!({ "source_sheet_id": "xy-tr", "sheet_id": "tr-xy", "kind": "math", "x_transform": "ln", "y_transform": "log10" }),
            ),
        ],
    );
    for (id, have, omit) in [
        ("kw-tuk", &["Dunn's nonparametric rank-sum", "Bonferroni"][..], &["Tukey"][..]),
        ("bf-tuk", &["Games-Howell"], &["Tukey", "eta-squared"]),
        ("fr-tuk", &["Post-hoc pairwise comparisons were not computed"], &["Tukey"]),
        ("tr-xy", &["X: ln(X); Y: log10(Y)"], &[]),
    ] {
        assert_report_contains(session.document(), id, ReportFormat::PlainText, have, omit);
    }

    let mut tex_doc = session.document().clone();
    tex_doc.data_sheet_mut(&SheetId::new("xy-tr")).unwrap().exclusion_notes.push(CellExclusionNote {
        coord: CellCoord::new(0, 0, 0),
        reason_tag: "orphan".into(),
        note: "cleared previously".into(),
        timestamp_utc: "2026-11-16T00:00:00Z".into(),
    });
    let mut nfit = NonlinearFitSpec::new("custom_dsl");
    nfit.custom_dsl = Some("Y = a_1 & α\n+ b".into());
    let mut fit_res = ResultSheet::new(AnalysisSpec::new("res-tex", "xy-tr", AnalysisKind::NonlinearRegression(Box::new(nfit))).unwrap()).unwrap();
    fit_res.tabs.push(ResultTab {
        id: "t1".into(),
        title: "Params".into(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec!["Value".into()],
        row_labels: vec!["[Agonist]".into()],
        rows: vec![vec![ResultCell::Number { value: 1.25, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    tex_doc.add_result_sheet(fit_res).unwrap();
    assert_report_contains(
        &tex_doc,
        "res-tex",
        ReportFormat::Latex,
        &["{[}Agonist]", " \\\\\n\\hline", "\\mbox{"],
        &["\\\\\\relax", "(1 with recorded audit justification note"],
    );

    let mut xy_aud = XyTable::new(SubcolumnMode::RawReplicates(1), 1, 2).unwrap();
    xy_aud.x_cells[0][0] = Cell { value: curvebook_doc::CellValue::Number(1.0), excluded: true };
    xy_aud.data_sets[0].cells[0][0] = Cell::number(2.0);
    let mut srv_aud = SurvivalTable::new(1, 2).unwrap();
    srv_aud.times[1] = Cell { value: curvebook_doc::CellValue::Number(5.0), excluded: true };
    srv_aud.cohorts[0].cells[0][0] = Cell::number(1.0);
    srv_aud.cohorts[0].cells[1][0] = Cell::number(1.0);
    let mut aud_sess = session_with(
        "AuditParity",
        vec![
            DataSheet::new("xy-aud", "XY Audit", TableArchetype::Xy(xy_aud)).unwrap(),
            DataSheet::new("srv-aud", "Surv Audit", TableArchetype::Survival(srv_aud)).unwrap(),
        ],
    );
    let xy_rep = ok_cmd(&mut aud_sess, "table.exclusionAuditReport", json!({ "sheet_id": "xy-aud" }));
    assert_eq!((xy_rep.payload["total_excluded"].as_u64(), xy_rep.payload["exclusions"][0]["target"].as_str()), (Some(1), Some("x")));
    assert_eq!(ok_cmd(&mut aud_sess, "table.exclusionAuditReport", json!({})).payload["total_excluded"], 2);
}

#[test]
fn statistical_fallback_and_scope_disclosure_accuracy() {
    let grp_fac = grouped_rep_sheet(
        "grp-vc3",
        "FactorialVC3",
        &["R0", "R1"],
        &[("C0", &[&[10.0, 11.0, 12.0], &[13.0, 14.0, 15.0]]), ("C1", &[&[16.0, 17.0, 18.0], &[20.0, 21.0, 22.0]])],
    );
    let mut s_vc3 = session_with("VC3", vec![rm_three_group_column_sheet("rm-vc3").unwrap(), grp_fac]);
    for (sid, mult) in [("rm-tuk", MultiplicityMethod::TukeyHsd), ("rm-dun", MultiplicityMethod::Dunnett { control_column: 0 })] {
        run_analysis(
            &mut s_vc3,
            sid,
            "rm-vc3",
            AnalysisKind::OneWayAnova(OneWayAnovaSpec {
                method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: true },
                multiplicity: MultiplicitySpec { method: mult, ..Default::default() },
                ..Default::default()
            }),
        );
        assert_report_contains(
            s_vc3.document(),
            sid,
            ReportFormat::PlainText,
            &["Without assuming sphericity, matched-pair difference t contrasts (df = n - 1) were used"],
            &[],
        );
    }
    for (sid, fspec, forbidden) in [
        (
            "fac-none",
            FactorialAnovaSpec {
                repeated_measures: RepeatedMeasuresDesign::None,
                sphericity_correction: RmSphericityCorrection::GreenhouseGeisser,
                reml_zero_variance_policy: RemlZeroVariancePolicy::DropZeroRandomTerm,
                ..Default::default()
            },
            &["Greenhouse-Geisser", "REML were dropped"][..],
        ),
        (
            "fac-reml",
            FactorialAnovaSpec {
                repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
                mixed_effects_reml: true,
                sphericity_correction: RmSphericityCorrection::HuynhFeldt,
                ..Default::default()
            },
            &["Huynh-Feldt"],
        ),
        (
            "fac-ols",
            FactorialAnovaSpec {
                repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
                mixed_effects_reml: false,
                fit_reml_on_missing: false,
                reml_zero_variance_policy: RemlZeroVariancePolicy::DropZeroRandomTerm,
                ..Default::default()
            },
            &["REML were dropped"],
        ),
    ] {
        run_analysis(&mut s_vc3, sid, "grp-vc3", AnalysisKind::FactorialAnova(fspec));
        assert_report_contains(s_vc3.document(), sid, ReportFormat::PlainText, &[], forbidden);
    }

    let glm_rows =
        [(0.0, 1.0, 2.0), (0.0, 2.0, 1.0), (1.0, 3.0, 3.0), (0.0, 4.0, 2.0), (1.0, 5.0, 5.0), (0.0, 6.0, 4.0), (1.0, 7.0, 6.0), (1.0, 8.0, 5.0)];
    let mv_glm = mv_sheet(
        "mv-glm",
        "MV GLM",
        &[],
        &[
            ("Y", None, &glm_rows.iter().map(|r| Cell::number(r.0)).collect::<Vec<_>>()),
            ("X1", None, &glm_rows.iter().map(|r| Cell::number(r.1)).collect::<Vec<_>>()),
            ("X2", None, &glm_rows.iter().map(|r| Cell::number(r.2)).collect::<Vec<_>>()),
        ],
    );
    let mut s_glm = session_with("W3-1 GLM", vec![mv_glm]);
    for (sid, family, disp, expect_prof, expect_text) in [
        ("glm-lin", GlmFamily::Linear, GlmDispersionMode::Canonical, false, "Student-t intervals"),
        ("glm-rob", GlmFamily::Logistic, GlmDispersionMode::RobustSandwich, false, "asymptotic Wald intervals"),
        ("glm-can", GlmFamily::Logistic, GlmDispersionMode::Canonical, true, "Venzon-Moolgavkar profile likelihood"),
        ("glm-nb", GlmFamily::NegativeBinomial, GlmDispersionMode::Canonical, true, "Negative Binomial (NB2)"),
    ] {
        run_analysis(
            &mut s_glm,
            sid,
            "mv-glm",
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family,
                dispersion_mode: disp,
                ci_method: RegressionCiMethod::ProfileLikelihood,
                response_column: 0,
                predictor_columns: vec![1],
                ..Default::default()
            }),
        );
        let rep = rep_txt(s_glm.document(), sid);
        assert!(rep.contains(expect_text) && rep.contains("Venzon-Moolgavkar") == expect_prof, "{sid}:\n{rep}");
    }

    let grp_mr = grouped_rep_sheet(
        "grp-mr",
        "MR",
        &["GeneA", "GeneB"],
        &[("Ctrl", &[&[10.0, 12.0, 11.0], &[20.0, 22.0, 21.0]]), ("Drug", &[&[20.0, 25.0, 23.0], &[40.0, 46.0, 43.0]])],
    );
    let mut s_mr = session_with("W3-2", vec![grp_mr]);
    run_analysis(
        &mut s_mr,
        "mr-ratio",
        "grp-mr",
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            nonparametric: false,
            lognormal_mode: LognormalRowTestMode::RatioPaired,
            ..Default::default()
        }),
    );
    let rep_mr =
        generate_methods_report_with_scope(s_mr.document(), &SheetId::new("mr-ratio"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(rep_mr.contains("ratio paired t-tests") && !rep_mr.contains("Wilcoxon") && !rep_mr.contains("Mann-Whitney"), "{rep_mr}");

    let mut ds_3col = three_group_column_sheet("col-ex").unwrap();
    if let TableArchetype::Column(col) = &mut ds_3col.archetype {
        col.data_sets[2].cells[0][0] = Cell::excluded_number(999.0);
        col.data_sets[2].cells[1][0] = Cell::excluded_number(888.0);
    }
    ds_3col.exclusion_notes.push(CellExclusionNote {
        coord: CellCoord::new(0, 2, 0),
        reason_tag: "outlier".into(),
        note: "excluded".into(),
        timestamp_utc: "2026-11-28T00:00:00Z".into(),
    });
    let mut s_ex = session_with("R19a-3", vec![ds_3col]);
    let mut aov_sel = AnalysisSpec::new("aov-01", "col-ex", AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    aov_sel.selected_data_sets = vec![0, 1];
    run_spec(&mut s_ex, aov_sel);
    assert_report_contains(
        s_ex.document(),
        "aov-01",
        ReportFormat::PlainText,
        &["0 cells masked as excluded prior to analysis."],
        &["2 observation(s)"],
    );
    let rep_ex_m =
        generate_methods_report_with_scope(s_ex.document(), &SheetId::new("aov-01"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(rep_ex_m.contains("No observations were manually excluded prior to analysis.") && !rep_ex_m.contains("2 observation(s)"));
    run_analysis(&mut s_ex, "tg-01", "col-ex", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()));
    assert_report_contains(s_ex.document(), "tg-01", ReportFormat::PlainText, &["0 cells masked as excluded prior to analysis."], &[]);

    let mut s_freq = session_with(
        "W3-6",
        vec![
            col_sheet("col-const", "Const", &[("X", &[5.0, 5.0, 5.0, 5.0])]),
            col_sheet("col-iqr0", "IQR0", &[("X", &[1.0, 2.0, 2.0, 2.0, 2.0, 3.0])]),
        ],
    );
    run_analysis(
        &mut s_freq,
        "freq-const",
        "col-const",
        AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec { binning_rule: FrequencyBinningRule::AutoScott, ..Default::default() }),
    );
    assert_report_contains(s_freq.document(), "freq-const", ReportFormat::PlainText, &["single unit-width bin"], &["Scott's normal-reference rule"]);
    run_analysis(
        &mut s_freq,
        "freq-iqr0",
        "col-iqr0",
        AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec {
            binning_rule: FrequencyBinningRule::AutoFreedmanDiaconis,
            ..Default::default()
        }),
    );
    assert_report_contains(s_freq.document(), "freq-iqr0", ReportFormat::PlainText, &["Scott's normal-reference rule", "fallback"], &[]);

    let (big_a, big_b, big_c): (Vec<f64>, Vec<f64>, Vec<f64>) =
        ((1..=15).map(f64::from).collect(), (16..=30).map(f64::from).collect(), (31..=45).map(f64::from).collect());
    let mut s_kw = session_with(
        "W3-7",
        vec![
            col_sheet("kw-sm", "Small", &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0]), ("C", &[7.0, 8.0, 9.0])]),
            col_sheet("kw-lg", "Large", &[("A", &big_a), ("B", &big_b), ("C", &big_c)]),
        ],
    );
    for (sid, src, expected) in [
        ("kw-res-sm", "kw-sm", "exact conditional permutation P values"),
        ("kw-res-lg", "kw-lg", "asymptotic chi-square(k - 1) P-value approximation"),
    ] {
        run_analysis(&mut s_kw, sid, src, AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::KruskalWallis, ..Default::default() }));
        assert_report_contains(s_kw.document(), sid, ReportFormat::PlainText, &[expected], &[]);
    }

    let cr_1 = survival_sheet("cr-1", "OneCohort", &["Only"], &[(5.0, &[Some(1.0)]), (10.0, &[Some(2.0)]), (15.0, &[Some(0.0)])]);
    let cr_2 = survival_sheet(
        "cr-2",
        "TwoCohort",
        &["A", "B"],
        &[(5.0, &[Some(1.0), Some(2.0)]), (10.0, &[Some(0.0), Some(1.0)]), (15.0, &[Some(1.0), Some(0.0)])],
    );
    let mv_anc = mv_sheet(
        "mv-anc",
        "MV ANCOVA",
        &[],
        &[
            ("Y", None, &[Cell::number(10.0), Cell::number(12.0), Cell::number(15.0), Cell::number(17.0)]),
            ("Grp", Some(VariableRole::Categorical), &[Cell::text("A"), Cell::text("A"), Cell::text("B"), Cell::text("B")]),
            ("Cov", None, &[Cell::number(1.0), Cell::number(2.0), Cell::number(1.0), Cell::number(2.0)]),
        ],
    );
    let mut s_n9 = session_with("N9-3", vec![cr_1, cr_2, mv_anc]);
    run_analysis(&mut s_n9, "res-cr1", "cr-1", AnalysisKind::CompetingRisks(CompetingRisksSpec::default()));
    assert_report_contains(s_n9.document(), "res-cr1", ReportFormat::PlainText, &["single cohort"], &["Gray's K-sample"]);
    run_analysis(&mut s_n9, "res-cr2", "cr-2", AnalysisKind::CompetingRisks(CompetingRisksSpec::default()));
    assert_report_contains(s_n9.document(), "res-cr2", ReportFormat::PlainText, &["Gray's K-sample"], &[]);
    run_analysis(
        &mut s_n9,
        "res-anc-skip",
        "mv-anc",
        AnalysisKind::Ancova(AncovaSpec {
            response_column: 0,
            group_column: 1,
            covariate_columns: vec![2],
            ss_type: SumOfSquaresType::TypeIII,
            test_homogeneity_of_slopes: true,
            multiplicity: MultiplicitySpec::default(),
            compute_effect_sizes: true,
        }),
    );
    assert!(rs(&s_n9, "res-anc-skip").tabs.iter().all(|t| t.id != "ancova-homogeneity"));
    assert_report_contains(s_n9.document(), "res-anc-skip", ReportFormat::PlainText, &["skipped"], &["Homogeneity of regression slopes was tested"]);

    let rs_grp = grouped_rep_sheet("grp-rs", "RowStatsSrc", &["R0", "R1"], &[("C0", &[&[1.0, 2.0, 3.0, 4.0], &[10.0, 20.0, 30.0, 40.0]])]);
    let mut sum_col = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::MeanSdN, 1, 2).unwrap();
    sum_col.data_sets[0].title = "Cohort".into();
    sum_col.data_sets[0].cells =
        vec![vec![Cell::number(10.0), Cell::number(2.0), Cell::number(5.0)], vec![Cell::number(14.0), Cell::number(3.0), Cell::number(6.0)]].into();
    let mut iqr_col = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::MedianIqr, 1, 1).unwrap();
    iqr_col.data_sets[0].title = "MedIQR".into();
    iqr_col.data_sets[0].cells = vec![vec![Cell::number(12.0), Cell::number(8.0), Cell::number(16.0)]].into();

    let mut s_g5 = session_with(
        "G5-W6",
        vec![
            rs_grp,
            DataSheet::new("col-sum", "Summary", TableArchetype::Column(sum_col)).unwrap(),
            DataSheet::new("col-iqr", "MedIQR", TableArchetype::Column(iqr_col)).unwrap(),
        ],
    );
    run_analysis(
        &mut s_g5,
        "res-rs-pct",
        "grp-rs",
        AnalysisKind::RowStatistics(RowStatisticsSpec { summary: RowSummaryKind::MedianPercentiles, upper_percentile: Some(90.0) }),
    );
    assert_report_contains(s_g5.document(), "res-rs-pct", ReportFormat::PlainText, &["Hyndman-Fan type 7"], &["percentiles (Hyndman-Fan type 6)"]);

    run_analysis(
        &mut s_g5,
        "res-desc-sum",
        "col-sum",
        AnalysisKind::DescriptiveStats(DescriptiveSpec {
            normality_only: false,
            run_normality_battery: true,
            emit_qq_tabs: true,
            hypothetical_value: Some(10.0),
            visible_metrics: DescriptiveMetricVisibility { sum: false, ..Default::default() },
            ..Default::default()
        }),
    );
    assert_report_contains(
        s_g5.document(),
        "res-desc-sum",
        ReportFormat::PlainText,
        &["Pre-summarized descriptive statistics"],
        &["four-test battery", "Q-Q coordinate tables", "One-sample t and Wilcoxon", "metric group(s) hidden"],
    );

    run_analysis(&mut s_g5, "res-desc-iqr", "col-iqr", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()));
    assert_report_contains(
        s_g5.document(),
        "res-desc-iqr",
        ReportFormat::PlainText,
        &["entered medians and interquartile bounds"],
        &["arithmetic mean, SD, SEM, median, IQR, range"],
    );
}

#[test]
fn roc_newcombe_shorthand_and_methods_report() {
    let mut tbl = ColumnTable::new(ColumnDesignHint::default(), 2, 5).unwrap();
    tbl.data_sets[0].title = String::from("Controls");
    tbl.data_sets[1].title = String::from("Cases");
    for (r, (&c, &k)) in [1.0, 2.0, 3.0, 4.0, 5.0].iter().zip([3.5, 4.5, 5.5, 6.5, 7.5].iter()).enumerate() {
        tbl.data_sets[0].cells[r][0] = Cell::number(c);
        tbl.data_sets[1].cells[r][0] = Cell::number(k);
    }
    let ds = DataSheet::new("col-roc", "ROC Study", TableArchetype::Column(tbl)).unwrap();
    let mut session = session_with("ROC Newcombe", vec![ds]);

    let out = session
        .execute(
            "analysis.run",
            json!({
                "source_sheet_id": "col-roc",
                "sheet_id": "res-roc-newcombe",
                "kind": "roc",
                "ci_method": "newcombe",
            }),
        )
        .unwrap();
    let rs_id = out.payload["sheet_id"].as_str().unwrap_or("res-roc-newcombe");
    let rs = session.document().result_sheet(&SheetId::new(rs_id)).unwrap();
    assert!(matches!(rs.analysis.kind, AnalysisKind::RocCurve(r) if r.ci_method == curvebook_doc::RocCiMethod::Newcombe));

    let md = generate_methods_report(session.document(), &SheetId::new(rs_id), ReportFormat::Markdown).unwrap();
    assert!(md.contains("Newcombe (2006) score-type confidence interval"), "missing Newcombe prose: {md}");
    assert_clean_room_prose(&md);
}

#[test]
fn methods_report_gates_unavailable_tost_and_descriptive_bootstrap() {
    let mut tbl = ColumnTable::new(ColumnDesignHint::default(), 2, 5).unwrap();
    tbl.data_sets[0].title = String::from("Tied");
    tbl.data_sets[1].title = String::from("Other");
    for (r, (&a, &b)) in [1.0, 1.0, 1.0, 1.0, 5.0].iter().zip([2.0, 2.5, 3.0, 3.5, 4.0].iter()).enumerate() {
        tbl.data_sets[0].cells[r][0] = Cell::number(a);
        tbl.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let ds = DataSheet::new("col-gate", "Gating", TableArchetype::Column(tbl)).unwrap();
    let mut session = session_with("Methods Gate", vec![ds]);

    // Descriptive bootstrap on single heavily-tied column where BCa fails: must not claim CIs "were computed".
    session
        .execute(
            "analysis.run",
            json!({
                "source_sheet_id": "col-gate",
                "sheet_id": "res-desc-na",
                "selected_data_sets": [0],
                "kind": {
                    "DescriptiveStats": {
                        "bootstrap_ci": { "method": "Bca", "resamples": 200, "seed": 42 }
                    }
                }
            }),
        )
        .unwrap();
    assert_report_contains(
        session.document(),
        "res-desc-na",
        ReportFormat::PlainText,
        &["could not be computed for the observed data"],
        &["were computed"],
    );

    // Two-group TOST at 50% confidence (alpha = 0.5): TOST degrades cleanly and report omits TOST sentence.
    session
        .execute(
            "analysis.run",
            json!({
                "source_sheet_id": "col-gate",
                "sheet_id": "res-tost-50",
                "confidence_percent": 50.0,
                "kind": AnalysisKind::TwoGroupComparison(TwoGroupSpec {
                    method: TwoGroupMethod::UnpairedT,
                    equivalence: Some(curvebook_doc::EquivalenceSpec {
                        lower: -1.0,
                        upper: 1.0,
                        unit: curvebook_doc::EquivalenceBoundsUnit::Raw,
                    }),
                    ..Default::default()
                }),
            }),
        )
        .unwrap();
    assert_report_contains(
        session.document(),
        "res-tost-50",
        ReportFormat::PlainText,
        &["unpaired Student's t-test"],
        &["Two One-Sided Tests (TOST)"],
    );
}

#[test]
fn methods_report_summary_column_sample_sizes_and_failed_status() {
    // 1. CB-111: Mean/SD/N, Mean/SEM/N, Mean/%CV/N Column inputs report true N and omit Levene claim.
    for (label, mode) in [("sdn", SubcolumnMode::MeanSdN), ("semn", SubcolumnMode::MeanSemN), ("cvn", SubcolumnMode::MeanCvN)] {
        let mut tbl = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, mode, 2, 1).unwrap();
        tbl.data_sets[0].title = String::from("Ctrl");
        tbl.data_sets[1].title = String::from("Drug");
        tbl.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(2.0), Cell::number(8.0)];
        tbl.data_sets[1].cells[0] = vec![Cell::number(13.0), Cell::number(3.0), Cell::number(12.0)];
        let ds = DataSheet::new(format!("col-{label}"), format!("Summary {label}"), TableArchetype::Column(tbl)).unwrap();
        let mut session = session_with("Summary Column", vec![ds]);
        session
            .execute(
                "analysis.run",
                json!({
                    "source_sheet_id": format!("col-{label}"),
                    "sheet_id": format!("res-{label}"),
                    "kind": "unpaired_t"
                }),
            )
            .unwrap();
        let methods = generate_methods_report_with_scope(
            session.document(),
            &SheetId::new(format!("res-{label}")),
            ReportFormat::PlainText,
            ReportScope::Methods,
        )
        .unwrap();
        assert!(
            methods.contains("Ctrl (n = 8) and Drug (n = 12)") && methods.contains("F-test for variance homogeneity"),
            "expected summary N and F-test in `{label}` Methods report:\n{methods}"
        );
        assert!(
            !methods.contains("Ctrl (n = 3)") && !methods.contains("Drug (n = 3)") && !methods.contains("Levene's median test"),
            "unexpected raw-subcolumn count or Levene claim in `{label}` Methods report:\n{methods}"
        );
    }

    // 2. CB-112: Failed analysis in Methods scope must report failure and drop "was performed" / "were computed".
    let mut paired = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 5).unwrap();
    paired.data_sets[0].title = String::from("Before");
    paired.data_sets[1].title = String::from("After");
    for r in 0..5 {
        let base = (r as f64) + 1.0;
        paired.data_sets[0].cells[r][0] = Cell::number(base);
        paired.data_sets[1].cells[r][0] = Cell::number(base + 1.0);
    }
    let paired_ds = DataSheet::new("col-paired", "Paired", TableArchetype::Column(paired)).unwrap();
    let mut session = session_with("Failed Methods", vec![paired_ds]);
    session
        .execute(
            "analysis.run",
            json!({
                "source_sheet_id": "col-paired",
                "sheet_id": "res-paired-fail",
                "kind": "paired_t",
                "allow_failed": true
            }),
        )
        .unwrap();
    let fail_text =
        generate_methods_report_with_scope(session.document(), &SheetId::new("res-paired-fail"), ReportFormat::PlainText, ReportScope::Methods)
            .unwrap();
    assert!(fail_text.contains("Analysis failed"), "expected failure notice:\n{fail_text}");
    assert!(
        !fail_text.contains("was performed") && !fail_text.contains("were performed") && !fail_text.contains("were computed"),
        "failed Methods report must not claim analysis succeeded:\n{fail_text}"
    );
}

#[test]
fn methods_report_runtime_honesty_bounds_and_lead_sentences() {
    use curvebook_doc::{
        ChecklistItem, ChecklistStatus, ClusterDistance, FactorialAnovaSpec, FitMethod, KMeansAlgorithm, ModelComparisonMethod,
        ModelComparisonQuestion, MultivariateSpec, NonlinearFitSpec, RegressionCiMethod, RemlZeroVariancePolicy, RepeatedMeasuresDesign,
        ResidualCovariance, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SurvivalAnalysisSpec,
    };

    let mut doc = ProjectDocument::new("Runtime Honesty").unwrap();

    // 1. CB-408: NotNested, PreferredWellDefinedFit, and Skipped model comparisons.
    let mut nl_spec = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_spec.comparison_method = Some(ModelComparisonMethod::ExtraSumOfSquaresF);
    nl_spec.comparison_question =
        Some(ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("exponential_one_phase_decay") });
    let mut res_not_nested =
        ResultSheet::new(AnalysisSpec::new("res-not-nested", "xy-1", AnalysisKind::NonlinearRegression(Box::new(nl_spec.clone()))).unwrap()).unwrap();
    res_not_nested.status = ResultStatus::UpToDate;
    res_not_nested.checklist.push(ChecklistItem {
        assumption: String::from("Model comparison nesting"),
        status: ChecklistStatus::Violated,
        diagnostic_metric: None,
        explanation: String::from("Candidate equations are not nested."),
        remediation: None,
    });
    doc.result_sheets.push(res_not_nested);
    let rep_nn = generate_methods_report(&doc, &SheetId::new("res-not-nested"), ReportFormat::PlainText).unwrap();
    assert!(rep_nn.contains("NotNested") || rep_nn.contains("not nested"), "expected NotNested notice:\n{rep_nn}");
    assert!(!rep_nn.contains("extra-sum-of-squares F-test"), "must not claim F-test on NotNested:\n{rep_nn}");

    let mut res_wd =
        ResultSheet::new(AnalysisSpec::new("res-wd", "xy-1", AnalysisKind::NonlinearRegression(Box::new(nl_spec.clone()))).unwrap()).unwrap();
    res_wd.status = ResultStatus::UpToDate;
    res_wd.tabs.push(ResultTab {
        id: String::from("model_comparison_well_defined"),
        title: String::from("Comparison of Models (Well-defined fit pre-check)"),
        kind: ResultTabKind::ModelComparison,
        column_headers: vec![String::from("Value")],
        row_labels: vec![String::from("Preferred model")],
        rows: vec![vec![ResultCell::Text(String::from("Primary (Well-defined fit)"))]],
        footnotes: Vec::new(),
    });
    doc.result_sheets.push(res_wd);
    let rep_wd = generate_methods_report_with_scope(&doc, &SheetId::new("res-wd"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(rep_wd.contains("well-defined fit pre-check"), "expected well-defined fit pre-check:\n{rep_wd}");
    assert!(!rep_wd.contains("using the extra-sum-of-squares F-test"), "must not claim F-test on PreferredWellDefinedFit:\n{rep_wd}");

    let mut res_skip =
        ResultSheet::new(AnalysisSpec::new("res-skip", "xy-1", AnalysisKind::NonlinearRegression(Box::new(nl_spec))).unwrap()).unwrap();
    res_skip.status = ResultStatus::UpToDate;
    res_skip.checklist.push(ChecklistItem {
        assumption: String::from("Model comparison"),
        status: ChecklistStatus::Violated,
        diagnostic_metric: None,
        explanation: String::from("Skipped model comparison because the primary nonlinear fit did not converge."),
        remediation: None,
    });
    doc.result_sheets.push(res_skip);
    let rep_skip = generate_methods_report(&doc, &SheetId::new("res-skip"), ReportFormat::PlainText).unwrap();
    assert!(rep_skip.contains("Skipped model comparison"), "expected skipped notice:\n{rep_skip}");
    assert!(!rep_skip.contains("using the extra-sum-of-squares F-test"), "must not claim F-test when skipped:\n{rep_skip}");

    // 2. CB-409: MV 3-way RM ANOVA and REML zero-variance policy gating.
    let mv_rm_spec = FactorialAnovaSpec {
        multifactor_columns: vec![0, 1, 2],
        repeated_measures: RepeatedMeasuresDesign::None,
        three_way_rm_factors: Some([true, false, false]),
        ..Default::default()
    };
    let mut res_mv_rm = ResultSheet::new(AnalysisSpec::new("res-mv-rm", "mv-1", AnalysisKind::FactorialAnova(mv_rm_spec)).unwrap()).unwrap();
    res_mv_rm.status = ResultStatus::UpToDate;
    doc.result_sheets.push(res_mv_rm);
    let rep_mv_rm = generate_methods_report(&doc, &SheetId::new("res-mv-rm"), ReportFormat::PlainText).unwrap();
    assert!(rep_mv_rm.contains("sphericity"), "expected RM sphericity in MV 3-way RM:\n{rep_mv_rm}");
    assert!(!rep_mv_rm.contains("all factors between-subjects"), "must not report MV 3-way RM as between-subjects:\n{rep_mv_rm}");

    let reml_interior_spec = FactorialAnovaSpec {
        repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
        mixed_effects_reml: true,
        residual_covariance: ResidualCovariance::CompoundSymmetry,
        reml_zero_variance_policy: RemlZeroVariancePolicy::DropZeroRandomTerm,
        ..Default::default()
    };
    let mut res_reml_interior =
        ResultSheet::new(AnalysisSpec::new("res-reml-int", "grp-1", AnalysisKind::FactorialAnova(reml_interior_spec)).unwrap()).unwrap();
    res_reml_interior.status = ResultStatus::UpToDate;
    res_reml_interior.checklist.push(ChecklistItem {
        assumption: String::from("REML convergence and variance boundaries"),
        status: ChecklistStatus::Pass,
        diagnostic_metric: None,
        explanation: String::from("Converged to an interior stationary point."),
        remediation: None,
    });
    doc.result_sheets.push(res_reml_interior);
    let rep_reml_int = generate_methods_report(&doc, &SheetId::new("res-reml-int"), ReportFormat::PlainText).unwrap();
    assert!(!rep_reml_int.contains("were dropped"), "must not claim DropZeroRandomTerm when at interior optimum:\n{rep_reml_int}");

    // 3. CB-410: Cox Wald fallback & non-Euclidean K-means Lloyd fallback.
    let cox_spec = SurvivalAnalysisSpec::CoxProportionalHazards {
        time_column: 0,
        status_column: 1,
        predictor_columns: vec![2],
        tie_method: curvebook_doc::CoxTieMethod::Efron,
        ci_method: RegressionCiMethod::ProfileLikelihood,
        formula: None,
        nested_comparison: None,
        emit_cox_snell_residuals: false,
        covariate_profiles: Vec::new(),
        event_code: None,
        censored_code: None,
        treat_other_as: curvebook_doc::SurvivalOtherValuePolicy::Exclude,
        reference_levels: Vec::new(),
    };
    let mut res_cox = ResultSheet::new(AnalysisSpec::new("res-cox-wald", "mv-1", AnalysisKind::Survival(cox_spec)).unwrap()).unwrap();
    res_cox.status = ResultStatus::UpToDate;
    res_cox.scalars.push(ResultScalarEntry { key: String::from("Converged"), data_set_index: None, value: 0.0, units: None });
    res_cox.tabs.push(ResultTab {
        id: String::from("cox-beta-cis"),
        title: String::from("Cox parameter CIs"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![String::from("CI method")],
        row_labels: vec![String::from("X1")],
        rows: vec![vec![ResultCell::Text(String::from("Wald"))]],
        footnotes: Vec::new(),
    });
    doc.result_sheets.push(res_cox);
    let rep_cox = generate_methods_report(&doc, &SheetId::new("res-cox-wald"), ReportFormat::PlainText).unwrap();
    assert!(rep_cox.contains("Wald confidence intervals"), "expected Wald fallback disclosure:\n{rep_cox}");
    assert!(!rep_cox.contains("used asymmetrical profile partial likelihood"), "must not claim profile likelihood on Wald fallback:\n{rep_cox}");

    let km_spec = MultivariateSpec::Clustering {
        distance: ClusterDistance::Cosine,
        linkage: curvebook_doc::ClusterLinkage::Ward,
        k_means_k: Some(3),
        k_sweep_max: None,
        kmeans_algorithm: KMeansAlgorithm::HartiganWong,
        consensus_optimal_k: false,
        cluster_direction: curvebook_doc::ClusterDirection::Rows,
        cut_height: None,
        emit_anova_tab: false,
    };
    let mut res_km = ResultSheet::new(AnalysisSpec::new("res-km-lloyd", "mv-1", AnalysisKind::Multivariate(km_spec)).unwrap()).unwrap();
    res_km.status = ResultStatus::UpToDate;
    doc.result_sheets.push(res_km);
    let rep_km = generate_methods_report(&doc, &SheetId::new("res-km-lloyd"), ReportFormat::PlainText).unwrap();
    assert!(rep_km.contains("Lloyd's algorithm"), "expected Lloyd fallback disclosure:\n{rep_km}");
    assert!(!rep_km.contains("Hartigan-Wong"), "must not claim Hartigan-Wong for Cosine distance:\n{rep_km}");

    // 4. CB-411: FullReport lead sentence omits CIs/exact P values for Transform and RobustCauchy.
    let mut res_tr = ResultSheet::new(
        AnalysisSpec::new(
            "res-tr",
            "xy-1",
            AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                zero_anchor: NormalizeAnchor::ColumnMin,
                hundred_anchor: NormalizeAnchor::ColumnMax,
                output_percent: true,
                per_data_set: true,
            }),
        )
        .unwrap(),
    )
    .unwrap();
    res_tr.status = ResultStatus::UpToDate;
    doc.result_sheets.push(res_tr);
    let rep_tr = generate_methods_report(&doc, &SheetId::new("res-tr"), ReportFormat::PlainText).unwrap();
    assert!(!rep_tr.contains("confidence intervals and exact P values"), "Transform FullReport must omit CIs/P values:\n{rep_tr}");

    let mut robust_spec = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    robust_spec.method = FitMethod::RobustCauchy;
    let mut res_rob =
        ResultSheet::new(AnalysisSpec::new("res-rob", "xy-1", AnalysisKind::NonlinearRegression(Box::new(robust_spec))).unwrap()).unwrap();
    res_rob.status = ResultStatus::UpToDate;
    doc.result_sheets.push(res_rob);
    let rep_rob = generate_methods_report(&doc, &SheetId::new("res-rob"), ReportFormat::PlainText).unwrap();
    assert!(!rep_rob.contains("confidence intervals and exact P values"), "RobustCauchy FullReport must omit CIs/P values:\n{rep_rob}");

    // 5. CB-430: Scalars & column headers capped with truncation footnotes, plus excess row cells note.
    let mut res_wide = ResultSheet::new(AnalysisSpec::new("res-wide", "col-1", AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
    res_wide.status = ResultStatus::UpToDate;
    for i in 0..80 {
        res_wide.scalars.push(ResultScalarEntry { key: format!("S{i}"), data_set_index: None, value: i as f64, units: None });
    }
    res_wide.tabs.push(ResultTab {
        id: String::from("wide-tab"),
        title: String::from("Wide Tab"),
        kind: ResultTabKind::MainSummary,
        column_headers: (0..30).map(|i| format!("C{i}")).collect(),
        row_labels: vec![String::from("R0")],
        rows: vec![(0..35).map(ResultCell::Integer).collect()],
        footnotes: Vec::new(),
    });
    doc.result_sheets.push(res_wide);
    let rep_wide = generate_methods_report(&doc, &SheetId::new("res-wide"), ReportFormat::Markdown).unwrap();
    assert!(rep_wide.contains("Showing first 64 of 80 stored scalar outputs."), "expected scalar cap notice:\n{rep_wide}");
    assert!(rep_wide.contains("Showing first 24 of 30 stored columns."), "expected column cap notice:\n{rep_wide}");
    assert!(rep_wide.contains("up to 35 cells exceeding the 30 declared column headers"), "expected excess row cells notice:\n{rep_wide}");
}

#[test]
fn methods_report_predicted_y_irls_withholds_likelihood_criteria_and_respects_dirty_status() {
    let xs = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
    let ys = [1.2, 4.8, 3.5, 10.2, 6.4, 15.8, 9.1, 22.0, 12.6, 28.5];
    let ds = xy_sheet("xy-py-irls", "PredY Straight Line", "X", &xs, &[("HetLine", &ys)]);
    let mut session = session_with("Predicted-Y IRLS Methods", vec![ds]);

    let mut fit_plain = NonlinearFitSpec::new("straight_line");
    fit_plain.weighting = WeightingScheme::RelativeSquare;
    fit_plain.weighting_source = WeightingSource::PredictedY;
    fit_plain.profile_likelihood_ci = false;

    let mut fit_cmp = fit_plain.clone();
    fit_cmp.comparison = Some(ModelComparisonSpec::LikelihoodRatioTest { alternative_equation_id: String::from("quadratic") });

    let mut fit_obs = fit_cmp.clone();
    fit_obs.weighting_source = WeightingSource::ObservedY;

    run_cmds(
        &mut session,
        &[
            (
                "analysis.run",
                json!({ "spec": AnalysisSpec::new("res-py-plain", "xy-py-irls", AnalysisKind::NonlinearRegression(Box::new(fit_plain))).unwrap() }),
            ),
            (
                "analysis.run",
                json!({ "spec": AnalysisSpec::new("res-py-cmp", "xy-py-irls", AnalysisKind::NonlinearRegression(Box::new(fit_cmp))).unwrap() }),
            ),
            (
                "analysis.run",
                json!({ "spec": AnalysisSpec::new("res-obs-cmp", "xy-py-irls", AnalysisKind::NonlinearRegression(Box::new(fit_obs))).unwrap() }),
            ),
        ],
    );

    let doc = session.document();
    for sheet_id in ["res-py-plain", "res-py-cmp"] {
        for scope in [ReportScope::Methods, ReportScope::FullReport] {
            for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
                let text = generate_methods_report_with_scope(doc, &SheetId::new(sheet_id), fmt, scope).unwrap();
                assert_clean_room_prose(&text);
                assert!(
                    text.contains("fixed-weight curve-predicted IRLS") && text.contains("withheld") && text.contains("AICc") && text.contains("BIC"),
                    "expected truthful Predicted-Y IRLS withholding in {sheet_id}/{scope:?}/{fmt:?}:\n{text}"
                );
                assert!(
                    !text.contains("Nested model selection compared") && !text.contains("Models were compared"),
                    "withheld Predicted-Y IRLS report must not claim LRT comparison was performed ({sheet_id}/{scope:?}/{fmt:?}):\n{text}"
                );
                if fmt == ReportFormat::Markdown && scope == ReportScope::Methods {
                    assert!(
                        !text.contains("\\_") && !text.contains("\\*"),
                        "Markdown methods prose must avoid escaped underscores/asterisks:\n{text}"
                    );
                }
            }
        }
    }

    // Explicit requested comparison on UpToDate Predicted-Y IRLS must state the comparison was withheld.
    let cmp_methods = generate_methods_report_with_scope(doc, &SheetId::new("res-py-cmp"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(
        cmp_methods.contains("Model comparison was withheld because fixed-weight Predicted-Y IRLS"),
        "expected withheld comparison prose for res-py-cmp:\n{cmp_methods}"
    );

    // Control: Observed-Y weighted fit with nested LRT still reports the LRT comparison cleanly.
    let obs_methods = generate_methods_report_with_scope(doc, &SheetId::new("res-obs-cmp"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(
        obs_methods.contains("Nested model selection compared") && obs_methods.contains("likelihood-ratio test") && !obs_methods.contains("withheld"),
        "Observed-Y fit should not report Predicted-Y IRLS withholding:\n{obs_methods}"
    );

    // Dirty sheet must fall back to spec-based description rather than claiming runtime withholding (docs/pitfalls.md #10).
    let mut dirty_doc = doc.clone();
    dirty_doc.result_sheet_mut(&SheetId::new("res-py-cmp")).unwrap().status = ResultStatus::Dirty;
    let dirty_methods =
        generate_methods_report_with_scope(&dirty_doc, &SheetId::new("res-py-cmp"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(
        !dirty_methods.contains("withheld")
            && dirty_methods.contains("Nested model selection compared")
            && dirty_methods.contains("likelihood-ratio test"),
        "Dirty sheet should fall back to spec-based wording without reading stale runtime tabs:\n{dirty_methods}"
    );
}

#[test]
fn custom_bracket_labels_reported_verbatim_as_typed_text_in_methods_report() {
    use curvebook_doc::{BracketLabelMode, BracketStyle, GraphSheet, PairwiseBracketSpec};

    let ds = col_sheet("col-br-mr", "BracketMethods", &[("Ctrl", &[10.0, 12.0, 11.0]), ("Drug", &[20.0, 22.0, 21.0])]);
    let mut session = session_with("Bracket Provenance", vec![ds.clone()]);
    run_analysis(&mut session, "res-tt-br", "col-br-mr", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()));

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-br-mr"), &ds).unwrap();
    gs.title = String::from("Dose Response");
    gs.spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res-tt-br"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::Custom(String::from("Pilot p < 0.01 (typed)")),
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 8.5,
        bracket_step_pt: 14.0,
    });
    let mut doc = session.document().clone();
    doc.add_graph_sheet(gs).unwrap();

    for scope in [ReportScope::Methods, ReportScope::FullReport] {
        let rep = generate_methods_report_with_scope(&doc, &SheetId::new("res-tt-br"), ReportFormat::PlainText, scope).unwrap();
        assert!(rep.contains("Pilot p < 0.01 (typed)"), "methods report ({scope:?}) must list custom bracket label verbatim:\n{rep}");
        assert!(rep.contains("user-typed text"), "methods report ({scope:?}) must note custom bracket label is user-typed text:\n{rep}");
    }
}

#[test]
fn describe_two_group_yuen_failed_bootstrap_and_dirty_shift_function_cb701() {
    use curvebook_doc::{BootstrapCiMethod, BootstrapCiSpec};

    let mut doc = ProjectDocument::new("TwoGroupBootReport").unwrap();
    let ds = DataSheet::new("d1", "D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 6, 2).unwrap())).unwrap();
    doc.add_data_sheet(ds).unwrap();

    // 1. UpToDate YuenT with a bootstrap-ci tab (e.g. N/A row) but NO BootstrapTrimmedDiffLower scalar must NOT claim it was computed.
    let yuen_spec = AnalysisSpec::new(
        "res-yuen",
        "d1",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::YuenT,
            bootstrap_ci: Some(BootstrapCiSpec { resamples: 1000, seed: 42, method: BootstrapCiMethod::Bca }),
            ..Default::default()
        }),
    )
    .unwrap();
    let mut yuen_rs = ResultSheet::new(yuen_spec).unwrap();
    yuen_rs.status = ResultStatus::UpToDate;
    yuen_rs.tabs.push(ResultTab {
        id: String::from("bootstrap-ci"),
        title: String::from("Bootstrap CI"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![],
        row_labels: vec![],
        rows: vec![],
        footnotes: vec![],
    });
    doc.add_result_sheet(yuen_rs).unwrap();
    let yuen_txt = generate_methods_report_with_scope(&doc, &SheetId::new("res-yuen"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(
        yuen_txt.contains("could not be computed for this sample") && !yuen_txt.contains("was computed by"),
        "CB-701: failed Yuen bootstrap-t must not claim CI was computed:\n{yuen_txt}"
    );

    // 2. Dirty ShiftFunction with bootstrap_ci set must NOT emit BCa bootstrap prose.
    let sf_spec = AnalysisSpec::new(
        "res-sf",
        "d1",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::ShiftFunction,
            bootstrap_ci: Some(BootstrapCiSpec { resamples: 1000, seed: 42, method: BootstrapCiMethod::Bca }),
            ..Default::default()
        }),
    )
    .unwrap();
    doc.add_result_sheet(ResultSheet::new(sf_spec).unwrap()).unwrap();
    let sf_txt = generate_methods_report_with_scope(&doc, &SheetId::new("res-sf"), ReportFormat::PlainText, ReportScope::Methods).unwrap();
    assert!(!sf_txt.contains("bias-corrected and accelerated (BCa)"), "CB-701: dirty ShiftFunction must not claim BCa bootstrap:\n{sf_txt}");
}

#[test]
fn aicc_model_comparison_wording_avoids_hypothesis_testing_verbs() {
    use curvebook_doc::{ModelComparisonMethod, ModelComparisonQuestion, NonlinearFitSpec, SubcolumnMode, XyTable};

    let mut doc = ProjectDocument::new("AiccWording").unwrap();
    let xy = DataSheet::new("xy1", "DoseResponse", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(1), 2, 4).unwrap())).unwrap();
    doc.add_data_sheet(xy).unwrap();

    let questions = [
        ("res-inv", ModelComparisonQuestion::ParameterInvarianceAcrossDatasets { shared_params: vec![String::from("LogEC50")] }),
        ("res-global", ModelComparisonQuestion::SingleGlobalCurveVsSeparate),
        ("res-theo", ModelComparisonQuestion::ParameterEqualsTheoretical { param: String::from("HillSlope"), theoretical_value: 1.0 }),
    ];

    for (id, q) in questions {
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.comparison_method = Some(ModelComparisonMethod::Aicc);
        nl.comparison_question = Some(q);
        let spec = AnalysisSpec::new(id, "xy1", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
        doc.add_result_sheet(ResultSheet::new(spec).unwrap()).unwrap();

        for scope in [ReportScope::Methods, ReportScope::FullReport] {
            for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
                let text = generate_methods_report_with_scope(&doc, &SheetId::new(id), fmt, scope).unwrap();
                assert_clean_room_prose(&text);
                assert!(
                    !text.contains("tested whether") && !text.contains("AICc test") && !text.contains("statistically significant"),
                    "AICc report ({id}/{scope:?}/{fmt:?}) must avoid hypothesis-testing wording:\n{text}"
                );
                assert!(
                    text.contains("Akaike weights") && text.contains("evidence ratio"),
                    "AICc report ({id}/{scope:?}/{fmt:?}) must name Akaike weights and evidence ratio:\n{text}"
                );
            }
        }
    }
}
