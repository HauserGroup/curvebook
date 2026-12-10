# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Generate the two numerical fitting references with mpmath.

Run with:
    uv run --script crates/fit/tests/reference/non_nist_fits.py

The Rust tests load stored values offline from `crates/fit/tests/oracles/non_nist_fitting.json`.
An optional argument selects at least 80 decimal digits for a reproducibility check.
"""

import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

ORACLE_PATH = REPO_ROOT / "crates" / "fit" / "tests" / "oracles" / "non_nist_fitting_mpmath.json"

mp.dps = int(sys.argv[1]) if len(sys.argv) > 1 else 80
if mp.dps < 80:
    raise ValueError("use at least 80 decimal digits for the stationarity solve")


def show(label, values):
    print(label)
    print(", ".join(format(float(value), ".17g") for value in values))


def summarize(label, params, observed, fitted, jacobian, weights):
    residuals = observed - fitted
    rss = (residuals.T * residuals)[0]
    objective = (residuals.T * weights * residuals)[0]
    information = jacobian.T * weights * jacobian
    df = len(observed) - len(params)
    variance = objective / df
    covariance = mp.inverse(information) * variance
    ses = [mp.sqrt(covariance[i, i]) for i in range(len(params))]
    show(label + " estimates", params)
    show(label + " SEs", ses)
    show(label + " fitted", fitted)
    show(label + " RSS and objective", [rss, objective])
    return {
        "params": [float(v) for v in params],
        "ses": [float(v) for v in ses],
        "fitted": [float(v) for v in fitted],
        "df": float(df),
        "rss": float(rss),
        "weighted_ss": float(objective),
    }


def weighted_gaussian(cf):
    inp = oracle_io.get_inputs(cf, "weighted_gaussian_inverse_x2")
    xs = [mp.mpf(repr(v)) for v in inp["x"]]
    ys = mp.matrix([mp.mpf(repr(v)) for v in inp["y"]])
    weights = mp.diag([1 / x**2 for x in xs])

    def predictions_and_jacobian(baseline, amplitude, center, sigma):
        z = [(x - center) / sigma for x in xs]
        kernel = [mp.exp(-(q**2) / 2) for q in z]
        fitted = mp.matrix([baseline + amplitude * k for k in kernel])
        jacobian = mp.matrix(
            [[1, k, amplitude * k * q / sigma, amplitude * k * q**2 / sigma] for k, q in zip(kernel, z)]
        )
        return fitted, jacobian

    def score(*params):
        fitted, jacobian = predictions_and_jacobian(*params)
        return jacobian.T * weights * (fitted - ys)

    # Solve the weighted least-squares stationarity equations instead of
    # running the production Levenberg–Marquardt iteration.
    params = mp.findroot(score, (2, 8, 5, mp.mpf("1.5")), tol=mp.mpf("1e-60"))
    fitted, jacobian = predictions_and_jacobian(*params)
    res = summarize("Gaussian", params, ys, fitted, jacobian, weights)
    names = ("Baseline", "Amplitude", "Mean", "SD")
    updates = {}
    for name, est, se in zip(names, res["params"], res["ses"]):
        updates[f"param.{name}.est"] = est
        updates[f"param.{name}.se"] = se
    updates["fitted"] = res["fitted"]
    updates["df"] = res["df"]
    updates["rss"] = res["rss"]
    updates["weighted_ss"] = res["weighted_ss"]
    oracle_io.set_expected_many(cf, "weighted_gaussian_inverse_x2", updates)


def fixed_knot_segmental(cf):
    inp = oracle_io.get_inputs(cf, "fixed_knot_segmental_linear")
    settings = oracle_io.get_settings(cf, "fixed_knot_segmental_linear")
    xs = [mp.mpf(repr(v)) for v in inp["x"]]
    ys = mp.matrix([mp.mpf(repr(v)) for v in inp["y"]])
    join = mp.mpf(repr(settings["x0"]))
    # With a fixed join the two-slope model is linear in the free parameters.
    design = mp.matrix([[1, min(x, join), max(0, x - join)] for x in xs])
    params, _ = mp.qr_solve(design, ys)
    res = summarize("Segmental", params, ys, design * params, design, mp.eye(len(xs)))
    names = ("Intercept1", "Slope1", "Slope2")
    updates = {}
    for name, est, se in zip(names, res["params"], res["ses"]):
        updates[f"param.{name}.est"] = est
        updates[f"param.{name}.se"] = se
    updates["fitted"] = res["fitted"]
    updates["x0"] = float(join)
    updates["df"] = res["df"]
    updates["rss"] = res["rss"]
    oracle_io.set_expected_many(cf, "fixed_knot_segmental_linear", updates)


if __name__ == "__main__":
    cf = oracle_io.load_case_file(ORACLE_PATH)
    weighted_gaussian(cf)
    fixed_knot_segmental(cf)
    oracle_io.record_versions(cf, packages=("mpmath",))
    oracle_io.save_case_file(ORACLE_PATH, cf)
