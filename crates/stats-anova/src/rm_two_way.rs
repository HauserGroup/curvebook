//! Repeated-measures two-way ANOVA with per-term sphericity estimates and corrected *p* values.
//!
//! References:
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum.
//! - Mauchly, J. W. (1940). Significance test for sphericity of a normal *n*-variate distribution.
//!   *Annals of Mathematical Statistics* 11(2):204–209. doi:10.1214/aoms/1177731915
//! - Greenhouse, S. W., & Geisser, S. (1959). On methods in the analysis of profile data.
//!   *Psychometrika* 24(2):95–112. doi:10.1007/BF02289823
//! - Huynh, H., & Feldt, L. S. (1976). Estimation of the Box correction for degrees of freedom from
//!   sample data in randomized block and split-plot designs. *Journal of Educational Statistics*
//!   1(1):69–82. doi:10.3102/10769986001001069
//! - Lecoutre, B. (1991). A correction for the epsilon-tilde approximate test in repeated measures
//!   designs with two or more independent groups. *Journal of Educational Statistics*
//!   16(4):371–372. doi:10.3102/10769986016004371

use curvebook_doc::{RepeatedMeasuresDesign, SumOfSquaresType};
use curvebook_math::dist::f_sf;
use curvebook_math::sum::NeumaierSum;

use crate::effect_sizes::{
    clamp_ss_roundoff, constant_response, f_ratio_p, partial_eta_squared, pow2_scale_exp, scale_pow2, settled_constant_blocks,
};
use crate::one_way::{compute_sphericity_from_cov_contrast, helmert_contrast_matrix, kronecker_dense, pooled_within_group_cov, unit_row_vector};
use crate::results::{
    FactorialAnovaResult, FactorialAnovaTerm, RmSphericityCorrection, RmThreeWayAnovaResult, RmTwoWayAnovaResult, RmTwoWaySphericities,
    SphericityResult,
};
use curvebook_stats_core::error::StatsError;

pub(crate) fn apply_rm_sphericity_p(
    f_val: f64,
    df_num: f64,
    df_den: f64,
    sph: Option<&SphericityResult>,
    correction: RmSphericityCorrection,
) -> Result<f64, StatsError> {
    let eps = match (correction, sph) {
        (RmSphericityCorrection::None, _) | (_, None) => 1.0,
        (RmSphericityCorrection::GreenhouseGeisser, Some(s)) => s.greenhouse_geisser_eps,
        (RmSphericityCorrection::HuynhFeldt, Some(s)) => s.huynh_feldt_eps,
    };
    let adj_df1 = (df_num * eps).max(1e-12);
    let adj_df2 = (df_den * eps).max(1e-12);
    Ok(f_sf(f_val, adj_df1, adj_df2)?)
}

pub(crate) fn compute_rm_two_way_sphericities(
    subject_data: &[Vec<Vec<f64>>],
    a: usize,
    b: usize,
    rm_design: RepeatedMeasuresDesign,
) -> Result<RmTwoWaySphericities, StatsError> {
    let s_count = subject_data.len();
    let sf = s_count as f64;
    let af = a as f64;
    let bf = b as f64;
    match rm_design {
        RepeatedMeasuresDesign::BothFactorsMatched => {
            let mut y_flat = Vec::with_capacity(s_count);
            for mat in subject_data {
                let mut row = Vec::with_capacity(a * b);
                for r_vec in mat {
                    row.extend_from_slice(r_vec);
                }
                y_flat.push(row);
            }
            let s_cov = pooled_within_group_cov(&[y_flat])?;
            let ha = helmert_contrast_matrix(a)?;
            let hb = helmert_contrast_matrix(b)?;
            let ua = unit_row_vector(a)?;
            let ub = unit_row_vector(b)?;
            let m_row = kronecker_dense(&ha, &ub)?;
            let m_col = kronecker_dense(&ua, &hb)?;
            let m_int = kronecker_dense(&ha, &hb)?;
            let df_e = sf - 1.0;
            Ok(RmTwoWaySphericities {
                row: Some(compute_sphericity_from_cov_contrast(&s_cov, &m_row, df_e, sf, 1.0)?),
                column: Some(compute_sphericity_from_cov_contrast(&s_cov, &m_col, df_e, sf, 1.0)?),
                interaction: Some(compute_sphericity_from_cov_contrast(&s_cov, &m_int, df_e, sf, 1.0)?),
            })
        }
        RepeatedMeasuresDesign::ColumnFactorMatched => {
            let mut groups = vec![Vec::with_capacity(s_count); a];
            for mat in subject_data {
                for i in 0..a {
                    groups[i].push(mat[i].clone());
                }
            }
            let s_pool = pooled_within_group_cov(&groups)?;
            let m_col = helmert_contrast_matrix(b)?;
            let n_subj = af * sf;
            let df_e = n_subj - af;
            let sph_col = compute_sphericity_from_cov_contrast(&s_pool, &m_col, df_e, n_subj, af)?;
            Ok(RmTwoWaySphericities { row: None, column: Some(sph_col), interaction: None })
        }
        RepeatedMeasuresDesign::RowFactorMatched => {
            let mut groups = vec![Vec::with_capacity(s_count); b];
            for mat in subject_data {
                for j in 0..b {
                    let mut vec_subj = Vec::with_capacity(a);
                    for r_vec in mat.iter().take(a) {
                        vec_subj.push(r_vec[j]);
                    }
                    groups[j].push(vec_subj);
                }
            }
            let s_pool = pooled_within_group_cov(&groups)?;
            let m_row = helmert_contrast_matrix(a)?;
            let n_subj = bf * sf;
            let df_e = n_subj - bf;
            let sph_row = compute_sphericity_from_cov_contrast(&s_pool, &m_row, df_e, n_subj, bf)?;
            Ok(RmTwoWaySphericities { row: Some(sph_row), column: None, interaction: None })
        }
        RepeatedMeasuresDesign::None => Ok(RmTwoWaySphericities::default()),
    }
}

#[derive(Debug, Clone)]
pub(crate) struct RmBalancedPostHocModel {
    pub(crate) design: RepeatedMeasuresDesign,
    pub(crate) s_count: usize,
    pub(crate) a_count: usize,
    pub(crate) b_count: usize,
    pub(crate) group_counts: Vec<usize>,
    pub(crate) row_means: Vec<f64>,
    pub(crate) col_means: Vec<f64>,
    pub(crate) cell_means: Vec<Vec<f64>>,
    pub(crate) err_a_ms: f64,
    pub(crate) err_a_df: f64,
    pub(crate) err_b_ms: f64,
    pub(crate) err_b_df: f64,
    pub(crate) err_ab_ms: f64,
    pub(crate) err_ab_df: f64,
    pub(crate) err_exp: i32,
    pub(crate) cell_samples: Vec<Vec<Vec<f64>>>,
}

/// Repeated-measures two-way ANOVA (`RowFactorMatched`, `ColumnFactorMatched`, or
/// `BothFactorsMatched`) on complete balanced subject blocks `subject_data[subject][row][col]`,
/// returning separate sphericity diagnostics for all within-subject factors and applying the
/// requested [`RmSphericityCorrection`] (`None`, `GreenhouseGeisser`, or `HuynhFeldt`) directly
/// to the *F*-test *p*-values.
///
/// - When `BothFactorsMatched`, sphericity matrices come from the Kronecker orthonormal Helmert
///   contrasts `H_A x u_B`, `u_A x H_B`, and `H_A x H_B` on the subject covariance matrix (`df_e = S - 1`).
/// - For split-plot designs (`ColumnFactorMatched` / `RowFactorMatched`), sphericity is computed from
///   the pooled within-group covariance matrix on `df_error = N - g` (Huynh & Feldt, 1976, p. 71)
///   and applied to both the within-subject main effect and the interaction term.
pub fn fit_rm_two_way_anova_with_sphericity(
    subject_data: &[Vec<Vec<f64>>],
    row_name: &str,
    col_name: &str,
    rm_design: RepeatedMeasuresDesign,
    correction: RmSphericityCorrection,
) -> Result<RmTwoWayAnovaResult, StatsError> {
    let (res, _) = fit_rm_two_way_anova_with_posthoc(subject_data, row_name, col_name, rm_design, correction, true)?;
    Ok(res)
}

pub(crate) fn fit_rm_two_way_anova_with_posthoc(
    subject_data: &[Vec<Vec<f64>>],
    row_name: &str,
    col_name: &str,
    rm_design: RepeatedMeasuresDesign,
    correction: RmSphericityCorrection,
    include_interaction: bool,
) -> Result<(RmTwoWayAnovaResult, RmBalancedPostHocModel), StatsError> {
    let settled = settled_constant_blocks(subject_data);
    let subject_data = settled.as_ref();
    let s_count = subject_data.len();
    if s_count < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "RM two-way subjects", required: 2, actual: s_count });
    }
    let a = subject_data[0].len();
    let b = subject_data[0].first().map_or(0, Vec::len);
    if a < 2 || b < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "RM two-way factor levels", required: 2, actual: a.min(b) });
    }
    let af = a as f64;
    let bf = b as f64;
    let sf = s_count as f64;
    let total_n = s_count * a * b;

    let mut grand_sum = NeumaierSum::new();
    let mut cell_means = vec![vec![0.0_f64; b]; a];
    let mut row_means = vec![0.0_f64; a];
    let mut col_means = vec![0.0_f64; b];
    let mut subj_means = vec![0.0_f64; s_count];
    let mut subj_row_means = vec![vec![0.0_f64; a]; s_count];
    let mut subj_col_means = vec![vec![0.0_f64; b]; s_count];
    let mut data_max_abs = 0.0_f64;

    for (s, mat) in subject_data.iter().enumerate() {
        if mat.len() != a {
            return Err(StatsError::DimensionMismatch { expected: a, actual: mat.len() });
        }
        let mut s_acc = NeumaierSum::new();
        for (i, r_vec) in mat.iter().enumerate() {
            if r_vec.len() != b {
                return Err(StatsError::DimensionMismatch { expected: b, actual: r_vec.len() });
            }
            for (j, &v) in r_vec.iter().enumerate() {
                if !v.is_finite() {
                    return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "y", value: v }));
                }
                data_max_abs = data_max_abs.max(v.abs());
                grand_sum.add(v);
                s_acc.add(v);
                cell_means[i][j] += v / sf;
                row_means[i] += v / (sf * bf);
                col_means[j] += v / (sf * af);
                subj_row_means[s][i] += v / bf;
                subj_col_means[s][j] += v / af;
            }
        }
        subj_means[s] = s_acc.total() / (af * bf);
    }
    let gm = grand_sum.total() / (total_n as f64);
    let mut max_dev = 0.0_f64;
    for mat in subject_data {
        for r_vec in mat {
            for &v in r_vec {
                max_dev = max_dev.max((v - gm).abs());
            }
        }
    }
    let exp = pow2_scale_exp(max_dev);
    let scaled_max_abs = scale_pow2(data_max_abs, -exp);
    let unscale_ss = |v: f64| scale_pow2(scale_pow2(v, exp), exp);

    let ss_a = clamp_ss_roundoff(row_means.iter().map(|&m| sf * bf * scale_pow2(m - gm, -exp).powi(2)).sum(), scaled_max_abs, total_n);
    let ss_b = clamp_ss_roundoff(col_means.iter().map(|&m| sf * af * scale_pow2(m - gm, -exp).powi(2)).sum(), scaled_max_abs, total_n);
    let mut ss_ab = 0.0_f64;
    for i in 0..a {
        for j in 0..b {
            let eff = scale_pow2(cell_means[i][j] - row_means[i] - col_means[j] + gm, -exp);
            ss_ab += sf * eff * eff;
        }
    }
    let ss_ab = clamp_ss_roundoff(ss_ab, scaled_max_abs, total_n);
    let ss_s = clamp_ss_roundoff(subj_means.iter().map(|&m| af * bf * scale_pow2(m - gm, -exp).powi(2)).sum(), scaled_max_abs, total_n);
    let mut ss_sa = 0.0_f64;
    let mut ss_sb = 0.0_f64;
    let mut ss_sab = 0.0_f64;
    for s in 0..s_count {
        for i in 0..a {
            let ea = scale_pow2(subj_row_means[s][i] - subj_means[s] - row_means[i] + gm, -exp);
            ss_sa += bf * ea * ea;
        }
        for j in 0..b {
            let eb = scale_pow2(subj_col_means[s][j] - subj_means[s] - col_means[j] + gm, -exp);
            ss_sb += af * eb * eb;
        }
        for i in 0..a {
            for j in 0..b {
                let e = scale_pow2(
                    subject_data[s][i][j] - subj_row_means[s][i] - subj_col_means[s][j] - cell_means[i][j]
                        + subj_means[s]
                        + row_means[i]
                        + col_means[j]
                        - gm,
                    -exp,
                );
                ss_sab += e * e;
            }
        }
    }
    let ss_sa = clamp_ss_roundoff(ss_sa, scaled_max_abs, total_n);
    let ss_sb = clamp_ss_roundoff(ss_sb, scaled_max_abs, total_n);
    let ss_sab = clamp_ss_roundoff(ss_sab, scaled_max_abs, total_n);

    let dfa = af - 1.0;
    let dfb = bf - 1.0;
    let dfab = dfa * dfb;
    let ss_total = ss_a + ss_b + ss_ab + ss_s + ss_sa + ss_sb + ss_sab;

    let sphericities = compute_rm_two_way_sphericities(subject_data, a, b, rm_design)?;
    let (err_a_ss, err_a_df, err_b_ss, err_b_df, err_ab_ss, err_ab_df, term_sphs) = match rm_design {
        RepeatedMeasuresDesign::BothFactorsMatched => {
            let (e_ab_ss, e_ab_df) = if include_interaction { (ss_sab, (sf - 1.0) * dfab) } else { (ss_sab + ss_ab, sf * dfab) };
            (
                ss_sa,
                (sf - 1.0) * dfa,
                ss_sb,
                (sf - 1.0) * dfb,
                e_ab_ss,
                e_ab_df,
                [sphericities.row.as_ref(), sphericities.column.as_ref(), sphericities.interaction.as_ref()],
            )
        }
        RepeatedMeasuresDesign::ColumnFactorMatched => {
            let ss_subj_within_a = ss_s + ss_sa;
            let df_subj_within_a = af * (sf - 1.0);
            let ss_err_within = if include_interaction { ss_sb + ss_sab } else { ss_sb + ss_sab + ss_ab };
            let df_err_within = if include_interaction { af * (sf - 1.0) * dfb } else { (af * sf - 1.0) * dfb };
            (
                ss_subj_within_a,
                df_subj_within_a,
                ss_err_within,
                df_err_within,
                ss_err_within,
                df_err_within,
                [None, sphericities.column.as_ref(), sphericities.column.as_ref()],
            )
        }
        RepeatedMeasuresDesign::RowFactorMatched => {
            let ss_subj_within_b = ss_s + ss_sb;
            let df_subj_within_b = bf * (sf - 1.0);
            let ss_err_within = if include_interaction { ss_sa + ss_sab } else { ss_sa + ss_sab + ss_ab };
            let df_err_within = if include_interaction { bf * (sf - 1.0) * dfa } else { (bf * sf - 1.0) * dfa };
            (
                ss_err_within,
                df_err_within,
                ss_subj_within_b,
                df_subj_within_b,
                ss_err_within,
                df_err_within,
                [sphericities.row.as_ref(), None, sphericities.row.as_ref()],
            )
        }
        RepeatedMeasuresDesign::None => {
            let df_res = if include_interaction { (total_n as f64) - af * bf } else { (total_n as f64) - af - bf + 1.0 };
            let ss_res = if include_interaction { ss_s + ss_sa + ss_sb + ss_sab } else { ss_s + ss_sa + ss_sb + ss_sab + ss_ab };
            (ss_res, df_res, ss_res, df_res, ss_res, df_res, [None, None, None])
        }
    };

    let make_term =
        |name: String, ss: f64, df: f64, e_ss: f64, e_df: f64, sph_opt: Option<&SphericityResult>| -> Result<FactorialAnovaTerm, StatsError> {
            let ms = ss / df.max(1.0);
            let ms_e = e_ss / e_df.max(1.0);
            let (f, _) = f_ratio_p(ms, ms_e, df.max(1.0), e_df.max(1.0))?;
            let p = apply_rm_sphericity_p(f, df.max(1.0), e_df.max(1.0), sph_opt, correction)?;
            Ok(FactorialAnovaTerm {
                name,
                ss: unscale_ss(ss),
                df,
                ms: unscale_ss(ms),
                f_statistic: Some(f),
                p_value: Some(p),
                den_df: Some(e_df),
                partial_eta_squared: partial_eta_squared(ss, e_ss, ss_total),
                partial_eta_squared_ci: None,
                eta_squared: (ss_total > 0.0).then_some(ss / ss_total),
            })
        };

    let mut terms = vec![
        make_term(row_name.to_owned(), ss_a, dfa, err_a_ss, err_a_df, term_sphs[0])?,
        make_term(col_name.to_owned(), ss_b, dfb, err_b_ss, err_b_df, term_sphs[1])?,
    ];
    if include_interaction {
        terms.push(make_term(format!("{row_name} × {col_name}"), ss_ab, dfab, err_ab_ss, err_ab_df, term_sphs[2])?);
    }

    let make_stratum =
        |name: String, ss: f64, df: f64| crate::results::FactorialErrorStratum { name, ss: unscale_ss(ss), df, ms: unscale_ss(ss / df.max(1.0)) };
    let error_strata = match rm_design {
        RepeatedMeasuresDesign::ColumnFactorMatched => vec![
            make_stratum(format!("Subjects ({row_name})"), err_a_ss, err_a_df),
            make_stratum(format!("Residual ({col_name} × Subjects)"), err_b_ss, err_b_df),
        ],
        RepeatedMeasuresDesign::RowFactorMatched => vec![
            make_stratum(format!("Subjects ({col_name})"), err_b_ss, err_b_df),
            make_stratum(format!("Residual ({row_name} × Subjects)"), err_a_ss, err_a_df),
        ],
        RepeatedMeasuresDesign::BothFactorsMatched => vec![
            make_stratum(String::from("Subjects"), ss_s, sf - 1.0),
            make_stratum(format!("{row_name} × Subjects"), err_a_ss, err_a_df),
            make_stratum(format!("{col_name} × Subjects"), err_b_ss, err_b_df),
            make_stratum(format!("Residual ({row_name} × {col_name} × Subjects)"), err_ab_ss, err_ab_df),
        ],
        RepeatedMeasuresDesign::None => Vec::new(),
    };

    let df_resid = err_ab_df;
    let ms_resid = unscale_ss(err_ab_ss / df_resid.max(1.0));
    let anova = FactorialAnovaResult {
        terms,
        ss_residual: unscale_ss(err_ab_ss),
        df_residual: df_resid,
        ms_residual: ms_resid,
        error_strata,
        ss_total: unscale_ss(ss_total),
        df_total: (total_n - 1) as f64,
        total_n,
        unbalanced: false,
        ss_type: SumOfSquaresType::TypeIII,
    };
    let rm_res = RmTwoWayAnovaResult { anova, design: rm_design, sphericities, correction, term_error_dfs: [err_a_df, err_b_df, err_ab_df] };
    let mut cell_samples = vec![vec![Vec::with_capacity(s_count); b]; a];
    for mat in subject_data {
        for (i, r_vec) in mat.iter().enumerate() {
            for (j, &v) in r_vec.iter().enumerate() {
                cell_samples[i][j].push(v);
            }
        }
    }
    let group_counts = match rm_design {
        RepeatedMeasuresDesign::ColumnFactorMatched => vec![s_count; a],
        RepeatedMeasuresDesign::RowFactorMatched => vec![s_count; b],
        RepeatedMeasuresDesign::BothFactorsMatched | RepeatedMeasuresDesign::None => vec![s_count],
    };
    let post_hoc = RmBalancedPostHocModel {
        design: rm_design,
        s_count,
        a_count: a,
        b_count: b,
        group_counts,
        row_means,
        col_means,
        cell_means,
        err_a_ms: err_a_ss / err_a_df.max(1.0),
        err_a_df,
        err_b_ms: err_b_ss / err_b_df.max(1.0),
        err_b_df,
        err_ab_ms: err_ab_ss / df_resid.max(1.0),
        err_ab_df,
        err_exp: exp,
        cell_samples,
    };
    Ok((rm_res, post_hoc))
}

struct SplitPlotStats {
    g_count: usize,
    w_count: usize,
    n_total: usize,
    total_n: usize,
    data_max_abs: f64,
    group_counts: Vec<usize>,
    subj_means: Vec<Vec<f64>>,
    cell_means_gw: Vec<Vec<f64>>,
    grp_means: Vec<f64>,
    grand_wt: f64,
    wt_w_means: Vec<f64>,
    unw_w_means: Vec<f64>,
    unw_grand: f64,
}

fn validate_and_summarize_split_plot(groups: &[Vec<Vec<f64>>]) -> Result<SplitPlotStats, StatsError> {
    let g_count = groups.len();
    if g_count < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "RM two-way factor levels", required: 2, actual: g_count });
    }
    let w_count = groups.iter().find_map(|g| g.first().map(Vec::len)).unwrap_or(0);
    if w_count < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "RM two-way factor levels", required: 2, actual: w_count });
    }
    let mut group_counts = Vec::with_capacity(g_count);
    let mut n_total = 0_usize;
    let mut data_max_abs = 0.0_f64;
    let mut subj_means = Vec::with_capacity(g_count);
    let mut cell_means_gw: Vec<Vec<f64>> = Vec::with_capacity(g_count);
    let mut grp_means = Vec::with_capacity(g_count);
    let mut grand_sum = NeumaierSum::new();
    let wf = w_count as f64;

    for grp in groups {
        let n_g = grp.len();
        if n_g == 0 {
            return Err(StatsError::InsufficientSampleSize { context: "RM split-plot group subjects", required: 1, actual: 0 });
        }
        group_counts.push(n_g);
        n_total += n_g;
        let ng_f = n_g as f64;
        let mut s_means = Vec::with_capacity(n_g);
        let mut c_sums = vec![NeumaierSum::new(); w_count];
        let mut g_sum = NeumaierSum::new();
        for subj in grp {
            if subj.len() != w_count {
                return Err(StatsError::DimensionMismatch { expected: w_count, actual: subj.len() });
            }
            let mut s_sum = NeumaierSum::new();
            for (w, &v) in subj.iter().enumerate() {
                if !v.is_finite() {
                    return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "y", value: v }));
                }
                data_max_abs = data_max_abs.max(v.abs());
                s_sum.add(v);
                c_sums[w].add(v);
                g_sum.add(v);
                grand_sum.add(v);
            }
            s_means.push(s_sum.total() / wf);
        }
        subj_means.push(s_means);
        cell_means_gw.push(c_sums.into_iter().map(|s| s.total() / ng_f).collect());
        grp_means.push(g_sum.total() / (ng_f * wf));
    }
    if n_total <= g_count {
        return Err(StatsError::InsufficientSampleSize { context: "RM two-way subjects", required: g_count + 1, actual: n_total });
    }
    let total_n = n_total * w_count;
    let nf = n_total as f64;
    let gf = g_count as f64;
    let grand_wt = grand_sum.total() / (total_n as f64);
    let mut wt_w_means = vec![0.0_f64; w_count];
    let mut unw_w_means = vec![0.0_f64; w_count];
    for w in 0..w_count {
        let mut wt_acc = NeumaierSum::new();
        let mut unw_acc = NeumaierSum::new();
        for g in 0..g_count {
            wt_acc.add((group_counts[g] as f64) * cell_means_gw[g][w]);
            unw_acc.add(cell_means_gw[g][w]);
        }
        wt_w_means[w] = wt_acc.total() / nf;
        unw_w_means[w] = unw_acc.total() / gf;
    }
    let unw_grand = unw_w_means.iter().sum::<f64>() / wf;
    Ok(SplitPlotStats {
        g_count,
        w_count,
        n_total,
        total_n,
        data_max_abs,
        group_counts,
        subj_means,
        cell_means_gw,
        grp_means,
        grand_wt,
        wt_w_means,
        unw_w_means,
        unw_grand,
    })
}

fn compute_split_plot_sphericity(
    groups: &[Vec<Vec<f64>>],
    stats: &SplitPlotStats,
    include_interaction: bool,
) -> Result<SphericityResult, StatsError> {
    let m_w = helmert_contrast_matrix(stats.w_count)?;
    if include_interaction {
        let s_pool = pooled_within_group_cov(groups)?;
        let n_subj = stats.n_total as f64;
        let g_f = stats.g_count as f64;
        compute_sphericity_from_cov_contrast(&s_pool, &m_w, n_subj - g_f, n_subj, g_f)
    } else {
        let all_subjs: Vec<Vec<f64>> = groups.iter().flat_map(|g| g.iter().cloned()).collect();
        let s_pool = pooled_within_group_cov(&[all_subjs])?;
        let n_subj = stats.n_total as f64;
        compute_sphericity_from_cov_contrast(&s_pool, &m_w, n_subj - 1.0, n_subj, 1.0)
    }
}

fn build_split_plot_posthoc(
    groups: &[Vec<Vec<f64>>],
    stats: &SplitPlotStats,
    rm_design: RepeatedMeasuresDesign,
    err_subj: (f64, f64),
    err_w: (f64, f64),
    err_exp: i32,
) -> RmBalancedPostHocModel {
    let (ms_subj, df_subj) = err_subj;
    let (ms_err_w, df_err_w) = err_w;
    let g_count = stats.g_count;
    let w_count = stats.w_count;
    let s_count = stats.group_counts.first().copied().unwrap_or(0);
    if rm_design == RepeatedMeasuresDesign::ColumnFactorMatched {
        let mut cell_samples = vec![vec![Vec::new(); w_count]; g_count];
        for (g, grp) in groups.iter().enumerate() {
            for w in 0..w_count {
                cell_samples[g][w] = grp.iter().map(|subj| subj[w]).collect();
            }
        }
        RmBalancedPostHocModel {
            design: rm_design,
            s_count,
            a_count: g_count,
            b_count: w_count,
            group_counts: stats.group_counts.clone(),
            row_means: stats.grp_means.clone(),
            col_means: stats.unw_w_means.clone(),
            cell_means: stats.cell_means_gw.clone(),
            err_a_ms: ms_subj,
            err_a_df: df_subj,
            err_b_ms: ms_err_w,
            err_b_df: df_err_w,
            err_ab_ms: ms_err_w,
            err_ab_df: df_err_w,
            err_exp,
            cell_samples,
        }
    } else {
        let mut cell_means = vec![vec![0.0_f64; g_count]; w_count];
        let mut cell_samples = vec![vec![Vec::new(); g_count]; w_count];
        for (g, grp) in groups.iter().enumerate() {
            for w in 0..w_count {
                cell_means[w][g] = stats.cell_means_gw[g][w];
                cell_samples[w][g] = grp.iter().map(|subj| subj[w]).collect();
            }
        }
        RmBalancedPostHocModel {
            design: rm_design,
            s_count,
            a_count: w_count,
            b_count: g_count,
            group_counts: stats.group_counts.clone(),
            row_means: stats.unw_w_means.clone(),
            col_means: stats.grp_means.clone(),
            cell_means,
            err_a_ms: ms_err_w,
            err_a_df: df_err_w,
            err_b_ms: ms_subj,
            err_b_df: df_subj,
            err_ab_ms: ms_err_w,
            err_ab_df: df_err_w,
            err_exp,
            cell_samples,
        }
    }
}

/// Split-plot repeated-measures two-way ANOVA (`RowFactorMatched` or `ColumnFactorMatched`) on
/// complete within-subject observations with arbitrary between-subject group sizes
/// `groups[group][subject][within_level]`.
///
/// Implements exact classical Type III (unweighted marginal means scaled by harmonic mean group
/// size `n_h = G / sum(1/n_g)`) or Type I (sequential) sums of squares with separate
/// between-subject (`df = N - G`) and within-subject (`df = (N - G)(W - 1)`) error strata
/// (Maxwell, Delaney, & Kelley 2017, Ch. 12; Winer, Brown, & Michels 1991, §7.5), pooled
/// within-group covariance sphericity (Greenhouse & Geisser 1959; Huynh & Feldt 1976;
/// Lecoutre 1991), and optional additive (main-effects-only) reduction when
/// `include_interaction` is `false`.
pub fn fit_rm_two_way_split_plot_anova(
    groups: &[Vec<Vec<f64>>],
    factor_names: [&str; 2],
    rm_design: RepeatedMeasuresDesign,
    ss_type: SumOfSquaresType,
    include_interaction: bool,
    correction: RmSphericityCorrection,
) -> Result<RmTwoWayAnovaResult, StatsError> {
    let (res, _) = fit_rm_two_way_split_plot_with_posthoc(groups, factor_names, rm_design, ss_type, include_interaction, correction)?;
    Ok(res)
}

pub(crate) fn fit_rm_two_way_split_plot_with_posthoc(
    groups: &[Vec<Vec<f64>>],
    factor_names: [&str; 2],
    rm_design: RepeatedMeasuresDesign,
    ss_type: SumOfSquaresType,
    include_interaction: bool,
    correction: RmSphericityCorrection,
) -> Result<(RmTwoWayAnovaResult, RmBalancedPostHocModel), StatsError> {
    if !matches!(rm_design, RepeatedMeasuresDesign::RowFactorMatched | RepeatedMeasuresDesign::ColumnFactorMatched) {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "split-plot repeated-measures design (RowFactorMatched or ColumnFactorMatched)",
        });
    }
    let settled = settled_constant_blocks(groups);
    let groups = settled.as_ref();
    let stats = validate_and_summarize_split_plot(groups)?;
    let gf = stats.g_count as f64;
    let wf = stats.w_count as f64;
    let nf = stats.n_total as f64;
    let df_between = gf - 1.0;
    let df_within = wf - 1.0;
    let df_inter = df_between * df_within;
    let df_subj = nf - gf;

    let max_dev = groups.iter().flatten().flatten().map(|&v| (v - stats.grand_wt).abs()).fold(0.0_f64, f64::max);
    let exp = pow2_scale_exp(max_dev);
    let scaled_max_abs = scale_pow2(stats.data_max_abs, -exp);
    let unscale_ss = |v: f64| scale_pow2(scale_pow2(v, exp), exp);

    let mut ss_between_raw = NeumaierSum::new();
    let mut ss_subj_raw = NeumaierSum::new();
    let mut ss_err_raw = NeumaierSum::new();
    let mut ss_inter_raw = NeumaierSum::new();
    let mut ss_total_raw = NeumaierSum::new();

    for (g, grp) in groups.iter().enumerate() {
        let ng_f = stats.group_counts[g] as f64;
        ss_between_raw.add(wf * ng_f * scale_pow2(stats.grp_means[g] - stats.grand_wt, -exp).powi(2));
        for (s, subj) in grp.iter().enumerate() {
            let sm = stats.subj_means[g][s];
            ss_subj_raw.add(wf * scale_pow2(sm - stats.grp_means[g], -exp).powi(2));
            for (w, &v) in subj.iter().enumerate() {
                let resid = scale_pow2(v - sm - stats.cell_means_gw[g][w] + stats.grp_means[g], -exp);
                ss_err_raw.add(resid * resid);
                ss_total_raw.add(scale_pow2(v - stats.grand_wt, -exp).powi(2));
            }
        }
        for w in 0..stats.w_count {
            let dev = scale_pow2((stats.cell_means_gw[g][w] - stats.grp_means[g]) - (stats.wt_w_means[w] - stats.grand_wt), -exp);
            ss_inter_raw.add(ng_f * dev * dev);
        }
    }

    let inv_n_sum: f64 = stats.group_counts.iter().map(|&n| 1.0 / (n as f64)).sum();
    let n_h = gf / inv_n_sum;
    let ss_within_t3_raw: f64 = gf * n_h * stats.unw_w_means.iter().map(|&m| scale_pow2(m - stats.unw_grand, -exp).powi(2)).sum::<f64>();
    let ss_within_wt_raw: f64 = nf * stats.wt_w_means.iter().map(|&m| scale_pow2(m - stats.grand_wt, -exp).powi(2)).sum::<f64>();

    let ss_between = clamp_ss_roundoff(ss_between_raw.total(), scaled_max_abs, stats.total_n);
    let ss_subj = clamp_ss_roundoff(ss_subj_raw.total(), scaled_max_abs, stats.total_n);
    let ss_err_w_full = clamp_ss_roundoff(ss_err_raw.total(), scaled_max_abs, stats.total_n);
    let ss_inter = clamp_ss_roundoff(ss_inter_raw.total(), scaled_max_abs, stats.total_n);
    let ss_total = clamp_ss_roundoff(ss_total_raw.total(), scaled_max_abs, stats.total_n);

    let (ss_within, err_w_ss, err_w_df) = if include_interaction {
        let ss_w = match ss_type {
            SumOfSquaresType::TypeIII => clamp_ss_roundoff(ss_within_t3_raw, scaled_max_abs, stats.total_n),
            SumOfSquaresType::TypeI => clamp_ss_roundoff(ss_within_wt_raw, scaled_max_abs, stats.total_n),
        };
        (ss_w, ss_err_w_full, df_subj * df_within)
    } else {
        (clamp_ss_roundoff(ss_within_wt_raw, scaled_max_abs, stats.total_n), ss_err_w_full + ss_inter, (nf - 1.0) * df_within)
    };

    let sph_w = compute_split_plot_sphericity(groups, &stats, include_interaction)?;
    let make_term =
        |name: String, ss: f64, df: f64, e_ss: f64, e_df: f64, sph: Option<&SphericityResult>| -> Result<FactorialAnovaTerm, StatsError> {
            let ms = ss / df.max(1.0);
            let ms_e = e_ss / e_df.max(1.0);
            let (f, _) = f_ratio_p(ms, ms_e, df.max(1.0), e_df.max(1.0))?;
            let p = apply_rm_sphericity_p(f, df.max(1.0), e_df.max(1.0), sph, correction)?;
            Ok(FactorialAnovaTerm {
                name,
                ss: unscale_ss(ss),
                df,
                ms: unscale_ss(ms),
                f_statistic: Some(f),
                p_value: Some(p),
                den_df: Some(e_df),
                partial_eta_squared: partial_eta_squared(ss, e_ss, ss_total),
                partial_eta_squared_ci: None,
                eta_squared: (ss_total > 0.0).then_some(ss / ss_total),
            })
        };

    let [row_name, col_name] = factor_names;
    let make_stratum =
        |name: String, ss: f64, df: f64| crate::results::FactorialErrorStratum { name, ss: unscale_ss(ss), df, ms: unscale_ss(ss / df.max(1.0)) };
    let error_strata = match rm_design {
        RepeatedMeasuresDesign::ColumnFactorMatched => vec![
            make_stratum(format!("Subjects ({row_name})"), ss_subj, df_subj),
            make_stratum(format!("Residual ({col_name} × Subjects)"), err_w_ss, err_w_df),
        ],
        RepeatedMeasuresDesign::RowFactorMatched => vec![
            make_stratum(format!("Subjects ({col_name})"), ss_subj, df_subj),
            make_stratum(format!("Residual ({row_name} × Subjects)"), err_w_ss, err_w_df),
        ],
        RepeatedMeasuresDesign::BothFactorsMatched | RepeatedMeasuresDesign::None => {
            vec![make_stratum(String::from("Residual"), err_w_ss, err_w_df)]
        }
    };
    let (mut terms, sphericities, term_error_dfs) = if rm_design == RepeatedMeasuresDesign::ColumnFactorMatched {
        (
            vec![
                make_term(row_name.to_owned(), ss_between, df_between, ss_subj, df_subj, None)?,
                make_term(col_name.to_owned(), ss_within, df_within, err_w_ss, err_w_df, Some(&sph_w))?,
            ],
            RmTwoWaySphericities { row: None, column: Some(sph_w.clone()), interaction: None },
            [df_subj, err_w_df, err_w_df],
        )
    } else {
        (
            vec![
                make_term(row_name.to_owned(), ss_within, df_within, err_w_ss, err_w_df, Some(&sph_w))?,
                make_term(col_name.to_owned(), ss_between, df_between, ss_subj, df_subj, None)?,
            ],
            RmTwoWaySphericities { row: Some(sph_w.clone()), column: None, interaction: None },
            [err_w_df, df_subj, err_w_df],
        )
    };
    if include_interaction {
        terms.push(make_term(format!("{row_name} × {col_name}"), ss_inter, df_inter, err_w_ss, err_w_df, Some(&sph_w))?);
    }

    let ms_subj_s = ss_subj / df_subj.max(1.0);
    let ms_err_w_s = err_w_ss / err_w_df.max(1.0);
    let ms_err_w = unscale_ss(ms_err_w_s);
    let unbalanced = stats.group_counts.iter().any(|&n| n != stats.group_counts[0]);
    let anova = FactorialAnovaResult {
        terms,
        ss_residual: unscale_ss(err_w_ss),
        df_residual: err_w_df,
        ms_residual: ms_err_w,
        error_strata,
        ss_total: unscale_ss(ss_total),
        df_total: (stats.total_n - 1) as f64,
        total_n: stats.total_n,
        unbalanced,
        ss_type,
    };
    let rm_res = RmTwoWayAnovaResult { anova, design: rm_design, sphericities, correction, term_error_dfs };
    let post_hoc = build_split_plot_posthoc(groups, &stats, rm_design, (ms_subj_s, df_subj), (ms_err_w_s, err_w_df), exp);
    Ok((rm_res, post_hoc))
}

fn compute_three_way_lattice_ss(
    subject_data: &[Vec<Vec<Vec<f64>>>],
    dims: [usize; 4],
    gm: f64,
    data_max_abs: f64,
    total_n: usize,
) -> ([f64; 16], i32) {
    let max_dev = subject_data.iter().flatten().flatten().flatten().map(|&v| (v - gm).abs()).fold(0.0_f64, f64::max);
    let exp = pow2_scale_exp(max_dev);
    let scaled_max_abs = scale_pow2(data_max_abs, -exp);
    let mut c_vals = [0.0_f64; 16];
    for (mask, c_slot) in c_vals.iter_mut().enumerate().skip(1) {
        let mut cell_count = 1_usize;
        let mut collapse_count = 1_usize;
        for (bit, &len) in dims.iter().enumerate() {
            if (mask & (1 << bit)) != 0 {
                cell_count *= len;
            } else {
                collapse_count *= len;
            }
        }
        let mut sums = vec![0.0_f64; cell_count];
        for (s, subj) in subject_data.iter().enumerate() {
            for (i, plane) in subj.iter().enumerate() {
                for (j, row) in plane.iter().enumerate() {
                    for (k, &v) in row.iter().enumerate() {
                        let coords = [s, i, j, k];
                        let mut flat = 0_usize;
                        for (bit, &coord) in coords.iter().enumerate() {
                            if (mask & (1 << bit)) != 0 {
                                flat = flat * dims[bit] + coord;
                            }
                        }
                        sums[flat] += scale_pow2(v - gm, -exp);
                    }
                }
            }
        }
        *c_slot = sums.iter().map(|&tot| tot * tot).sum::<f64>() / (collapse_count as f64);
    }

    let mut ss_mask = [0.0_f64; 16];
    for (mask, ss_slot) in ss_mask.iter_mut().enumerate().skip(1) {
        let mut acc = 0.0_f64;
        let pc_m = mask.count_ones();
        for (sub, &cv) in c_vals.iter().enumerate().take(mask + 1) {
            if (sub & mask) == sub {
                let sign = if (pc_m - sub.count_ones()).is_multiple_of(2) { 1.0 } else { -1.0 };
                acc += sign * cv;
            }
        }
        *ss_slot = clamp_ss_roundoff(acc, scaled_max_abs, total_n);
    }
    (ss_mask, exp)
}

fn increment_odometer(coords: &mut [usize], axes: &[usize], dims: [usize; 4]) {
    for pos in (0..axes.len()).rev() {
        coords[pos] += 1;
        if coords[pos] < dims[axes[pos]] {
            break;
        }
        coords[pos] = 0;
    }
}

fn compute_three_way_sphericities(
    subject_data: &[Vec<Vec<Vec<f64>>>],
    dims: [usize; 4],
    bet_mask: usize,
    wth_mask: usize,
) -> Result<[Option<SphericityResult>; 16], StatsError> {
    let mut sph_by_wth: [Option<SphericityResult>; 16] = std::array::from_fn(|_| None);
    if wth_mask == 0 {
        return Ok(sph_by_wth);
    }
    let s_count = dims[0];
    let bet_axes: Vec<usize> = (1..=3).filter(|&bit| (bet_mask & (1 << bit)) != 0).collect();
    let wth_axes: Vec<usize> = (1..=3).filter(|&bit| (wth_mask & (1 << bit)) != 0).collect();
    let g_count: usize = bet_axes.iter().map(|&ax| dims[ax]).product::<usize>().max(1);
    let w_len: usize = wth_axes.iter().map(|&ax| dims[ax]).product();
    let mut groups: Vec<Vec<Vec<f64>>> = vec![Vec::with_capacity(s_count); g_count];

    let mut b_coords = vec![0_usize; bet_axes.len()];
    for grp in &mut groups {
        for s in 0..s_count {
            let mut vec_w = Vec::with_capacity(w_len);
            let mut w_coords = vec![0_usize; wth_axes.len()];
            for _ in 0..w_len {
                let mut idx4 = [s, 0, 0, 0];
                for (&ax, &val) in bet_axes.iter().zip(b_coords.iter()) {
                    idx4[ax] = val;
                }
                for (&ax, &val) in wth_axes.iter().zip(w_coords.iter()) {
                    idx4[ax] = val;
                }
                vec_w.push(subject_data[idx4[0]][idx4[1]][idx4[2]][idx4[3]]);
                increment_odometer(&mut w_coords, &wth_axes, dims);
            }
            grp.push(vec_w);
        }
        increment_odometer(&mut b_coords, &bet_axes, dims);
    }

    let s_pool = pooled_within_group_cov(&groups)?;
    let n_subj = (g_count * s_count) as f64;
    let g_f = g_count as f64;
    let df_e = n_subj - g_f;
    for (w_sub, sph_slot) in sph_by_wth.iter_mut().enumerate().skip(1) {
        if (w_sub & wth_mask) != w_sub {
            continue;
        }
        let mut m_opt: Option<curvebook_math::linalg::DenseMatrix> = None;
        for &ax in &wth_axes {
            let mat = if (w_sub & (1 << ax)) != 0 { helmert_contrast_matrix(dims[ax])? } else { unit_row_vector(dims[ax])? };
            m_opt = Some(match m_opt {
                None => mat,
                Some(prev) => kronecker_dense(&prev, &mat)?,
            });
        }
        if let Some(m_mat) = m_opt {
            *sph_slot = Some(compute_sphericity_from_cov_contrast(&s_pool, &m_mat, df_e, n_subj, g_f)?);
        }
    }
    Ok(sph_by_wth)
}

fn validate_three_way_subject_data(subject_data: &[Vec<Vec<Vec<f64>>>]) -> Result<([usize; 4], f64, f64, usize), StatsError> {
    let s_count = subject_data.len();
    if s_count < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "RM three-way subjects", required: 2, actual: s_count });
    }
    let a = subject_data[0].len();
    let b = subject_data[0].first().map_or(0, Vec::len);
    let c = subject_data[0].first().and_then(|v| v.first()).map_or(0, Vec::len);
    if a < 2 || b < 2 || c < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "RM three-way factor levels", required: 2, actual: a.min(b).min(c) });
    }
    let dims = [s_count, a, b, c];
    let total_n = s_count * a * b * c;
    let mut grand_sum = NeumaierSum::new();
    let mut data_max_abs = 0.0_f64;
    for subj in subject_data {
        if subj.len() != a {
            return Err(StatsError::DimensionMismatch { expected: a, actual: subj.len() });
        }
        for plane in subj {
            if plane.len() != b {
                return Err(StatsError::DimensionMismatch { expected: b, actual: plane.len() });
            }
            for row in plane {
                if row.len() != c {
                    return Err(StatsError::DimensionMismatch { expected: c, actual: row.len() });
                }
                for &v in row {
                    if !v.is_finite() {
                        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "y", value: v }));
                    }
                    data_max_abs = data_max_abs.max(v.abs());
                    grand_sum.add(v);
                }
            }
        }
    }
    Ok((dims, grand_sum.total() / (total_n as f64), data_max_abs, total_n))
}

#[derive(Debug, Clone)]
pub(crate) struct RmThreeWayPostHocModel {
    pub(crate) dims: [usize; 4],
    pub(crate) rm_factors: [bool; 3],
    pub(crate) cell_means: Vec<Vec<Vec<f64>>>,
    /// Per within-subject subset bitmask `u` in `0..8` (bit `f` corresponds to factor `f` in `0..3`;
    /// entries with `(u & wth_mask_3) == u` are populated): `(MS_u_scaled, df_u)` scaled by `2^(-2*err_exp)`.
    pub(crate) stratum_ms_df: [(f64, f64); 8],
    pub(crate) err_exp: i32,
    pub(crate) subject_data: Vec<Vec<Vec<Vec<f64>>>>,
}

/// Repeated-measures / mixed three-way ANOVA on complete balanced subject arrays
/// `subject_data[s][a][b][c]` supporting all 8 within/between factor combinations
/// (`rm_factors = [rm_a, rm_b, rm_c]`), with exact per-stratum Mauchly, Greenhouse–Geisser,
/// and Huynh–Feldt (Lecoutre 1991) sphericity diagnostics (Maxwell & Delaney 2004).
pub fn fit_rm_three_way_anova(
    subject_data: &[Vec<Vec<Vec<f64>>>],
    factor_names: [&str; 3],
    rm_factors: [bool; 3],
    correction: RmSphericityCorrection,
) -> Result<RmThreeWayAnovaResult, StatsError> {
    let (res, _) = fit_rm_three_way_anova_with_posthoc(subject_data, factor_names, rm_factors, correction)?;
    Ok(res)
}

pub(crate) fn fit_rm_three_way_anova_with_posthoc(
    subject_data: &[Vec<Vec<Vec<f64>>>],
    factor_names: [&str; 3],
    rm_factors: [bool; 3],
    correction: RmSphericityCorrection,
) -> Result<(RmThreeWayAnovaResult, RmThreeWayPostHocModel), StatsError> {
    let (dims, gm, data_max_abs, total_n) = validate_three_way_subject_data(subject_data)?;
    let [s_count, a, b, c] = dims;
    let settled;
    let subject_data = match constant_response(&subject_data.iter().flatten().flatten().flatten().copied().collect::<Vec<f64>>()) {
        Some(y) => {
            settled = vec![vec![vec![vec![y; c]; b]; a]; s_count];
            settled.as_slice()
        }
        None => subject_data,
    };
    let (ss_mask, exp) = compute_three_way_lattice_ss(subject_data, dims, gm, data_max_abs, total_n);
    let unscale_ss = |v: f64| scale_pow2(scale_pow2(v, exp), exp);
    let ss_total: f64 = ss_mask.iter().skip(1).sum();

    let mut bet_mask = 0_usize;
    let mut wth_mask = 0_usize;
    for (f_idx, &is_rm) in rm_factors.iter().enumerate() {
        let bit = 1_usize << (f_idx + 1);
        if is_rm {
            wth_mask |= bit;
        } else {
            bet_mask |= bit;
        }
    }

    let sph_by_wth = compute_three_way_sphericities(subject_data, dims, bet_mask, wth_mask)?;

    let effect_defs: [(usize, String); 7] = [
        (0b0010, factor_names[0].to_owned()),
        (0b0100, factor_names[1].to_owned()),
        (0b1000, factor_names[2].to_owned()),
        (0b0110, format!("{} × {}", factor_names[0], factor_names[1])),
        (0b1010, format!("{} × {}", factor_names[0], factor_names[2])),
        (0b1100, format!("{} × {}", factor_names[1], factor_names[2])),
        (0b1110, format!("{} × {} × {}", factor_names[0], factor_names[1], factor_names[2])),
    ];

    let bet_prod: f64 = (1..=3).filter(|&b_i| (bet_mask & (1 << b_i)) != 0).map(|b_i| dims[b_i] as f64).product::<f64>();
    let wth_mask_3 = wth_mask >> 1;
    let mut stratum_ms_df = [(0.0_f64, 1.0_f64); 8];
    let mut stratum_ss_df = [(0.0_f64, 1.0_f64); 8];
    for (u_mask, slot) in stratum_ms_df.iter_mut().enumerate() {
        if (u_mask & wth_mask_3) != u_mask {
            continue;
        }
        let e_wth = u_mask << 1;
        let mut e_ss = 0.0_f64;
        for u in 0..16_usize {
            if (u & bet_mask) == u {
                e_ss += ss_mask[1 | u | e_wth];
            }
        }
        let wth_df: f64 = (1..=3).filter(|&b_i| (e_wth & (1 << b_i)) != 0).map(|b_i| (dims[b_i] - 1) as f64).product();
        let e_df = bet_prod * ((s_count - 1) as f64) * wth_df;
        *slot = (e_ss / e_df.max(1.0), e_df.max(1.0));
        stratum_ss_df[u_mask] = (unscale_ss(e_ss), e_df);
    }

    let mut terms = Vec::with_capacity(7);
    let mut term_error_dfs = Vec::with_capacity(7);
    let mut term_error_ss = Vec::with_capacity(7);
    let mut term_sphericities = Vec::with_capacity(7);

    for (eff_mask, name) in effect_defs {
        let ss_eff = ss_mask[eff_mask];
        let df_eff: f64 = (1..=3).filter(|&b_i| (eff_mask & (1 << b_i)) != 0).map(|b_i| (dims[b_i] - 1) as f64).product();
        let e_wth = eff_mask & wth_mask;
        let mut e_ss = 0.0_f64;
        for u in 0..16_usize {
            if (u & bet_mask) == u {
                e_ss += ss_mask[1 | u | e_wth];
            }
        }
        let wth_df: f64 = (1..=3).filter(|&b_i| (e_wth & (1 << b_i)) != 0).map(|b_i| (dims[b_i] - 1) as f64).product();
        let e_df = bet_prod * ((s_count - 1) as f64) * wth_df;
        let sph_opt = if e_wth != 0 { sph_by_wth[e_wth].clone() } else { None };
        let ms = ss_eff / df_eff.max(1.0);
        let ms_e = e_ss / e_df.max(1.0);
        let (f_val, _) = f_ratio_p(ms, ms_e, df_eff.max(1.0), e_df.max(1.0))?;
        let p_val = apply_rm_sphericity_p(f_val, df_eff.max(1.0), e_df.max(1.0), sph_opt.as_ref(), correction)?;
        terms.push(FactorialAnovaTerm {
            name,
            ss: unscale_ss(ss_eff),
            df: df_eff,
            ms: unscale_ss(ms),
            f_statistic: Some(f_val),
            p_value: Some(p_val),
            den_df: Some(e_df),
            partial_eta_squared: partial_eta_squared(ss_eff, e_ss, ss_total),
            partial_eta_squared_ci: None,
            eta_squared: (ss_total > 0.0).then_some(ss_eff / ss_total),
        });
        term_error_dfs.push(e_df);
        term_error_ss.push(unscale_ss(e_ss));
        term_sphericities.push(sph_opt);
    }

    let mut cell_means = vec![vec![vec![0.0_f64; c]; b]; a];
    let inv_s = 1.0 / (s_count as f64);
    for ai in 0..a {
        for bi in 0..b {
            for ci in 0..c {
                let mut sum = NeumaierSum::new();
                for subj in subject_data {
                    sum.add(subj[ai][bi][ci]);
                }
                cell_means[ai][bi][ci] = sum.total() * inv_s;
            }
        }
    }

    let error_strata = if wth_mask_3 == 0 {
        Vec::new()
    } else {
        let bet_label = (0..3).filter(|&f| !rm_factors[f]).map(|f| factor_names[f]).collect::<Vec<_>>().join(" × ");
        let mut active_masks: Vec<usize> = (0..8_usize).filter(|&u| (u & wth_mask_3) == u).collect();
        active_masks.sort_by_key(|&u| (u.count_ones(), u));
        active_masks
            .into_iter()
            .map(|u_mask| {
                let (e_ss, e_df) = stratum_ss_df[u_mask];
                let name = if u_mask == 0 {
                    if bet_label.is_empty() { String::from("Subjects") } else { format!("Subjects ({bet_label})") }
                } else {
                    let wth_label = (0..3).filter(|&f| (u_mask & (1 << f)) != 0).map(|f| factor_names[f]).collect::<Vec<_>>().join(" × ");
                    if u_mask == wth_mask_3 { format!("Residual ({wth_label} × Subjects)") } else { format!("{wth_label} × Subjects") }
                };
                crate::results::FactorialErrorStratum { name, ss: e_ss, df: e_df, ms: e_ss / e_df.max(1.0) }
            })
            .collect()
    };

    let ss_resid = *term_error_ss.last().unwrap_or(&0.0);
    let df_resid = *term_error_dfs.last().unwrap_or(&1.0);
    let ms_resid = ss_resid / df_resid.max(1.0);
    let anova = FactorialAnovaResult {
        terms,
        ss_residual: ss_resid,
        df_residual: df_resid,
        ms_residual: ms_resid,
        error_strata,
        ss_total: unscale_ss(ss_total),
        df_total: (total_n - 1) as f64,
        total_n,
        unbalanced: false,
        ss_type: SumOfSquaresType::TypeIII,
    };

    let post_hoc = RmThreeWayPostHocModel { dims, rm_factors, cell_means, stratum_ms_df, err_exp: exp, subject_data: subject_data.to_vec() };
    Ok((RmThreeWayAnovaResult { anova, rm_factors, correction, term_error_dfs, term_error_ss, term_sphericities }, post_hoc))
}

/// Repeated-measures two-way ANOVA (`RowFactorMatched`, `ColumnFactorMatched`, or `BothFactorsMatched`)
/// on complete balanced subject blocks `subject_data[subject][row][col]`, returning uncorrected *p*-values
/// alongside the primary within-subject [`SphericityResult`].
///
/// See [`fit_rm_two_way_anova_with_sphericity`] for full per-factor (`row`, `column`, `interaction`)
/// sphericity results and applied Greenhouse–Geisser / Huynh–Feldt *p*-values.
pub fn fit_rm_two_way_anova(
    subject_data: &[Vec<Vec<f64>>],
    row_name: &str,
    col_name: &str,
    rm_design: RepeatedMeasuresDesign,
) -> Result<(FactorialAnovaResult, Option<SphericityResult>), StatsError> {
    let res = fit_rm_two_way_anova_with_sphericity(subject_data, row_name, col_name, rm_design, RmSphericityCorrection::None)?;
    let primary_sph = match rm_design {
        RepeatedMeasuresDesign::BothFactorsMatched | RepeatedMeasuresDesign::ColumnFactorMatched => res.sphericities.column,
        RepeatedMeasuresDesign::RowFactorMatched => res.sphericities.row,
        RepeatedMeasuresDesign::None => None,
    };
    Ok((res.anova, primary_sph))
}
