# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "numpy==2.5.5",
#   "pandas==3.1.2",
#   "scipy==1.18.1",
#   "statsmodels==0.15.0",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent SciPy 1.18.1 + statsmodels 0.15.0 D1 reference generator.

Generates `crates/stats/tests/oracles/clustering_kde_roc_oracles.json` (strictly `kind: "tool"`):
  - `hclust_remaining_linkages_and_distances_scipy`:
    `scipy.spatial.distance.pdist` (`cityblock`, `correlation`, `cosine`) +
    `scipy.cluster.hierarchy.linkage` (`weighted`/WPGMA, `centroid`, `median`,
    plus cross-metric `average`/`complete`/`single`) + `cophenet`.
  - `roc_auc_tied_continuous_scipy`:
    `scipy.stats.mannwhitneyu(cases, controls, method="asymptotic").statistic / (n0 * n1)`
    for empirical ROC AUC on continuous data with ties.
  - `mice_rubin_pooling_statsmodels`:
    `statsmodels.imputation.mice.MICE("y ~ x1 + x2", sm.OLS, imp).fit(n_burnin=5, n_imputations=5)`
    extracting per-imputation `(params[1], bse[1])` as inputs and
    `res.params[1]`, `res.bse[1]`, `res.frac_miss_info[1]` (`lambda = (T - U_bar) / T`)
    as assertions.

Run via:
    PYTHONDONTWRITEBYTECODE=1 uv run --script crates/stats/tests/reference/clustering_kde_roc_oracles.py
"""

from __future__ import annotations

import pathlib
import sys
from typing import Any

import numpy as np
import pandas as pd
from scipy.cluster.hierarchy import cophenet, linkage
from scipy.spatial.distance import pdist
from scipy.stats import mannwhitneyu
import statsmodels.api as sm
from statsmodels.imputation import mice

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

OUT_PATH = REPO_ROOT / "crates" / "stats" / "tests" / "oracles" / "clustering_kde_roc_oracles.json"
GENERATOR_REL = "crates/stats/tests/reference/clustering_kde_roc_oracles.py"


def _approx(abs_tol: float, rel_tol: float) -> dict[str, Any]:
    return {"kind": "approx", "abs_tol": abs_tol, "rel_tol": rel_tol}


def build_hclust_case() -> dict[str, Any]:
    rows = [
        [1.0, 2.0, 0.5],
        [1.4, 2.1, 0.8],
        [4.2, 0.5, 3.1],
        [4.8, 0.9, 2.7],
        [2.5, 5.1, 1.2],
        [3.1, 4.7, 1.9],
        [7.0, 2.8, 0.4],
    ]
    x = np.array(rows, dtype=float)

    d_euc = pdist(x, metric="euclidean")
    d_man = pdist(x, metric="cityblock")
    d_cor = pdist(x, metric="correlation")
    d_cos = pdist(x, metric="cosine")

    z_wpgma = linkage(d_euc, method="weighted")
    z_cent = linkage(d_euc, method="centroid")
    z_med = linkage(d_euc, method="median")
    z_man_avg = linkage(d_man, method="average")
    z_cor_comp = linkage(d_cor, method="complete")
    z_cos_sing = linkage(d_cos, method="single")

    c_wpgma, _ = cophenet(z_wpgma, d_euc)
    c_cent, _ = cophenet(z_cent, d_euc)
    c_med, _ = cophenet(z_med, d_euc)
    c_man_avg, _ = cophenet(z_man_avg, d_man)
    c_cor_comp, _ = cophenet(z_cor_comp, d_cor)
    c_cos_sing, _ = cophenet(z_cos_sing, d_cos)

    return {
        "id": "hclust_remaining_linkages_and_distances_scipy",
        "kind": "tool",
        "source": (
            "crates/stats/tests/reference/clustering_kde_roc_oracles.py "
            "(SciPy 1.18.1 scipy.spatial.distance.pdist + scipy.cluster.hierarchy.linkage + cophenet)"
        ),
        "inputs": {"rows": rows},
        "settings": {},
        "assertions": [
            {"name": "pdist_cityblock", "expected": oracle_io._encode_value(d_man.tolist()), "comparator": _approx(1e-11, 1e-11)},
            {"name": "pdist_correlation", "expected": oracle_io._encode_value(d_cor.tolist()), "comparator": _approx(1e-11, 1e-11)},
            {"name": "pdist_cosine", "expected": oracle_io._encode_value(d_cos.tolist()), "comparator": _approx(1e-11, 1e-11)},
            {"name": "euc_wpgma_heights", "expected": oracle_io._encode_value(z_wpgma[:, 2].tolist()), "comparator": _approx(1e-11, 1e-11)},
            {"name": "euc_wpgma_coph", "expected": oracle_io._encode_value(float(c_wpgma)), "comparator": _approx(1e-11, 1e-11)},
            {"name": "euc_centroid_heights", "expected": oracle_io._encode_value(z_cent[:, 2].tolist()), "comparator": _approx(1e-11, 1e-11)},
            {"name": "euc_centroid_coph", "expected": oracle_io._encode_value(float(c_cent)), "comparator": _approx(1e-11, 1e-11)},
            {"name": "euc_median_heights", "expected": oracle_io._encode_value(z_med[:, 2].tolist()), "comparator": _approx(1e-11, 1e-11)},
            {"name": "euc_median_coph", "expected": oracle_io._encode_value(float(c_med)), "comparator": _approx(1e-11, 1e-11)},
            {"name": "cityblock_average_heights", "expected": oracle_io._encode_value(z_man_avg[:, 2].tolist()), "comparator": _approx(1e-11, 1e-11)},
            {"name": "cityblock_average_coph", "expected": oracle_io._encode_value(float(c_man_avg)), "comparator": _approx(1e-11, 1e-11)},
            {"name": "correlation_complete_heights", "expected": oracle_io._encode_value(z_cor_comp[:, 2].tolist()), "comparator": _approx(1e-11, 1e-11)},
            {"name": "correlation_complete_coph", "expected": oracle_io._encode_value(float(c_cor_comp)), "comparator": _approx(1e-11, 1e-11)},
            {"name": "cosine_single_heights", "expected": oracle_io._encode_value(z_cos_sing[:, 2].tolist()), "comparator": _approx(1e-11, 1e-11)},
            {"name": "cosine_single_coph", "expected": oracle_io._encode_value(float(c_cos_sing)), "comparator": _approx(1e-11, 1e-11)},
        ],
    }


def build_roc_tied_continuous_case() -> dict[str, Any]:
    controls = [1.0, 2.0, 3.0, 3.5, 4.0, 4.0, 5.5, 7.0]
    cases = [3.5, 4.0, 5.0, 5.5, 6.0, 7.5, 8.0, 9.0, 10.0]
    n0, n1 = len(controls), len(cases)
    u_stat = float(mannwhitneyu(cases, controls, method="asymptotic").statistic)
    auc = u_stat / (n0 * n1)

    return {
        "id": "roc_auc_tied_continuous_scipy",
        "kind": "tool",
        "source": (
            "crates/stats/tests/reference/clustering_kde_roc_oracles.py "
            "(SciPy 1.18.1 scipy.stats.mannwhitneyu(cases, controls, method='asymptotic').statistic / (n0 * n1))"
        ),
        "inputs": {"controls": controls, "cases": cases},
        "settings": {},
        "assertions": [
            {"name": "auc", "expected": oracle_io._encode_value(auc), "comparator": _approx(1e-12, 1e-12)},
        ],
    }


def build_mice_statsmodels_case() -> dict[str, Any]:
    data_rng = np.random.default_rng(20260401)
    n = 40
    x1 = np.linspace(1.0, 10.0, n) + data_rng.normal(0.0, 0.3, n)
    x2 = np.sin(np.linspace(0.0, 4.0, n)) * 3.0 + data_rng.normal(0.0, 0.5, n)
    y = 2.0 + 1.5 * x1 - 0.8 * x2 + data_rng.normal(0.0, 1.2, n)
    df = pd.DataFrame({"y": y, "x1": x1, "x2": x2})
    df.loc[[2, 7, 14, 21, 29, 35], "y"] = np.nan
    df.loc[[5, 11, 19, 27, 33], "x1"] = np.nan
    df.loc[[3, 16, 25], "x2"] = np.nan

    imp = mice.MICEData(df, rng=12345)
    mi = mice.MICE("y ~ x1 + x2", sm.OLS, imp)
    res = mi.fit(n_burnin=5, n_imputations=5)

    per_imp_params = [float(r.params.iloc[1]) for r in mi.results_list]
    per_imp_bse = [float(r.bse.iloc[1]) for r in mi.results_list]
    pooled_estimate = float(res.params[1])
    pooled_se = float(res.bse[1])
    frac_miss_info = float(res.frac_miss_info[1])

    return {
        "id": "mice_rubin_pooling_statsmodels",
        "kind": "tool",
        "source": (
            "crates/stats/tests/reference/clustering_kde_roc_oracles.py "
            "(statsmodels 0.15.0 statsmodels.imputation.mice.MICE('y ~ x1 + x2', sm.OLS, imp).fit(n_burnin=5, n_imputations=5))"
        ),
        "inputs": {
            "estimates": oracle_io._encode_value(per_imp_params),
            "bse": oracle_io._encode_value(per_imp_bse),
        },
        "settings": {"n_burnin": 5, "n_imputations": 5, "term": "x1"},
        "notes": (
            "statsmodels MICE.fit() reports frac_miss_info = (T - U_bar) / T = (1 + 1/m)*B / T, "
            "which is Rubin's asymptotic missing-information proportion lambda."
        ),
        "assertions": [
            {"name": "estimate", "expected": oracle_io._encode_value(pooled_estimate), "comparator": _approx(1e-12, 1e-12)},
            {"name": "pooled_se", "expected": oracle_io._encode_value(pooled_se), "comparator": _approx(1e-12, 1e-12)},
            {"name": "frac_miss_info", "expected": oracle_io._encode_value(frac_miss_info), "comparator": _approx(1e-12, 1e-12)},
        ],
    }


def main() -> None:
    out_path = pathlib.Path(sys.argv[1]) if len(sys.argv) >= 2 else OUT_PATH
    case_file: dict[str, Any] = {
        "schema_version": 1,
        "generator": GENERATOR_REL,
        "versions": {},
        "notes": (
            "Independent SciPy 1.18.1 + statsmodels 0.15.0 D1 tool oracles for hierarchical clustering "
            "(WPGMA, Centroid, Median, Manhattan, Pearson, Cosine + cophenetic r), tied-continuous ROC AUC, "
            "and statsmodels MICE Rubin pooling."
        ),
        "cases": [
            build_hclust_case(),
            build_roc_tied_continuous_case(),
            build_mice_statsmodels_case(),
        ],
    }
    oracle_io.record_versions(case_file, packages=("numpy", "pandas", "scipy", "statsmodels"))
    oracle_io.save_case_file(out_path, case_file)
    print(f"Wrote {out_path} ({len(case_file['cases'])} cases)")


if __name__ == "__main__":
    main()
