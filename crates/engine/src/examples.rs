//! Built-in clean-room example projects and matching tutorial starter datasets constructed through
//! live engine commands.
//!
//! Each workflow in [`EXAMPLE_PROJECTS`] builds from a single canonical synthetic dataset:
//! - [`ExampleOpenMode::StarterData`] opens just the populated data table(s) and paired `InfoSheet`
//!   so readers can follow the matching website tutorial step by step.
//! - [`ExampleOpenMode::CompleteProject`] runs the full analysis, formatting, and graph/layout
//!   pipeline and selects the finished figure so users can inspect results and edit cells live.

use curvebook_doc::{
    AnalysisKind, ContingencyMethod, ContingencySpec, ErrorBarSpec, FactorialAnovaSpec, GraphicalDataObject, LinearRegressionSpec,
    MixedModelDfMethod, MultiplicityMethod, MultiplicitySpec, MultivariatePlotMode, NestedAnalysisSpec, NonlinearFitSpec, OneWayAnovaSpec,
    OneWayMethod, ReplicateOverlayStyle, ResidualCovariance, RocSpec, SubcolumnMode, SummaryMeasure, SurvivalAnalysisSpec, TableKind, TwoGroupMethod,
    TwoGroupSpec, XColumnMode,
};
use curvebook_palette::Rgba8;
use serde_json::{Value, json};

use crate::{EngineError, Session};

/// Whether to open a workflow as a data-only starter table or as a finished editable project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ExampleOpenMode {
    /// Populated data table(s) + paired Info sheet ready to follow the matching tutorial.
    StarterData,
    /// Full project with live analysis `ResultSheet` and styled `GraphSheet`/`LayoutSheet`.
    #[default]
    CompleteProject,
}

impl ExampleOpenMode {
    /// Parse `"starter"` or `"complete"` (defaults to `None` for unrecognized strings).
    #[must_use]
    pub fn from_wire(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "starter" | "starter_data" | "data" => Some(Self::StarterData),
            "complete" | "complete_project" | "example" => Some(Self::CompleteProject),
            _ => None,
        }
    }

    /// Canonical wire slug for this open mode.
    #[must_use]
    pub const fn as_wire(self) -> &'static str {
        match self {
            Self::StarterData => "starter",
            Self::CompleteProject => "complete",
        }
    }
}

/// Identifier for a built-in canonical scientific workflow example.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExampleProjectId {
    /// Two-compound 4PL dose-response inhibition assay with live curve fits and styled XY plot.
    DoseResponse4pl,
    /// Four-arm treatment screen with One-Way ANOVA, Tukey multiple comparisons, and brackets.
    OneWayAnovaTukey,
    /// Two-cohort Kaplan-Meier survival study with log-rank comparison and number-at-risk table.
    KaplanMeierSurvival,
    /// Paired & unpaired two-group comparison with Welch's t-test and column scatter plot.
    TwoGroupComparison,
    /// Two-factor Time x Treatment grouped assay with Two-Way ANOVA and interaction plot.
    TwoWayAnovaInteraction,
    /// Tidy Multiple Variables qPCR ddCt dataset with Calculated Variables and direct Welch t-test.
    QpcrTidyCalculated,
    /// Calibration curve with OLS linear regression, 95% confidence band, and live TeX equation.
    LinearRegressionEquation,
    /// Clinical 2x2 responder table (Fisher's exact + OR) paired with biomarker ROC curve.
    ContingencyAndRoc,
    /// Hierarchical biological-subject & technical-replicate study with Nested t-test.
    NestedTTest,
    /// Multi-panel publication LayoutSheet combining an XY curve and Column comparison figure.
    PublicationFigureLayout,
}

impl ExampleProjectId {
    /// Stable kebab-case slug identifying this example project.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::DoseResponse4pl => "dose-response-4pl",
            Self::OneWayAnovaTukey => "one-way-anova-tukey",
            Self::KaplanMeierSurvival => "kaplan-meier-survival",
            Self::TwoGroupComparison => "two-group-comparison",
            Self::TwoWayAnovaInteraction => "two-way-anova-interaction",
            Self::QpcrTidyCalculated => "qpcr-tidy-calculated",
            Self::LinearRegressionEquation => "linear-regression-equation",
            Self::ContingencyAndRoc => "contingency-and-roc",
            Self::NestedTTest => "nested-t-test",
            Self::PublicationFigureLayout => "publication-figure-layout",
        }
    }

    /// Resolve an [`ExampleProjectId`] from its kebab-case slug.
    #[must_use]
    pub fn from_slug(slug: &str) -> Option<Self> {
        match slug.trim() {
            "dose-response-4pl" => Some(Self::DoseResponse4pl),
            "one-way-anova-tukey" => Some(Self::OneWayAnovaTukey),
            "kaplan-meier-survival" => Some(Self::KaplanMeierSurvival),
            "two-group-comparison" => Some(Self::TwoGroupComparison),
            "two-way-anova-interaction" => Some(Self::TwoWayAnovaInteraction),
            "qpcr-tidy-calculated" => Some(Self::QpcrTidyCalculated),
            "linear-regression-equation" => Some(Self::LinearRegressionEquation),
            "contingency-and-roc" => Some(Self::ContingencyAndRoc),
            "nested-t-test" => Some(Self::NestedTTest),
            "publication-figure-layout" => Some(Self::PublicationFigureLayout),
            _ => None,
        }
    }
}

/// Metadata describing a built-in canonical scientific workflow example.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExampleProjectSpec {
    pub id: ExampleProjectId,
    pub slug: &'static str,
    pub title: &'static str,
    pub archetype: TableKind,
    pub summary: &'static str,
    pub starter_hint: &'static str,
    pub tutorial_slug: &'static str,
}

/// Ordered catalog of the 10 built-in canonical scientific workflow examples.
pub const EXAMPLE_PROJECTS: &[ExampleProjectSpec] = &[
    ExampleProjectSpec {
        id: ExampleProjectId::DoseResponse4pl,
        slug: "dose-response-4pl",
        title: "Dose-Response 4PL Inhibition",
        archetype: TableKind::Xy,
        summary: "Two-compound inhibition assay in triplicate with live 4PL nonlinear regression and styled curve plot.",
        starter_hint: "Run Analyze > Nonlinear Regression (Curve Fit) with 4PL inhibition to fit LogIC50 and HillSlope.",
        tutorial_slug: "dose-response-curve-ec50",
    },
    ExampleProjectSpec {
        id: ExampleProjectId::OneWayAnovaTukey,
        slug: "one-way-anova-tukey",
        title: "One-Way ANOVA & Tukey Brackets",
        archetype: TableKind::Column,
        summary: "Four-arm treatment screen with ordinary One-Way ANOVA, Tukey multiple comparisons, and significance brackets.",
        starter_hint: "Run Analyze > One-Way ANOVA with Tukey HSD post-hoc comparisons, then add significance brackets.",
        tutorial_slug: "one-way-anova-tukey-export",
    },
    ExampleProjectSpec {
        id: ExampleProjectId::KaplanMeierSurvival,
        slug: "kaplan-meier-survival",
        title: "Kaplan-Meier Survival",
        archetype: TableKind::Survival,
        summary: "Two-cohort time-to-event study with Mantel-Cox log-rank test, Greenwood CI, and number-at-risk table.",
        starter_hint: "Run Analyze > Survival Analysis (Kaplan-Meier) and enable the number-at-risk table on the graph.",
        tutorial_slug: "kaplan-meier-survival-log-rank",
    },
    ExampleProjectSpec {
        id: ExampleProjectId::TwoGroupComparison,
        slug: "two-group-comparison",
        title: "Two-Group Welch t-Test",
        archetype: TableKind::Column,
        summary: "Unpaired control vs. treated biomarker assay with Welch's t-test, effect sizes, and scatter-bar graph.",
        starter_hint: "Run Analyze > Unpaired / Paired t-Test with Welch's correction and effect sizes.",
        tutorial_slug: "two-group-comparisons",
    },
    ExampleProjectSpec {
        id: ExampleProjectId::TwoWayAnovaInteraction,
        slug: "two-way-anova-interaction",
        title: "Two-Way ANOVA Interaction",
        archetype: TableKind::Grouped,
        summary: "Time-course assay crossing 3 time points with Wild-Type vs. Mutant genotypes in triplicate.",
        starter_hint: "Run Analyze > Two-Way ANOVA to test Time, Genotype, and the Time x Genotype interaction.",
        tutorial_slug: "two-way-anova-interaction",
    },
    ExampleProjectSpec {
        id: ExampleProjectId::QpcrTidyCalculated,
        slug: "qpcr-tidy-calculated",
        title: "Tidy qPCR ddCt & Formulas",
        archetype: TableKind::MultipleVariables,
        summary: "Tidy qPCR table with formula-bar delta-Ct / fold-change Calculated Variables and direct Welch t-test.",
        starter_hint: "Add Calculated Variable formulas for dCt and FoldChange, then run a direct Welch t-test.",
        tutorial_slug: "qpcr-tidy-calculated-variables",
    },
    ExampleProjectSpec {
        id: ExampleProjectId::LinearRegressionEquation,
        slug: "linear-regression-equation",
        title: "Linear Regression & Live Equation",
        archetype: TableKind::Xy,
        summary: "Protein standard curve with OLS linear regression, 95% confidence bands, and live TeX equation annotation.",
        starter_hint: "Run Analyze > Simple Linear Regression and insert a live Model Equation annotation on the graph.",
        tutorial_slug: "linear-regression-equation",
    },
    ExampleProjectSpec {
        id: ExampleProjectId::ContingencyAndRoc,
        slug: "contingency-and-roc",
        title: "Contingency 2x2 & ROC Curve",
        archetype: TableKind::Contingency,
        summary: "Clinical 2x2 responder counts (Fisher's exact, Baptista-Pike OR) paired with a diagnostic biomarker ROC curve.",
        starter_hint: "Run Analyze > Contingency Table (Fisher's exact + OR) and Analyze > ROC Curve on the biomarker table.",
        tutorial_slug: "contingency-and-roc-curve",
    },
    ExampleProjectSpec {
        id: ExampleProjectId::NestedTTest,
        slug: "nested-t-test",
        title: "Nested t-Test (Subjects vs. Reads)",
        archetype: TableKind::Nested,
        summary: "Control vs. Treated groups with 3 biological subjects and 4 technical reads each, avoiding pseudoreplication.",
        starter_hint: "Run Analyze > Nested t-Test to partition biological subject variance from technical replicate variance.",
        tutorial_slug: "nested-t-test-pseudoreplication",
    },
    ExampleProjectSpec {
        id: ExampleProjectId::PublicationFigureLayout,
        slug: "publication-figure-layout",
        title: "Multi-Panel Publication Figure",
        archetype: TableKind::Column,
        summary: "Two-panel journal LayoutSheet pairing a fitted XY curve (Panel A) and a Column group comparison (Panel B).",
        starter_hint: "Inspect the paired XY and Column graphs, then compose and align them on a two-panel LayoutSheet.",
        tutorial_slug: "make-a-publication-figure",
    },
];

/// Build a fresh, untitled, clean [`Session`] for the requested built-in complete example project.
///
/// Shorthand for [`build_example_session_with_mode`] with [`ExampleOpenMode::CompleteProject`].
///
/// # Errors
/// Returns [`EngineError`] if any underlying engine command fails.
pub fn build_example_session(id: ExampleProjectId) -> Result<Session, EngineError> {
    build_example_session_with_mode(id, ExampleOpenMode::CompleteProject)
}

/// Build a fresh, untitled, clean [`Session`] for `id` in either starter-data or complete-project
/// mode through canonical [`Session::execute`] commands.
///
/// # Errors
/// Returns [`EngineError`] if any underlying engine command fails.
pub fn build_example_session_with_mode(id: ExampleProjectId, mode: ExampleOpenMode) -> Result<Session, EngineError> {
    let mut session = Session::new_without_undo();
    match id {
        ExampleProjectId::DoseResponse4pl => {
            seed_dose_response_4pl(&mut session)?;
            if mode == ExampleOpenMode::CompleteProject {
                complete_dose_response_4pl(&mut session)?;
            }
        }
        ExampleProjectId::OneWayAnovaTukey => {
            seed_one_way_anova_tukey(&mut session)?;
            if mode == ExampleOpenMode::CompleteProject {
                complete_one_way_anova_tukey(&mut session)?;
            }
        }
        ExampleProjectId::KaplanMeierSurvival => {
            seed_kaplan_meier_survival(&mut session)?;
            if mode == ExampleOpenMode::CompleteProject {
                complete_kaplan_meier_survival(&mut session)?;
            }
        }
        ExampleProjectId::TwoGroupComparison => {
            seed_two_group_comparison(&mut session)?;
            if mode == ExampleOpenMode::CompleteProject {
                complete_two_group_comparison(&mut session)?;
            }
        }
        ExampleProjectId::TwoWayAnovaInteraction => {
            seed_two_way_anova_interaction(&mut session)?;
            if mode == ExampleOpenMode::CompleteProject {
                complete_two_way_anova_interaction(&mut session)?;
            }
        }
        ExampleProjectId::QpcrTidyCalculated => {
            seed_qpcr_tidy_calculated(&mut session)?;
            if mode == ExampleOpenMode::CompleteProject {
                complete_qpcr_tidy_calculated(&mut session)?;
            }
        }
        ExampleProjectId::LinearRegressionEquation => {
            seed_linear_regression_equation(&mut session)?;
            if mode == ExampleOpenMode::CompleteProject {
                complete_linear_regression_equation(&mut session)?;
            }
        }
        ExampleProjectId::ContingencyAndRoc => {
            seed_contingency_and_roc(&mut session)?;
            if mode == ExampleOpenMode::CompleteProject {
                complete_contingency_and_roc(&mut session)?;
            }
        }
        ExampleProjectId::NestedTTest => {
            seed_nested_t_test(&mut session)?;
            if mode == ExampleOpenMode::CompleteProject {
                complete_nested_t_test(&mut session)?;
            }
        }
        ExampleProjectId::PublicationFigureLayout => {
            seed_publication_figure_layout(&mut session)?;
            if mode == ExampleOpenMode::CompleteProject {
                complete_publication_figure_layout(&mut session)?;
            }
        }
    }

    if mode == ExampleOpenMode::StarterData {
        session.execute("sheet.select", json!({ "sheet_id": "data-1" }))?;
    }

    let spec = EXAMPLE_PROJECTS.iter().find(|e| e.id == id);
    let base_title = spec.map_or("CurveBook Example", |e| e.title);
    let suffix = match mode {
        ExampleOpenMode::StarterData => " (Starter Data)",
        ExampleOpenMode::CompleteProject => " (Example)",
    };
    let mut doc = session.into_document();
    doc.title = format!("{base_title}{suffix}");
    Ok(Session::from_document(doc))
}

fn extract_result_sheet_id(session: &Session, payload: &Value) -> String {
    payload
        .get("sheet_id")
        .or_else(|| payload.get("result_sheet_id"))
        .and_then(Value::as_str)
        .or_else(|| session.document().result_sheets.last().map(|rs| rs.id.as_str()))
        .unwrap_or("result-1")
        .to_owned()
}

// ---------------------------------------------------------------------------
// 1. Dose-Response 4PL Inhibition (XY)
// ---------------------------------------------------------------------------

fn seed_dose_response_4pl(session: &mut Session) -> Result<(), EngineError> {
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
    session.execute(
        "info.setNote",
        json!({
            "sheet_id": "data-1",
            "text": "Synthetic two-compound inhibition assay (triplicate normalized response vs. log10 molar concentration).\n\nTry editing any response cell in the Inhibitor Dose-Response table to watch the 4PL fit parameters and curve plot update live.",
        }),
    )?;
    Ok(())
}

fn complete_dose_response_4pl(session: &mut Session) -> Result<(), EngineError> {
    let fit_kind = AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_inhibitor_vs_response_4pl")));
    let fit_out = session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "data-1",
            "title": "4PL Dose-Response Fit",
            "kind": fit_kind,
        }),
    )?;
    let result_sheet_id = extract_result_sheet_id(session, &fit_out.payload);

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
            "x_axis": { "title": "Log[Inhibitor] (M)" },
            "y_axis": { "title": "Normalized Response (%)" },
        }),
    )?;
    session.execute("sheet.select", json!({ "sheet_id": "graph-1" }))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 2. One-Way ANOVA & Tukey Brackets (Column)
// ---------------------------------------------------------------------------

fn seed_one_way_anova_tukey(session: &mut Session) -> Result<(), EngineError> {
    session.execute(
        "sheet.createData",
        json!({
            "sheet_id": "data-1",
            "title": "Cytokine Dose Screen",
            "kind": TableKind::Column,
            "cols": 4,
            "rows": 6,
            "auto_graph": false,
            "auto_info": true,
        }),
    )?;
    session.execute("table.setTitles", json!({ "sheet_id": "data-1", "titles": ["Vehicle", "Low (1 uM)", "Mid (10 uM)", "High (50 uM)"] }))?;

    let cols: [[f64; 6]; 4] = [
        [102.4, 98.1, 105.6, 95.3, 100.8, 97.8],
        [88.2, 92.5, 85.4, 90.1, 87.6, 91.2],
        [62.5, 58.9, 66.1, 61.4, 64.2, 59.8],
        [34.8, 38.2, 31.5, 36.4, 33.9, 37.1],
    ];
    let mut edits = Vec::with_capacity(24);
    for (col, values) in cols.iter().enumerate() {
        for (row, &val) in values.iter().enumerate() {
            edits.push(json!({ "row": row, "col": col, "subcol": 0, "value": val }));
        }
    }
    session.execute("table.setCells", json!({ "sheet_id": "data-1", "edits": edits }))?;
    session.execute(
        "info.setNote",
        json!({
            "sheet_id": "data-1",
            "text": "Synthetic four-arm cytokine release screen (pg/mL, n = 6 per arm).\n\nEdit any replicate to watch the One-Way ANOVA F statistic, Tukey adjusted P values, and significance brackets update live.",
        }),
    )?;
    Ok(())
}

fn complete_one_way_anova_tukey(session: &mut Session) -> Result<(), EngineError> {
    let anova_kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        method: OneWayMethod::OrdinaryAnova,
        mixed_effects_reml: false,
        df_method: MixedModelDfMethod::default(),
        residual_covariance: ResidualCovariance::default(),
        compute_effect_sizes: true,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
        ..OneWayAnovaSpec::default()
    });
    let out = session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "data-1",
            "title": "One-Way ANOVA (Tukey HSD)",
            "kind": anova_kind,
        }),
    )?;
    let result_sheet_id = extract_result_sheet_id(session, &out.payload);

    session.execute(
        "graph.create",
        json!({
            "sheet_id": "graph-1",
            "data_sheet_id": "data-1",
            "title": "Cytokine Dose Screen",
            "kind": "column",
            "option_id": "col.bar_replicates",
        }),
    )?;
    session.execute(
        "graph.addComparisonBrackets",
        json!({
            "sheet_id": "graph-1",
            "result_sheet_id": result_sheet_id,
            "significant_only": true,
        }),
    )?;
    session.execute(
        "graph.setAxes",
        json!({
            "sheet_id": "graph-1",
            "frame_preset": "open_l",
            "x_axis": { "title": "Treatment Arm" },
            "y_axis": { "title": "Cytokine Release (pg/mL)" },
        }),
    )?;
    session.execute("sheet.select", json!({ "sheet_id": "graph-1" }))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 3. Kaplan-Meier Survival (Survival)
// ---------------------------------------------------------------------------

fn seed_kaplan_meier_survival(session: &mut Session) -> Result<(), EngineError> {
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

    let times: Vec<f64> = observations.iter().map(|(t, _, _)| *t).collect();
    session.execute("table.setXCells", json!({ "sheet_id": "data-1", "values": times }))?;
    session.execute("table.setTitles", json!({ "sheet_id": "data-1", "titles": ["Control", "Treatment"] }))?;

    let edits: Vec<Value> =
        observations.iter().enumerate().map(|(row, (_, col, status))| json!({ "row": row, "col": col, "subcol": 0, "value": status })).collect();
    session.execute("table.setCells", json!({ "sheet_id": "data-1", "edits": edits }))?;
    session.execute(
        "info.setNote",
        json!({
            "sheet_id": "data-1",
            "text": "Synthetic two-cohort time-to-event study (1 = event, 0 = right-censored).\n\nTry editing an event code or follow-up time in the Cohort Survival Follow-Up table to watch the Kaplan-Meier step curves, log-rank P value, and number-at-risk table update live.",
        }),
    )?;
    Ok(())
}

fn complete_kaplan_meier_survival(session: &mut Session) -> Result<(), EngineError> {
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
            "x_axis": { "title": "Time (Days)" },
            "y_axis": { "title": "Survival Probability" },
        }),
    )?;
    session.execute("sheet.select", json!({ "sheet_id": "graph-1" }))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 4. Two-Group Comparisons (Column)
// ---------------------------------------------------------------------------

fn seed_two_group_comparison(session: &mut Session) -> Result<(), EngineError> {
    session.execute(
        "sheet.createData",
        json!({
            "sheet_id": "data-1",
            "title": "Biomarker Two-Group Assay",
            "kind": TableKind::Column,
            "cols": 2,
            "rows": 8,
            "auto_graph": false,
            "auto_info": true,
        }),
    )?;
    session.execute("table.setTitles", json!({ "sheet_id": "data-1", "titles": ["Control", "Treated"] }))?;

    let ctrl = [12.4, 14.1, 11.8, 13.5, 12.9, 15.0, 13.2, 12.7];
    let trt = [18.6, 21.4, 16.9, 23.8, 19.2, 24.5, 17.8, 20.6];
    let mut edits = Vec::with_capacity(16);
    for (row, (&c, &t)) in ctrl.iter().zip(trt.iter()).enumerate() {
        edits.push(json!({ "row": row, "col": 0, "subcol": 0, "value": c }));
        edits.push(json!({ "row": row, "col": 1, "subcol": 0, "value": t }));
    }
    session.execute("table.setCells", json!({ "sheet_id": "data-1", "edits": edits }))?;
    session.execute(
        "info.setNote",
        json!({
            "sheet_id": "data-1",
            "text": "Synthetic two-group biomarker assay (ng/mL, n = 8 per group; Treated has larger spread).\n\nSwitch between Welch's t-test, Paired t-test, and Mann-Whitney U via Analyze > Change Analysis Parameters.",
        }),
    )?;
    Ok(())
}

fn complete_two_group_comparison(session: &mut Session) -> Result<(), EngineError> {
    let spec = TwoGroupSpec { method: TwoGroupMethod::WelchT, compute_effect_sizes: true, ..TwoGroupSpec::default() };
    session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "data-1",
            "title": "Unpaired Welch's t-Test",
            "kind": AnalysisKind::TwoGroupComparison(spec),
        }),
    )?;

    session.execute(
        "graph.create",
        json!({
            "sheet_id": "graph-1",
            "data_sheet_id": "data-1",
            "title": "Biomarker Two-Group Comparison",
            "kind": "column",
            "option_id": "col.bar_replicates",
        }),
    )?;
    session.execute(
        "graph.setAxes",
        json!({
            "sheet_id": "graph-1",
            "frame_preset": "open_l",
            "x_axis": { "title": "Cohort" },
            "y_axis": { "title": "Biomarker (ng/mL)" },
        }),
    )?;
    session.execute("sheet.select", json!({ "sheet_id": "graph-1" }))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 5. Two-Way ANOVA & Interaction (Grouped)
// ---------------------------------------------------------------------------

fn seed_two_way_anova_interaction(session: &mut Session) -> Result<(), EngineError> {
    session.execute(
        "sheet.createData",
        json!({
            "sheet_id": "data-1",
            "title": "Time-Course Genotype Assay",
            "kind": TableKind::Grouped,
            "cols": 2,
            "rows": 3,
            "subcolumn_mode": SubcolumnMode::RawReplicates(3),
            "auto_graph": false,
            "auto_info": true,
        }),
    )?;
    session.execute("table.setTitles", json!({ "sheet_id": "data-1", "titles": ["Wild-Type", "Mutant"] }))?;
    session.execute("table.setRowTitles", json!({ "sheet_id": "data-1", "titles": ["0 h", "6 h", "24 h"] }))?;

    let wt: [[f64; 3]; 3] = [[10.2, 11.1, 9.8], [24.5, 26.2, 25.1], [48.3, 51.0, 49.4]];
    let mut_g: [[f64; 3]; 3] = [[10.5, 9.9, 10.8], [15.4, 16.8, 14.9], [19.2, 21.0, 20.1]];

    let mut edits = Vec::with_capacity(18);
    for (row, (wt_row, mut_row)) in wt.iter().zip(mut_g.iter()).enumerate() {
        for (subcol, (&wt_val, &mut_val)) in wt_row.iter().zip(mut_row.iter()).enumerate() {
            edits.push(json!({ "row": row, "col": 0, "subcol": subcol, "value": wt_val }));
            edits.push(json!({ "row": row, "col": 1, "subcol": subcol, "value": mut_val }));
        }
    }
    session.execute("table.setCells", json!({ "sheet_id": "data-1", "edits": edits }))?;
    session.execute(
        "info.setNote",
        json!({
            "sheet_id": "data-1",
            "text": "Synthetic 3 x 2 factorial assay (Time: 0 h, 6 h, 24 h vs. Genotype: Wild-Type, Mutant; n = 3 replicates per cell).\n\nInspect the Time x Genotype interaction term in the Two-Way ANOVA result sheet.",
        }),
    )?;
    Ok(())
}

fn complete_two_way_anova_interaction(session: &mut Session) -> Result<(), EngineError> {
    let spec = FactorialAnovaSpec {
        compute_effect_sizes: true,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::Sidak, ..MultiplicitySpec::default() },
        ..FactorialAnovaSpec::default()
    };
    session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "data-1",
            "title": "Two-Way ANOVA (Time x Genotype)",
            "kind": AnalysisKind::FactorialAnova(spec),
        }),
    )?;

    session.execute(
        "graph.create",
        json!({
            "sheet_id": "graph-1",
            "data_sheet_id": "data-1",
            "title": "Time x Genotype Response",
            "kind": "grouped",
            "option_id": "grouped.interleaved",
        }),
    )?;
    session.execute(
        "graph.setAxes",
        json!({
            "sheet_id": "graph-1",
            "frame_preset": "open_l",
            "x_axis": { "title": "Time Point" },
            "y_axis": { "title": "Expression (AU)" },
        }),
    )?;
    session.execute("sheet.select", json!({ "sheet_id": "graph-1" }))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 6. Tidy qPCR ddCt & Calculated Variables (MultipleVariables)
// ---------------------------------------------------------------------------

fn seed_qpcr_tidy_calculated(session: &mut Session) -> Result<(), EngineError> {
    session.execute(
        "sheet.createData",
        json!({
            "sheet_id": "data-1",
            "title": "qPCR Expression Cohort",
            "kind": TableKind::MultipleVariables,
            "cols": 4,
            "rows": 8,
            "auto_graph": false,
            "auto_info": true,
        }),
    )?;
    session.execute("table.setTitles", json!({ "sheet_id": "data-1", "titles": ["Sample", "Group", "Ct_Target", "Ct_Ref"] }))?;
    session.execute("table.setVariableRole", json!({ "sheet_id": "data-1", "col": 0, "role": "label" }))?;
    session.execute("table.setVariableRole", json!({ "sheet_id": "data-1", "col": 1, "role": "categorical" }))?;
    session.execute("table.setVariableRole", json!({ "sheet_id": "data-1", "col": 2, "role": "continuous" }))?;
    session.execute("table.setVariableRole", json!({ "sheet_id": "data-1", "col": 3, "role": "continuous" }))?;

    let rows: [(&str, &str, f64, f64); 8] = [
        ("S1", "Control", 25.1, 19.0),
        ("S2", "Control", 25.4, 19.2),
        ("S3", "Control", 24.9, 18.8),
        ("S4", "Control", 25.2, 19.1),
        ("S5", "Treated", 23.1, 19.1),
        ("S6", "Treated", 22.8, 18.9),
        ("S7", "Treated", 23.4, 19.2),
        ("S8", "Treated", 22.9, 19.0),
    ];
    let mut edits = Vec::with_capacity(32);
    for (row, (sample, group, ct_t, ct_r)) in rows.iter().enumerate() {
        edits.push(json!({ "row": row, "col": 0, "subcol": 0, "value": sample }));
        edits.push(json!({ "row": row, "col": 1, "subcol": 0, "value": group }));
        edits.push(json!({ "row": row, "col": 2, "subcol": 0, "value": ct_t }));
        edits.push(json!({ "row": row, "col": 3, "subcol": 0, "value": ct_r }));
    }
    session.execute("table.setCells", json!({ "sheet_id": "data-1", "edits": edits }))?;
    session.execute(
        "info.setNote",
        json!({
            "sheet_id": "data-1",
            "text": "Synthetic tidy qPCR table (Control vs. Treated, n = 4 per group).\n\nEdit Ct_Target or Ct_Ref to watch Calculated Variables (dCt, FoldChange) and the direct Welch t-test recalculate live.",
        }),
    )?;
    Ok(())
}

fn complete_qpcr_tidy_calculated(session: &mut Session) -> Result<(), EngineError> {
    session.execute("table.insertColumn", json!({ "sheet_id": "data-1", "title": "dCt" }))?;
    session.execute("table.setCalculatedVariable", json!({ "sheet_id": "data-1", "col": 4, "formula": "[Ct_Target] - [Ct_Ref]" }))?;
    session.execute("table.insertColumn", json!({ "sheet_id": "data-1", "title": "FoldChange" }))?;
    session.execute("table.setCalculatedVariable", json!({ "sheet_id": "data-1", "col": 5, "formula": "2 ^ (6.125 - [dCt])" }))?;

    let spec = TwoGroupSpec {
        method: TwoGroupMethod::WelchT,
        compute_effect_sizes: true,
        mv_group_column: Some(1),
        mv_response_column: Some(5),
        ..TwoGroupSpec::default()
    };
    session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "data-1",
            "title": "Direct Welch t-Test (FoldChange)",
            "kind": AnalysisKind::TwoGroupComparison(spec),
        }),
    )?;

    session.execute(
        "graph.create",
        json!({
            "sheet_id": "graph-1",
            "data_sheet_id": "data-1",
            "title": "qPCR Relative Fold Change",
            "kind": "multiple_variables",
            "initialized": true,
        }),
    )?;
    session.execute(
        "graph.setSpec",
        json!({
            "sheet_id": "graph-1",
            "multivariate": {
                "x_column": 1,
                "y_column": 5,
                "plot_mode": MultivariatePlotMode::CategoricalSummary {
                    gdo: GraphicalDataObject::BarWithReplicates {
                        summary: SummaryMeasure::Mean,
                        fill_color: Rgba8::rgb(32, 94, 166),
                        border_color: Rgba8::BLACK,
                        border_width_pt: 0.75,
                        replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
                    },
                    y_error_bars: Some(ErrorBarSpec::default()),
                },
            },
        }),
    )?;
    session.execute(
        "graph.setAxes",
        json!({
            "sheet_id": "graph-1",
            "frame_preset": "open_l",
            "x_axis": { "title": "Group" },
            "y_axis": { "title": "Relative Fold Change (2^-ddCt)" },
        }),
    )?;
    session.execute("sheet.select", json!({ "sheet_id": "graph-1" }))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 7. Linear Regression & Live Equation Annotation (XY)
// ---------------------------------------------------------------------------

fn seed_linear_regression_equation(session: &mut Session) -> Result<(), EngineError> {
    session.execute(
        "sheet.createData",
        json!({
            "sheet_id": "data-1",
            "title": "BSA Protein Standard Curve",
            "kind": TableKind::Xy,
            "cols": 1,
            "rows": 7,
            "x_mode": XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
            "x_title": "Protein Concentration (ug/mL)",
            "subcolumn_mode": SubcolumnMode::RawReplicates(2),
            "auto_graph": false,
            "auto_info": true,
        }),
    )?;

    let concs = [0.0, 125.0, 250.0, 500.0, 750.0, 1000.0, 1500.0];
    let abs_reps: [[f64; 2]; 7] = [[0.048, 0.052], [0.141, 0.149], [0.238, 0.246], [0.425, 0.439], [0.618, 0.630], [0.805, 0.821], [1.184, 1.202]];
    session.execute("table.setXCells", json!({ "sheet_id": "data-1", "values": concs }))?;
    session.execute("table.setTitles", json!({ "sheet_id": "data-1", "titles": ["Absorbance (562 nm)"] }))?;

    let mut edits = Vec::with_capacity(14);
    for (row, pair) in abs_reps.iter().enumerate() {
        for (subcol, &val) in pair.iter().enumerate() {
            edits.push(json!({ "row": row, "col": 0, "subcol": subcol, "value": val }));
        }
    }
    session.execute("table.setCells", json!({ "sheet_id": "data-1", "edits": edits }))?;
    session.execute(
        "info.setNote",
        json!({
            "sheet_id": "data-1",
            "text": "Synthetic BCA protein calibration curve (duplicate A562 readings vs. BSA concentration).\n\nEdit any absorbance value to watch the OLS slope, R^2, confidence band, and live TeX equation update immediately.",
        }),
    )?;
    Ok(())
}

fn complete_linear_regression_equation(session: &mut Session) -> Result<(), EngineError> {
    let lin_kind = AnalysisKind::LinearRegression(LinearRegressionSpec::default());
    let out = session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "data-1",
            "title": "Simple Linear Regression",
            "kind": lin_kind,
        }),
    )?;
    let result_sheet_id = extract_result_sheet_id(session, &out.payload);

    session.execute(
        "graph.create",
        json!({
            "sheet_id": "graph-1",
            "data_sheet_id": "data-1",
            "title": "BSA Calibration Curve",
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
        "graph.setSpec",
        json!({
            "sheet_id": "graph-1",
            "legend": { "visible": false },
        }),
    )?;
    session.execute(
        "graph.addAnnotation",
        json!({
            "sheet_id": "graph-1",
            "kind": "model_equation",
            "result_sheet_id": result_sheet_id,
            "data_set_index": 0,
            "mode": "substituted",
            "bounds_pt": [52.0, 28.0, 108.0, 24.0],
            "font_size_pt": 7.0,
            "bordered": true,
        }),
    )?;
    session.execute(
        "graph.setAxes",
        json!({
            "sheet_id": "graph-1",
            "frame_preset": "open_l",
            "x_axis": { "title": "Protein Concentration (ug/mL)" },
            "y_axis": { "title": "Absorbance (562 nm)" },
        }),
    )?;
    session.execute("sheet.select", json!({ "sheet_id": "graph-1" }))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 8. Contingency 2x2 & ROC Curve (Contingency + Column)
// ---------------------------------------------------------------------------

fn seed_contingency_and_roc(session: &mut Session) -> Result<(), EngineError> {
    // Table 1: 2x2 responder counts
    session.execute(
        "sheet.createData",
        json!({
            "sheet_id": "data-1",
            "title": "Clinical Responder Counts",
            "kind": TableKind::Contingency,
            "cols": 2,
            "rows": 2,
            "auto_graph": false,
            "auto_info": true,
        }),
    )?;
    session.execute("table.setTitles", json!({ "sheet_id": "data-1", "titles": ["Responder", "Non-Responder"] }))?;
    session.execute("table.setRowTitles", json!({ "sheet_id": "data-1", "titles": ["Active", "Placebo"] }))?;
    session.execute(
        "table.setCells",
        json!({
            "sheet_id": "data-1",
            "edits": [
                { "row": 0, "col": 0, "subcol": 0, "value": 28 },
                { "row": 0, "col": 1, "subcol": 0, "value": 12 },
                { "row": 1, "col": 0, "subcol": 0, "value": 11 },
                { "row": 1, "col": 1, "subcol": 0, "value": 29 },
            ],
        }),
    )?;

    // Table 2: Continuous biomarker scores for ROC curve
    session.execute(
        "sheet.createData",
        json!({
            "sheet_id": "data-2",
            "title": "Diagnostic Biomarker Scores",
            "kind": TableKind::Column,
            "cols": 2,
            "rows": 10,
            "auto_graph": false,
            "auto_info": false,
        }),
    )?;
    session.execute("table.setTitles", json!({ "sheet_id": "data-2", "titles": ["Controls", "Patients"] }))?;
    let controls = [1.2, 1.8, 2.1, 2.5, 2.9, 3.1, 3.6, 4.0, 4.4, 5.1];
    let patients = [3.8, 4.6, 5.2, 5.9, 6.4, 7.1, 7.8, 8.3, 9.0, 9.6];
    let mut roc_edits = Vec::with_capacity(20);
    for (row, (&c, &p)) in controls.iter().zip(patients.iter()).enumerate() {
        roc_edits.push(json!({ "row": row, "col": 0, "subcol": 0, "value": c }));
        roc_edits.push(json!({ "row": row, "col": 1, "subcol": 0, "value": p }));
    }
    session.execute("table.setCells", json!({ "sheet_id": "data-2", "edits": roc_edits }))?;
    session.execute(
        "info.setNote",
        json!({
            "sheet_id": "data-1",
            "text": "Synthetic clinical evaluation pairing a 2x2 responder table (Active vs. Placebo, N = 80) with continuous diagnostic biomarker scores (Controls vs. Patients, n = 10 each).",
        }),
    )?;
    Ok(())
}

fn complete_contingency_and_roc(session: &mut Session) -> Result<(), EngineError> {
    let cont_kind = AnalysisKind::Contingency(ContingencySpec {
        method: ContingencyMethod::FisherExact,
        compute_odds_and_risk_ratios: true,
        compute_sensitivity_specificity: true,
        compute_phi_and_cramers_v: true,
        nnt_treatment_row: Some(0),
        nnt_outcome_column: Some(0),
        nnt_outcome_is_adverse: Some(false),
        ..ContingencySpec::default()
    });
    session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "data-1",
            "title": "Fisher's Exact & Odds Ratio",
            "kind": cont_kind,
        }),
    )?;

    let roc_kind = AnalysisKind::RocCurve(RocSpec::default());
    session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "data-2",
            "title": "ROC Curve (DeLong)",
            "kind": roc_kind,
        }),
    )?;

    session.execute(
        "graph.create",
        json!({
            "sheet_id": "graph-1",
            "data_sheet_id": "data-2",
            "title": "Diagnostic ROC Curve",
            "kind": "roc",
            "initialized": true,
        }),
    )?;
    session.execute(
        "graph.setAxes",
        json!({
            "sheet_id": "graph-1",
            "frame_preset": "open_l",
            "x_axis": { "title": "100 - Specificity (%)" },
            "y_axis": { "title": "Sensitivity (%)" },
        }),
    )?;
    session.execute("sheet.select", json!({ "sheet_id": "graph-1" }))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 9. Nested t-Test (Nested)
// ---------------------------------------------------------------------------

fn seed_nested_t_test(session: &mut Session) -> Result<(), EngineError> {
    session.execute(
        "sheet.createData",
        json!({
            "sheet_id": "data-1",
            "title": "Nested Animal Replicates",
            "kind": TableKind::Nested,
            "cols": 2,
            "rows": 4,
            "subcolumn_mode": SubcolumnMode::RawReplicates(3),
            "auto_graph": false,
            "auto_info": true,
        }),
    )?;
    session.execute("table.setTitles", json!({ "sheet_id": "data-1", "titles": ["Control", "Treated"] }))?;

    // 3 biological subjects (subcolumns) x 4 technical reads (rows) per group.
    let ctrl: [[f64; 3]; 4] = [[10.4, 12.1, 11.2], [10.8, 12.4, 11.0], [10.1, 11.9, 11.5], [10.6, 12.2, 11.3]];
    let trt: [[f64; 3]; 4] = [[15.2, 17.0, 16.1], [15.5, 16.8, 16.4], [14.9, 17.3, 15.9], [15.4, 17.1, 16.2]];
    let mut edits = Vec::with_capacity(24);
    for (row, (ctrl_row, trt_row)) in ctrl.iter().zip(trt.iter()).enumerate() {
        for (subcol, (&ctrl_val, &trt_val)) in ctrl_row.iter().zip(trt_row.iter()).enumerate() {
            edits.push(json!({ "row": row, "col": 0, "subcol": subcol, "value": ctrl_val }));
            edits.push(json!({ "row": row, "col": 1, "subcol": subcol, "value": trt_val }));
        }
    }
    session.execute("table.setCells", json!({ "sheet_id": "data-1", "edits": edits }))?;
    session.execute(
        "info.setNote",
        json!({
            "sheet_id": "data-1",
            "text": "Synthetic hierarchical study: 2 groups x 3 biological subjects (subcolumns) x 4 technical reads (rows).\n\nNested t-test models subject-level variance so technical replicates do not inflate degrees of freedom.",
        }),
    )?;
    Ok(())
}

fn complete_nested_t_test(session: &mut Session) -> Result<(), EngineError> {
    let nested_kind = AnalysisKind::NestedComparison(NestedAnalysisSpec {
        two_group_t_test: true,
        df_method: MixedModelDfMethod::KenwardRoger,
        multiplicity: MultiplicitySpec::default(),
    });
    session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "data-1",
            "title": "Nested t-Test (REML)",
            "kind": nested_kind,
        }),
    )?;

    session.execute(
        "graph.create",
        json!({
            "sheet_id": "graph-1",
            "data_sheet_id": "data-1",
            "title": "Nested Subject & Technical Replicates",
            "kind": "grouped",
            "option_id": "grouped.interleaved",
        }),
    )?;
    session.execute(
        "graph.setAxes",
        json!({
            "sheet_id": "graph-1",
            "frame_preset": "open_l",
            "x_axis": { "title": "Biological Subjects by Group" },
            "y_axis": { "title": "Measurement (AU)" },
        }),
    )?;
    session.execute("sheet.select", json!({ "sheet_id": "graph-1" }))?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 10. Multi-Panel Publication Figure (Layout)
// ---------------------------------------------------------------------------

fn seed_publication_figure_layout(session: &mut Session) -> Result<(), EngineError> {
    // Panel A source: XY dose-response
    seed_dose_response_4pl(session)?;

    // Panel B source: Column efficacy summary
    session.execute(
        "sheet.createData",
        json!({
            "sheet_id": "data-2",
            "title": "Endpoint Efficacy Summary",
            "kind": TableKind::Column,
            "cols": 3,
            "rows": 6,
            "auto_graph": false,
            "auto_info": false,
        }),
    )?;
    session.execute("table.setTitles", json!({ "sheet_id": "data-2", "titles": ["Vehicle", "Compound A", "Compound B"] }))?;
    // Match Panel A's 100 nM (-7.0 log M) responses: Compound A mean = 9.4%, Compound B mean = 48.6% (`CB-1861`).
    let eff: [[f64; 6]; 3] = [
        [99.2, 101.5, 97.8, 100.4, 98.6, 102.1],
        [8.7, 10.4, 9.1, 8.9, 10.1, 9.2],
        [46.9, 50.4, 48.5, 47.6, 49.8, 48.4],
    ];
    let mut edits = Vec::with_capacity(18);
    for (col, vals) in eff.iter().enumerate() {
        for (row, &val) in vals.iter().enumerate() {
            edits.push(json!({ "row": row, "col": col, "subcol": 0, "value": val }));
        }
    }
    session.execute("table.setCells", json!({ "sheet_id": "data-2", "edits": edits }))?;
    Ok(())
}

fn complete_publication_figure_layout(session: &mut Session) -> Result<(), EngineError> {
    // Panel A: fitted 4PL curve
    complete_dose_response_4pl(session)?;

    // Panel B: One-Way ANOVA + column bar-with-points graph
    let anova_kind = AnalysisKind::OneWayAnova(OneWayAnovaSpec {
        method: OneWayMethod::OrdinaryAnova,
        mixed_effects_reml: false,
        df_method: MixedModelDfMethod::default(),
        residual_covariance: ResidualCovariance::default(),
        compute_effect_sizes: true,
        multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
        ..OneWayAnovaSpec::default()
    });
    let anova_out = session.execute(
        "analysis.run",
        json!({
            "source_sheet_id": "data-2",
            "title": "Endpoint Efficacy ANOVA",
            "kind": anova_kind,
        }),
    )?;
    let anova_res_id = extract_result_sheet_id(session, &anova_out.payload);

    session.execute(
        "graph.create",
        json!({
            "sheet_id": "graph-2",
            "data_sheet_id": "data-2",
            "title": "Endpoint Efficacy at 100 nM",
            "kind": "column",
            "option_id": "col.bar_replicates",
        }),
    )?;
    session.execute(
        "graph.addComparisonBrackets",
        json!({
            "sheet_id": "graph-2",
            "result_sheet_id": anova_res_id,
            "significant_only": true,
        }),
    )?;
    session.execute(
        "graph.setAxes",
        json!({
            "sheet_id": "graph-2",
            "frame_preset": "open_l",
            "x_axis": { "title": "Treatment" },
            "y_axis": { "title": "Residual Activity (%)" },
        }),
    )?;

    // Compose 2-panel journal LayoutSheet
    session.execute(
        "layout.create",
        json!({
            "sheet_id": "layout-1",
            "title": "Figure 1 — Dose-Response & Efficacy",
            "width": 174.0,
            "height": 90.0,
            "unit": "mm",
            "grid_template": [1, 2],
            "align_plot_origins": true,
            "panel_badges": "uppercase",
        }),
    )?;
    session.execute(
        "layout.addPanel",
        json!({
            "sheet_id": "layout-1",
            "graph_sheet_id": "graph-1",
            "row": 0,
            "col": 0,
        }),
    )?;
    session.execute(
        "layout.addPanel",
        json!({
            "sheet_id": "layout-1",
            "graph_sheet_id": "graph-2",
            "row": 0,
            "col": 1,
        }),
    )?;
    session.execute("sheet.select", json!({ "sheet_id": "layout-1" }))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{ResultStatus, SheetId};

    #[test]
    fn all_ten_examples_build_clean_in_starter_and_complete_modes() {
        assert_eq!(EXAMPLE_PROJECTS.len(), 10, "expected 10 canonical workflow examples");
        for spec in EXAMPLE_PROJECTS {
            assert_eq!(ExampleProjectId::from_slug(spec.slug), Some(spec.id), "slug round-trip for {}", spec.slug);

            let starter = build_example_session_with_mode(spec.id, ExampleOpenMode::StarterData)
                .unwrap_or_else(|e| panic!("starter build failed for {}: {e}", spec.slug));
            assert!(!starter.is_dirty(), "starter {} must start clean", spec.slug);
            assert!(starter.file_path().is_none(), "starter {} must be untitled", spec.slug);
            assert_eq!(starter.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("data-1"));
            assert!(!starter.document().data_sheets.is_empty(), "starter {} must have data-1", spec.slug);
            assert!(starter.document().result_sheets.is_empty(), "starter {} must not pre-run analyses", spec.slug);

            let complete = build_example_session_with_mode(spec.id, ExampleOpenMode::CompleteProject)
                .unwrap_or_else(|e| panic!("complete build failed for {}: {e}", spec.slug));
            assert!(!complete.is_dirty(), "complete {} must start clean", spec.slug);
            assert!(complete.file_path().is_none(), "complete {} must be untitled", spec.slug);
            assert!(!complete.document().result_sheets.is_empty(), "complete {} must have result sheets", spec.slug);
            for rs in &complete.document().result_sheets {
                assert!(matches!(rs.status, ResultStatus::UpToDate), "complete {} result `{}` must be UpToDate", spec.slug, rs.title());
            }
        }
    }

    #[test]
    fn dose_response_4pl_example_builds_clean_and_refits_on_edit() {
        let mut session = build_example_session(ExampleProjectId::DoseResponse4pl).expect("4PL example recipe should succeed");
        assert!(!session.is_dirty());
        assert_eq!(session.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("graph-1"));

        let res = session.document().result_sheets.first().expect("4PL result sheet must exist");
        let res_id = res.id.clone();
        assert!(matches!(res.status, ResultStatus::UpToDate));
        assert_eq!(res.fitted_curves.len(), 2);
        assert!(res.fitted_curves.iter().all(|c| c.converged));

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
        assert!((-8.5..=-7.9).contains(&ic50_a_before), "Compound A LogIC50 near -8.2, got {ic50_a_before}");
        assert!((-7.4..=-6.8).contains(&ic50_b_before), "Compound B LogIC50 near -7.1, got {ic50_b_before}");

        session
            .execute("table.setCell", json!({ "sheet_id": "data-1", "row": 4, "col": 0, "subcol": 0, "value": 92.0 }))
            .expect("live cell edit must succeed");
        let ic50_a_after = find_log_ic50(&session, 0);
        assert!((ic50_a_after - ic50_a_before).abs() > 0.05);
    }

    #[test]
    fn kaplan_meier_survival_example_builds_clean_and_recomputes_on_edit() {
        let mut session = build_example_session(ExampleProjectId::KaplanMeierSurvival).expect("KM example recipe should succeed");
        assert!(!session.is_dirty());
        let res_id = session.document().result_sheets.first().expect("KM result sheet").id.clone();
        let find_p = |s: &Session| -> f64 {
            s.document()
                .result_sheet(&res_id)
                .expect("KM result")
                .scalars
                .iter()
                .find(|sc| sc.key == "Log-rank P value")
                .map(|sc| sc.value)
                .expect("Log-rank P value")
        };
        let p_before = find_p(&session);
        assert!(p_before > 0.0 && p_before < 0.05, "expected significant log-rank P, got {p_before}");

        session.execute("table.setCell", json!({ "sheet_id": "data-1", "row": 0, "col": 0, "subcol": 0, "value": 0 })).expect("live edit");
        let p_after = find_p(&session);
        assert!((p_after - p_before).abs() > 1e-4);
    }

    #[test]
    fn tutorial_expected_summary_scalars_match_engine_outputs() {
        // One-Way ANOVA
        let anova = build_example_session(ExampleProjectId::OneWayAnovaTukey).expect("ANOVA");
        let rs = anova.document().result_sheets.first().expect("ANOVA result");
        let f_stat = rs.scalars.iter().find(|s| s.key == "F").map(|s| s.value).expect("ANOVA F");
        let p_val = rs.scalars.iter().find(|s| s.key == "P value").map(|s| s.value).expect("ANOVA P");
        assert!(f_stat > 200.0 && p_val < 1e-4, "expected strong ANOVA effect, got F={f_stat}, P={p_val}");

        // Two-Group Welch t-test
        let tg = build_example_session(ExampleProjectId::TwoGroupComparison).expect("TwoGroup");
        let rs = tg.document().result_sheets.first().expect("TwoGroup result");
        let p_val = rs.scalars.iter().find(|s| s.key == "PValue").map(|s| s.value).expect("Welch PValue");
        assert!(p_val < 0.001, "expected significant Welch t-test, got P={p_val}");

        // Linear Regression
        let lr = build_example_session(ExampleProjectId::LinearRegressionEquation).expect("LinearReg");
        let rs = lr.document().result_sheets.first().expect("LinearReg result");
        let r2 = rs.scalars.iter().find(|s| s.key.eq_ignore_ascii_case("R squared") || s.key == "R^2").map(|s| s.value);
        assert!(r2.is_none_or(|v| v > 0.99), "expected high calibration R^2, got {r2:?}");

        // Publication Figure Layout
        let lay = build_example_session(ExampleProjectId::PublicationFigureLayout).expect("Layout");
        assert_eq!(lay.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("layout-1"));
        assert_eq!(lay.document().layout_sheets.len(), 1);

        // Contingency & ROC
        let cr = build_example_session(ExampleProjectId::ContingencyAndRoc).expect("Contingency+ROC");
        assert_eq!(cr.document().result_sheets.len(), 2);
        let or_val = cr.document().result_sheets[0].scalars.iter().find(|s| s.key == "Odds ratio").map(|s| s.value).expect("OR");
        assert!((or_val - 6.1515).abs() < 0.01, "expected OR ~6.1515, got {or_val}");
        let auc_val =
            cr.document().result_sheets[1].scalars.iter().find(|s| s.key == "Area under ROC curve (AUC)").map(|s| s.value).expect("ROC AUC");
        assert!((auc_val - 0.96).abs() < 0.005, "expected AUC ~0.96, got {auc_val}");

        // Nested t-test
        let nt = build_example_session(ExampleProjectId::NestedTTest).expect("Nested");
        let nt_rs = nt.document().result_sheets.first().expect("Nested result");
        let nt_df = nt_rs.scalars.iter().find(|s| s.key == "Group denominator df").map(|s| s.value).expect("Nested df");
        assert!((nt_df - 4.0).abs() < 0.01, "expected Nested df=4, got {nt_df}");
        let nt_p = nt_rs.scalars.iter().find(|s| s.key == "P value (groups)").map(|s| s.value).expect("Nested P");
        assert!((nt_p - 0.0024).abs() < 0.001, "expected Nested P ~0.0024, got {nt_p}");
    }
}
