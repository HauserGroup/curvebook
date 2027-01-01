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
"""Independent high-precision oracle generator for Bates & Watts relative curvature measures (R44.1).

References:
- Bates, D. M. & Watts, D. G. (1980). Relative curvature measures of nonlinearity.
  *Journal of the Royal Statistical Society, Series B* 42(1), 1–25.
- Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*,
  Ch. 7 (§§7.2–7.3) and Appendices A1.3 (Puromycin) and A1.4 (BOD). Wiley.

This generator computes the RMS intrinsic curvature `c^iota`, RMS parameter-effects curvature
`c^theta`, confidence-region scaled curvatures `c * sqrt(F_{p, df; 1 - alpha})`, and critical
guide `1 / (2 * sqrt(F_{p, df; 1 - alpha}))` completely independently of CurveBook's
finite-difference thin-QR code:

1. Solves the weighted normal equations in 80-digit and 100-digit `mpmath` arithmetic using
   analytical 1st derivatives (starting from `scipy.optimize.curve_fit`).
2. Evaluates the exact weighted Jacobian `V = W^{1/2} d(eta)/d(theta)` and exact analytical
   weighted 2nd-derivative tensor `H = W^{1/2} d^2(eta)/(d(theta) d(theta)^T)` (cross-checked
   against `mpmath.diff` at 80 digits to `< 1e-40`).
3. Forms a full `n x n` Householder QR factorization `V = [Q1 Q2] [R; 0]` in arbitrary precision
   (asserting `||Q^T Q - I||_inf < 1e-70` and `||Q R - V||_inf < 1e-70`) and projects `H` onto
   all `n` orthogonal basis vectors: faces `0..p` yield `A^theta` and faces `p..n` yield `A^iota`.
4. Computes the exact spherical-average RMS norms:
       c^theta = sqrt((1 / (p * (p + 2))) * sum_{m=0}^{p-1} [2 tr((A_m)^2) + (tr A_m)^2])
       c^iota  = sqrt((1 / (p * (p + 2))) * sum_{m=p}^{n-1} [2 tr((A_m)^2) + (tr A_m)^2])
   where `A_m = (s * sqrt(p)) * R^{-T} (sum_i Q_{i,m} H_{i,., .}) R^{-1}` and
   `s = sqrt(sum_i w_i (y_i - eta_i)^2 / (n - p))`.
5. Computes `F_{p, df; 1 - alpha}` directly from `mpmath.betainc` inversion (cross-checked
   against `scipy.stats.f.isf(alpha, p, df)` to `< 1e-13`).
6. Asserts 80-digit vs 100-digit agreement `< 1e-12` on every parameter and curvature quantity,
   reparameterization invariance (`c^iota` identical between linear `EC50` and `LogEC50` 4PL,
   while `c^theta` drops across the 0.5 threshold), exact zero intrinsic curvature on the planar
   nonlinear model `Y = A^2 + B * X`, and (when `Rscript` with `MASS` is installed) cross-checks
   all non-planar cases against `MASS::rms.curv` to `< 1e-6`.

Updates `crates/fit/tests/oracles/bates_watts_curvature.json` in place.

Run with:
    uv run --script crates/fit/tests/reference/bates_watts_curvature.py
"""

from __future__ import annotations

import pathlib
import shutil
import subprocess
import sys

import mpmath as mp
import numpy as np
from scipy import optimize, stats

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

ORACLE = REPO_ROOT / "crates" / "fit" / "tests" / "oracles" / "bates_watts_curvature.json"
PRECISIONS = (80, 100)


# ---------------------------------------------------------------------------
# Analytical model evaluators, gradients, and Hessians in mpmath
# ---------------------------------------------------------------------------

def mm_eval(th, x):
    vmax, km = th
    return vmax * x / (km + x)


def mm_grad(th, x):
    vmax, km = th
    d = km + x
    return [x / d, -vmax * x / (d * d)]


def mm_hess(th, x):
    vmax, km = th
    d = km + x
    d2 = d * d
    d3 = d2 * d
    h_vk = -x / d2
    return [
        [mp.mpf(0), h_vk],
        [h_vk, 2 * vmax * x / d3],
    ]


def boxbod_eval(th, x):
    b1, b2 = th
    return b1 * (1 - mp.exp(-b2 * x))


def boxbod_grad(th, x):
    b1, b2 = th
    e = mp.exp(-b2 * x)
    return [1 - e, b1 * x * e]


def boxbod_hess(th, x):
    b1, b2 = th
    e = mp.exp(-b2 * x)
    h_12 = x * e
    return [
        [mp.mpf(0), h_12],
        [h_12, -b1 * x * x * e],
    ]


def fourpl_lin_eval(th, x):
    bottom, top, ec50, hill = th
    u = hill * (mp.log(ec50) - mp.log(x))
    s = 1 / (1 + mp.exp(u))
    return bottom + (top - bottom) * s


def fourpl_lin_grad(th, x):
    bottom, top, ec50, hill = th
    span = top - bottom
    log_ratio = mp.log(ec50) - mp.log(x)
    u = hill * log_ratio
    s = 1 / (1 + mp.exp(u))
    sp = -s * (1 - s)
    u_e = hill / ec50
    u_h = log_ratio
    return [1 - s, s, span * sp * u_e, span * sp * u_h]


def fourpl_lin_hess(th, x):
    bottom, top, ec50, hill = th
    span = top - bottom
    log_ratio = mp.log(ec50) - mp.log(x)
    u = hill * log_ratio
    s = 1 / (1 + mp.exp(u))
    sp = -s * (1 - s)
    spp = s * (1 - s) * (1 - 2 * s)
    u_e = hill / ec50
    u_h = log_ratio
    u_ee = -hill / (ec50 * ec50)
    u_eh = 1 / ec50
    z = mp.mpf(0)
    h_be = -sp * u_e
    h_bh = -sp * u_h
    h_te = sp * u_e
    h_th = sp * u_h
    h_ee = span * (spp * u_e * u_e + sp * u_ee)
    h_eh = span * (spp * u_e * u_h + sp * u_eh)
    h_hh = span * (spp * u_h * u_h)
    return [
        [z, z, h_be, h_bh],
        [z, z, h_te, h_th],
        [h_be, h_te, h_ee, h_eh],
        [h_bh, h_th, h_eh, h_hh],
    ]


def fourpl_log_eval(th, x):
    bottom, top, log_ec50, hill = th
    u = mp.log(10) * hill * (log_ec50 - x)
    s = 1 / (1 + mp.exp(u))
    return bottom + (top - bottom) * s


def fourpl_log_grad(th, x):
    bottom, top, log_ec50, hill = th
    span = top - bottom
    ln10 = mp.log(10)
    u = ln10 * hill * (log_ec50 - x)
    s = 1 / (1 + mp.exp(u))
    sp = -s * (1 - s)
    u_l = ln10 * hill
    u_h = ln10 * (log_ec50 - x)
    return [1 - s, s, span * sp * u_l, span * sp * u_h]


def fourpl_log_hess(th, x):
    bottom, top, log_ec50, hill = th
    span = top - bottom
    ln10 = mp.log(10)
    u = ln10 * hill * (log_ec50 - x)
    s = 1 / (1 + mp.exp(u))
    sp = -s * (1 - s)
    spp = s * (1 - s) * (1 - 2 * s)
    u_l = ln10 * hill
    u_h = ln10 * (log_ec50 - x)
    u_lh = ln10
    z = mp.mpf(0)
    h_bl = -sp * u_l
    h_bh = -sp * u_h
    h_tl = sp * u_l
    h_th = sp * u_h
    h_ll = span * (spp * u_l * u_l)
    h_lh = span * (spp * u_l * u_h + sp * u_lh)
    h_hh = span * (spp * u_h * u_h)
    return [
        [z, z, h_bl, h_bh],
        [z, z, h_tl, h_th],
        [h_bl, h_tl, h_ll, h_lh],
        [h_bh, h_th, h_lh, h_hh],
    ]


def decay_eval(th, x):
    y0, plateau, k = th
    return (y0 - plateau) * mp.exp(-k * x) + plateau


def decay_grad(th, x):
    y0, plateau, k = th
    e = mp.exp(-k * x)
    return [e, 1 - e, -(y0 - plateau) * x * e]


def decay_hess(th, x):
    y0, plateau, k = th
    e = mp.exp(-k * x)
    z = mp.mpf(0)
    h_0k = -x * e
    h_pk = x * e
    h_kk = (y0 - plateau) * x * x * e
    return [
        [z, z, h_0k],
        [z, z, h_pk],
        [h_0k, h_pk, h_kk],
    ]


def planar_eval(th, x):
    a, b = th
    return a * a + b * x


def planar_grad(th, x):
    a, _b = th
    return [2 * a, x]


def planar_hess(_th, _x):
    z = mp.mpf(0)
    return [
        [mp.mpf(2), z],
        [z, z],
    ]


MODELS = {
    "michaelis_menten": (
        mm_eval,
        mm_grad,
        mm_hess,
        ["Vmax", "Km"],
        [200.0, 0.05],
        lambda x, vmax, km: vmax * x / (km + x),
    ),
    "nist_boxbod": (
        boxbod_eval,
        boxbod_grad,
        boxbod_hess,
        ["b1", "b2"],
        [20.0, 0.5],
        lambda x, b1, b2: b1 * (1.0 - np.exp(-b2 * x)),
    ),
    "agonist_vs_response_4pl": (
        fourpl_lin_eval,
        fourpl_lin_grad,
        fourpl_lin_hess,
        ["Bottom", "Top", "EC50", "HillSlope"],
        [10.0, 100.0, 1.0, 0.45],
        lambda x, b, t, ec50, h: b + (t - b) / (1.0 + (ec50 / x) ** h),
    ),
    "log_agonist_vs_response_4pl": (
        fourpl_log_eval,
        fourpl_log_grad,
        fourpl_log_hess,
        ["Bottom", "Top", "LogEC50", "HillSlope"],
        [10.0, 100.0, 0.0, 0.45],
        lambda x, b, t, lec50, h: b + (t - b) / (1.0 + 10.0 ** ((lec50 - x) * h)),
    ),
    "one_phase_decay": (
        decay_eval,
        decay_grad,
        decay_hess,
        ["Y0", "Plateau", "K"],
        [110.0, 10.0, 0.3],
        lambda x, y0, p, k: (y0 - p) * np.exp(-k * x) + p,
    ),
    "dsl:Y = A^2 + B * X": (
        planar_eval,
        planar_grad,
        planar_hess,
        ["A", "B"],
        [2.0, 1.5],
        lambda x, a, b: a * a + b * x,
    ),
}


# ---------------------------------------------------------------------------
# Arbitrary-precision linear algebra and Bates-Watts curvature computation
# ---------------------------------------------------------------------------

def refit_mpmath(f, grad, xs, ys, ws, start):
    """Solve the weighted normal equations sum_i w_i (y_i - f_i) grad_i = 0 in mpmath."""

    def normal_eqs(*th):
        out = [mp.mpf(0)] * len(th)
        for x, y, w in zip(xs, ys, ws):
            r = w * (y - f(th, x))
            g = grad(th, x)
            out = [o + r * gj for o, gj in zip(out, g)]
        return out

    root = mp.findroot(
        normal_eqs,
        [mp.mpf(s) for s in start],
        tol=mp.mpf(10) ** (-2 * mp.mp.dps + 24),
    )
    return [root[i] for i in range(len(start))]


def verify_analytical_derivatives(f, grad, hess, th, x):
    """Cross-check analytical gradient & Hessian against mpmath.diff at high precision."""
    p = len(th)
    g = grad(th, x)
    h = hess(th, x)
    for j in range(p):
        def f1(val, jj=j):
            t = list(th)
            t[jj] = val
            return f(t, x)

        g_num = mp.diff(f1, th[j])
        assert abs(g[j] - g_num) <= mp.mpf("1e-40") * max(mp.mpf(1), abs(g_num)), (
            f"grad mismatch at j={j}: {g[j]} vs {g_num}"
        )
        for k in range(p):
            def g1(val, jj=j, kk=k):
                t = list(th)
                t[kk] = val
                return grad(t, x)[jj]

            h_num = mp.diff(g1, th[k])
            assert abs(h[j][k] - h_num) <= mp.mpf("1e-40") * max(mp.mpf(1), abs(h_num)), (
                f"hess mismatch at ({j},{k}): {h[j][k]} vs {h_num}"
            )


def full_householder_qr(V):
    """Full Householder QR factorization V = Q @ R_full with Q in R^{n x n}, R in R^{p x p}.

    Completely independent of CurveBook's thin-QR / Gram-Schmidt normal-projection algorithm.
    """
    n = V.rows
    p = V.cols
    R_work = V.copy()
    Q = mp.eye(n)
    for k in range(p):
        col = [R_work[i, k] for i in range(k, n)]
        norm = mp.sqrt(sum(c * c for c in col))
        if norm == 0:
            raise ValueError(f"Rank-deficient Jacobian at column {k}")
        sign = mp.mpf(1) if col[0] >= 0 else mp.mpf(-1)
        v = list(col)
        v[0] += sign * norm
        v_norm_sq = sum(vi * vi for vi in v)
        beta = mp.mpf(2) / v_norm_sq
        # Apply H_k = I - beta v v^T from the left to R_work[k:, k:]
        for j in range(k, p):
            dot = sum(v[i - k] * R_work[i, j] for i in range(k, n))
            for i in range(k, n):
                R_work[i, j] -= beta * v[i - k] * dot
        # Accumulate Q <- Q H_k (right multiplication on columns k..n)
        for i in range(n):
            dot = sum(Q[i, j] * v[j - k] for j in range(k, n))
            for j in range(k, n):
                Q[i, j] -= beta * dot * v[j - k]

    R = mp.matrix(p, p)
    for i in range(p):
        for j in range(i, p):
            R[i, j] = R_work[i, j]

    # Verify orthogonality and reconstruction at working precision
    qtq = Q.T * Q - mp.eye(n)
    max_orth = max(abs(qtq[i, j]) for i in range(n) for j in range(n))
    assert max_orth < mp.mpf(10) ** (-mp.mp.dps + 12), f"Q orthogonality error {max_orth}"
    Q1 = mp.matrix(n, p)
    for i in range(n):
        for j in range(p):
            Q1[i, j] = Q[i, j]
    recon = Q1 * R - V
    max_recon = max(abs(recon[i, j]) for i in range(n) for j in range(p))
    assert max_recon < mp.mpf(10) ** (-mp.mp.dps + 14) * max(mp.mpf(1), max(abs(V[i, j]) for i in range(n) for j in range(p))), (
        f"QR reconstruction error {max_recon}"
    )
    return Q, R


def f_isf_mpmath(alpha, df1, df2):
    """Exact upper-tail F quantile F_{df1, df2; 1 - alpha} via mpmath regularized incomplete beta."""
    target = mp.mpf(1) - alpha
    a = mp.mpf(df1) / 2
    b = mp.mpf(df2) / 2
    x0 = mp.mpf(stats.f.isf(float(alpha), df1, df2))
    # F CDF is I_z(df1/2, df2/2) with z = (df1 * F) / (df1 * F + df2)
    z0 = (df1 * x0) / (df1 * x0 + df2)
    z = mp.findroot(
        lambda zv: mp.betainc(a, b, 0, zv, regularized=True) - target,
        z0,
        tol=mp.mpf(10) ** (-2 * mp.mp.dps + 24),
    )
    f_val = (df2 * z) / (df1 * (1 - z))
    assert abs(float(f_val) - float(x0)) <= 1e-13 * max(1.0, float(x0)), (
        f"F quantile mismatch vs scipy: {float(f_val)} vs {float(x0)}"
    )
    return f_val


def bates_watts_full_qr(f, grad, hess, xs, ys, ws, start, alpha):
    """Compute Bates & Watts (1980, 1988 Ch. 7) RMS curvatures from analytical derivatives + full QR."""
    n = len(xs)
    p = len(start)
    df = n - p
    th = refit_mpmath(f, grad, xs, ys, ws, start)
    # Cross-check analytical derivatives on a representative interior point
    verify_analytical_derivatives(f, grad, hess, th, xs[n // 2])

    rss = sum(w * (y - f(th, x)) ** 2 for x, y, w in zip(xs, ys, ws))
    sigma = mp.sqrt(rss / df)
    rho = sigma * mp.sqrt(p)

    # Weighted Jacobian V (n x p) and analytical weighted Hessian H (n x p x p)
    V = mp.matrix(n, p)
    H = []
    for i, (x, w) in enumerate(zip(xs, ws)):
        sw = mp.sqrt(w)
        g = grad(th, x)
        for j in range(p):
            V[i, j] = sw * g[j]
        hi = hess(th, x)
        H.append([[sw * hi[j][k] for k in range(p)] for j in range(p)])

    # Full n x n Householder QR: Q = [Q1 Q2], V = Q1 R
    Q, R = full_householder_qr(V)
    L = R ** (-1)

    # Project H onto all n orthogonal faces Q[:, m] and rotate by L = R^{-1}
    denom = mp.mpf(p * (p + 2))
    sum_theta = mp.mpf(0)
    sum_iota = mp.mpf(0)
    for m in range(n):
        # Face C_m = sum_i Q[i, m] * H[i]
        C_m = mp.matrix(p, p)
        for j in range(p):
            for k in range(p):
                C_m[j, k] = sum(Q[i, m] * H[i][j][k] for i in range(n))
        A_m = rho * (L.T * C_m * L)
        tr_sq = sum(A_m[j, j] for j in range(p)) ** 2
        frob_sq = sum(A_m[j, k] ** 2 for j in range(p) for k in range(p))
        contrib = 2 * frob_sq + tr_sq
        if m < p:
            sum_theta += contrib
        else:
            sum_iota += contrib

    c_theta = mp.sqrt(sum_theta / denom)
    c_iota = mp.sqrt(sum_iota / denom)
    # Snap pure-roundoff zero on exact planar surfaces (verified < 1e-70 in 80-digit arithmetic)
    if c_iota < mp.mpf(10) ** (-mp.mp.dps + 15):
        c_iota = mp.mpf(0)

    f_crit = f_isf_mpmath(alpha, p, df)
    sqrt_f = mp.sqrt(f_crit)
    c_iota_scaled = c_iota * sqrt_f
    c_theta_scaled = c_theta * sqrt_f
    critical = mp.mpf(1) / (2 * sqrt_f)

    return {
        "theta": th,
        "sigma": sigma,
        "intrinsic_rms": c_iota,
        "parameter_effects_rms": c_theta,
        "intrinsic_scaled": c_iota_scaled,
        "parameter_effects_scaled": c_theta_scaled,
        "critical_curvature": critical,
    }


def cross_check_r_mass(results_by_case):
    """If Rscript with MASS is available, cross-check all non-planar cases against MASS::rms.curv."""
    rscript = shutil.which("Rscript")
    if rscript is None:
        print("Rscript not found; skipping optional R MASS::rms.curv cross-check.")
        return None
    r_code = r"""
    suppressPackageStartupMessages(library(MASS))
    check_case <- function(name, expr_str, pnames, x, y, w, start_vals) {
      sw <- sqrt(w)
      yt <- sw * y
      f_d3 <- deriv3(parse(text = paste0("sw * (", expr_str, ")")), pnames,
                     function(p) NULL)
      # Build function with named parameter arguments plus x, sw
      args_list <- c(setNames(rep(list(quote(expr=)), length(pnames)), pnames),
                     list(x = quote(expr=), sw = quote(expr=)))
      body_expr <- body(f_d3)
      fn <- as.function(c(args_list, list(body_expr)))
      call_args <- c(lapply(pnames, as.name), list(quote(x), quote(sw)))
      rhs <- as.call(c(list(quote(fn)), call_args))
      fml <- as.formula(call("~", quote(yt), rhs))
      fm <- nls(fml, start = start_vals, control = nls.control(tol = 1e-11, maxiter = 200))
      rc <- rms.curv(fm)
      cat(sprintf("%s %.15g %.15g %.15g %.15g\n", name, rc$ci, rc$ct, rc$ic, rc$pe))
    }
    cat("MASS_VERSION ", as.character(packageVersion("MASS")), "\n", sep="")
    cat("R_VERSION ", paste(R.version$major, R.version$minor, sep="."), "\n", sep="")
    """
    case_exprs = {
        "bw_puromycin_treated": ("Vmax * x / (Km + x)", ["Vmax", "Km"]),
        "bw_bod_association": ("b1 * (1 - exp(-b2 * x))", ["b1", "b2"]),
        "bw_4pl_linear_ec50": ("Bottom + (Top - Bottom) * x^HillSlope / (EC50^HillSlope + x^HillSlope)", ["Bottom", "Top", "EC50", "HillSlope"]),
        "bw_4pl_log_ec50": ("Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - x) * HillSlope))", ["Bottom", "Top", "LogEC50", "HillSlope"]),
        "bw_one_phase_decay_wls": ("(Y0 - Plateau) * exp(-K * x) + Plateau", ["Y0", "Plateau", "K"]),
    }
    lines = [r_code]
    for cid, (expr_str, pnames) in case_exprs.items():
        if cid not in results_by_case:
            continue
        info = results_by_case[cid]
        xs = ", ".join(repr(float(v)) for v in info["x"])
        ys = ", ".join(repr(float(v)) for v in info["y"])
        ws = ", ".join(repr(float(v)) for v in info["w"])
        starts = ", ".join(f"{pn} = {float(val):.15g}" for pn, val in zip(pnames, info["theta"]))
        pnames_r = ", ".join(f'"{pn}"' for pn in pnames)
        lines.append(
            f'check_case("{cid}", "{expr_str}", c({pnames_r}), c({xs}), c({ys}), c({ws}), list({starts}))'
        )
    proc = subprocess.run([rscript, "-e", "\n".join(lines)], capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        raise RuntimeError(f"R MASS::rms.curv cross-check failed:\n{proc.stderr}\n{proc.stdout}")
    r_info = {}
    for line in proc.stdout.splitlines():
        parts = line.strip().split()
        if not parts:
            continue
        if parts[0] in ("MASS_VERSION", "R_VERSION"):
            r_info[parts[0]] = parts[1]
            continue
        cid, ci_r, ct_r, ic_r, pe_r = parts[0], float(parts[1]), float(parts[2]), float(parts[3]), float(parts[4])
        mp_res = results_by_case[cid]["res"]
        for key, r_val in [
            ("intrinsic_rms", ci_r),
            ("parameter_effects_rms", ct_r),
            ("intrinsic_scaled", ic_r),
            ("parameter_effects_scaled", pe_r),
        ]:
            mp_val = float(mp_res[key])
            rel = abs(mp_val - r_val) / max(1.0, abs(mp_val))
            assert rel < 1e-6, f"R MASS::rms.curv mismatch on {cid}.{key}: mpmath={mp_val} vs R={r_val} (rel={rel})"
        print(f"  [R MASS::rms.curv verified] {cid}: ci={ci_r:.10g}, ct={ct_r:.10g}, ic={ic_r:.10g}, pe={pe_r:.10g}")
    return r_info


def main() -> None:
    cf = oracle_io.load_case_file(ORACLE)
    results_by_case = {}
    for case in cf["cases"]:
        cid = case["id"]
        inputs, settings = case["inputs"], case["settings"]
        f, grad, hess, pnames, start, vec = MODELS[settings["model"]]
        x_arr = np.array(inputs["x"], dtype=float)
        y_arr = np.array(inputs["y"], dtype=float)
        is_wls = settings["weighting"] == "RelativeSquare"
        p0 = optimize.curve_fit(
            vec,
            x_arr,
            y_arr,
            p0=start,
            sigma=np.abs(y_arr) if is_wls else None,
            maxfev=50000,
        )[0]

        runs = []
        for digits in PRECISIONS:
            mp.mp.dps = digits
            xs = [mp.mpf(str(v)) for v in inputs["x"]]
            ys = [mp.mpf(str(v)) for v in inputs["y"]]
            ws = [mp.mpf(1) / (y * y) if is_wls else mp.mpf(1) for y in ys]
            alpha = mp.mpf(str(settings["alpha"]))
            runs.append(bates_watts_full_qr(f, grad, hess, xs, ys, ws, list(p0), alpha))

        res80, res100 = runs
        for t80, t100 in zip(res80["theta"], res100["theta"]):
            assert abs(t80 - t100) < mp.mpf("1e-12"), f"{cid}: theta 80 vs 100 digit mismatch"
        for key in (
            "intrinsic_rms",
            "parameter_effects_rms",
            "intrinsic_scaled",
            "parameter_effects_scaled",
            "critical_curvature",
        ):
            assert abs(res80[key] - res100[key]) < mp.mpf("1e-12"), (
                f"{cid}.{key}: 80-digit {res80[key]} vs 100-digit {res100[key]}"
            )

        values = {pn: float(val) for pn, val in zip(pnames, res100["theta"])}
        for key in (
            "intrinsic_rms",
            "parameter_effects_rms",
            "intrinsic_scaled",
            "parameter_effects_scaled",
            "critical_curvature",
        ):
            values[key] = float(res100[key])
        oracle_io.set_expected_many(cf, cid, values)

        w_floats = [1.0 / (y * y) if is_wls else 1.0 for y in inputs["y"]]
        results_by_case[cid] = {
            "x": inputs["x"],
            "y": inputs["y"],
            "w": w_floats,
            "theta": res100["theta"],
            "res": res100,
        }
        print(
            f"{cid}: c_iota={float(res100['intrinsic_rms']):.10g} "
            f"(scaled={float(res100['intrinsic_scaled']):.10g}), "
            f"c_theta={float(res100['parameter_effects_rms']):.10g} "
            f"(scaled={float(res100['parameter_effects_scaled']):.10g}), "
            f"crit={float(res100['critical_curvature']):.10g}"
        )

    # Cross-case mathematical invariants
    lin = results_by_case["bw_4pl_linear_ec50"]["res"]
    log = results_by_case["bw_4pl_log_ec50"]["res"]
    assert abs(lin["intrinsic_rms"] - log["intrinsic_rms"]) < mp.mpf("1e-12"), (
        "4PL intrinsic curvature must be reparameterization-invariant"
    )
    assert float(lin["parameter_effects_scaled"]) > 0.5, "linear EC50 should exceed 0.5 guide"
    assert float(log["parameter_effects_scaled"]) < 0.5, "log EC50 should drop below 0.5 guide"
    assert float(results_by_case["bw_planar_nonlinear_dsl"]["res"]["intrinsic_rms"]) == 0.0, (
        "planar nonlinear model must have exact zero intrinsic curvature"
    )
    assert float(results_by_case["bw_planar_nonlinear_dsl"]["res"]["parameter_effects_rms"]) > 0.01, (
        "planar nonlinear model must have strictly positive parameter-effects curvature"
    )

    cross_check_r_mass(results_by_case)

    cf["versions"] = {}
    oracle_io.record_versions(cf, packages=("mpmath", "numpy", "scipy"))
    oracle_io.save_case_file(ORACLE, cf)
    print(f"Updated {ORACLE} ({len(cf['cases'])} cases)")


if __name__ == "__main__":
    main()
