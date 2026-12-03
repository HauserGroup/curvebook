"""Independent 120-dps mpmath reference generator for DSL special-function oracles in `crates/fit`.

Covers:
- `crates/fit/tests/core_suite/d1_r18_4_dsl_builtins_and_init_rules.rs`
- `crates/fit/tests/core_suite/d1_r23_6_fit_oracles.rs` (§7D special-function aliases)

Run with:
    uv run --with mpmath python3 crates/fit/tests/reference/dsl_special_oracles.py
"""

from mpmath import mp

mp.dps = 120


def fmt(v):
    return format(float(v), ".17g")


def main():
    print("=== d1_r18_4_dsl_builtins_and_init_rules.rs ===")
    cases_18_4 = [
        ("hyp1f1(1e-16, 600, 1000)", mp.hyp1f1(mp.mpf("1e-16"), 600, 1000)),
        ("hyp1f1(1e-15, 200, 350)", mp.hyp1f1(mp.mpf("1e-15"), 200, 350)),
        ("hyp2f1(1e-16, 500, 180, 0.6)", mp.hyp2f1(mp.mpf("1e-16"), 500, 180, mp.mpf("0.6"))),
        ("hyp2f1(1e-15, 300, 120, 0.7)", mp.hyp2f1(mp.mpf("1e-15"), 300, 120, mp.mpf("0.7"))),
        ("hyp1f1(0.5, 1e8, 8.5e7)", mp.hyp1f1(mp.mpf("0.5"), mp.mpf("1e8"), mp.mpf("8.5e7"))),
        ("hyp2f1(1, 1, 10, 0.5)", mp.hyp2f1(1, 1, 10, mp.mpf("0.5"))),
        ("besselk(1000, 750)", mp.besselk(1000, 750)),
        ("besselk(1150, 750)", mp.besselk(1150, 750)),
        ("besselk(1500, 800)", mp.besselk(1500, 800)),
        ("besselk(100, 730)", mp.besselk(100, 730)),
        ("confluent_u(50, 1.02, 0.01)", mp.hyperu(50, mp.mpf("1.02"), mp.mpf("0.01"))),
        ("confluent_u(50, 1.02, 0.001)", mp.hyperu(50, mp.mpf("1.02"), mp.mpf("0.001"))),
        ("confluent_u(50, 1.02, 0.0001)", mp.hyperu(50, mp.mpf("1.02"), mp.mpf("0.0001"))),
        ("confluent_u(100, 1.02, 0.0001)", mp.hyperu(100, mp.mpf("1.02"), mp.mpf("0.0001"))),
        ("confluent_u(50, 0.98, 0.0001)", mp.hyperu(50, mp.mpf("0.98"), mp.mpf("0.0001"))),
        ("confluent_u(0.5, 0.99, 1e-30)", mp.hyperu(mp.mpf("0.5"), mp.mpf("0.99"), mp.mpf("1e-30"))),
        ("confluent_u(2.0, 0.99, 1e-40)", mp.hyperu(2, mp.mpf("0.99"), mp.mpf("1e-40"))),
        ("confluent_u(1.0, 0.99, 1e-60)", mp.hyperu(1, mp.mpf("0.99"), mp.mpf("1e-60"))),
        ("besseli0(705)", mp.besseli(0, 705)),
        ("besseli1(705)", mp.besseli(1, 705)),
        ("lngamma(-0.5)", mp.log(abs(mp.gamma(mp.mpf("-0.5"))))),
        ("lngamma(-3.5)", mp.log(abs(mp.gamma(mp.mpf("-3.5"))))),
        ("lngamma(-100.25)", mp.log(abs(mp.gamma(mp.mpf("-100.25"))))),
        ("hyp1f1(-3.5, 3, 5)", mp.hyp1f1(mp.mpf("-3.5"), 3, 5)),
        ("hyp1f1(-8.5, 3, 25)", mp.hyp1f1(mp.mpf("-8.5"), 3, 25)),
        ("hyp2f1(-3.5, 4, 3, 0.5)", mp.hyp2f1(mp.mpf("-3.5"), 4, 3, mp.mpf("0.5"))),
        ("hyp2f1(-5.5, 4, 3, 0.5)", mp.hyp2f1(mp.mpf("-5.5"), 4, 3, mp.mpf("0.5"))),
    ]
    for name, val in cases_18_4:
        print(f"  {name:35s} = {fmt(val)}")

    print("\n=== d1_r23_6_fit_oracles.rs (§7D aliases) ===")
    cases_23_6 = [
        ("besselj(2, 3.0)", mp.besselj(2, 3)),
        ("bessely(2, 3.0)", mp.bessely(2, 3)),
        ("besseli(2, 3.0)", mp.besseli(2, 3)),
        ("besselk(2, 1.5)", mp.besselk(2, mp.mpf("1.5"))),
        ("hyp1f1(1.5, 2.5, 1.2)", mp.hyp1f1(mp.mpf("1.5"), mp.mpf("2.5"), mp.mpf("1.2"))),
        ("hyp1f1(0.5, 1.5, -2.0)", mp.hyp1f1(mp.mpf("0.5"), mp.mpf("1.5"), -2)),
        ("hyp1f1(-2.0, 3.0, 1.5)", mp.hyp1f1(-2, 3, mp.mpf("1.5"))),
        ("hyp1f1(3.0, 2.0, 4.0)", mp.hyp1f1(3, 2, 4)),
        ("hyp2f1(0.5, 1.5, 2.5, 0.3)", mp.hyp2f1(mp.mpf("0.5"), mp.mpf("1.5"), mp.mpf("2.5"), mp.mpf("0.3"))),
        ("hyp2f1(0.75, 1.25, 2.5, -0.6)", mp.hyp2f1(mp.mpf("0.75"), mp.mpf("1.25"), mp.mpf("2.5"), mp.mpf("-0.6"))),
        ("hyp2f1(2.0, 1.5, 4.0, -2.0)", mp.hyp2f1(2, mp.mpf("1.5"), 4, -2)),
        ("hyp2f1(-3.0, 2.0, 1.5, 0.4)", mp.hyp2f1(-3, 2, mp.mpf("1.5"), mp.mpf("0.4"))),
        ("confluent_u(1.5, 2.5, 1.2)", mp.hyperu(mp.mpf("1.5"), mp.mpf("2.5"), mp.mpf("1.2"))),
        ("confluent_u(2.0, 1.25, 3.0)", mp.hyperu(2, mp.mpf("1.25"), 3)),
        ("confluent_u(1.5, 2.0, 8.0)", mp.hyperu(mp.mpf("1.5"), 2, 8)),
        ("igamma(2.5, 1.5)", mp.gammainc(mp.mpf("2.5"), 0, mp.mpf("1.5"), regularized=True)),
        ("igammac(2.5, 1.5)", mp.gammainc(mp.mpf("2.5"), mp.mpf("1.5"), mp.inf, regularized=True)),
        ("ibeta(2.0, 3.0, 0.4)", mp.betainc(2, 3, 0, mp.mpf("0.4"), regularized=True)),
        ("digamma(3.5)", mp.digamma(mp.mpf("3.5"))),
    ]
    for name, val in cases_23_6:
        print(f"  {name:35s} = {fmt(val)}")


if __name__ == "__main__":
    main()
