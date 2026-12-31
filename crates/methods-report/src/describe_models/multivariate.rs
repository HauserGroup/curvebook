//! Generalized linear model (GLM) and multivariate analysis narratives (PCA/PCR, correlation
//! matrix, clustering, and multiple imputation).

use std::fmt::Write as _;

use curvebook_doc::{
    ChecklistStatus, ClusterDirection, ClusterDistance, ClusterLinkage, CorrelationMethod, DataSheet, GlmDispersionMode, GlmFamily, GlmSpec,
    GlmWeightSpec, KMeansAlgorithm, MultivariateSpec, PcaRetentionRule, RegressionCiMethod, ResultCell, ResultSheet, RuntimePValueMethod,
    TableArchetype, VariableRole, WeightingScheme,
};

use super::{collect_formula_column_indices, nested_comparison_omitted_reason, tab_first_row_text};
use crate::{ReportBlock, TextRun, code, column_title_at, format_exact_float, passing_bablok_column_title, plain, push_code_list};

fn tab_has_footnote_matching(res: &ResultSheet, tab_id: &str, pred: impl Fn(&str) -> bool) -> bool {
    res.tabs.iter().find(|t| t.id == tab_id).is_some_and(|t| t.footnotes.iter().any(|f| pred(&f.to_ascii_lowercase())))
}

fn glm_aliased_predictors(res: &ResultSheet) -> Vec<String> {
    let mut aliased = Vec::new();
    for tab in &res.tabs {
        if !matches!(tab.id.as_str(), "glm-linear-params" | "glm-logistic-params" | "glm-poisson-params" | "glm-negbin-params") {
            continue;
        }
        for (idx, row) in tab.rows.iter().enumerate() {
            let is_aliased = row.iter().any(|c| matches!(c, ResultCell::Text(t) if t.eq_ignore_ascii_case("Aliased")));
            if is_aliased && let Some(lbl) = tab.row_labels.get(idx) {
                aliased.push(lbl.clone());
            }
        }
    }
    aliased
}

fn glm_nested_stat_is_omitted(s: &GlmSpec, res: &ResultSheet, nc_tab: &curvebook_doc::ResultTab) -> Option<&'static str> {
    if let Some(reason) = nested_comparison_omitted_reason(nc_tab) {
        return Some(reason);
    }
    let stat_non_finite = if s.family == GlmFamily::Linear {
        res.scalars.iter().any(|sc| sc.key == "Nested F" && sc.data_set_index.is_none() && !sc.value.is_finite())
            || nc_tab
                .row_labels
                .iter()
                .zip(&nc_tab.rows)
                .any(|(lbl, row)| lbl == "Extra-SS F" && !matches!(row.first(), Some(ResultCell::Number { value, .. }) if value.is_finite()))
    } else {
        res.scalars.iter().any(|sc| sc.key == "Nested LRT P" && sc.data_set_index.is_none() && !sc.value.is_finite())
            || nc_tab.row_labels.iter().zip(&nc_tab.rows).any(|(lbl, row)| {
                (lbl == "LRT chi-square" || lbl == "Quasi-F statistic")
                    && !matches!(row.first(), Some(ResultCell::Number { value, .. }) if value.is_finite())
            })
    };
    if stat_non_finite {
        if s.family == GlmFamily::Linear {
            Some("the full model had zero residual sum of squares or zero residual degrees of freedom")
        } else {
            Some("the nested comparison test statistic was not estimable")
        }
    } else {
        None
    }
}

fn append_glm_nested_comparison_runs(s: &GlmSpec, res: &ResultSheet, runs: &mut Vec<TextRun>) {
    if s.nested_comparison.is_none() {
        return;
    }
    let nc_tab = if res.is_computed_readable() { res.tabs.iter().find(|t| t.id == "glm-nested-comparison") } else { None };
    let is_quasi = (s.family == GlmFamily::Poisson && s.dispersion_mode == GlmDispersionMode::QuasiPoisson)
        || nc_tab.is_some_and(|t| {
            t.title.to_ascii_lowercase().contains("quasi") || t.row_labels.iter().any(|l| l.contains("QAICc") || l.contains("Quasi-F"))
        });
    let omitted_reason = nc_tab.and_then(|t| glm_nested_stat_is_omitted(s, res, t));
    if let Some(reason) = omitted_reason {
        let (test_lbl, ic_lbl) = if is_quasi {
            ("quasi-Poisson deviance Quasi-F test", "Delta QAICc")
        } else if s.family == GlmFamily::Linear {
            ("Extra-SS F-test", "Delta AICc")
        } else {
            ("likelihood-ratio deviance test", "Delta AICc")
        };
        runs.push(plain(format!(
            " Nested {test_lbl} against the reduced formula was omitted because {reason}; candidate models were compared via {ic_lbl} instead."
        )));
    } else if is_quasi {
        runs.push(plain(" Nested model comparison tested a reduced formula via the quasi-Poisson deviance Quasi-F test and Delta QAICc."));
    } else if s.family == GlmFamily::Linear {
        runs.push(plain(" Nested model comparison tested a reduced formula via the Extra-SS F-test and Delta AICc."));
    } else {
        runs.push(plain(" Nested model comparison tested a reduced formula via the likelihood-ratio deviance test and Delta AICc."));
    }
}

pub(crate) fn describe_glm(s: &GlmSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    let up_to_date = res.is_computed_readable();
    let nb_poisson_limit = s.family == GlmFamily::NegativeBinomial
        && up_to_date
        && (res.lookup_scalar("Poisson limit reached", None).is_some_and(|v| v == 1.0)
            || tab_has_footnote_matching(res, "glm-negbin-params", |fl| fl.contains("reached the poisson limit")));
    let logistic_separation = s.family == GlmFamily::Logistic
        && up_to_date
        && (tab_has_footnote_matching(res, "glm-logistic-params", |fl| fl.contains("separation") && !fl.contains("without separation"))
            || res.checklist.iter().any(|c| {
                c.status != ChecklistStatus::Info
                    && c.assumption.to_ascii_lowercase().contains("separation")
                    && c.explanation.to_ascii_lowercase().contains("separation")
                    && !c.explanation.to_ascii_lowercase().contains("without separation")
            }));
    let poisson_separation = s.family == GlmFamily::Poisson
        && up_to_date
        && tab_has_footnote_matching(res, "glm-poisson-params", |fl| fl.contains("separation") && !fl.contains("without separation"));
    let logistic_has_roc = !up_to_date || res.lookup_scalar("ROC AUC", None).is_some_and(f64::is_finite);

    let family_desc = match s.family {
        GlmFamily::Linear => {
            "ordinary least-squares multiple linear regression (with F-test, adjusted R^2, AICc, Durbin-Watson autocorrelation, and Cook's distance)"
        }
        GlmFamily::Logistic => {
            if logistic_has_roc {
                "multiple logistic regression via iteratively reweighted least squares (reporting log-odds beta, Wald z, odds ratios with CIs, McFadden/Nagelkerke/Tjur pseudo-R^2, Hosmer-Lemeshow goodness of fit, and ROC AUC)"
            } else {
                "multiple logistic regression via iteratively reweighted least squares (reporting log-odds beta, Wald z, odds ratios with CIs, McFadden/Nagelkerke/Tjur pseudo-R^2, and Hosmer-Lemeshow goodness of fit)"
            }
        }
        GlmFamily::Poisson if poisson_separation => {
            "log-link Poisson regression via iteratively reweighted least squares (reporting incidence rate ratios, deviance, AICc, and Pearson dispersion)"
        }
        GlmFamily::Poisson => {
            "log-link Poisson regression via iteratively reweighted least squares (reporting incidence rate ratios with CIs, deviance, AICc, and Pearson dispersion)"
        }
        GlmFamily::NegativeBinomial if nb_poisson_limit => {
            "log-link Negative Binomial (NB2) regression via alternating iteratively reweighted least squares and profile-likelihood dispersion estimation (reporting incidence rate ratios with CIs, deviance, AICc, and boundary-mixture Poisson-vs-NB likelihood ratio test)"
        }
        GlmFamily::NegativeBinomial => {
            "log-link Negative Binomial (NB2) regression via alternating iteratively reweighted least squares and profile-likelihood dispersion estimation (reporting theta with SE, incidence rate ratios with CIs, deviance, AICc, and boundary-mixture Poisson-vs-NB likelihood ratio test)"
        }
    };
    let (resp_lbl, pred_lbls): (String, Vec<String>) = match source_ds.map(|ds| &ds.archetype) {
        Some(TableArchetype::Xy(xy)) => {
            let eff_y = if let [sel] = res.analysis.selected_data_sets.as_slice()
                && s.response_column == 0
            {
                *sel
            } else {
                s.response_column
            };
            let x_title = xy.x_title.trim();
            let x_lbl = if x_title.is_empty() { String::from("X") } else { x_title.to_owned() };
            (column_title_at(source_ds, eff_y), vec![x_lbl])
        }
        _ => {
            let preds = if s.predictor_columns.is_empty()
                && let Some(formula) = &s.formula
            {
                collect_formula_column_indices(formula).into_iter().map(|c| column_title_at(source_ds, c)).collect()
            } else {
                s.predictor_columns.iter().map(|&c| column_title_at(source_ds, c)).collect()
            };
            (column_title_at(source_ds, s.response_column), preds)
        }
    };
    let vif_note = if s.compute_vif { " Predictor multicollinearity was evaluated using Variance Inflation Factors (VIF)." } else { "" };
    let mut runs = vec![plain("Multivariable modeling of response "), code(resp_lbl), plain(" on predictors (")];
    push_code_list(&mut runs, pred_lbls);
    runs.push(plain(format!(") used {family_desc}.{vif_note}")));
    if nb_poisson_limit {
        runs.push(plain(
            " No overdispersion was detected, so profile-likelihood estimation reached the Poisson limit (theta -> inf; SE(theta) omitted) and estimates match the Poisson GLM fallback.",
        ));
    }
    if logistic_separation {
        runs.push(plain(
            " Complete or quasi-complete separation was detected; unpenalized MLE did not converge, so a ridge-penalized safeguard was applied.",
        ));
    } else if poisson_separation {
        runs.push(plain(
            " Zero-count boundary separation caused singular Fisher information; standard errors, Wald statistics, P values, and confidence intervals were omitted.",
        ));
    } else if up_to_date && s.family != GlmFamily::Linear && res.lookup_scalar("Converged", None).is_some_and(|v| v == 0.0) {
        runs.push(plain(
            " IRLS estimation did not converge within the maximum iteration limit; parameter estimates and Wald inference may be unreliable.",
        ));
    }
    if up_to_date {
        let aliased = glm_aliased_predictors(res);
        if !aliased.is_empty() {
            runs.push(plain(" Rank-deficient / collinear predictor(s) were aliased and omitted from estimation ("));
            push_code_list(&mut runs, aliased);
            runs.push(plain(")."));
        } else if res.tabs.iter().any(|t| {
            matches!(t.id.as_str(), "glm-linear-params" | "glm-logistic-params" | "glm-poisson-params" | "glm-negbin-params")
                && t.footnotes.iter().any(|f| f.to_ascii_lowercase().contains("aliased"))
        }) {
            runs.push(plain(" Collinear predictor(s) were aliased and omitted from estimation due to rank deficiency."));
        }
    }
    match s.weights {
        GlmWeightSpec::None | GlmWeightSpec::Scheme(WeightingScheme::None) => {}
        GlmWeightSpec::Scheme(_) => runs.push(plain(" Weighted least squares (WLS) used analytical observation weighting.")),
        GlmWeightSpec::Column(col) => {
            runs.push(plain(" Weighted estimation used explicit observation weights from "));
            runs.push(code(column_title_at(source_ds, col)));
            runs.push(plain("."));
        }
    }
    match s.dispersion_mode {
        GlmDispersionMode::Canonical => {}
        GlmDispersionMode::QuasiPoisson if s.family == GlmFamily::Poisson => {
            runs.push(plain(" Overdispersion was adjusted using quasi-Poisson Pearson chi-square dispersion scaling (phi_hat = X^2 / df)."));
        }
        GlmDispersionMode::QuasiPoisson => {}
        GlmDispersionMode::RobustSandwich => {
            runs.push(plain(" Standard errors used Huber-White heteroscedasticity-consistent sandwich covariance."));
        }
    }
    if s.ci_method == RegressionCiMethod::ProfileLikelihood && !poisson_separation {
        if s.family == GlmFamily::Linear {
            runs.push(plain(" Parameter confidence intervals used Student-t intervals."));
        } else {
            let tab_id = match s.family {
                GlmFamily::Logistic => "glm-logistic-ratios",
                GlmFamily::NegativeBinomial => "glm-negbin-ratios",
                GlmFamily::Linear | GlmFamily::Poisson => "glm-poisson-ratios",
            };
            let tab_ci = if up_to_date { tab_first_row_text(res, tab_id, "CI method") } else { None };
            let used_profile = match tab_ci {
                Some("Profile likelihood") => true,
                Some("Wald") => false,
                _ => s.dispersion_mode != GlmDispersionMode::RobustSandwich && !logistic_separation,
            };
            if used_profile {
                runs.push(plain(" Parameter confidence intervals used Venzon-Moolgavkar profile likelihood."));
            } else {
                runs.push(plain(" Parameter confidence intervals used asymptotic Wald intervals."));
            }
        }
    }
    if s.formula.is_some() {
        runs.push(plain(" An explicit model formula specified intercept, interaction, or nonlinear predictor terms."));
    }
    append_glm_nested_comparison_runs(s, res, &mut runs);
    if s.family == GlmFamily::Logistic
        && let Some(cut) = s.classification_cutoff
    {
        runs.push(plain(format!(" Logistic classification used probability cutoff {}.", format_exact_float(cut))));
    }
    if s.emit_influence_diagnostics {
        runs.push(plain(" Row-level leverage (h_ii), Cook's D, DFBETAs, and residual diagnostics were emitted."));
    }
    vec![ReportBlock::Paragraph(runs)]
}

fn resolve_mi_effective_settings(res: &ResultSheet, requested_m: usize, requested_iters: usize) -> (usize, usize) {
    let scalar_m = res.lookup_scalar("Imputations (m)", None).filter(|v| v.is_finite() && *v >= 1.0).map(|v| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            v.round() as usize
        }
    });
    let scalar_iters = res.lookup_scalar("Max iterations", None).filter(|v| v.is_finite() && *v >= 1.0).map(|v| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            v.round() as usize
        }
    });
    if let (Some(m), Some(iters)) = (scalar_m, scalar_iters) {
        return (m, iters);
    }
    // Engine rejects out-of-range m/max_iters rather than silently clamping, so never fabricate
    // clamped values when scalars have not been recorded on the ResultSheet.
    (requested_m, requested_iters)
}

fn describe_pca_or_pcr(
    standardize: bool,
    parallel_analysis_seed: Option<u64>,
    pcr_outcome_column: Option<usize>,
    retention_rule: PcaRetentionRule,
    emit_extra_matrices: bool,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
) -> Vec<ReportBlock> {
    let up_to_date = res.is_computed_readable();
    let matrix_kind = if standardize { "standardized correlation matrix (z-scored variables)" } else { "unstandardized sample covariance matrix" };
    let kaiser_desc =
        if standardize { "the Kaiser criterion (eigenvalue >= 1)" } else { "the mean-eigenvalue Kaiser criterion (eigenvalue > trace(Cov) / p)" };
    let retained_opt = up_to_date.then(|| res.lookup_scalar("Retained PCs", None)).flatten().filter(|v| v.is_finite() && *v >= 1.0).map(|v| {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        {
            v.round() as usize
        }
    });
    let avail_pcs = up_to_date.then(|| res.tabs.iter().find(|t| t.id == "pca-eigenvalues").map(|t| t.rows.len())).flatten();
    let pa_note = match retention_rule {
        PcaRetentionRule::KaiserOrParallel => match parallel_analysis_seed {
            Some(seed) => {
                format!(" Component retention combined {kaiser_desc} with Horn's parallel analysis at the 95th percentile (RNG seed {seed}).")
            }
            None => format!(" Component retention was evaluated using {kaiser_desc}."),
        },
        PcaRetentionRule::EigenvalueCutoff(cut) => {
            format!(" Component retention kept all principal components with eigenvalue > {}.", format_exact_float(cut))
        }
        PcaRetentionRule::FixedCount(n) => {
            if let Some(actual) = retained_opt
                && actual < n
            {
                format!(" Component retention requested {n} principal component(s) and retained {actual} (clamped to available rank/sample size).")
            } else {
                format!(" Component retention kept the leading {n} principal component(s).")
            }
        }
        PcaRetentionRule::CumulativeVariancePercent(pct) => {
            format!(" Component retention kept the minimal prefix explaining >= {}% cumulative variance.", format_exact_float(pct))
        }
        PcaRetentionRule::SelectAll => {
            if let (Some(actual), Some(avail)) = (retained_opt, avail_pcs)
                && actual < avail
            {
                format!(
                    " Component retention requested all {avail} non-trivial principal components and retained {actual} (clamped to preserve regression degrees of freedom)."
                )
            } else {
                String::from(" All non-trivial principal components were retained.")
            }
        }
    };
    let pa_extra = if !matches!(retention_rule, PcaRetentionRule::KaiserOrParallel)
        && let Some(seed) = parallel_analysis_seed
    {
        format!(" Horn's parallel analysis 95th-percentile reference thresholds were additionally evaluated (RNG seed {seed}).")
    } else {
        String::new()
    };
    let extra_note = if emit_extra_matrices {
        if standardize {
            " Extended diagnostic matrices (standardized data, correlation matrix, squared cosines, and variable contributions) were emitted."
        } else {
            " Extended diagnostic matrices (centered data, covariance matrix, squared cosines, and variable contributions) were emitted."
        }
    } else {
        ""
    };
    let prose = if let Some(outcome_col) = pcr_outcome_column {
        let outcome_name = passing_bablok_column_title(source_ds, outcome_col);
        vec![
            plain(format!(
                "Principal component regression (PCR) decomposed the predictor {matrix_kind} across complete multivariate rows while strictly excluding outcome "
            )),
            code(&outcome_name),
            plain(format!(
                " (column {}) to prevent target leakage.{pa_note}{pa_extra}{extra_note} Retained orthogonal component scores were then regressed on ",
                outcome_col + 1
            )),
            code(outcome_name),
            plain(" by ordinary least squares and back-transformed onto the original predictor scale."),
        ]
    } else {
        vec![plain(format!(
            "Principal component analysis (PCA) decomposed the {matrix_kind} across complete multivariate rows.{pa_note}{pa_extra}{extra_note}"
        ))]
    };
    vec![ReportBlock::Paragraph(prose)]
}

struct ClusteringDescribeArgs {
    k_means_k: Option<usize>,
    distance: ClusterDistance,
    linkage: ClusterLinkage,
    k_sweep_max: Option<usize>,
    consensus_optimal_k: bool,
    kmeans_algorithm: KMeansAlgorithm,
    cluster_direction: ClusterDirection,
    cut_height: Option<f64>,
    emit_anova_tab: bool,
}

fn describe_clustering(args: ClusteringDescribeArgs, res: &ResultSheet) -> Vec<ReportBlock> {
    let ClusteringDescribeArgs {
        k_means_k,
        distance,
        linkage,
        k_sweep_max,
        consensus_optimal_k,
        kmeans_algorithm,
        cluster_direction,
        cut_height,
        emit_anova_tab,
    } = args;
    let up_to_date = res.is_computed_readable();
    let dist_desc = match distance {
        ClusterDistance::Euclidean => "Euclidean distance",
        ClusterDistance::Manhattan => "Manhattan (L1) distance",
        ClusterDistance::Pearson => "Pearson correlation dissimilarity (1 - r)",
        ClusterDistance::Cosine => "cosine dissimilarity (1 - cos)",
    };
    let link_desc = match linkage {
        ClusterLinkage::Ward => "Ward.D2 minimum-variance",
        ClusterLinkage::Complete => "complete (furthest-neighbor)",
        ClusterLinkage::Single => "single (nearest-neighbor)",
        ClusterLinkage::Upgma => "UPGMA (unweighted average)",
        ClusterLinkage::Wpgma => "WPGMA (weighted average)",
        ClusterLinkage::Centroid => "UPGMC centroid",
        ClusterLinkage::Median => "WPGMC median",
    };
    let achieved_k_max = up_to_date
        .then(|| {
            res.tabs.iter().find(|t| t.id == "kmeans-sweep-curve").and_then(|t| {
                t.rows
                    .iter()
                    .filter_map(|r| match r.first() {
                        Some(ResultCell::Number { value, .. }) if value.is_finite() && *value >= 1.0 =>
                        {
                            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                            Some(value.round() as usize)
                        }
                        _ => None,
                    })
                    .max()
            })
        })
        .flatten();
    let elbow_metric = if distance == ClusterDistance::Euclidean { "WCSS" } else { "within-cluster dissimilarity" };
    let sweep_desc = match (k_sweep_max, achieved_k_max) {
        (Some(req), Some(act)) if act < req => {
            format!("a candidate-k {elbow_metric} elbow and mean-silhouette sweep up to k = {act} (clamped from requested k_max = {req})")
        }
        (_, Some(act)) => format!("a candidate-k {elbow_metric} elbow and mean-silhouette sweep up to k = {act}"),
        (Some(req), None) => format!("a candidate-k {elbow_metric} elbow and mean-silhouette sweep up to k = {req}"),
        (None, None) => format!("a candidate-k {elbow_metric} elbow and mean-silhouette sweep (k >= 2)"),
    };
    let lloyd_fallback = distance != ClusterDistance::Euclidean && kmeans_algorithm != KMeansAlgorithm::Lloyd;
    let algo_note = if lloyd_fallback {
        " using Lloyd's algorithm (fallback from requested Euclidean-only algorithm for non-Euclidean dissimilarity)"
    } else {
        match kmeans_algorithm {
            KMeansAlgorithm::Lloyd => "",
            KMeansAlgorithm::HartiganWong => " using the Hartigan-Wong (1979) live-transfer algorithm",
            KMeansAlgorithm::MacQueen => " using the MacQueen (1967) incremental update algorithm",
        }
    };
    let kmeans_seed = if up_to_date {
        res.scalars.iter().find(|sc| sc.key == "KMeansSeed").map_or(curvebook_stats::multivariate::KMEANS_DEFAULT_SEED, |sc| {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                sc.value as u64
            }
        })
    } else {
        curvebook_stats::multivariate::KMEANS_DEFAULT_SEED
    };
    let consensus_ran = if up_to_date { res.tabs.iter().any(|t| t.id == "consensus-k-votes") } else { consensus_optimal_k };
    let anova_ran = if up_to_date { res.tabs.iter().any(|t| t.id == "kmeans-anova") } else { emit_anova_tab };

    let mode = match k_means_k {
        Some(k) => format!("with k-means++ partitioning{algo_note} (RNG seed = {kmeans_seed}) into k = {k} clusters alongside {sweep_desc}"),
        None if consensus_ran => format!(
            "with k-means++ partitioning{algo_note} (RNG seed = {kmeans_seed}) selecting the cluster count by 17-index consensus voting across {sweep_desc}"
        ),
        None => format!(
            "with k-means++ partitioning{algo_note} (RNG seed = {kmeans_seed}) selecting the cluster count maximizing mean silhouette across {sweep_desc}"
        ),
    };
    let mut extra = String::new();
    if consensus_optimal_k {
        if consensus_ran {
            let _ = write!(
                extra,
                " Optimal cluster count was evaluated by the 17-index consensus suite (including the Tibshirani et al. 2001 Gap statistic, RNG seed = {kmeans_seed})."
            );
        } else {
            extra.push_str(
                " The 17-index consensus optimal-k suite was requested but skipped because fewer than 4 complete observations or fewer than 2 candidate cluster counts were available.",
            );
        }
    }
    match cluster_direction {
        ClusterDirection::Rows => {}
        ClusterDirection::Columns => extra.push_str(
            " Hierarchical clustering operated on z-standardized variables (columns; mean 0, sample SD 1, constant variables centered to 0).",
        ),
        ClusterDirection::Both => extra.push_str(
            " Biclustering clustered rows (on raw variable scales) and columns (after z-standardizing each variable to mean 0 and sample SD 1, with constant variables centered to 0) independently.",
        ),
    }
    if let Some(h) = cut_height {
        let _ = write!(extra, " Dendrogram tree cut applied at height {}.", format_exact_float(h));
    }
    if emit_anova_tab {
        if anova_ran {
            extra.push_str(
                " A descriptive one-way ANOVA feature-separation summary tab across clusters was emitted (descriptive F and R^2 only; nominal P values omitted due to post-selection circularity).",
            );
        } else {
            extra.push_str(
                " The descriptive cluster feature-separation summary tab was skipped because fewer than 2 clusters or insufficient residual degrees of freedom were available.",
            );
        }
    }
    vec![ReportBlock::Paragraph(vec![plain(format!(
        "Unsupervised multivariate clustering was performed on complete observations using {dist_desc} and {link_desc} hierarchical agglomerative linkage (with cophenetic correlation), paired {mode}.{extra}"
    ))])]
}

pub(crate) fn describe_multivariate(s: &MultivariateSpec, res: &ResultSheet, source_ds: Option<&DataSheet>) -> Vec<ReportBlock> {
    match s {
        MultivariateSpec::Pca { standardize, parallel_analysis_seed, pcr_outcome_column, retention_rule, emit_extra_matrices } => {
            describe_pca_or_pcr(*standardize, *parallel_analysis_seed, *pcr_outcome_column, *retention_rule, *emit_extra_matrices, res, source_ds)
        }
        MultivariateSpec::CorrelationMatrix { spearman_rank, method } => {
            let resolved = CorrelationMethod::resolve(*spearman_rank, *method);
            let corr_kind = match resolved {
                CorrelationMethod::Pearson => "Pearson product-moment correlation (r)",
                CorrelationMethod::Spearman => "Spearman rank correlation (rho, using midranks for ties)",
                CorrelationMethod::KendallTauB => "Kendall's tau-b tie-adjusted rank correlation (Kendall 1938, 1945)",
            };
            let p_method_clause = if resolved == CorrelationMethod::Spearman {
                match res.runtime_p_value_method() {
                    Some(RuntimePValueMethod::ExactConditionalPermutation) => " (exact permutation P values)",
                    Some(RuntimePValueMethod::AsymptoticStudentT) => " (asymptotic Student-t P-value approximation)",
                    Some(RuntimePValueMethod::MixedExactAndAsymptotic) => {
                        " (exact permutation for small untied pairs and asymptotic Student-t approximation for larger or tied pairs)"
                    }
                    _ => "",
                }
            } else {
                ""
            };
            let conf_pct = format_exact_float(res.analysis.confidence_level.percent());
            let has_ci_tab = res.tabs.iter().any(|t| t.id == "corr-matrix-ci");
            let ci_clause = match resolved {
                CorrelationMethod::Pearson if has_ci_tab => format!(
                    " Marginal (unadjusted) {conf_pct}% confidence intervals were computed via Fisher's (1921) z-transform and omitted when n < 4 or |r| = 1."
                ),
                CorrelationMethod::Spearman if has_ci_tab => format!(
                    " Marginal (unadjusted) {conf_pct}% confidence intervals were computed via the Bonett-Wright (2000) variance-stabilized Fisher-z transform and omitted when n < 4 or |rho| = 1."
                ),
                CorrelationMethod::Pearson | CorrelationMethod::Spearman => String::new(),
                CorrelationMethod::KendallTauB => String::from(" Confidence intervals were not computed for Kendall's tau-b."),
            };
            let const_note = res
                .checklist
                .iter()
                .find(|c| c.assumption == "Pairwise sample sizes & multiplicity" && c.explanation.contains("undefined correlation"))
                .map(|c| format!(" {}", c.explanation))
                .unwrap_or_default();
            vec![ReportBlock::Paragraph(vec![plain(format!(
                "Pairwise associations were quantified via {corr_kind}{p_method_clause} using pairwise complete observations, with upper-triangle P values adjusted for false discovery rate via the Benjamini-Hochberg procedure.{ci_clause}{const_note}"
            ))])]
        }
        MultivariateSpec::Clustering {
            k_means_k,
            distance,
            linkage,
            k_sweep_max,
            consensus_optimal_k,
            kmeans_algorithm,
            cluster_direction,
            cut_height,
            emit_anova_tab,
        } => describe_clustering(
            ClusteringDescribeArgs {
                k_means_k: *k_means_k,
                distance: *distance,
                linkage: *linkage,
                k_sweep_max: *k_sweep_max,
                consensus_optimal_k: *consensus_optimal_k,
                kmeans_algorithm: *kmeans_algorithm,
                cluster_direction: *cluster_direction,
                cut_height: *cut_height,
                emit_anova_tab: *emit_anova_tab,
            },
            res,
        ),
        MultivariateSpec::MultipleImputation { imputations_m, max_iters, seed, response_column, predictor_columns } => {
            let (eff_m, eff_iters) = resolve_mi_effective_settings(res, *imputations_m, *max_iters);
            let clamp_note = if eff_m != *imputations_m || eff_iters != *max_iters {
                format!(" (clamped from requested m = {imputations_m}, max_iters = {max_iters})")
            } else {
                String::new()
            };
            let mut runs = vec![plain(format!(
                "Missing data were handled by Multiple Imputation by Chained Equations (m = {eff_m} imputed datasets, max_iters = {eff_iters}, RNG seed = {seed}{clamp_note}). Estimates were combined using Rubin's (1987) pooling rules (within-imputation variance U, between-imputation variance B, total variance T, relative increase in variance RIV, fraction of missing information FMI, and Barnard-Rubin adjusted degrees of freedom)."
            ))];
            if let Some(resp) = response_column {
                let r_lbl = passing_bablok_column_title(source_ds, *resp);
                let eff_pred_labels: Vec<String> = if res.is_computed_readable()
                    && let Some(reg_tab) = res.tabs.iter().find(|t| t.id == "mi-pooled-regression")
                {
                    reg_tab
                        .row_labels
                        .iter()
                        .filter(|lbl| !lbl.eq_ignore_ascii_case("Intercept") && !lbl.eq_ignore_ascii_case("(Intercept)"))
                        .cloned()
                        .collect()
                } else if !predictor_columns.is_empty() {
                    predictor_columns.iter().copied().filter(|&c| c != *resp).map(|c| passing_bablok_column_title(source_ds, c)).collect()
                } else if let Some(ds) = source_ds {
                    let total = match &ds.archetype {
                        TableArchetype::Xy(xy) => 1 + xy.data_sets.len(),
                        _ => ds.archetype.column_count(),
                    };
                    let candidates: Vec<usize> = if res.analysis.selected_data_sets.is_empty() {
                        (0..total).collect()
                    } else {
                        res.analysis.selected_data_sets.iter().copied().filter(|&c| c < total).collect()
                    };
                    candidates
                        .into_iter()
                        .filter(|&c| {
                            if c == *resp {
                                return false;
                            }
                            if let TableArchetype::MultipleVariables(mv) = &ds.archetype {
                                return mv
                                    .variables
                                    .get(c)
                                    .is_some_and(|v| v.role != VariableRole::Label && v.cells.iter().any(|cell| cell.active_number().is_some()));
                            }
                            true
                        })
                        .map(|c| passing_bablok_column_title(source_ds, c))
                        .collect()
                } else {
                    Vec::new()
                };
                runs.push(plain(" Downstream pooled regression modeled "));
                runs.push(code(r_lbl));
                if eff_pred_labels.is_empty() {
                    runs.push(plain(" on all other selected columns."));
                } else {
                    runs.push(plain(" on ("));
                    push_code_list(&mut runs, eff_pred_labels);
                    runs.push(plain(")."));
                }
            }
            vec![ReportBlock::Paragraph(runs)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::describe_multivariate;
    use crate::ReportBlock;
    use curvebook_doc::{AnalysisKind, AnalysisSpec, ChecklistItem, ChecklistStatus, CorrelationMethod, MultivariateSpec, ResultSheet, SheetId};
    use curvebook_math::ConfidenceLevel;

    fn text_of(blocks: &[ReportBlock]) -> String {
        blocks
            .iter()
            .filter_map(|b| match b {
                ReportBlock::Paragraph(runs) => Some(
                    runs.iter()
                        .map(|r| match r {
                            crate::TextRun::Plain(s) | crate::TextRun::Bold(s) | crate::TextRun::Code(s) => s.as_str(),
                            crate::TextRun::Math { plain, .. } => plain.as_str(),
                        })
                        .collect::<String>(),
                ),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn correlation_methods_report_states_ci_method_confidence_ties_and_constants() -> Result<(), Box<dyn std::error::Error>> {
        let mv_sp = MultivariateSpec::CorrelationMatrix { spearman_rank: true, method: Some(CorrelationMethod::Spearman) };
        let mut spec = AnalysisSpec::new(SheetId::new("r-sp"), SheetId::new("d"), AnalysisKind::Multivariate(mv_sp.clone()))?;
        spec.confidence_level = ConfidenceLevel::new(99.9)?;
        let mut rs = ResultSheet::new(spec)?;
        rs.checklist.push(ChecklistItem {
            assumption: String::from("Pairwise sample sizes & multiplicity"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: None,
            explanation: String::from(
                "1 variable pair(s) had undefined correlation (1 pair(s) undefined due to constant (zero-variance) variable(s): FlatCol); omitted from display and excluded from Benjamini-Hochberg FDR adjustment.",
            ),
            remediation: None,
        });
        let ci_tab = curvebook_doc::ResultTab {
            id: String::from("corr-matrix-ci"),
            title: String::from("Confidence Intervals"),
            kind: curvebook_doc::ResultTabKind::ParametersAndConfidenceIntervals,
            column_headers: Vec::new(),
            row_labels: Vec::new(),
            rows: Vec::new(),
            footnotes: Vec::new(),
        };
        rs.tabs.push(ci_tab.clone());
        let txt_sp = text_of(&describe_multivariate(&mv_sp, &rs, None));
        assert!(txt_sp.contains("Bonett-Wright (2000)"), "{txt_sp}");
        assert!(txt_sp.contains("99.9%"), "{txt_sp}");
        assert!(txt_sp.contains("midranks for ties"), "{txt_sp}");
        assert!(txt_sp.contains("Marginal (unadjusted)"), "{txt_sp}");
        assert!(txt_sp.contains("FlatCol"), "{txt_sp}");

        // Without the corr-matrix-ci tab (e.g. legacy result sheets), omit the marginal CI sentence.
        let mut rs_no_ci = rs.clone();
        rs_no_ci.tabs.clear();
        let txt_no_ci = text_of(&describe_multivariate(&mv_sp, &rs_no_ci, None));
        assert!(!txt_no_ci.contains("Marginal (unadjusted)") && !txt_no_ci.contains("Bonett-Wright"), "{txt_no_ci}");

        let mv_p = MultivariateSpec::CorrelationMatrix { spearman_rank: false, method: Some(CorrelationMethod::Pearson) };
        let spec_p = AnalysisSpec::new(SheetId::new("r-p"), SheetId::new("d"), AnalysisKind::Multivariate(mv_p.clone()))?;
        let mut rs_p = ResultSheet::new(spec_p)?;
        rs_p.tabs.push(ci_tab);
        let txt_p = text_of(&describe_multivariate(&mv_p, &rs_p, None));
        assert!(txt_p.contains("Fisher's (1921) z-transform"), "{txt_p}");
        assert!(txt_p.contains("|r| = 1"), "{txt_p}");
        assert!(txt_p.contains("95%"), "{txt_p}");
        Ok(())
    }
}
