//! Per-sheet and document-level pre-flight audit rules (`AUDIT-01`..`AUDIT-15`).

use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{
    AnalysisKind, Cell, CellCoord, ChecklistItem, ChecklistStatus, DataSetColumn, DataSheet, MultiplicityMethod, OneWayMethod, ParameterRule,
    ParameterScope, ProjectDocument, RepeatedMeasuresDesign, ReplicateFitMode, ResultSheet, ResultTabKind, RmSphericityCorrection, SheetId,
    SubcolumnMode, SurvivalAnalysisSpec, TableArchetype, TwoGroupMethod, analyzed_column_indices, resolve_result_excluded_cell_count,
};

use super::{AuditFinding, AuditSeverity};

/// Canonical built-in dose-response equation IDs that fix `Bottom = 0` and `Top = 100`.
const NORMALIZED_0_100_EQUATION_IDS: &[&str] = &[
    "log_agonist_vs_response_normalized",
    "agonist_vs_response_normalized",
    "log_agonist_vs_response_normalized_var",
    "agonist_vs_response_normalized_var",
    "log_inhibitor_vs_response_normalized",
    "inhibitor_vs_response_normalized",
    "log_inhibitor_vs_response_normalized_var",
    "inhibitor_vs_response_normalized_var",
];

/// Evaluate all single-sheet pre-flight rules on a natively computed [`ResultSheet`].
pub(super) fn audit_computed_result_sheet(doc: &ProjectDocument, res: &ResultSheet, findings: &mut Vec<AuditFinding>) {
    let source_ds = res.analysis.source_sheet_id.as_ref().and_then(|sid| resolve_table_readonly(doc, sid));

    check_zero_variance_groups(res, source_ds, findings);
    check_control_normalised_one_sample(doc, res, findings);
    check_control_normalised_multi_group(doc, res, findings);
    check_unadjusted_pairwise_family(res, source_ds, findings);
    check_rm_anova_assuming_sphericity(res, source_ds, findings);
    check_contingency_percentages_as_counts(res, source_ds, findings);
    check_low_survival_events(res, findings);
    check_xy_replicates_fitted_individually(res, source_ds, findings);
    check_exclusions_without_sensitivity_check(doc, res, source_ds, findings);
    check_ambiguous_curve_fit(res, findings);
    check_extrapolated_midpoint(res, findings);
    check_fixed_zero_hundred_plateaus(doc, res, source_ds, findings);
    check_calculation_provenance_advisories(res, findings);
}

fn push_result_finding(findings: &mut Vec<AuditFinding>, rule_id: &str, severity: AuditSeverity, res: &ResultSheet, summary: &str, evidence: String) {
    findings.push(AuditFinding {
        rule_id: String::from(rule_id),
        severity,
        sheet_id: res.id.as_str().to_owned(),
        sheet_title: res.title().to_owned(),
        summary: String::from(summary),
        evidence,
    });
}

fn resolve_table_readonly<'a>(doc: &'a ProjectDocument, source_id: &SheetId) -> Option<&'a DataSheet> {
    if let Some(ds) = doc.data_sheet(source_id) {
        return Some(ds);
    }
    doc.result_sheet(source_id).and_then(|r| r.analyzable_data.as_ref())
}

fn resolve_origin_data_sheet<'a>(doc: &'a ProjectDocument, start_id: &SheetId) -> Option<&'a DataSheet> {
    let mut visited = BTreeSet::new();
    let mut cursor = Some(start_id);
    while let Some(sid) = cursor {
        if !visited.insert(sid) {
            break;
        }
        if let Some(ds) = doc.data_sheet(sid) {
            return Some(ds);
        }
        cursor = doc.result_sheet(sid).and_then(|r| r.analysis.source_sheet_id.as_ref());
    }
    None
}

fn column_label(ds: &DataSheet, col_idx: usize) -> String {
    let raw = match &ds.archetype {
        TableArchetype::Xy(t) => t.data_sets.get(col_idx).map(|c| c.title.as_str()),
        TableArchetype::Column(t) => t.data_sets.get(col_idx).map(|c| c.title.as_str()),
        TableArchetype::Grouped(t) => t.data_sets.get(col_idx).map(|c| c.title.as_str()),
        TableArchetype::Contingency(t) => t.data_sets.get(col_idx).map(|c| c.title.as_str()),
        TableArchetype::Survival(t) => t.cohorts.get(col_idx).map(|c| c.title.as_str()),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(col_idx).map(|c| c.title.as_str()),
        TableArchetype::MultipleVariables(t) => t.variables.get(col_idx).map(|v| v.title.as_str()),
        TableArchetype::Nested(t) => t.groups.get(col_idx).map(|g| g.title.as_str()),
    };
    match raw.map(str::trim).filter(|s| !s.is_empty()) {
        Some(title) => title.to_owned(),
        None => format!("Column {}", col_idx.saturating_add(1)),
    }
}

fn is_constant_non_singleton_cells<'a>(cells: impl Iterator<Item = &'a Cell>) -> Option<usize> {
    let mut count = 0_usize;
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    for cell in cells {
        if let Some(v) = cell.active_number() {
            count = count.saturating_add(1);
            if v < min_v {
                min_v = v;
            }
            if v > max_v {
                max_v = v;
            }
        }
    }
    (count >= 2 && min_v == max_v).then_some(count)
}

// ---------------------------------------------------------------------------
// AUDIT-01: Zero-variance groups
// ---------------------------------------------------------------------------

fn checklist_zero_variance_evidence(checklist: &[ChecklistItem]) -> Option<String> {
    for item in checklist {
        let assumption_lc = item.assumption.to_ascii_lowercase();
        let metric_lc = item.diagnostic_metric.as_deref().unwrap_or("").to_ascii_lowercase();
        let is_excluded_kind = assumption_lc.contains("reml")
            || assumption_lc.contains("random")
            || assumption_lc.contains("complete separation")
            || assumption_lc.contains("residual");
        if is_excluded_kind {
            continue;
        }
        let assumption_hit = assumption_lc.contains("zero variance") || assumption_lc.contains("zero-variance");
        let metric_hit = metric_lc.contains("sd = 0") || (metric_lc.contains("sd(") && metric_lc.contains("= 0"));
        if assumption_hit || metric_hit {
            return Some(item.diagnostic_metric.clone().unwrap_or_else(|| item.assumption.clone()));
        }
    }
    None
}

fn check_zero_variance_groups(res: &ResultSheet, source_ds: Option<&DataSheet>, findings: &mut Vec<AuditFinding>) {
    const SUMMARY: &str = "One or more analyzed groups have zero sample variance; standard errors, pooled variance estimates, and parametric test statistics can become degenerate or distorted.";

    if let Some(evidence) = checklist_zero_variance_evidence(&res.checklist) {
        push_result_finding(findings, "AUDIT-01", AuditSeverity::Warn, res, SUMMARY, evidence);
        return;
    }

    let is_group_analysis = matches!(
        res.analysis.kind,
        AnalysisKind::TwoGroupComparison(_) | AnalysisKind::OneWayAnova(_) | AnalysisKind::FactorialAnova(_) | AnalysisKind::NestedComparison(_)
    );
    if !is_group_analysis {
        return;
    }
    let Some(ds) = source_ds else {
        return;
    };
    let analyzed = analyzed_column_indices(ds, &res.analysis);
    let mut zero_var_groups: Vec<String> = Vec::new();
    let mut total_groups = 0_usize;

    match &ds.archetype {
        TableArchetype::Column(t) => {
            if matches!(t.subcolumn_mode, SubcolumnMode::Single | SubcolumnMode::RawReplicates(_)) {
                total_groups = analyzed.len();
                for &col_idx in &analyzed {
                    if let Some(col) = t.data_sets.get(col_idx)
                        && let Some(n) = is_constant_non_singleton_cells(col.cells.iter().flat_map(|r| r.iter()))
                    {
                        zero_var_groups.push(format!("{} (n = {n})", column_label(ds, col_idx)));
                    }
                }
            }
        }
        TableArchetype::Grouped(t) => {
            if matches!(t.subcolumn_mode, SubcolumnMode::Single | SubcolumnMode::RawReplicates(_)) {
                if matches!(res.analysis.kind, AnalysisKind::FactorialAnova(_)) {
                    for (r_idx, _) in (0..t.row_count()).enumerate() {
                        for &col_idx in &analyzed {
                            if let Some(row_cells) = t.data_sets.get(col_idx).and_then(|c| c.cells.get(r_idx)) {
                                total_groups = total_groups.saturating_add(1);
                                if let Some(n) = is_constant_non_singleton_cells(row_cells.iter()) {
                                    let row_lbl = t
                                        .row_titles
                                        .get(r_idx)
                                        .map(String::as_str)
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty())
                                        .map_or_else(|| format!("Row {}", r_idx.saturating_add(1)), str::to_owned);
                                    zero_var_groups.push(format!("{} / {} (n = {n})", column_label(ds, col_idx), row_lbl));
                                }
                            }
                        }
                    }
                } else {
                    total_groups = analyzed.len();
                    for &col_idx in &analyzed {
                        if let Some(col) = t.data_sets.get(col_idx)
                            && let Some(n) = is_constant_non_singleton_cells(col.cells.iter().flat_map(|r| r.iter()))
                        {
                            zero_var_groups.push(format!("{} (n = {n})", column_label(ds, col_idx)));
                        }
                    }
                }
            }
        }
        _ => {}
    }

    if !zero_var_groups.is_empty() {
        let evidence = format!("{} of {total_groups} analyzed group(s) constant with SD = 0 ({})", zero_var_groups.len(), zero_var_groups.join(", "));
        push_result_finding(findings, "AUDIT-01", AuditSeverity::Warn, res, SUMMARY, evidence);
    }
}

// ---------------------------------------------------------------------------
// AUDIT-02: Control-normalised one-sample test
// ---------------------------------------------------------------------------

fn is_one_sample_two_group(kind: &AnalysisKind) -> bool {
    matches!(
        kind,
        AnalysisKind::TwoGroupComparison(s)
            if matches!(
                s.method,
                TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleWilcoxon { .. } | TwoGroupMethod::OneSampleRatioT { .. }
            )
    )
}

fn check_control_normalised_one_sample(doc: &ProjectDocument, res: &ResultSheet, findings: &mut Vec<AuditFinding>) {
    const SUMMARY: &str =
        "One-sample test ran on control-normalised values; control-group sampling variation is absent from the test and intervals can be too narrow.";

    let checklist_hit = res.checklist.iter().find(|c| {
        c.diagnostic_metric.as_deref() == Some("ControlNormalisedOneSample")
            || c.assumption.eq_ignore_ascii_case("Control-normalised one-sample test")
    });
    let upstream = is_one_sample_two_group(&res.analysis.kind)
        .then(|| res.analysis.source_sheet_id.as_ref().and_then(|sid| crate::dag::find_upstream_control_normalisation(doc, sid)))
        .flatten();

    if checklist_hit.is_none() && upstream.is_none() {
        return;
    }

    let evidence = match upstream {
        Some(up) => format!("upstream control-column normalisation via sheet `{}` ({})", up.id.as_str(), up.title()),
        None => String::from("one-sample test on control-normalised values"),
    };
    push_result_finding(findings, "AUDIT-02", AuditSeverity::Warn, res, SUMMARY, evidence);
}

// ---------------------------------------------------------------------------
// AUDIT-03: Control-normalised t-test / ANOVA via DAG walk
// ---------------------------------------------------------------------------

fn check_control_normalised_multi_group(doc: &ProjectDocument, res: &ResultSheet, findings: &mut Vec<AuditFinding>) {
    let is_multi_group = match &res.analysis.kind {
        AnalysisKind::TwoGroupComparison(_) => !is_one_sample_two_group(&res.analysis.kind),
        AnalysisKind::OneWayAnova(_) | AnalysisKind::FactorialAnova(_) | AnalysisKind::NestedComparison(_) | AnalysisKind::MultipleRowTTests(_) => {
            true
        }
        _ => false,
    };
    if !is_multi_group {
        return;
    }
    let Some(source_id) = res.analysis.source_sheet_id.as_ref() else {
        return;
    };
    let Some(up) = crate::dag::find_upstream_control_normalisation(doc, source_id) else {
        return;
    };
    let evidence = format!("upstream control-column normalisation via sheet `{}` ({})", up.id.as_str(), up.title());
    push_result_finding(
        findings,
        "AUDIT-03",
        AuditSeverity::Warn,
        res,
        "Group comparison ran on control-normalised values; dividing by a sample control mean induces shared-denominator correlation and collapses control variance.",
        evidence,
    );
}

// ---------------------------------------------------------------------------
// AUDIT-04: Document-level repeated separate two-group tests on >= 3 groups/cohorts
// ---------------------------------------------------------------------------

fn is_two_group_t_test(method: &TwoGroupMethod) -> bool {
    matches!(
        method,
        TwoGroupMethod::UnpairedT
            | TwoGroupMethod::WelchT
            | TwoGroupMethod::PairedT
            | TwoGroupMethod::RatioPairedT
            | TwoGroupMethod::LognormalUnpairedT
            | TwoGroupMethod::LognormalWelchT
            | TwoGroupMethod::YuenT
            | TwoGroupMethod::PairedYuenT
    )
}

#[derive(Default)]
struct RepeatedPairAccumulator {
    sheet_title: String,
    total_groups: usize,
    is_survival: bool,
    distinct_pairs: BTreeSet<(usize, usize)>,
    pair_labels: BTreeSet<String>,
    result_ids: Vec<String>,
}

pub(super) fn check_document_repeated_pairwise_tests(doc: &ProjectDocument, findings: &mut Vec<AuditFinding>) {
    let mut by_source: BTreeMap<String, RepeatedPairAccumulator> = BTreeMap::new();

    for res in &doc.result_sheets {
        if res.is_imported() {
            continue;
        }
        let Some(source_id) = res.analysis.source_sheet_id.as_ref() else {
            continue;
        };
        let Some(source_ds) = resolve_table_readonly(doc, source_id) else {
            continue;
        };

        let (is_survival, total_groups) = match &res.analysis.kind {
            AnalysisKind::TwoGroupComparison(spec) if is_two_group_t_test(&spec.method) => {
                let groups = match &source_ds.archetype {
                    TableArchetype::Column(t) => t.data_sets.len(),
                    TableArchetype::Grouped(t) => t.data_sets.len(),
                    TableArchetype::Nested(t) => t.groups.len(),
                    _ => 0,
                };
                (false, groups)
            }
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }) => {
                let cohorts = match &source_ds.archetype {
                    TableArchetype::Survival(t) => t.cohorts.len(),
                    _ => 0,
                };
                (true, cohorts)
            }
            _ => continue,
        };

        if total_groups < 3 {
            continue;
        }
        let cols = analyzed_column_indices(source_ds, &res.analysis);
        let (Some(&a), Some(&b)) = (cols.first(), cols.get(1)) else {
            continue;
        };
        if cols.len() != 2 || a == b {
            continue;
        }
        let pair = if a < b { (a, b) } else { (b, a) };
        let pair_lbl = format!("{} vs {}", column_label(source_ds, pair.0), column_label(source_ds, pair.1));

        let entry = by_source.entry(source_id.as_str().to_owned()).or_insert_with(|| RepeatedPairAccumulator {
            sheet_title: source_ds.title.clone(),
            total_groups,
            is_survival,
            ..RepeatedPairAccumulator::default()
        });
        entry.distinct_pairs.insert(pair);
        entry.pair_labels.insert(pair_lbl);
        entry.result_ids.push(res.id.as_str().to_owned());
    }

    for (source_id, acc) in by_source {
        if acc.distinct_pairs.len() < 2 {
            continue;
        }
        let (kind_noun, group_noun) =
            if acc.is_survival { ("2-group Kaplan\u{2013}Meier survival analyses", "cohort") } else { ("two-group t tests", "group") };
        let pairs_list: Vec<&str> = acc.pair_labels.iter().map(String::as_str).collect();
        let evidence = format!(
            "{} distinct {group_noun} pairs ({}) tested separately across {} {kind_noun} ({}) on {}-{group_noun} sheet `{source_id}`",
            acc.distinct_pairs.len(),
            pairs_list.join("; "),
            acc.result_ids.len(),
            acc.result_ids.join(", "),
            acc.total_groups
        );
        findings.push(AuditFinding {
            rule_id: String::from("AUDIT-04"),
            severity: AuditSeverity::Warn,
            sheet_id: source_id,
            sheet_title: acc.sheet_title,
            summary: format!(
                "Multiple distinct {group_noun} pairs on a >= 3-{group_noun} table were tested in separate two-{group_noun} analyses without family-wise multiplicity control, inflating the family-wise false-positive rate."
            ),
            evidence,
        });
    }
}

// ---------------------------------------------------------------------------
// AUDIT-05 (Info): Unadjusted pairwise family
// ---------------------------------------------------------------------------

fn check_unadjusted_pairwise_family(res: &ResultSheet, source_ds: Option<&DataSheet>, findings: &mut Vec<AuditFinding>) {
    let method_opt = match &res.analysis.kind {
        AnalysisKind::OneWayAnova(s) => Some(s.multiplicity.method),
        AnalysisKind::FactorialAnova(s) => Some(s.multiplicity.method),
        AnalysisKind::NestedComparison(s) => Some(s.multiplicity.method),
        AnalysisKind::Ancova(s) => Some(s.multiplicity.method),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => Some(multiplicity.method),
        AnalysisKind::MultipleRowTTests(s) => Some(s.multiplicity.method),
        _ => None,
    };
    let Some(method) = method_opt else {
        return;
    };
    if !method.is_unadjusted() {
        return;
    }

    let pairwise_count = res
        .pairwise_comparisons
        .len()
        .max(res.tabs.iter().filter(|t| t.kind == ResultTabKind::MultipleComparisons).map(|t| t.rows.len()).max().unwrap_or(0));

    // For `MultipleRowTTests`, rows represent the tested comparison family.
    let family_size = if matches!(res.analysis.kind, AnalysisKind::MultipleRowTTests(_)) {
        res.tabs.first().map_or(pairwise_count, |t| t.rows.len())
    } else if pairwise_count >= 2 {
        pairwise_count
    } else if matches!(method, MultiplicityMethod::FisherLsd) {
        // Fisher's LSD always requests an unadjusted pairwise family when >= 3 groups exist.
        let k = source_ds.map_or(0, |ds| analyzed_column_indices(ds, &res.analysis).len());
        if k >= 3 { k.saturating_mul(k.saturating_sub(1)) / 2 } else { 0 }
    } else {
        0
    };

    if family_size < 2 {
        return;
    }

    let evidence = format!("multiplicity = {}, family size = {family_size} unadjusted comparisons", method.display_name());
    push_result_finding(
        findings,
        "AUDIT-05",
        AuditSeverity::Info,
        res,
        "Pairwise comparisons in this family were reported without multiplicity adjustment; individual P values and intervals do not control the family-wise error rate.",
        evidence,
    );
}

// ---------------------------------------------------------------------------
// AUDIT-06 (Info): RM ANOVA assuming sphericity
// ---------------------------------------------------------------------------

fn result_ran_reml_mixed_model(res: &ResultSheet) -> bool {
    let tab_reml = res.tabs.iter().any(|t| {
        let id_lc = t.id.to_ascii_lowercase();
        let title_lc = t.title.to_ascii_lowercase();
        id_lc.contains("reml") || title_lc.contains("mixed-effects") || title_lc.contains("mixed effects")
    });
    let checklist_reml = res.checklist.iter().any(|c| {
        c.assumption == "Repeated-measures estimator" && c.diagnostic_metric.as_deref().is_some_and(|m| m.to_ascii_lowercase().contains("reml"))
    });
    tab_reml || checklist_reml
}

fn check_rm_anova_assuming_sphericity(res: &ResultSheet, source_ds: Option<&DataSheet>, findings: &mut Vec<AuditFinding>) {
    let (assumes_sphericity, levels) = match &res.analysis.kind {
        AnalysisKind::OneWayAnova(spec) => {
            let is_rm = matches!(spec.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. });
            if !is_rm || spec.mixed_effects_reml || result_ran_reml_mixed_model(res) {
                return;
            }
            let k = source_ds.map_or(0, |ds| analyzed_column_indices(ds, &res.analysis).len());
            (spec.effective_sphericity_correction() == RmSphericityCorrection::None, k)
        }
        AnalysisKind::FactorialAnova(spec) => {
            if !spec.has_repeated_measures() || spec.mixed_effects_reml || result_ran_reml_mixed_model(res) {
                return;
            }
            let max_rm_levels = match source_ds {
                Some(ds) => match &ds.archetype {
                    TableArchetype::Grouped(g) => match spec.repeated_measures {
                        RepeatedMeasuresDesign::RowFactorMatched => g.row_count(),
                        RepeatedMeasuresDesign::ColumnFactorMatched => analyzed_column_indices(ds, &res.analysis).len(),
                        RepeatedMeasuresDesign::BothFactorsMatched | RepeatedMeasuresDesign::None => g.row_count().max(g.data_sets.len()),
                    },
                    _ => 0,
                },
                None => 0,
            };
            (spec.sphericity_correction == RmSphericityCorrection::None, max_rm_levels)
        }
        _ => return,
    };

    if !assumes_sphericity {
        return;
    }
    let sph_item = res.checklist.iter().find(|c| c.assumption.to_ascii_lowercase().contains("sphericity"));
    // With only 2 within-subject levels, sphericity holds automatically (epsilon = 1; SP4.4).
    if levels > 0 && levels < 3 {
        return;
    }
    if levels == 0 && sph_item.is_none() {
        return;
    }

    let evidence = match sph_item.and_then(|c| c.diagnostic_metric.as_deref()) {
        Some(metric) if !metric.trim().is_empty() => format!("Sphericity assumed (no degrees-of-freedom correction; {metric})"),
        _ => format!("Sphericity assumed (no degrees-of-freedom correction across {levels} within-subject levels)"),
    };
    push_result_finding(
        findings,
        "AUDIT-06",
        AuditSeverity::Info,
        res,
        "Repeated-measures ANOVA ran without a sphericity degrees-of-freedom correction (epsilon = 1 assumed); deviations from sphericity can inflate F-test false-positive rates.",
        evidence,
    );
}

// ---------------------------------------------------------------------------
// AUDIT-07: Contingency percentages-as-counts
// ---------------------------------------------------------------------------

fn check_contingency_percentages_as_counts(res: &ResultSheet, source_ds: Option<&DataSheet>, findings: &mut Vec<AuditFinding>) {
    const SUMMARY: &str = "Contingency inputs appear to be percentages or non-integer values rather than raw counts; chi-square and exact test P values depend on the true sample size N.";

    if !matches!(res.analysis.kind, AnalysisKind::Contingency(_)) {
        return;
    }

    if let Some(item) = res.checklist.iter().find(|c| {
        matches!(c.status, ChecklistStatus::Warn | ChecklistStatus::Violated)
            && (c.assumption.to_ascii_lowercase().contains("percentage")
                || c.explanation.to_ascii_lowercase().contains("percentages instead of")
                || c.explanation.to_ascii_lowercase().contains("sum to 100"))
    }) {
        let evidence = item.diagnostic_metric.clone().unwrap_or_else(|| item.assumption.clone());
        push_result_finding(findings, "AUDIT-07", AuditSeverity::Warn, res, SUMMARY, evidence);
        return;
    }

    let Some(ds) = source_ds else {
        return;
    };
    let analyzed = analyzed_column_indices(ds, &res.analysis);
    let cols_slice: &[DataSetColumn] = match &ds.archetype {
        TableArchetype::Contingency(t) => &t.data_sets,
        TableArchetype::PartsOfWhole(t) => &t.data_sets,
        _ => return,
    };

    let selected_cols: Vec<&DataSetColumn> = analyzed.iter().filter_map(|&idx| cols_slice.get(idx)).collect();
    if selected_cols.is_empty() {
        return;
    }
    let n_rows = selected_cols.iter().map(|c| c.cells.len()).max().unwrap_or(0);
    let n_cols = selected_cols.len();
    let mut matrix: Vec<Vec<f64>> = Vec::with_capacity(n_rows);
    let mut fractional_samples: Vec<String> = Vec::new();
    let mut fractional_count = 0_usize;

    for r in 0..n_rows {
        let mut row_vals = Vec::with_capacity(n_cols);
        for col in &selected_cols {
            let v = col.cells.get(r).and_then(|cells| cells.first()).and_then(Cell::active_number).unwrap_or(0.0);
            if v.is_finite() && v >= 0.0 && (v - v.round()).abs() > 1e-6 {
                fractional_count = fractional_count.saturating_add(1);
                if fractional_samples.len() < 3 {
                    fractional_samples.push(format!("{v:.3}"));
                }
            }
            row_vals.push(if v.is_finite() && v >= 0.0 { v } else { 0.0 });
        }
        if row_vals.iter().any(|&v| v > 0.0) {
            matrix.push(row_vals);
        }
    }

    if fractional_count > 0 {
        let evidence = format!("{fractional_count} non-integer cell value(s) detected (e.g. {})", fractional_samples.join(", "));
        push_result_finding(findings, "AUDIT-07", AuditSeverity::Warn, res, SUMMARY, evidence);
        return;
    }

    let active_rows = matrix.len();
    if active_rows >= 2 && n_cols >= 2 {
        let row_sums: Vec<f64> = matrix.iter().map(|r| r.iter().sum()).collect();
        let all_rows_100 = row_sums.iter().all(|&s| (s - 100.0).abs() <= 0.5);
        if all_rows_100 {
            let formatted: Vec<String> = row_sums.iter().map(|s| format!("{s:.1}")).collect();
            let evidence = format!("all {active_rows} non-empty row totals sum to ~100 ({})", formatted.join(", "));
            push_result_finding(findings, "AUDIT-07", AuditSeverity::Warn, res, SUMMARY, evidence);
            return;
        }
        let mut col_sums = vec![0.0_f64; n_cols];
        for row in &matrix {
            for (c_idx, &v) in row.iter().enumerate() {
                if let Some(slot) = col_sums.get_mut(c_idx) {
                    *slot += v;
                }
            }
        }
        let non_empty_cols: Vec<f64> = col_sums.into_iter().filter(|&s| s > 0.0).collect();
        if non_empty_cols.len() >= 2 && non_empty_cols.iter().all(|&s| (s - 100.0).abs() <= 0.5) {
            let formatted: Vec<String> = non_empty_cols.iter().map(|s| format!("{s:.1}")).collect();
            let evidence = format!("all {} non-empty column totals sum to ~100 ({})", non_empty_cols.len(), formatted.join(", "));
            push_result_finding(findings, "AUDIT-07", AuditSeverity::Warn, res, SUMMARY, evidence);
            return;
        }
    }

    let grand_total: f64 = matrix.iter().flat_map(|r| r.iter()).sum();
    let title_mentions_percent = ds.title.contains('%')
        || ds.title.to_ascii_lowercase().contains("percent")
        || selected_cols.iter().any(|c| c.title.contains('%') || c.title.to_ascii_lowercase().contains("percent"));
    if (grand_total - 100.0).abs() <= 0.5 && title_mentions_percent {
        let evidence = format!("table grand total = {grand_total:.1} with percentage-labelled headers");
        push_result_finding(findings, "AUDIT-07", AuditSeverity::Warn, res, SUMMARY, evidence);
    }
}

// ---------------------------------------------------------------------------
// AUDIT-09: Low survival events
// ---------------------------------------------------------------------------

fn check_low_survival_events(res: &ResultSheet, findings: &mut Vec<AuditFinding>) {
    const SUMMARY: &str = "Survival analysis contains very few observed events; asymptotic log-rank or hazard-ratio intervals and median survival estimates can be imprecise or undefined.";

    if !matches!(res.analysis.kind, AnalysisKind::Survival(_) | AnalysisKind::CompetingRisks(_)) {
        return;
    }

    if let Some(item) = res.checklist.iter().find(|c| {
        matches!(c.status, ChecklistStatus::Warn | ChecklistStatus::Violated)
            && (c.assumption.eq_ignore_ascii_case("Event counts & censoring") || c.assumption.to_ascii_lowercase().contains("low event"))
    }) {
        let evidence = item.diagnostic_metric.clone().unwrap_or_else(|| item.assumption.clone());
        push_result_finding(findings, "AUDIT-09", AuditSeverity::Warn, res, SUMMARY, evidence);
        return;
    }

    if let Some(events) = res.observation_accounting.as_ref().and_then(|acc| acc.events) {
        if events < 5 {
            push_result_finding(findings, "AUDIT-09", AuditSeverity::Warn, res, SUMMARY, format!("observed events = {events} (< 5)"));
            return;
        }
        if let AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { predictor_columns, .. }) = &res.analysis.kind {
            let p = predictor_columns.len();
            if p >= 1 && events < p.saturating_mul(10) {
                push_result_finding(
                    findings,
                    "AUDIT-09",
                    AuditSeverity::Warn,
                    res,
                    SUMMARY,
                    format!("observed events = {events} across {p} predictor(s) (< 10 events per predictor)"),
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// AUDIT-10 (Info): XY replicates fitted individually
// ---------------------------------------------------------------------------

fn count_rows_with_multiple_replicates(ds: &DataSheet, analyzed: &[usize]) -> Option<(usize, usize)> {
    let (mode, cols) = match &ds.archetype {
        TableArchetype::Xy(t) => (t.y_subcolumn_mode, &t.data_sets),
        TableArchetype::Grouped(t) => (t.subcolumn_mode, &t.data_sets),
        _ => return None,
    };
    match mode {
        SubcolumnMode::RawReplicates(k) if k >= 2 => {
            let mut multi_rows = 0_usize;
            for &col_idx in analyzed {
                if let Some(col) = cols.get(col_idx) {
                    for row in &col.cells {
                        if row.iter().filter(|c| c.active_number().is_some()).count() >= 2 {
                            multi_rows = multi_rows.saturating_add(1);
                        }
                    }
                }
            }
            (multi_rows > 0).then_some((multi_rows, k))
        }
        SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN | SubcolumnMode::MeanCvN => {
            let mut expanded_rows = 0_usize;
            for &col_idx in analyzed {
                if let Some(col) = cols.get(col_idx) {
                    for row in &col.cells {
                        if row.first().and_then(Cell::active_number).is_some() && row.get(2).and_then(Cell::active_number).is_some_and(|n| n > 1.0) {
                            expanded_rows = expanded_rows.saturating_add(1);
                        }
                    }
                }
            }
            (expanded_rows > 0).then_some((expanded_rows, 3))
        }
        _ => None,
    }
}

fn check_xy_replicates_fitted_individually(res: &ResultSheet, source_ds: Option<&DataSheet>, findings: &mut Vec<AuditFinding>) {
    let mode = match &res.analysis.kind {
        AnalysisKind::NonlinearRegression(nl) => nl.replicate_fit_mode,
        AnalysisKind::LinearRegression(lin) => lin.replicate_fit_mode,
        _ => return,
    };
    if mode != ReplicateFitMode::IndividualReplicates {
        return;
    }
    let Some(ds) = source_ds else {
        return;
    };
    let analyzed = analyzed_column_indices(ds, &res.analysis);
    let Some((multi_rows, subcols)) = count_rows_with_multiple_replicates(ds, &analyzed) else {
        return;
    };
    let evidence = format!("Individual replicates mode ({multi_rows} row(s) with multiple replicates across {subcols} subcolumns)");
    push_result_finding(
        findings,
        "AUDIT-10",
        AuditSeverity::Info,
        res,
        "Replicate Y subcolumns entered the regression individually; if subcolumns are technical replicates rather than independent units, parameter SEs and confidence intervals can be too narrow.",
        evidence,
    );
}

// ---------------------------------------------------------------------------
// AUDIT-11: Undocumented exclusions without CellExclusionNote
// ---------------------------------------------------------------------------

fn count_total_excluded_cells(ds: &DataSheet) -> usize {
    match &ds.archetype {
        TableArchetype::Xy(t) => {
            let x_ex = t.x_cells.iter().flat_map(|r| r.iter()).filter(|c| c.excluded).count();
            let y_ex = t.data_sets.iter().flat_map(|c| c.cells.iter()).flat_map(|r| r.iter()).filter(|c| c.excluded).count();
            x_ex.saturating_add(y_ex)
        }
        TableArchetype::Column(t) => t.data_sets.iter().flat_map(|c| c.cells.iter()).flat_map(|r| r.iter()).filter(|c| c.excluded).count(),
        TableArchetype::Grouped(t) => t.data_sets.iter().flat_map(|c| c.cells.iter()).flat_map(|r| r.iter()).filter(|c| c.excluded).count(),
        TableArchetype::Contingency(t) => t.data_sets.iter().flat_map(|c| c.cells.iter()).flat_map(|r| r.iter()).filter(|c| c.excluded).count(),
        TableArchetype::Survival(t) => {
            let t_ex = t.times.iter().filter(|c| c.excluded).count();
            let c_ex = t.cohorts.iter().flat_map(|c| c.cells.iter()).flat_map(|r| r.iter()).filter(|c| c.excluded).count();
            t_ex.saturating_add(c_ex)
        }
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().flat_map(|c| c.cells.iter()).flat_map(|r| r.iter()).filter(|c| c.excluded).count(),
        TableArchetype::MultipleVariables(t) => t.variables.iter().flat_map(|v| v.cells.iter()).filter(|c| c.excluded).count(),
        TableArchetype::Nested(t) => t.groups.iter().flat_map(|g| g.cells.iter()).flat_map(|r| r.iter()).filter(|c| c.excluded).count(),
    }
}

pub(super) fn check_undocumented_exclusions(ds: &DataSheet, findings: &mut Vec<AuditFinding>) {
    let total_excluded = count_total_excluded_cells(ds);
    if total_excluded == 0 {
        return;
    }
    let mut documented_coords: BTreeSet<CellCoord> = BTreeSet::new();
    for note in &ds.exclusion_notes {
        let has_text = !note.reason_tag.trim().is_empty() || !note.note.trim().is_empty();
        if has_text && ds.archetype.data_cell(note.coord).is_some_and(|c| c.excluded) {
            documented_coords.insert(note.coord);
        }
    }
    let documented = documented_coords.len().min(total_excluded);
    let undocumented = total_excluded.saturating_sub(documented);
    if undocumented == 0 {
        return;
    }
    findings.push(AuditFinding {
        rule_id: String::from("AUDIT-11"),
        severity: AuditSeverity::Warn,
        sheet_id: ds.id.as_str().to_owned(),
        sheet_title: ds.title.clone(),
        summary: String::from(
            "Excluded cells lack recorded exclusion notes; downstream methods reports cannot state why those observations were omitted.",
        ),
        evidence: format!("{undocumented} of {total_excluded} excluded cell(s) have no recorded exclusion reason"),
    });
}

// ---------------------------------------------------------------------------
// AUDIT-12 (Info): Exclusions present without sensitivity check
// ---------------------------------------------------------------------------

/// Canonical tab IDs explicitly produced by exclusion-sensitivity comparisons (never matching
/// unrelated ROC or diagnostic-accuracy `"Sensitivity"` tabs).
const EXCLUSION_SENSITIVITY_TAB_IDS: &[&str] = &[
    "exclusion-sensitivity",
    "exclusion_sensitivity",
    "sensitivity-comparison",
    "sensitivity_comparison",
    "all-data-sensitivity",
    "all_data_sensitivity",
];

fn has_exclusion_sensitivity_check(res: &ResultSheet) -> bool {
    if res.tabs.iter().any(|t| EXCLUSION_SENSITIVITY_TAB_IDS.contains(&t.id.as_str())) {
        return true;
    }
    res.checklist.iter().any(|c| {
        matches!(c.diagnostic_metric.as_deref(), Some("ExclusionSensitivityChecked" | "AllDataSensitivityComparison"))
            || matches!(c.assumption.as_str(), "Exclusion sensitivity comparison" | "All-data sensitivity comparison")
    })
}

fn check_exclusions_without_sensitivity_check(
    doc: &ProjectDocument,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
    findings: &mut Vec<AuditFinding>,
) {
    if matches!(res.analysis.kind, AnalysisKind::Transform(_)) {
        return;
    }
    let manual_excluded = match source_ds {
        Some(ds) => resolve_result_excluded_cell_count(ds, res),
        None => res
            .analysis
            .source_sheet_id
            .as_ref()
            .and_then(|sid| resolve_origin_data_sheet(doc, sid))
            .map_or(0, |ds| resolve_result_excluded_cell_count(ds, res)),
    };
    let rout_excluded = res.eliminated_outliers.len();
    let total_excluded = manual_excluded.saturating_add(rout_excluded);
    if total_excluded == 0 || has_exclusion_sensitivity_check(res) {
        return;
    }

    let evidence = if rout_excluded > 0 && manual_excluded > 0 {
        format!("{manual_excluded} manually excluded cell(s) and {rout_excluded} ROUT-eliminated point(s) with no recorded sensitivity comparison")
    } else if rout_excluded > 0 {
        format!("{rout_excluded} ROUT-eliminated point(s) with no recorded all-data sensitivity comparison")
    } else {
        format!("{manual_excluded} excluded cell(s) in analyzed scope with no recorded all-data sensitivity comparison")
    };
    push_result_finding(
        findings,
        "AUDIT-12",
        AuditSeverity::Info,
        res,
        "Observations were excluded without an accompanying all-data sensitivity comparison; the shift in estimate and confidence interval from excluding those points is unrecorded.",
        evidence,
    );
}

// ---------------------------------------------------------------------------
// AUDIT-13: Ambiguous curve fit
// ---------------------------------------------------------------------------

fn check_ambiguous_curve_fit(res: &ResultSheet, findings: &mut Vec<AuditFinding>) {
    if !matches!(res.analysis.kind, AnalysisKind::NonlinearRegression(_)) {
        return;
    }
    let ambiguous_curves: Vec<usize> = res.fitted_curves.iter().filter(|fc| fc.ambiguous).map(|fc| fc.data_set_index).collect();
    let checklist_hit = res.checklist.iter().find(|item| {
        if !matches!(item.status, ChecklistStatus::Warn | ChecklistStatus::Violated) {
            return false;
        }
        let assumption_lc = item.assumption.to_ascii_lowercase();
        let explanation_lc = item.explanation.to_ascii_lowercase();
        assumption_lc.contains("ambiguous")
            || (item.status == ChecklistStatus::Violated
                && assumption_lc.contains("identifiability")
                && (explanation_lc.contains("ambiguous") || explanation_lc.contains("unidentifiable") || explanation_lc.contains("redundant")))
    });

    if ambiguous_curves.is_empty() && checklist_hit.is_none() {
        return;
    }

    let evidence = if !ambiguous_curves.is_empty() {
        format!("{} of {} fitted curve(s) marked ambiguous", ambiguous_curves.len(), res.fitted_curves.len())
    } else {
        checklist_hit
            .and_then(|c| c.diagnostic_metric.clone())
            .or_else(|| checklist_hit.map(|c| c.assumption.clone()))
            .unwrap_or_else(|| String::from("Ambiguous parameter identifiability"))
    };
    push_result_finding(
        findings,
        "AUDIT-13",
        AuditSeverity::Warn,
        res,
        "One or more fitted curves are flagged as ambiguous or parameter-unidentifiable; parameter estimates and confidence intervals are poorly constrained by the data.",
        evidence,
    );
}

// ---------------------------------------------------------------------------
// AUDIT-14: Extrapolated midpoint
// ---------------------------------------------------------------------------

fn check_extrapolated_midpoint(res: &ResultSheet, findings: &mut Vec<AuditFinding>) {
    if !matches!(res.analysis.kind, AnalysisKind::NonlinearRegression(_)) {
        return;
    }
    let matches: Vec<&ChecklistItem> = res
        .checklist
        .iter()
        .filter(|item| {
            matches!(item.status, ChecklistStatus::Warn | ChecklistStatus::Violated) && item.assumption.contains("outside observed X range")
        })
        .collect();
    if matches.is_empty() {
        return;
    }
    let details: Vec<String> = matches.iter().map(|item| item.diagnostic_metric.clone().unwrap_or_else(|| item.assumption.clone())).collect();
    push_result_finding(
        findings,
        "AUDIT-14",
        AuditSeverity::Warn,
        res,
        "Fitted midpoint parameter lies outside the observed X range; potency estimates and confidence intervals rely on extrapolation beyond measured concentrations.",
        details.join("; "),
    );
}

// ---------------------------------------------------------------------------
// AUDIT-15: Fixed 0-100% plateau on normalised data
// ---------------------------------------------------------------------------

fn is_builtin_normalized_0_100_equation(equation_id: &str) -> bool {
    let canonical = curvebook_fit::canonical_builtin_equation_id(equation_id).unwrap_or(equation_id);
    NORMALIZED_0_100_EQUATION_IDS.contains(&canonical)
}

fn has_fixed_0_100_plateaus(rules: &[ParameterRule]) -> bool {
    let mut fixed_bottom_zero = false;
    let mut fixed_top_hundred = false;
    for rule in rules {
        if let ParameterScope::Constant(val) = rule.scope {
            if rule.name.eq_ignore_ascii_case("bottom") && val.is_finite() && (val - 0.0).abs() <= 1e-9 {
                fixed_bottom_zero = true;
            } else if rule.name.eq_ignore_ascii_case("top") && val.is_finite() && (val - 100.0).abs() <= 1e-9 {
                fixed_top_hundred = true;
            }
        }
    }
    fixed_bottom_zero && fixed_top_hundred
}

fn source_y_looks_percent_normalised(ds: &DataSheet, analyzed: &[usize]) -> bool {
    let cols = match &ds.archetype {
        TableArchetype::Xy(t) => &t.data_sets,
        TableArchetype::Grouped(t) => &t.data_sets,
        _ => return false,
    };
    let mut count = 0_usize;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &col_idx in analyzed {
        if let Some(col) = cols.get(col_idx) {
            for cell in col.cells.iter().flat_map(|r| r.iter()) {
                if let Some(v) = cell.active_number() {
                    count = count.saturating_add(1);
                    if v < min_y {
                        min_y = v;
                    }
                    if v > max_y {
                        max_y = v;
                    }
                }
            }
        }
    }
    count >= 2 && (-25.0..=25.0).contains(&min_y) && (75.0..=125.0).contains(&max_y)
}

fn check_fixed_zero_hundred_plateaus(doc: &ProjectDocument, res: &ResultSheet, source_ds: Option<&DataSheet>, findings: &mut Vec<AuditFinding>) {
    let AnalysisKind::NonlinearRegression(nl) = &res.analysis.kind else {
        return;
    };
    let equation_id = &nl.equation_id;
    let parameter_rules = &nl.parameter_rules;
    let builtin_norm = is_builtin_normalized_0_100_equation(equation_id);
    let fixed_rules = has_fixed_0_100_plateaus(parameter_rules);
    if !builtin_norm && !fixed_rules {
        return;
    }

    let upstream_norm = res.analysis.source_sheet_id.as_ref().and_then(|sid| crate::dag::find_upstream_any_normalisation(doc, sid));
    let looks_percent = source_ds.is_some_and(|ds| {
        let analyzed = analyzed_column_indices(ds, &res.analysis);
        source_y_looks_percent_normalised(ds, &analyzed)
    });

    if !builtin_norm && upstream_norm.is_none() && !looks_percent {
        return;
    }

    let eq_name = curvebook_fit::get_builtin_model(equation_id).map_or_else(|| equation_id.clone(), |model| model.name().to_owned());
    let evidence = match (builtin_norm, upstream_norm) {
        (true, Some(up)) => format!("{eq_name} (fixed 0\u{2013}100% plateaus) on normalised sheet `{}` ({})", up.id.as_str(), up.title()),
        (true, None) => format!("{eq_name} (fixed Bottom = 0, Top = 100)"),
        (false, Some(up)) => format!("Fixed Bottom = 0 and Top = 100 on normalised sheet `{}` ({}) ({eq_name})", up.id.as_str(), up.title()),
        (false, None) => format!("Fixed Bottom = 0 and Top = 100 on 0\u{2013}100% scaled Y data ({eq_name})"),
    };
    push_result_finding(
        findings,
        "AUDIT-15",
        AuditSeverity::Warn,
        res,
        "Curve fit fixes lower and upper plateaus at 0% and 100% on normalised data; fixing noisy endpoints removes plateau uncertainty and can bias midpoint and slope intervals.",
        evidence,
    );
}

// ============================================================================
// AUDIT-16: Historical calculation provenance advisories (R39.34)
// ============================================================================

fn check_calculation_provenance_advisories(res: &ResultSheet, findings: &mut Vec<AuditFinding>) {
    let assessment = super::assess_result_producer_provenance(res);
    let producer_label = assessment
        .producer_revision
        .as_ref()
        .map_or_else(|| String::from("missing producer_revision"), curvebook_doc::ProducerRevision::display_label);
    for adv in assessment.advisories {
        let evidence = format!(
            "{} | {} | {} | {} | {} (distinct from F2.11 live-rendering rules)",
            adv.id,
            adv.affected_range,
            adv.certainty.label(),
            producer_label,
            adv.method_description
        );
        let severity = match adv.certainty {
            super::ProvenanceCertainty::ConfirmedFromProducerRevision => AuditSeverity::Warn,
            super::ProvenanceCertainty::UncertainMissingProvenance => AuditSeverity::Info,
        };
        push_result_finding(findings, "AUDIT-16", severity, res, &adv.summary, evidence);
    }
}
