# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "numpy==2.5.5",
#   "scipy==1.18.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""First-principles physics/ODE/equilibrium and RobustCauchy SciPy oracle generator.

Generates independent `kind: "tool"` reference values for
`crates/fit/tests/oracles/pharma_physics_and_cauchy_oracles.json` without transcribing
CurveBook's closed-form algebraic reductions or RSDR IRLS loop:

1. `motulsky_mahan_kinetics`: integrates the raw 2-state mass-action ODE system
       d[RL]/dt = kon1 * L * (Bmax - [RL] - [RI]) - koff1 * [RL]
       d[RI]/dt = kon2 * I * (Bmax - [RL] - [RI]) - koff2 * [RI]
   with `scipy.integrate.solve_ivp` (DOP853) and fits via `scipy.optimize.least_squares`.
2. `one_site_specific_ligand_depletion`: solves the raw 3-species chemical equilibrium
   and conservation equations (`Kd * [RL] = [R_free] * [L_free]`, `[R_free] + [RL] = Rt`,
   `(1 + NS) * [L_free] + [RL] = L_tot`, output `Y = [RL]`) directly via
   `scipy.optimize.root` and fits via `scipy.optimize.least_squares`.
3. `one_site_competition_ligand_depletion`: solves the raw 5-species 2-ligand chemical
   equilibrium and conservation equations (`Kd * [RL] = [R_free] * [L_free]`,
   `Ki * [RI] = [R_free] * [I_free]`, `[R_free] + [RL] + [RI] = Rt`,
   `(1 + NS) * [L_free] + [RL] = HotNM`, `[I_free] + [RI] = 10^(X + 9)`, output
   `Y = [RL] + NS * [L_free]`) directly via `scipy.optimize.root` and fits via
   `scipy.optimize.least_squares`.
4. `allosteric_modulator_saturation`: solves the raw 4-state thermodynamic box
   (`[R], [AR], [RB], [ARB]`) as a 4x4 linear system via `numpy.linalg.solve`
   (output `Y = [AR] + [ARB]`) and fits via `scipy.optimize.least_squares`.
5. `FitMethod::RobustCauchy` (linear & nonlinear): constructs exact-RSDR symmetric-residual
   + outlier datasets where `P_68.27(|r|) = c` analytically at the Cauchy optimum so
   `RSDR = c * N / (N - K)` exactly, and solves end-to-end with a single call to
   `scipy.optimize.least_squares(..., loss="cauchy", f_scale=c * N / (N - K), method="trf")`.

Run with:
    PYTHONDONTWRITEBYTECODE=1 uv run --script crates/fit/tests/reference/pharma_physics_and_cauchy_oracles.py
"""

from __future__ import annotations

import pathlib
import sys

import numpy as np
from scipy import integrate, optimize

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

ORACLE_PATH = (
    REPO_ROOT / "crates" / "fit" / "tests" / "oracles" / "pharma_physics_and_cauchy_oracles.json"
)
P68_NORMAL_PROB = 0.682689492


def solve_motulsky_mahan_ode(
    ts: np.ndarray,
    bmax: float,
    kon1: float,
    koff1: float,
    kon2: float,
    koff2: float,
    l_conc: float,
    i_conc: float,
) -> np.ndarray:
    """Integrate the raw 2-state mass-action competitive-binding ODE from [RL](0)=[RI](0)=0."""
    t_max = float(np.max(ts))
    if t_max == 0.0:
        return np.zeros_like(ts, dtype=float)

    def rhs(_t: float, state: np.ndarray) -> list[float]:
        rl, ri = float(state[0]), float(state[1])
        r_free = bmax - rl - ri
        return [
            kon1 * l_conc * r_free - koff1 * rl,
            kon2 * i_conc * r_free - koff2 * ri,
        ]

    sol = integrate.solve_ivp(
        rhs,
        (0.0, t_max),
        [0.0, 0.0],
        t_eval=ts,
        method="DOP853",
        rtol=1e-13,
        atol=1e-15,
    )
    assert sol.success, f"solve_ivp failed: {sol.message}"
    return np.asarray(sol.y[0], dtype=float)


def motulsky_mahan_kinetics_ode_fit(cf: dict) -> None:
    cid = "motulsky_mahan_kinetics_ode_fit"
    inp = oracle_io.get_inputs(cf, cid)
    st = oracle_io.get_settings(cf, cid)
    ts = np.asarray(inp["t"], dtype=float)
    i_concs = [float(v) for v in inp["i_concs"]]
    y_curves = [np.asarray(row, dtype=float) for row in inp["y_curves"]]
    kon1 = float(st["kon1"])
    koff1 = float(st["koff1"])
    l_conc = float(st["L"])

    def residuals(params: np.ndarray) -> np.ndarray:
        bmax, kon2, koff2 = float(params[0]), float(params[1]), float(params[2])
        parts = [
            solve_motulsky_mahan_ode(ts, bmax, kon1, koff1, kon2, koff2, l_conc, ic) - yc
            for ic, yc in zip(i_concs, y_curves)
        ]
        return np.concatenate(parts)

    sol = optimize.least_squares(
        residuals,
        x0=np.array([95.0, 2.0e6, 0.05], dtype=float),
        bounds=([0.0, 0.0, 1e-12], [np.inf, np.inf, np.inf]),
        jac="3-point",
        diff_step=1e-5,
        x_scale="jac",
        xtol=1e-13,
        ftol=1e-13,
        gtol=1e-13,
    )
    assert sol.success, f"{cid}: least_squares failed: {sol.message}"
    bmax_hat, kon2_hat, koff2_hat = (float(v) for v in sol.x)
    pred0 = solve_motulsky_mahan_ode(ts, bmax_hat, kon1, koff1, kon2_hat, koff2_hat, l_conc, i_concs[0])
    pred1 = solve_motulsky_mahan_ode(ts, bmax_hat, kon1, koff1, kon2_hat, koff2_hat, l_conc, i_concs[1])
    rss = float(2.0 * sol.cost)
    oracle_io.set_expected_many(
        cf,
        cid,
        {
            "Bmax": bmax_hat,
            "kon2": kon2_hat,
            "koff2": koff2_hat,
            "rss": rss,
            "fitted_ds0": pred0.tolist(),
            "fitted_ds1": pred1.tolist(),
        },
    )


def solve_specific_depletion_equilibrium(
    l_tots: np.ndarray,
    rt: float,
    kd: float,
    ns: float,
) -> np.ndarray:
    """Solve raw 3-species mass-action + conservation equations for [L_free], [R_free], [RL]."""
    out = np.empty_like(l_tots, dtype=float)
    for idx, lt in enumerate(l_tots):
        lt_f = float(lt)
        if lt_f == 0.0:
            out[idx] = 0.0
            continue

        def eq_residual(log_species: np.ndarray) -> np.ndarray:
            lf, rf, rl = np.exp(log_species)
            return np.array(
                [
                    log_species[2] + np.log(kd) - log_species[0] - log_species[1],
                    (rf + rl - rt) / rt,
                    ((1.0 + ns) * lf + rl - lt_f) / lt_f,
                ],
                dtype=float,
            )

        rl0 = 0.5 * min(rt, lt_f / (1.0 + ns))
        lf0 = max((lt_f - rl0) / (1.0 + ns), 1e-12)
        rf0 = max(rt - rl0, 1e-12)
        sol = optimize.root(
            eq_residual,
            np.log([lf0, rf0, max(rl0, 1e-12)]),
            method="hybr",
            tol=1e-12,
        )
        lf, rf, rl = (float(v) for v in np.exp(sol.x))
        assert abs(kd * rl - rf * lf) <= 1e-11 * max(kd * rt, rt * lt_f, 1.0)
        assert abs(rf + rl - rt) <= 1e-11 * max(rt, 1.0)
        assert abs((1.0 + ns) * lf + rl - lt_f) <= 1e-11 * max(lt_f, 1.0)
        out[idx] = rl
    return out


def one_site_specific_ligand_depletion_eq_fit(cf: dict) -> None:
    cid = "one_site_specific_ligand_depletion_eq_fit"
    inp = oracle_io.get_inputs(cf, cid)
    st = oracle_io.get_settings(cf, cid)
    xs = np.asarray(inp["x"], dtype=float)
    ys = np.asarray(inp["y"], dtype=float)
    ns = float(st["NS"])

    def residuals(params: np.ndarray) -> np.ndarray:
        return solve_specific_depletion_equilibrium(xs, float(params[0]), float(params[1]), ns) - ys

    sol = optimize.least_squares(
        residuals,
        x0=np.array([22.0, 4.0], dtype=float),
        bounds=([0.0, 1e-12], [np.inf, np.inf]),
        jac="3-point",
        diff_step=1e-6,
        x_scale="jac",
        xtol=1e-14,
        ftol=1e-14,
        gtol=1e-14,
    )
    assert sol.success, f"{cid}: least_squares failed: {sol.message}"
    rt_hat, kd_hat = float(sol.x[0]), float(sol.x[1])
    fitted = solve_specific_depletion_equilibrium(xs, rt_hat, kd_hat, ns)
    oracle_io.set_expected_many(
        cf,
        cid,
        {
            "Rt": rt_hat,
            "Kd": kd_hat,
            "rss": float(2.0 * sol.cost),
            "fitted": fitted.tolist(),
        },
    )


def solve_competition_depletion_equilibrium(
    log_i_molar: np.ndarray,
    rt: float,
    hot_nm: float,
    kd_nm: float,
    log_ki: float,
    ns: float,
) -> np.ndarray:
    """Solve raw 5-species 2-ligand mass-action + conservation system in nM."""
    ki_nm = 10.0 ** (log_ki + 9.0)
    out = np.empty_like(log_i_molar, dtype=float)
    for idx, x0 in enumerate(log_i_molar):
        i_tot = 10.0 ** (float(x0) + 9.0)

        def eq_residual(log_species: np.ndarray) -> np.ndarray:
            rf, lf, ifree, rl, ri = np.exp(log_species)
            return np.array(
                [
                    log_species[3] + np.log(kd_nm) - log_species[0] - log_species[1],
                    log_species[4] + np.log(ki_nm) - log_species[0] - log_species[2],
                    (rf + rl + ri - rt) / rt,
                    ((1.0 + ns) * lf + rl - hot_nm) / hot_nm,
                    (ifree + ri - i_tot) / i_tot,
                ],
                dtype=float,
            )

        rf0 = rt / (1.0 + hot_nm / (kd_nm * (1.0 + ns)) + i_tot / ki_nm)
        lf0 = hot_nm / (1.0 + ns + rf0 / kd_nm)
        if0 = i_tot / (1.0 + rf0 / ki_nm)
        rl0 = rf0 * lf0 / kd_nm
        ri0 = rf0 * if0 / ki_nm
        init = np.log(np.maximum([rf0, lf0, if0, rl0, ri0], 1e-30))
        sol = optimize.root(eq_residual, init, method="hybr", tol=1e-12)
        rf, lf, ifree, rl, ri = (float(v) for v in np.exp(sol.x))
        assert abs(kd_nm * rl - rf * lf) <= 1e-11 * max(kd_nm * hot_nm, rt * hot_nm, 1.0)
        assert abs(ki_nm * ri - rf * ifree) <= 1e-11 * max(ki_nm * i_tot, rt * i_tot, 1.0)
        assert abs(rf + rl + ri - rt) <= 1e-11 * max(rt, 1.0)
        assert abs((1.0 + ns) * lf + rl - hot_nm) <= 1e-11 * max(hot_nm, 1.0)
        assert abs(ifree + ri - i_tot) <= 1e-11 * max(i_tot, 1.0)
        out[idx] = rl + ns * lf
    return out


def one_site_competition_ligand_depletion_eq_fit(cf: dict) -> None:
    cid = "one_site_competition_ligand_depletion_eq_fit"
    inp = oracle_io.get_inputs(cf, cid)
    xs = np.asarray(inp["x"], dtype=float)
    hot_concs = [float(v) for v in inp["hot_concs_nm"]]
    y_curves = [np.asarray(row, dtype=float) for row in inp["y_curves"]]

    def residuals(params: np.ndarray) -> np.ndarray:
        rt, kd_nm, log_ki, ns = (float(v) for v in params)
        parts = [
            solve_competition_depletion_equilibrium(xs, rt, hot, kd_nm, log_ki, ns) - yc
            for hot, yc in zip(hot_concs, y_curves)
        ]
        return np.concatenate(parts)

    sol = optimize.least_squares(
        residuals,
        x0=np.array([10.0, 1.5, -8.0, 0.08], dtype=float),
        bounds=([0.0, 1e-12, -20.0, 0.0], [np.inf, np.inf, 0.0, np.inf]),
        jac="3-point",
        diff_step=1e-6,
        x_scale="jac",
        xtol=1e-14,
        ftol=1e-14,
        gtol=1e-14,
    )
    assert sol.success, f"{cid}: least_squares failed: {sol.message}"
    rt_hat, kd_hat, log_ki_hat, ns_hat = (float(v) for v in sol.x)
    pred0 = solve_competition_depletion_equilibrium(xs, rt_hat, hot_concs[0], kd_hat, log_ki_hat, ns_hat)
    pred1 = solve_competition_depletion_equilibrium(xs, rt_hat, hot_concs[1], kd_hat, log_ki_hat, ns_hat)
    oracle_io.set_expected_many(
        cf,
        cid,
        {
            "Rt": rt_hat,
            "KdNM": kd_hat,
            "LogKi": log_ki_hat,
            "NS": ns_hat,
            "rss": float(2.0 * sol.cost),
            "fitted_ds0": pred0.tolist(),
            "fitted_ds1": pred1.tolist(),
        },
    )


def solve_allosteric_thermodynamic_box(
    a_concs: np.ndarray,
    bmax: float,
    kd: float,
    alpha: float,
    kb: float,
    b_conc: float,
) -> np.ndarray:
    """Solve the raw 4-state ternary-complex thermodynamic box ([R], [AR], [RB], [ARB])."""
    out = np.empty_like(a_concs, dtype=float)
    rhs = np.array([0.0, 0.0, 0.0, bmax], dtype=float)
    for idx, a_val in enumerate(a_concs):
        a = float(a_val)
        matrix = np.array(
            [
                [a, -kd, 0.0, 0.0],
                [b_conc, 0.0, -kb, 0.0],
                [0.0, alpha * b_conc, 0.0, -kb],
                [1.0, 1.0, 1.0, 1.0],
            ],
            dtype=float,
        )
        states = np.linalg.solve(matrix, rhs)
        # Microscopic reversibility check on the 4th edge: alpha * [A] * [RB] == Kd * [ARB].
        assert abs(alpha * a * states[2] - kd * states[3]) <= 1e-11 * max(bmax * max(a, kd), 1.0)
        out[idx] = float(states[1] + states[3])
    return out


def allosteric_modulator_saturation_box_fit(cf: dict, cid: str, x0: list[float]) -> None:
    inp = oracle_io.get_inputs(cf, cid)
    xs = np.asarray(inp["x"], dtype=float)
    mod_concs = [float(v) for v in inp["mod_concs"]]
    y_curves = [np.asarray(row, dtype=float) for row in inp["y_curves"]]

    def residuals(params: np.ndarray) -> np.ndarray:
        bmax, kd, alpha, kb = (float(v) for v in params)
        parts = [
            solve_allosteric_thermodynamic_box(xs, bmax, kd, alpha, kb, mc) - yc
            for mc, yc in zip(mod_concs, y_curves)
        ]
        return np.concatenate(parts)

    sol = optimize.least_squares(
        residuals,
        x0=np.asarray(x0, dtype=float),
        bounds=([0.0, 1e-12, 0.0, 1e-12], [np.inf, np.inf, np.inf, np.inf]),
        jac="3-point",
        diff_step=1e-6,
        x_scale="jac",
        xtol=1e-14,
        ftol=1e-14,
        gtol=1e-14,
    )
    assert sol.success, f"{cid}: least_squares failed: {sol.message}"
    bmax_hat, kd_hat, alpha_hat, kb_hat = (float(v) for v in sol.x)
    fitted = [
        solve_allosteric_thermodynamic_box(xs, bmax_hat, kd_hat, alpha_hat, kb_hat, mc).tolist()
        for mc in mod_concs
    ]
    oracle_io.set_expected_many(
        cf,
        cid,
        {
            "Bmax": bmax_hat,
            "Kd": kd_hat,
            "alpha": alpha_hat,
            "Kb": kb_hat,
            "rss": float(2.0 * sol.cost),
            "fitted": fitted,
        },
    )


def robust_cauchy_linear_exact_rsdr(cf: dict) -> None:
    cid = "robust_cauchy_linear_exact_rsdr"
    inp = oracle_io.get_inputs(cf, cid)
    st = oracle_io.get_settings(cf, cid)
    xs = np.asarray(inp["x"], dtype=float)
    ys = np.asarray(inp["y"], dtype=float)
    c = float(st["inlier_abs_residual"])
    k_free = int(st["k_free"])
    n_obs = len(xs)
    rsdr_exact = c * n_obs / (n_obs - k_free)

    sol = optimize.least_squares(
        lambda p: (p[0] + p[1] * xs) - ys,
        x0=np.array([10.0, 2.5], dtype=float),
        loss="cauchy",
        f_scale=rsdr_exact,
        method="trf",
        xtol=1e-15,
        ftol=1e-15,
        gtol=1e-15,
    )
    assert sol.success, f"{cid}: least_squares failed: {sol.message}"
    fitted = sol.x[0] + sol.x[1] * xs
    p68_check = float(np.quantile(np.abs(ys - fitted), P68_NORMAL_PROB, method="linear"))
    assert abs(p68_check - c) <= 1e-12, f"{cid}: exact-RSDR construction broken (p68={p68_check}, c={c})"
    oracle_io.set_expected_many(
        cf,
        cid,
        {
            "YIntercept": float(sol.x[0]),
            "Slope": float(sol.x[1]),
            "rsdr": float(rsdr_exact),
            "fitted": fitted.tolist(),
        },
    )


def robust_cauchy_nonlinear_exact_rsdr(cf: dict) -> None:
    cid = "robust_cauchy_nonlinear_exact_rsdr"
    inp = oracle_io.get_inputs(cf, cid)
    st = oracle_io.get_settings(cf, cid)
    xs = np.asarray(inp["x"], dtype=float)
    ys = np.asarray(inp["y"], dtype=float)
    c = float(st["inlier_abs_residual"])
    k_free = int(st["k_free"])
    n_obs = len(xs)
    rsdr_exact = c * n_obs / (n_obs - k_free)

    sol = optimize.least_squares(
        lambda p: (p[0] * xs / (p[1] + xs)) - ys,
        x0=np.array([120.0, 3.0], dtype=float),
        bounds=([0.0, 1e-12], [np.inf, np.inf]),
        loss="cauchy",
        f_scale=rsdr_exact,
        method="trf",
        xtol=1e-15,
        ftol=1e-15,
        gtol=1e-15,
    )
    assert sol.success, f"{cid}: least_squares failed: {sol.message}"
    fitted = sol.x[0] * xs / (sol.x[1] + xs)
    p68_check = float(np.quantile(np.abs(ys - fitted), P68_NORMAL_PROB, method="linear"))
    assert abs(p68_check - c) <= 1e-12, f"{cid}: exact-RSDR construction broken (p68={p68_check}, c={c})"
    oracle_io.set_expected_many(
        cf,
        cid,
        {
            "Vmax": float(sol.x[0]),
            "Km": float(sol.x[1]),
            "rsdr": float(rsdr_exact),
            "fitted": fitted.tolist(),
        },
    )


def main() -> None:
    case_path = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else ORACLE_PATH
    cf = oracle_io.load_case_file(case_path)
    motulsky_mahan_kinetics_ode_fit(cf)
    one_site_specific_ligand_depletion_eq_fit(cf)
    one_site_competition_ligand_depletion_eq_fit(cf)
    allosteric_modulator_saturation_box_fit(
        cf, "allosteric_modulator_saturation_positive_coop", [220.0, 3.0, 3.0, 10.0]
    )
    allosteric_modulator_saturation_box_fit(
        cf, "allosteric_modulator_saturation_negative_coop", [220.0, 2.5, 0.5, 8.0]
    )
    robust_cauchy_linear_exact_rsdr(cf)
    robust_cauchy_nonlinear_exact_rsdr(cf)
    cf["versions"] = {}
    oracle_io.record_versions(cf, packages=("numpy", "scipy"))
    oracle_io.save_case_file(case_path, cf)
    print(f"Updated {case_path} ({len(cf['cases'])} cases)")


if __name__ == "__main__":
    main()
