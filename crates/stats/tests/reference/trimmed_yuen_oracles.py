# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
#   "numpy==2.5.5",
#   "scipy==1.18.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent black-box SciPy 1.18.1 + 50-digit mpmath D1 reference generator for R26.13
(Trimmed means, Winsorized variance, Yuen's unpaired/paired tests, and heteroscedastic
one-way ANOVA on trimmed means).

Updates:
  - crates/stats/tests/oracles/trimmed_yuen_oracles.json

Run via:
    uv run --offline --script crates/stats/tests/reference/trimmed_yuen_oracles.py
"""

from __future__ import annotations

import math
import pathlib
import sys

import mpmath as mp
import numpy as np
from scipy import stats
from scipy.stats.mstats import winsorize

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))

import oracle_io  # noqa: E402

mp.mp.dps = 50


def mp_student_t_sf(t_abs: mp.mpf, df: mp.mpf) -> mp.mpf:
    """Upper-tail survival probability P(T > t_abs) for t_abs >= 0 using regularized beta."""
    x = df / (df + t_abs * t_abs)
    return mp.mpf("0.5") * mp.betainc(df / 2, mp.mpf("0.5"), 0, x, regularized=True)


def mp_student_t_two_sided_p(t_val: mp.mpf, df: mp.mpf) -> mp.mpf:
    return 2 * mp_student_t_sf(abs(t_val), df)


def mp_student_t_ppf_two_sided(conf: float, df: mp.mpf) -> mp.mpf:
    """Solve 2 * P(T > t) = 1 - conf in 50-digit arithmetic."""
    alpha = mp.mpf(1) - mp.mpf(str(conf))
    target = alpha / 2
    t0 = mp.mpf(str(stats.t.isf(float(target), float(df))))
    return mp.findroot(lambda t: mp_student_t_sf(t, df) - target, t0)


def mp_f_sf(f_val: mp.mpf, df1: mp.mpf, df2: mp.mpf) -> mp.mpf:
    """Upper-tail F survival probability P(F(df1, df2) >= f_val) via regularized beta."""
    if f_val <= 0:
        return mp.mpf(1)
    x = df2 / (df2 + df1 * f_val)
    return mp.betainc(df2 / 2, df1 / 2, 0, x, regularized=True)


def main() -> None:
    out_path = REPO_ROOT / "crates" / "stats" / "tests" / "oracles" / "trimmed_yuen_oracles.json"

    # Case 1: Column trimmed mean + Winsorized variance + Tukey-McLaughlin (1963) SE
    col_x = [1.2, 2.3, 2.9, 3.1, 3.5, 4.0, 4.2, 4.8, 5.1, 18.5]
    trim_20 = 0.20
    tm_scipy = float(stats.trim_mean(col_x, trim_20))
    w_scipy = np.asarray(winsorize(np.asarray(col_x, dtype=float), limits=(trim_20, trim_20)), dtype=float)
    w_var_scipy = float(np.var(w_scipy, ddof=1))
    w_sd_scipy = math.sqrt(w_var_scipy)
    n_col = len(col_x)
    g_col = int(math.floor(trim_20 * n_col))
    h_col = n_col - 2 * g_col
    se_tm = math.sqrt((n_col - 1) * w_var_scipy / (h_col * (h_col - 1)))
    t_crit_col = float(stats.t.ppf(0.975, h_col - 1))
    ci_lo_col = tm_scipy - t_crit_col * se_tm
    ci_hi_col = tm_scipy + t_crit_col * se_tm

    # Case 2: Unpaired Yuen's test (20% trim, two-sided) via scipy.stats.ttest_ind(equal_var=False, trim=0.2)
    yuen_a = [1.2, 2.3, 2.9, 3.1, 3.5, 4.0, 4.2, 4.8, 5.1, 18.5]
    yuen_b = [2.0, 2.5, 3.0, 3.2, 3.8, 4.1, 4.5, 5.0, 6.2, 7.0, 25.0, 30.0]
    res_yuen = stats.ttest_ind(yuen_a, yuen_b, equal_var=False, trim=0.20, alternative="two-sided")
    ci_yuen = res_yuen.confidence_interval(confidence_level=0.95)
    res_yuen_greater = stats.ttest_ind(yuen_a, yuen_b, equal_var=False, trim=0.20, alternative="greater")
    res_yuen_less = stats.ttest_ind(yuen_a, yuen_b, equal_var=False, trim=0.20, alternative="less")

    # Case 3: Unpaired Yuen at 0% trim must reproduce Welch's t-test identically
    res_yuen_0 = stats.ttest_ind(yuen_a, yuen_b, equal_var=False, trim=0.0, alternative="two-sided")
    ci_yuen_0 = res_yuen_0.confidence_interval(confidence_level=0.95)

    # Case 4: Paired Yuen — WithinPairDifferences (Wilcox 2017, §5.9) in 50-digit mpmath
    px = [10.2, 12.1, 11.5, 13.0, 14.2, 15.1, 16.0, 17.5, 18.2, 45.0]
    py = [9.5, 11.0, 10.8, 12.2, 13.0, 14.0, 14.2, 15.5, 16.1, 17.0]
    diffs = [mp.mpf(str(a)) - mp.mpf(str(b)) for a, b in zip(px, py)]
    diffs_sorted = sorted(diffs)
    n_p = len(diffs)
    g_p = int(math.floor(0.20 * n_p))
    h_p = n_p - 2 * g_p
    d_bar_t = mp.fsum(diffs_sorted[g_p : n_p - g_p]) / h_p
    dw = [diffs_sorted[g_p] if i < g_p else (diffs_sorted[n_p - 1 - g_p] if i >= n_p - g_p else diffs_sorted[i]) for i in range(n_p)]
    dw_mean = mp.fsum(dw) / n_p
    ssd_dw = mp.fsum((v - dw_mean) ** 2 for v in dw)
    se_pw = mp.sqrt(ssd_dw / (h_p * (h_p - 1)))
    t_pw = d_bar_t / se_pw
    df_pw = mp.mpf(h_p - 1)
    p_pw = mp_student_t_two_sided_p(t_pw, df_pw)
    tc_pw = mp_student_t_ppf_two_sided(0.95, df_pw)
    ci_lo_pw = d_bar_t - tc_pw * se_pw
    ci_hi_pw = d_bar_t + tc_pw * se_pw

    # Case 5: Paired Yuen — MarginalTrimmedMeans (Wilcox 2017, §5.9.1 yuend) in 50-digit mpmath
    px_mp = [mp.mpf(str(a)) for a in px]
    py_mp = [mp.mpf(str(b)) for b in py]
    sx = sorted(px_mp)
    sy = sorted(py_mp)
    mx_t = mp.fsum(sx[g_p : n_p - g_p]) / h_p
    my_t = mp.fsum(sy[g_p : n_p - g_p]) / h_p
    est_marg = mx_t - my_t
    lo_x, hi_x = sx[g_p], sx[n_p - 1 - g_p]
    lo_y, hi_y = sy[g_p], sy[n_p - 1 - g_p]
    wx = [min(max(v, lo_x), hi_x) for v in px_mp]
    wy = [min(max(v, lo_y), hi_y) for v in py_mp]
    wdiff = [a - b for a, b in zip(wx, wy)]
    wdiff_mean = mp.fsum(wdiff) / n_p
    ssd_marg = mp.fsum((v - wdiff_mean) ** 2 for v in wdiff)
    se_marg = mp.sqrt(ssd_marg / (h_p * (h_p - 1)))
    t_marg = est_marg / se_marg
    p_marg = mp_student_t_two_sided_p(t_marg, df_pw)
    ci_lo_marg = est_marg - tc_pw * se_marg
    ci_hi_marg = est_marg + tc_pw * se_marg

    # Case 6: Heteroscedastic one-way ANOVA on trimmed means (Wilcox 2017, §7.1 t1way) in 50-digit mpmath
    g1 = [1.0, 2.0, 2.5, 3.0, 3.2, 3.8, 4.0, 4.5, 5.0, 22.0]
    g2 = [3.1, 3.5, 4.0, 4.4, 4.9, 5.2, 5.8, 6.1, 6.9, 7.5, 35.0]
    g3 = [5.0, 5.5, 6.0, 6.8, 7.2, 7.9, 8.5, 9.0, 9.8, 10.5, 11.2, 50.0]
    groups_raw = [g1, g2, g3]
    J = len(groups_raw)
    tmeans = []
    ds = []
    hs = []
    for grp in groups_raw:
        arr = sorted(mp.mpf(str(v)) for v in grp)
        nj = len(arr)
        gj = int(math.floor(0.20 * nj))
        hj = nj - 2 * gj
        tm = mp.fsum(arr[gj : nj - gj]) / hj
        wj = [arr[gj] if i < gj else (arr[nj - 1 - gj] if i >= nj - gj else arr[i]) for i in range(nj)]
        wm = mp.fsum(wj) / nj
        ssdj = mp.fsum((v - wm) ** 2 for v in wj)
        dj = ssdj / (hj * (hj - 1))
        tmeans.append(tm)
        ds.append(dj)
        hs.append(hj)
    ws = [mp.mpf(1) / d for d in ds]
    U = mp.fsum(ws)
    x_tilde = mp.fsum(w * m for w, m in zip(ws, tmeans)) / U
    A = mp.fsum(w * (m - x_tilde) ** 2 for w, m in zip(ws, tmeans)) / (J - 1)
    B_sum = mp.fsum((1 - w / U) ** 2 / (hj - 1) for w, hj in zip(ws, hs))
    F_t = A / (1 + (2 * (J - 2) / (J * J - 1)) * B_sum)
    df1_t = mp.mpf(J - 1)
    df2_t = (J * J - 1) / (3 * B_sum)
    p_t1way = mp_f_sf(F_t, df1_t, df2_t)

    # Case 7: Pairwise Yuen trimmed-mean contrasts + Holm-Bonferroni adjustment (SciPy 1.18.1 ttest_ind)
    pairs = [(0, 1), (0, 2), (1, 2)]
    pair_diffs = []
    pair_ts = []
    pair_dfs = []
    pair_raw_ps = []
    for i, j in pairs:
        ga, gb = groups_raw[i], groups_raw[j]
        res_ij = stats.ttest_ind(ga, gb, equal_var=False, trim=0.20)
        diff_ij = float(stats.trim_mean(ga, 0.20) - stats.trim_mean(gb, 0.20))
        pair_diffs.append(diff_ij)
        pair_ts.append(float(res_ij.statistic))
        pair_dfs.append(float(res_ij.df))
        pair_raw_ps.append(float(res_ij.pvalue))
    # Holm (1979) step-down adjusted p-values:
    m_pairs = len(pair_raw_ps)
    order = sorted(range(m_pairs), key=lambda idx: pair_raw_ps[idx])
    pair_holm_ps = [1.0] * m_pairs
    running = 0.0
    for rank, orig_idx in enumerate(order):
        running = min(1.0, max(running, (m_pairs - rank) * pair_raw_ps[orig_idx]))
        pair_holm_ps[orig_idx] = running

    tol_tight = {"kind": "approx", "abs_tol": 1e-11, "rel_tol": 1e-11}
    tol_med = {"kind": "approx", "abs_tol": 1e-9, "rel_tol": 1e-9}

    case_file = {
        "schema_version": 1,
        "generator": "crates/stats/tests/reference/trimmed_yuen_oracles.py",
        "notes": "Independent SciPy 1.18.1 (trim_mean, ttest_ind(equal_var=False, trim=...), winsorize) and 50-digit mpmath published-formula oracles for R26.13 trimmed means, unpaired/paired Yuen tests, and Wilcox (2017) heteroscedastic trimmed-means one-way ANOVA.",
        "cases": [
            {
                "id": "column_trimmed_mean_20pct",
                "kind": "tool",
                "source": "SciPy 1.18.1 scipy.stats.trim_mean(x, 0.20), scipy.stats.mstats.winsorize(x, limits=(0.20, 0.20)), Tukey & McLaughlin (1963) SE",
                "inputs": {"x": col_x, "trim_proportion": 0.20},
                "assertions": [
                    {"name": "trimmed_mean", "expected": tm_scipy, "comparator": tol_tight},
                    {"name": "winsorized_variance", "expected": w_var_scipy, "comparator": tol_tight},
                    {"name": "winsorized_sd", "expected": w_sd_scipy, "comparator": tol_tight},
                    {"name": "trimmed_se", "expected": se_tm, "comparator": tol_tight},
                    {"name": "ci_lo", "expected": ci_lo_col, "comparator": tol_med},
                    {"name": "ci_hi", "expected": ci_hi_col, "comparator": tol_med},
                ],
            },
            {
                "id": "yuen_unpaired_20pct_scipy",
                "kind": "tool",
                "source": "SciPy 1.18.1 scipy.stats.ttest_ind(a, b, equal_var=False, trim=0.20)",
                "inputs": {"a": yuen_a, "b": yuen_b, "trim_proportion": 0.20},
                "assertions": [
                    {"name": "t_statistic", "expected": float(res_yuen.statistic), "comparator": tol_tight},
                    {"name": "df", "expected": float(res_yuen.df), "comparator": tol_tight},
                    {"name": "p_two_sided", "expected": float(res_yuen.pvalue), "comparator": tol_med},
                    {"name": "p_greater", "expected": float(res_yuen_greater.pvalue), "comparator": tol_med},
                    {"name": "p_less", "expected": float(res_yuen_less.pvalue), "comparator": tol_med},
                    {"name": "ci_lo", "expected": float(ci_yuen.low), "comparator": tol_med},
                    {"name": "ci_hi", "expected": float(ci_yuen.high), "comparator": tol_med},
                ],
            },
            {
                "id": "yuen_unpaired_0pct_matches_welch",
                "kind": "tool",
                "source": "SciPy 1.18.1 scipy.stats.ttest_ind(a, b, equal_var=False, trim=0.0)",
                "inputs": {"a": yuen_a, "b": yuen_b, "trim_proportion": 0.0},
                "assertions": [
                    {"name": "t_statistic", "expected": float(res_yuen_0.statistic), "comparator": tol_tight},
                    {"name": "df", "expected": float(res_yuen_0.df), "comparator": tol_tight},
                    {"name": "p_two_sided", "expected": float(res_yuen_0.pvalue), "comparator": tol_med},
                    {"name": "ci_lo", "expected": float(ci_yuen_0.low), "comparator": tol_med},
                    {"name": "ci_hi", "expected": float(ci_yuen_0.high), "comparator": tol_med},
                ],
            },
            {
                "id": "yuen_paired_within_pair_diff_20pct",
                "kind": "exact",
                "source": "Wilcox (2017) §5.9 / Tukey & McLaughlin (1963) evaluated in 50-digit mpmath",
                "inputs": {"x": px, "y": py, "trim_proportion": 0.20},
                "assertions": [
                    {"name": "estimate", "expected": float(d_bar_t), "comparator": tol_tight},
                    {"name": "se_estimate", "expected": float(se_pw), "comparator": tol_tight},
                    {"name": "t_statistic", "expected": float(t_pw), "comparator": tol_tight},
                    {"name": "df", "expected": float(df_pw), "comparator": tol_tight},
                    {"name": "p_two_sided", "expected": float(p_pw), "comparator": tol_med},
                    {"name": "ci_lo", "expected": float(ci_lo_pw), "comparator": tol_med},
                    {"name": "ci_hi", "expected": float(ci_hi_pw), "comparator": tol_med},
                ],
            },
            {
                "id": "yuen_paired_marginal_trimmed_means_20pct",
                "kind": "exact",
                "source": "Wilcox (2017) §5.9.1 marginal trimmed-mean difference (yuend formula) evaluated in 50-digit mpmath",
                "inputs": {"x": px, "y": py, "trim_proportion": 0.20},
                "assertions": [
                    {"name": "estimate", "expected": float(est_marg), "comparator": tol_tight},
                    {"name": "se_estimate", "expected": float(se_marg), "comparator": tol_tight},
                    {"name": "t_statistic", "expected": float(t_marg), "comparator": tol_tight},
                    {"name": "df", "expected": float(df_pw), "comparator": tol_tight},
                    {"name": "p_two_sided", "expected": float(p_marg), "comparator": tol_med},
                    {"name": "ci_lo", "expected": float(ci_lo_marg), "comparator": tol_med},
                    {"name": "ci_hi", "expected": float(ci_hi_marg), "comparator": tol_med},
                ],
            },
            {
                "id": "trimmed_means_one_way_anova_20pct",
                "kind": "exact",
                "source": "Wilcox (2017) §7.1 heteroscedastic one-way ANOVA on trimmed means (t1way formula) evaluated in 50-digit mpmath",
                "inputs": {"g1": g1, "g2": g2, "g3": g3, "trim_proportion": 0.20},
                "assertions": [
                    {"name": "f_statistic", "expected": float(F_t), "comparator": tol_tight},
                    {"name": "df1", "expected": float(df1_t), "comparator": tol_tight},
                    {"name": "df2", "expected": float(df2_t), "comparator": tol_tight},
                    {"name": "p_value", "expected": float(p_t1way), "comparator": tol_med},
                    {"name": "grand_weighted_trimmed_mean", "expected": float(x_tilde), "comparator": tol_tight},
                ],
            },
            {
                "id": "trimmed_means_posthoc_holm_20pct",
                "kind": "tool",
                "source": "SciPy 1.18.1 scipy.stats.ttest_ind(..., equal_var=False, trim=0.20) + Holm (1979) step-down adjustment",
                "inputs": {"g1": g1, "g2": g2, "g3": g3, "trim_proportion": 0.20},
                "assertions": [
                    {"name": "pair_diff", "expected": pair_diffs, "comparator": tol_tight},
                    {"name": "pair_t", "expected": pair_ts, "comparator": tol_tight},
                    {"name": "pair_df", "expected": pair_dfs, "comparator": tol_tight},
                    {"name": "pair_raw_p", "expected": pair_raw_ps, "comparator": tol_med},
                    {"name": "pair_holm_p", "expected": pair_holm_ps, "comparator": tol_med},
                ],
            },
        ],
    }

    # Format floats cleanly via oracle_io
    for case in case_file["cases"]:
        for a in case["assertions"]:
            a["expected"] = oracle_io._encode_value(a["expected"])
    oracle_io.record_versions(case_file, packages=["scipy", "numpy", "mpmath"])
    oracle_io.save_case_file(out_path, case_file)
    print(f"Wrote {out_path} ({len(case_file['cases'])} cases)")


if __name__ == "__main__":
    main()
