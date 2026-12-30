# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "numpy==2.5.5",
#   "scipy==1.18.1",
#   "statsmodels==0.15.0",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent NumPy/SciPy/statsmodels reference oracle generator for `curvebook-monte-carlo`.

Updates:
  - crates/monte-carlo/tests/oracles/monte_carlo_oracles.json

Run via:
    PYTHONDONTWRITEBYTECODE=1 uv run --script crates/monte-carlo/tests/reference/monte_carlo_oracles.py
"""

from __future__ import annotations

import pathlib
import sys

import numpy as np
from scipy import stats
from statsmodels.stats.proportion import proportion_confint

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

CASE_PATH = REPO_ROOT / "crates" / "monte-carlo" / "tests" / "oracles" / "monte_carlo_oracles.json"
GENERATOR_REL = "crates/monte-carlo/tests/reference/monte_carlo_oracles.py"


def main() -> None:
    cf = oracle_io.load_case_file(CASE_PATH)
    cf["generator"] = GENERATOR_REL

    # 1. Monte Carlo tracked-scalar summary (Type-6 Weibull quantiles, sample SD/SEM) & Wilson hit CIs
    cid = "mc_summary_and_wilson_hit_ci_statsmodels"
    inp = oracle_io.get_inputs(cf, cid)
    samples = np.asarray(inp["samples"], dtype=float)
    threshold = float(inp["threshold"])
    n = int(samples.size)
    hits_mask = samples >= threshold
    hits = int(np.sum(hits_mask))
    not_hits = n - hits

    q1 = float(np.quantile(samples, 0.25, method="weibull"))
    median = float(np.quantile(samples, 0.50, method="weibull"))
    q3 = float(np.quantile(samples, 0.75, method="weibull"))
    p025 = float(np.quantile(samples, 0.025, method="weibull"))
    p975 = float(np.quantile(samples, 0.975, method="weibull"))
    lo95, hi95 = proportion_confint(hits, n, alpha=0.05, method="wilson")
    lo99, hi99 = proportion_confint(hits, n, alpha=0.01, method="wilson")

    oracle_io.set_expected_many(
        cf,
        cid,
        {
            "all_mean": float(np.mean(samples)),
            "all_sd": float(np.std(samples, ddof=1)),
            "all_sem": float(stats.sem(samples, ddof=1)),
            "all_median": median,
            "all_q1": q1,
            "all_q3": q3,
            "all_iqr": float(q3 - q1),
            "all_min": float(np.min(samples)),
            "all_max": float(np.max(samples)),
            "all_p025": p025,
            "all_p975": p975,
            "hits": hits,
            "not_hits": not_hits,
            "hit_rate": float(hits / n),
            "hit_rate_pct": float(100.0 * hits / n),
            "hits_mean": float(np.mean(samples[hits_mask])),
            "not_hits_mean": float(np.mean(samples[~hits_mask])),
            "wilson_95_lower_pct": float(lo95 * 100.0),
            "wilson_95_upper_pct": float(hi95 * 100.0),
            "wilson_99_lower_pct": float(lo99 * 100.0),
            "wilson_99_upper_pct": float(hi99 * 100.0),
        },
    )

    # 2. Binomial (small-np inversion + BTPE) & Multinomial exact moments/PMF via scipy.stats
    cid = "mc_binomial_btpe_and_multinomial_moments_scipy"
    inp = oracle_io.get_inputs(cf, cid)
    small_n = int(inp["binom_small_n"])
    small_p = float(inp["binom_small_p"])
    btpe_n = int(inp["binom_btpe_n"])
    btpe_p = float(inp["binom_btpe_p"])
    mn_n = int(inp["multinomial_n"])
    mn_probs = np.asarray(inp["multinomial_probs"], dtype=float)

    small_mean, small_var = stats.binom.stats(small_n, small_p, moments="mv")
    small_pmf = stats.binom.pmf(np.arange(7), small_n, small_p)
    btpe_mean, btpe_var = stats.binom.stats(btpe_n, btpe_p, moments="mv")
    mn_dist = stats.multinomial(mn_n, mn_probs)
    mn_means = mn_dist.mean()
    mn_vars = np.diag(mn_dist.cov())

    oracle_io.set_expected_many(
        cf,
        cid,
        {
            "binom_small_mean": float(small_mean),
            "binom_small_var": float(small_var),
            "binom_small_pmf_0_to_6": [float(v) for v in small_pmf],
            "binom_btpe_mean": float(btpe_mean),
            "binom_btpe_var": float(btpe_var),
            "multinomial_means": [float(v) for v in mn_means],
            "multinomial_vars": [float(v) for v in mn_vars],
        },
    )

    oracle_io.record_versions(cf, packages=("numpy", "scipy", "statsmodels"))
    oracle_io.save_case_file(CASE_PATH, cf)
    print(f"Updated {CASE_PATH} ({len(cf['cases'])} cases)")


if __name__ == "__main__":
    main()
