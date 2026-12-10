# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "numpy==2.5.5",
#   "scipy==1.18.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent black-box SciPy oracle generator for Predicted-Y IRLS weighting.

At convergence, iteratively reweighted least squares with weights 1/|Y_hat|^k solves the
quasi-likelihood score equation

    U(beta) = sum_i (y_i - mu_i) / |mu_i|^k * d mu_i / d beta = 0

(Wedderburn 1974, Biometrika 61(3):439-447; McCullagh & Nelder 1989, Generalized Linear
Models, 2nd ed., ch. 9; Carroll & Ruppert 1988, Transformation and Weighting in Regression,
ch. 2). This generator solves U(beta) = 0 with MINPACK's Powell hybrid root finder
(`scipy.optimize.root`, method "hybr") instead of reweighting, then refits with
`scipy.optimize.curve_fit` using weights frozen at the root: the refit must return the same
estimates (the fixed-point property) and supplies the covariance matrix scaled by the
residual variance (Pearson chi-square / (n - p)).

As a cross-check, the same route must reproduce the `nlme::gls(varPower(fixed = 1))` estimates
recorded in `solver_weighting_rout.json` (`predicted_y_straight_line_mle_vs_irls`).

Updates `crates/fit/tests/oracles/predicted_y_quasi_score.json` in place.

Run with:
    uv run --script crates/fit/tests/reference/predicted_y_quasi_score.py
"""

from __future__ import annotations

import pathlib
import sys
from collections.abc import Callable

import numpy as np
from scipy import optimize

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

ORACLES_DIR = REPO_ROOT / "crates" / "fit" / "tests" / "oracles"

Model = Callable[[np.ndarray, np.ndarray], np.ndarray]


def one_phase_decay(x: np.ndarray, b: np.ndarray) -> np.ndarray:
    y0, plateau, k = b
    return (y0 - plateau) * np.exp(-k * x) + plateau


def one_phase_decay_jac(x: np.ndarray, b: np.ndarray) -> np.ndarray:
    y0, plateau, k = b
    e = np.exp(-k * x)
    return np.column_stack([e, 1.0 - e, -(y0 - plateau) * x * e])


def line(x: np.ndarray, b: np.ndarray) -> np.ndarray:
    return b[0] + b[1] * x


def line_jac(x: np.ndarray, b: np.ndarray) -> np.ndarray:
    return np.column_stack([np.ones_like(x), x])


def quasi_score_fit(x: np.ndarray, y: np.ndarray, power: float, f: Model, jac: Model, start: np.ndarray) -> dict[str, np.ndarray | float]:
    def score(b: np.ndarray) -> np.ndarray:
        mu = f(x, b)
        return jac(x, b).T @ ((y - mu) / np.abs(mu) ** power)

    sol = optimize.root(score, start, method="hybr", options={"xtol": 1e-14})
    beta = sol.x
    scale = np.linalg.norm(jac(x, beta).T @ (np.abs(y) / np.abs(f(x, beta)) ** power))
    assert np.linalg.norm(score(beta)) <= 1e-12 * scale, f"score not zero at root: {score(beta)} ({sol.message})"

    sigma = np.abs(f(x, beta)) ** (power / 2.0)
    popt, pcov = optimize.curve_fit(
        lambda xx, *b: f(xx, np.array(b)), x, y, p0=beta, sigma=sigma, absolute_sigma=False,
        jac=lambda xx, *b: jac(xx, np.array(b)), xtol=1e-15, ftol=1e-15, gtol=1e-15,
    )
    assert np.allclose(popt, beta, rtol=1e-9, atol=0.0), f"frozen-weight refit moved: {popt} vs {beta}"
    weighted_ss = float(np.sum((y - f(x, beta)) ** 2 / sigma**2))
    return {"beta": beta, "se": np.sqrt(np.diag(pcov)), "weighted_ss": weighted_ss}


def check_against_gls() -> None:
    cf = oracle_io.load_case_file(ORACLES_DIR / "solver_weighting_rout.json")
    case = oracle_io.get_case(cf, "predicted_y_straight_line_mle_vs_irls")
    x = np.array(case["inputs"]["x"], dtype=float)
    y = np.array(case["inputs"]["y"], dtype=float)
    expected = {a["name"]: a["expected"] for a in case["assertions"]}
    start = np.polyfit(x, y, 1)[::-1]
    out = quasi_score_fit(x, y, 2.0, line, line_jac, start)
    gls = np.array([expected["irls_intercept"], expected["irls_slope"]])
    assert np.allclose(out["beta"], gls, rtol=0.0, atol=1e-6), f"quasi-score root {out['beta']} disagrees with nlme::gls {gls}"


def main() -> None:
    check_against_gls()
    path = ORACLES_DIR / "predicted_y_quasi_score.json"
    cf = oracle_io.load_case_file(path)
    for case in cf["cases"]:
        x = np.array(case["inputs"]["x"], dtype=float)
        y = np.array(case["inputs"]["y"], dtype=float)
        power = float(case["settings"]["power"])
        start = optimize.curve_fit(lambda xx, a, c, k: one_phase_decay(xx, np.array([a, c, k])), x, y, p0=[110.0, 10.0, 0.3])[0]
        out = quasi_score_fit(x, y, power, one_phase_decay, one_phase_decay_jac, start)
        beta, se = out["beta"], out["se"]
        oracle_io.set_expected_many(
            cf,
            case["id"],
            {
                "Y0": float(beta[0]),
                "Plateau": float(beta[1]),
                "K": float(beta[2]),
                "weighted_ss": out["weighted_ss"],
                "Y0.se": float(se[0]),
                "Plateau.se": float(se[1]),
                "K.se": float(se[2]),
            },
        )
    cf["versions"] = {}
    oracle_io.record_versions(cf, packages=("numpy", "scipy"))
    oracle_io.save_case_file(path, cf)
    print(f"Updated {path} ({len(cf['cases'])} cases)")


if __name__ == "__main__":
    main()
