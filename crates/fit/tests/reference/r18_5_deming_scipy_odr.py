"""Independent black-box SciPy ODR (Boggs & Rogers 1990) Deming regression reference.

Verifies:
1. `crates/fit/tests/core_suite/d1_r18_5_linear_deming.rs` (lambda in {1.0, 4.0, 0.25},
   including leave-one-out jackknife SE & 95% CI via `scipy.odr.ODR`).
2. `crates/fit/tests/core_suite/d1_nist_and_pharma_oracles.rs` (equal-error Deming
   fixture around Y = 1 + 2*X).

Run with:
    uv run --with scipy --with numpy python3 crates/fit/tests/reference/r18_5_deming_scipy_odr.py
"""

import numpy as np
from scipy import odr, stats


def fit_deming_odr(x: np.ndarray, y: np.ndarray, lam: float) -> tuple[float, float, float]:
    # CurveBook convention: lambda = Var(error_x) / Var(error_y) in Deming (1943):
    # minimize sum_i (y_i - a - b*x_i)^2 / (1 + lambda * b^2).
    # In scipy.odr, orthogonal residual minimizes sum_i (we*(y_i - y*)^2 + wd*(x_i - x*)^2),
    # which for linear y* = b*x* + a equals sum_i (y_i - a - b*x_i)^2 / (1/we + b^2/wd).
    # Setting we = 1.0 and wd = 1.0 / lambda matches 1 + lambda * b^2 identically!
    data = odr.RealData(x, y, sx=np.sqrt(lam), sy=1.0)
    model = odr.unilinear
    out = odr.ODR(data, model, beta0=[1.0, 0.0]).run()
    slope, intercept = float(out.beta[0]), float(out.beta[1])
    # Orthogonal residual SD: sqrt(sum((y - (a + b*x))^2) / ((1 + lam * b^2) * (n - 2)))
    n = len(x)
    rss_orth = float(np.sum((y - (intercept + slope * x)) ** 2) / (1.0 + lam * slope**2))
    syx = float(np.sqrt(rss_orth / (n - 2)))
    return slope, intercept, syx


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
        "slope": slope,
        "intercept": intercept,
        "se_slope": se_s,
        "se_intercept": se_i,
        "ci_slope": (slope - t_c * se_s, slope + t_c * se_s),
        "ci_intercept": (intercept - t_c * se_i, intercept + t_c * se_i),
        "sy_x": syx,
        "x_intercept": -intercept / slope,
    }


def main() -> None:
    x_dem = np.array([10.2, 19.8, 30.5, 39.7, 51.0, 59.4, 70.6, 80.1])
    y_dem = np.array([11.5, 22.1, 31.8, 43.2, 54.0, 62.7, 74.9, 85.2])
    print("=== 1. r18_5_linear_deming (scipy.odr) ===")
    for lam in [1.0, 4.0, 0.25]:
        d = deming_with_jackknife(x_dem, y_dem, lam)
        print(f"--- lambda = {lam:.4f} ---")
        print(f"slope        = {d['slope']:.15f}")
        print(f"intercept    = {d['intercept']:.15f}")
        print(f"se_slope     = {d['se_slope']:.15f}")
        print(f"se_intercept = {d['se_intercept']:.15f}")
        print(f"ci_slope     = [{d['ci_slope'][0]:.15f}, {d['ci_slope'][1]:.15f}]")
        print(f"ci_intercept = [{d['ci_intercept'][0]:.15f}, {d['ci_intercept'][1]:.15f}]")
        print(f"sy_x         = {d['sy_x']:.15f}")
        print(f"x_intercept  = {d['x_intercept']:.15f}")

    print("\n=== 2. d1_nist_and_pharma_oracles Deming fixture (scipy.odr, lambda=1.0) ===")
    xs, ys = [], []
    for xk in [-3.0, -1.0, 1.0, 3.0]:
        yk = 1.0 + 2.0 * xk
        xs.extend([xk + 1.5, xk - 1.5, xk, xk])
        ys.extend([yk, yk, yk + 1.5, yk - 1.5])
    d2 = deming_with_jackknife(np.array(xs), np.array(ys), 1.0)
    print(f"slope        = {d2['slope']:.15f}")
    print(f"intercept    = {d2['intercept']:.15f}")
    print(f"se_slope     = {d2['se_slope']:.15f}")
    print(f"se_intercept = {d2['se_intercept']:.15f}")


if __name__ == "__main__":
    main()
