#!/usr/bin/env python3
# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
#   "numpy==2.5.5",
#   "pandas==3.1.2",
#   "scipy==1.18.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent Python D1 oracle generator for formula windows, conditional aggregates,
and scalar built-in functions in `curvebook-transform`.

Uses only pinned `pandas 3.1.2`, `numpy 2.5.5`, `scipy 1.18.1`, and 80-digit `mpmath 1.4.1`.

Run from repository root:
    PYTHONDONTWRITEBYTECODE=1 uv run --script crates/transform/tests/reference/transform_window_prune_oracles.py
"""

from __future__ import annotations

import pathlib
import sys
from typing import Any

import mpmath
import numpy as np
import pandas as pd
from scipy import special, stats

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

ORACLE_PATH = REPO_ROOT / "crates" / "transform" / "tests" / "oracles" / "transform_window_prune_oracles.json"


def _mk_assertion(name: str, expected: Any, comparator: dict[str, Any]) -> dict[str, Any]:
    return {
        "name": name,
        "expected": oracle_io._encode_value(expected),
        "comparator": comparator,
    }


def build_window_functions_case() -> dict[str, Any]:
    """Black-box pandas 3.1.2 reference for partitioned/ordered window & rolling functions."""
    g_col = ["A", "A", "A", "A", "B", "B", "B", "B"]
    x_col = [3.0, 1.0, 4.0, 2.0, 2.0, 4.0, 1.0, 3.0]
    y_col = [2.0, 4.0, 2.0, 5.0, 4.0, 3.0, 6.0, 3.0]

    df = pd.DataFrame({"G": g_col, "X": x_col, "Y": y_col})
    ordered = df.sort_values(["G", "X"], kind="mergesort")

    row_number = (
        ordered.groupby("G", sort=False).cumcount().add(1).astype(float).reindex(df.index).tolist()
    )
    rank_midrank = df["Y"].rank(method="average").astype(float).tolist()
    rank_sql = df["Y"].rank(method="min").astype(float).tolist()
    dense_rank = df["Y"].rank(method="dense").astype(float).tolist()
    zscore_y = ((df["Y"] - df["Y"].mean()) / df["Y"].std(ddof=1)).astype(float).tolist()
    cumprod_gx = (
        ordered.groupby("G", sort=False)["Y"].cumprod().astype(float).reindex(df.index).tolist()
    )
    cummean_gx = (
        ordered.groupby("G", sort=False)["Y"]
        .expanding()
        .mean()
        .droplevel(0)
        .astype(float)
        .reindex(df.index)
        .tolist()
    )
    lag_y_1 = df["Y"].shift(1, fill_value=-99.0).astype(float).tolist()
    lead_y_2 = df["Y"].shift(-2, fill_value=-99.0).astype(float).tolist()
    rolling_mean_3 = (
        df["Y"].rolling(window=3, min_periods=3).mean().fillna(-999.0).astype(float).tolist()
    )
    rolling_sum_3 = (
        df["Y"].rolling(window=3, min_periods=3).sum().fillna(-999.0).astype(float).tolist()
    )

    rel_12 = {"kind": "rel", "tol": 1e-12}
    return {
        "id": "formula_window_functions_pandas",
        "kind": "tool",
        "source": "crates/transform/tests/reference/transform_window_prune_oracles.py (pandas 3.1.2 groupby/rank/expanding/shift/rolling)",
        "inputs": {"G": g_col, "X": x_col, "Y": y_col},
        "settings": {"rolling_missing_sentinel": -999.0},
        "assertions": [
            _mk_assertion("row_number_over_g_x", row_number, rel_12),
            _mk_assertion("rank_midrank_y", rank_midrank, rel_12),
            _mk_assertion("rank_sql_over_y", rank_sql, rel_12),
            _mk_assertion("dense_rank_y", dense_rank, rel_12),
            _mk_assertion("zscore_y", zscore_y, rel_12),
            _mk_assertion("cumprod_over_g_x", cumprod_gx, rel_12),
            _mk_assertion("cummean_over_g_x", cummean_gx, rel_12),
            _mk_assertion("lag_y_1_default", lag_y_1, rel_12),
            _mk_assertion("lead_y_2_default", lead_y_2, rel_12),
            _mk_assertion("rolling_mean_y_3", rolling_mean_3, rel_12),
            _mk_assertion("rolling_sum_y_3", rolling_sum_3, rel_12),
        ],
    }


def build_conditional_aggregates_case() -> dict[str, Any]:
    """Black-box pandas 3.1.2 + scipy.stats.sem + numpy.quantile reference for conditional aggregates."""
    x_col = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0]
    y_col: list[float | None] = [10.0, 12.0, 15.0, None, 22.0, 18.0, 31.0, 27.0, None]
    label_col: list[str | None] = ["a", "b", "c", "d", "e", None, "g", "h", "i"]

    df = pd.DataFrame({"X": x_col, "Y": y_col, "Label": label_col})
    mask = df["X"] > 2.0
    y_cond = df.loc[mask, "Y"].dropna()
    label_cond = df.loc[mask, "Label"].replace("", pd.NA).dropna()
    y_all = df["Y"].dropna()
    y_all_np = y_all.to_numpy(dtype=np.float64)

    rel_12 = {"kind": "rel", "tol": 1e-12}
    exact = {"kind": "exact"}
    return {
        "id": "formula_conditional_aggregates_pandas",
        "kind": "tool",
        "source": "crates/transform/tests/reference/transform_window_prune_oracles.py (pandas 3.1.2 + scipy.stats.sem + numpy.quantile)",
        "inputs": {"X": x_col, "Y": y_col, "Label": label_col},
        "settings": {"threshold_x": 2.0, "percentile_p": 30.0},
        "assertions": [
            _mk_assertion("countif_y_x_gt_2", float(y_cond.count()), exact),
            _mk_assertion("countaif_label_x_gt_2", float(label_cond.count()), exact),
            _mk_assertion("sumif_y_x_gt_2", float(y_cond.sum()), rel_12),
            _mk_assertion("meanif_y_x_gt_2", float(y_cond.mean()), rel_12),
            _mk_assertion("minif_y_x_gt_2", float(y_cond.min()), rel_12),
            _mk_assertion("maxif_y_x_gt_2", float(y_cond.max()), rel_12),
            _mk_assertion("sdif_y_x_gt_2", float(y_cond.std(ddof=1)), rel_12),
            _mk_assertion("semif_y_x_gt_2", float(stats.sem(y_cond.to_numpy(dtype=np.float64), ddof=1)), rel_12),
            _mk_assertion("var_y", float(y_all.var(ddof=1)), rel_12),
            _mk_assertion("percentile_y_30_type6", float(np.quantile(y_all_np, 0.30, method="weibull")), rel_12),
            _mk_assertion("percentile_y_30_type7", float(np.quantile(y_all_np, 0.30, method="linear")), rel_12),
        ],
    }


def build_scalar_builtins_case() -> dict[str, Any]:
    """Independent SciPy 1.18.1 + 80-digit mpmath 1.4.1 reference for scalar formula built-ins."""
    mpmath.mp.dps = 80
    mp = mpmath.mp

    # Compute 80-digit mpmath reference values and cross-check every item against SciPy / NumPy.
    pairs: list[tuple[str, float, float, float]] = [
        ("log2_12", float(mp.log(12, 2)), float(np.log2(12.0)), 1e-13),
        ("exp10_1_5", float(mp.power(10, mp.mpf("1.5"))), float(special.exp10(1.5)), 1e-13),
        ("logit_0_2", float(mp.log(mp.mpf("0.2") / mp.mpf("0.8"))), float(special.logit(0.2)), 1e-13),
        ("probit_0_975", float(5 + mp.sqrt(2) * mp.erfinv(2 * mp.mpf("0.975") - 1)), float(5.0 + stats.norm.ppf(0.975)), 1e-12),
        ("norm_ppf_0_975", float(mp.sqrt(2) * mp.erfinv(2 * mp.mpf("0.975") - 1)), float(stats.norm.ppf(0.975)), 1e-12),
        ("arcsin_sqrt_0_25", float(mp.asin(mp.sqrt(mp.mpf("0.25")))), float(np.arcsin(np.sqrt(0.25))), 1e-13),
        ("asin_0_5", float(mp.asin(mp.mpf("0.5"))), float(np.arcsin(0.5)), 1e-13),
        ("acos_0_5", float(mp.acos(mp.mpf("0.5"))), float(np.arccos(0.5)), 1e-13),
        ("atan_1", float(mp.atan(mp.mpf("1"))), float(np.arctan(1.0)), 1e-13),
        ("atan2_1_neg1", float(mp.atan2(1, -1)), float(np.arctan2(1.0, -1.0)), 1e-13),
        ("sinh_1_2", float(mp.sinh(mp.mpf("1.2"))), float(np.sinh(1.2)), 1e-13),
        ("cosh_1_2", float(mp.cosh(mp.mpf("1.2"))), float(np.cosh(1.2)), 1e-13),
        ("tanh_1_2", float(mp.tanh(mp.mpf("1.2"))), float(np.tanh(1.2)), 1e-13),
        ("arcsinh_2", float(mp.asinh(mp.mpf("2"))), float(np.arcsinh(2.0)), 1e-13),
        ("arccosh_2", float(mp.acosh(mp.mpf("2"))), float(np.arccosh(2.0)), 1e-13),
        ("arctanh_0_5", float(mp.atanh(mp.mpf("0.5"))), float(np.arctanh(0.5)), 1e-13),
        ("cbrt_neg27", float(-mp.cbrt(27)), float(special.cbrt(-27.0)), 1e-13),
        ("erf_0_7", float(mp.erf(mp.mpf("0.7"))), float(special.erf(0.7)), 1e-13),
        ("erfc_0_7", float(mp.erfc(mp.mpf("0.7"))), float(special.erfc(0.7)), 1e-13),
        ("gammaln_5_5", float(mp.loggamma(mp.mpf("5.5"))), float(special.gammaln(5.5)), 1e-12),
        ("psi_3_5", float(mp.psi(0, mp.mpf("3.5"))), float(special.digamma(3.5)), 1e-12),
        ("hyp1f1_1_5_2_5_0_8", float(mp.hyp1f1(mp.mpf("1.5"), mp.mpf("2.5"), mp.mpf("0.8"))), float(special.hyp1f1(1.5, 2.5, 0.8)), 1e-11),
        ("confluent_u_1_5_2_5_1_2", float(mp.hyperu(mp.mpf("1.5"), mp.mpf("2.5"), mp.mpf("1.2"))), float(special.hyperu(1.5, 2.5, 1.2)), 1e-11),
        ("hyp2f1_0_5_1_5_2_5_0_4", float(mp.hyp2f1(mp.mpf("0.5"), mp.mpf("1.5"), mp.mpf("2.5"), mp.mpf("0.4"))), float(special.hyp2f1(0.5, 1.5, 2.5, 0.4)), 1e-11),
    ]

    assertions = []
    for name, mp_val, sp_val, rel_tol in pairs:
        rel_diff = abs(mp_val - sp_val) / max(1.0, abs(mp_val))
        assert rel_diff < 1e-14, f"{name}: mpmath ({mp_val}) vs scipy/numpy ({sp_val}) diff={rel_diff}"
        assertions.append(_mk_assertion(name, mp_val, {"kind": "rel", "tol": rel_tol}))

    return {
        "id": "formula_scalar_builtins_scipy_mpmath",
        "kind": "tool",
        "source": "crates/transform/tests/reference/transform_window_prune_oracles.py (scipy 1.18.1 + 80-digit mpmath 1.4.1 cross-checked)",
        "inputs": {},
        "settings": {"mpmath_dps": 80},
        "assertions": assertions,
    }


def main() -> None:
    case_path = pathlib.Path(sys.argv[1]) if len(sys.argv) >= 2 else ORACLE_PATH
    cf: dict[str, Any] = {
        "schema_version": 1,
        "generator": "crates/transform/tests/reference/transform_window_prune_oracles.py",
        "versions": {},
        "notes": "Black-box pandas 3.1.2, numpy 2.5.5, scipy 1.18.1, and 80-digit mpmath 1.4.1 D1 oracles for formula window functions, conditional aggregates, and scalar built-ins.",
        "cases": [
            build_window_functions_case(),
            build_conditional_aggregates_case(),
            build_scalar_builtins_case(),
        ],
    }
    oracle_io.record_versions(cf, packages=("mpmath", "numpy", "pandas", "scipy"))
    oracle_io.save_case_file(case_path, cf)
    print(f"Wrote {case_path} ({len(cf['cases'])} cases, versions={cf['versions']})")


if __name__ == "__main__":
    main()
