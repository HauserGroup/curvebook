# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "numpy==2.5.5",
#   "scipy==1.18.1",
#   "statsmodels==0.15.0",
#   "mpmath==1.4.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent D1 oracle generator for post-hoc tests (Tamhane T2, Dunn) and core stats gaps.

Uses ONLY allowed Python packages (`numpy`, `scipy`, `statsmodels`, `mpmath`) and
`crates/testkit/reference/oracle_io.py`. Replaces all banned packages
(`pingouin`, `scikit-posthocs`, `networkx`, `scikit-learn`).

Run:
    uv run --offline --script crates/stats/tests/reference/stats_scipy_posthoc_and_gaps.py
"""

from __future__ import annotations

import itertools
import math
import pathlib
import sys

import mpmath as mp
import numpy as np
from scipy import stats
from statsmodels.stats.multitest import multipletests

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402


def _approx(abs_tol: float, rel_tol: float) -> dict[str, object]:
    return {"kind": "approx", "abs_tol": abs_tol, "rel_tol": rel_tol}


def _assertion(name: str, value: object, abs_tol: float, rel_tol: float) -> dict[str, object]:
    return {
        "name": name,
        "expected": oracle_io._encode_value(value),
        "comparator": _approx(abs_tol, rel_tol),
    }


def build_cases() -> list[dict[str, object]]:
    cases: list[dict[str, object]] = []

    # 1. Tamhane's T2 via Welch's t-test (scipy.stats.ttest_ind(..., equal_var=False)) + Sidak
    t2_groups = [
        [10.1, 10.5, 9.8, 10.2, 10.4],
        [12.0, 15.5, 11.2, 14.8, 13.1],
        [18.2, 17.9, 18.5, 18.1],
        [20.0, 25.0, 19.5, 24.2, 21.8, 23.5],
    ]
    pairs = list(itertools.combinations(range(len(t2_groups)), 2))
    m_pairs = len(pairs)
    t2_t_stats = []
    t2_p_adj = []
    for i, j in pairs:
        res = stats.ttest_ind(t2_groups[i], t2_groups[j], equal_var=False)
        t2_t_stats.append(float(res.statistic))
        p_raw = float(res.pvalue)
        p_sidak = 1.0 - (1.0 - p_raw) ** m_pairs
        t2_p_adj.append(float(min(1.0, max(0.0, p_sidak))))

    cases.append(
        {
            "id": "tamhane_t2_scipy",
            "kind": "tool",
            "source": "SciPy 1.18.1 scipy.stats.ttest_ind(..., equal_var=False) + Sidak adjustment (Tamhane 1979)",
            "inputs": {},
            "assertions": [
                _assertion("t_stats", t2_t_stats, 1e-10, 1e-10),
                _assertion("p_adj_sidak", t2_p_adj, 1e-10, 1e-10),
            ],
        }
    )

    # 2. Dunn's rank-sum test via scipy.stats.rankdata + scipy.stats.norm.sf + statsmodels multipletests
    dunn_groups = [
        [1.0, 2.0, 2.0, 4.0],
        [3.0, 5.0, 5.0, 6.0, 7.0],
        [8.0, 9.0, 9.0],
        [10.0, 11.0, 12.0, 12.0, 14.0],
    ]
    pooled = np.concatenate(dunn_groups)
    ranks = stats.rankdata(pooled, method="average")
    n_total = len(pooled)
    _, counts = np.unique(pooled, return_counts=True)
    tie_term = float(np.sum(counts**3 - counts))
    denom_base = n_total * (n_total + 1.0) / 12.0 - tie_term / (12.0 * (n_total - 1.0))

    mean_ranks = []
    ns = []
    offset = 0
    for g in dunn_groups:
        n_g = len(g)
        ns.append(n_g)
        mean_ranks.append(float(np.mean(ranks[offset : offset + n_g])))
        offset += n_g

    dunn_z = []
    dunn_p_raw = []
    for i, j in itertools.combinations(range(len(dunn_groups)), 2):
        se = math.sqrt(denom_base * (1.0 / ns[i] + 1.0 / ns[j]))
        z_val = (mean_ranks[i] - mean_ranks[j]) / se
        dunn_z.append(float(z_val))
        dunn_p_raw.append(float(2.0 * stats.norm.sf(abs(z_val))))

    dunn_p_bonf = [float(v) for v in multipletests(dunn_p_raw, method="bonferroni")[1]]
    dunn_p_sidak = [float(v) for v in multipletests(dunn_p_raw, method="sidak")[1]]

    cases.append(
        {
            "id": "dunn_ranksum_scipy",
            "kind": "tool",
            "source": "SciPy 1.18.1 scipy.stats.rankdata + scipy.stats.norm.sf + statsmodels.stats.multitest.multipletests (Dunn 1964)",
            "inputs": {},
            "assertions": [
                _assertion("z_stats", dunn_z, 1e-10, 1e-10),
                _assertion("p_raw", dunn_p_raw, 1e-10, 1e-10),
                _assertion("p_bonferroni", dunn_p_bonf, 1e-10, 1e-10),
                _assertion("p_sidak", dunn_p_sidak, 1e-10, 1e-10),
            ],
        }
    )

    # 3a. Exact two-sample jackknife acceleration (Efron & Tibshirani 1993; DiCiccio & Efron 1996) via mpmath
    mp.mp.dps = 50
    jack_a = [mp.mpf(str(x)) for x in [1.2, 1.5, 2.1, 3.4, 5.8]]
    jack_b = [mp.mpf(str(x)) for x in [0.8, 1.0, 1.3, 2.7]]
    na = mp.mpf(len(jack_a))
    nb = mp.mpf(len(jack_b))
    mean_a = sum(jack_a) / na
    mean_b = sum(jack_b) / nb
    u_a = [(na - 1) * (mean_a - x) for x in jack_a]
    u_b = [(nb - 1) * (mean_b - x) for x in jack_b]
    s2 = sum(u * u for u in u_a) / (na * na) + sum(u * u for u in u_b) / (nb * nb)
    s3 = sum(u * u * u for u in u_a) / (na**3) + sum(u * u * u for u in u_b) / (nb**3)
    accel_exact = float(s3 / (6 * (s2 ** mp.mpf("1.5"))))

    cases.append(
        {
            "id": "bootstrap_two_sample_jackknife_exact",
            "kind": "exact",
            "source": "mpmath 50-digit exact Efron & Tibshirani (1993) / DiCiccio & Efron (1996) two-sample jackknife acceleration",
            "inputs": {},
            "assertions": [
                _assertion("acceleration", accel_exact, 1e-12, 1e-12),
            ],
        }
    )

    # 3b. One-sample BCa bootstrap CI via scipy.stats.bootstrap
    boot_x = np.array([2.1, 2.5, 3.0, 3.8, 4.9, 6.2, 8.5, 12.1, 16.0, 22.4])
    boot_res = stats.bootstrap(
        (boot_x,),
        np.mean,
        n_resamples=20000,
        method="BCa",
        confidence_level=0.95,
        rng=np.random.default_rng(42),
    )
    cases.append(
        {
            "id": "bootstrap_one_sample_mean_scipy",
            "kind": "tool",
            "source": "SciPy 1.18.1 scipy.stats.bootstrap(..., method='BCa', n_resamples=20000)",
            "inputs": {},
            "assertions": [
                _assertion("ci_lower", float(boot_res.confidence_interval.low), 0.35, 0.05),
                _assertion("ci_upper", float(boot_res.confidence_interval.high), 0.35, 0.05),
            ],
        }
    )

    # 4. jzs_robustness_curve_partial via mpmath 40-digit quadrature (Rouder et al. 2009 Eq. 1)
    mp.mp.dps = 40
    t_val = mp.mpf("2.0")
    n_eff = mp.mpf("20.0")
    df_val = mp.mpf("19.0")
    grid_r = [
        mp.mpf("0.1"),
        mp.mpf("0.2"),
        mp.mpf("0.35"),
        mp.mpf("0.5"),
        mp.sqrt(2) / 2,
        mp.mpf("0.85"),
        mp.mpf("1.0"),
        mp.mpf("1.2"),
        mp.sqrt(2),
        mp.mpf("1.6"),
        mp.mpf("1.8"),
        mp.mpf("2.0"),
    ]
    bf10_grid = []
    log10_bf10_grid = []
    denom_h0 = (1 + t_val**2 / df_val) ** (-(df_val + 1) / 2)
    for r_mp in grid_r:
        def integrand(g: mp.mpf, r_cur: mp.mpf = r_mp) -> mp.mpf:
            ng = 1 + n_eff * g
            num = (ng ** mp.mpf("-0.5")) * (1 + t_val**2 / (ng * df_val)) ** (-(df_val + 1) / 2)
            prior = (r_cur / mp.sqrt(2 * mp.pi)) * (g ** mp.mpf("-1.5")) * mp.exp(-(r_cur**2) / (2 * g))
            return num * prior

        integral_h1 = mp.quad(integrand, [0, mp.mpf("0.01"), mp.mpf("0.5"), 5, 50, mp.inf])
        bf10 = integral_h1 / denom_h0
        bf10_grid.append(float(bf10))
        log10_bf10_grid.append(float(mp.log10(bf10)))

    cases.append(
        {
            "id": "jzs_robustness_curve_partial_mpmath",
            "kind": "exact",
            "source": "mpmath 40-digit quadrature of Rouder et al. (2009) Eq. 1 across JZS_ROBUSTNESS_GRID_R (t=2.0, n_eff=20, df=19)",
            "inputs": {},
            "assertions": [
                _assertion("bf10_grid", bf10_grid, 1e-8, 1e-8),
                _assertion("log10_bf10_grid", log10_bf10_grid, 1e-8, 1e-8),
            ],
        }
    )

    # 5. one_sample_ks_normal / one_sample_ks_normal_at_alpha via scipy.stats.kstest(..., method='asymp')
    ks_x = np.array([8.2, 9.1, 9.8, 10.3, 10.7, 11.4, 12.1, 12.9])
    ks_res = stats.kstest(ks_x, stats.norm(loc=10.0, scale=2.0).cdf, method="asymp")
    cases.append(
        {
            "id": "one_sample_ks_normal_scipy",
            "kind": "tool",
            "source": "SciPy 1.18.1 scipy.stats.kstest(x, 'norm', args=(10.0, 2.0), method='asymp')",
            "inputs": {},
            "assertions": [
                _assertion("statistic", float(ks_res.statistic), 1e-12, 1e-12),
                _assertion("p_value", float(ks_res.pvalue), 1e-10, 1e-10),
            ],
        }
    )

    # 6. levene_test_groups via scipy.stats.levene(..., center='median'|'mean')
    lev_g0 = [10.0, 10.5, 11.0, 11.2, 11.8]
    lev_g1 = [9.0, 12.0, 14.5, 16.0, 19.5]
    lev_g2 = [13.0, 13.1, 13.2, 13.4, 13.5, 13.8]
    lev_med = stats.levene(lev_g0, lev_g1, lev_g2, center="median")
    lev_mean = stats.levene(lev_g0, lev_g1, lev_g2, center="mean")
    cases.append(
        {
            "id": "levene_test_groups_scipy",
            "kind": "tool",
            "source": "SciPy 1.18.1 scipy.stats.levene(g0, g1, g2, center='median'|'mean')",
            "inputs": {},
            "assertions": [
                _assertion("bf_f", float(lev_med.statistic), 1e-10, 1e-10),
                _assertion("bf_p", float(lev_med.pvalue), 1e-10, 1e-10),
                _assertion("levene_f", float(lev_mean.statistic), 1e-10, 1e-10),
                _assertion("levene_p", float(lev_mean.pvalue), 1e-10, 1e-10),
            ],
        }
    )

    # 7a. common.rs helpers via numpy / scipy
    q_sorted = np.array([1.5, 2.0, 3.5, 5.0, 8.0, 13.0, 21.0])
    q_probs = [0.0, 0.25, 0.5, 0.75, 0.9, 1.0]
    q_vals = [float(np.quantile(q_sorted, p, method="linear")) for p in q_probs]
    rank_in = np.array([4.0, 1.0, 2.5, 2.5, 7.0, 2.5, 4.0])
    rank_out = [float(r) for r in stats.rankdata(rank_in, method="average")]
    t_crit_dfs = [1.0, 5.0, 12.5, 30.0, 120.0]
    t_crits = [float(stats.t.ppf(0.975, df)) for df in t_crit_dfs]
    cases.append(
        {
            "id": "common_helpers_scipy",
            "kind": "tool",
            "source": "NumPy 2.5.5 np.quantile(..., method='linear') + SciPy 1.18.1 scipy.stats.rankdata & scipy.stats.t.ppf",
            "inputs": {},
            "assertions": [
                _assertion("quantiles", q_vals, 1e-12, 1e-12),
                _assertion("ranks", rank_out, 1e-12, 1e-12),
                _assertion("t_crit_95", t_crits, 1e-10, 1e-10),
            ],
        }
    )

    # 7b. select_kth_pairwise_sum exact sorted Cartesian sums
    xs = [-3.5, -1.0, 0.25, 2.0]
    ys = [-2.0, 0.5, 1.5, 4.0, 6.25]
    all_sums = sorted(x + y for x in xs for y in ys)
    ks = [0, 5, 9, 10, 19]
    cases.append(
        {
            "id": "common_select_kth_pairwise_sum_exact",
            "kind": "exact",
            "source": "Exact sorted Cartesian pairwise sums x_i + y_j for k in [0, 5, 9, 10, 19]",
            "inputs": {},
            "assertions": [
                _assertion("kth_sums", [all_sums[k] for k in ks], 1e-15, 1e-15),
            ],
        }
    )

    return cases


def main() -> None:
    out_path = (
        pathlib.Path(sys.argv[1])
        if len(sys.argv) >= 2
        else REPO_ROOT / "crates" / "stats" / "tests" / "oracles" / "stats_scipy_posthoc_and_gaps.json"
    )
    case_file: dict[str, object] = {
        "schema_version": 1,
        "generator": "crates/stats/tests/reference/stats_scipy_posthoc_and_gaps.py",
        "versions": {},
        "notes": "Independent D1 oracles for Tamhane T2, Dunn rank-sum, and core stats gaps (bootstrap, JZS robustness, KS normal, Levene, common helpers) using only numpy/scipy/statsmodels/mpmath.",
        "cases": build_cases(),
    }
    oracle_io.record_versions(case_file, packages=("numpy", "scipy", "statsmodels", "mpmath"))
    oracle_io.save_case_file(out_path, case_file)
    print(f"Wrote {out_path} ({len(case_file['cases'])} cases)")


if __name__ == "__main__":
    main()
