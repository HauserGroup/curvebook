# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Generate independent high-precision Sebaugh (2011) & Sebaugh & McCray (2003)
4PL bend-point and absolute-IC50 coverage D1 oracles with mpmath.

Run with:
    uv run --script crates/fit/tests/reference/sebaugh_plateau_oracles.py

The Rust integration tests in `crates/fit/tests/core_suite/sebaugh_and_diagnostics.rs`
load the verified binary64 values offline from `crates/fit/tests/oracles/sebaugh_plateau.json`.

References:
- Sebaugh, J. L., & McCray, P. D. (2003). Defining the linear portion of a sigmoid-shaped
  curve: bend points. Pharmaceutical Statistics, 2(3), 167-174. doi:10.1002/pst.062
- Sebaugh, J. L. (2011). Guidelines for accurate EC50/IC50 estimation.
  Pharmaceutical Statistics, 10(2), 128-134. doi:10.1002/pst.426
"""

import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

ORACLE_PATH = REPO_ROOT / "crates" / "fit" / "tests" / "oracles" / "sebaugh_plateau.json"

mp.dps = 80
SEBAUGH_K = mp.mpf("4.6805")


def exact_bend_constant():
    """Exact root z > 1 of 1 + z + ln(z) - z*ln(z) = 0 (Sebaugh & McCray 2003, Eqs. 5-7)."""
    return mp.findroot(lambda z: 1 + z + mp.log(z) - z * mp.log(z), mp.mpf("4.68"), tol=mp.mpf("1e-60"))


def linear_bend_points(a, d, b, c, k=SEBAUGH_K):
    """Sebaugh (2011) Eq. 3 bend points on linear concentration scale."""
    abs_b = abs(b)
    x_lo = c * mp.power(k, -1 / abs_b)
    x_hi = c * mp.power(k, 1 / abs_b)
    y_lo = a + (d - a) / (1 + k)
    y_hi = a + (d - a) * k / (1 + k)
    return x_lo, x_hi, y_lo, y_hi


def log_bend_points(log_c50, b, k=SEBAUGH_K):
    """Sebaugh (2011) Eq. 3 bend points on log10 concentration scale."""
    delta = mp.log10(k) / abs(b)
    return log_c50 - delta, log_c50 + delta


def approx_assertion(name, val, abs_tol=1e-12, rel_tol=1e-12):
    return {
        "name": name,
        "expected": oracle_io._encode_value(float(val)),
        "comparator": {"kind": "approx", "abs_tol": abs_tol, "rel_tol": rel_tol},
    }


def exact_int_assertion(name, val):
    return {
        "name": name,
        "expected": int(val),
        "comparator": {"kind": "exact"},
    }


def build_cases():
    z_exact = exact_bend_constant()

    # 1. Sebaugh & McCray (2003) Fig. 1 & Fig. 3(a), pp. 168, 170-171.
    fig3a_pairs = [
        (5.0, 1.296),
        (5.0, 1.363),
        (2.5, 1.234),
        (2.5, 1.281),
        (1.25, 1.018),
        (1.25, 1.195),
        (0.625, 0.902),
        (0.625, 0.845),
        (0.3125, 0.671),
        (0.3125, 0.538),
        (0.15625, 0.400),
        (0.078125, 0.296),
        (0.078125, 0.293),
        (0.0390625, 0.254),
        (0.0390625, 0.241),
    ]
    a_03, d_03, b_03, c_03 = mp.mpf("0.212"), mp.mpf("1.38"), mp.mpf("1.359"), mp.mpf("0.517")
    x_lo_03, x_hi_03, y_lo_03, y_hi_03 = linear_bend_points(a_03, d_03, b_03, c_03)
    distinct_03 = sorted({x for x, _ in fig3a_pairs})
    n_lo_03 = sum(1 for x in distinct_03 if mp.mpf(str(x)) < x_lo_03)
    n_hi_03 = sum(1 for x in distinct_03 if mp.mpf(str(x)) > x_hi_03)

    case_2003 = {
        "id": "sebaugh_mccray_2003_fig1_fig3a",
        "kind": "published",
        "source": "Sebaugh & McCray (2003), Pharmaceutical Statistics 2(3):167-174, doi:10.1002/pst.062, Fig. 1 & Fig. 3(a), pp. 168, 170-171",
        "inputs": {
            "a": 0.212,
            "d": 1.38,
            "b": 1.359,
            "c": 0.517,
            "x": [p[0] for p in fig3a_pairs],
            "y": [p[1] for p in fig3a_pairs],
        },
        "settings": {"equation": "agonist_vs_response_4pl", "k": 4.6805},
        "assertions": [
            approx_assertion("z_exact", z_exact, abs_tol=1e-14, rel_tol=1e-14),
            approx_assertion("x_lo", x_lo_03, abs_tol=1e-12, rel_tol=1e-12),
            approx_assertion("x_hi", x_hi_03, abs_tol=1e-12, rel_tol=1e-12),
            approx_assertion("y_lo", y_lo_03, abs_tol=1e-12, rel_tol=1e-12),
            approx_assertion("y_hi", y_hi_03, abs_tol=1e-12, rel_tol=1e-12),
            exact_int_assertion("distinct_below_x_lo", n_lo_03),
            exact_int_assertion("distinct_above_x_hi", n_hi_03),
        ],
    }

    # 2. Sebaugh (2011) Table I (a), (b), (c), p. 130.
    t1_assertions = []
    for tag, a_s, d_s, b_s, c_s in [
        ("a", "2.3", "103.7", "0.69", "1.57"),
        ("b", "1.6", "111.7", "0.63", "2.04"),
        ("c", "-0.3", "196.1", "0.46", "15.33"),
    ]:
        xl, xh, yl, yh = linear_bend_points(mp.mpf(a_s), mp.mpf(d_s), mp.mpf(b_s), mp.mpf(c_s))
        t1_assertions.extend([
            approx_assertion(f"{tag}.x_lo", xl),
            approx_assertion(f"{tag}.x_hi", xh),
            approx_assertion(f"{tag}.y_lo", yl),
            approx_assertion(f"{tag}.y_hi", yh),
        ])

    case_table1 = {
        "id": "sebaugh_2011_table1_abc",
        "kind": "published",
        "source": "Sebaugh (2011), Pharmaceutical Statistics 10(2):128-134, doi:10.1002/pst.426, Table I & Eq. 3, p. 130",
        "inputs": {
            "a": {"a": 2.3, "d": 103.7, "b": 0.69, "c": 1.57},
            "b": {"a": 1.6, "d": 111.7, "b": 0.63, "c": 2.04},
            "c": {"a": -0.3, "d": 196.1, "b": 0.46, "c": 15.33},
        },
        "settings": {"k": 4.6805},
        "assertions": t1_assertions,
    }

    # 3. Log-X 4PL exact bend points (agonist, inhibitor, negative slope).
    ag_lo, ag_hi = log_bend_points(mp.mpf("-6.0"), mp.mpf("1.25"))
    in_lo, in_hi = log_bend_points(mp.mpf("-7.0"), mp.mpf("0.8"))
    neg_lo, neg_hi = log_bend_points(mp.mpf("-6.0"), mp.mpf("-1.5"))

    case_log_x = {
        "id": "relative_4pl_log_x_bend_points",
        "kind": "exact",
        "source": "crates/fit/tests/reference/sebaugh_plateau_oracles.py (Sebaugh 2011 Eq. 3, mpmath 1.4.1)",
        "inputs": {
            "agonist_log_ec50": -6.0,
            "agonist_hill": 1.25,
            "inhibitor_log_ic50": -7.0,
            "inhibitor_hill": 0.8,
            "neg_slope_log_ec50": -6.0,
            "neg_slope_hill": -1.5,
        },
        "settings": {"k": 4.6805},
        "assertions": [
            approx_assertion("agonist.x_lo", ag_lo),
            approx_assertion("agonist.x_hi", ag_hi),
            approx_assertion("inhibitor.x_lo", in_lo),
            approx_assertion("inhibitor.x_hi", in_hi),
            approx_assertion("neg_slope.x_lo", neg_lo),
            approx_assertion("neg_slope.x_hi", neg_hi),
        ],
    }

    # 4. Linear-X 4PL with exact X = 0.0 supporting lower plateau.
    lin_lo, lin_hi, _, _ = linear_bend_points(mp.mpf("10.0"), mp.mpf("110.0"), mp.mpf("1.0"), mp.mpf("10.0"))
    case_lin_zero = {
        "id": "relative_4pl_linear_x_zero_dose",
        "kind": "exact",
        "source": "crates/fit/tests/reference/sebaugh_plateau_oracles.py (Sebaugh 2011 Eq. 3, mpmath 1.4.1)",
        "inputs": {
            "bottom": 10.0,
            "top": 110.0,
            "ec50": 10.0,
            "hill": 1.0,
            "x_supported": [0.0, 1.0, 5.0, 10.0, 20.0, 100.0, 500.0],
            "x_unsupported_low": [0.0, 5.0, 10.0, 20.0, 100.0, 500.0],
        },
        "settings": {"equation": "agonist_vs_response_4pl", "k": 4.6805},
        "assertions": [
            approx_assertion("x_lo", lin_lo),
            approx_assertion("x_hi", lin_hi),
            exact_int_assertion("supported_low_count", 2),
            exact_int_assertion("supported_high_count", 2),
            exact_int_assertion("unsupported_low_count", 1),
        ],
    }

    # 5. Absolute IC50 predicted-response rule (Sebaugh 2011, Table IV, pp. 132-133).
    # True curve: Bottom = 5, Top = 95, LogIC50 = -6.0, HillSlope = 1.2, Control0 = 0, Control100 = 100 (fifty = 50).
    bot_abs, top_abs, mid_abs, hill_abs = mp.mpf("5.0"), mp.mpf("95.0"), mp.mpf("-6.0"), mp.mpf("1.2")
    fifty_abs = mp.mpf("50.0")
    # Since Bottom=5, Top=95 are symmetric around 50, log_rel_ic50 = mid_abs = -6.0.
    def eval_abs_4pl(lx):
        p = mp.power(10, (lx - mid_abs) * hill_abs)
        return bot_abs + (top_abs - bot_abs) / (1 + p)

    y_pred_m612 = eval_abs_4pl(mp.mpf("-6.12"))
    y_pred_m588 = eval_abs_4pl(mp.mpf("-5.88"))
    case_abs = {
        "id": "absolute_ic50_predicted_vs_observed",
        "kind": "exact",
        "source": "crates/fit/tests/reference/sebaugh_plateau_oracles.py (Sebaugh 2011 Table IV & §8, mpmath 1.4.1)",
        "inputs": {
            "bottom": 5.0,
            "top": 95.0,
            "log_ic50": -6.0,
            "hill": 1.2,
            "control0": 0.0,
            "control100": 100.0,
            "x_above_probe": -6.12,
            "x_below_probe": -5.88,
        },
        "settings": {"equation": "absolute_ic50_4pl"},
        "assertions": [
            approx_assertion("fifty_midpoint", fifty_abs),
            approx_assertion("y_pred_at_minus_6_12", y_pred_m612),
            approx_assertion("y_pred_at_minus_5_88", y_pred_m588),
        ],
    }

    return [case_2003, case_table1, case_log_x, case_lin_zero, case_abs]


def main():
    cf = {
        "schema_version": 1,
        "generator": "crates/fit/tests/reference/sebaugh_plateau_oracles.py",
        "versions": {},
        "notes": (
            "Independent 80-digit mpmath & published-table D1 oracles for Sebaugh & McCray (2003) "
            "and Sebaugh (2011) 4PL bend-point and absolute-IC50 coverage checks (R33.20)."
        ),
        "cases": build_cases(),
    }
    oracle_io.record_versions(cf, packages=("mpmath",))
    oracle_io.save_case_file(ORACLE_PATH, cf)
    print(f"Wrote {ORACLE_PATH} ({len(cf['cases'])} cases)")


if __name__ == "__main__":
    main()
