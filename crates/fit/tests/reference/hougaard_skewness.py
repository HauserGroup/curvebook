# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
#   "numpy==2.5.5",
#   "scipy==1.18.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent high-precision oracle generator for Hougaard skewness of multi-parameter fits.

Hougaard (1985, J. R. Stat. Soc. B 47(1):103-114) measures the nonlinearity of a parameter by the
skewness g1 of its least-squares estimate, to leading order in the error SD sigma, when the errors are
Gaussian. Ratkowsky (1990, Handbook of Nonlinear Regression Models, ch. 2) uses it to rate parameters
as close to linear (|g1| < 0.1) or not.

This generator computes that skewness from its definition and does not use Hougaard's closed form.
Write the estimate of parameter i as a function of the data, theta_i(y), and expand it about the
noiseless data y* = f(x; theta_hat), where it returns theta_hat exactly:

    theta_i(y* + e) = theta_hat_i + a'e + (1/2) e'B e + O(|e|^3),

with a the gradient and B the Hessian of theta_i with respect to y. For e ~ N(0, C) the third
cumulant of the quadratic form is 3 a'C B C a and the variance is a'C a (Isserlis' theorem), so

    g1_i = 3 (u'B u) / (a'C a)^{3/2},   u = C a,   C = sigma^2 diag(1 / w).

Both a and u'B u are found by refitting the model to perturbed data in 80-digit arithmetic
(mpmath.findroot on the weighted normal equations) and taking central differences: a from 2n refits,
u'B u from the second difference along u. The whole computation is repeated at 100 digits with a
smaller step, and the two results must agree to 1e-12. sigma is the weighted residual SD of the actual fit,
sqrt(sum w r^2 / (n - p)). Weights w are fixed (observed-Y weights), as in Hougaard's derivation.

A seeded Monte Carlo of refitted estimates (scipy.optimize.curve_fit on simulated data around the
fitted curve) must reproduce g1 within four simulation standard errors plus 5%. That is a coarse check: it
confirms the computed value is the skewness seen in repeated experiments, up to simulation noise and the
higher-order terms that the leading-order measure leaves out.

Updates `crates/fit/tests/oracles/hougaard_skewness.json` in place.

Run with:
    uv run --script crates/fit/tests/reference/hougaard_skewness.py
"""

from __future__ import annotations

import pathlib
import sys

import mpmath as mp
import numpy as np
from scipy import optimize, stats

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

ORACLE = REPO_ROOT / "crates" / "fit" / "tests" / "oracles" / "hougaard_skewness.json"
# (digits, finite-difference step): mpmath.findroot stops once its squared step is below `tol`, so the
# refit is accurate to about 10^(-digits + 10); the second difference keeps step^2 * u'Bu well above that.
PRECISIONS = ((80, "1e-15"), (100, "1e-20"))
MC_REPS = 20000


def one_phase_decay(th, x):
    y0, plateau, k = th
    return (y0 - plateau) * mp.exp(-k * x) + plateau


def one_phase_decay_grad(th, x):
    y0, plateau, k = th
    e = mp.exp(-k * x)
    return [e, 1 - e, -(y0 - plateau) * x * e]


def log_agonist_4pl(th, x):
    bottom, top, log_ec50, hill = th
    return bottom + (top - bottom) / (1 + mp.power(10, (log_ec50 - x) * hill))


def log_agonist_4pl_grad(th, x):
    bottom, top, log_ec50, hill = th
    q = mp.power(10, (log_ec50 - x) * hill)
    s = 1 / (1 + q)
    dsdu = -(s**2) * q * mp.log(10)  # u = (log_ec50 - x) * hill
    return [1 - s, s, (top - bottom) * dsdu * hill, (top - bottom) * dsdu * (log_ec50 - x)]


MODELS = {
    "one_phase_decay": (one_phase_decay, one_phase_decay_grad, [110.0, 10.0, 0.3]),
    "log_agonist_vs_response_4pl": (log_agonist_4pl, log_agonist_4pl_grad, [5.0, 100.0, -7.2, 1.0]),
}


def refit(f, grad, xs, ys, ws, start):
    """Weighted least squares: solve sum_m w_m (y_m - f_m) df_m/dtheta = 0 at 60 digits."""

    def normal_eqs(*th):
        out = [mp.mpf(0)] * len(th)
        for x, y, w in zip(xs, ys, ws):
            r = w * (y - f(th, x))
            g = grad(th, x)
            out = [o + r * gj for o, gj in zip(out, g)]
        return out

    root = mp.findroot(normal_eqs, [mp.mpf(s) for s in start], tol=mp.mpf(10) ** (-2 * mp.mp.dps + 20))
    return [root[i] for i in range(len(start))]


def hougaard_g1_from_definition(f, grad, xs, ys, ws, start, step):
    n, p = len(xs), len(start)
    th = refit(f, grad, xs, ys, ws, start)
    sigma = mp.sqrt(sum(w * (y - f(th, x)) ** 2 for x, y, w in zip(xs, ys, ws)) / (n - p))
    ystar = [f(th, x) for x in xs]
    # gradient of every estimate with respect to each observation, by central differences of refits
    a = [[mp.mpf(0)] * n for _ in range(p)]
    for m in range(n):
        up, dn = list(ystar), list(ystar)
        up[m] += step
        dn[m] -= step
        tp, tm = refit(f, grad, xs, up, ws, th), refit(f, grad, xs, dn, ws, th)
        for i in range(p):
            a[i][m] = (tp[i] - tm[i]) / (2 * step)
    g1 = []
    for i in range(p):
        u = [a[i][m] / ws[m] for m in range(n)]  # C a / sigma^2
        tp = refit(f, grad, xs, [ystar[m] + step * u[m] for m in range(n)], ws, th)[i]
        tm = refit(f, grad, xs, [ystar[m] - step * u[m] for m in range(n)], ws, th)[i]
        ubu = (tp - 2 * th[i] + tm) / step**2
        aca = sum(a[i][m] ** 2 / ws[m] for m in range(n))
        g1.append(3 * sigma * ubu / aca**1.5)
    return th, sigma, g1


VECTOR_MODELS = {
    "one_phase_decay": lambda x, y0, plateau, k: (y0 - plateau) * np.exp(-k * x) + plateau,
    "log_agonist_vs_response_4pl": lambda x, bottom, top, c, h: bottom + (top - bottom) / (1 + 10 ** ((c - x) * h)),
}


def monte_carlo_check(model_id, th, sigma, xs, ws, g1, seed):
    """Skewness of estimates refitted to simulated data around the fitted curve."""
    vec = VECTOR_MODELS[model_id]
    xa = np.array([float(x) for x in xs])
    sd = float(sigma) / np.sqrt(np.array([float(w) for w in ws]))
    thf = [float(t) for t in th]
    yb = vec(xa, *thf)
    rng = np.random.default_rng(seed)
    est = np.array([optimize.curve_fit(vec, xa, yb + rng.normal(0.0, sd), p0=thf, sigma=sd, maxfev=20000)[0] for _ in range(MC_REPS)])
    mc = stats.skew(est, axis=0)
    se = np.sqrt(6.0 / MC_REPS)
    for i, (got, want) in enumerate(zip(mc, g1)):
        assert abs(got - float(want)) < 4 * se + 0.05 * abs(float(want)), f"parameter {i}: Monte Carlo skewness {got} vs g1 {want}"
    return mc


def main() -> None:
    cf = oracle_io.load_case_file(ORACLE)
    for seed, case in enumerate(cf["cases"], start=2026):
        inputs, settings = case["inputs"], case["settings"]
        f, grad, start = MODELS[settings["model"]]
        y_obs = np.array(inputs["y"])
        p0 = optimize.curve_fit(
            VECTOR_MODELS[settings["model"]],
            np.array(inputs["x"]),
            y_obs,
            p0=start,
            sigma=np.abs(y_obs) if settings["weighting"] == "RelativeSquare" else None,
        )[0]
        runs = []
        for digits, step in PRECISIONS:
            mp.mp.dps = digits
            xs = [mp.mpf(v) for v in inputs["x"]]
            ys = [mp.mpf(v) for v in inputs["y"]]
            ws = [mp.mpf(1) / (y * y) if settings["weighting"] == "RelativeSquare" else mp.mpf(1) for y in ys]
            runs.append(hougaard_g1_from_definition(f, grad, xs, ys, ws, list(p0), mp.mpf(step)))
        (th, sigma, g1), (_, _, g1_check) = runs
        for got, want in zip(g1, g1_check):
            assert abs(got - want) < mp.mpf("1e-12"), f"{case['id']}: g1 {got} at 80 digits vs {want} at 100 digits"
        mc = monte_carlo_check(settings["model"], th, sigma, xs, ws, g1, seed)
        names = [a["name"] for a in case["assertions"] if not a["name"].endswith(".g1")]
        values = {name: float(t) for name, t in zip(names, th)}
        values.update({f"{name}.g1": float(g) for name, g in zip(names, g1)})
        oracle_io.set_expected_many(cf, case["id"], values)
        print(case["id"], "sigma", mp.nstr(sigma, 12))
        for name, g, m in zip(names, g1, mc):
            print(f"  {name}: g1 = {mp.nstr(g, 15)}   Monte Carlo = {m:.4f}")
    cf["versions"] = {}
    oracle_io.record_versions(cf, packages=("mpmath", "numpy", "scipy"))
    oracle_io.save_case_file(ORACLE, cf)
    print(f"Updated {ORACLE} ({len(cf['cases'])} cases)")


if __name__ == "__main__":
    main()
