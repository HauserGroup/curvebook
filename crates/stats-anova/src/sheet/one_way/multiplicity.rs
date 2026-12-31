use curvebook_doc::{ChecklistItem, ChecklistStatus, MultiplicityMethod, MultiplicitySpec, PValueFormat, ResultCell, ResultSheet, ResultTabKind};
use curvebook_math::dist::{
    dunnett_two_sided_crit_loadings, dunnett_two_sided_p_loadings, f_sf, norm_two_sided_p, student_t_two_sided_isf, student_t_two_sided_p,
};
use curvebook_math::sum::{NeumaierSum, SummaryMoments, varies_only_by_rounding};
use curvebook_math::{ConfidenceLevel, SafeClamp};

use crate::effect_sizes::{pow2_scale_exp, scale_pow2};
use crate::posthoc::{
    ContrastEstimate, ContrastFamilyEval, NamedSliceContrast, compare_contrast_family, compare_independent_contrast_family, mark_pair_significance,
    push_pairwise_outputs_with_footnote, zero_se_pair,
};
use crate::results::OneWayAnovaResult;
use curvebook_stats_core::common::{
    TabBuilder, checklist_item, num_cell, p_cell_at_alpha, paired_diffs_vary_only_by_rounding, push_scalar, rank_with_ties,
    values_equal_within_rounding, welch_satterthwaite_terms,
};
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::multiplicity::{
    GroupComparisonInput, MultiplicityProcedure, PairwiseComparisonDetail, compare_groups_pairwise_with_confidence, try_adjust_p_values,
    welch_pair_se_df,
};
use curvebook_stats_core::primitives::normality::shapiro_wilk;

pub(super) fn validate_rm_parametric_multiplicity(method: MultiplicityMethod) -> Result<(), StatsError> {
    if matches!(
        method,
        MultiplicityMethod::GamesHowell | MultiplicityMethod::TamhaneT2 | MultiplicityMethod::DunnettT3 | MultiplicityMethod::DunnRankSum
    ) {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "repeated-measures parametric post-hoc procedure (None, TukeyHsd, NewmanKeuls, Scheffe, Dunnett, Bonferroni, Sidak, HolmSidak, FisherLsd, LinearTrend, or FDR)",
        });
    }
    Ok(())
}

/// Pairwise unequal-variance Welch–Satterthwaite comparisons against a designated control arm
/// using Dunnett's (1955) multivariate-*t* with heteroscedastic variance-ratio correlation loadings.
fn append_welch_dunnett_vs_control(
    out: &mut ResultSheet,
    inputs: &[GroupComparisonInput],
    control_column: usize,
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    if !mult.threshold.is_finite() || mult.threshold <= 0.0 || mult.threshold >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "threshold", value: mult.threshold });
    }
    let ctrl_pos = inputs
        .iter()
        .position(|g| g.index == control_column)
        .ok_or(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 })?;
    let ctrl = &inputs[ctrl_pos];
    let treats: Vec<&GroupComparisonInput> = inputs.iter().enumerate().filter(|&(i, _)| i != ctrl_pos).map(|(_, g)| g).collect();
    if treats.is_empty() {
        return Ok(());
    }
    let loadings: Vec<f64> = treats
        .iter()
        .map(|tr| {
            // Scale both SDs by their maximum so the variance ratio is exact at any finite scale.
            let s_max = ctrl.sd.max(tr.sd);
            let (v0, sum_v) = if s_max > 0.0 && s_max.is_finite() {
                let (sc, st) = (ctrl.sd / s_max, tr.sd / s_max);
                let (v0, vi) = ((sc * sc) / ctrl.n, (st * st) / tr.n);
                (v0, v0 + vi)
            } else {
                (0.0, 0.0)
            };
            if sum_v > 0.0 && v0 > 0.0 { (v0 / sum_v).sqrt().clamp_or_lo(0.0, 0.999_999) } else { std::f64::consts::FRAC_1_SQRT_2 }
        })
        .collect();
    let ci_alpha = confidence.alpha();
    let mut details = Vec::with_capacity(treats.len());
    for tr in treats {
        let diff = tr.mean - ctrl.mean;
        let (se, df) = welch_pair_se_df(tr, ctrl);
        let (t_stat, raw_p, adj_p) = if se > 0.0 {
            let t = diff / se;
            let rp = student_t_two_sided_p(t, df)?;
            let ap = if loadings.len() == 1 { rp } else { dunnett_two_sided_p_loadings(t.abs(), df, &loadings)? };
            (t, rp, ap)
        } else {
            let (st, p) = zero_se_pair(diff, false);
            (st, p, p)
        };
        let ci = if mult.report_confidence_intervals && se > 0.0 {
            let crit = if loadings.len() == 1 {
                student_t_two_sided_isf(ci_alpha.clamp_or_lo(1e-12, 0.9999), df)?
            } else {
                dunnett_two_sided_crit_loadings(ci_alpha, df, &loadings)?
            };
            Some((diff - crit * se, diff + crit * se))
        } else {
            None
        };
        let sig_alpha = mult.effective_significance_alpha(ci_alpha);
        details.push(mark_pair_significance(
            PairwiseComparisonDetail {
                group_a: tr.index,
                group_b: ctrl.index,
                label_a: tr.label.clone(),
                label_b: ctrl.label.clone(),
                mean_diff: diff,
                se_diff: se,
                statistic: t_stat,
                df,
                raw_p,
                adjusted_p_or_q: adj_p,
                is_fdr_q: false,
                ci,
                significant: false,
                significance_alpha: Some(sig_alpha),
            },
            sig_alpha,
        ));
    }
    push_pairwise_outputs_with_footnote(
        out,
        &details,
        "multiple-comparisons",
        "Multiple Comparisons (Welch Dunnett vs. Control)",
        p_fmt,
        confidence,
        Some(String::from("Unequal-variance Welch t comparisons versus control column with heteroscedastic Dunnett loadings and Satterthwaite df.")),
    );
    Ok(())
}

/// Heteroscedastic polynomial linear-trend contrast with Welch–Satterthwaite denominator df.
fn append_welch_linear_trend(out: &mut ResultSheet, inputs: &[GroupComparisonInput], p_fmt: PValueFormat, alpha: f64) -> Result<(), StatsError> {
    let k = inputs.len();
    if k < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "linear trend groups", required: 2, actual: k });
    }
    let kf = k as f64;
    let mut est = 0.0_f64;
    // Scale by the largest finite SD; an overflowed (`+Inf`) or `NaN` SD stays non-finite so the
    // Satterthwaite combination reports `se = +Inf` (F = 0, P = 1) or `NaN` instead of dropping it.
    let finite_max = inputs.iter().map(|g| g.sd).filter(|s| s.is_finite()).fold(0.0_f64, f64::max);
    let scale = if finite_max > 0.0 { finite_max } else { 1.0 };
    let mut terms = Vec::with_capacity(k);
    for (j, g) in inputs.iter().enumerate() {
        let c = (j as f64) - 0.5 * (kf - 1.0);
        let sd_s = g.sd / scale;
        let v = if c == 0.0 { 0.0 } else { c * c * (sd_s * sd_s) / g.n };
        terms.push((v, (g.n - 1.0).max(1.0)));
        est += c * g.mean;
    }
    let (se_scaled, df) = welch_satterthwaite_terms(&terms);
    let se = scale * se_scaled;
    let f_stat = if se.is_nan() || est.is_nan() {
        f64::NAN
    } else if se > 0.0 {
        (est / se).powi(2)
    } else if est.abs() > 0.0 {
        f64::INFINITY
    } else {
        0.0
    };
    let p_val = if f_stat.is_nan() {
        f64::NAN
    } else if f_stat.is_infinite() {
        0.0
    } else {
        f_sf(f_stat, 1.0, df)?
    };
    push_scalar(out, "Linear trend F", None, f_stat);
    push_scalar(out, "Linear trend P", None, p_val);
    out.tabs.push(
        TabBuilder::new("linear-trend", "Test for Linear Trend (Welch)", ResultTabKind::MultipleComparisons)
            .headers(["Contrast", "SE", "DFd", "F", "P value"])
            .row("Linear trend", [num_cell(est), num_cell(se), num_cell(df), num_cell(f_stat), p_cell_at_alpha(p_val, p_fmt, alpha)])
            .footnote("Heteroscedastic linear-trend contrast using per-group variances and Welch-Satterthwaite denominator df.")
            .build(),
    );
    Ok(())
}

pub(super) fn append_welch_multiplicity(
    out: &mut ResultSheet,
    inputs: &[GroupComparisonInput],
    base: &OneWayAnovaResult,
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let family = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(mult)?;
    let proc_req = MultiplicityProcedure::from(mult.method);
    match proc_req {
        MultiplicityProcedure::None => Ok(()),
        MultiplicityProcedure::DunnRankSum => Err(StatsError::IncompatibleAnalysisSpec {
            expected: "parametric unequal-variance or familywise/FDR post-hoc procedure (None, GamesHowell, TamhaneT2, DunnettT3, Dunnett, Bonferroni, Sidak, HolmSidak, FisherLsd, LinearTrend, or FDR)",
        }),
        MultiplicityProcedure::GamesHowell | MultiplicityProcedure::TamhaneT2 | MultiplicityProcedure::DunnettT3 => {
            let title = match proc_req {
                MultiplicityProcedure::GamesHowell => "Multiple Comparisons (Games\u{2013}Howell)",
                MultiplicityProcedure::TamhaneT2 => "Multiple Comparisons (Tamhane's T2)",
                _ => "Multiple Comparisons (Dunnett's T3)",
            };
            let details = compare_groups_pairwise_with_confidence(inputs, base.ms_within, base.df_within, mult, confidence)?;
            push_pairwise_outputs(out, &details, title, p_fmt, confidence);
            Ok(())
        }
        MultiplicityProcedure::TukeyKramer | MultiplicityProcedure::NewmanKeuls | MultiplicityProcedure::Duncan => {
            let mut fallback_mult = mult.clone();
            fallback_mult.method = MultiplicityMethod::GamesHowell;
            let details = compare_groups_pairwise_with_confidence(inputs, base.ms_within, base.df_within, &fallback_mult, confidence)?;
            let note = String::from(
                "Pooled equal-variance studentized-range post-hoc procedure is invalid for Welch/Brown-Forsythe ANOVA; mapped to Games-Howell unequal-variance comparisons.",
            );
            push_pairwise_outputs_with_footnote(
                out,
                &details,
                "multiple-comparisons",
                "Multiple Comparisons (Games\u{2013}Howell Fallback)",
                p_fmt,
                confidence,
                Some(note.clone()),
            );
            out.checklist.push(checklist_item(
                "Post-hoc multiplicity procedure",
                ChecklistStatus::Info,
                Some(String::from("Games-Howell unequal-variance fallback")),
                note,
            ));
            Ok(())
        }
        MultiplicityProcedure::Scheffe => {
            let pair_indices = resolve_family_pair_positions(inputs, &family)?;
            let mut pairs = Vec::with_capacity(pair_indices.len());
            for (i, j) in pair_indices {
                let (se, df) = welch_pair_se_df(&inputs[i], &inputs[j]);
                pairs.push((i, j, ContrastEstimate { diff: inputs[i].mean - inputs[j].mean, se, df, ctrl_var_pair: None, cov_vectors: None }));
            }
            let numbered_levels: Vec<(usize, String)> = inputs.iter().map(|g| (g.index, g.label.clone())).collect();
            let level_means: Vec<Option<f64>> = inputs.iter().map(|g| Some(g.mean)).collect();
            let (details, _) = compare_contrast_family(ContrastFamilyEval {
                levels: &numbered_levels,
                level_means: &level_means,
                mult_spec: mult,
                confidence,
                n_slices: 1,
                pairs,
            })?;
            push_pairwise_outputs_with_footnote(
                out,
                &details,
                "multiple-comparisons",
                "Multiple Comparisons (Welch Scheff\u{00e9})",
                p_fmt,
                confidence,
                Some(String::from(
                    "Per-pair Welch unequal-variance t tests with Welch-Satterthwaite degrees of freedom and Scheffe simultaneous adjustment (df1 = k - 1).",
                )),
            );
            Ok(())
        }
        MultiplicityProcedure::Dunnett { control_column } => append_welch_dunnett_vs_control(out, inputs, control_column, mult, p_fmt, confidence),
        MultiplicityProcedure::LinearTrend => append_welch_linear_trend(out, inputs, p_fmt, confidence.alpha()),
        MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::Sidak
        | MultiplicityProcedure::HolmBonferroni
        | MultiplicityProcedure::Hochberg
        | MultiplicityProcedure::Hommel
        | MultiplicityProcedure::HolmSidak
        | MultiplicityProcedure::FisherLsd
        | MultiplicityProcedure::BenjaminiHochbergFdr
        | MultiplicityProcedure::BenjaminiYekutieliFdr
        | MultiplicityProcedure::TwoStageBkyFdr => {
            let k = inputs.len();
            let pair_indices: Vec<(usize, usize)> = match family {
                curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(ctrl) => {
                    let ctrl_pos = inputs
                        .iter()
                        .position(|g| g.index == ctrl)
                        .ok_or(StatsError::InvalidParameter { name: "control_column", value: ctrl as f64 })?;
                    (0..k).filter(|&i| i != ctrl_pos).map(|i| (i, ctrl_pos)).collect()
                }
                curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
                    curvebook_stats_core::multiplicity::resolve_selected_pair_positions(pairs, |idx| inputs.iter().position(|g| g.index == idx))?
                }
                curvebook_stats_core::multiplicity::MultiplicityFamilySelection::AllPairs => {
                    let mut pairs = Vec::with_capacity(k * k.saturating_sub(1) / 2);
                    for i in 0..k {
                        for j in (i + 1)..k {
                            pairs.push((i, j));
                        }
                    }
                    pairs
                }
            };
            let mut entries = Vec::with_capacity(pair_indices.len());
            for (i, j) in pair_indices {
                let ga = &inputs[i];
                let gb = &inputs[j];
                let (se, df) = welch_pair_se_df(ga, gb);
                entries.push(NamedSliceContrast {
                    id_a: ga.index,
                    id_b: gb.index,
                    label_a: ga.label.as_str(),
                    label_b: gb.label.as_str(),
                    diff: ga.mean - gb.mean,
                    se,
                    df,
                });
            }
            let sig_alpha = mult.effective_significance_alpha(confidence.alpha());
            let details = compare_independent_contrast_family(&entries, proc_req, sig_alpha, confidence.alpha(), mult.report_confidence_intervals)?;
            push_pairwise_outputs_with_footnote(
                out,
                &details,
                "multiple-comparisons",
                "Multiple Comparisons (Welch t-Tests)",
                p_fmt,
                confidence,
                Some(String::from(
                    "Per-pair Welch unequal-variance t tests with Welch-Satterthwaite degrees of freedom and requested multiplicity adjustment.",
                )),
            );
            Ok(())
        }
    }
}

/// Subject-level linear-trend contrast for complete repeated-measures designs without assuming
/// sphericity (`df = n - 1`; Maxwell & Delaney, 2004, ch. 11, pp. 546–549).
pub(super) fn append_rm_subject_linear_trend(
    out: &mut ResultSheet,
    blocks: &[Vec<f64>],
    ss_total_scaled: f64,
    scale_exp: i32,
    p_fmt: PValueFormat,
    alpha: f64,
) -> Result<(), StatsError> {
    let n = blocks.len();
    let k = blocks.first().map_or(0, Vec::len);
    if n < 2 || k < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "repeated-measures linear trend", required: 2, actual: n.min(k) });
    }
    let nf = n as f64;
    let kf = k as f64;
    let center = 0.5 * (kf - 1.0);
    let weights: Vec<f64> = (0..k).map(|j| (j as f64) - center).collect();
    let sum_c2: f64 = weights.iter().map(|&c| c * c).sum();
    let sum_abs_c: f64 = weights.iter().map(|&c| c.abs()).sum();
    let mut slopes_s = Vec::with_capacity(n);
    let mut row_noise_s = Vec::with_capacity(n);
    for row in blocks {
        let row_max_abs = row.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
        let row_exp = pow2_scale_exp(row_max_abs);
        let mut rsum = NeumaierSum::new();
        for &y in row {
            rsum.add(scale_pow2(y, -row_exp) / kf);
        }
        let row_mean_r = rsum.total();
        let mut s_acc = NeumaierSum::new();
        for (&y, &c) in row.iter().zip(weights.iter()) {
            let dev_s = scale_pow2(scale_pow2(y, -row_exp) - row_mean_r, row_exp - scale_exp);
            s_acc.add(dev_s * c);
        }
        slopes_s.push(s_acc.total() / sum_c2);
        row_noise_s.push(16.0 * f64::EPSILON * (sum_abs_c / sum_c2) * scale_pow2(row_max_abs, -scale_exp));
    }
    let moments_s = SummaryMoments::from_slice(&slopes_s)?;
    let df = (n - 1) as f64;
    let all_pairs_within_noise = (0..n).all(|i| ((i + 1)..n).all(|j| (slopes_s[i] - slopes_s[j]).abs() <= row_noise_s[i].max(row_noise_s[j])));
    let zero_slope_var = varies_only_by_rounding(&slopes_s) || all_pairs_within_noise;
    let se_s = if zero_slope_var { 0.0 } else { moments_s.sample_sd().unwrap_or(0.0) / nf.sqrt() };
    let all_slopes_within_noise = slopes_s.iter().zip(&row_noise_s).all(|(&s, &noise)| s.abs() <= noise);
    let mean_slope_s = if all_slopes_within_noise { 0.0 } else { moments_s.mean };
    let mean_slope = scale_pow2(mean_slope_s, scale_exp);
    let se = scale_pow2(se_s, scale_exp);
    let ss_trend_s = nf * mean_slope_s * mean_slope_s * sum_c2;
    let r_squared = if ss_total_scaled > 0.0 { (ss_trend_s / ss_total_scaled).clamp_or_lo(0.0, 1.0) } else { f64::NAN };
    let (f_cell, p_cell, extra_note) = if se_s > 0.0 {
        let f = (mean_slope_s / se_s).powi(2);
        let p = f_sf(f, 1.0, df)?;
        push_scalar(out, "Linear trend F", None, f);
        push_scalar(out, "Linear trend P", None, p);
        (num_cell(f), p_cell_at_alpha(p, p_fmt, alpha), None)
    } else if mean_slope_s == 0.0 {
        push_scalar(out, "Linear trend F", None, 0.0);
        push_scalar(out, "Linear trend P", None, 1.0);
        (num_cell(0.0), p_cell_at_alpha(1.0, p_fmt, alpha), None)
    } else {
        (
            ResultCell::Empty,
            ResultCell::Empty,
            Some(
                "Linear-trend F and P value are omitted because subject-level linear slopes have zero variance (SE = 0) while the mean slope is non-zero.",
            ),
        )
    };
    let mut tab = TabBuilder::new("linear-trend", "Test for Linear Trend (Paired Contrast)", ResultTabKind::MultipleComparisons)
        .headers(["Slope", "SE", "DFd", "R squared", "F", "P value"])
        .row("Linear trend", [num_cell(mean_slope), num_cell(se), num_cell(df), num_cell(r_squared), f_cell, p_cell])
        .footnote("Subject-level linear-trend contrast without assuming sphericity (df = n - 1; Maxwell & Delaney, 2004, ch. 11).");
    if let Some(note) = extra_note {
        tab.push_footnote(note);
    }
    out.tabs.push(tab.build());
    Ok(())
}

fn resolve_family_pair_positions(
    inputs: &[GroupComparisonInput],
    family: &curvebook_stats_core::multiplicity::MultiplicityFamilySelection<'_>,
) -> Result<Vec<(usize, usize)>, StatsError> {
    let k = inputs.len();
    match family {
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(ctrl) => {
            let ctrl_pos =
                inputs.iter().position(|g| g.index == *ctrl).ok_or(StatsError::InvalidParameter { name: "control_column", value: *ctrl as f64 })?;
            Ok((0..k).filter(|&i| i != ctrl_pos).map(|i| (i, ctrl_pos)).collect())
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            curvebook_stats_core::multiplicity::resolve_selected_pair_positions(pairs, |idx| inputs.iter().position(|g| g.index == idx))
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::AllPairs => {
            let mut pairs = Vec::with_capacity(k * k.saturating_sub(1) / 2);
            for i in 0..k {
                for j in (i + 1)..k {
                    pairs.push((i, j));
                }
            }
            Ok(pairs)
        }
    }
}

/// Non-sphericity subject-level paired-difference post-hoc family (`TukeyHsd`, `Dunnett`,
/// `NewmanKeuls`, `Scheffe`) on `df = n - 1` using individual contrast standard errors (Maxwell &
/// Delaney, 2004, ch. 11, pp. 542–554).
pub(super) fn append_rm_non_sphericity_family_multiplicity(
    out: &mut ResultSheet,
    blocks: &[Vec<f64>],
    inputs: &[GroupComparisonInput],
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let family = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(mult)?;
    let k = inputs.len();
    let n = blocks.len();
    let nf = n as f64;
    let df = (n - 1) as f64;
    let mut mapped_mult = mult.clone();
    let pairs = if let MultiplicityMethod::Dunnett { control_column } = mult.method {
        let ctrl_pos = inputs
            .iter()
            .position(|g| g.index == control_column)
            .ok_or(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 })?;
        mapped_mult.method = MultiplicityMethod::Dunnett { control_column: ctrl_pos };
        let treats: Vec<usize> = (0..k).filter(|&i| i != ctrl_pos).collect();
        let m = treats.len();
        let mut diffs_by_treat: Vec<Vec<f64>> = Vec::with_capacity(m);
        let mut means_by_treat: Vec<f64> = Vec::with_capacity(m);
        let mut zero_var_by_treat: Vec<bool> = Vec::with_capacity(m);
        let ctrl_vals: Vec<f64> = blocks.iter().map(|row| row[ctrl_pos]).collect();
        for &tr in &treats {
            let tr_vals: Vec<f64> = blocks.iter().map(|row| row[tr]).collect();
            let diffs: Vec<f64> = tr_vals.iter().zip(&ctrl_vals).map(|(&a, &b)| a - b).collect();
            let mom = SummaryMoments::from_slice(&diffs)?;
            let all_eq = tr_vals.iter().zip(&ctrl_vals).all(|(&a, &b)| values_equal_within_rounding(a, b));
            let zero_var = paired_diffs_vary_only_by_rounding(&tr_vals, &ctrl_vals, &diffs);
            means_by_treat.push(if all_eq { 0.0 } else { mom.mean });
            zero_var_by_treat.push(zero_var);
            diffs_by_treat.push(diffs);
        }
        let mut max_abs = 0.0_f64;
        for a in 0..m {
            if zero_var_by_treat[a] {
                continue;
            }
            let mean_a = means_by_treat[a];
            for &v in &diffs_by_treat[a] {
                max_abs = max_abs.max((v - mean_a).abs());
            }
        }
        let denom = nf * df;
        let mut cov_scaled = vec![vec![0.0_f64; m]; m];
        if max_abs > 0.0 && max_abs.is_finite() {
            for a in 0..m {
                if zero_var_by_treat[a] {
                    continue;
                }
                for b in a..m {
                    if zero_var_by_treat[b] {
                        continue;
                    }
                    let mut acc = NeumaierSum::new();
                    for s in 0..n {
                        let da = (diffs_by_treat[a][s] - means_by_treat[a]) / max_abs;
                        let db = (diffs_by_treat[b][s] - means_by_treat[b]) / max_abs;
                        acc.add(da * db);
                    }
                    let c = acc.total() / denom;
                    cov_scaled[a][b] = c;
                    cov_scaled[b][a] = c;
                }
            }
        }
        let mut out_pairs = Vec::with_capacity(m);
        for (a, &tr) in treats.iter().enumerate() {
            let mut unit = vec![0.0_f64; m];
            unit[a] = 1.0;
            let se = if !zero_var_by_treat[a] && max_abs > 0.0 && max_abs.is_finite() { max_abs * cov_scaled[a][a].max(0.0).sqrt() } else { 0.0 };
            out_pairs.push((
                tr,
                ctrl_pos,
                ContrastEstimate { diff: means_by_treat[a], se, df, ctrl_var_pair: None, cov_vectors: Some((unit, cov_scaled[a].clone())) },
            ));
        }
        out_pairs
    } else {
        let pair_indices = resolve_family_pair_positions(inputs, &family)?;
        let mut out_pairs = Vec::with_capacity(pair_indices.len());
        for (i, j) in pair_indices {
            let col_i: Vec<f64> = blocks.iter().map(|row| row[i]).collect();
            let col_j: Vec<f64> = blocks.iter().map(|row| row[j]).collect();
            let diffs: Vec<f64> = col_i.iter().zip(&col_j).map(|(&a, &b)| a - b).collect();
            let moments = SummaryMoments::from_slice(&diffs)?;
            let all_eq = col_i.iter().zip(&col_j).all(|(&a, &b)| values_equal_within_rounding(a, b));
            let diff = if all_eq { 0.0 } else { moments.mean };
            let se = if paired_diffs_vary_only_by_rounding(&col_i, &col_j, &diffs) { 0.0 } else { moments.sem().unwrap_or(0.0) };
            out_pairs.push((i, j, ContrastEstimate { diff, se, df, ctrl_var_pair: None, cov_vectors: None }));
        }
        out_pairs
    };
    let numbered_levels: Vec<(usize, String)> = inputs.iter().map(|g| (g.index, g.label.clone())).collect();
    let level_means: Vec<Option<f64>> = inputs.iter().map(|g| Some(g.mean)).collect();
    let (mut details, fam_note) = compare_contrast_family(ContrastFamilyEval {
        levels: &numbered_levels,
        level_means: &level_means,
        mult_spec: &mapped_mult,
        confidence,
        n_slices: 1,
        pairs,
    })?;
    let mut omitted_zero_se = Vec::new();
    details.retain(|d| {
        if (d.se_diff <= 0.0 || !d.se_diff.is_finite()) && d.mean_diff != 0.0 {
            omitted_zero_se.push(format!("{} vs {}", d.label_a, d.label_b));
            false
        } else {
            true
        }
    });
    if details.is_empty() && !omitted_zero_se.is_empty() {
        let note = format!(
            "Paired-difference post-hoc contrasts were omitted because contrast standard error is zero (SE = 0) while condition means differ ({}).",
            omitted_zero_se.join(", ")
        );
        if let Some(tab) = out.tabs.iter_mut().find(|t| t.id == "rm-one-way-anova") {
            tab.footnotes.push(note.clone());
        }
        out.checklist.push(checklist_item("Post-hoc multiple comparisons", ChecklistStatus::Warn, Some(String::from("Omitted (SE = 0)")), note));
        return Ok(());
    }
    let mut base_note = String::from(
        "Paired-difference contrasts across matched subjects using individual contrast standard errors without assuming sphericity (df = n - 1; Maxwell & Delaney, 2004, ch. 11).",
    );
    if !omitted_zero_se.is_empty() {
        base_note.push_str(&format!(
            " Omitted contrast(s) with zero paired-difference variance (SE = 0) and non-zero mean difference: {}.",
            omitted_zero_se.join(", ")
        ));
    }
    let note = match fam_note {
        Some(extra) => format!("{base_note} {extra}"),
        None => base_note,
    };
    push_pairwise_outputs_with_footnote(
        out,
        &details,
        "multiple-comparisons",
        "Multiple Comparisons (Paired Contrasts)",
        p_fmt,
        confidence,
        Some(note),
    );
    Ok(())
}

/// Matched-pair difference *t* contrasts across complete RM subject blocks (`df = n - 1`), used when
/// sphericity is not assumed (`geisser_greenhouse = true`).
pub(super) fn append_rm_paired_contrast_multiplicity(
    out: &mut ResultSheet,
    blocks: &[Vec<f64>],
    inputs: &[GroupComparisonInput],
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let family = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(mult)?;
    let k = inputs.len();
    let n = blocks.len() as f64;
    let df = (blocks.len() - 1) as f64;
    let pair_indices: Vec<(usize, usize)> = match family {
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(ctrl) => {
            let ctrl_pos =
                inputs.iter().position(|g| g.index == ctrl).ok_or(StatsError::InvalidParameter { name: "control_column", value: ctrl as f64 })?;
            (0..k).filter(|&i| i != ctrl_pos).map(|i| (i, ctrl_pos)).collect()
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            curvebook_stats_core::multiplicity::resolve_selected_pair_positions(pairs, |idx| inputs.iter().position(|g| g.index == idx))?
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::AllPairs => {
            let mut pairs = Vec::with_capacity(k * k.saturating_sub(1) / 2);
            for i in 0..k {
                for j in (i + 1)..k {
                    pairs.push((i, j));
                }
            }
            pairs
        }
    };
    let mut entries = Vec::with_capacity(pair_indices.len());
    let mut omitted_zero_se = Vec::new();
    for (i, j) in pair_indices {
        let col_i: Vec<f64> = blocks.iter().map(|row| row[i]).collect();
        let col_j: Vec<f64> = blocks.iter().map(|row| row[j]).collect();
        let diffs: Vec<f64> = col_i.iter().zip(&col_j).map(|(&a, &b)| a - b).collect();
        let moments = SummaryMoments::from_slice(&diffs)?;
        let all_eq = col_i.iter().zip(&col_j).all(|(&a, &b)| values_equal_within_rounding(a, b));
        let diff = if all_eq { 0.0 } else { moments.mean };
        let se = if paired_diffs_vary_only_by_rounding(&col_i, &col_j, &diffs) { 0.0 } else { moments.sample_sd().unwrap_or(0.0) / n.sqrt() };
        if se == 0.0 && diff != 0.0 {
            omitted_zero_se.push(format!("{} vs {}", inputs[i].label, inputs[j].label));
            continue;
        }
        entries.push(NamedSliceContrast {
            id_a: inputs[i].index,
            id_b: inputs[j].index,
            label_a: inputs[i].label.as_str(),
            label_b: inputs[j].label.as_str(),
            diff,
            se,
            df,
        });
    }
    if entries.is_empty() && !omitted_zero_se.is_empty() {
        let note = format!(
            "Paired-difference t contrasts were omitted because contrast standard error is zero (SE = 0) while condition means differ ({}).",
            omitted_zero_se.join(", ")
        );
        if let Some(tab) = out.tabs.iter_mut().find(|t| t.id == "rm-one-way-anova") {
            tab.footnotes.push(note.clone());
        }
        out.checklist.push(checklist_item("Post-hoc multiple comparisons", ChecklistStatus::Warn, Some(String::from("Omitted (SE = 0)")), note));
        return Ok(());
    }
    let sig_alpha = mult.effective_significance_alpha(confidence.alpha());
    let details = compare_independent_contrast_family(
        &entries,
        MultiplicityProcedure::from(mult.method),
        sig_alpha,
        confidence.alpha(),
        mult.report_confidence_intervals,
    )?;
    let mut note = String::from("Paired-difference t tests across matched subjects without assuming sphericity (df = n - 1).");
    if !omitted_zero_se.is_empty() {
        note.push_str(&format!(
            " Omitted contrast(s) with zero paired-difference variance (SE = 0) and non-zero mean difference: {}.",
            omitted_zero_se.join(", ")
        ));
    }
    push_pairwise_outputs_with_footnote(
        out,
        &details,
        "multiple-comparisons",
        "Multiple Comparisons (Paired Contrasts)",
        p_fmt,
        confidence,
        Some(note),
    );
    Ok(())
}

/// Dunn's post-hoc comparisons for Friedman's test across within-block mean ranks (Zar 2010, ch. 12).
pub(super) fn append_friedman_multiplicity(
    out: &mut ResultSheet,
    col_tab: &curvebook_doc::ColumnTable,
    indices: &[usize],
    blocks: &[Vec<f64>],
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let family = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(mult)?;
    let proc_req = MultiplicityProcedure::from(mult.method);
    match proc_req {
        MultiplicityProcedure::None => return Ok(()),
        MultiplicityProcedure::TukeyKramer
        | MultiplicityProcedure::NewmanKeuls
        | MultiplicityProcedure::Duncan
        | MultiplicityProcedure::Scheffe
        | MultiplicityProcedure::GamesHowell
        | MultiplicityProcedure::DunnettT3
        | MultiplicityProcedure::TamhaneT2
        | MultiplicityProcedure::LinearTrend => {
            let note = String::from("Parametric or linear-trend post-hoc comparisons were not computed for the nonparametric Friedman rank test.");
            if let Some(tab) = out.tabs.iter_mut().find(|t| t.id == "friedman") {
                tab.footnotes.push(note.clone());
            }
            out.checklist.push(checklist_item(
                "Post-hoc multiple comparisons",
                ChecklistStatus::Info,
                Some(String::from("Not computed for Friedman test")),
                note,
            ));
            return Ok(());
        }
        MultiplicityProcedure::DunnRankSum
        | MultiplicityProcedure::Bonferroni
        | MultiplicityProcedure::Sidak
        | MultiplicityProcedure::HolmBonferroni
        | MultiplicityProcedure::Hochberg
        | MultiplicityProcedure::Hommel
        | MultiplicityProcedure::HolmSidak
        | MultiplicityProcedure::FisherLsd
        | MultiplicityProcedure::Dunnett { .. }
        | MultiplicityProcedure::BenjaminiHochbergFdr
        | MultiplicityProcedure::BenjaminiYekutieliFdr
        | MultiplicityProcedure::TwoStageBkyFdr => {}
    }

    if !mult.threshold.is_finite() || mult.threshold <= 0.0 || mult.threshold >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "threshold", value: mult.threshold });
    }
    let n = blocks.len();
    let k = indices.len();
    if k < 2 || n == 0 {
        return Ok(());
    }
    let all_constant = varies_only_by_rounding(&blocks.concat());
    let nf = n as f64;
    let kf = k as f64;
    let (mean_ranks, se) = if all_constant {
        (vec![0.5 * (kf + 1.0); k], 0.0)
    } else {
        let mut rank_sums = vec![0.0_f64; k];
        let mut tie_sum = 0.0_f64;
        for row in blocks {
            let ranked = rank_with_ties(row)?;
            for (c, &rk) in ranked.ranks.iter().enumerate() {
                rank_sums[c] += rk;
            }
            tie_sum += ranked.tie_sum_t3_minus_t;
        }
        let m_ranks: Vec<f64> = rank_sums.iter().map(|&s| s / nf).collect();
        let var_diff = ((nf * kf * (kf + 1.0) - tie_sum / (kf - 1.0).max(1.0)) / (6.0 * nf * nf)).max(0.0);
        (m_ranks, var_diff.sqrt())
    };

    let pair_indices: Vec<(usize, usize)> = match family {
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::ControlVsAll(control_column) => {
            let ctrl_pos = indices
                .iter()
                .position(|&idx| idx == control_column)
                .ok_or(StatsError::InvalidParameter { name: "control_column", value: control_column as f64 })?;
            (0..k).filter(|&i| i != ctrl_pos).map(|i| (i, ctrl_pos)).collect()
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::SelectedPairs(pairs) => {
            curvebook_stats_core::multiplicity::resolve_selected_pair_positions(pairs, |c| indices.iter().position(|&idx| idx == c))?
        }
        curvebook_stats_core::multiplicity::MultiplicityFamilySelection::AllPairs => {
            let mut pairs = Vec::with_capacity(k * (k - 1) / 2);
            for i in 0..k {
                for j in (i + 1)..k {
                    pairs.push((i, j));
                }
            }
            pairs
        }
    };

    let mut raw_p = Vec::with_capacity(pair_indices.len());
    let mut raw_entries = Vec::with_capacity(pair_indices.len());
    for &(i, j) in &pair_indices {
        let diff = mean_ranks[i] - mean_ranks[j];
        let (z_stat, p_val) = if se > 0.0 {
            let z = diff / se;
            (z, norm_two_sided_p(z.abs()))
        } else {
            zero_se_pair(diff, false)
        };
        raw_p.push(p_val);
        raw_entries.push((i, j, diff, z_stat, p_val));
    }
    let adj_proc = match proc_req {
        MultiplicityProcedure::DunnRankSum | MultiplicityProcedure::Dunnett { .. } => MultiplicityProcedure::Bonferroni,
        MultiplicityProcedure::FisherLsd => MultiplicityProcedure::None,
        other => other,
    };
    let sig_alpha = mult.effective_significance_alpha(confidence.alpha());
    let (adj, is_fdr) = try_adjust_p_values(&raw_p, adj_proc, sig_alpha)?;
    let details: Vec<PairwiseComparisonDetail> = raw_entries
        .into_iter()
        .zip(adj)
        .map(|((i, j, diff, z_stat, p_val), adj_p)| {
            mark_pair_significance(
                PairwiseComparisonDetail {
                    group_a: indices[i],
                    group_b: indices[j],
                    label_a: col_tab.data_sets[indices[i]].title.clone(),
                    label_b: col_tab.data_sets[indices[j]].title.clone(),
                    mean_diff: diff,
                    se_diff: se,
                    statistic: z_stat,
                    df: f64::INFINITY,
                    raw_p: p_val,
                    adjusted_p_or_q: adj_p,
                    is_fdr_q: is_fdr,
                    ci: None,
                    significant: false,
                    significance_alpha: Some(sig_alpha),
                },
                sig_alpha,
            )
        })
        .collect();
    push_pairwise_outputs_with_footnote(
        out,
        &details,
        "multiple-comparisons",
        "Multiple Comparisons (Dunn's Test for Friedman)",
        p_fmt,
        confidence,
        Some(String::from("Dunn's nonparametric pairwise rank comparisons on within-block Friedman mean ranks with tie-corrected SE.")),
    );
    Ok(())
}

pub(crate) fn push_pairwise_outputs(
    out: &mut ResultSheet,
    details: &[PairwiseComparisonDetail],
    title: &str,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) {
    push_pairwise_outputs_with_id(out, details, "multiple-comparisons", title, p_fmt, confidence);
}

pub(crate) fn push_pairwise_outputs_with_id(
    out: &mut ResultSheet,
    details: &[PairwiseComparisonDetail],
    tab_id: &str,
    title: &str,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) {
    push_pairwise_outputs_with_footnote(out, details, tab_id, title, p_fmt, confidence, None);
}

pub(crate) fn append_group_normality_checklist(checklist: &mut Vec<ChecklistItem>, raw_slices: &[Vec<f64>], alpha: f64, assumption: &str) {
    let worst = raw_slices.iter().filter_map(|s| shapiro_wilk(s, alpha).ok()).min_by(|a, b| a.p_value.total_cmp(&b.p_value));
    if let Some(sw) = worst {
        let violated = !sw.passed;
        checklist.push(checklist_item(
            assumption,
            if violated { ChecklistStatus::Warn } else { ChecklistStatus::Info },
            Some(format!("min Shapiro-Wilk W = {:.4}, {}", sw.statistic, crate::format_checklist_p_clause("p", sw.p_value))),
            if violated {
                "Shapiro-Wilk test suggests at least one group departs from Gaussian normality; inspect group distributions and Normal Q-Q plots."
            } else {
                "No violation detected by Shapiro-Wilk among the groups tested. Small samples can give this check low power."
            },
        ));
    }
}

pub(super) fn append_rm_normality_checks(out: &mut ResultSheet, blocks: &[Vec<f64>], k_conds: usize, is_log: bool, alpha: f64) {
    let condition_slices: Vec<Vec<f64>> = (0..k_conds).map(|pos| blocks.iter().map(|b| b[pos]).collect()).collect();
    let rm_label = if is_log { "Lognormal RM one-way ANOVA" } else { "RM one-way ANOVA" };
    let rm_res = curvebook_stats_core::residuals::rm_block_conditional_residuals(blocks, k_conds, rm_label);
    out.residual_definition = Some(rm_res.definition.clone());
    append_group_normality_checklist(&mut out.checklist, &condition_slices, alpha, "Repeated-measures condition normality (Shapiro-Wilk)");
    out.checklist.push(curvebook_stats_core::residuals::build_residual_normality_checklist(&rm_res, alpha));
}

pub(crate) fn append_one_way_checklist(out: &mut ResultSheet, res: &OneWayAnovaResult, raw_slices: &[Vec<f64>], is_welch: bool, alpha: f64) {
    if res.variance_tests.available && res.variance_tests.brown_forsythe_p.is_finite() {
        let equal_var_ok = res.variance_tests.brown_forsythe_p >= alpha;
        let (var_status, var_explanation) = if equal_var_ok {
            (
                ChecklistStatus::Info,
                String::from("No violation detected by the Brown-Forsythe variance test. Small samples can give this check low power."),
            )
        } else if is_welch {
            (
                ChecklistStatus::Info,
                format!(
                    "Brown-Forsythe test suggests unequal group variances (P < {alpha:.2}); Brown-Forsythe & Welch ANOVA does not assume equal variances."
                ),
            )
        } else {
            (
                ChecklistStatus::Warn,
                format!(
                    "Brown-Forsythe test suggests unequal group variances (P < {alpha:.2}); inspect group spread plots because ordinary pooled-variance ANOVA assumes equal variances."
                ),
            )
        };
        out.checklist.push(checklist_item(
            "Homogeneity of variances (Brown-Forsythe)",
            var_status,
            Some(format!(
                "F = {:.3}, {}",
                res.variance_tests.brown_forsythe_f,
                crate::format_checklist_p_clause("P", res.variance_tests.brown_forsythe_p)
            )),
            var_explanation,
        ));
    } else if raw_slices.is_empty() {
        out.checklist.push(checklist_item(
            "Homogeneity of variances (Brown-Forsythe / Bartlett)",
            ChecklistStatus::Info,
            Some(String::from("Not computable from summary statistics")),
            "Brown-Forsythe and Bartlett variance homogeneity tests are not computable from pre-summarized Mean/SD/N data; raw replicate observations are required.",
        ));
    } else {
        out.checklist.push(checklist_item(
            "Homogeneity of variances (Brown-Forsythe / Bartlett)",
            ChecklistStatus::Info,
            Some(String::from("Not computable (group n < 2)")),
            "Brown-Forsythe and Bartlett variance homogeneity tests are not computable when any group has fewer than 2 observations.",
        ));
    }
    append_group_normality_checklist(&mut out.checklist, raw_slices, alpha, "Group normality (Shapiro-Wilk)");
}

/// Pairwise Yuen (1974) trimmed-mean contrasts with Welch-type degrees of freedom
/// (Wilcox, 2017, §5.3 & §7.6) and requested multiplicity adjustment.
pub(super) fn append_trimmed_means_multiplicity(
    out: &mut ResultSheet,
    inputs: &[GroupComparisonInput],
    tr: &crate::results::TrimmedMeansAnovaResult,
    mult: &MultiplicitySpec,
    p_fmt: PValueFormat,
    confidence: ConfidenceLevel,
) -> Result<(), StatsError> {
    let family = curvebook_stats_core::multiplicity::validate_multiplicity_family_spec(mult)?;
    let proc_req = MultiplicityProcedure::from(mult.method);
    if proc_req == MultiplicityProcedure::None {
        return Ok(());
    }
    if matches!(proc_req, MultiplicityProcedure::DunnRankSum | MultiplicityProcedure::LinearTrend) {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "parametric or FDR post-hoc procedure on trimmed-mean contrasts (None, HolmBonferroni, Bonferroni, Sidak, Hochberg, Hommel, HolmSidak, FisherLsd, Scheffe, GamesHowell, TamhaneT2, DunnettT3, Dunnett, or FDR)",
        });
    }
    let pair_indices = resolve_family_pair_positions(inputs, &family)?;
    let mut entries = Vec::with_capacity(pair_indices.len());
    for (i, j) in pair_indices {
        let (Some(ga), Some(gb), Some(ta), Some(tb)) = (inputs.get(i), inputs.get(j), tr.groups.get(i), tr.groups.get(j)) else {
            return Err(StatsError::DimensionMismatch { expected: inputs.len(), actual: tr.groups.len() });
        };
        let se = ta.trimmed_se.hypot(tb.trimmed_se);
        // Scale-invariant Welch-Yuen df using normalized SE ratios (Yuen 1974; Wilcox 2017, §5.3).
        let max_se = ta.trimmed_se.max(tb.trimmed_se);
        let (sa, sb) = (ta.trimmed_se / max_se, tb.trimmed_se / max_se);
        let s_norm = sa.hypot(sb);
        let (r_a, r_b) = (sa / s_norm, sb / s_norm);
        let (r_a2, r_b2) = (r_a * r_a, r_b * r_b);
        let df_denom = (r_a2 * r_a2) / ((ta.effective_n - 1) as f64) + (r_b2 * r_b2) / ((tb.effective_n - 1) as f64);
        let df = if df_denom.is_finite() && df_denom > 0.0 { 1.0 / df_denom } else { 1.0 };
        entries.push(NamedSliceContrast {
            id_a: ga.index,
            id_b: gb.index,
            label_a: ga.label.as_str(),
            label_b: gb.label.as_str(),
            diff: ta.trimmed_mean - tb.trimmed_mean,
            se,
            df,
        });
    }
    let mapped_to_t3 = matches!(
        mult.method,
        MultiplicityMethod::TukeyHsd
            | MultiplicityMethod::GamesHowell
            | MultiplicityMethod::Dunnett { .. }
            | MultiplicityMethod::NewmanKeuls
            | MultiplicityMethod::Duncan
    );
    let exec_proc = if mapped_to_t3 { MultiplicityProcedure::DunnettT3 } else { proc_req };
    let sig_alpha = mult.effective_significance_alpha(confidence.alpha());
    let (title, details) = if exec_proc == MultiplicityProcedure::Scheffe {
        (
            "Multiple Comparisons (Yuen Trimmed-Mean Scheff\u{00e9})",
            crate::posthoc::eval_scheffe_contrast_entries(
                &entries,
                1,
                inputs.len(),
                sig_alpha,
                confidence.alpha(),
                mult.report_confidence_intervals,
            )?,
        )
    } else {
        let tab_title = if mapped_to_t3 {
            "Multiple Comparisons (Yuen Trimmed-Mean Dunnett's T3 Fallback)"
        } else {
            "Multiple Comparisons (Yuen Trimmed-Mean t-Tests)"
        };
        (tab_title, compare_independent_contrast_family(&entries, exec_proc, sig_alpha, confidence.alpha(), mult.report_confidence_intervals)?)
    };
    let trim_pct = tr.trim_proportion * 100.0;
    let base_note = format!(
        "Pairwise Yuen (1974) trimmed-mean contrasts with Welch-type degrees of freedom (Wilcox 2017, §7.6; {trim_pct:.1}% trimmed per tail)."
    );
    let footnote = if mapped_to_t3 {
        let fallback_note = "Requested studentized-range / Dunnett post-hoc procedure is not defined for heteroscedastic Yuen trimmed-mean contrasts; mapped to Dunnett's T3 (Studentized maximum modulus) adjustment.";
        out.checklist.push(checklist_item(
            "Post-hoc multiplicity procedure",
            ChecklistStatus::Info,
            Some(String::from("Dunnett's T3 (SMM) fallback")),
            fallback_note,
        ));
        format!("{base_note} {fallback_note}")
    } else {
        format!("{base_note} Multiplicity adjustment applied as specified.")
    };
    push_pairwise_outputs_with_footnote(out, &details, "multiple-comparisons", title, p_fmt, confidence, Some(footnote));
    Ok(())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use curvebook_doc::{AnalysisKind, AnalysisSpec, OneWayAnovaSpec, PValueFormat, ResultSheet, SheetId};

    use super::append_welch_linear_trend;
    use curvebook_stats_core::multiplicity::GroupComparisonInput;

    fn trend(sds: &[f64]) -> (Option<f64>, Option<f64>) {
        let spec = AnalysisSpec::new(SheetId::new("res"), SheetId::new("data"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
        let mut out = ResultSheet::new(spec).unwrap();
        let inputs: Vec<GroupComparisonInput> = sds
            .iter()
            .enumerate()
            .map(|(i, &sd)| GroupComparisonInput { index: i, label: format!("G{i}"), n: 5.0, mean: 10.0 * i as f64, sd })
            .collect();
        append_welch_linear_trend(&mut out, &inputs, PValueFormat::default(), 0.05).unwrap();
        let get = |key: &str| out.scalars.iter().find(|s| s.key == key).map(|s| s.value);
        (get("Linear trend F"), get("Linear trend P"))
    }

    /// `CB-1102`: an overflowed group SD makes the Welch trend contrast's SE infinite (F = 0, P = 1)
    /// instead of being dropped (inflated F) or, when every SD overflows, read as zero (F = Inf, P = 0).
    #[test]
    fn welch_linear_trend_treats_overflowed_sd_as_infinite_variance() {
        let (f, p) = trend(&[1.0, 2.0, f64::INFINITY]);
        assert_eq!((f, p), (Some(0.0), Some(1.0)));
        let (f, p) = trend(&[f64::INFINITY, f64::INFINITY, f64::INFINITY]);
        assert_eq!((f, p), (Some(0.0), Some(1.0)));
        // A NaN SD propagates: neither statistic is reported as a finite number.
        assert_eq!(trend(&[f64::NAN, 1.0, 2.0]), (None, None));
        // Finite SDs still give a finite, significant trend for means 0, 10, 20.
        let (f, p) = trend(&[1.0, 2.0, 3.0]);
        assert!(f.unwrap() > 100.0 && p.unwrap() < 1e-3, "f={f:?}, p={p:?}");
    }
}
