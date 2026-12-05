# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "numpy==2.5.5",
#   "scipy==1.18.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent black-box SciPy ODR (Boggs & Rogers 1990) Deming regression oracle generator.

Note: `scipy.odr` is deprecated in SciPy 1.18+ (emitting a `DeprecationWarning` and
slated for removal in a future SciPy release; see `odrpack` upstream). Each fit here
is also cross-checked against exact centered weighted LAPACK SVD (`fit_deming_svd`).

Updates `crates/fit/tests/oracles/deming_scipy_odr.json` in place.

Run with:
    uv run --script crates/fit/tests/reference/r18_5_deming_scipy_odr.py
"""

from __future__ import annotations

import pathlib
import sys
import warnings

import numpy as np
from scipy import odr, stats

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402


def fit_deming_svd(x: np.ndarray, y: np.ndarray, lam: float) -> tuple[float, float]:
    xm, ym = float(np.mean(x)), float(np.mean(y))
    _, _, vt = np.linalg.svd(np.column_stack([(x - xm) / np.sqrt(lam), y - ym]), full_matrices=False)
    v = vt[-1]
    slope = float(-(v[0] / np.sqrt(lam)) / v[1])
    intercept = float(ym - slope * xm)
    return slope, intercept


def fit_deming_odr(x: np.ndarray, y: np.ndarray, lam: float) -> tuple[float, float, float]:
    xm, ym = float(np.mean(x)), float(np.mean(y))
    xc, yc = x - xm, y - ym
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", DeprecationWarning)
        data = odr.RealData(xc, yc, sx=np.sqrt(lam), sy=1.0)
        inst = odr.ODR(data, odr.unilinear, beta0=[1.0, 0.0], sstol=1e-15, partol=1e-15, maxit=1000)
        inst.set_job(deriv=2)
        out = inst.run()
    slope = float(out.beta[0])
    intercept = float(out.beta[1] + ym - slope * xm)
    svd_slope, svd_intercept = fit_deming_svd(x, y, lam)
    assert abs(slope - svd_slope) < 1e-7 and abs(intercept - svd_intercept) < 1e-7, (
        f"ODR vs SVD mismatch: ({slope}, {intercept}) vs ({svd_slope}, {svd_intercept})"
    )
    n = len(x)
    rss_orth = float(np.sum((y - (svd_intercept + svd_slope * x)) ** 2) / (1.0 + lam * svd_slope**2))
    syx = float(np.sqrt(rss_orth / (n - 2)))
    return svd_slope, svd_intercept, syx


def deming_with_jackknife(x: np.ndarray, y: np.ndarray, lam: float) -> dict:
    n = len(x)
    slope, intercept, syx = fit_deming_odr(x, y, lam)
    js = np.empty(n)
    ji = np.empty(n)
    for i in range(n):
        mask = np.ones(n, dtype=bool)
        mask[i] = False
        js[i], ji[i], _ = fit_deming_odr(x[mask], y[mask], lam)
    se_s = float(np.sqrt((n - 1) / n * np.sum((js - js.mean()) ** 2)))
    se_i = float(np.sqrt((n - 1) / n * np.sum((ji - ji.mean()) ** 2)))
    t_c = float(stats.t.ppf(0.975, df=n - 2))
    return {
        "lambda": float(lam),
        "slope": slope,
        "intercept": intercept,
        "se_slope": se_s,
        "se_intercept": se_i,
        "ci_slope_lo": slope - t_c * se_s,
        "ci_slope_hi": slope + t_c * se_s,
        "ci_intercept_lo": intercept - t_c * se_i,
        "ci_intercept_hi": intercept + t_c * se_i,
        "sy_x": syx,
        "x_intercept": -intercept / slope,
    }


def main() -> None:
    case_path = (
        pathlib.Path(sys.argv[1])
        if len(sys.argv) > 1
        else REPO_ROOT / "crates" / "fit" / "tests" / "oracles" / "deming_scipy_odr.json"
    )
    cf = oracle_io.load_case_file(case_path)

    for cid in ("deming_lambda_1", "deming_lambda_4", "deming_lambda_0_25"):
        inp = oracle_io.get_inputs(cf, cid)
        st = oracle_io.get_settings(cf, cid)
        d = deming_with_jackknife(np.array(inp["x"], dtype=float), np.array(inp["y"], dtype=float), float(st["lambda"]))
        oracle_io.set_expected_many(cf, cid, d)

    inp2 = oracle_io.get_inputs(cf, "deming_equal_error_y_1_plus_2x")
    off = float(inp2["offset"])
    xs, ys = [], []
    for xk in inp2["centers_x"]:
        yk = 1.0 + 2.0 * float(xk)
        xs.extend([float(xk) + off, float(xk) - off, float(xk), float(xk)])
        ys.extend([yk, yk, yk + off, yk - off])
    d2 = deming_with_jackknife(np.array(xs), np.array(ys), 1.0)
    oracle_io.set_expected_many(
        cf,
        "deming_equal_error_y_1_plus_2x",
        {k: d2[k] for k in ("slope", "intercept", "se_slope", "se_intercept")},
    )

    oracle_io.record_versions(cf, packages=("numpy", "scipy"))
    oracle_io.save_case_file(case_path, cf)
    print(f"Updated {case_path}")


if __name__ == "__main__":
    main()
