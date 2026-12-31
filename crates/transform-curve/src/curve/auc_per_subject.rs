//! Per-subject longitudinal trapezoidal Area Under the Curve (AUC) for `y_replicates` XY tables (`#1.7`).
//!
//! Each replicate subcolumn `s` in an `XY` table with `SubcolumnMode::RawReplicates(k)` (`k >= 2`)
//! is treated as an independent longitudinal subject trajectory `(X_r, Y_{r,s})`. Per-subject AUCs
//! are summarized per dataset by exact sample mean, SD, SEM, and Student-*t* confidence interval,
//! and exported as an analyzable `Column`-archetype sheet (`ResultSheet::analyzable_data`) directly
//! feedable into downstream Welch *t* or one-way ANOVA comparisons.
//!
//! References:
//! - Yeh, K. C., & Kwan, K. C. (1978). A comparison of numerical integrating algorithms by
//!   trapezoidal, Lagrange, and spline approximation. *Journal of Pharmacokinetics and
//!   Biopharmaceutics*, 6(1), 79-98. `doi:10.1007/bf01066064`.
//! - Matthews, J. N. S., Altman, D. G., Campbell, M. J., & Royston, P. (1990). Analysis of serial
//!   measurements in medical research. *BMJ*, 300(6719), 230-235. `doi:10.1136/bmj.300.6719.230`.

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::{
    AnalysisSpec, AreaUnderCurveSpec, AucBaseline, Cell, ChecklistItem, ChecklistStatus, CiBound, ColumnDesignHint, ColumnTable, DataSheet,
    MAX_TITLE_BYTES, ResultCell, ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_math::{ConfidenceLevel, dist, normalize_zero, sum};

use super::auc::{
    AucWindowOptions, WindowedAucResult, auc_num_cell, boundary_tol, collapse_tied_auc_points, compute_windowed_auc_on_knots,
    count_non_numeric_x_rows, format_compact_f64, validate_window_options,
};
use super::auc_ties::{TiedXSummary, build_tied_x_checklist_item, format_tied_x_footnote, push_tied_x_scalar};
use super::{compute_xy_observation_accounting, prepare_sorted_points};
use curvebook_transform_core::{TransformError, bounded_suffixed_str};

struct SubjectAucEntry {
    subject_idx: usize,
    subject_label: String,
    raw_subject_title: Option<String>,
    outcome: Result<EvaluatedSubjectAuc, String>,
}

struct EvaluatedSubjectAuc {
    result: WindowedAucResult,
    bridged_missing: usize,
}

struct DatasetPerSubjectSummary {
    start_x: f64,
    end_x: f64,
    span: f64,
    n_subjects: usize,
    omitted_subjects: usize,
    total_bridged_missing: usize,
    total_tied_x: TiedXSummary,
    mean_net_auc: f64,
    sd_net_auc: Option<f64>,
    sem_net_auc: Option<f64>,
    ci_net_auc: Option<(f64, f64)>,
    mean_pos_auc: f64,
    mean_neg_auc: f64,
    mean_total_auc: f64,
}

struct DatasetPerSubjectOutcome {
    ds_idx: usize,
    title: String,
    subjects: Vec<SubjectAucEntry>,
    summary: Result<DatasetPerSubjectSummary, String>,
}

/// Execute [`curvebook_doc::AucReplicateMode::PerSubject`] AUC analysis on an `XY` table with
/// raw replicate subcolumns (`k >= 2`), citing Matthews et al. (1990).
pub(super) fn execute_per_subject_auc(xy: &XyTable, analysis: &AnalysisSpec, spec: &AreaUnderCurveSpec) -> Result<ResultSheet, TransformError> {
    let SubcolumnMode::RawReplicates(n_replicates) = xy.y_subcolumn_mode else {
        return Err(TransformError::InvalidSpec {
            message: String::from(
                "Per-subject AUC requires raw replicate Y subcolumns (at least 2); pre-summarized XY tables do not contain individual subject trajectories",
            ),
        });
    };
    if n_replicates < 2 {
        return Err(TransformError::InvalidSpec {
            message: format!(
                "Per-subject AUC requires at least 2 raw replicate Y subcolumns (found {n_replicates}); use Row means only for single-replicate XY curves"
            ),
        });
    }

    let base_opts = AucWindowOptions {
        baseline: spec.baseline,
        x_min: spec.x_min,
        x_max: spec.x_max,
        compute_bailer_se: false,
        min_peak_height: spec.min_peak_height,
        min_area_fraction: spec.min_area_fraction,
    };
    validate_window_options(&base_opts)?;

    let active_cols = curvebook_transform_core::resolve_selected_columns(xy.data_sets.len(), &analysis.selected_data_sets, &[])?;
    if active_cols.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("XY table has no datasets for Area Under the Curve") });
    }

    let non_numeric_x_rows = count_non_numeric_x_rows(xy);
    let conf = analysis.confidence_level;
    let mut outcomes = Vec::with_capacity(active_cols.len());
    let mut succeeded = 0_usize;

    for &ds_idx in &active_cols {
        let Some(ds) = xy.data_sets.get(ds_idx) else {
            continue;
        };
        let title = ds.title.clone();
        let outcome = evaluate_dataset_per_subject(xy, ds_idx, n_replicates, spec, conf, non_numeric_x_rows)?;
        if outcome.summary.is_ok() {
            succeeded += 1;
        }
        outcomes.push(DatasetPerSubjectOutcome { ds_idx, title, subjects: outcome.subjects, summary: outcome.summary });
    }

    if succeeded == 0 {
        let first_reason = outcomes
            .iter()
            .find_map(|o| o.summary.as_ref().err().cloned())
            .unwrap_or_else(|| String::from("no selected series produced a valid per-subject AUC"));
        let hint = if non_numeric_x_rows > 0 {
            " Area Under the Curve requires numeric X coordinates (for example seconds or minutes rather than text timestamps)."
        } else {
            ""
        };
        return Err(TransformError::InvalidInput {
            message: format!("Per-subject Area Under the Curve failed for all {} selected series: {first_reason}.{hint}", outcomes.len()),
        });
    }

    let mut sheet = ResultSheet::new(analysis.clone())?;
    sheet.status = ResultStatus::UpToDate;
    sheet.tabs.push(build_per_subject_summary_tab(&outcomes, spec, conf));
    sheet.tabs.push(build_per_subject_detail_tab(&outcomes, spec));
    push_per_subject_scalars(&mut sheet.scalars, &outcomes);
    sheet.analyzable_data = Some(build_per_subject_column_sheet(analysis, &outcomes, n_replicates)?);
    sheet.checklist = build_per_subject_checklist(&outcomes, spec, conf, non_numeric_x_rows);
    let succeeded_cols: Vec<usize> = outcomes.iter().filter(|o| o.summary.is_ok()).map(|o| o.ds_idx).collect();
    let x_window = (spec.x_min.is_some() || spec.x_max.is_some()).then_some((spec.x_min, spec.x_max));
    sheet.observation_accounting = Some(compute_xy_observation_accounting(xy, &active_cols, None, Some(&succeeded_cols), x_window, false));
    Ok(sheet)
}

struct DatasetEvalParts {
    subjects: Vec<SubjectAucEntry>,
    summary: Result<DatasetPerSubjectSummary, String>,
}

fn raw_subject_title_for(ds: &curvebook_doc::DataSetColumn, sub_idx: usize) -> Option<String> {
    ds.subcolumn_titles.get(sub_idx).map(String::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned)
}

fn subject_label_for(ds: &curvebook_doc::DataSetColumn, sub_idx: usize) -> String {
    raw_subject_title_for(ds, sub_idx).unwrap_or_else(|| format!("Subject {}", sub_idx + 1))
}

fn collect_dataset_active_x_grid(xy: &XyTable, ds: &curvebook_doc::DataSetColumn, n_replicates: usize) -> Result<Vec<f64>, TransformError> {
    let mut xs = Vec::new();
    for row in 0..xy.row_count() {
        let Some(x_raw) = xy.x_summary_at(row)?.filter(|v| v.is_finite()) else {
            continue;
        };
        let Some(subcells) = ds.cells.get(row) else {
            continue;
        };
        let has_any = subcells.iter().take(n_replicates).any(|c| c.active_number().is_some());
        if has_any {
            xs.push(normalize_zero(x_raw));
        }
    }
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    Ok(xs)
}

fn evaluate_dataset_per_subject(
    xy: &XyTable,
    ds_idx: usize,
    n_replicates: usize,
    spec: &AreaUnderCurveSpec,
    conf: ConfidenceLevel,
    non_numeric_x_rows: usize,
) -> Result<DatasetEvalParts, TransformError> {
    let Some(ds) = xy.data_sets.get(ds_idx) else {
        return Err(TransformError::InvalidInput { message: format!("dataset index {ds_idx} out of bounds") });
    };
    let dataset_xs = collect_dataset_active_x_grid(xy, ds, n_replicates)?;
    let (Some(&data_min), Some(&data_max)) = (dataset_xs.first(), dataset_xs.last()) else {
        let reason = if non_numeric_x_rows > 0 {
            String::from("Fewer than 2 distinct finite numeric X points (non-numeric X cells were ignored)")
        } else {
            String::from("Fewer than 2 distinct finite X points")
        };
        return Ok(DatasetEvalParts { subjects: Vec::new(), summary: Err(reason) });
    };
    if dataset_xs.len() < 2 {
        let reason = if non_numeric_x_rows > 0 {
            String::from("Fewer than 2 distinct finite numeric X points (non-numeric X cells were ignored)")
        } else {
            String::from("Fewer than 2 distinct finite X points")
        };
        return Ok(DatasetEvalParts { subjects: Vec::new(), summary: Err(reason) });
    }

    let eff_x_min = normalize_zero(spec.x_min.unwrap_or(data_min));
    let eff_x_max = normalize_zero(spec.x_max.unwrap_or(data_max));
    let span = normalize_zero(eff_x_max - eff_x_min);
    let tol_span = (data_max - data_min).abs().max(span.abs());
    let tol_lo = boundary_tol(eff_x_min, tol_span);
    let tol_hi = boundary_tol(eff_x_max, tol_span);

    if !(eff_x_max > eff_x_min && span.is_finite()) {
        return Ok(DatasetEvalParts {
            subjects: Vec::new(),
            summary: Err(format!(
                "empty integration window: effective range [{}, {}] has non-positive width",
                format_compact_f64(eff_x_min),
                format_compact_f64(eff_x_max)
            )),
        });
    }
    if data_min > eff_x_min + tol_lo {
        return Ok(DatasetEvalParts {
            subjects: Vec::new(),
            summary: Err(format!(
                "lower X coverage failed: data starts at {}, requires <= {}",
                format_compact_f64(data_min),
                format_compact_f64(eff_x_min)
            )),
        });
    }
    if data_max < eff_x_max - tol_hi {
        return Ok(DatasetEvalParts {
            subjects: Vec::new(),
            summary: Err(format!(
                "upper X coverage failed: data ends at {}, requires >= {}",
                format_compact_f64(data_max),
                format_compact_f64(eff_x_max)
            )),
        });
    }

    let interior_grid_xs: Vec<f64> = dataset_xs.iter().copied().filter(|&x| x > eff_x_min + tol_lo && x < eff_x_max - tol_hi).collect();

    let subj_opts = AucWindowOptions {
        baseline: spec.baseline,
        x_min: Some(eff_x_min),
        x_max: Some(eff_x_max),
        compute_bailer_se: false,
        min_peak_height: spec.min_peak_height,
        min_area_fraction: spec.min_area_fraction,
    };

    let mut subjects = Vec::with_capacity(n_replicates);
    let mut net_aucs = Vec::new();
    let mut pos_aucs = Vec::new();
    let mut neg_aucs = Vec::new();
    let mut total_aucs = Vec::new();
    let mut total_bridged = 0_usize;
    let mut total_tied_excess = 0_usize;
    let mut total_tied_xs: Vec<f64> = Vec::new();

    for s in 0..n_replicates {
        let raw_subject_title = raw_subject_title_for(ds, s);
        let subject_label = subject_label_for(ds, s);
        let mut raw_pts = Vec::new();
        for row in 0..xy.row_count() {
            let Some(x_raw) = xy.x_summary_at(row)?.filter(|v| v.is_finite()) else {
                continue;
            };
            let Some(y_val) = ds.cells.get(row).and_then(|r| r.get(s)).and_then(Cell::active_number) else {
                continue;
            };
            raw_pts.push((normalize_zero(x_raw), y_val, None));
        }

        let outcome = if raw_pts.is_empty() {
            Err(String::from("No active observations"))
        } else {
            let sorted = prepare_sorted_points(&raw_pts)?;
            let tied_x = TiedXSummary::from_sorted_xs(sorted.iter().map(|p| p.x));
            let knots = collapse_tied_auc_points(&sorted)?;
            if knots.len() < 2 {
                Err(String::from("Fewer than 2 distinct finite X points"))
            } else {
                let knot_xs: Vec<f64> = knots.iter().map(|p| p.x).collect();
                match compute_windowed_auc_on_knots(knots, &subj_opts) {
                    Ok(internal) => {
                        let bridged_missing = interior_grid_xs
                            .iter()
                            .filter(|&&gx| {
                                let tol = boundary_tol(gx, tol_span);
                                !knot_xs.iter().any(|&kx| (kx - gx).abs() <= tol)
                            })
                            .count();
                        net_aucs.push(internal.result.auc.net_area);
                        pos_aucs.push(internal.result.auc.positive_area);
                        neg_aucs.push(internal.result.auc.negative_area);
                        total_aucs.push(internal.result.auc.total_area);
                        total_bridged = total_bridged.saturating_add(bridged_missing);
                        total_tied_excess = total_tied_excess.saturating_add(tied_x.excess_observations);
                        total_tied_xs.extend_from_slice(&tied_x.repeated_xs);
                        Ok(EvaluatedSubjectAuc { result: internal.result, bridged_missing })
                    }
                    Err(reason) => Err(reason),
                }
            }
        };
        subjects.push(SubjectAucEntry { subject_idx: s, subject_label, raw_subject_title, outcome });
    }

    let n_subjects = net_aucs.len();
    let omitted_subjects = n_replicates.saturating_sub(n_subjects);
    if n_subjects == 0 {
        return Ok(DatasetEvalParts {
            subjects,
            summary: Err(format!(
                "No subjects covered the comparable integration window [{}, {}]",
                format_compact_f64(eff_x_min),
                format_compact_f64(eff_x_max)
            )),
        });
    }

    let mean_net_auc = normalize_zero(sum::mean(&net_aucs)?);
    let mean_pos_auc = normalize_zero(sum::mean(&pos_aucs)?);
    let mean_neg_auc = normalize_zero(sum::mean(&neg_aucs)?);
    let mean_total_auc = normalize_zero(sum::mean(&total_aucs)?);

    let (sd_net_auc, sem_net_auc, ci_net_auc) = if n_subjects >= 2 {
        let moments = sum::SummaryMoments::from_slice(&net_aucs)?;
        let sd = normalize_zero(moments.sample_sd()?);
        let sem = normalize_zero(moments.sem()?);
        #[allow(clippy::cast_precision_loss)]
        let df = (n_subjects - 1) as f64;
        let t_crit = dist::student_t_two_sided_isf(conf.alpha(), df).map_err(|e| TransformError::InvalidInput { message: e.to_string() })?;
        let half = t_crit * sem;
        let ci = if sem == 0.0 || sum::varies_only_by_rounding(&net_aucs) {
            None
        } else {
            let (lo, hi) = (normalize_zero(mean_net_auc - half), normalize_zero(mean_net_auc + half));
            (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
        };
        (Some(sd), Some(sem), ci)
    } else {
        (None, None, None)
    };

    total_tied_xs.sort_by(f64::total_cmp);
    total_tied_xs.dedup();
    Ok(DatasetEvalParts {
        subjects,
        summary: Ok(DatasetPerSubjectSummary {
            start_x: eff_x_min,
            end_x: eff_x_max,
            span,
            n_subjects,
            omitted_subjects,
            total_bridged_missing: total_bridged,
            total_tied_x: TiedXSummary { excess_observations: total_tied_excess, repeated_xs: total_tied_xs },
            mean_net_auc,
            sd_net_auc,
            sem_net_auc,
            ci_net_auc,
            mean_pos_auc,
            mean_neg_auc,
            mean_total_auc,
        }),
    })
}

fn ci_cell_opt(ci: Option<(f64, f64)>) -> ResultCell {
    match ci {
        Some((lo, hi)) if lo.is_finite() && hi.is_finite() => {
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(lo), upper: CiBound::Finite(hi) }
        }
        _ => ResultCell::Empty,
    }
}

fn build_per_subject_summary_tab(outcomes: &[DatasetPerSubjectOutcome], spec: &AreaUnderCurveSpec, conf: ConfidenceLevel) -> ResultTab {
    let pct = conf.percent();
    let column_headers = vec![
        String::from("Mean AUC"),
        format!("{pct}% CI"),
        String::from("N"),
        String::from("SD"),
        String::from("SEM"),
        String::from("Omitted"),
        String::from("Bridged"),
        String::from("Start X"),
        String::from("End X"),
        String::from("Span"),
        String::from("Pos. Area"),
        String::from("Neg. Area"),
        String::from("Total Area"),
        String::from("Status"),
    ];
    let mut row_labels = Vec::with_capacity(outcomes.len());
    let mut rows = Vec::with_capacity(outcomes.len());

    for entry in outcomes {
        row_labels.push(entry.title.clone());
        match &entry.summary {
            Ok(s) => {
                #[allow(clippy::cast_precision_loss)]
                let n_sub = s.n_subjects as f64;
                #[allow(clippy::cast_precision_loss)]
                let n_omit = s.omitted_subjects as f64;
                #[allow(clippy::cast_precision_loss)]
                let n_bridged = s.total_bridged_missing as f64;
                rows.push(vec![
                    auc_num_cell(s.mean_net_auc),
                    ci_cell_opt(s.ci_net_auc),
                    auc_num_cell(n_sub),
                    s.sd_net_auc.map_or(ResultCell::Empty, auc_num_cell),
                    s.sem_net_auc.map_or(ResultCell::Empty, auc_num_cell),
                    auc_num_cell(n_omit),
                    auc_num_cell(n_bridged),
                    auc_num_cell(s.start_x),
                    auc_num_cell(s.end_x),
                    auc_num_cell(s.span),
                    auc_num_cell(s.mean_pos_auc),
                    auc_num_cell(s.mean_neg_auc),
                    auc_num_cell(s.mean_total_auc),
                    ResultCell::Text(String::from("OK")),
                ]);
            }
            Err(reason) => {
                let mut empty = vec![ResultCell::Empty; column_headers.len() - 1];
                empty.push(ResultCell::Text(format!("Unavailable: {reason}")));
                rows.push(empty);
            }
        }
    }

    let baseline_note = match spec.baseline {
        AucBaseline::Fixed { value } => format!("Fixed baseline Y = {}.", format_compact_f64(value)),
        AucBaseline::FirstPoint => {
            String::from("Per-subject first-point baseline Y_s(Start X) evaluated on each subject's clipped curve at Start X.")
        }
    };

    let mut footnotes = vec![
        format!(
            "Per-subject linear trapezoidal AUC (Yeh & Kwan 1978; Matthews et al. 1990). {baseline_note} Mean AUC, between-subject SD, SEM, and exact Student-t {pct}% CI (df = N Subjects - 1) summarize individual subject AUCs."
        ),
        String::from(
            "Interior missing timepoints within a subject are linearly interpolated between adjacent active observations; subjects missing the integration endpoints [Start X, End X] are excluded from the comparable summary (see Per-subject AUC tab). The analyzable Column output holds one Net AUC per subject for downstream Welch t-test or ANOVA.",
        ),
    ];
    let zero_var_ci_sets =
        outcomes.iter().filter(|o| matches!(&o.summary, Ok(s) if s.n_subjects >= 2 && s.sem_net_auc.is_some() && s.ci_net_auc.is_none())).count();
    if zero_var_ci_sets > 0 {
        footnotes.push(format!(
            "Confidence interval left blank for {zero_var_ci_sets} data set(s) with zero between-subject AUC variance (degenerate Student-t interval)."
        ));
    }
    let (tied_excess, tied_series) = outcomes.iter().filter_map(|o| o.summary.as_ref().ok()).fold((0_usize, 0_usize), |(tot, cnt), s| {
        if s.total_tied_x.is_empty() { (tot, cnt) } else { (tot.saturating_add(s.total_tied_x.excess_observations), cnt.saturating_add(1)) }
    });
    if tied_excess > 0 {
        footnotes.push(format_tied_x_footnote(tied_excess, tied_series, spec));
    }

    ResultTab {
        id: String::from("auc-summary"),
        title: String::from("Area under the curve (per subject)"),
        kind: ResultTabKind::MainSummary,
        column_headers,
        row_labels,
        rows,
        footnotes,
    }
}

fn build_per_subject_detail_tab(outcomes: &[DatasetPerSubjectOutcome], spec: &AreaUnderCurveSpec) -> ResultTab {
    let column_headers = vec![
        String::from("Series"),
        String::from("Subject"),
        String::from("N Points"),
        String::from("Bridged Missing"),
        String::from("Baseline"),
        String::from("Positive Area"),
        String::from("Negative Area"),
        String::from("Net Area"),
        String::from("Total Area"),
        String::from("Status"),
    ];
    let mut row_labels = Vec::new();
    let mut rows = Vec::new();

    for entry in outcomes {
        for subj in &entry.subjects {
            row_labels.push(format!("{} / {}", entry.title, subj.subject_label));
            match &subj.outcome {
                Ok(eval) => {
                    let r = &eval.result;
                    #[allow(clippy::cast_precision_loss)]
                    let n_pts = r.n_points as f64;
                    #[allow(clippy::cast_precision_loss)]
                    let n_bridged = eval.bridged_missing as f64;
                    rows.push(vec![
                        ResultCell::Text(entry.title.clone()),
                        ResultCell::Text(subj.subject_label.clone()),
                        auc_num_cell(n_pts),
                        auc_num_cell(n_bridged),
                        auc_num_cell(r.resolved_baseline),
                        auc_num_cell(r.auc.positive_area),
                        auc_num_cell(r.auc.negative_area),
                        auc_num_cell(r.auc.net_area),
                        auc_num_cell(r.auc.total_area),
                        ResultCell::Text(String::from("Included")),
                    ]);
                }
                Err(reason) => {
                    rows.push(vec![
                        ResultCell::Text(entry.title.clone()),
                        ResultCell::Text(subj.subject_label.clone()),
                        ResultCell::Empty,
                        ResultCell::Empty,
                        ResultCell::Empty,
                        ResultCell::Empty,
                        ResultCell::Empty,
                        ResultCell::Empty,
                        ResultCell::Empty,
                        ResultCell::Text(format!("Omitted: {reason}")),
                    ]);
                }
            }
        }
    }

    let baseline_note = match spec.baseline {
        AucBaseline::Fixed { value } => format!("Fixed baseline Y = {}.", format_compact_f64(value)),
        AucBaseline::FirstPoint => String::from("Per-subject first-point baseline Y_s(Start X)."),
    };

    ResultTab {
        id: String::from("auc-per-subject"),
        title: String::from("Per-subject AUC"),
        kind: ResultTabKind::DescriptiveSummary,
        column_headers,
        row_labels,
        rows,
        footnotes: vec![format!("Individual subject trapezoidal integrals (Yeh & Kwan 1978; Matthews et al. 1990). {baseline_note}")],
    }
}

fn push_per_subject_scalars(scalars: &mut Vec<ResultScalarEntry>, outcomes: &[DatasetPerSubjectOutcome]) {
    for entry in outcomes {
        let Ok(s) = &entry.summary else {
            continue;
        };
        #[allow(clippy::cast_precision_loss)]
        let n_sub = s.n_subjects as f64;
        #[allow(clippy::cast_precision_loss)]
        let n_omit = s.omitted_subjects as f64;
        #[allow(clippy::cast_precision_loss)]
        let n_bridged = s.total_bridged_missing as f64;
        for (key, value) in [
            ("NetArea", s.mean_net_auc),
            ("MeanAuc", s.mean_net_auc),
            ("PositiveArea", s.mean_pos_auc),
            ("NegativeArea", s.mean_neg_auc),
            ("TotalArea", s.mean_total_auc),
            ("NSubjects", n_sub),
            ("OmittedSubjects", n_omit),
            ("BridgedMissingTimepoints", n_bridged),
        ] {
            if value.is_finite() {
                scalars.push(ResultScalarEntry { key: String::from(key), data_set_index: Some(entry.ds_idx), value, units: None });
            }
        }
        if let Some(sd) = s.sd_net_auc
            && sd.is_finite()
        {
            scalars.push(ResultScalarEntry { key: String::from("AucSd"), data_set_index: Some(entry.ds_idx), value: sd, units: None });
        }
        if let Some(sem) = s.sem_net_auc
            && sem.is_finite()
        {
            scalars.push(ResultScalarEntry { key: String::from("AucSem"), data_set_index: Some(entry.ds_idx), value: sem, units: None });
            scalars.push(ResultScalarEntry { key: String::from("NetAreaSe"), data_set_index: Some(entry.ds_idx), value: sem, units: None });
        }
        if let Some((lo, hi)) = s.ci_net_auc {
            if lo.is_finite() {
                scalars.push(ResultScalarEntry { key: String::from("AucCiLower"), data_set_index: Some(entry.ds_idx), value: lo, units: None });
            }
            if hi.is_finite() {
                scalars.push(ResultScalarEntry { key: String::from("AucCiUpper"), data_set_index: Some(entry.ds_idx), value: hi, units: None });
            }
        }
        push_tied_x_scalar(scalars, entry.ds_idx, &s.total_tied_x);
    }
}

fn consensus_subject_row_title(outcomes: &[DatasetPerSubjectOutcome], row_idx: usize) -> String {
    let mut agreed: Option<&str> = None;
    for outcome in outcomes {
        let Some(entry) = outcome.subjects.get(row_idx) else {
            continue;
        };
        let has_subject = matches!(&entry.outcome, Ok(eval) if eval.result.auc.net_area.is_finite());
        if !has_subject {
            continue;
        }
        let Some(title) = entry.raw_subject_title.as_deref().map(str::trim).filter(|s| !s.is_empty()) else {
            return format!("Subject {}", row_idx + 1);
        };
        match agreed {
            None => agreed = Some(title),
            Some(prev) if prev != title => return format!("Subject {}", row_idx + 1),
            Some(_) => {}
        }
    }
    agreed.map_or_else(|| format!("Subject {}", row_idx + 1), str::to_owned)
}

fn build_per_subject_column_sheet(
    analysis: &AnalysisSpec,
    outcomes: &[DatasetPerSubjectOutcome],
    n_replicates: usize,
) -> Result<DataSheet, TransformError> {
    let mut col_table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, outcomes.len(), n_replicates)?;
    col_table.row_titles = (0..n_replicates).map(|s| consensus_subject_row_title(outcomes, s)).collect();

    for (col_idx, entry) in outcomes.iter().enumerate() {
        if let Some(ds_col) = col_table.data_sets.get_mut(col_idx) {
            ds_col.title = entry.title.clone();
            let cells = ds_col.cells.as_mut();
            for subj in &entry.subjects {
                if let Some(row_cells) = cells.get_mut(subj.subject_idx)
                    && let Some(cell) = row_cells.first_mut()
                {
                    *cell = match &subj.outcome {
                        Ok(eval) if eval.result.auc.net_area.is_finite() => Cell::number(eval.result.auc.net_area),
                        _ => Cell::empty(),
                    };
                }
            }
        }
    }

    let data_id = bounded_suffixed_str(analysis.id.as_str(), "-data", MAX_SHEET_ID_BYTES);
    let data_title = bounded_suffixed_str(analysis.effective_title(), " (per-subject AUC)", MAX_TITLE_BYTES);
    let sheet = DataSheet::new(data_id, data_title, TableArchetype::Column(col_table))?;
    Ok(sheet)
}

fn build_per_subject_checklist(
    outcomes: &[DatasetPerSubjectOutcome],
    spec: &AreaUnderCurveSpec,
    conf: ConfidenceLevel,
    non_numeric_x_rows: usize,
) -> Vec<ChecklistItem> {
    let mut items = Vec::new();

    items.push(ChecklistItem {
        assumption: String::from("Per-subject summary measure (Matthews et al., 1990)"),
        status: ChecklistStatus::Info,
        diagnostic_metric: Some(String::from("Per-subject longitudinal AUC")),
        explanation: format!(
            "Each replicate subcolumn was integrated independently as one longitudinal subject curve (Yeh & Kwan 1978; Matthews et al. 1990). Mean AUC, SD, SEM, and exact Student-t {}% CIs treat subjects as the independent experimental units; the analyzable Column output can be compared directly with Welch t-test or ANOVA.",
            conf.percent()
        ),
        remediation: None,
    });

    let small_n: Vec<String> = outcomes
        .iter()
        .filter_map(|o| {
            let s = o.summary.as_ref().ok()?;
            (s.n_subjects <= 5).then(|| format!("{} (n = {})", o.title, s.n_subjects))
        })
        .collect();
    if !small_n.is_empty() {
        items.push(ChecklistItem {
            assumption: String::from("Small subject count (n <= 5)"),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(small_n.join("; ")),
            explanation: format!(
                "At least one dataset has n <= 5 included subjects ({}). Between-subject variance and Student-t confidence intervals are imprecisely estimated at small n, and strong skew or extreme trajectories can make approximate intervals unreliable.",
                small_n.join("; ")
            ),
            remediation: None,
        });
    }

    let mut omitted_parts = Vec::new();
    let mut total_omitted = 0_usize;
    for entry in outcomes {
        let omitted: Vec<String> =
            entry.subjects.iter().filter_map(|subj| Some(format!("{} ({})", subj.subject_label, subj.outcome.as_ref().err()?))).collect();
        if !omitted.is_empty() {
            total_omitted = total_omitted.saturating_add(omitted.len());
            omitted_parts.push(format!("{}: {}", entry.title, omitted.join(", ")));
        }
    }
    if total_omitted > 0 {
        items.push(ChecklistItem {
            assumption: String::from("Excluded subjects missing integration endpoints"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!("{total_omitted} subject(s) omitted")),
            explanation: format!(
                "Excluded {total_omitted} subject(s) from the comparable dataset summary because their trajectories did not span [Start X, End X] (or had fewer than 2 active observations): {}. If dropout depends on unobserved outcomes, complete-window summaries may be biased (Matthews et al. 1990).",
                omitted_parts.join("; ")
            ),
            remediation: None,
        });
    }

    let bridged_parts: Vec<String> = outcomes
        .iter()
        .filter_map(|o| {
            let s = o.summary.as_ref().ok()?;
            (s.total_bridged_missing > 0).then(|| {
                let noun = if s.total_bridged_missing == 1 { "timepoint" } else { "timepoints" };
                format!("{}: {} bridged interior {noun}", o.title, s.total_bridged_missing)
            })
        })
        .collect();
    if !bridged_parts.is_empty() {
        items.push(ChecklistItem {
            assumption: String::from("Interior missing timepoints linearly interpolated"),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(bridged_parts.join("; ")),
            explanation: format!(
                "Linearly bridged interior missing or excluded timepoints between adjacent active observations within subjects under the trapezoidal rule (Yeh & Kwan 1978): {}.",
                bridged_parts.join("; ")
            ),
            remediation: None,
        });
    }
    let tied: Vec<(&str, &TiedXSummary)> = outcomes
        .iter()
        .filter_map(|o| {
            let s = o.summary.as_ref().ok()?;
            (!s.total_tied_x.is_empty()).then_some((o.title.as_str(), &s.total_tied_x))
        })
        .collect();
    if let Some(item) = build_tied_x_checklist_item(&tied, spec) {
        items.push(item);
    }

    if spec.x_min.is_none() || spec.x_max.is_none() {
        let available: Vec<(&str, f64, f64, f64)> = outcomes
            .iter()
            .filter_map(|o| {
                let s = o.summary.as_ref().ok()?;
                Some((o.title.as_str(), s.start_x, s.end_x, s.span))
            })
            .collect();
        if let Some(&(_, ref_start, ref_end, ref_span)) = available.first() {
            let differs = available.iter().skip(1).any(|&(_, start_x, end_x, span)| {
                let span_scale = ref_span.max(span);
                let tol_start = boundary_tol(ref_start.abs().max(start_x.abs()), span_scale);
                let tol_end = boundary_tol(ref_end.abs().max(end_x.abs()), span_scale);
                (start_x - ref_start).abs() > tol_start || (end_x - ref_end).abs() > tol_end
            });
            if differs {
                let detail = available
                    .iter()
                    .map(|&(t, sx, ex, sp)| {
                        format!("{t}: [{}, {}] (span {})", format_compact_f64(sx), format_compact_f64(ex), format_compact_f64(sp))
                    })
                    .collect::<Vec<_>>()
                    .join("; ");
                items.push(ChecklistItem {
                    assumption: String::from("Comparable integration windows"),
                    status: ChecklistStatus::Warn,
                    diagnostic_metric: Some(detail.clone()),
                    explanation: format!(
                        "Evaluated datasets integrate over different effective [Start X, End X] windows because at least one integration bound was omitted: {detail}. Specify both Start X and End X bounds to enforce a common integration window."
                    ),
                    remediation: None,
                });
            }
        }
    }

    let unavailable: Vec<String> = outcomes.iter().filter_map(|o| Some(format!("{} ({})", o.title, o.summary.as_ref().err()?))).collect();
    if !unavailable.is_empty() {
        items.push(ChecklistItem {
            assumption: String::from("Series coverage and point count"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!("{} of {} selected series unavailable", unavailable.len(), outcomes.len())),
            explanation: format!("Marked {} series unavailable: {}.", unavailable.len(), unavailable.join("; ")),
            remediation: None,
        });
    }

    if non_numeric_x_rows > 0 {
        items.push(ChecklistItem {
            assumption: String::from("Numeric X coordinates"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!("{non_numeric_x_rows} non-numeric X row(s) ignored")),
            explanation: format!(
                "Ignored {non_numeric_x_rows} row(s) with non-numeric text in the X column. Area Under the Curve requires numeric X coordinates."
            ),
            remediation: None,
        });
    }

    items
}
