//! Unit tests for the `honest-methods` oracle covering all 7 honesty dimensions across
//! PlainText, Markdown, and LaTeX as well as `Methods` and `FullReport` scopes.

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistItem, ChecklistStatus, ClusterDistance, ClusterLinkage, ContingencyMethod, ContingencySpec,
    CurveContrastAdjustment, CurveParameterContrastSpec, ErrorCode, FactorialAnovaSpec, FormulaTerm, KMeansAlgorithm, LognormalRowTestMode,
    ModelFormulaSpec, MultipleRowTestsSpec, MultiplicityMethod, MultiplicitySpec, MultivariateSpec, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod,
    RepeatedMeasuresDesign, ResultCell, ResultProvenance, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
    RmSphericityCorrection, RocCiMethod, RocSpec, RuntimePValueMethod, SheetId, SumOfSquaresType, TwoGroupMethod, TwoGroupSpec,
};
use curvebook_math::ConfidenceLevel;

use super::{check_methods_report_honesty, check_result_sheet_label_honesty};

fn make_sheet(id: &str, kind: AnalysisKind) -> ResultSheet {
    let spec = AnalysisSpec::new(SheetId::new(id), SheetId::new("ds-1"), kind).unwrap_or_else(|e| panic!("AnalysisSpec::new: {e}"));
    let mut sheet = ResultSheet::new(spec).unwrap_or_else(|e| panic!("ResultSheet::new: {e}"));
    sheet.status = ResultStatus::UpToDate;
    sheet
}

fn p_cell(raw: f64) -> ResultCell {
    ResultCell::PValue { raw, formatted: format!("{raw:.4}"), stars: String::new() }
}

fn num_cell(value: f64) -> ResultCell {
    ResultCell::Number { value, prefix: None, units: None }
}

fn codes(violations: &[crate::metamorphic::CoherenceViolation]) -> Vec<&'static str> {
    violations.iter().map(|v| v.code).collect()
}

// ---------------------------------------------------------------------------
// 1. Status & staleness honesty (Failed, Imported, ImportedStale, Dirty, FrozenStale)
// ---------------------------------------------------------------------------

#[test]
fn status_and_staleness_catches_failed_imported_dirty_and_frozen_stale() {
    let mut sheet = make_sheet("r-status", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()));

    // Failed
    sheet.status = ResultStatus::Failed { code: ErrorCode::InsufficientData, message: "n < 2".to_owned() };
    assert!(!check_methods_report_honesty(&sheet, "Welch's t-test was performed.").is_empty());
    assert!(check_methods_report_honesty(&sheet, "Analysis failed in CurveBook (InsufficientData): did not produce results.").is_empty());

    // Dirty
    sheet.status = ResultStatus::Dirty;
    assert!(codes(&check_methods_report_honesty(&sheet, "Welch's t-test was performed at alpha = 0.05.")).contains(&"staleness_undisclosed"));
    assert!(check_methods_report_honesty(&sheet, "Welch's t-test. Result status is pending recalculation (Dirty).").is_empty());

    // FrozenStale
    sheet.frozen = true;
    sheet.status = ResultStatus::FrozenStale;
    assert!(
        codes(&check_methods_report_honesty(&sheet, "Hypothesis testing was two-sided. Welch's unequal-variance t-test was performed."))
            .contains(&"staleness_undisclosed")
    );
    assert!(
        check_methods_report_honesty(
            &sheet,
            "Frozen snapshot (upstream data changed while frozen). Hypothesis testing was two-sided. Welch's unequal-variance t-test was performed."
        )
        .is_empty()
    );

    // ImportedStale
    sheet.frozen = false;
    sheet.status = ResultStatus::ImportedStale;
    sheet.provenance = ResultProvenance::Imported {
        source_format: "pzfx".to_owned(),
        original_kind_label: "One-way ANOVA".to_owned(),
        reason: "snapshot".to_owned(),
    };
    assert!(codes(&check_methods_report_honesty(&sheet, "Imported snapshot from .pzfx file.")).contains(&"staleness_undisclosed"));
    assert!(
        check_methods_report_honesty(&sheet, "Imported snapshot from .pzfx file. Snapshot is stale because upstream data changed after import.")
            .is_empty()
    );
}

// ---------------------------------------------------------------------------
// 2 & 3. Table headers, row labels, footnotes, multiplicity & comparison counts (`CB-1855`)
// ---------------------------------------------------------------------------

#[test]
fn unadjusted_kruskal_wallis_labelled_adjusted_is_caught_by_sheet_and_report_checks() {
    let mut sheet = make_sheet(
        "r-kw-lsd",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::KruskalWallis,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::KruskalWallis)
        }),
    );
    sheet.tabs.push(ResultTab {
        id: "multiple-comparisons".to_owned(),
        title: "Multiple Comparisons (Dunn)".to_owned(),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec!["Mean Rank Diff.".to_owned(), "Raw P".to_owned(), "Adjusted P".to_owned()],
        row_labels: vec!["A vs. B".to_owned(), "A vs. C".to_owned(), "B vs. C".to_owned()],
        rows: vec![
            vec![num_cell(3.0), p_cell(0.02), p_cell(0.02)],
            vec![num_cell(5.0), p_cell(0.01), p_cell(0.01)],
            vec![num_cell(2.0), p_cell(0.40), p_cell(0.40)],
        ],
        footnotes: vec![
            "Family: all pairwise comparisons (m = 3). Correction: Dunn (controls FWER at alpha = 0.0500; P values adjusted).".to_owned(),
        ],
    });

    let label_v = check_result_sheet_label_honesty(&sheet);
    let label_codes = codes(&label_v);
    assert!(label_codes.contains(&"table_header_dishonest"), "expected table_header_dishonest in {label_v:?}");
    assert!(label_codes.contains(&"table_footnote_dishonest"), "expected table_footnote_dishonest in {label_v:?}");

    // Fix the tab to honest unadjusted labels -> zero violations!
    sheet.tabs[0].column_headers[2] = "Unadjusted P".to_owned();
    sheet.tabs[0].footnotes[0] =
        "Family: all pairwise comparisons (m = 3); all 3 comparisons reported. Correction: None (unadjusted) (P values unadjusted).".to_owned();
    assert!(check_result_sheet_label_honesty(&sheet).is_empty(), "{:?}", check_result_sheet_label_honesty(&sheet));

    let honest_prose = "Independent rank distributions were compared using the nonparametric Kruskal-Wallis H test with tie correction. Multiple comparisons used unadjusted Dunn's nonparametric rank-sum pairwise z-tests (no multiplicity correction applied).";
    assert!(check_methods_report_honesty(&sheet, honest_prose).is_empty(), "{:?}", check_methods_report_honesty(&sheet, honest_prose));

    let dishonest_prose = "Independent rank distributions were compared using the nonparametric Kruskal-Wallis H test. Multiple comparisons used Bonferroni FWER correction at alpha = 0.05.";
    assert!(codes(&check_methods_report_honesty(&sheet, dishonest_prose)).contains(&"multiplicity_prose_mismatch"));
}

#[test]
fn multiplicity_correction_mismatch_and_comparison_count_mismatch_caught() {
    // Sidak executed (via TamhaneT2 on Kruskal-Wallis), but tab & prose falsely claim Scheffe, and count m=6 when 3 rows ran.
    let mut sheet = make_sheet(
        "r-kw-t2",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::KruskalWallis,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TamhaneT2, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::KruskalWallis)
        }),
    );
    sheet.tabs.push(ResultTab {
        id: "multiple-comparisons".to_owned(),
        title: "Multiple Comparisons (Scheffe)".to_owned(),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec!["Mean Rank Diff.".to_owned(), "Raw P".to_owned(), "Adjusted P".to_owned()],
        row_labels: vec!["A vs. B".to_owned(), "A vs. C".to_owned(), "B vs. C".to_owned()],
        rows: vec![
            vec![num_cell(3.0), p_cell(0.02), p_cell(0.058)],
            vec![num_cell(5.0), p_cell(0.01), p_cell(0.029)],
            vec![num_cell(2.0), p_cell(0.40), p_cell(0.784)],
        ],
        footnotes: vec!["Family: all pairwise comparisons (m = 6); all 6 comparisons reported. Correction: Scheffe.".to_owned()],
    });

    let prose = "Independent rank distributions were compared using the nonparametric Kruskal-Wallis H test. Multiple comparisons used Scheffe simultaneous adjustment across m = 6 comparisons.";
    let v = check_methods_report_honesty(&sheet, prose);
    let c = codes(&v);
    assert!(c.contains(&"multiplicity_label_mismatch"), "expected multiplicity_label_mismatch in {v:?}");
    assert!(c.contains(&"comparison_count_mismatch"), "expected comparison_count_mismatch in {v:?}");
    assert!(c.contains(&"multiplicity_prose_mismatch"), "expected multiplicity_prose_mismatch in {v:?}");
}

#[test]
fn curve_parameter_contrasts_unadjusted_and_fdr_header_dishonesty_caught() {
    let mut sheet = make_sheet(
        "r-nl-unadj",
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec {
            parameter_contrasts: Some(CurveParameterContrastSpec {
                adjustment: CurveContrastAdjustment::Unadjusted,
                ..CurveParameterContrastSpec::default()
            }),
            ..NonlinearFitSpec::new("log_agonist_vs_response_4pl")
        })),
    );
    sheet.tabs.push(ResultTab {
        id: "curve_parameter_contrasts".to_owned(),
        title: "Parameter Contrasts".to_owned(),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec!["Parameter".to_owned(), "Unadjusted P".to_owned(), "Adjusted P".to_owned()],
        row_labels: vec!["Top: B - A".to_owned()],
        rows: vec![vec![ResultCell::Text("Top".to_owned()), p_cell(0.03), p_cell(0.03)]],
        footnotes: Vec::new(),
    });
    assert!(codes(&check_result_sheet_label_honesty(&sheet)).contains(&"table_header_dishonest"));
}

// ---------------------------------------------------------------------------
// 4. Executed method, runtime P-value method & fallback honesty (`CB-2034`)
// ---------------------------------------------------------------------------

#[test]
fn runtime_p_value_method_and_fallbacks_are_enforced() {
    // 1. Brunner-Munzel Monte Carlo 500 draws, seed 42
    let mut bm = make_sheet(
        "r-bm",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::BrunnerMunzel,
            permutation_p: true,
            permutation_count: Some(500),
            permutation_seed: Some(42),
            ..TwoGroupSpec::default()
        }),
    );
    bm.p_value_method = Some(RuntimePValueMethod::MonteCarloPermutation { evaluations: 500, seed: Some(42) });

    let bad_bm = "Hypothesis testing was two-sided. A nonparametric two-sample Brunner-Munzel rank test was performed with exact enumeration over all 20 group splits.";
    assert!(codes(&check_methods_report_honesty(&bm, bad_bm)).contains(&"p_value_method_mismatch"));

    let wrong_count_bm = "Hypothesis testing was two-sided. A nonparametric two-sample Brunner-Munzel rank test was performed with a studentized permutation P value (Neubert & Brunner, 2007; 1000 seeded Monte Carlo permutations, seed 42).";
    assert!(codes(&check_methods_report_honesty(&bm, wrong_count_bm)).contains(&"permutation_count_mismatch"));

    let good_bm = "Hypothesis testing was two-sided. A nonparametric two-sample Brunner-Munzel rank test was performed with a studentized permutation P value (Neubert & Brunner, 2007; 500 seeded Monte Carlo permutations, seed 42).";
    assert!(check_methods_report_honesty(&bm, good_bm).is_empty(), "{:?}", check_methods_report_honesty(&bm, good_bm));

    // 2. Fisher exact fallback to AsymptoticChiSquare
    let mut fisher = make_sheet(
        "r-fisher-fb",
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::FisherExact, ..ContingencySpec::default() }),
    );
    fisher.p_value_method = Some(RuntimePValueMethod::AsymptoticChiSquare);
    let bad_fisher = "Categorical counts were evaluated using Fisher's exact conditional hypergeometric test.";
    let vf = codes(&check_methods_report_honesty(&fisher, bad_fisher));
    assert!(vf.contains(&"p_value_method_mismatch") && vf.contains(&"fallback_undisclosed"), "{vf:?}");
    let good_fisher = "Categorical counts were evaluated using asymptotic Pearson's chi-square contingency test (automatic fallback from Fisher's exact test because N > 1,000,000).";
    assert!(check_methods_report_honesty(&fisher, good_fisher).is_empty(), "{:?}", check_methods_report_honesty(&fisher, good_fisher));

    // 3. ROC Wilson CI fallback + ExactMannWhitneyRank
    let mut roc =
        make_sheet("r-roc-fb", AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None, ..RocSpec::default() }));
    roc.p_value_method = Some(RuntimePValueMethod::ExactMannWhitneyRank);
    roc.tabs.push(ResultTab {
        id: "roc-summary".to_owned(),
        title: "ROC Summary".to_owned(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec!["AUC".to_owned(), "CI method".to_owned()],
        row_labels: vec!["Cases vs Controls".to_owned()],
        rows: vec![vec![num_cell(1.0), ResultCell::Text("Wilson score".to_owned())]],
        footnotes: Vec::new(),
    });
    let bad_roc =
        "ROC curve analysis computed AUC with confidence intervals via DeLong nonparametric variance estimation and P values via the DeLong z-test.";
    let vr = codes(&check_methods_report_honesty(&roc, bad_roc));
    assert!(vr.contains(&"ci_method_mismatch") && vr.contains(&"p_value_method_mismatch"), "{vr:?}");
    let good_roc = "Diagnostic discrimination was quantified via ROC curve analysis, computing AUC with confidence intervals via Wilson score interval and P values against AUC = 0.5 via the exact Mann-Whitney rank test.";
    assert!(check_methods_report_honesty(&roc, good_roc).is_empty(), "{:?}", check_methods_report_honesty(&roc, good_roc));

    // 4. K-means Lloyd fallback on non-Euclidean distance
    let km = make_sheet(
        "r-km-lloyd",
        AnalysisKind::Multivariate(MultivariateSpec::Clustering {
            k_means_k: Some(3),
            distance: ClusterDistance::Manhattan,
            linkage: ClusterLinkage::Complete,
            k_sweep_max: None,
            consensus_optimal_k: false,
            kmeans_algorithm: KMeansAlgorithm::HartiganWong,
            cluster_direction: Default::default(),
            cut_height: None,
            emit_anova_tab: false,
        }),
    );
    let bad_km =
        "Unsupervised clustering used Manhattan distance with k-means++ partitioning using the Hartigan-Wong (1979) live-transfer algorithm.";
    assert!(codes(&check_methods_report_honesty(&km, bad_km)).contains(&"fallback_undisclosed"));
    let good_km = "Unsupervised clustering used Manhattan distance with k-means++ partitioning using Lloyd's algorithm (fallback from requested Euclidean-only algorithm).";
    assert!(check_methods_report_honesty(&km, good_km).is_empty(), "{:?}", check_methods_report_honesty(&km, good_km));

    // 5. Nonlinear NotNested override
    let mut nl = make_sheet("r-nl-notnested", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))));
    nl.checklist.push(ChecklistItem {
        assumption: "Model comparison nesting".to_owned(),
        status: ChecklistStatus::Violated,
        diagnostic_metric: Some("NotNested".to_owned()),
        explanation: "Candidate models are not nested.".to_owned(),
        remediation: None,
    });
    let bad_nl = "Nested model selection compared the primary model against Hill using the extra-sum-of-squares F-test.";
    assert!(codes(&check_methods_report_honesty(&nl, bad_nl)).contains(&"fallback_undisclosed"));
    let good_nl =
        "Requested nested model comparison was marked not applicable because the candidate models are not nested (use AICc for non-nested models).";
    assert!(check_methods_report_honesty(&nl, good_nl).is_empty(), "{:?}", check_methods_report_honesty(&nl, good_nl));
}

#[test]
fn reml_vs_classical_and_type_i_ss_mismatch_caught() {
    let mut sheet = make_sheet(
        "r-fac-reml",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            mixed_effects_reml: true,
            ss_type: SumOfSquaresType::TypeI,
            compute_effect_sizes: true,
            ..FactorialAnovaSpec::default()
        }),
    );
    sheet.tabs.push(ResultTab {
        id: "mixed-reml".to_owned(),
        title: "Mixed-Effects REML".to_owned(),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec!["Estimate".to_owned()],
        row_labels: vec!["Subject".to_owned()],
        rows: vec![vec![num_cell(1.2)]],
        footnotes: Vec::new(),
    });

    // CB-2034: claiming Type I (sequential) SS or partial eta-squared when REML ran.
    let bad = "Factorial comparisons used two-way factorial ANOVA with Type I (sequential) sums of squares and repeated measures matched across the row factor. Repeated-measures mixed-effects restricted maximum likelihood (REML) was fitted. Partial eta-squared and eta-squared effect sizes were calculated.";
    let v = codes(&check_methods_report_honesty(&sheet, bad));
    assert!(v.contains(&"estimator_mismatch"), "expected Type I REML mismatch in {v:?}");
    assert!(v.contains(&"effect_size_falsely_claimed"), "expected REML partial eta-squared false claim in {v:?}");

    let good = "Factorial comparisons used two-way factorial ANOVA with Type III (partial / marginal) sums of squares and repeated measures matched across the row factor. Repeated-measures mixed-effects restricted maximum likelihood (REML) was fitted. Effect sizes are not reported for REML mixed-effects fits.";
    assert!(check_methods_report_honesty(&sheet, good).is_empty(), "{:?}", check_methods_report_honesty(&sheet, good));
}

// ---------------------------------------------------------------------------
// 5. Ignored formula honesty (`CB-2030`)
// ---------------------------------------------------------------------------

#[test]
fn ignored_factorial_formula_reported_as_used_is_caught() {
    let mut sheet = make_sheet(
        "r-fac-formula",
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            three_way: true,
            repeated_measures: RepeatedMeasuresDesign::RowFactorMatched,
            formula: Some(ModelFormulaSpec {
                include_intercept: true,
                terms: vec![FormulaTerm::Main(0), FormulaTerm::Main(1), FormulaTerm::Main(2), FormulaTerm::Interaction2(0, 2)],
            }),
            ..FactorialAnovaSpec::default()
        }),
    );
    // Simulate engine ignoring the 4-term formula and fitting all 7 terms (as on `bb86c83f5`)!
    for key in ["Drug: F", "Dose: F", "Time: F", "Drug × Dose: F", "Drug × Time: F", "Dose × Time: F", "Drug × Dose × Time: F"] {
        sheet.scalars.push(ResultScalarEntry { key: key.to_owned(), data_set_index: None, value: 4.5, units: None });
    }

    let bad = "Factorial comparisons used three-way factorial ANOVA with Type III (partial / marginal) sums of squares and repeated measures matched across the row factor. An explicit selective-term model formula controlled included main effects and interactions.";
    assert!(codes(&check_methods_report_honesty(&sheet, bad)).contains(&"ignored_formula_reported_as_used"));

    // When engine ACTUALLY fits only the 4 requested terms and report names them -> honest!
    sheet.scalars.retain(|sc| matches!(sc.key.as_str(), "Drug: F" | "Dose: F" | "Time: F" | "Drug × Time: F"));
    let good = "Factorial comparisons used three-way factorial ANOVA with Type III (partial / marginal) sums of squares and repeated measures matched across the row factor. The fitted model contained only these terms: Drug, Dose, Time, Drug x Time.";
    assert!(check_methods_report_honesty(&sheet, good).is_empty(), "{:?}", check_methods_report_honesty(&sheet, good));
}

// ---------------------------------------------------------------------------
// 6. Effect-size omission & false-claim honesty (`CB-2035`), including FullReport isolation
// ---------------------------------------------------------------------------

#[test]
fn effect_size_omission_and_false_claim_caught_even_in_full_report_scope() {
    // 1. Welch ANOVA sheet has finite Eta squared, Omega squared, Cohen's f on `effect-sizes` tab (`bb86c83f5`),
    //    yet Methods section omits them — even inside a FullReport that embeds the table later!
    let mut welch = make_sheet(
        "r-welch-es",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::WelchAnova,
            compute_effect_sizes: true,
            ..OneWayAnovaSpec::for_method(OneWayMethod::WelchAnova)
        }),
    );
    welch.scalars.push(ResultScalarEntry { key: "Eta squared".to_owned(), data_set_index: None, value: 0.42, units: None });
    welch.scalars.push(ResultScalarEntry { key: "Omega squared".to_owned(), data_set_index: None, value: 0.35, units: None });
    welch.scalars.push(ResultScalarEntry { key: "Cohen's f".to_owned(), data_set_index: None, value: 0.85, units: None });
    welch.tabs.push(ResultTab {
        id: "effect-sizes".to_owned(),
        title: "Effect Sizes".to_owned(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec!["Eta squared (eta^2)".to_owned(), "Omega squared (omega^2)".to_owned(), "Cohen's f".to_owned()],
        row_labels: vec!["Treatment".to_owned()],
        rows: vec![vec![num_cell(0.42), num_cell(0.35), num_cell(0.85)]],
        footnotes: Vec::new(),
    });

    let full_report_omitting_in_methods = "\
# Statistical Methods and Results Report: Welch ANOVA

## Statistical and Mathematical Methods
Group means across independent conditions were compared using Welch's heteroscedastic one-way ANOVA (W; Welch 1951).

## Stored Results Summary
### Effect Sizes
| Measure / Row | Eta squared (eta^2) | Omega squared (omega^2) | Cohen's f |
| --- | --- | --- | --- |
| Treatment | 0.42 | 0.35 | 0.85 |
";
    let v = check_methods_report_honesty(&welch, full_report_omitting_in_methods);
    assert!(codes(&v).contains(&"effect_size_omitted"), "FullReport must isolate Methods prose so omission is caught: {v:?}");

    let honest_welch = "Group means across independent conditions were compared using Welch's heteroscedastic one-way ANOVA (W; Welch 1951). Eta-squared, omega-squared and Cohen's f are descriptive: they come from the classical one-way sums of squares, not from the unequal-variance test.";
    assert!(check_methods_report_honesty(&welch, honest_welch).is_empty(), "{:?}", check_methods_report_honesty(&welch, honest_welch));

    // 2. Constant-response ANOVA leaves effect sizes blank, yet prose falsely claims they were computed.
    let mut const_anova = make_sheet(
        "r-const",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            compute_effect_sizes: true,
            ..OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)
        }),
    );
    const_anova.tabs.push(ResultTab {
        id: "effect-sizes".to_owned(),
        title: "Effect Sizes".to_owned(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec!["Eta squared (eta^2)".to_owned()],
        row_labels: vec!["Treatment".to_owned()],
        rows: vec![vec![ResultCell::Empty]],
        footnotes: Vec::new(),
    });
    let bad_const = "Group means were compared using ordinary one-way ANOVA. Variance-explained effect sizes (eta-squared, omega-squared, and Cohen's f) were computed.";
    assert!(codes(&check_methods_report_honesty(&const_anova, bad_const)).contains(&"effect_size_falsely_claimed"));

    let good_const =
        "Group means were compared using ordinary one-way ANOVA. Effect sizes are undefined and not reported, because the response does not vary.";
    assert!(check_methods_report_honesty(&const_anova, good_const).is_empty(), "{:?}", check_methods_report_honesty(&const_anova, good_const));
}

// ---------------------------------------------------------------------------
// 7. Alpha/confidence level, sidedness, sphericity, pairing & checklist honesty
// ---------------------------------------------------------------------------

#[test]
fn alpha_confidence_sidedness_sphericity_and_pairing_mismatches_caught() {
    // 1. Non-default 99% / alpha = 0.01 + one-sided Greater
    let mut tg = make_sheet(
        "r-99-greater",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::WelchT,
            alternative: Some(AlternativeHypothesis::Greater),
            compute_effect_sizes: false,
            ..TwoGroupSpec::default()
        }),
    );
    tg.analysis.confidence_level = ConfidenceLevel::PERCENT_99;

    let bad = "Statistical analyses were performed with 95% confidence intervals and alpha = 0.05. Hypothesis testing was two-sided. Welch's unequal-variance t-test was performed.";
    let v = codes(&check_methods_report_honesty(&tg, bad));
    assert!(v.contains(&"confidence_level_mismatch"), "{v:?}");
    assert!(v.contains(&"alpha_mismatch"), "{v:?}");
    assert!(v.contains(&"sidedness_mismatch"), "{v:?}");

    // LaTeX honest report at 99% / alpha = 0.01 / one-sided Greater
    let good_latex = "Statistical analyses were performed with $99\\%$ confidence intervals and $\\alpha = 0.01$. Hypothesis testing was one-sided (pre-specified alternative: mean(A) - mean(B) > 0). Welch's unequal-variance t-test was performed.";
    assert!(check_methods_report_honesty(&tg, good_latex).is_empty(), "{:?}", check_methods_report_honesty(&tg, good_latex));

    // 2. Sphericity correction mismatch (Huynh-Feldt ran, prose claims Greenhouse-Geisser)
    let mut rm = make_sheet(
        "r-rm-hf",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            sphericity_correction: Some(RmSphericityCorrection::HuynhFeldt),
            ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
        }),
    );
    rm.scalars.push(ResultScalarEntry { key: "Greenhouse-Geisser epsilon".to_owned(), data_set_index: None, value: 0.88, units: None });
    let bad_sph = "Matched subject blocks were analyzed via classical repeated-measures one-way ANOVA with the Geisser-Greenhouse sphericity correction applied.";
    assert!(codes(&check_methods_report_honesty(&rm, bad_sph)).contains(&"sphericity_mismatch"));

    let good_sph = "Matched subject blocks were analyzed via classical repeated-measures one-way ANOVA with the Huynh-Feldt (1976) sphericity correction applied.";
    assert!(check_methods_report_honesty(&rm, good_sph).is_empty(), "{:?}", check_methods_report_honesty(&rm, good_sph));

    // 3. RatioPaired MultipleRowTTests checklist honesty (`CB-2034` class)
    let mut rp = make_sheet(
        "r-ratio-paired",
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            paired: false,
            lognormal_mode: LognormalRowTestMode::RatioPaired,
            ..MultipleRowTestsSpec::default()
        }),
    );
    rp.checklist.push(ChecklistItem {
        assumption: "Design".to_owned(),
        status: ChecklistStatus::Info,
        diagnostic_metric: None,
        explanation: "Independent observations across groups are assumed.".to_owned(),
        remediation: None,
    });
    assert!(codes(&check_result_sheet_label_honesty(&rp)).contains(&"checklist_dishonest"));
}

#[test]
fn additional_fallbacks_summary_row_labels_and_sample_accounting_caught() {
    use curvebook_doc::{
        AncovaSpec, DescriptiveSpec, FrequencyBinningRule, FrequencyDistributionSpec, GlmFamily, GlmSpec, ObservationAccounting,
        ObservationAccountingKind, RegressionCiMethod, SurvivalAnalysisSpec,
    };

    // 1. MultipleRowTTests unadjusted summary row falsely labelled "Minimum adjusted P / q"
    let mut mr = make_sheet(
        "r-mr-unadj",
        AnalysisKind::MultipleRowTTests(MultipleRowTestsSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..MultiplicitySpec::default() },
            ..MultipleRowTestsSpec::default()
        }),
    );
    mr.tabs.push(ResultTab {
        id: "multiple-row-summary".to_owned(),
        title: "Multiple Row t-Tests Summary".to_owned(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec!["A vs B".to_owned()],
        row_labels: vec!["Test family".to_owned(), "Minimum adjusted P / q".to_owned()],
        rows: vec![vec![ResultCell::Text("Welch unpaired t test".to_owned())], vec![p_cell(0.02)]],
        footnotes: Vec::new(),
    });
    assert!(codes(&check_result_sheet_label_honesty(&mr)).contains(&"table_label_dishonest"));

    // 2. Cox PH Wald fallback when ProfileLikelihood requested
    let mut cox = make_sheet(
        "r-cox-wald",
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2],
            reference_levels: Vec::new(),
            tie_method: curvebook_doc::CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: RegressionCiMethod::ProfileLikelihood,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
        }),
    );
    cox.tabs.push(ResultTab {
        id: "cox-beta-cis".to_owned(),
        title: "Cox Beta CIs".to_owned(),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec!["CI method".to_owned()],
        row_labels: vec!["X".to_owned()],
        rows: vec![vec![ResultCell::Text("Wald".to_owned())]],
        footnotes: Vec::new(),
    });
    let bad_cox = "Cox proportional hazards regression was fitted. Hazard-ratio and coefficient confidence intervals used asymmetrical profile partial likelihood.";
    assert!(codes(&check_methods_report_honesty(&cox, bad_cox)).contains(&"ci_method_mismatch"));
    let good_cox = "Cox proportional hazards regression was fitted. Profile-likelihood confidence intervals were requested, but asymptotic Wald confidence intervals were reported as a fallback.";
    assert!(check_methods_report_honesty(&cox, good_cox).is_empty(), "{:?}", check_methods_report_honesty(&cox, good_cox));

    // 3. GLM Logistic Wald fallback vs Profile likelihood claim
    let mut glm = make_sheet(
        "r-glm-wald",
        AnalysisKind::GeneralizedLinearModel(GlmSpec {
            family: GlmFamily::Logistic,
            ci_method: RegressionCiMethod::ProfileLikelihood,
            ..GlmSpec::default()
        }),
    );
    glm.tabs.push(ResultTab {
        id: "glm-logistic-ratios".to_owned(),
        title: "Odds Ratios".to_owned(),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec!["Odds ratio".to_owned(), "CI method".to_owned()],
        row_labels: vec!["X".to_owned()],
        rows: vec![vec![num_cell(2.1), ResultCell::Text("Wald".to_owned())]],
        footnotes: Vec::new(),
    });
    let bad_glm = "Multiple logistic regression reported odds ratios. Parameter confidence intervals used Venzon-Moolgavkar profile likelihood.";
    assert!(codes(&check_methods_report_honesty(&glm, bad_glm)).contains(&"ci_method_mismatch"));

    // 4. ANCOVA homogeneity-of-slopes skipped
    let ancova = make_sheet(
        "r-ancova",
        AnalysisKind::Ancova(AncovaSpec { test_homogeneity_of_slopes: true, compute_effect_sizes: false, ..AncovaSpec::default() }),
    );
    let bad_ancova = "One-way ANCOVA was fitted. Homogeneity of regression slopes was tested via the group-by-covariate interaction F-test.";
    assert!(codes(&check_methods_report_honesty(&ancova, bad_ancova)).contains(&"ignored_option_reported_as_used"));

    // 5. Frequency distribution binning fallback
    let mut freq = make_sheet(
        "r-freq",
        AnalysisKind::FrequencyDistribution(FrequencyDistributionSpec {
            binning_rule: FrequencyBinningRule::AutoFreedmanDiaconis,
            ..FrequencyDistributionSpec::default()
        }),
    );
    freq.checklist.push(ChecklistItem {
        assumption: "Binning rule".to_owned(),
        status: ChecklistStatus::Warn,
        diagnostic_metric: None,
        explanation: "Zero IQR triggered fallback to Scott's rule.".to_owned(),
        remediation: None,
    });
    let bad_freq = "Frequency distributions used the Freedman-Diaconis interquartile-range rule.";
    assert!(codes(&check_methods_report_honesty(&freq, bad_freq)).contains(&"fallback_undisclosed"));

    // 6. Descriptive stats missing normality + observation accounting excluded-cells contradiction
    let mut desc = make_sheet("r-desc", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()));
    let mut acc = ObservationAccounting::new(ObservationAccountingKind::Unpaired, 8);
    acc.excluded_cells = 2;
    desc.observation_accounting = Some(acc);
    let bad_desc =
        "Descriptive statistics were summarized. Normality and lognormality were evaluated using Shapiro-Wilk. No excluded cells were present.";
    let vd = codes(&check_methods_report_honesty(&desc, bad_desc));
    assert!(vd.contains(&"estimator_mismatch"), "{vd:?}");
    assert!(vd.contains(&"sample_accounting_mismatch"), "{vd:?}");

    // 7. Multiple Imputation clamped m
    let mut mi = make_sheet(
        "r-mi",
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
            imputations_m: 100,
            max_iters: 10,
            seed: 42,
            response_column: None,
            predictor_columns: Vec::new(),
        }),
    );
    mi.scalars.push(ResultScalarEntry { key: "Imputations (m)".to_owned(), data_set_index: None, value: 50.0, units: None });
    let bad_mi = "Missing data were handled by Multiple Imputation by Chained Equations (m = 100 imputed datasets).";
    assert!(codes(&check_methods_report_honesty(&mi, bad_mi)).contains(&"estimator_mismatch"));
    let good_mi = "Missing data were handled by Multiple Imputation by Chained Equations (m = 50 imputed datasets, clamped from requested m = 100).";
    assert!(check_methods_report_honesty(&mi, good_mi).is_empty(), "{:?}", check_methods_report_honesty(&mi, good_mi));
}

#[test]
fn refined_negative_controls_and_unicode_or_footnote_edge_cases() {
    use curvebook_doc::AncovaSpec;

    // 1. TwoGroup with compute_effect_sizes: false still has internal CohensD/HedgesG scalars -> NO false omission when tab omits them!
    let mut tg_no_es = make_sheet(
        "r-tg-no-es",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::WelchT, compute_effect_sizes: false, ..TwoGroupSpec::default() }),
    );
    tg_no_es.scalars.push(ResultScalarEntry { key: "CohensD".to_owned(), data_set_index: None, value: 0.75, units: None });
    tg_no_es.scalars.push(ResultScalarEntry { key: "HedgesG".to_owned(), data_set_index: None, value: 0.71, units: None });
    tg_no_es.tabs.push(ResultTab {
        id: "two-group".to_owned(),
        title: "Welch's t test".to_owned(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec!["A vs B".to_owned()],
        row_labels: vec!["t statistic".to_owned(), "P value".to_owned()],
        rows: vec![vec![num_cell(2.4)], vec![p_cell(0.03)]],
        footnotes: Vec::new(),
    });
    let tg_prose = "Hypothesis testing was two-sided. Welch's unequal-variance t-test was performed.";
    assert!(check_methods_report_honesty(&tg_no_es, tg_prose).is_empty(), "{:?}", check_methods_report_honesty(&tg_no_es, tg_prose));

    // 2. ANCOVA with Partial eta^2 and Partial omega^2 -> NO false positive on plain omega-squared!
    let mut anc = make_sheet("r-anc-es", AnalysisKind::Ancova(AncovaSpec { compute_effect_sizes: true, ..AncovaSpec::default() }));
    anc.tabs.push(ResultTab {
        id: "ancova-table".to_owned(),
        title: "ANCOVA".to_owned(),
        kind: ResultTabKind::AnovaTable,
        column_headers: vec!["F".to_owned(), "P value".to_owned(), "Partial eta^2".to_owned(), "Partial omega^2".to_owned()],
        row_labels: vec!["Group".to_owned()],
        rows: vec![vec![num_cell(5.2), p_cell(0.01), num_cell(0.32), num_cell(0.28)]],
        footnotes: Vec::new(),
    });
    let anc_prose = "One-way analysis of covariance (ANCOVA) was fitted. Partial eta-squared and partial omega-squared effect sizes were reported for the group factor.";
    assert!(check_methods_report_honesty(&anc, anc_prose).is_empty(), "{:?}", check_methods_report_honesty(&anc, anc_prose));

    // 3. Ordinary one-way ANOVA with Eta squared, Omega squared, Cohen's f -> allows "partial eta-squared" (identical in 1-way between-subjects).
    let mut ow = make_sheet(
        "r-ow-es",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            compute_effect_sizes: true,
            ..OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)
        }),
    );
    ow.tabs.push(ResultTab {
        id: "anova-table".to_owned(),
        title: "ANOVA Summary".to_owned(),
        kind: ResultTabKind::AnovaTable,
        column_headers: vec!["F".to_owned(), "Eta squared (eta^2)".to_owned(), "Omega squared (omega^2)".to_owned(), "Cohen's f".to_owned()],
        row_labels: vec!["Treatment".to_owned()],
        rows: vec![vec![num_cell(8.1), num_cell(0.45), num_cell(0.40), num_cell(0.90)]],
        footnotes: Vec::new(),
    });
    let ow_prose = "Group means were compared using ordinary one-way ANOVA assuming homogeneous variances. Variance-explained effect sizes (eta-squared, partial eta-squared, omega-squared, and Cohen's f) were computed.";
    assert!(check_methods_report_honesty(&ow, ow_prose).is_empty(), "{:?}", check_methods_report_honesty(&ow, ow_prose));

    // 4. Kruskal-Wallis + TamhaneT2 executes Sidak: a `Correction: Dunn` footnote is a mismatch (`CB-1855` sibling).
    let mut kw_t2 = make_sheet(
        "r-kw-dunn-foot",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::KruskalWallis,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TamhaneT2, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::KruskalWallis)
        }),
    );
    kw_t2.tabs.push(ResultTab {
        id: "multiple-comparisons".to_owned(),
        title: "Multiple Comparisons (Dunn's Test)".to_owned(),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec!["Raw P".to_owned(), "Adjusted P".to_owned()],
        row_labels: vec!["A vs. B".to_owned(), "A vs. C".to_owned()],
        rows: vec![vec![p_cell(0.02), p_cell(0.039)], vec![p_cell(0.05), p_cell(0.097)]],
        footnotes: vec![
            "Family: all pairwise comparisons (m = 2). Correction: Dunn (controls FWER at alpha = 0.0500; P values adjusted).".to_owned(),
        ],
    });
    assert!(codes(&check_result_sheet_label_honesty(&kw_t2)).contains(&"multiplicity_label_mismatch"));

    // 5. Unicode η², Šídák, and compact alpha=0.01 without spaces normalize cleanly.
    let mut ow_unicode = make_sheet(
        "r-unicode",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::KruskalWallis,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Sidak, threshold: 0.01, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::KruskalWallis)
        }),
    );
    ow_unicode.analysis.confidence_level = ConfidenceLevel::PERCENT_99;
    ow_unicode.tabs.push(ResultTab {
        id: "multiple-comparisons".to_owned(),
        title: "Multiple Comparisons (Šídák)".to_owned(),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec!["Raw P".to_owned(), "Adjusted P".to_owned()],
        row_labels: vec!["A vs. B".to_owned(), "A vs. C".to_owned()],
        rows: vec![vec![p_cell(0.01), p_cell(0.0199)], vec![p_cell(0.04), p_cell(0.0784)]],
        footnotes: vec![
            "Family: all pairwise comparisons (m = 2). Correction: Šídák (controls FWER at alpha = 0.0100; P values adjusted).".to_owned(),
        ],
    });
    let unicode_prose = "Analyses used 99% confidence intervals and α=0.01. Kruskal–Wallis H test with Dunn's nonparametric rank-sum pairwise z-tests with Šídák FWER adjustment.";
    assert!(check_methods_report_honesty(&ow_unicode, unicode_prose).is_empty(), "{:?}", check_methods_report_honesty(&ow_unicode, unicode_prose));
    let wrong_alpha_unicode = "Analyses used 99% confidence intervals and α=0.05. Kruskal–Wallis H test with Šídák FWER adjustment.";
    assert!(codes(&check_methods_report_honesty(&ow_unicode, wrong_alpha_unicode)).contains(&"alpha_mismatch"));
}

#[test]
fn surgical_false_positive_negative_controls_preserve_real_detections() {
    use curvebook_doc::{LinearRegressionSpec, PValueStackMethod, PValueStackSpec};

    // 1. Unpaired Student's t-test prose ("unpaired Student's t-test") must NOT trigger `pairing_mismatch`
    //    via substring "paired student's t-test", while genuinely claiming "paired Student's t-test" still triggers it.
    let unpaired = make_sheet(
        "r-unpaired-t",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::UnpairedT, compute_effect_sizes: false, ..TwoGroupSpec::default() }),
    );
    let honest_unpaired = "Hypothesis testing was two-sided. An unpaired Student's t-test assuming equal population variances was performed.";
    assert!(check_methods_report_honesty(&unpaired, honest_unpaired).is_empty(), "{:?}", check_methods_report_honesty(&unpaired, honest_unpaired));
    let dishonest_paired_claim = "Hypothesis testing was two-sided. A paired Student's t-test was performed.";
    assert!(codes(&check_methods_report_honesty(&unpaired, dishonest_paired_claim)).contains(&"pairing_mismatch"));

    // 2. Citations `(Benjamini & Hochberg 1995)` and `(Holm 1979; Holland & Copenhaver 1987)` must NOT trigger
    //    spurious `Hochberg` or `Holm-Bonferroni` mismatches, while actually claiming Hochberg/Holm-Bonferroni still triggers it.
    let mut bh = make_sheet(
        "r-bh-cite",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            compute_effect_sizes: false,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)
        }),
    );
    bh.tabs.push(ResultTab {
        id: "multiple-comparisons".to_owned(),
        title: "Multiple Comparisons".to_owned(),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec!["Raw P".to_owned(), "FDR q value".to_owned()],
        row_labels: vec!["A vs. B".to_owned(), "A vs. C".to_owned()],
        rows: vec![vec![p_cell(0.01), p_cell(0.02)], vec![p_cell(0.04), p_cell(0.04)]],
        footnotes: Vec::new(),
    });
    let honest_bh = "Group means were compared using ordinary one-way ANOVA assuming homogeneous variances. Multiple comparisons used Benjamini-Hochberg step-up false discovery rate (FDR) control (Benjamini & Hochberg 1995; review: Shaffer 1995) at Q = 0.05.";
    assert!(check_methods_report_honesty(&bh, honest_bh).is_empty(), "{:?}", check_methods_report_honesty(&bh, honest_bh));
    let dishonest_bh = "Group means were compared using ordinary one-way ANOVA assuming homogeneous variances. Multiple comparisons used Hochberg step-up FWER correction at alpha = 0.05.";
    assert!(codes(&check_methods_report_honesty(&bh, dishonest_bh)).contains(&"multiplicity_prose_mismatch"));

    let hs =
        make_sheet("r-hs-cite", AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::HolmSidak, threshold: 0.05, column: None }));
    let honest_hs = "Raw P values were evaluated using the Holm-Sidak procedure (Holm 1979; Holland & Copenhaver 1987; review: Shaffer 1995) to control the family-wise error rate (FWER) at alpha = 0.05.";
    assert!(check_methods_report_honesty(&hs, honest_hs).is_empty(), "{:?}", check_methods_report_honesty(&hs, honest_hs));
    let dishonest_hs = "Raw P values were evaluated using the Holm-Bonferroni procedure at alpha = 0.05.";
    assert!(codes(&check_methods_report_honesty(&hs, dishonest_hs)).contains(&"multiplicity_prose_mismatch"));

    // 3. Curve-fit `fit_auc` diagnostic tab ("Trapezoidal AUC" / "Fitted curve AUC") must NOT trigger ROC `effect_size_omitted: AUC`,
    //    while real ROC AUC on `roc-summary` still triggers `effect_size_omitted` when omitted.
    let mut lin = make_sheet("r-lin-auc", AnalysisKind::LinearRegression(LinearRegressionSpec::default()));
    lin.tabs.push(ResultTab {
        id: "fit_auc".to_owned(),
        title: "Area Under Curve".to_owned(),
        kind: ResultTabKind::Diagnostics,
        column_headers: vec!["Y".to_owned()],
        row_labels: vec!["Trapezoidal AUC".to_owned(), "Fitted curve AUC".to_owned()],
        rows: vec![vec![num_cell(12.5)], vec![num_cell(12.6)]],
        footnotes: Vec::new(),
    });
    let honest_lin = "Ordinary least-squares simple linear regression was fitted with free Y-intercept.";
    assert!(check_methods_report_honesty(&lin, honest_lin).is_empty(), "{:?}", check_methods_report_honesty(&lin, honest_lin));

    let mut roc = make_sheet(
        "r-roc-auc",
        AnalysisKind::RocCurve(RocSpec { ci_method: RocCiMethod::DeLong, prespecified_cutpoint: None, ..RocSpec::default() }),
    );
    roc.tabs.push(ResultTab {
        id: "roc-summary".to_owned(),
        title: "ROC Summary".to_owned(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec!["AUC".to_owned(), "CI method".to_owned()],
        row_labels: vec!["Cases".to_owned()],
        rows: vec![vec![num_cell(0.88), ResultCell::Text("DeLong (1988)".to_owned())]],
        footnotes: Vec::new(),
    });
    let omitting_roc =
        "Receiver Operating Characteristic analysis computed sensitivity and specificity via DeLong nonparametric variance estimation.";
    assert!(codes(&check_methods_report_honesty(&roc, omitting_roc)).contains(&"effect_size_omitted"));

    // 4. Kaplan-Meier + TamhaneT2 maps to Bonferroni for all-pairs and Sidak only when targeted (control/selected pairs).
    let make_km = |control_column: Option<usize>| {
        let mut km = make_sheet(
            "r-km-tamhane",
            AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: MultiplicitySpec { method: MultiplicityMethod::TamhaneT2, control_column, ..MultiplicitySpec::default() },
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
                status_codes: None,
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: false,
                rmst_horizon: None,
                reference_group: None,
                display_metric: None,
            }),
        );
        km.tabs.push(ResultTab {
            id: "pairwise-log-rank".to_owned(),
            title: "Pairwise Log-Rank Comparisons".to_owned(),
            kind: ResultTabKind::MultipleComparisons,
            column_headers: vec!["Raw P".to_owned(), "Adjusted P".to_owned()],
            row_labels: vec!["A vs. B".to_owned(), "A vs. C".to_owned()],
            rows: vec![vec![p_cell(0.01), p_cell(0.02)], vec![p_cell(0.04), p_cell(0.08)]],
            footnotes: Vec::new(),
        });
        km
    };

    let km_all_pairs = make_km(None);
    let km_bonf_prose = "Kaplan-Meier survival curves were compared with the log-rank (Mantel-Cox) test. Pairwise log-rank comparisons across all cohort pairs mapped the ANOVA/rank post-hoc setting to Bonferroni FWER adjustment at alpha = 0.05.";
    let km_sidak_prose = "Kaplan-Meier survival curves were compared with the log-rank (Mantel-Cox) test. Pairwise log-rank comparisons used Sidak FWER adjustment at alpha = 0.05.";
    assert!(
        check_methods_report_honesty(&km_all_pairs, km_bonf_prose).is_empty(),
        "{:?}",
        check_methods_report_honesty(&km_all_pairs, km_bonf_prose)
    );
    assert!(codes(&check_methods_report_honesty(&km_all_pairs, km_sidak_prose)).contains(&"multiplicity_prose_mismatch"));

    let km_targeted = make_km(Some(0));
    assert!(
        check_methods_report_honesty(&km_targeted, km_sidak_prose).is_empty(),
        "{:?}",
        check_methods_report_honesty(&km_targeted, km_sidak_prose)
    );
    assert!(codes(&check_methods_report_honesty(&km_targeted, km_bonf_prose)).contains(&"multiplicity_prose_mismatch"));
}

#[test]
fn step5_oracle_hardening_catches_alpha_footnotes_shrinkage_unadj_km_hr_and_failed_verbs() {
    use curvebook_doc::{ChecklistItem, ChecklistStatus, SurvivalAnalysisSpec};

    // 1. Failed sheet claiming "were conducted" / "was fitted" / "were compared" is caught.
    let mut failed = make_sheet("r-fail-verbs", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default()));
    failed.status = ResultStatus::Failed { code: ErrorCode::InsufficientData, message: "empty".to_owned() };
    for bad in [
        "Analysis failed. Analyses were conducted in CurveBook.",
        "Analysis failed. Model was fitted to data.",
        "Analysis failed. Groups were compared at alpha = 0.05.",
    ] {
        assert!(codes(&check_methods_report_honesty(&failed, bad)).contains(&"methods_report_dishonest"), "{bad}");
    }

    // 2. 99% FWER OneWayAnova with default threshold=0.05 rejects prose/footnote claiming alpha = 0.05,
    //    and FDR Q = 0.10 rejects prose claiming alpha = 0.10.
    let mut ow99 = make_sheet(
        "r-ow-99",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            compute_effect_sizes: false,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, threshold: 0.05, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)
        }),
    );
    ow99.analysis.confidence_level = ConfidenceLevel::PERCENT_99;
    ow99.tabs.push(ResultTab {
        id: "multiple-comparisons".to_owned(),
        title: "Multiple Comparisons".to_owned(),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec!["Raw P".to_owned(), "Adjusted P".to_owned()],
        row_labels: vec!["A vs. B".to_owned(), "A vs. C".to_owned()],
        rows: vec![vec![p_cell(0.01), p_cell(0.02)], vec![p_cell(0.04), p_cell(0.08)]],
        footnotes: vec![
            "Family: all pairwise comparisons (m = 2); all 2 comparisons reported. Correction: Tukey's HSD (controls FWER at alpha = 0.0500; P values adjusted)."
                .to_owned(),
        ],
    });
    let stale_alpha_prose = "Group means were compared using ordinary one-way ANOVA. Multiple comparisons used Tukey's HSD at alpha = 0.05.";
    let v_ow99 = codes(&check_methods_report_honesty(&ow99, stale_alpha_prose));
    assert!(v_ow99.contains(&"table_footnote_dishonest"), "stale footnote alpha must fail: {v_ow99:?}");
    assert!(v_ow99.contains(&"alpha_mismatch"), "stale prose alpha must fail: {v_ow99:?}");

    let fdr_sheet = make_sheet(
        "r-ow-fdr",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            compute_effect_sizes: false,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, threshold: 0.10, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)
        }),
    );
    let bad_fdr_as_alpha = "Group means were compared using ordinary one-way ANOVA with Benjamini-Hochberg FDR at alpha = 0.10.";
    assert!(codes(&check_methods_report_honesty(&fdr_sheet, bad_fdr_as_alpha)).contains(&"alpha_mismatch"));

    // 3. Unadjusted comparisons omitting unadjusted disclosure are flagged.
    let mut unadj = make_sheet(
        "r-unadj-omit",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            compute_effect_sizes: false,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::None, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)
        }),
    );
    unadj.tabs.push(ResultTab {
        id: "multiple-comparisons".to_owned(),
        title: "Multiple Comparisons".to_owned(),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec!["Raw P".to_owned(), "Unadjusted P".to_owned()],
        row_labels: vec!["A vs. B".to_owned(), "A vs. C".to_owned()],
        rows: vec![vec![p_cell(0.01), p_cell(0.01)], vec![p_cell(0.04), p_cell(0.04)]],
        footnotes: Vec::new(),
    });
    let omitting_unadj = "Group means were compared using ordinary one-way ANOVA. Pairwise comparisons were performed.";
    assert!(codes(&check_methods_report_honesty(&unadj, omitting_unadj)).contains(&"multiplicity_prose_omitted"));

    // 4. Unstructured RM shrinkage fallback must NOT be misclassified as UnstructuredReml, and catches REML claims.
    let mut shrink = make_sheet(
        "r-rm-shrink",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            mixed_effects_reml: true,
            compute_effect_sizes: false,
            ..OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures { geisser_greenhouse: false })
        }),
    );
    shrink.tabs.push(ResultTab {
        id: "unstructured-reml-covariance".to_owned(),
        title: "Estimated Residual Covariance Matrix (Shrinkage Fallback; REML Not Fitted)".to_owned(),
        kind: ResultTabKind::CovarianceMatrix,
        column_headers: vec!["T1".to_owned()],
        row_labels: vec!["T1".to_owned()],
        rows: vec![vec![num_cell(1.2)]],
        footnotes: Vec::new(),
    });
    shrink.checklist.push(ChecklistItem {
        assumption: "Mixed-effects REML (repeated measures)".to_owned(),
        status: ChecklistStatus::Info,
        diagnostic_metric: None,
        explanation: "Fitted mixed-effects REML with Kenward-Roger degrees of freedom.".to_owned(),
        remediation: None,
    });
    let bad_reml_prose = "Repeated-measures analysis used Cholesky-parameterized unstructured REML with Kenward-Roger df.";
    let v_shrink = codes(&check_methods_report_honesty(&shrink, bad_reml_prose));
    assert!(v_shrink.contains(&"checklist_dishonest"), "{v_shrink:?}");
    assert!(v_shrink.contains(&"estimator_mismatch"), "{v_shrink:?}");
    assert!(v_shrink.contains(&"fallback_undisclosed"), "{v_shrink:?}");

    // 5. Single-cohort KM falsely claiming hazard ratio is now caught (KM HR exemption removed).
    let km_single = make_sheet(
        "r-km-single",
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
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    );
    let false_hr_prose = "Kaplan-Meier survival curve was summarized. Mantel-Haenszel hazard ratio was computed.";
    assert!(codes(&check_methods_report_honesty(&km_single, false_hr_prose)).contains(&"effect_size_falsely_claimed"));

    // 6. Product expressions `S * alpha = 0.1500` in per-slice footnotes must NOT false-positive against alpha = 0.05.
    let mut ps_sheet = make_sheet(
        "r-per-slice-alpha",
        AnalysisKind::FactorialAnova(curvebook_doc::FactorialAnovaSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Bonferroni, ..MultiplicitySpec::default() },
            ..curvebook_doc::FactorialAnovaSpec::default()
        }),
    );
    ps_sheet.tabs.push(ResultTab {
        id: "multiple-comparisons-per-slice".to_owned(),
        title: "Multiple Comparisons".to_owned(),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec!["Raw P".to_owned(), "Adjusted P".to_owned()],
        row_labels: vec!["S1: A vs B".to_owned(), "S2: A vs B".to_owned(), "S3: A vs B".to_owned()],
        rows: vec![vec![p_cell(0.01), p_cell(0.01)], vec![p_cell(0.02), p_cell(0.02)], vec![p_cell(0.03), p_cell(0.03)]],
        footnotes: vec![
            "Family: 3 separate per-slice families (1 comparison(s) per slice; all 3 comparisons reported). Per-slice adjustment controls FWER within each of the 3 separate slice families at alpha = 0.0500: expected false-positive families is S * alpha = 0.1500.".to_owned(),
        ],
    });
    assert!(check_result_sheet_label_honesty(&ps_sheet).is_empty(), "{:?}", check_result_sheet_label_honesty(&ps_sheet));

    // 7. F70a: Mixed 2x3 FactorialAnova (Scheffe + 2-level Sidak substitution) allows reporting both Scheffe and Sidak;
    //    Dunnett -> SMM fallback accepts SMM wording and requires SMM disclosure.
    let mut mixed_fac = make_sheet(
        "r-fac-mixed",
        AnalysisKind::FactorialAnova(curvebook_doc::FactorialAnovaSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Scheffe, ..MultiplicitySpec::default() },
            ..curvebook_doc::FactorialAnovaSpec::default()
        }),
    );
    mixed_fac.tabs.push(ResultTab {
        id: "multiple-comparisons-factor-a".to_owned(),
        title: "Simple Effects A".to_owned(),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec!["Raw P".to_owned(), "Adjusted P".to_owned()],
        row_labels: vec!["S1: A1 vs A2".to_owned(), "S2: A1 vs A2".to_owned()],
        rows: vec![vec![p_cell(0.01), p_cell(0.02)], vec![p_cell(0.03), p_cell(0.06)]],
        footnotes: vec![
            "Family: all pairwise comparisons (m = 2); all 2 comparisons reported. Correction: Šídák (controls FWER at alpha = 0.0500; P values adjusted)."
                .to_owned(),
            "Scheffe correction was replaced with Sidak for 2-level simple effects (1 df per slice).".to_owned(),
        ],
    });
    mixed_fac.tabs.push(ResultTab {
        id: "multiple-comparisons-factor-b".to_owned(),
        title: "Simple Effects B".to_owned(),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec!["Raw P".to_owned(), "Adjusted P".to_owned()],
        row_labels: vec!["A1: B1 vs B2".to_owned(), "A1: B1 vs B3".to_owned()],
        rows: vec![vec![p_cell(0.01), p_cell(0.02)], vec![p_cell(0.03), p_cell(0.06)]],
        footnotes: vec![
            "Family: all pairwise comparisons (m = 2); all 2 comparisons reported. Correction: Scheffé (controls FWER at alpha = 0.0500; P values adjusted)."
                .to_owned(),
        ],
    });
    let honest_mixed = "Two-way ANOVA was fitted. Pairwise comparisons used Scheffe's method, with Sidak replacing Scheffe for 2-level simple effects at alpha = 0.05.";
    assert!(check_methods_report_honesty(&mixed_fac, honest_mixed).is_empty(), "{:?}", check_methods_report_honesty(&mixed_fac, honest_mixed));

    let mut smm_sheet = make_sheet(
        "r-dunnett-smm",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::OrdinaryAnova,
            compute_effect_sizes: false,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::for_method(OneWayMethod::OrdinaryAnova)
        }),
    );
    smm_sheet.tabs.push(ResultTab {
        id: "multiple-comparisons".to_owned(),
        title: "Multiple Comparisons".to_owned(),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec!["Raw P".to_owned(), "Adjusted P (SMM)".to_owned()],
        row_labels: vec!["B vs. A".to_owned(), "C vs. A".to_owned()],
        rows: vec![vec![p_cell(0.01), p_cell(0.02)], vec![p_cell(0.04), p_cell(0.08)]],
        footnotes: vec![
            "Family: treatment vs. control (m = 2); all 2 comparisons reported. Correction: Studentized Maximum Modulus (SMM fallback) (controls FWER at alpha = 0.0500; P values adjusted)."
                .to_owned(),
        ],
    });
    let honest_smm = "Group means were compared using ordinary one-way ANOVA. Control comparisons used a conservative Studentized Maximum Modulus (SMM) fallback at alpha = 0.05.";
    assert!(check_methods_report_honesty(&smm_sheet, honest_smm).is_empty(), "{:?}", check_methods_report_honesty(&smm_sheet, honest_smm));
    let hiding_smm = "Group means were compared using ordinary one-way ANOVA. Control comparisons used Dunnett's test at alpha = 0.05.";
    assert!(codes(&check_methods_report_honesty(&smm_sheet, hiding_smm)).contains(&"fallback_undisclosed"));

    // 8. One-sided PowerAnalysis disclosing Gelman-Carlin Type S/M "using a two-sided rejection threshold"
    //    must NOT trigger false `sidedness_mismatch`, while claiming primary two-sided testing still does.
    let pw_1s = make_sheet(
        "r-pw-1s-da",
        AnalysisKind::PowerAnalysis(curvebook_doc::PowerAnalysisSpec {
            tail_mode: curvebook_doc::PowerTailMode::OneSided(curvebook_doc::PowerOneSidedDirection::Greater),
            alpha: 0.05,
            ..curvebook_doc::PowerAnalysisSpec::default()
        }),
    );
    let honest_pw_da = "A priori power analysis used a one-sided test at alpha = 0.05. Gelman and Carlin design analysis (Type S and Type M error) was evaluated using a two-sided rejection threshold.";
    assert!(check_methods_report_honesty(&pw_1s, honest_pw_da).is_empty(), "{:?}", check_methods_report_honesty(&pw_1s, honest_pw_da));
    let dishonest_pw = "A priori power analysis used a two-sided test at alpha = 0.05.";
    assert!(codes(&check_methods_report_honesty(&pw_1s, dishonest_pw)).contains(&"sidedness_mismatch"));
}
