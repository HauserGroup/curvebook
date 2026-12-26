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
"""Independent black-box SciPy 1.18.1 + statsmodels 0.15.0 D1 oracle generator for
multi-column one-sample tests with multiplicity adjustment (#3.1b).

Updates:
  - crates/stats/tests/oracles/one_sample_multiplicity.json

Run via:
    uv run --offline --script crates/stats/tests/reference/one_sample_multiplicity_oracles.py
"""

from __future__ import annotations

import json
import pathlib
import platform

import numpy as np
import scipy
from scipy import stats
import statsmodels
from statsmodels.stats.multitest import multipletests


def approx(name: str, expected: float, abs_tol: float, rel_tol: float) -> dict:
    return {
        "name": name,
        "expected": float(expected),
        "comparator": {"kind": "approx", "abs_tol": abs_tol, "rel_tol": rel_tol},
    }


def main() -> None:
    cases: list[dict] = []

    # Case 1: 4-column One-Sample Student t-test against mu0 = 10.0 (two-sided)
    cols_t = [
        [12.4, 13.1, 11.8, 12.9, 13.5, 12.2],
        [10.8, 11.4, 10.2, 11.1, 10.6, 11.0],
        [10.1, 9.8, 10.4, 10.2, 9.9, 10.3],
        [14.2, 15.1, 13.9, 14.8, 15.4, 14.5],
    ]
    mu0 = 10.0
    t_stats = []
    raw_p_t = []
    for c in cols_t:
        res = stats.ttest_1samp(c, popmean=mu0, alternative="two-sided")
        t_stats.append(float(res.statistic))
        raw_p_t.append(float(res.pvalue))

    _, holm_t, _, _ = multipletests(raw_p_t, alpha=0.05, method="holm")
    _, bonf_t, _, _ = multipletests(raw_p_t, alpha=0.05, method="bonferroni")
    _, hs_t, _, _ = multipletests(raw_p_t, alpha=0.05, method="holm-sidak")
    _, bh_t, _, _ = multipletests(raw_p_t, alpha=0.05, method="fdr_bh")

    assertions_t = []
    for i in range(len(cols_t)):
        assertions_t.append(approx(f"t_{i}", t_stats[i], 1e-11, 1e-11))
        assertions_t.append(approx(f"raw_p_{i}", raw_p_t[i], 1e-12, 1e-11))
        assertions_t.append(approx(f"holm_p_{i}", holm_t[i], 1e-12, 1e-11))
        assertions_t.append(approx(f"bonf_p_{i}", bonf_t[i], 1e-12, 1e-11))
        assertions_t.append(approx(f"holm_sidak_p_{i}", hs_t[i], 1e-12, 1e-11))
        assertions_t.append(approx(f"bh_q_{i}", bh_t[i], 1e-12, 1e-11))

    cases.append(
        {
            "id": "one_sample_t_4col_multiplicity",
            "kind": "tool",
            "source": f"SciPy {scipy.__version__} ttest_1samp + statsmodels {statsmodels.__version__} multipletests (holm, bonferroni, holm-sidak, fdr_bh)",
            "inputs": {"hypothetical": mu0, "columns": cols_t},
            "settings": {"alternative": "two_sided", "alpha": 0.05},
            "assertions": assertions_t,
        }
    )

    # Case 2: 3-column One-Sample Ratio t-test against hypothetical GM = 1.0 (two-sided)
    cols_ratio = [
        [1.45, 1.62, 1.38, 1.55, 1.71, 1.49],
        [1.08, 1.19, 0.96, 1.15, 1.11, 1.05],
        [0.98, 1.04, 0.95, 1.02, 1.01, 0.99],
    ]
    gm0 = 1.0
    raw_p_r = []
    t_r = []
    for c in cols_ratio:
        res = stats.ttest_1samp(np.log(c), popmean=np.log(gm0), alternative="two-sided")
        t_r.append(float(res.statistic))
        raw_p_r.append(float(res.pvalue))
    _, holm_r, _, _ = multipletests(raw_p_r, alpha=0.05, method="holm")

    assertions_r = []
    for i in range(len(cols_ratio)):
        assertions_r.append(approx(f"t_{i}", t_r[i], 1e-11, 1e-11))
        assertions_r.append(approx(f"raw_p_{i}", raw_p_r[i], 1e-12, 1e-11))
        assertions_r.append(approx(f"holm_p_{i}", holm_r[i], 1e-12, 1e-11))

    cases.append(
        {
            "id": "one_sample_ratio_t_3col_holm",
            "kind": "tool",
            "source": f"SciPy {scipy.__version__} ttest_1samp(log) + statsmodels {statsmodels.__version__} multipletests (holm)",
            "inputs": {"hypothetical": gm0, "columns": cols_ratio},
            "settings": {"alternative": "two_sided", "alpha": 0.05},
            "assertions": assertions_r,
        }
    )

    # Case 3: 3-column One-Sample Wilcoxon signed-rank test (exact, untied non-zero differences) vs 0.0
    cols_w = [
        [1.2, 2.5, 3.1, 0.8, 4.4, 2.9, 1.7, 3.6],
        [0.4, 1.9, -0.3, 2.1, 1.5, 0.9, 2.8, 1.1],
        [-0.7, 0.5, -1.2, 0.9, -0.2, 1.4, -0.6, 0.3],
    ]
    raw_p_w = []
    for c in cols_w:
        res = stats.wilcoxon(c, alternative="two-sided", method="exact")
        raw_p_w.append(float(res.pvalue))
    _, holm_w, _, _ = multipletests(raw_p_w, alpha=0.05, method="holm")

    assertions_w = []
    for i in range(len(cols_w)):
        assertions_w.append(approx(f"raw_p_{i}", raw_p_w[i], 1e-12, 1e-11))
        assertions_w.append(approx(f"holm_p_{i}", holm_w[i], 1e-12, 1e-11))

    cases.append(
        {
            "id": "one_sample_wilcoxon_3col_holm",
            "kind": "tool",
            "source": f"SciPy {scipy.__version__} wilcoxon(method='exact') + statsmodels {statsmodels.__version__} multipletests (holm)",
            "inputs": {"hypothetical": 0.0, "columns": cols_w},
            "settings": {"alternative": "two_sided", "alpha": 0.05},
            "assertions": assertions_w,
        }
    )

    out_path = pathlib.Path(__file__).resolve().parents[1] / "oracles" / "one_sample_multiplicity.json"
    payload = {
        "schema_version": 1,
        "generator": "crates/stats/tests/reference/one_sample_multiplicity_oracles.py",
        "versions": {
            "numpy": np.__version__,
            "python": platform.python_version(),
            "scipy": scipy.__version__,
            "statsmodels": statsmodels.__version__,
        },
        "notes": "Independent SciPy + statsmodels D1 oracles for multi-column one-sample Student t, ratio t, and Wilcoxon signed-rank tests with FWER/FDR multiplicity adjustment (#3.1b).",
        "cases": cases,
    }
    out_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {len(cases)} cases to {out_path}")


if __name__ == "__main__":
    main()
