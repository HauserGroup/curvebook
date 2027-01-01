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
"""Independent first-principles oracle generator for Bates & Watts relative curvature measures (R44.1).

References:
- Bates, D. M. & Watts, D. G. (1980). Relative curvature measures of nonlinearity.
  *Journal of the Royal Statistical Society, Series B* 42(1), 1–25. (Eqs. 2.13–2.14, §2.3)
- Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*,
  Ch. 7 (§§7.2–7.3) and Appendices A1.3 (Puromycin) and A1.4 (BOD). Wiley.

Primary computation — literal geometric spherical integral (NO Eq. 7.21 trace formula):
1. Solves the weighted normal equations in 80-digit and 100-digit `mpmath` arithmetic using
   `mpmath.findroot` (starting from `scipy.optimize.curve_fit`).
2. Computes an orthonormal basis `Q_1` of the tangent plane `col(V)` and whitening map `L = R^{-1}`
   from the weighted Jacobian `V = W^{1/2} d(eta)/d(theta)` so every unit vector `u` on `S^{p-1}`
   maps to a unit-speed lifted curve `g(t) = W^{1/2} eta(theta_hat + t * L u)` (`||g'(0)||_2 = 1`).
3. For each node `u_q` of a machine-exact degree-5 spherical quadrature rule on `S^{p-1}`
   (uniform on `S^1` for `p=2`; Gauss–Legendre × uniform on `S^2` for `p=3`; Gauss–Chebyshev-II ×
   Gauss–Legendre × uniform on `S^3` for `p=4`), differentiates `g(t)` directly along the curve via
   `mpmath.diff(..., 0, n=2)` to obtain the acceleration vector `a(u_q) = g''(0)`, and projects it
   geometrically into tangential `a_T = Q_1 (Q_1^T a)` and normal `a_N = a - a_T` components.
4. Evaluates the Bates & Watts (1980, Eqs. 2.13–2.14) directional relative curvatures
   `gamma_T(u) = (s * sqrt(p)) * ||a_T(u)||_2` and `gamma_N(u) = (s * sqrt(p)) * ||a_N(u)||_2`,
   and integrates their squares directly over `S^{p-1}`:
       c^theta = sqrt( (1 / Area(S^{p-1})) * int_{S^{p-1}} gamma_T(u)^2 d sigma(u) )
       c^iota  = sqrt( (1 / Area(S^{p-1})) * int_{S^{p-1}} gamma_N(u)^2 d sigma(u) )
   Since `||a(u)||_2^2` is a degree-4 homogeneous polynomial on `S^{p-1}`, a degree-5 spherical
   quadrature rule is exact to full working precision (verified via degree-4 moment checks `< 1e-70`).
5. Computes `F_{p, df; 1 - alpha}` from `mpmath.betainc` inversion (cross-checked against
   `scipy.stats.f.isf(alpha, p, df)` to `< 1e-13`), asserts 80-digit vs 100-digit agreement
   `< 1e-12`, and cross-checks every case against an independent 100-digit analytical-Hessian
   full-QR evaluation to `< 1e-12`.

Dedicated R `stats::nls` + `MASS::rms.curv` oracles live in
`crates/fit/tests/reference/bates_watts_curvature.R` (`bates_watts_curvature_r_mass.json`).

Updates `crates/fit/tests/oracles/bates_watts_curvature.json` in place.

Run with:
    uv run --script crates/fit/tests/reference/bates_watts_curvature.py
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

ORACLE = REPO_ROOT / "crates" / "fit" / "tests" / "oracles" / "bates_watts_curvature.json"
PRECISIONS = (80, 100)


# ---------------------------------------------------------------------------
# Model evaluators, 1st derivatives (for normal equations & tangent plane),
# and 2nd derivatives (for independent cross-check against spherical integral)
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
# Arbitrary-precision normal-equation solver, Householder QR, & F quantile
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


def full_householder_qr(V):
    """Full Householder QR factorization V = Q @ R_full with Q in R^{n x n}, R in R^{p x p}."""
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
        for j in range(k, p):
            dot = sum(v[i - k] * R_work[i, j] for i in range(k, n))
            for i in range(k, n):
                R_work[i, j] -= beta * v[i - k] * dot
        for i in range(n):
            dot = sum(Q[i, j] * v[j - k] for j in range(k, n))
            for j in range(k, n):
                Q[i, j] -= beta * dot * v[j - k]

    R = mp.matrix(p, p)
    for i in range(p):
        for j in range(i, p):
            R[i, j] = R_work[i, j]

    qtq = Q.T * Q - mp.eye(n)
    max_orth = max(abs(qtq[i, j]) for i in range(n) for j in range(n))
    assert max_orth < mp.mpf(10) ** (-mp.mp.dps + 12), f"Q orthogonality error {max_orth}"
    Q1 = mp.matrix(n, p)
    for i in range(n):
        for j in range(p):
            Q1[i, j] = Q[i, j]
    recon = Q1 * R - V
    v_scale = max(mp.mpf(1), max(abs(V[i, j]) for i in range(n) for j in range(p)))
    max_recon = max(abs(recon[i, j]) for i in range(n) for j in range(p))
    assert max_recon < mp.mpf(10) ** (-mp.mp.dps + 14) * v_scale, f"QR reconstruction error {max_recon}"
    return Q, Q1, R


def f_isf_mpmath(alpha, df1, df2):
    """Exact upper-tail F quantile F_{df1, df2; 1 - alpha} via mpmath regularized incomplete beta."""
    target = mp.mpf(1) - alpha
    a = mp.mpf(df1) / 2
    b = mp.mpf(df2) / 2
    x0 = mp.mpf(stats.f.isf(float(alpha), df1, df2))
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


# ---------------------------------------------------------------------------
# Machine-exact degree-5 spherical quadrature on S^{p-1} (for p = 2, 3, 4)
# ---------------------------------------------------------------------------

def sphere_quadrature(p: int):
    """Return normalized quadrature `(nodes, weights)` exact for all degree <= 5 polynomials on S^{p-1}.

    - p = 2 (S^1): 8-point uniform rule in phi in [0, 2*pi) (exact up to trig degree 7).
    - p = 3 (S^2): 3-point Gauss-Legendre in z = cos(theta) x 6-point uniform in phi (18 nodes).
    - p = 4 (S^3): 3-point Gauss-Chebyshev-II in cos(theta_1) x 3-point Gauss-Legendre in cos(theta_2)
                   x 6-point uniform in phi (54 nodes).
    Verifies exact degree-4 moments on S^{p-1} to working precision.
    """
    nodes = []
    weights = []
    if p == 2:
        m = 8
        w = mp.mpf(1) / m
        for k in range(m):
            phi = 2 * mp.pi * k / m
            nodes.append([mp.cos(phi), mp.sin(phi)])
            weights.append(w)
    elif p == 3:
        z_nodes = [-mp.sqrt(mp.mpf(3) / 5), mp.mpf(0), mp.sqrt(mp.mpf(3) / 5)]
        z_weights = [mp.mpf(5) / 18, mp.mpf(8) / 18, mp.mpf(5) / 18]
        m_phi = 6
        w_phi = mp.mpf(1) / m_phi
        for z, wz in zip(z_nodes, z_weights):
            r = mp.sqrt(1 - z * z)
            for k in range(m_phi):
                phi = 2 * mp.pi * k / m_phi
                nodes.append([r * mp.cos(phi), r * mp.sin(phi), z])
                weights.append(wz * w_phi)
    elif p == 4:
        # S^3 hyperspherical element: sin^2(th1) sin(th2) d(th1) d(th2) d(phi) / (2*pi^2)
        # In z1 = cos(th1): (2/pi) sqrt(1 - z1^2) dz1 -> 3-point Gauss-Chebyshev of the 2nd kind
        th1_nodes = [mp.pi / 4, mp.pi / 2, 3 * mp.pi / 4]
        th1_weights = [mp.mpf(1) / 4, mp.mpf(1) / 2, mp.mpf(1) / 4]
        z2_nodes = [-mp.sqrt(mp.mpf(3) / 5), mp.mpf(0), mp.sqrt(mp.mpf(3) / 5)]
        z2_weights = [mp.mpf(5) / 18, mp.mpf(8) / 18, mp.mpf(5) / 18]
        m_phi = 6
        w_phi = mp.mpf(1) / m_phi
        for th1, w1 in zip(th1_nodes, th1_weights):
            s1, c1 = mp.sin(th1), mp.cos(th1)
            for z2, w2 in zip(z2_nodes, z2_weights):
                s2 = mp.sqrt(1 - z2 * z2)
                for k in range(m_phi):
                    phi = 2 * mp.pi * k / m_phi
                    nodes.append([s1 * s2 * mp.cos(phi), s1 * s2 * mp.sin(phi), s1 * z2, c1])
                    weights.append(w1 * w2 * w_phi)
    else:
        raise ValueError(f"Unsupported sphere dimension p={p}")

    # Verify unit sphere norm and exact degree-4 spherical moments to working precision
    tol = mp.mpf(10) ** (-mp.mp.dps + 12)
    assert abs(sum(weights) - 1) < tol, "Quadrature weights do not sum to 1"
    for u in nodes:
        assert abs(sum(ui * ui for ui in u) - 1) < tol, "Quadrature node not on unit sphere"
    m4_want = mp.mpf(3) / (p * (p + 2))
    m22_want = mp.mpf(1) / (p * (p + 2))
    for i in range(p):
        m4 = sum(w * (u[i] ** 4) for u, w in zip(nodes, weights))
        assert abs(m4 - m4_want) < tol, f"Degree-4 moment E[u_{i}^4] mismatch: {m4} vs {m4_want}"
        for j in range(i + 1, p):
            m22 = sum(w * (u[i] ** 2) * (u[j] ** 2) for u, w in zip(nodes, weights))
            assert abs(m22 - m22_want) < tol, f"Degree-4 moment E[u_{i}^2 u_{j}^2] mismatch: {m22} vs {m22_want}"
    return nodes, weights


# ---------------------------------------------------------------------------
# Primary: First-principles directional spherical integral (Bates & Watts 1980)
# ---------------------------------------------------------------------------

def bates_watts_spherical_integral(f, grad, xs, ys, ws, start, alpha):
    """Compute Bates & Watts RMS curvatures directly from their geometric definition (Eqs. 2.13–2.14).

    Never forms the curvature array A_m or evaluates Eq. 7.21 (2*tr(A^2) + (tr A)^2):
    integrates ||P_T g''(0)||^2 and ||P_N g''(0)||^2 along unit-speed lifted curves
    g(t) = W^{1/2} eta(theta_hat + t * L u) over u in S^{p-1} using mpmath.diff(..., n=2).
    """
    n = len(xs)
    p = len(start)
    df = n - p
    th = refit_mpmath(f, grad, xs, ys, ws, start)

    rss = sum(w * (y - f(th, x)) ** 2 for x, y, w in zip(xs, ys, ws))
    sigma = mp.sqrt(rss / df)
    rho = sigma * mp.sqrt(p)
    sws = [mp.sqrt(w) for w in ws]

    V = mp.matrix(n, p)
    for i, (x, sw) in enumerate(zip(xs, sws)):
        g = grad(th, x)
        for j in range(p):
            V[i, j] = sw * g[j]

    _Q, Q1, R = full_householder_qr(V)
    L = R ** (-1)

    nodes, weights = sphere_quadrature(p)
    mean_gamma_t_sq = mp.mpf(0)
    mean_gamma_n_sq = mp.mpf(0)
    vel_tol = mp.mpf(10) ** (-mp.mp.dps + 24)

    for idx, (u, wq) in enumerate(zip(nodes, weights)):
        # Parameter direction v = L u so g'(0) = V v = Q1 u has unit Euclidean norm
        v = [sum(L[j, k] * u[k] for k in range(p)) for j in range(p)]
        if idx == 0:
            # Verify unit-speed tangent velocity along the lifted curve via direct mpmath.diff
            vel = [
                sw * mp.diff(lambda t, xi=x: f([th[j] + t * v[j] for j in range(p)], xi), mp.mpf(0), n=1)
                for x, sw in zip(xs, sws)
            ]
            speed = mp.sqrt(sum(vi * vi for vi in vel))
            assert abs(speed - 1) < vel_tol, f"Lifted curve speed != 1: {speed}"

        # Acceleration vector a(u) = g''(0) directly from directional 2nd derivative along curve
        acc = [
            sw * mp.diff(lambda t, xi=x: f([th[j] + t * v[j] for j in range(p)], xi), mp.mpf(0), n=2)
            for x, sw in zip(xs, sws)
        ]

        # Geometric decomposition into tangent plane col(Q1) and its orthogonal complement
        proj_coeffs = [sum(Q1[i, m] * acc[i] for i in range(n)) for m in range(p)]
        a_t_sq = sum(c * c for c in proj_coeffs)
        a_n = [acc[i] - sum(Q1[i, m] * proj_coeffs[m] for m in range(p)) for i in range(n)]
        a_n_sq = sum(an_i * an_i for an_i in a_n)

        # Bates & Watts (1980, Eqs. 2.13-2.14): gamma(u)^2 = (s * sqrt(p))^2 * ||a(u)||^2
        mean_gamma_t_sq += wq * (rho * rho) * a_t_sq
        mean_gamma_n_sq += wq * (rho * rho) * a_n_sq

    c_theta = mp.sqrt(mean_gamma_t_sq)
    c_iota = mp.sqrt(mean_gamma_n_sq)
    # Snap pure arbitrary-precision roundoff zero on exact planar surfaces (< 10^(-dps + 24))
    if c_iota < mp.mpf(10) ** (-mp.mp.dps + 24):
        c_iota = mp.mpf(0)

    f_crit = f_isf_mpmath(alpha, p, df)
    sqrt_f = mp.sqrt(f_crit)
    return {
        "theta": th,
        "sigma": sigma,
        "intrinsic_rms": c_iota,
        "parameter_effects_rms": c_theta,
        "intrinsic_scaled": c_iota * sqrt_f,
        "parameter_effects_scaled": c_theta * sqrt_f,
        "critical_curvature": mp.mpf(1) / (2 * sqrt_f),
    }


# ---------------------------------------------------------------------------
# Secondary internal cross-check: analytical Hessian + full Q = [Q1 Q2]
# ---------------------------------------------------------------------------

def bates_watts_analytical_full_qr(f, grad, hess, xs, ys, ws, th, alpha):
    """Independent 100-digit analytical-Hessian full-QR cross-check against the spherical integral."""
    n = len(xs)
    p = len(th)
    df = n - p
    rss = sum(w * (y - f(th, x)) ** 2 for x, y, w in zip(xs, ys, ws))
    sigma = mp.sqrt(rss / df)
    rho = sigma * mp.sqrt(p)

    V = mp.matrix(n, p)
    H = []
    for i, (x, w) in enumerate(zip(xs, ws)):
        sw = mp.sqrt(w)
        g = grad(th, x)
        for j in range(p):
            V[i, j] = sw * g[j]
        hi = hess(th, x)
        H.append([[sw * hi[j][k] for k in range(p)] for j in range(p)])

    Q, _Q1, R = full_householder_qr(V)
    L = R ** (-1)
    denom = mp.mpf(p * (p + 2))
    sum_theta = mp.mpf(0)
    sum_iota = mp.mpf(0)
    for m in range(n):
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
    if c_iota < mp.mpf(10) ** (-mp.mp.dps + 15):
        c_iota = mp.mpf(0)
    f_crit = f_isf_mpmath(alpha, p, df)
    sqrt_f = mp.sqrt(f_crit)
    return {
        "intrinsic_rms": c_iota,
        "parameter_effects_rms": c_theta,
        "intrinsic_scaled": c_iota * sqrt_f,
        "parameter_effects_scaled": c_theta * sqrt_f,
        "critical_curvature": mp.mpf(1) / (2 * sqrt_f),
    }


def main() -> None:
    cf = oracle_io.load_case_file(ORACLE)
    results_by_case = {}
    keys = (
        "intrinsic_rms",
        "parameter_effects_rms",
        "intrinsic_scaled",
        "parameter_effects_scaled",
        "critical_curvature",
    )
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
            runs.append(bates_watts_spherical_integral(f, grad, xs, ys, ws, list(p0), alpha))

        res80, res100 = runs
        for t80, t100 in zip(res80["theta"], res100["theta"]):
            assert abs(t80 - t100) < mp.mpf("1e-12"), f"{cid}: theta 80 vs 100 digit mismatch"
        for key in keys:
            assert abs(res80[key] - res100[key]) < mp.mpf("1e-12"), (
                f"{cid}.{key}: 80-digit spherical integral {res80[key]} vs 100-digit {res100[key]}"
            )

        # Cross-check 100-digit geometric spherical integral vs 100-digit analytical-Hessian full-QR
        mp.mp.dps = PRECISIONS[-1]
        xs100 = [mp.mpf(str(v)) for v in inputs["x"]]
        ys100 = [mp.mpf(str(v)) for v in inputs["y"]]
        ws100 = [mp.mpf(1) / (y * y) if is_wls else mp.mpf(1) for y in ys100]
        alpha100 = mp.mpf(str(settings["alpha"]))
        analytic = bates_watts_analytical_full_qr(f, grad, hess, xs100, ys100, ws100, res100["theta"], alpha100)
        for key in keys:
            assert abs(res100[key] - analytic[key]) < mp.mpf("1e-12"), (
                f"{cid}.{key}: spherical integral {res100[key]} vs analytical full-QR {analytic[key]}"
            )

        values = {pn: float(val) for pn, val in zip(pnames, res100["theta"])}
        for key in keys:
            values[key] = float(res100[key])
        oracle_io.set_expected_many(cf, cid, values)
        results_by_case[cid] = res100
        print(
            f"{cid}: c_iota={float(res100['intrinsic_rms']):.10g} "
            f"(scaled={float(res100['intrinsic_scaled']):.10g}), "
            f"c_theta={float(res100['parameter_effects_rms']):.10g} "
            f"(scaled={float(res100['parameter_effects_scaled']):.10g}), "
            f"crit={float(res100['critical_curvature']):.10g}"
        )

    # Cross-case mathematical invariants
    lin = results_by_case["bw_4pl_linear_ec50"]
    log = results_by_case["bw_4pl_log_ec50"]
    assert abs(lin["intrinsic_rms"] - log["intrinsic_rms"]) < mp.mpf("1e-12"), (
        "4PL intrinsic curvature must be reparameterization-invariant"
    )
    assert float(lin["parameter_effects_scaled"]) > 0.5, "linear EC50 should exceed 0.5 guide"
    assert float(log["parameter_effects_scaled"]) < 0.5, "log EC50 should drop below 0.5 guide"
    assert float(results_by_case["bw_planar_nonlinear_dsl"]["intrinsic_rms"]) == 0.0, (
        "planar nonlinear model must have exact zero intrinsic curvature"
    )
    assert float(results_by_case["bw_planar_nonlinear_dsl"]["parameter_effects_rms"]) > 0.01, (
        "planar nonlinear model must have strictly positive parameter-effects curvature"
    )

    cf["versions"] = {}
    oracle_io.record_versions(cf, packages=("mpmath", "numpy", "scipy"))
    oracle_io.save_case_file(ORACLE, cf)
    print(f"Updated {ORACLE} ({len(cf['cases'])} cases, spherical integral verified < 1e-12)")


if __name__ == "__main__":
    main()
