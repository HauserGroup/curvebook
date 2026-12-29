//! Generated registry of statistical default rationales and compiled CurveBook defaults.

use std::fmt::Write as _;
use std::path::Path;

use curvebook_doc::analysis::{ALL_ANALYSIS_DESCRIPTORS, AnalysisKindId};
use curvebook_doc::{
    ALL_STATISTICAL_DEFAULT_RATIONALES, AncovaSpec, AreaUnderCurveSpec, AxisScale, BlandAltmanSpec, CmhSpec, CompetingRisksSpec, ConfidenceLevel,
    ContingencyMethod, DataSheet, DescriptiveSpec, ErrorBarSpec, FactorialAnovaSpec, FractionOfTotalSpec, FramePreset, FrequencyDistributionSpec,
    GlmSpec, GraphSpec, LayoutSpec, LeveneTestSpec, LinearRegressionSpec, MonteCarloSpec, MultipleRowTestsSpec, NestedAnalysisSpec, OneWayAnovaSpec,
    PValueFormat, PValueStackSpec, PassingBablokSpec, PowerAnalysisSpec, RowStatisticsSpec, SMALL_N_ERROR_BAR_LIMIT, SimpleLogisticSpec,
    SplineLowessSpec, SubcolumnMode, TableArchetype, TwoGroupSpec, XyTable,
};
use curvebook_palette::PaletteId;

use super::super::markdown::escape_html as eh;
use super::equations::{describe_fit_method, describe_weighting_scheme};
use super::graphs::{describe_axis_scale, describe_frame_preset};
use super::{AzEntry, ExpectedCoverage, PageBuilder, RegistryPageSpec, code, format_json_default};

fn analysis_default_summary(id: AnalysisKindId) -> (String, String) {
    match id {
        AnalysisKindId::Transform => (
            String::from("Math transform (error_propagation=ReplicateEndpoints; shorthand omitting transform keys defaults to log10 on Y)"),
            String::from("None"),
        ),
        AnalysisKindId::DescriptiveStats => {
            let s = DescriptiveSpec::for_new_analysis();
            (
                format!(
                    "5 core summary groups; normality battery={}, quantile={:?}, trim={:.0}%",
                    s.run_normality_battery,
                    s.quantile_estimator,
                    s.trim_proportion * 100.0
                ),
                String::from("None"),
            )
        }
        AnalysisKindId::OutlierDetection => (String::from("ROUT (Q = 1%) or Grubbs ESD (alpha = 0.05)"), String::from("FDR Q = 1% (ROUT)")),
        AnalysisKindId::TwoGroupComparison => {
            let s = TwoGroupSpec::default();
            (
                format!("method={:?}, two_tailed={}, effect_sizes={}", s.method, s.two_tailed, s.compute_effect_sizes),
                String::from("None (Holm–Bonferroni for multi-column one-sample tests)"),
            )
        }
        AnalysisKindId::BlandAltman => {
            let s = BlandAltmanSpec::default();
            (format!("difference (percent_difference={}), columns {} vs {}", s.percent_difference, s.column_a, s.column_b), String::from("None"))
        }
        AnalysisKindId::MultipleRowTTests => {
            let s = MultipleRowTestsSpec::default();
            (
                format!("Welch unpaired (paired={}, nonparametric={}, assume_equal_sd={})", s.paired, s.nonparametric, s.assume_equal_sd),
                format!("{:?} (Q = {:.2})", s.multiplicity.method, s.multiplicity.threshold),
            )
        }
        AnalysisKindId::PassingBablok => {
            let s = PassingBablokSpec::default();
            (format!("nonparametric slope/intercept (columns {} vs {})", s.x_column, s.y_column), String::from("None"))
        }
        AnalysisKindId::OneWayAnova => {
            let s = OneWayAnovaSpec::default();
            (
                format!("method={:?}, df={:?}, effect_sizes={}", s.method, s.df_method, s.compute_effect_sizes),
                format!("{:?} (FWER)", s.multiplicity.method),
            )
        }
        AnalysisKindId::FactorialAnova => {
            let s = FactorialAnovaSpec::default();
            (
                format!("ss={:?}, rm={:?}, df={:?}, reml_on_missing={}", s.ss_type, s.repeated_measures, s.df_method, s.fit_reml_on_missing),
                format!("{:?} (opt-in Holm–Bonferroni when target factor chosen)", s.multiplicity.method),
            )
        }
        AnalysisKindId::NestedComparison => {
            let s = NestedAnalysisSpec::default();
            (
                format!("REML hierarchical mixed model, df={:?}, two_group_t_test={}", s.df_method, s.two_group_t_test),
                format!("{:?} (Tukey / Dunnett FWER opt-in on nested ANOVA)", s.multiplicity.method),
            )
        }
        AnalysisKindId::Contingency => {
            let m = ContingencyMethod::default();
            (format!("default method={m:?}; Wilson 95% CIs on 2×2 diagnostic metrics"), String::from("None"))
        }
        AnalysisKindId::Survival => (
            String::from("Kaplan–Meier with log-rank Mantel–Cox & asymmetrical log-log Greenwood CI"),
            String::from("Holm–Bonferroni pairwise for 3+ cohorts"),
        ),
        AnalysisKindId::RocCurve => (String::from("DeLong / Wilson AUC 95% CI, Youden J exploratory cutoff"), String::from("None")),
        AnalysisKindId::GeneralizedLinearModel => {
            let s = GlmSpec::default();
            (format!("family={:?}, compute_vif={}, ci_method={:?}", s.family, s.compute_vif, s.ci_method), String::from("None"))
        }
        AnalysisKindId::Multivariate => (
            String::from("Standardized correlation/PCA, K-means++ multi-start, MICE"),
            String::from("None (Benjamini–Hochberg FDR on correlation matrix)"),
        ),
        AnalysisKindId::LinearRegression => {
            let s = LinearRegressionSpec::default();
            (
                format!(
                    "OLS (deming={}), confidence_bands={}, prediction_bands={}, replicate_mode={:?}",
                    s.deming_model_ii, s.confidence_bands, s.prediction_bands, s.replicate_fit_mode
                ),
                String::from("None"),
            )
        }
        AnalysisKindId::NonlinearRegression => {
            let cfg = curvebook_fit::SolverConfig::default();
            let (mk, _) = describe_fit_method(cfg.method);
            let (wk, _) = describe_weighting_scheme(cfg.weighting);
            (format!("method={mk}, weighting={wk}, profile_ci={}, bands={}", cfg.compute_profile_ci, cfg.compute_bands), String::from("None"))
        }
        AnalysisKindId::PValueStack => {
            let s = PValueStackSpec::default();
            (format!("threshold={:.2}", s.threshold), format!("{:?}", s.method))
        }
        AnalysisKindId::PowerAnalysis => {
            let s = PowerAnalysisSpec::default();
            let pwr = s.target_power.map_or_else(|| String::from("none"), |v| format!("{v:.2}"));
            (format!("alpha={:.2}, target_power={pwr}, tail_mode={:?}", s.alpha, s.tail_mode), String::from("None"))
        }
        AnalysisKindId::SimpleLogisticRegression => {
            let s = SimpleLogisticSpec::default();
            (
                format!(
                    "cutoff={:.2}, confidence_bands={}, row_classification={}",
                    s.classification_cutoff, s.confidence_bands, s.emit_row_classification
                ),
                String::from("None"),
            )
        }
        AnalysisKindId::FitSplineLowess => {
            let s = SplineLowessSpec::default();
            (format!("method={:?}, segments={}", s.method, s.segment_count), String::from("None"))
        }
        AnalysisKindId::LeveneTest => {
            let s = LeveneTestSpec::default();
            (format!("center={:?} (Brown–Forsythe median)", s.center), String::from("None"))
        }
        AnalysisKindId::AreaUnderCurve => {
            let s = AreaUnderCurveSpec::default();
            (format!("baseline={:?}, min_peak_height={}", s.baseline, s.min_peak_height), String::from("None"))
        }
        AnalysisKindId::ImportedSnapshot => (String::from("Read-only imported snapshot (preserves foreign result)"), String::from("None")),
        AnalysisKindId::RowStatistics => {
            let s = RowStatisticsSpec::default();
            (format!("summary={:?}", s.summary), String::from("None"))
        }
        AnalysisKindId::FractionOfTotal => {
            let s = FractionOfTotalSpec::default();
            (format!("denominator={:?}, output_percent={}", s.denominator, s.output_percent), String::from("None"))
        }
        AnalysisKindId::CurveCalculus => (String::from("First derivative / trapezoidal integral / Savitzky–Golay"), String::from("None")),
        AnalysisKindId::MonteCarloSimulation => {
            let s = MonteCarloSpec::default();
            (format!("seed={}, iterations={}, exclude_flagged_fits={}", s.seed, s.iterations, s.exclude_flagged_fits), String::from("None"))
        }
        AnalysisKindId::FrequencyDistribution => {
            let s = FrequencyDistributionSpec::default();
            (format!("binning={:?}, output={:?}, histogram={}", s.binning_rule, s.output_mode, s.create_histogram_graph), String::from("None"))
        }
        AnalysisKindId::Ancova => {
            let s = AncovaSpec::default();
            (
                format!("ss={:?}, test_slopes={}, effect_sizes={}", s.ss_type, s.test_homogeneity_of_slopes, s.compute_effect_sizes),
                format!("{:?}", s.multiplicity.method),
            )
        }
        AnalysisKindId::Manova => (String::from("Pillai's trace, Wilks' Lambda, Hotelling–Lawley, Roy's root, Box's M"), String::from("None")),
        AnalysisKindId::CompetingRisks => {
            let s = CompetingRisksSpec::default();
            (format!("Aalen–Johansen CIF, Gray rho={}, log_log_ci={}", s.gray_rho, s.log_log_ci), String::from("None"))
        }
        AnalysisKindId::CochranMantelHaenszel => {
            let s = CmhSpec::default();
            (format!("continuity_correction={}, Breslow–Day/Woolf homogeneity", s.continuity_correction), String::from("None"))
        }
    }
}

fn collect_schema_defaults(schema_name: &str, val: &serde_json::Value, out: &mut Vec<(String, String, serde_json::Value, String)>) {
    let mut push_props = |prefix: &str, props: &serde_json::Map<String, serde_json::Value>| {
        for (key, pv) in props {
            if let Some(def) = pv.get("default") {
                let path = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
                let desc = pv.get("description").and_then(serde_json::Value::as_str).unwrap_or("—").to_owned();
                out.push((schema_name.to_owned(), path, def.clone(), desc));
            }
        }
    };
    if let Some(props) = val.get("properties").and_then(serde_json::Value::as_object) {
        push_props("", props);
    }
    if let Some(defs) = val.get("$defs").and_then(serde_json::Value::as_object) {
        for (def_name, def_val) in defs {
            if let Some(props) = def_val.get("properties").and_then(serde_json::Value::as_object) {
                push_props(def_name, props);
            }
        }
    }
}

pub(super) fn build_defaults_page(root: &Path, az: &mut Vec<AzEntry>, expected: &mut ExpectedCoverage) -> Result<RegistryPageSpec, String> {
    let mut p = PageBuilder::new(
        "registry/defaults.html",
        "Defaults and rationales registry",
        "Compiled statistical, curve-fitting, graphing, layout, and schema defaults with peer-reviewed rationales and reviewer-ready wording.",
        32_768,
        az,
    );
    let _ = writeln!(
        p.body,
        "<p class=\"lead\">Live compiled registry of <strong>{}</strong> statistical and figure default rationales from <code>ALL_STATISTICAL_DEFAULT_RATIONALES</code>, alongside compiled Rust <code>Default</code> solver, graph, layout, analysis, and JSON Schema values.</p>\n<p>For a plain-language scientist explanation of why CurveBook starts here and when to switch, see <a href=\"../defaults.html\">Why CurveBook chooses these defaults</a>.</p>",
        ALL_STATISTICAL_DEFAULT_RATIONALES.len()
    );

    p.heading(2, "default-rationales", "Statistical & Figure Default Rationales");
    for entry in ALL_STATISTICAL_DEFAULT_RATIONALES {
        let anchor = p.record(&mut expected.default_rationales, format!("default-{}", entry.id), entry.title, "Default Rationale");
        let _ = writeln!(
            p.body,
            "<div class=\"entry-card\" id=\"{anchor}\" tabindex=\"-1\">\n  <h4>{}</h4>\n  <div class=\"badge-row\"><span class=\"badge\">id: {}</span></div>\n  <p><strong>Rationale:</strong> {}</p>\n  <p><strong>When it applies:</strong> {}</p>\n  <blockquote><p><strong>Reviewer wording:</strong> {}</p></blockquote>\n</div>",
            eh(entry.title),
            eh(entry.id),
            eh(entry.brief_rationale),
            eh(entry.when_it_applies),
            eh(entry.reviewer_sentence),
        );
    }

    p.heading(2, "solver-defaults", "Nonlinear Solver Defaults (SolverConfig::default)");
    let cfg = curvebook_fit::SolverConfig::default();
    let (fit_method_key, fit_method_desc) = describe_fit_method(cfg.method);
    let (weight_key, weight_desc) = describe_weighting_scheme(cfg.weighting);
    p.table(&["Setting", "Compiled Default", "Notes"], |p| {
        for (name, val, note) in [
            ("Fitting method", code(fit_method_key), eh(fit_method_desc)),
            ("Weighting scheme", code(weight_key), eh(weight_desc)),
            ("Confidence level", code(&format!("{}%", cfg.confidence.percent())), format!("Two-sided alpha = {:.2}", cfg.confidence.alpha())),
            ("Max iterations", code(&cfg.max_iters.to_string()), String::from("Levenberg–Marquardt / IRLS outer iteration cap.")),
            ("Profile-likelihood CIs", code(&cfg.compute_profile_ci.to_string()), String::from("Asymmetric Venzon–Moolgavkar intervals.")),
            ("Hougaard skewness (g1)", code(&cfg.compute_hougaard.to_string()), String::from("Directional curvature diagnostic per free parameter.")),
            ("Confidence bands", code(&cfg.compute_bands.to_string()), String::from("Mean-response confidence ribbon along curve overlay.")),
            ("Prediction bands", code(&cfg.compute_prediction_bands.to_string()), String::from("Opt-in future single-observation interval band.")),
            ("Simplex warm start", code(&cfg.use_simplex_warm_start.to_string()), String::from("Nelder–Mead derivative-free warm-start pass.")),
            (
                "Curve overlay segments",
                code(&cfg.curve_overlay_segments.to_string()),
                String::from("Adaptive polyline subdivision count for smooth curves."),
            ),
        ] {
            p.tr(None, &[&eh(name), &val, &note]);
        }
    });

    p.heading(2, "graph-figure-defaults", "Graph, Error-Bar & Layout Defaults");
    let def_palette = PaletteId::default();
    let (def_frame_id, def_frame_desc) = describe_frame_preset(FramePreset::default());
    let (def_scale_id, def_scale_label, def_scale_desc) = describe_axis_scale(AxisScale::default());
    let def_err = ErrorBarSpec::default();
    let def_canvas = XyTable::new(SubcolumnMode::Single, 1, 2)
        .and_then(|t| DataSheet::new("sample", "Sample", TableArchetype::Xy(t)))
        .map(|ds| GraphSpec::default_for_data_sheet(&ds).canvas_size_pt)
        .map_err(|e| format!("construct default GraphSpec: {e}"))?;
    let def_layout = LayoutSpec::default();
    let def_conf = ConfidenceLevel::default();
    let def_pfmt = PValueFormat::default();
    p.table(&["Area", "Compiled Default", "Details"], |p| {
        for (area, val, detail) in [
            ("Qualitative palette", code(def_palette.label()), String::from("Adapted from Paul Tol's Muted scheme with dark ink outlines.")),
            ("Axis frame preset", code(def_frame_id), eh(def_frame_desc)),
            ("Axis scale", code(&format!("{def_scale_label} ({def_scale_id})")), eh(def_scale_desc)),
            (
                "Error bar metric & small-n rule",
                code(&format!("{:?} / {:?}", def_err.metric, def_err.small_n)),
                format!("Two-sided 95% CI; omitted automatically on new group graphs when n &lt;= {SMALL_N_ERROR_BAR_LIMIT}."),
            ),
            (
                "Standalone graph canvas",
                code(&format!("{} × {} pt", def_canvas.width, def_canvas.height)),
                String::from("3.5 × 2.5 in (88.9 × 63.5 mm), solid opaque background."),
            ),
            (
                "Page layout canvas",
                code(&format!("{} × {} mm", def_layout.width, def_layout.height)),
                String::from("Double-column journal width preset (DoubleColumn174Mm)."),
            ),
            (
                "Analysis confidence & P display",
                code(&format!("{}% · {:?} · stars=false", def_conf.percent(), def_pfmt)),
                String::from("Exact numeric P values lead; significance stars are opt-in."),
            ),
        ] {
            p.tr(None, &[&eh(area), &val, &detail]);
        }
    });

    p.heading(2, "analysis-defaults", "Per-Analysis Default Configurations");
    let conf_pct = format!("{}%", def_conf.percent());
    p.table(&["Analysis Kind", "Confidence", "Compiled Default Method / Options", "Multiplicity Default"], |p| {
        for desc in ALL_ANALYSIS_DESCRIPTORS {
            let (opts, mult) = analysis_default_summary(desc.id);
            let label = format!("{} ({})", eh(desc.title), code(desc.slug));
            p.tr(Some(&format!("analysis-default-{}", desc.slug)), &[&label, &code(&conf_pct), &eh(&opts), &eh(&mult)]);
        }
    });

    p.heading(2, "schema-defaults", "Persisted Schema Defaults (preferences & batch-v1)");
    let mut schema_rows = Vec::new();
    for file in ["preferences.schema.json", "batch-v1.schema.json"] {
        let raw = std::fs::read_to_string(root.join("docs/schemas").join(file)).map_err(|e| format!("read docs/schemas/{file}: {e}"))?;
        let val: serde_json::Value = serde_json::from_str(&raw).map_err(|e| format!("parse docs/schemas/{file}: {e}"))?;
        collect_schema_defaults(file, &val, &mut schema_rows);
    }
    p.table(&["Schema", "Property", "Default", "Description"], |p| {
        for (schema_file, prop, def_val, desc) in &schema_rows {
            p.tr(None, &[&code(schema_file), &code(prop), &format_json_default(def_val), &eh(desc)]);
        }
    });

    Ok(p.finish())
}
