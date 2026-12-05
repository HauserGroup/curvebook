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
"""Independent SciPy + statsmodels Anderson-Darling normality oracle generator.

Closes the `crates/fit/src/diagnostics.rs::anderson_darling_test` D1 gap (R28.7):
computes unadjusted `A^2` via `scipy.stats.anderson(x, dist="norm", method="interpolate")`,
applies Stephens' (1974) case-3 factor `(1 + 0.75/n + 2.25/n^2)` for `A*^2`, and
cross-checks `A^2` and the D'Agostino & Stephens (1986) p-value via
`statsmodels.stats.diagnostic.normal_ad`.

Run with:
    uv run --script crates/fit/tests/reference/residual_normality_anderson_darling.py [case_file.json]
"""

from __future__ import annotations

import pathlib
import sys

import numpy as np
from scipy import stats
from statsmodels.stats.diagnostic import normal_ad

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parents[3] / "testkit" / "reference"))
import oracle_io  # noqa: E402


def main() -> None:
    default_path = pathlib.Path("crates/fit/tests/oracles/residual_normality_anderson_darling.json")
    case_path = pathlib.Path(sys.argv[1]) if len(sys.argv) >= 2 else default_path
    cf = oracle_io.load_case_file(case_path)

    for case_id in ("anderson_darling_near_normal_residuals", "anderson_darling_skewed_residuals"):
        vals = [float(v) for v in oracle_io.get_inputs(cf, case_id)["values"]]
        n = len(vals)
        ad_res = stats.anderson(vals, dist="norm", method="interpolate")
        a2_scipy = float(ad_res.statistic)
        a2_sm, p_sm = normal_ad(np.asarray(vals, dtype=float))
        assert abs(a2_scipy - float(a2_sm)) < 1e-12, f"{case_id}: SciPy A2={a2_scipy} != statsmodels A2={a2_sm}"
        a2_star = a2_scipy * (1.0 + 0.75 / n + 2.25 / (n * n))
        p_val = float(p_sm)
        oracle_io.set_expected_many(
            cf,
            case_id,
            {
                "statistic": a2_star,
                "p_value": p_val,
                "passed": p_val >= 0.05,
            },
        )

    oracle_io.record_versions(cf, packages=("numpy", "scipy", "statsmodels"))
    oracle_io.save_case_file(case_path, cf)


if __name__ == "__main__":
    main()
