//! `ResultSheet` builders for Kaplan–Meier and Cox Proportional Hazards survival analyses.
//!
//! Delegates numerical estimation to `survival::km` (Kaplan & Meier, 1958; Mantel, 1966;
//! Brookmeyer & Crowley, 1982) and `survival::cox` (Cox, 1972; Therneau & Grambsch, 2000).

mod cox_sheet;
mod km_sheet;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistStatus, CurveSamplePoint, DataSheet, FittedCurveOverlay, LevelNumbering, MultipleVariablesTable,
    ObservationAccounting, ObservationAccountingKind, ResultCell, ResultSheet, ResultTabKind, SurvivalAnalysisSpec, SurvivalObservation,
    TableArchetype,
};
use curvebook_math::dist::norm_two_sided_isf;

use super::{cox_ph_regression, kaplan_meier_curve};
use crate::cox_ext::{ResolvedSurvivalStatusCoding, SurvivalCellStatus, compute_cox_vifs, cox_profile_likelihood_ci};
use curvebook_stats_core::common::{
    SurvivalFollowupSummary, TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote,
    append_small_sample_note, append_uncheckable_assumptions, checklist_item, ci_cell, count_cell, init_result_sheet, is_ignored_non_numeric_cell,
    num_cell, opt_num_cell, push_scalar, record_omitted_row_reason, resolve_stable_group_ref, sanitize_result_sheet_floats, text_cell,
    try_resolve_selected_indices, validate_selected_data_sets, values_equal_within_rounding,
};
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::multiplicity::MultiplicityProcedure;

use cox_sheet::{
    CoxDesignSpec, CoxSheetFormatOpts, append_cox_nested_comparison, append_cox_ph_diagnostics, append_cox_ph_scalars_and_tabs,
    append_cox_profile_curves, append_cox_snell_and_covariate_tabs, build_cox_design_subjects, cell_has_entry,
};
pub use km_sheet::executed_survival_multiplicity_method;
use km_sheet::{
    KmComparisonOpts, KmEndpointData, KmFormatOpts, MvKmSpec, append_km_endpoint_comparisons, append_km_rmst_tab, extract_mv_km_cohorts,
    partition_km_comparison_endpoints,
};

/// Render a confidence interval cell as `CiBound::Unavailable` whenever `se <= 0` or the endpoints
/// collapse within floating-point rounding (e.g. boundary `S(t) in {0, 1}`, all-censored RMST, or
/// boundary CIF), preserving genuine narrow and subnormal intervals.
pub(crate) fn non_degenerate_ci_cell(se: f64, lo: f64, hi: f64) -> ResultCell {
    if se.is_finite() && se > 0.0 && lo.is_finite() && hi.is_finite() && !values_equal_within_rounding(lo, hi) {
        ci_cell(lo, hi)
    } else {
        ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Unavailable, upper: curvebook_doc::CiBound::Unavailable }
    }
}

/// Return `(Some(lo), Some(hi))` for a curve-overlay CI point only when `se > 0` and the interval
/// has non-rounding width (emitting `(None, None)` on `t = 0`, all-censored, and boundary steps).
pub(crate) fn non_degenerate_overlay_ci(se: f64, lo: f64, hi: f64) -> (Option<f64>, Option<f64>) {
    if se.is_finite() && se > 0.0 && lo.is_finite() && hi.is_finite() && !values_equal_within_rounding(lo, hi) {
        (Some(lo), Some(hi))
    } else {
        (None, None)
    }
}

pub(super) fn is_binary_status_column(mv: &MultipleVariablesTable, col_idx: usize, coding: &ResolvedSurvivalStatusCoding) -> bool {
    let Some(var) = mv.variables.get(col_idx) else {
        return false;
    };
    let mut count = 0_usize;
    for cell in &var.cells {
        if cell.excluded || cell.is_empty() {
            continue;
        }
        if coding.matches_any_code(cell) {
            count += 1;
        } else {
            return false;
        }
    }
    count > 0
}

pub(super) struct MvKmObsBuffers<'a> {
    pub(super) omitted_rows: &'a mut Vec<(usize, (bool, bool, bool))>,
    pub(super) negative_time_rows: &'a mut Vec<usize>,
    pub(super) unknown_status_rows: &'a mut Vec<usize>,
}

pub(super) fn parse_mv_km_obs(
    r: usize,
    tc: Option<&Cell>,
    sc: Option<&Cell>,
    coding: &ResolvedSurvivalStatusCoding,
    flags: (bool, bool),
    buf: &mut MvKmObsBuffers<'_>,
) -> Result<Option<SurvivalObservation>, StatsError> {
    let (row_has_excl, row_has_non_num) = flags;
    let Some(t) = tc.and_then(Cell::active_number) else {
        buf.omitted_rows.push((r, (row_has_excl, row_has_non_num, false)));
        return Ok(None);
    };
    if !t.is_finite() {
        buf.omitted_rows.push((r, (row_has_excl, true, false)));
        return Ok(None);
    }
    if t < 0.0 {
        buf.omitted_rows.push((r, (row_has_excl, row_has_non_num, true)));
        buf.negative_time_rows.push(r);
        return Ok(None);
    }
    let Some(sc) = sc else {
        buf.omitted_rows.push((r, (row_has_excl, row_has_non_num, false)));
        return Ok(None);
    };
    let status = match coding.parse_cell(sc)? {
        SurvivalCellStatus::Status(s) => s,
        SurvivalCellStatus::UnknownExcluded => {
            buf.omitted_rows.push((r, (row_has_excl, row_has_non_num, true)));
            buf.unknown_status_rows.push(r);
            return Ok(None);
        }
        SurvivalCellStatus::NonNumericIgnored => {
            buf.omitted_rows.push((r, (row_has_excl, true, false)));
            return Ok(None);
        }
        SurvivalCellStatus::Missing => {
            buf.omitted_rows.push((r, (row_has_excl, row_has_non_num, false)));
            return Ok(None);
        }
    };
    Ok(Some(SurvivalObservation { row: r, time: curvebook_math::normalize_zero(t), status }))
}

// ============================================================================
// ResultSheet Builder
// ============================================================================

struct SurvivalTableExtraction {
    cohorts: Vec<(usize, String, Vec<SurvivalObservation>)>,
    accounting: ObservationAccounting,
    ignored_non_numeric: Vec<(String, usize)>,
    negative_time_rows: usize,
    negative_time_by_cohort: Vec<(String, usize)>,
    unknown_status_rows: usize,
}

fn extract_survival_table_cohorts_with_accounting(
    table: &curvebook_doc::SurvivalTable,
    indices: &[usize],
    coding: &ResolvedSurvivalStatusCoding,
) -> Result<SurvivalTableExtraction, StatsError> {
    coding.validate()?;
    let mut accounting = ObservationAccounting::new(ObservationAccountingKind::Survival, 0);
    let mut time_non_num = 0_usize;
    let mut counted_time_non_num = vec![false; table.row_count()];
    let mut counted_time_neg = vec![false; table.row_count()];
    let mut neg_by_cohort = vec![0_usize; indices.len()];
    let mut unknown_status_rows = 0_usize;
    let mut cohort_non_num = vec![0_usize; indices.len()];

    for (row, tc) in table.times.iter().enumerate() {
        let any_selected_entry =
            indices.iter().any(|&c_idx| table.cohorts.get(c_idx).is_some_and(|c| cell_has_entry(c.cells.get(row).and_then(|s| s.first()))));
        let any_cohort_entry = table.cohorts.iter().any(|c| cell_has_entry(c.cells.get(row).and_then(|s| s.first())));
        if tc.excluded && (any_selected_entry || !any_cohort_entry) {
            accounting.excluded_cells += 1;
        }
    }
    for &c_idx in indices {
        let cohort = table.cohorts.get(c_idx).ok_or(StatsError::MissingColumn { index: c_idx })?;
        for row in 0..table.row_count() {
            if let Some(sc) = cohort.cells.get(row).and_then(|s| s.first())
                && sc.excluded
            {
                accounting.excluded_cells += 1;
            }
        }
    }

    // Track rows where elapsed time has an entry (or exclusion) but no cohort has any status entry.
    for (row, counted_slot) in counted_time_non_num.iter_mut().enumerate() {
        let tc = table.times.get(row);
        let any_cohort_entry = table.cohorts.iter().any(|c| cell_has_entry(c.cells.get(row).and_then(|s| s.first())));
        if !any_cohort_entry && cell_has_entry(tc) {
            let t_excl = tc.is_some_and(|c| c.excluded);
            let t_non_num = tc.is_some_and(is_ignored_non_numeric_cell);
            if t_non_num && !*counted_slot {
                *counted_slot = true;
                time_non_num += 1;
                accounting.ignored_non_numeric_cells += 1;
            }
            let t_neg = !t_excl && !t_non_num && tc.and_then(|c| c.active_number()).is_some_and(|v| v.is_finite() && v < 0.0);
            if t_neg && !counted_time_neg[row] {
                counted_time_neg[row] = true;
            }
            record_omitted_row_reason(&mut accounting, t_excl, t_non_num, t_neg);
        }
    }

    let mut list = Vec::with_capacity(indices.len());
    for (pos, &c_idx) in indices.iter().enumerate() {
        let cohort = table.cohorts.get(c_idx).ok_or(StatsError::MissingColumn { index: c_idx })?;
        let mut obs = Vec::new();
        for (row, status_subs) in cohort.cells.iter().enumerate() {
            let Some(status_cell) = status_subs.first() else {
                continue;
            };
            if status_cell.excluded || status_cell.is_empty() {
                continue;
            }
            let Some(time_cell) = table.times.get(row) else {
                continue;
            };
            if time_cell.excluded || time_cell.is_empty() {
                continue;
            }
            let Some(t_raw) = time_cell.active_number() else {
                if !counted_time_non_num[row] {
                    counted_time_non_num[row] = true;
                    time_non_num += 1;
                    accounting.ignored_non_numeric_cells += 1;
                }
                record_omitted_row_reason(&mut accounting, false, true, false);
                continue;
            };
            if !t_raw.is_finite() {
                if !counted_time_non_num[row] {
                    counted_time_non_num[row] = true;
                    time_non_num += 1;
                    accounting.ignored_non_numeric_cells += 1;
                }
                record_omitted_row_reason(&mut accounting, false, true, false);
                continue;
            }
            if t_raw < 0.0 {
                neg_by_cohort[pos] += 1;
                if !counted_time_neg[row] {
                    counted_time_neg[row] = true;
                    record_omitted_row_reason(&mut accounting, false, false, true);
                }
                continue;
            }
            let t = curvebook_math::normalize_zero(t_raw);
            match coding.parse_cell(status_cell)? {
                SurvivalCellStatus::Status(status) => obs.push(SurvivalObservation { row, time: t, status }),
                SurvivalCellStatus::UnknownExcluded => {
                    unknown_status_rows += 1;
                    record_omitted_row_reason(&mut accounting, false, false, true);
                }
                SurvivalCellStatus::NonNumericIgnored => {
                    cohort_non_num[pos] += 1;
                    accounting.ignored_non_numeric_cells += 1;
                    record_omitted_row_reason(&mut accounting, false, true, false);
                }
                SurvivalCellStatus::Missing => {
                    record_omitted_row_reason(&mut accounting, false, false, false);
                }
            }
        }

        // Audit rows in this cohort where status had an entry but was not retained (excluded or missing time/status).
        for (row, status_subs) in cohort.cells.iter().enumerate() {
            let sc = status_subs.first();
            if !cell_has_entry(sc) {
                continue;
            }
            let tc = table.times.get(row);
            let s_excl = sc.is_some_and(|c| c.excluded);
            let t_excl = tc.is_some_and(|c| c.excluded);
            let s_missing = sc.is_none_or(|c| c.excluded || c.is_empty());
            let t_missing = tc.is_none_or(|c| c.excluded || c.is_empty());
            if s_missing || t_missing {
                let s_non_num = sc.is_some_and(|c| coding.is_ignored_non_numeric_status(c));
                let t_non_num = tc.is_some_and(is_ignored_non_numeric_cell);
                if s_non_num {
                    cohort_non_num[pos] += 1;
                    accounting.ignored_non_numeric_cells += 1;
                }
                if t_non_num && !counted_time_non_num[row] {
                    counted_time_non_num[row] = true;
                    time_non_num += 1;
                    accounting.ignored_non_numeric_cells += 1;
                }
                record_omitted_row_reason(&mut accounting, s_excl || t_excl, s_non_num || t_non_num, false);
            }
        }

        list.push((c_idx, cohort.title.clone(), obs));
    }

    let mut ignored_non_numeric = Vec::new();
    if time_non_num > 0 {
        let lbl = if table.time_title.trim().is_empty() { String::from("Time") } else { table.time_title.clone() };
        ignored_non_numeric.push((lbl, time_non_num));
    }
    for (pos, &count) in cohort_non_num.iter().enumerate() {
        if count > 0 {
            ignored_non_numeric.push((table.cohorts[indices[pos]].title.clone(), count));
        }
    }
    let negative_time_rows = counted_time_neg.into_iter().filter(|&v| v).count();
    let negative_time_by_cohort: Vec<(String, usize)> = indices
        .iter()
        .zip(neg_by_cohort)
        .filter(|(_, count)| *count > 0)
        .map(|(&c_idx, count)| (table.cohorts[c_idx].title.clone(), count))
        .collect();
    Ok(SurvivalTableExtraction { cohorts: list, accounting, ignored_non_numeric, negative_time_rows, negative_time_by_cohort, unknown_status_rows })
}

fn mv_km_spec<'a>(selected: &'a [usize], surv_spec: &'a SurvivalAnalysisSpec) -> Result<MvKmSpec<'a>, StatsError> {
    let SurvivalAnalysisSpec::KaplanMeier {
        mv_time_column,
        mv_status_column,
        mv_group_column,
        event_code,
        censored_code,
        status_codes,
        treat_other_as,
        mv_status_columns,
        mv_group_columns,
        ..
    } = surv_spec
    else {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "KaplanMeier" });
    };
    Ok(MvKmSpec {
        selected,
        mv_time_column: *mv_time_column,
        mv_status_column: *mv_status_column,
        mv_group_column: *mv_group_column,
        mv_status_columns,
        mv_group_columns,
        status_coding: ResolvedSurvivalStatusCoding::from_spec(*event_code, *censored_code, status_codes.as_ref(), *treat_other_as),
    })
}

/// Cohorts of a Kaplan-Meier analysis on a Multiple Variables table in the order that its control
/// group and selected pairs count them; `None` for other tables or when no cohorts can be read.
#[must_use]
pub fn kaplan_meier_level_numbering(sheet: &DataSheet, spec: &AnalysisSpec, surv_spec: &SurvivalAnalysisSpec) -> Option<LevelNumbering> {
    let TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
        return None;
    };
    extract_mv_km_cohorts(mv, &mv_km_spec(&spec.selected_data_sets, surv_spec).ok()?).ok()?.numbering
}

fn resolve_km_reference_and_multiplicity<'a>(
    reference_group: Option<&curvebook_doc::StableGroupRef>,
    multiplicity: &'a curvebook_doc::MultiplicitySpec,
    indices: &[usize],
    labels: &[&str],
) -> Result<(Option<usize>, std::borrow::Cow<'a, curvebook_doc::MultiplicitySpec>), StatsError> {
    let pairs: Vec<(usize, &str)> = indices.iter().copied().zip(labels.iter().copied()).collect();
    let ref_pos = resolve_stable_group_ref(reference_group, &pairs)?;
    let eff_mult = if let Some(rp) = ref_pos
        && multiplicity.selected_pairs.is_none()
        && (multiplicity.effective_control_column().is_some() || matches!(multiplicity.method, curvebook_doc::MultiplicityMethod::Dunnett { .. }))
    {
        std::borrow::Cow::Owned(multiplicity.clone().with_control_column(indices[rp]))
    } else {
        std::borrow::Cow::Borrowed(multiplicity)
    };
    Ok((ref_pos, eff_mult))
}

type TaggedKmCohort = (usize, String, Vec<SurvivalObservation>, Option<(usize, String)>);

struct ExtractedKmSheet {
    cohorts: Vec<TaggedKmCohort>,
    accounting: curvebook_doc::ObservationAccounting,
    ignored_non_numeric: Vec<(String, usize)>,
    multi_status: bool,
    negative_time_rows: usize,
    negative_time_by_cohort: Vec<(String, usize)>,
    unknown_status_rows: usize,
    resolved_kind: Option<AnalysisKind>,
}

fn extract_km_cohorts_for_sheet(sheet: &DataSheet, spec: &AnalysisSpec, surv_spec: &SurvivalAnalysisSpec) -> Result<ExtractedKmSheet, StatsError> {
    let SurvivalAnalysisSpec::KaplanMeier { event_code, censored_code, status_codes, treat_other_as, .. } = surv_spec else {
        return Err(StatsError::IncompatibleTable { analysis: "Kaplan-Meier survival", actual: sheet.archetype.kind() });
    };
    match &sheet.archetype {
        TableArchetype::Survival(table) => {
            let indices = try_resolve_selected_indices(&spec.selected_data_sets, table.cohorts.len())?;
            if indices.is_empty() {
                return Err(StatsError::EmptyInput);
            }
            let coding = ResolvedSurvivalStatusCoding::for_survival_table(table, *event_code, *censored_code, status_codes.as_ref(), *treat_other_as);
            let ext = extract_survival_table_cohorts_with_accounting(table, &indices, &coding)?;
            let cohorts = ext.cohorts.into_iter().map(|(i, l, o)| (i, l, o, None)).collect();
            Ok(ExtractedKmSheet {
                cohorts,
                accounting: ext.accounting,
                ignored_non_numeric: ext.ignored_non_numeric,
                multi_status: false,
                negative_time_rows: ext.negative_time_rows,
                negative_time_by_cohort: ext.negative_time_by_cohort,
                unknown_status_rows: ext.unknown_status_rows,
                resolved_kind: None,
            })
        }
        TableArchetype::MultipleVariables(mv) => {
            let mv_ext = extract_mv_km_cohorts(mv, &mv_km_spec(&spec.selected_data_sets, surv_spec)?)?;
            let resolved_kind = if let Some(numbering) = &mv_ext.numbering {
                Some(
                    curvebook_doc::resolve_level_references(
                        &AnalysisKind::Survival(surv_spec.clone()),
                        &spec.level_numbering,
                        std::slice::from_ref(numbering),
                    )
                    .map_err(|level| StatsError::ReferenceLevelWithoutData { level })?,
                )
            } else {
                None
            };
            let cohorts = mv_ext.cohorts.into_iter().zip(mv_ext.endpoint_tags).map(|((i, l, o), ep)| (i, l, o, ep)).collect();
            Ok(ExtractedKmSheet {
                cohorts,
                accounting: mv_ext.accounting,
                ignored_non_numeric: mv_ext.ignored_non_numeric,
                multi_status: mv_ext.multi_status,
                negative_time_rows: mv_ext.negative_time_rows,
                negative_time_by_cohort: mv_ext.negative_time_by_cohort,
                unknown_status_rows: mv_ext.unknown_status_rows,
                resolved_kind,
            })
        }
        other => Err(StatsError::IncompatibleTable { analysis: "Kaplan-Meier survival", actual: other.kind() }),
    }
}

fn retain_non_empty_km_cohorts(
    cohorts: &mut Vec<TaggedKmCohort>,
    negative_time_rows: usize,
    omitted_invalid: usize,
) -> Result<Vec<String>, StatsError> {
    let mut omitted_cohorts = Vec::new();
    cohorts.retain(|(_, label, obs, _)| {
        if obs.is_empty() {
            omitted_cohorts.push(label.clone());
            false
        } else {
            true
        }
    });
    if cohorts.is_empty() {
        return if negative_time_rows > 0 || omitted_invalid > 0 {
            Err(StatsError::InsufficientSampleSize {
                context: "Kaplan-Meier survival (no valid t >= 0 rows remain after omitting invalid rows)",
                required: 1,
                actual: 0,
            })
        } else {
            Err(StatsError::EmptyInput)
        };
    }
    Ok(omitted_cohorts)
}

/// Execute a [`SurvivalAnalysisSpec`] against a `Survival` or `MultipleVariables` [`DataSheet`].
///
/// # Edge cases (Kaplan–Meier)
///
/// A selected cohort with no included observations (every cell blank or excluded) is left out of
/// the analysis and listed in an `Info` checklist item and footnote; the remaining cohorts are
/// analysed as if it were not selected. Excluding one arm of a three-arm table therefore yields the
/// two-arm comparison and hazard ratios rather than an error. If no cohort has any included
/// observation the analysis returns [`StatsError::EmptyInput`].
pub fn run_survival_analysis(sheet: &DataSheet, spec: &AnalysisSpec, surv_spec: &SurvivalAnalysisSpec) -> Result<ResultSheet, StatsError> {
    let mut out = init_result_sheet(spec)?;
    let confidence = spec.confidence_level;
    let p_fmt = spec.p_value_format;

    match surv_spec {
        SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox,
            gehan_breslow_wilcoxon,
            trend_test,
            asymmetrical_greenwood_ci,
            multiplicity,
            event_code: _,
            censored_code: _,
            status_codes: _,
            treat_other_as: _,
            ratio_median_ci,
            compute_rmst,
            rmst_horizon,
            reference_group,
            display_metric,
            ..
        } => {
            let ExtractedKmSheet {
                mut cohorts,
                mut accounting,
                ignored_non_numeric,
                multi_status,
                negative_time_rows,
                negative_time_by_cohort,
                unknown_status_rows,
                resolved_kind,
            } = extract_km_cohorts_for_sheet(sheet, spec, surv_spec)?;

            let multiplicity = match &resolved_kind {
                Some(AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. })) => multiplicity,
                _ => multiplicity,
            };

            // Cohorts whose cells are all blank or excluded carry no information; drop them so a
            // fully excluded arm reduces the comparison instead of failing the whole analysis.
            let omitted_cohorts = retain_non_empty_km_cohorts(&mut cohorts, negative_time_rows, accounting.omitted_invalid)?;

            let indices: Vec<usize> = cohorts.iter().map(|(idx, _, _, _)| *idx).collect();
            let labels: Vec<&str> = cohorts.iter().map(|(_, lbl, _, _)| lbl.as_str()).collect();
            let (ref_pos, multiplicity_cow) = resolve_km_reference_and_multiplicity(reference_group.as_ref(), multiplicity, &indices, &labels)?;
            let multiplicity = multiplicity_cow.as_ref();
            validate_km_multiplicity_targets(&indices, multiplicity)?;
            let mut cohort_obs = Vec::with_capacity(cohorts.len());
            let mut km_results = Vec::with_capacity(cohorts.len());
            let mut endpoint_tags = Vec::with_capacity(cohorts.len());
            for (pos, (c_idx, label, obs, ep_tag)) in cohorts.into_iter().enumerate() {
                let km = kaplan_meier_curve(&label, &obs, *asymmetrical_greenwood_ci, confidence)?;
                if let Some(med) = km.median_survival {
                    push_scalar(&mut out, format!("Median survival ({})", km.label), Some(c_idx), med);
                }
                let mut curve_pts = Vec::with_capacity(km.steps.len() + 1);
                curve_pts.push(CurveSamplePoint { x: 0.0, y: 1.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None });
                for s in &km.steps {
                    let (ci_lower, ci_upper) = match (s.ci_lower, s.ci_upper) {
                        (Some(lo), Some(hi)) => non_degenerate_overlay_ci(s.greenwood_se, lo, hi),
                        _ => (None, None),
                    };
                    curve_pts.push(CurveSamplePoint { x: s.time, y: s.survival, ci_lower, ci_upper, pred_lower: None, pred_upper: None });
                }
                out.fitted_curves.push(FittedCurveOverlay {
                    data_set_index: c_idx,
                    equation_id: format!("Kaplan-Meier:{}", pos),
                    converged: true,
                    ambiguous: false,
                    points: curve_pts,
                });
                cohort_obs.push(obs);
                km_results.push(km);
                endpoint_tags.push(ep_tag);
            }

            // Median survival summary tab (prominent per-cohort Events / N first; SP1.1, SP8.3).
            let mut m_tab = TabBuilder::new("km-summary", "Kaplan\u{2013}Meier Cohort Summary", ResultTabKind::MainSummary).headers([
                String::from("Events / N"),
                String::from("N total"),
                String::from("Events"),
                String::from("Censored"),
                String::from("Median survival"),
                format!("{}% CI (median)", confidence.percent()),
            ]);
            for km in &km_results {
                let med_ci = match km.median_ci {
                    (Some(lo), Some(hi)) => ci_cell(lo, hi),
                    (Some(lo), None) => {
                        ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Finite(lo), upper: curvebook_doc::CiBound::Open }
                    }
                    _ => ResultCell::Empty,
                };
                m_tab.push_row(
                    km.label.clone(),
                    [
                        text_cell(format!("{} / {}", km.n_events, km.n_total)),
                        count_cell(km.n_total),
                        count_cell(km.n_events),
                        count_cell(km.n_censored),
                        opt_num_cell(km.median_survival),
                        med_ci,
                    ],
                );
            }
            out.tabs.push(m_tab.build());

            // Number at risk & full KM schedule tab (SC-A6.1 Greenwood SE + omitted boundary CIs,
            // SC-A6.2 Censored count, SC-A6.3 Fraction/Percent x Survival/Cumulative Event parity).
            // Columns 0..=5 preserve fixed indices consumed by chart-core `survival_nar.rs`.
            let metric = display_metric.unwrap_or(curvebook_doc::SurvivalDisplayMetric::FractionSurvival);
            let mut nar_tab = TabBuilder::new("number-at-risk", "Survival Schedule & Number at Risk", ResultTabKind::NumberAtRisk).headers([
                String::from("Cohort"),
                String::from("Time"),
                String::from("At risk"),
                String::from("Events"),
                String::from(metric.schedule_value_header()),
                metric.schedule_ci_header(confidence.percent()),
                String::from("Censored"),
                String::from(metric.schedule_se_header()),
            ]);
            let mut nar_unavail_ci = false;
            for km in &km_results {
                for s in &km.steps {
                    let ci_display = match (s.ci_lower, s.ci_upper) {
                        (Some(lo), Some(hi)) => {
                            let (t_lo, t_hi) = metric.transform_ci(lo, hi);
                            non_degenerate_ci_cell(metric.transform_se(s.greenwood_se), t_lo, t_hi)
                        }
                        _ => {
                            ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Unavailable, upper: curvebook_doc::CiBound::Unavailable }
                        }
                    };
                    if matches!(ci_display, ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Unavailable, .. }) {
                        nar_unavail_ci = true;
                    }
                    let se_display = if s.survival <= 0.0 { text_cell("Unavailable") } else { num_cell(metric.transform_se(s.greenwood_se)) };
                    nar_tab.push_row(
                        format!("{} @ {:.3}", km.label, s.time),
                        [
                            text_cell(km.label.clone()),
                            num_cell(s.time),
                            count_cell(s.n_at_risk),
                            count_cell(s.n_events),
                            num_cell(metric.transform_probability(s.survival)),
                            ci_display,
                            count_cell(s.n_censored),
                            se_display,
                        ],
                    );
                }
            }
            if metric != curvebook_doc::SurvivalDisplayMetric::FractionSurvival {
                nar_tab.push_footnote(format!(
                    "Schedule displayed as {} (log-rank tests, hazard ratios, median survival, and underlying fitted survival probabilities are invariant to display orientation and scale).",
                    metric.schedule_value_header()
                ));
            }
            if nar_unavail_ci {
                nar_tab.push_footnote(
                    "Pointwise Greenwood confidence intervals are marked unavailable when undefined or degenerate at boundaries (S(t) = 1 before any event, where Greenwood variance is zero; S(t) = 0 after the risk set drops to zero, where the final Greenwood term is indeterminate; or when bounds collapse within rounding).",
                );
            }
            out.tabs.push(nar_tab.build());

            // Curve comparisons across independent cohorts. When cohorts arise from multiple status
            // columns on the same subjects, keep valid within-status between-group comparisons and
            // omit cross-endpoint comparisons.
            let mut endpoint_groups = partition_km_comparison_endpoints(&endpoint_tags, multi_status, cohort_obs.len());
            if let Some(rp) = ref_pos {
                for (_, positions) in &mut endpoint_groups {
                    if positions.len() == 2 && positions[0] == rp {
                        positions.swap(0, 1);
                    }
                }
            }
            let km_data = KmEndpointData {
                endpoint_groups: &endpoint_groups,
                indices: &indices,
                km_results: &km_results,
                cohort_obs: &cohort_obs,
                multi_status,
                ref_pos,
            };
            let km_fmt = KmFormatOpts { p_fmt, confidence };
            if multi_status && endpoint_groups.is_empty() && cohort_obs.len() >= 2 {
                let msg = String::from(
                    "Independent-sample survival comparisons (log-rank, Gehan-Breslow-Wilcoxon, trend, hazard ratios, pairwise comparisons, and median-ratio CIs) were omitted because cohorts arise from multiple status columns measured on the same subjects (paired/correlated endpoints).",
                );
                if let Some(tab) = out.tabs.first_mut() {
                    tab.footnotes.push(msg.clone());
                }
                out.checklist.push(checklist_item(
                    "Paired multi-status endpoints (independent comparisons skipped)",
                    ChecklistStatus::Warn,
                    Some(format!("{} multi-status cohort curves", cohort_obs.len())),
                    msg,
                ));
            } else if !endpoint_groups.is_empty() {
                if multi_status {
                    let msg = String::from(
                        "Multiple status columns share the same subjects (paired/correlated endpoints): independent curve comparisons, hazard ratios, and pairwise tests were computed separately within each status column, and cross-endpoint comparisons were omitted.",
                    );
                    if let Some(tab) = out.tabs.first_mut() {
                        tab.footnotes.push(msg.clone());
                    }
                    out.checklist.push(checklist_item(
                        "Paired multi-status endpoints (cross-endpoint comparisons omitted)",
                        ChecklistStatus::Warn,
                        Some(format!("{} within-status comparison group(s)", endpoint_groups.len())),
                        msg,
                    ));
                }
                append_km_endpoint_comparisons(
                    &mut out,
                    &km_data,
                    &KmComparisonOpts {
                        log_rank_mantel_cox: *log_rank_mantel_cox,
                        gehan_breslow_wilcoxon: *gehan_breslow_wilcoxon,
                        trend_test: *trend_test,
                        ratio_median_ci: *ratio_median_ci,
                        multiplicity,
                    },
                    km_fmt,
                )?;
            }

            if *compute_rmst {
                append_km_rmst_tab(&mut out, &km_data, *rmst_horizon, km_fmt)?;
            }

            let min_events = km_results.iter().map(|k| k.n_events).min().unwrap_or(0);
            let total_kept: usize = km_results.iter().map(|k| k.n_total).sum();
            let total_events: usize = km_results.iter().map(|k| k.n_events).sum();
            let total_censored: usize = km_results.iter().map(|k| k.n_censored).sum();
            accounting.analyzed = total_kept;
            accounting.events = Some(total_events);
            accounting.censored = Some(total_censored);
            let omitted_rows = accounting.rows_omitted();
            out.observation_accounting = Some(accounting);
            out.checklist.push(checklist_item(
                "Event counts & censoring",
                if min_events >= 5 { ChecklistStatus::Info } else { ChecklistStatus::Warn },
                Some(format!("min cohort events = {min_events}")),
                "Kaplan-Meier assumes non-informative censoring; medians cannot be estimated if survival remains above 0.5.",
            ));
            append_omitted_cohorts_checklist_and_footnote(&mut out, &omitted_cohorts);
            append_survival_input_notes(
                &mut out,
                negative_time_rows,
                &negative_time_by_cohort,
                unknown_status_rows,
                &accounting,
                cohort_obs.iter().flatten().any(|o| o.time == 0.0 && o.status == curvebook_doc::SurvivalStatus::Event),
            );
            append_listwise_filtered_checklist_and_footnote(&mut out, "Kaplan-Meier survival", omitted_rows, total_kept);
            append_ignored_text_checklist_and_footnote(&mut out, "Kaplan-Meier survival", &ignored_non_numeric);
            let km_ns: Vec<usize> = km_results.iter().map(|k| k.n_total).collect();
            let km_times: Vec<f64> = cohort_obs.iter().flat_map(|obs| obs.iter().map(|o| o.time)).collect();
            append_small_sample_note(&mut out.checklist, &km_ns, "per group");
            append_uncheckable_assumptions(&mut out.checklist, Some(SurvivalFollowupSummary::from_times(&km_times)));
        }
        SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column,
            status_column,
            predictor_columns,
            reference_levels,
            tie_method,
            formula,
            covariate_profiles,
            nested_comparison,
            emit_cox_snell_residuals,
            ci_method,
            event_code,
            censored_code,
            status_codes,
            treat_other_as,
        } => {
            let TableArchetype::MultipleVariables(mv) = &sheet.archetype else {
                return Err(StatsError::IncompatibleTable { analysis: "Cox proportional hazards", actual: sheet.archetype.kind() });
            };
            validate_selected_data_sets(&spec.selected_data_sets, mv.variables.len())?;
            let status_coding = ResolvedSurvivalStatusCoding::from_spec(*event_code, *censored_code, status_codes.as_ref(), *treat_other_as);
            let extraction = build_cox_design_subjects(
                mv,
                &CoxDesignSpec {
                    time_column: *time_column,
                    status_column: *status_column,
                    predictor_columns,
                    reference_levels,
                    formula: formula.as_ref(),
                    nested_comparison: nested_comparison.as_ref(),
                    covariate_profiles,
                    status_coding,
                },
            )?;
            let mut cox = cox_ph_regression(&extraction.subjects, &extraction.pred_names, *tie_method, confidence)?;
            let p = cox.covariates.len();
            let vifs = compute_cox_vifs(&extraction.subjects, p);
            let beta_hat: Vec<f64> = cox.covariates.iter().map(|c| c.beta).collect();
            let se_hat: Vec<f64> = cox.covariates.iter().map(|c| c.se).collect();
            let z_crit = norm_two_sided_isf(confidence.alpha())?;

            let (beta_cis, used_profile_ci) = if *ci_method == curvebook_doc::RegressionCiMethod::ProfileLikelihood && cox.converged {
                let prof = cox_profile_likelihood_ci(&extraction.subjects, &beta_hat, &se_hat, cox.log_lik_model, *tie_method, confidence)?;
                if prof.iter().all(|&(lo, hi)| !lo.is_nan() && !hi.is_nan()) {
                    for (cov, &(lo, hi)) in cox.covariates.iter_mut().zip(prof.iter()) {
                        let (hr_lo, hr_hi) = (lo.exp(), hi.exp());
                        cov.hr_ci = if hr_lo.is_finite() && hr_hi.is_finite() && hr_lo > 0.0 && !values_equal_within_rounding(hr_lo, hr_hi) {
                            (hr_lo, hr_hi)
                        } else {
                            (f64::NAN, f64::NAN)
                        };
                    }
                    (prof, true)
                } else {
                    let wald: Vec<(f64, f64)> = cox
                        .covariates
                        .iter()
                        .map(|c| if c.se.is_finite() { (c.beta - z_crit * c.se, c.beta + z_crit * c.se) } else { (f64::NAN, f64::NAN) })
                        .collect();
                    (wald, false)
                }
            } else {
                let wald: Vec<(f64, f64)> = cox
                    .covariates
                    .iter()
                    .map(|c| if c.se.is_finite() { (c.beta - z_crit * c.se, c.beta + z_crit * c.se) } else { (f64::NAN, f64::NAN) })
                    .collect();
                (wald, false)
            };

            append_cox_ph_scalars_and_tabs(
                &mut out,
                &cox,
                &beta_cis,
                &vifs,
                CoxSheetFormatOpts { requested_ci: *ci_method, used_profile_ci, confidence, p_fmt },
            );
            append_cox_profile_curves(&mut out, &cox, &extraction.x_means, &beta_hat, &extraction.profile_vectors)?;
            if let Some((red_names, red_subjects)) = &extraction.nested_subjects {
                let red_cox = cox_ph_regression(red_subjects, red_names, *tie_method, confidence)?;
                append_cox_nested_comparison(&mut out, &cox, &red_cox, &extraction.subjects, red_subjects, p_fmt, confidence.alpha())?;
            }
            if *emit_cox_snell_residuals {
                append_cox_snell_and_covariate_tabs(&mut out, &extraction.subjects, &extraction.row_labels, &extraction.pred_names, &beta_hat, &cox)?;
            }
            append_cox_ph_diagnostics(&mut out, &cox, confidence.alpha());
            let mut accounting = extraction.accounting;
            accounting.analyzed = cox.n_subjects;
            accounting.events = Some(cox.n_events);
            accounting.censored = Some(cox.n_subjects.saturating_sub(cox.n_events));
            let omitted_rows = accounting.rows_omitted();
            out.observation_accounting = Some(accounting);
            append_survival_input_notes(
                &mut out,
                extraction.negative_time_rows,
                &[],
                extraction.unknown_status_rows,
                &accounting,
                extraction.subjects.iter().any(|s| s.time == 0.0 && s.event),
            );
            append_listwise_filtered_checklist_and_footnote(&mut out, "Cox proportional hazards", omitted_rows, extraction.subjects.len());
            append_ignored_text_checklist_and_footnote(&mut out, "Cox proportional hazards", &extraction.ignored_non_numeric);
            let cox_times: Vec<f64> = extraction.subjects.iter().map(|s| s.time).collect();
            append_small_sample_note(&mut out.checklist, &[cox.n_subjects], "subjects");
            append_uncheckable_assumptions(&mut out.checklist, Some(SurvivalFollowupSummary::from_times(&cox_times)));
        }
    }

    sanitize_result_sheet_floats(&mut out)?;
    Ok(out)
}

/// Validate explicit `control_column` / `selected_pairs` references against surviving active
/// cohorts before dispatching to the 1-, 2-, or 3+-cohort comparison paths (`F58`).
fn validate_km_multiplicity_targets(indices: &[usize], multiplicity: &curvebook_doc::MultiplicitySpec) -> Result<(), StatsError> {
    match curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(multiplicity)? {
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::AllPairs => Ok(()),
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(ctrl) => {
            if indices.contains(&ctrl) {
                Ok(())
            } else {
                Err(StatsError::InvalidParameter { name: "control_column", value: ctrl as f64 })
            }
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            for &(a, b) in pairs {
                if !indices.contains(&a) {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: a as f64 });
                }
                if !indices.contains(&b) {
                    return Err(StatsError::InvalidParameter { name: "selected_pairs", value: b as f64 });
                }
            }
            Ok(())
        }
    }
}

fn append_survival_input_notes(
    out: &mut ResultSheet,
    negative_time_rows: usize,
    negative_time_by_cohort: &[(String, usize)],
    unknown_status_rows: usize,
    accounting: &ObservationAccounting,
    has_zero_time_event: bool,
) {
    if negative_time_rows > 0 {
        let per_group = if negative_time_by_cohort.is_empty() {
            String::new()
        } else {
            let parts: Vec<String> = negative_time_by_cohort
                .iter()
                .map(|(name, count)| format!("{}: {count}", if name.trim().is_empty() { "(untitled)" } else { name.as_str() }))
                .collect();
            format!(" Per group: {}.", parts.join(", "))
        };
        let msg = format!(
            "{negative_time_rows} row(s) with impossible negative survival time (t < 0) were omitted before fitting because impossible values are invalid input; only rows with t >= 0 were analyzed.{per_group}"
        );
        out.checklist.push(checklist_item(
            "Invalid negative survival times",
            ChecklistStatus::Warn,
            Some(format!("{negative_time_rows} row(s) omitted (t < 0)")),
            msg.clone(),
        ));
        if let Some(tab) = out.tabs.first_mut() {
            tab.footnotes.push(msg);
        }
    }
    if unknown_status_rows > 0 {
        let msg = format!("{unknown_status_rows} row(s) with unrecognized survival status codes were omitted under the Exclude policy.");
        out.checklist.push(checklist_item(
            "Unknown survival status codes",
            ChecklistStatus::Warn,
            Some(format!("{unknown_status_rows} row(s) omitted (unknown status)")),
            msg.clone(),
        ));
        if let Some(tab) = out.tabs.first_mut() {
            tab.footnotes.push(msg);
        }
    }
    let omitted = accounting.rows_omitted();
    if omitted > 0 || negative_time_rows > 0 || unknown_status_rows > 0 {
        let total = accounting.analyzed.saturating_add(omitted);
        let summary = format!(
            "total = {total}, analyzed = {}, omitted = {omitted} (blank/missing = {}, excluded = {}, unknown status = {unknown_status_rows}, negative time = {negative_time_rows}, non-numeric = {})",
            accounting.analyzed, accounting.omitted_missing, accounting.omitted_excluded, accounting.omitted_non_numeric,
        );
        out.checklist.push(checklist_item(
            "Survival input accounting",
            if negative_time_rows > 0 || unknown_status_rows > 0 { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            Some(summary.clone()),
            format!("Total input accounting: {summary}."),
        ));
    }
    if has_zero_time_event {
        out.checklist.push(checklist_item(
            "Baseline time t = 0 observed",
            ChecklistStatus::Info,
            Some(String::from("t = 0 event(s) retained")),
            "Valid baseline time t = 0 (with -0.0 normalized to 0.0) was retained in the risk set.",
        ));
    }
}

/// Disclose Kaplan–Meier cohorts left out because none of their cells are included.
fn append_omitted_cohorts_checklist_and_footnote(out: &mut ResultSheet, omitted: &[String]) {
    if omitted.is_empty() {
        return;
    }
    let names = omitted.iter().map(|l| if l.is_empty() { "(untitled)" } else { l.as_str() }).collect::<Vec<_>>().join(", ");
    let msg = format!("{} selected group(s) left out of the analysis because every value is blank or excluded: {names}.", omitted.len());
    out.checklist.push(checklist_item(
        "Groups without data",
        ChecklistStatus::Info,
        Some(format!("{} group(s) left out", omitted.len())),
        msg.clone(),
    ));
    if let Some(tab) = out.tabs.first_mut() {
        tab.footnotes.push(msg);
    }
}

pub(super) fn resolve_survival_selected_pairs_procedure(requested: MultiplicityProcedure, m: usize) -> (MultiplicityProcedure, Option<String>) {
    match requested {
        MultiplicityProcedure::None => (
            MultiplicityProcedure::None,
            Some(format!("Selected-pairs mode evaluated {m} planned pairwise log-rank comparison(s) without multiplicity adjustment.")),
        ),
        MultiplicityProcedure::FisherLsd => (
            MultiplicityProcedure::None,
            Some(format!(
                "Fisher's LSD reports unadjusted pairwise log-rank P values across {m} selected cohort pair(s) without familywise error control."
            )),
        ),
        MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::Sidak
        | MultiplicityProcedure::HolmBonferroni
        | MultiplicityProcedure::Hochberg
        | MultiplicityProcedure::Hommel
        | MultiplicityProcedure::HolmSidak
        | MultiplicityProcedure::BenjaminiHochbergFdr
        | MultiplicityProcedure::BenjaminiYekutieliFdr
        | MultiplicityProcedure::TwoStageBkyFdr => {
            (requested, Some(format!("Selected-pairs mode evaluated {m} planned pairwise log-rank comparison(s).")))
        }
        MultiplicityProcedure::TamhaneT2 => (
            MultiplicityProcedure::Sidak,
            Some(format!(
                "Tamhane's T2 is defined for parametric ANOVA contrasts rather than censored survival curves; {m} selected log-rank comparisons were adjusted via Sidak."
            )),
        ),
        _ => (
            MultiplicityProcedure::Bonferroni,
            Some(format!(
                "Requested ANOVA post-hoc procedure is defined for parametric or rank contrasts rather than censored survival curves; {m} selected log-rank comparisons were adjusted via Bonferroni."
            )),
        ),
    }
}

pub(super) fn resolve_survival_control_vs_all_procedure(
    requested: MultiplicityProcedure,
    ctrl_lbl: &str,
    m: usize,
) -> (MultiplicityProcedure, Option<String>) {
    match requested {
        MultiplicityProcedure::None => (
            MultiplicityProcedure::None,
            Some(format!(
                "Control-comparison mode compared each non-control cohort against '{ctrl_lbl}' ({m} log-rank comparisons) without multiplicity adjustment."
            )),
        ),
        MultiplicityProcedure::Dunnett { .. } => (
            MultiplicityProcedure::Bonferroni,
            Some(format!(
                "Dunnett control-comparison mode compared each non-control cohort against '{ctrl_lbl}' ({m} log-rank comparisons) with Bonferroni FWER adjustment; exact Dunnett multivariate-t quantiles apply only to Gaussian ANOVA contrasts."
            )),
        ),
        MultiplicityProcedure::FisherLsd => (
            MultiplicityProcedure::None,
            Some(format!(
                "Fisher's LSD reports unadjusted pairwise log-rank P values against control cohort '{ctrl_lbl}' ({m} comparisons) without familywise error control."
            )),
        ),
        MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::Sidak
        | MultiplicityProcedure::HolmBonferroni
        | MultiplicityProcedure::Hochberg
        | MultiplicityProcedure::Hommel
        | MultiplicityProcedure::HolmSidak
        | MultiplicityProcedure::BenjaminiHochbergFdr
        | MultiplicityProcedure::BenjaminiYekutieliFdr
        | MultiplicityProcedure::TwoStageBkyFdr => {
            (requested, Some(format!("Control-comparison mode compared each non-control cohort against '{ctrl_lbl}' ({m} log-rank comparisons).")))
        }
        MultiplicityProcedure::TamhaneT2 => (
            MultiplicityProcedure::Sidak,
            Some(format!(
                "Tamhane's T2 is defined for parametric ANOVA contrasts rather than censored survival curves; {m} log-rank comparisons against '{ctrl_lbl}' were adjusted via Sidak."
            )),
        ),
        _ => (
            MultiplicityProcedure::Bonferroni,
            Some(format!(
                "Requested ANOVA post-hoc procedure is defined for parametric or rank contrasts rather than censored survival curves; {m} log-rank comparisons against '{ctrl_lbl}' were adjusted via Bonferroni."
            )),
        ),
    }
}
