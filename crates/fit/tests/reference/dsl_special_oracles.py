# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent 120-dps mpmath reference generator for DSL special-function and RK45 oracles in `crates/fit`.

Covers:
- `crates/fit/tests/core_suite/d1_r18_4_dsl_builtins_and_init_rules.rs`
- `crates/fit/tests/core_suite/d1_r23_6_fit_oracles.rs` (§7D special-function aliases)
- `crates/fit/tests/core_suite/oracles.rs` (Dormand-Prince RK45 rejected-step retry sizes)

Run with:
    uv run --script crates/fit/tests/reference/dsl_special_oracles.py
"""

from fractions import Fraction
import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

ORACLE_PATH = REPO_ROOT / "crates" / "fit" / "tests" / "oracles" / "dsl_special_mpmath.json"

mp.dps = 120


def fmt(v):
    return format(float(v), ".17g")


def main():
    cf = oracle_io.load_case_file(ORACLE_PATH)
    print("=== d1_r18_4_dsl_builtins_and_init_rules.rs ===")
    rel_map = {
        "Y = hyp1f1(1e-16, 600, 1000)": mp.hyp1f1(mp.mpf("1e-16"), 600, 1000),
        "Y = hyp1f1(1e-15, 200, 350)": mp.hyp1f1(mp.mpf("1e-15"), 200, 350),
        "Y = hyp2f1(1e-16, 500, 180, 0.6)": mp.hyp2f1(mp.mpf("1e-16"), 500, 180, mp.mpf("0.6")),
        "Y = hyp2f1(1e-15, 300, 120, 0.7)": mp.hyp2f1(mp.mpf("1e-15"), 300, 120, mp.mpf("0.7")),
        "Y = hyp1f1(0.5, 1e8, 8.5e7)": mp.hyp1f1(mp.mpf("0.5"), mp.mpf("1e8"), mp.mpf("8.5e7")),
        "Y = hyp2f1(1, 1, 10, 0.5)": mp.hyp2f1(1, 1, 10, mp.mpf("0.5")),
        "Y = besselk(1000, 750)": mp.besselk(1000, 750),
        "Y = besselk(1150, 750)": mp.besselk(1150, 750),
        "Y = besselk(1500, 800)": mp.besselk(1500, 800),
        "Y = besselk(100, 730)": mp.besselk(100, 730),
        "Y = confluent_u(50, 1.02, 0.01)": mp.hyperu(50, mp.mpf("1.02"), mp.mpf("0.01")),
        "Y = confluent_u(50, 1.02, 0.001)": mp.hyperu(50, mp.mpf("1.02"), mp.mpf("0.001")),
        "Y = confluent_u(50, 1.02, 0.0001)": mp.hyperu(50, mp.mpf("1.02"), mp.mpf("0.0001")),
        "Y = confluent_u(100, 1.02, 0.0001)": mp.hyperu(100, mp.mpf("1.02"), mp.mpf("0.0001")),
        "Y = confluent_u(50, 0.98, 0.0001)": mp.hyperu(50, mp.mpf("0.98"), mp.mpf("0.0001")),
        "Y = confluent_u(0.5, 0.99, 1e-30)": mp.hyperu(mp.mpf("0.5"), mp.mpf("0.99"), mp.mpf("1e-30")),
        "Y = confluent_u(2.0, 0.99, 1e-40)": mp.hyperu(2, mp.mpf("0.99"), mp.mpf("1e-40")),
        "Y = confluent_u(1.0, 0.99, 1e-60)": mp.hyperu(1, mp.mpf("0.99"), mp.mpf("1e-60")),
        "Y = besseli0(705)": mp.besseli(0, 705),
        "Y = besseli1(705)": mp.besseli(1, 705),
    }
    oracle_io.set_expected_many(cf, "special_fn_rel_oracles", {k: float(v) for k, v in rel_map.items()})

    eval_map = {
        "Y = hyp1f1(1e-322, 10, 1)": mp.hyp1f1(mp.mpf("1e-322"), 10, 1),
        "Y = hyp2f1(1e-322, 1, 10, 0.5)": mp.hyp2f1(mp.mpf("1e-322"), 1, 10, mp.mpf("0.5")),
        "Y = lngamma(-0.5)": mp.log(abs(mp.gamma(mp.mpf("-0.5")))),
        "Y = lngamma(-3.5)": mp.log(abs(mp.gamma(mp.mpf("-3.5")))),
        "Y = min(3, 1, 2)": 1.0,
        "Y = max(3, 1, 5, 2)": 5.0,
        "Y = min(-2, -10, 4, -5)": -10.0,
        "Y = lngamma(-100.25)": mp.log(abs(mp.gamma(mp.mpf("-100.25")))),
    }
    oracle_io.set_expected_many(cf, "special_fn_eval_oracles", {k: float(v) for k, v in eval_map.items()})

    neg_a_map = {
        "Y = hyp1f1(-3.5, 3, 5)": mp.hyp1f1(mp.mpf("-3.5"), 3, 5),
        "Y = hyp1f1(-8.5, 3, 25)": mp.hyp1f1(mp.mpf("-8.5"), 3, 25),
        "Y = hyp2f1(-3.5, 4, 3, 0.5)": mp.hyp2f1(mp.mpf("-3.5"), 4, 3, mp.mpf("0.5")),
        "Y = hyp2f1(-5.5, 4, 3, 0.5)": mp.hyp2f1(mp.mpf("-5.5"), 4, 3, mp.mpf("0.5")),
    }
    oracle_io.set_expected_many(cf, "hyp_negative_a_oracles", {k: float(v) for k, v in neg_a_map.items()})

    full_domain_map = {
        "Y = hyp2f1(1, 1, 2, -2000)": mp.hyp2f1(1, 1, 2, -2000),
        "Y = hyp2f1(1, 1, 2, -10000)": mp.hyp2f1(1, 1, 2, -10000),
        "Y = hyp2f1(1, 1, 2, -1e6)": mp.hyp2f1(1, 1, 2, mp.mpf("-1e6")),
        "Y = hyp2f1(0.5, 1, 1.5, -100000)": mp.hyp2f1(mp.mpf("0.5"), 1, mp.mpf("1.5"), -100000),
        "Y = hyp2f1(0.5, 1, 1.5, -1e8)": mp.hyp2f1(mp.mpf("0.5"), 1, mp.mpf("1.5"), mp.mpf("-1e8")),
        "Y = hyp2f1(0.5, 0.5, 1, -2000)": mp.hyp2f1(mp.mpf("0.5"), mp.mpf("0.5"), 1, -2000),
        "Y = hyp2f1(0.5, 0.5, 1, -10000)": mp.hyp2f1(mp.mpf("0.5"), mp.mpf("0.5"), 1, -10000),
        "Y = hyp2f1(1, 1, 2, 0.9999)": mp.hyp2f1(1, 1, 2, mp.mpf("0.9999")),
        "Y = hyp2f1(1, 1, 2, 0.999999)": mp.hyp2f1(1, 1, 2, mp.mpf("0.999999")),
        "Y = hyp2f1(0.5, 0.5, 1, 0.9999)": mp.hyp2f1(mp.mpf("0.5"), mp.mpf("0.5"), 1, mp.mpf("0.9999")),
        "Y = hyp2f1(0.5, 1, 1.5, 0.9999)": mp.hyp2f1(mp.mpf("0.5"), 1, mp.mpf("1.5"), mp.mpf("0.9999")),
    }
    oracle_io.set_expected_many(cf, "hyp2f1_full_domain_oracles", {k: float(v) for k, v in full_domain_map.items()})

    for name, val in list(rel_map.items()) + list(neg_a_map.items()):
        print(f"  {name:35s} = {fmt(val)}")

    print("\n=== oracles.rs (Dormand-Prince 5(4) rejected-step retry sizes) ===")
    # Dormand & Prince (1980) Table 2 exact rational Butcher tableau for y' = -lam * y,
    # y(0) = 1, h0 = 0.05, rtol = 1e-8, atol = 1e-10; Hairer, Nørsett & Wanner (1993)
    # §II.4 eq. (4.13) rejected-step scaling h_retry = h0 * 0.9 * ratio^(-1/5).
    dp_a = [
        [],
        [Fraction(1, 5)],
        [Fraction(3, 40), Fraction(9, 40)],
        [Fraction(44, 45), Fraction(-56, 15), Fraction(32, 9)],
        [Fraction(19372, 6561), Fraction(-25360, 2187), Fraction(64448, 6561), Fraction(-212, 729)],
        [Fraction(9017, 3168), Fraction(-355, 33), Fraction(46732, 5247), Fraction(49, 176), Fraction(-5103, 18656)],
    ]
    dp_b = [Fraction(35, 384), Fraction(0), Fraction(500, 1113), Fraction(125, 192), Fraction(-2187, 6784), Fraction(11, 84)]
    dp_bhat = [
        Fraction(5179, 57600),
        Fraction(0),
        Fraction(7571, 16695),
        Fraction(393, 640),
        Fraction(-92097, 339200),
        Fraction(187, 2100),
        Fraction(1, 40),
    ]
    dp_e = [dp_b[i] - dp_bhat[i] for i in range(6)] + [-dp_bhat[6]]
    h0 = Fraction(1, 20)
    rk_updates = {}
    for lam in (5, 6):
        y0 = Fraction(1)
        ks = [-lam * y0]
        for s in range(1, 6):
            ys = y0 + h0 * sum(dp_a[s][j] * ks[j] for j in range(s))
            ks.append(-lam * ys)
        y_next = y0 + h0 * sum(dp_b[j] * ks[j] for j in range(6))
        ks.append(-lam * y_next)
        err = abs(h0 * sum(dp_e[j] * ks[j] for j in range(7)))
        tol = Fraction(1, 10**10) + Fraction(1, 10**8) * max(abs(y0), abs(y_next))
        ratio = (mp.mpf(err.numerator) / err.denominator) / (mp.mpf(tol.numerator) / tol.denominator)
        factor = mp.mpf("0.9") * mp.power(ratio, -mp.mpf(1) / 5)
        h_retry = mp.mpf("0.05") * factor
        rk_updates[f"h_retry_lam{lam}"] = float(h_retry)
        print(f"  lam={lam}: ratio={fmt(ratio)}, factor={fmt(factor)}, h_retry={fmt(h_retry)}")
    oracle_io.set_expected_many(cf, "rk45_unclamped_retry_steps", rk_updates)

    oracle_io.record_versions(cf, packages=("mpmath",))
    oracle_io.save_case_file(ORACLE_PATH, cf)


if __name__ == "__main__":
    main()
