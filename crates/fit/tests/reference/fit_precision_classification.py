# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Generate independent high-precision SC-A4.6 / R39.30 fit-precision oracles with mpmath.

Run with:
    uv run --script crates/fit/tests/reference/fit_precision_classification.py

References:
- Seber, G. A. F. & Wild, C. J. (1989). Nonlinear Regression. Wiley, Ch. 2.
- Bates, D. M. & Watts, D. G. (1988). Nonlinear Regression Analysis and Its Applications. Wiley, Ch. 2.
- Higham, N. J. (2002). Accuracy and Stability of Numerical Algorithms (2nd ed.). SIAM, Ch. 3-4.
- Motulsky, H. & Christopoulos, A. (2004). Fitting Models to Biological Data Using Linear and Nonlinear Regression. Oxford University Press.
"""

import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

ORACLE_PATH = REPO_ROOT / "crates" / "fit" / "tests" / "oracles" / "fit_precision_classification.json"

mp.dps = 80


def rel_assert(name, value, tol):
    return {
        "name": name,
        "expected": oracle_io._encode_value(float(value)),
        "comparator": {"kind": "rel", "tol": tol},
    }


def exact_assert(name, value):
    return {
        "name": name,
        "expected": oracle_io._encode_value(value),
        "comparator": {"kind": "exact"},
    }


def student_t_two_sided_isf(alpha, df):
    """Exact two-sided Student-t critical value t_{df, 1-alpha/2}."""
    nu = mp.mpf(df)
    target = mp.mpf(alpha)

    def tail_eq(t):
        return mp.betainc(nu / 2, mp.mpf("0.5"), 0, nu / (nu + t * t), regularized=True) - target

    return mp.findroot(tail_eq, (mp.mpf("1.5"), mp.mpf("10.0")), solver="anderson", tol=mp.mpf("1e-70"))


def solve_mm_mpmath(xs, ys, vmax_init, km_init):
    """High-precision Gauss-Newton nonlinear least squares for y = Vmax * x / (Km + x)."""
    xs_m = [mp.mpf(x) for x in xs]
    ys_m = [mp.mpf(y) for y in ys]
    vmax = mp.mpf(vmax_init)
    km = mp.mpf(km_init)
    n = len(xs_m)
    for _ in range(40):
        jtj00 = jtj01 = jtj11 = mp.mpf(0)
        jtr0 = jtr1 = mp.mpf(0)
        for x, y in zip(xs_m, ys_m):
            denom = km + x
            yhat = vmax * x / denom
            r = y - yhat
            j0 = x / denom
            j1 = -vmax * x / (denom * denom)
            jtj00 += j0 * j0
            jtj01 += j0 * j1
            jtj11 += j1 * j1
            jtr0 += j0 * r
            jtr1 += j1 * r
        det = jtj00 * jtj11 - jtj01 * jtj01
        d0 = (jtj11 * jtr0 - jtj01 * jtr1) / det
        d1 = (-jtj01 * jtr0 + jtj00 * jtr1) / det
        vmax += d0
        km += d1
        if max(abs(d0) / abs(vmax), abs(d1) / abs(km)) < mp.mpf("1e-60"):
            break

    res = [y - vmax * x / (km + x) for x, y in zip(xs_m, ys_m)]
    sse = sum(r * r for r in res)
    df = n - 2
    sigma = mp.sqrt(sse / df)
    jtj00 = jtj01 = jtj11 = mp.mpf(0)
    for x in xs_m:
        denom = km + x
        j0 = x / denom
        j1 = -vmax * x / (denom * denom)
        jtj00 += j0 * j0
        jtj01 += j0 * j1
        jtj11 += j1 * j1
    det = jtj00 * jtj11 - jtj01 * jtj01
    se_vmax = sigma * mp.sqrt(jtj11 / det)
    se_km = sigma * mp.sqrt(jtj00 / det)
    y_max = max(abs(y) for y in ys_m)
    rel_rms = mp.sqrt(sse / n) / y_max
    return vmax, km, sse, se_vmax, se_km, rel_rms


def main():
    t2_95 = student_t_two_sided_isf(mp.mpf("0.05"), 2)
    t5_95 = student_t_two_sided_isf(mp.mpf("0.05"), 5)
    cases = []

    # 1. SC-A4.6 constant response [1, 2, 3] scaled across units.
    rel_rms_const = mp.sqrt(mp.mpf(2) / mp.mpf(3)) / mp.mpf(3)
    cases.append({
        "id": "constant_123_unit_invariant",
        "kind": "exact",
        "source": "Analytical OLS mean on [1, 2, 3] * scale (Seber & Wild 1989, Ch. 2; Higham 2002, Ch. 3-4)",
        "inputs": {"x": [1.0, 2.0, 3.0], "base_y": [1.0, 2.0, 3.0], "scales": [1.0, 1e-9, 1e-16, 1e-160, 1e-200, 1e150]},
        "settings": {"model": "HorizontalLineModel", "df": 2, "confidence": 0.95},
        "assertions": [
            rel_assert("mean_unit", 2.0, 1e-12),
            rel_assert("sse_unit", 2.0, 1e-12),
            rel_assert("se_unit", 1 / mp.sqrt(3), 1e-12),
            rel_assert("ci_lo_unit", 2 - t2_95 / mp.sqrt(3), 1e-9),
            rel_assert("ci_hi_unit", 2 + t2_95 / mp.sqrt(3), 1e-9),
            rel_assert("rel_rms", rel_rms_const, 1e-12),
            rel_assert("t_crit_df2_95", t2_95, 1e-12),
            exact_assert("is_exact_fit", False),
        ],
    })

    # 2. Shifted constant baseline 1000 + eps * [-1, 0, 1] with genuine nonzero residual variance.
    for eps_str in ["1e-6", "1e-9", "1e-10"]:
        eps = mp.mpf(eps_str)
        mean_val = mp.mpf(1000)
        se_val = eps / mp.sqrt(3)
        rel_rms_val = mp.sqrt(2 * eps * eps / 3) / (mean_val + eps)
        cases.append({
            "id": f"shifted_constant_1000_eps_{eps_str}",
            "kind": "exact",
            "source": "Analytical OLS mean on 1000 + eps*[-1, 0, 1] (Higham 2002, Ch. 3-4)",
            "inputs": {"x": [1.0, 2.0, 3.0], "baseline": 1000.0, "eps": float(eps_str), "scales": [1.0, 1e-9]},
            "settings": {"model": "HorizontalLineModel", "df": 2, "confidence": 0.95},
            "assertions": [
                rel_assert("mean_unit", mean_val, 1e-12),
                rel_assert("se_unit", se_val, 1e-2 if eps_str == "1e-10" else (1e-4 if eps_str == "1e-9" else 1e-5)),
                rel_assert("rel_rms", rel_rms_val, 1e-2 if eps_str == "1e-10" else (1e-4 if eps_str == "1e-9" else 1e-5)),
                exact_assert("is_exact_fit", False),
            ],
        })

    # 3. Exact positive-df Michaelis-Menten across units (df = 5).
    xs_mm = [1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0]
    noise_mm = [0.5, -0.6, 0.8, -0.9, 1.0, -0.7, 0.4]
    ys_mm_exact_unit = [float(mp.mpf(50) * mp.mpf(x) / (mp.mpf(5) + mp.mpf(x))) for x in xs_mm]
    cases.append({
        "id": "mm_exact_positive_df_unit_invariant",
        "kind": "exact",
        "source": "Exact noiseless Michaelis-Menten evaluation (Seber & Wild 1989, Ch. 2)",
        "inputs": {"x": xs_mm, "y_unit": ys_mm_exact_unit, "scales": [1.0, 1e-9, 1e9, 1e-16, 1e-160]},
        "settings": {"model": "michaelis_menten", "vmax": 50.0, "km": 5.0, "df": 5},
        "assertions": [
            rel_assert("vmax_unit", 50.0, 1e-10),
            rel_assert("km_unit", 5.0, 1e-10),
            exact_assert("is_exact_fit", True),
            rel_assert("rounding_rel_rms_bound", 64 * mp.mpf(2) ** -52, 1e-14),
        ],
    })

    # 4. Exact positive-df one-phase decay across units (df = 5).
    xs_dc = [0.0, 1.0, 2.0, 4.0, 6.0, 8.0, 10.0, 12.0]
    ys_dc_exact_unit = [float(mp.mpf(10) + mp.mpf(90) * mp.exp(-mp.mpf("0.3") * mp.mpf(x))) for x in xs_dc]
    cases.append({
        "id": "decay_exact_positive_df_unit_invariant",
        "kind": "exact",
        "source": "Exact noiseless one-phase exponential decay evaluation (Seber & Wild 1989, Ch. 2)",
        "inputs": {"x": xs_dc, "y_unit": ys_dc_exact_unit, "scales": [1.0, 1e-9, 1e9, 1e-16, 1e-160]},
        "settings": {"model": "one_phase_decay", "y0": 100.0, "plateau": 10.0, "k": 0.3, "df": 5},
        "assertions": [
            rel_assert("y0_unit", 100.0, 1e-10),
            rel_assert("plateau_unit", 10.0, 1e-10),
            rel_assert("k_unit", 0.3, 1e-10),
            exact_assert("is_exact_fit", True),
        ],
    })

    # 5. Near-exact noisy Michaelis-Menten solved in 80-digit mpmath (df = 5).
    for rel_str in ["1e-3", "1e-6", "1e-9", "1e-12"]:
        rel = mp.mpf(rel_str)
        ys_m = [mp.mpf(50) * mp.mpf(x) / (mp.mpf(5) + mp.mpf(x)) + rel * mp.mpf(50) * mp.mpf(e) for x, e in zip(xs_mm, noise_mm)]
        vmax, km, sse, se_vmax, se_km, rel_rms = solve_mm_mpmath(xs_mm, ys_m, 50, 5)
        cases.append({
            "id": f"mm_near_exact_noisy_rel_{rel_str}",
            "kind": "exact",
            "source": "80-digit mpmath Gauss-Newton fit on Michaelis-Menten with relative noise (Bates & Watts 1988, Ch. 2)",
            "inputs": {"x": xs_mm, "noise": noise_mm, "rel": float(rel_str), "scales": [1.0, 1e-9]},
            "settings": {"model": "michaelis_menten", "vmax_true": 50.0, "km_true": 5.0, "df": 5, "confidence": 0.95},
            "assertions": [
                rel_assert("vmax_unit", vmax, 1e-10),
                rel_assert("km_unit", km, 1e-9),
                rel_assert("sse_unit", sse, 1e-3),
                rel_assert("se_vmax_unit", se_vmax, 1e-3),
                rel_assert("se_km_unit", se_km, 1e-3),
                rel_assert("rel_rms", rel_rms, 1e-3),
                rel_assert("t_crit_df5_95", t5_95, 1e-12),
                exact_assert("is_exact_fit", False),
            ],
        })

    case_file = {
        "schema_version": 1,
        "generator": "crates/fit/tests/reference/fit_precision_classification.py",
        "versions": {},
        "notes": "Independent 80-digit mpmath oracles for SC-A4.6 / R39.30 exact vs near-exact vs constant-response fit uncertainty across measurement units.",
        "cases": cases,
    }
    oracle_io.record_versions(case_file, packages=["mpmath"])
    oracle_io.save_case_file(ORACLE_PATH, case_file)
    print(f"Wrote {len(cases)} cases to {ORACLE_PATH}")


if __name__ == "__main__":
    main()
