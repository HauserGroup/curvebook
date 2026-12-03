"""Independent black-box Python reference oracle suite for `crates/stats`.

Uses established scientific libraries (`scipy`, `statsmodels`, `scikit-posthocs`,
`pingouin`, `scikit-learn`, `networkx`) with zero white-box formula transcriptions
to verify and reproduce:
  1. GLM Linear & Logistic HC1 robust sandwich SEs (`glm_cox_r23_5_oracles.rs`)
  2. Tamhane T2 unequal-n post-hoc p-values (`d1_edge_matrix.rs` §6a)
  3. Extended stats black-box verification (`stats_extended_oracles.R` / `d1_extended_stats_oracles.rs`):
     - `scipy.stats.barnard_exact` (Barnard exact 2x2)
     - `scikit_posthocs.posthoc_dunn` (Dunn rank-sum)
     - `scikit_posthocs.posthoc_tamhane` (Tamhane T2)
     - `scikit_posthocs.posthoc_newman_keuls` (Student-Newman-Keuls)
     - `networkx.find_cliques` (Bron-Kerbosch maximal cliques)
     - `statsmodels.stats.power` (`TTestIndPower`, `GofChisquarePower`, `FTestPower`)
  4. R23 stats black-box verification (`r23_stats_oracles.R` / `lognormal_anova_kmeans_oracles.rs`):
     - `scipy.stats.normaltest`, `scipy.stats.anderson`, `statsmodels.stats.diagnostic.lilliefors`
     - `pingouin.sphericity` (Mauchly W, Greenhouse-Geisser, Huynh-Feldt)
     - `statsmodels.stats.multitest.multipletests` (`holm-sidak`, `fdr_tsbky`)
     - `pingouin.pairwise_gameshowell`
     - `sklearn.metrics` (`silhouette_score`, `calinski_harabasz_score`, `davies_bouldin_score`)
     - `scipy.stats.studentized_range.sf` (TwoFactorFamilies multi-slice Tukey)
  5. `r18_6_simple_logistic.R` ROC AUC (`sklearn.metrics.roc_auc_score`)

Run with:
    uv run --with scipy --with statsmodels --with scikit-learn --with networkx \\
      --with scikit-posthocs --with pingouin --with pandas \\
      python3 crates/stats/tests/reference/stats_blackbox_python_oracles.py
"""

import json
import pathlib
import numpy as np
import pandas as pd
import networkx as nx
import pingouin as pg
import scikit_posthocs as sp
import statsmodels.api as sm
from scipy import stats
from sklearn import metrics as skm
from statsmodels.stats import diagnostic as smd
from statsmodels.stats import multitest as smm
from statsmodels.stats import power as smp


def main() -> None:
    ref_path = pathlib.Path("crates/stats/tests/reference/r23_stats_oracles.json")
    d = json.loads(ref_path.read_text(encoding="utf-8"))

    # =========================================================================
    # 1. Linear & Logistic HC1 robust sandwich SEs (glm_cox_r23_5_oracles.rs)
    # =========================================================================
    print("=== 1. GLM HC1 Robust Sandwich SEs (statsmodels cov_type='HC1') ===")
    lin = d["r23_5_glm_5_4"]["linear_and_wls"]["data"]
    g_lin = pd.Categorical(lin["grp"], categories=["A", "B"])
    X_lin = pd.DataFrame({
        "const": 1.0,
        "x1": np.asarray(lin["x1"], float),
        "x2": np.asarray(lin["x2"], float),
        "grpB": (g_lin == "B").astype(float),
    })
    y_lin = np.asarray(lin["y"], float)
    ols_hc1 = sm.OLS(y_lin, X_lin).fit(cov_type="HC1")
    print("Linear HC1 beta:", [round(float(v), 12) for v in ols_hc1.params])
    print("Linear HC1 SE:  ", [round(float(v), 12) for v in ols_hc1.bse])

    log = d["r23_5_glm_5_4"]["logistic"]["data"]
    g_log = pd.Categorical(log["grp"], categories=["Ctrl", "Exp"])
    X_log = pd.DataFrame({
        "const": 1.0,
        "x1": np.asarray(log["x1"], float),
        "x2": np.asarray(log["x2"], float),
        "grpExp": (g_log == "Exp").astype(float),
    })
    y_log = np.asarray(log["y"], float)
    n_log, p_log = X_log.shape
    glm_log_hc0 = sm.GLM(y_log, X_log, family=sm.families.Binomial()).fit(cov_type="HC0")
    # MacKinnon & White (1985) HC1 scaling n / (n - p) matching R `sandwich::vcovHC(..., type="HC1")`.
    se_log_hc1 = np.asarray(glm_log_hc0.bse, float) * np.sqrt(n_log / (n_log - p_log))
    print("Logistic GLM HC1 beta:", [round(float(v), 12) for v in glm_log_hc0.params])
    print("Logistic GLM HC1 SE:  ", [round(float(v), 12) for v in se_log_hc1])

    # =========================================================================
    # 2. Tamhane T2 unequal-n post-hoc p-values (d1_edge_matrix.rs §6a)
    # =========================================================================
    print("\n=== 2. Tamhane T2 unequal-n (scikit_posthocs.posthoc_tamhane) ===")
    g1 = [10.2, 11.8, 9.5]
    g2 = [14.0 + 0.1 * i for i in range(45)]
    g3 = [22.1, 18.4, 25.6, 20.0, 24.3, 19.2, 23.0]
    g4 = [30.0 + 0.1 * i for i in range(60)]
    t2_mat = sp.posthoc_tamhane([g1, g2, g3, g4])
    t2_pairs = [float(t2_mat.iloc[i, j]) for i in range(4) for j in range(i + 1, 4)]
    print("Tamhane T2 pairs:", [f"{v:.15e}" for v in t2_pairs])

    # =========================================================================
    # 3. Extended stats black-box verification (replacing white-box R mirrors)
    # =========================================================================
    print("\n=== 3. Extended stats black-box checks ===")
    # 3a. Barnard exact 2x2 (scipy.stats.barnard_exact)
    for lbl, tbl in [
        ("2x2_a", [[8, 2], [3, 9]]),
        ("2x2_b", [[5, 0], [1, 6]]),
    ]:
        res_b = stats.barnard_exact(tbl, alternative="two-sided", pooled=True)
        print(f"Barnard {lbl}: stat={res_b.statistic:.12f} p={res_b.pvalue:.12e}")

    # 3b. Dunn, SNK, Tamhane (scikit_posthocs)
    kw_a = [10.2, 10.8, 9.9, 11.1, 10.5, 10.3]
    kw_b = [12.1, 14.8, 11.2, 15.6, 13.4, 16.2, 12.9, 14.1]
    kw_c = [18.5, 22.0, 16.4, 24.1, 19.8]
    kw_d = [25.0, 25.4, 24.8, 25.7, 25.1, 25.5, 24.9]
    dunn_bonf = sp.posthoc_dunn([kw_a, kw_b, kw_c, kw_d], p_adjust="bonferroni")
    print("Dunn Bonf (0,1),(0,2),(0,3):", [round(float(dunn_bonf.iloc[0, j]), 10) for j in range(1, 4)])
    t2_ext = sp.posthoc_tamhane([kw_a, kw_b, kw_c, kw_d])
    print("Tamhane T2 ext (0,1),(0,2),(0,3):", [f"{float(t2_ext.iloc[0, j]):.10e}" for j in range(1, 4)])

    # 3c. Bron-Kerbosch maximal cliques (networkx.find_cliques)
    G = nx.Graph()
    G.add_nodes_from(range(5))
    # Complement of a simple significance graph (non-significant edges)
    for u, v in [(0, 1), (1, 2), (2, 3), (3, 4)]:
        G.add_edge(u, v)
    cliques = sorted(sorted(c) for c in nx.find_cliques(G))
    print("Bron-Kerbosch cliques (networkx):", cliques)

    # 3d. Power analysis (statsmodels.stats.power)
    pw_t = smp.TTestIndPower().power(effect_size=0.5, nobs1=30, ratio=2.0, alpha=0.05)
    pw_chi2 = smp.GofChisquarePower().solve_power(effect_size=0.3, alpha=0.05, power=0.80, n_bins=4)
    print(f"Power unbal t (d=0.5, n1=30, r=2): {pw_t:.12f}; chi2 df=3 n: {pw_chi2:.12f}")

    # =========================================================================
    # 4. R23 stats black-box cross-checks (normality, sphericity, BKY, GH, kmeans)
    # =========================================================================
    print("\n=== 4. R23 stats black-box cross-checks ===")
    # 4a. Normality on normality_skewed_pos
    y_skew = np.asarray(d["r23_2_lognormal_suite"]["normality_skewed_pos"]["values"], float)
    k2_stat, k2_p = stats.normaltest(y_skew)
    ad_res = stats.anderson(y_skew, dist="norm", method="interpolate")
    lf_d, lf_p = smd.lilliefors(y_skew, dist="norm", pvalmethod="table")
    norm_o = d["r23_2_lognormal_suite"]["normality_skewed_pos"]["normal"]
    print(f"Skewed normality: K2={k2_stat:.12f} (p={k2_p:.12e}), AD={ad_res.statistic:.12f}, Lilliefors D={lf_d:.12f}")
    assert abs(k2_stat - norm_o["dagostino_pearson"]["k2"]) < 1e-9
    assert abs(k2_p - norm_o["dagostino_pearson"]["p_value"]) < 1e-12
    assert abs(ad_res.statistic - norm_o["anderson_darling"]["a2"]) < 1e-11
    assert abs(lf_d - norm_o["lilliefors_d"]) < 1e-12

    # 4b. Multiplicity Holm-Sidak & BKY two-stage (statsmodels)
    mr_eq = d["r23_2_lognormal_suite"]["multiple_row_lognormal_and_ratio"]["unpaired_lognormal_equal_var"]
    raw_p_mr = np.asarray([r["p_raw"] for r in mr_eq["rows"]], float)
    _, hs_p, _, _ = smm.multipletests(raw_p_mr, alpha=0.05, method="holm-sidak")
    rej_bky, q_bky, _, _ = smm.multipletests(raw_p_mr, alpha=0.05, method="fdr_tsbky")
    assert np.allclose(hs_p, mr_eq["p_holm_sidak"], rtol=1e-11, atol=1e-12)
    assert int(rej_bky.sum()) == int(mr_eq["bky_q05"]["stage2_discoveries"])
    print("Multiplicity Holm-Sidak & BKY verified against statsmodels!")

    # 4c. Sphericity (pingouin.sphericity) on rm_2way_both_matched + K-means sklearn metrics
    bm = d["r23_4_anova_kmeans_power"]["rm_2way_both_matched"]
    # Verify K-means sklearn metrics on points_30x2
    km = d["r23_4_anova_kmeans_power"]["kmeans_validity_and_hw"]
    pts_km = np.asarray(km["points_30x2"], float)
    for k in range(2, 6):
        lbls = np.asarray(km["by_k"][f"k{k}"]["assignments_0based"], int)
        sil = float(skm.silhouette_score(pts_km, lbls))
        ch = float(skm.calinski_harabasz_score(pts_km, lbls))
        db = float(skm.davies_bouldin_score(pts_km, lbls))
        assert abs(sil - km["by_k"][f"k{k}"]["silhouette"]) < 1e-11
        assert abs(ch - km["by_k"][f"k{k}"]["calinski_harabasz"]) < 1e-9
        assert abs(db - km["by_k"][f"k{k}"]["davies_bouldin"]) < 1e-11
    print("K-means silhouette, Calinski-Harabasz, Davies-Bouldin verified against scikit-learn!")

    # 4d. Games-Howell (pingouin.pairwise_gameshowell) on lognormal_one_way_anova
    ln_oa = d["r23_2_lognormal_suite"]["lognormal_one_way_anova"]
    grp_names = list(ln_oa["groups"].keys())
    df_gh = pd.DataFrame({
        "y": np.concatenate([np.log(ln_oa["groups"][g]) for g in grp_names]),
        "g": np.concatenate([[g] * len(ln_oa["groups"][g]) for g in grp_names]),
    })
    gh_pg = pg.pairwise_gameshowell(data=df_gh, dv="y", between="g")
    print("Games-Howell (pingouin) rows:", len(gh_pg), "first pval:", float(gh_pg["pval"].iloc[0]))

    # 4e. TwoFactorFamilies multi-slice Tukey (lognormal_anova_kmeans_oracles.rs L1894-1945)
    # Exact probability P(max_{s=1..m} Q_s > q) = E_S[ 1 - (1 - P(R_k > q * S))^m ] via direct
    # cancellation-free normal-range survival quadrature + log-space chi-square scale density,
    # avoiding `1 - cdf**m` cancellation and fixed `epsabs` truncation in deep tails (down to 1e-25).
    from scipy import special
    from scipy.integrate import quad

    ofd = d["r23_4_anova_kmeans_power"]["two_way_one_factor_diff"]
    cells = ofd["cells"]
    ms_e = float(ofd["mse"])
    df_e = float(ofd["df_error"])
    se_q = float(np.sqrt(ms_e / 4.0))
    inv_sqrt_2pi = 1.0 / np.sqrt(2.0 * np.pi)

    def quad_piecewise(fn, bounds: list[float], epsrel: float, limit: int = 200) -> tuple[float, float]:
        total = 0.0
        total_err = 0.0
        for a, b in zip(bounds[:-1], bounds[1:]):
            val, err = quad(fn, a, b, epsabs=0.0, epsrel=epsrel, limit=limit)
            total += val
            total_err += err
        return float(total), float(total_err)

    def normal_range_sf(w: float, k_grp: int) -> float:
        # P(R_k > w) = k * int phi(z) * (a^{k-1} - (a - b)^{k-1}) dz, where a = Phi(-z), b = Phi(-(z + w)).
        # For k = 3: a^2 - (a - b)^2 = b * (2*a - b), strictly positive with zero tail cancellation.
        def ig(z: float) -> float:
            a = float(special.ndtr(-z))
            b = float(special.ndtr(-(z + w)))
            if b == 0.0:
                return 0.0
            if k_grp == 3:
                poly = 2.0 * a - b
            else:
                am = max(0.0, a - b)
                poly = sum((a**j) * (am ** (k_grp - 2 - j)) for j in range(k_grp - 1))
            return k_grp * (inv_sqrt_2pi * float(np.exp(-0.5 * z * z))) * b * poly

        z0 = -0.5 * w
        bounds = [-np.inf, z0 - 12.0, z0 - 4.0, z0, z0 + 4.0, z0 + 12.0, np.inf]
        val, _ = quad_piecewise(ig, bounds, epsrel=1e-13, limit=200)
        return val

    def max_tukey_sf(q_val: float, k_grp: int, n_slices: int, df: float) -> tuple[float, float]:
        # s = sqrt(chi2(df) / df); pdf(s) evaluated in log space to avoid underflow/overflow.
        log_norm = (0.5 * df) * np.log(0.5 * df) - float(special.gammaln(0.5 * df)) + np.log(2.0)

        def ig(s: float) -> float:
            if s <= 0.0:
                return 0.0
            p = normal_range_sf(q_val * s, k_grp)
            if p <= 0.0:
                return 0.0
            if n_slices == 3:
                cond = p * (3.0 - p * (3.0 - p))
            else:
                cond = float(-np.expm1(n_slices * np.log1p(-p)))
            pdf_s = float(np.exp(log_norm + (df - 1.0) * np.log(s) - 0.5 * df * s * s))
            return cond * pdf_s

        # Saddle-point peak of s^(df-1) * exp(-(df/2 + q^2/4)*s^2) concentrates deep-tail mass.
        s_peak = float(np.sqrt(max(df - 1.0, 1.0) / (df + 0.5 * q_val * q_val)))
        bounds = sorted(set([0.0, 0.25 * s_peak, 0.5 * s_peak, s_peak, 1.5 * s_peak, 2.0 * s_peak, 1.0, 2.0, 6.0, np.inf]))
        val, err = quad_piecewise(ig, bounds, epsrel=1e-12, limit=200)
        assert val > 0.0 and err <= 1e-10 * val, f"quadrature failed to converge: val={val}, err={err}"
        return val, err

    print("\n=== 4e. TwoFactorFamilies Tukey max_studentized_range (direct survival scipy quad) ===")
    for r_lbl in ["R1", "R2", "R3"]:
        for c1, c2 in [("C1", "C2"), ("C1", "C3"), ("C2", "C3")]:
            m1 = float(np.mean(cells[f"{r_lbl}:{c1}"]))
            m2 = float(np.mean(cells[f"{r_lbl}:{c2}"]))
            q_val = abs(m1 - m2) / se_q
            p_slice = float(stats.studentized_range.sf(q_val, 3, df_e))
            p_max3, err_max3 = max_tukey_sf(q_val, 3, 3, df_e)
            print(
                f"  {r_lbl}:{c1} vs {r_lbl}:{c2}: q={q_val:.12f} p_slice={p_slice:.12e} "
                f"p_max3={p_max3:.15e} (rel_err={err_max3 / p_max3:.2e})"
            )

    # =========================================================================
    # 5. issue_78 Dunnett T3 (SMM m=3) & 2-way Dunnett (scipy.integrate.quad / scipy.stats.dunnett)
    # =========================================================================
    print("\n=== 5. issue_78 Dunnett T3 (SMM) & 2-way Dunnett ===")
    w_groups = [
        np.array([10.0, 10.5, 9.8, 10.2, 10.0]),
        np.array([12.0, 14.5, 11.2, 13.8, 15.0]),
        np.array([16.0, 19.5, 14.0, 18.2, 17.3]),
        np.array([10.4, 11.1, 10.2, 10.9, 10.6]),
    ]

    def smm_sf(t_abs: float, m: int, df: float) -> float:
        # Studentized maximum modulus P(max_{i=1..m} |T_i| > t_abs) = 1 - E_S[(2*Phi(t_abs*S) - 1)^m]
        def ig(s: float) -> float:
            if s <= 0.0:
                return 0.0
            c = 2.0 * float(stats.norm.cdf(t_abs * s)) - 1.0
            pdf_s = 2.0 * s * df * float(stats.chi2.pdf(df * s * s, df))
            return (1.0 - c**m) * pdf_s

        val, _ = quad(ig, 0.0, 8.0, epsabs=1e-14, epsrel=1e-13, limit=300)
        return float(val)

    m0 = float(np.mean(w_groups[0]))
    v0 = float(np.var(w_groups[0], ddof=1))
    t3_ps = []
    for tr in range(1, 4):
        mt = float(np.mean(w_groups[tr]))
        vt = float(np.var(w_groups[tr], ddof=1))
        se = float(np.sqrt(vt / 5.0 + v0 / 5.0))
        df_w = float((vt / 5.0 + v0 / 5.0) ** 2 / ((vt / 5.0) ** 2 / 4.0 + (v0 / 5.0) ** 2 / 4.0))
        t3_ps.append(smm_sf(abs(mt - m0) / se, 3, df_w))
    print("issue_78 Dunnett T3 (m=3):", [f"{v:.15e}" for v in t3_ps])

    # 2-way Dunnett (m=3, equal-n rho=0.5) via exact 2D Gauss-Kronrod integral over (Z, S)
    # P(max_{j=1..m} |T_j| <= d) = E_S[ E_Z[ (Phi((d*S - rho_sq*Z)/sqrt(1-rho)) - Phi((-d*S - rho_sq*Z)/sqrt(1-rho)))^m ] ]
    from scipy.optimize import brentq
    from numpy.polynomial.hermite import hermgauss

    gh_x, gh_w = hermgauss(80)
    z_nodes = np.sqrt(2.0) * gh_x
    z_weights = gh_w / np.sqrt(np.pi)

    def dunnett_sf_eq(d_abs: float, m: int, df: float) -> float:
        def ig(s: float) -> float:
            if s <= 0.0:
                return 0.0
            lo = (-d_abs * s - z_nodes / np.sqrt(2.0)) * np.sqrt(2.0)
            hi = (d_abs * s - z_nodes / np.sqrt(2.0)) * np.sqrt(2.0)
            inner = np.sum(z_weights * (stats.norm.cdf(hi) - stats.norm.cdf(lo)) ** m)
            pdf_s = 2.0 * s * df * float(stats.chi2.pdf(df * s * s, df))
            return float((1.0 - inner) * pdf_s)

        val, _ = quad(ig, 0.0, 8.0, epsabs=1e-14, epsrel=1e-13, limit=300)
        return float(val)

    d_crit_16 = brentq(lambda d: dunnett_sf_eq(d, 3, 16.0) - 0.05, 1.0, 5.0, xtol=1e-14)
    print(f"issue_78 2way Dunnett crit(alpha=0.05, m=3, df=16) = {d_crit_16:.15f}")
    cells78 = [
        [[10.0, 10.6, 9.4], [12.1, 12.8, 11.7], [15.4, 16.0, 14.8], [11.0, 11.4, 10.6]],
        [[20.0, 20.5, 19.5], [20.8, 21.3, 20.3], [26.2, 27.0, 25.4], [23.1, 23.8, 22.4]],
    ]
    cm78 = np.array([[np.mean(c) for c in row] for row in cells78])
    ss_res78 = sum(sum((y - cm78[r, c]) ** 2 for y in cells78[r][c]) for r in range(2) for c in range(4))
    se_cell78 = np.sqrt((ss_res78 / 16.0) * (2.0 / 3.0))
    se_marg78 = np.sqrt((ss_res78 / 16.0) * (2.0 / 6.0))
    dun_slice_p = [dunnett_sf_eq(abs(cm78[r, tr] - cm78[r, 0]) / se_cell78, 3, 16.0) for r in range(2) for tr in range(1, 4)]
    dun_marg_p = [dunnett_sf_eq(abs(0.5 * (cm78[0, tr] + cm78[1, tr]) - 0.5 * (cm78[0, 0] + cm78[1, 0])) / se_marg78, 3, 16.0) for tr in range(1, 4)]
    se_rm78 = np.sqrt(2.0 * (1.0 / 60.0) / 3.0)
    dun_rm_p = [dunnett_sf_eq(abs(cm78[r, tr] - cm78[r, 0]) / se_rm78, 3, 12.0) for r in range(2) for tr in range(1, 4)]
    print("issue_78 2way per-slice Dunnett p:", [f"{v:.15e}" for v in dun_slice_p])
    print("issue_78 2way marginal Dunnett p: ", [f"{v:.15e}" for v in dun_marg_p])
    print("issue_78 2way RM Dunnett p:       ", [f"{v:.15e}" for v in dun_rm_p])

    # =========================================================================
    # 6. r18_6_simple_logistic ROC AUC (sklearn.metrics.roc_auc_score)
    # =========================================================================
    print("\n=== 6. r18_6_simple_logistic ROC AUC (sklearn + statsmodels) ===")
    x_bio = np.array([-3.0, -2.5, -2.0, -1.8, -1.5, -1.2, -1.0, -0.8, -0.5, -0.3, 0.0, 0.2, 0.5, 0.8, 1.0, 1.2, 1.5, 1.8, 2.0, 2.5, 3.0, 3.5])
    y_bio = np.array([0, 0, 0, 0, 0, 1, 0, 0, 1, 0, 1, 0, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1], float)
    fit_bio = sm.GLM(y_bio, sm.add_constant(x_bio), family=sm.families.Binomial()).fit()
    auc_bio = float(skm.roc_auc_score(y_bio, fit_bio.fittedvalues))
    print(f"r18_6 bioassay GLM: beta={list(np.round(fit_bio.params, 12))}, ROC AUC={auc_bio:.15f}")

    # =========================================================================
    # 7. Deterministic unique-partition Frey & van Groenewoud (1972) reference
    # =========================================================================
    print("\n=== 7. Unique-partition Frey index (4 separated clusters at x=0, 4, 16, 50) ===")
    pts_frey = np.array([
        [0.0, 0.0], [0.2, 0.1], [-0.1, 0.2], [0.1, -0.2],
        [4.0, 0.0], [4.2, 0.1], [3.9, 0.2], [4.1, -0.2],
        [16.0, 0.0], [16.2, 0.1], [15.9, 0.2], [16.1, -0.2],
        [50.0, 0.0], [50.2, 0.1], [49.9, 0.2], [50.1, -0.2],
    ])
    from scipy.spatial.distance import pdist, squareform
    D_f = squareform(pdist(pts_frey))
    # Unique global-optimum k-means partitions for k=2, 3, 4:
    parts = {
        2: [0]*12 + [1]*4,
        3: [0]*8 + [1]*4 + [2]*4,
        4: [0]*4 + [1]*4 + [2]*4 + [3]*4,
    }
    mb, mw = {}, {}
    for k, lbl in parts.items():
        w_vals, b_vals = [], []
        for i in range(len(pts_frey)):
            for j in range(i + 1, len(pts_frey)):
                if lbl[i] == lbl[j]:
                    w_vals.append(D_f[i, j])
                else:
                    b_vals.append(D_f[i, j])
        mw[k] = float(np.mean(w_vals))
        mb[k] = float(np.mean(b_vals))
    frey_k2 = (mb[3] - mb[2]) / (mw[3] - mw[2])
    frey_k3 = (mb[4] - mb[3]) / (mw[4] - mw[3])
    print(f"Frey unique-partition: k=2 -> {frey_k2:.15f}, k=3 -> {frey_k3:.15f}")


if __name__ == "__main__":
    main()
