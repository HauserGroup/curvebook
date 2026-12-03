"""Independent 120-dps mpmath reference generator for `crates/math` special-function,
distribution, hypergeometric, and survival-power D1 oracle suites.

Covers:
- `crates/math/tests/math_suite/d1_hypergeom_and_survival_power.rs`
- `crates/math/tests/math_suite/special_functions_and_distributions.rs`
  (`rv_44`, `s4_notes`, `r1_s01_05`, `fa_sec01_03`, `fa_sec01_04`, `fa_sec01_07`,
   `rv_47`, `rv_70`)

Run with:
    uv run --with mpmath --with scipy python3 crates/math/tests/reference/special_and_hypergeom_oracles.py
"""

import sys
from mpmath import mp
from scipy.stats import studentized_range

mp.dps = int(sys.argv[1]) if len(sys.argv) > 1 else 120
if mp.dps < 120:
    raise ValueError("use at least 120 decimal digits")


def fmt(val):
    return format(float(val), ".17g")


def norm_sf(z):
    return mp.erfc(mp.mpf(z) / mp.sqrt(2)) / 2


def norm_ln_sf(z):
    z = mp.mpf(z)
    if z < 0:
        return mp.log1p(-norm_sf(-z))
    return mp.log(norm_sf(z))


def norm_isf(q):
    target = mp.mpf(q)
    # Solve log(norm_sf(z)) = log(q) cleanly in log space for deep tails down to 1e-305.
    log_q = mp.log(target)
    z0 = mp.sqrt(-2 * log_q - mp.log(-4 * mp.pi * log_q))
    return mp.findroot(lambda z: mp.log(norm_sf(z)) - log_q, z0, tol=mp.mpf("1e-80"))


def nct_cdf(t, df, delta):
    t = mp.mpf(t)
    df = mp.mpf(df)
    delta = mp.mpf(delta)
    # Exact conditional-normal integral over chi-square variable V = df * u^2.
    # For large delta and positive t, peak of normal tail occurs near u = delta / t.
    u_peak = delta / t if t > 0 else mp.mpf(1)
    shape = df / 2
    scale = 2 * shape**shape / mp.gamma(shape)

    def integrand(u):
        if u <= 0:
            return mp.mpf(0)
        p = mp.erfc((delta - t * u) / mp.sqrt(2)) / 2
        return p * u ** (df - 1) * mp.exp(-shape * u * u)

    pts = sorted(
        {
            mp.mpf(0),
            max(mp.mpf("1e-12"), u_peak / 4),
            u_peak,
            u_peak * 2,
            mp.mpf(1),
            mp.mpf(5),
            mp.mpf(15),
            mp.mpf(40),
        }
    )
    return scale * mp.quad(integrand, pts)


def ncchi2_tail(x, df, nc, upper=False):
    x = mp.mpf(x)
    df = mp.mpf(df)
    nc = mp.mpf(nc)
    lam = nc / 2
    # Start near Poisson mode and sum both sides until omitted mass < 1e-100 of total.
    k0 = int(lam)
    total = mp.mpf(0)
    for k in range(k0, -1, -1):
        w = mp.exp(-lam + k * mp.log(lam) - mp.loggamma(k + 1))
        if upper:
            t = mp.gammainc(df / 2 + k, x / 2, mp.inf, regularized=True)
        else:
            t = mp.gammainc(df / 2 + k, 0, x / 2, regularized=True)
        term = w * t
        total += term
        if k < k0 - 10 and term < total * mp.mpf("1e-60"):
            break
    k = k0 + 1
    while True:
        w = mp.exp(-lam + k * mp.log(lam) - mp.loggamma(k + 1))
        if upper:
            t = mp.gammainc(df / 2 + k, x / 2, mp.inf, regularized=True)
        else:
            t = mp.gammainc(df / 2 + k, 0, x / 2, regularized=True)
        term = w * t
        total += term
        if k > k0 + 10 and term < total * mp.mpf("1e-60"):
            break
        k += 1
    return total


def ncf_cdf(f, df1, df2, nc):
    f = mp.mpf(f)
    df1 = mp.mpf(df1)
    df2 = mp.mpf(df2)
    nc = mp.mpf(nc)
    x = (df1 * f) / (df1 * f + df2)
    lam = nc / 2
    k0 = int(lam)
    total = mp.mpf(0)
    for k in range(k0, -1, -1):
        w = mp.exp(-lam + k * mp.log(lam) - mp.loggamma(k + 1))
        b = mp.betainc(df1 / 2 + k, df2 / 2, 0, x, regularized=True)
        term = w * b
        total += term
        if k < k0 - 10 and term < total * mp.mpf("1e-60"):
            break
    k = k0 + 1
    while True:
        w = mp.exp(-lam + k * mp.log(lam) - mp.loggamma(k + 1))
        b = mp.betainc(df1 / 2 + k, df2 / 2, 0, x, regularized=True)
        term = w * b
        total += term
        if k > k0 + 10 and term < total * mp.mpf("1e-60"):
            break
        k += 1
    return total


def main():
    print("=== rv_44: norm_ln_sf(z) ===")
    for z in ["-0.5", "-2.0", "-5.0", "-8.5", "-10.0", "-15.0", "-25.0", "-35.0"]:
        print(f"norm_ln_sf({z}) = {fmt(norm_ln_sf(z))}")

    print("\n=== s4_notes: norm_isf(q) ===")
    for q in ["1e-15", "1e-50", "1e-150", "1e-305"]:
        print(f"norm_isf({q}) = {fmt(norm_isf(q))}")

    print("\n=== r1_s01_05: reg_gamma_q_inv(1e8, 1e-12) ===")
    a = mp.mpf("1e8")
    log_q = mp.log(mp.mpf("1e-12"))
    # Initial guess via Wilson-Hilferty / normal approx: a + z * sqrt(a)
    z12 = norm_isf("1e-12")
    x0 = a + z12 * mp.sqrt(a)
    x_inv = mp.findroot(
        lambda x: mp.log(mp.gammainc(a, x, mp.inf, regularized=True)) - log_q,
        x0,
        tol=mp.mpf("1e-40"),
    )
    print(f"reg_gamma_q_inv(1e8, 1e-12) = {fmt(x_inv)}")

    print("\n=== rv_47: chi2(df=1e7, df +/- 7*sqrt(2*df)) ===")
    df = mp.mpf("1e7")
    sd = mp.sqrt(2 * df)
    x_lo = df - 7 * sd
    x_hi = df + 7 * sd
    print(f"chi2_cdf(x_lo, 1e7) = {fmt(mp.gammainc(df / 2, 0, x_lo / 2, regularized=True))}")
    print(f"chi2_sf(x_hi, 1e7)  = {fmt(mp.gammainc(df / 2, x_hi / 2, mp.inf, regularized=True))}")

    print("\n=== fa_sec01_03: nct_cdf large delta ===")
    for t, d, nc in [("1e10", "1", "2e9"), ("1.6e9", "1", "2e9"), ("1e9", "10", "2e9")]:
        print(f"nct_cdf({t}, {d}, {nc}) = {fmt(nct_cdf(t, d, nc))}")

    print("\n=== fa_sec01_04: ncf_cdf / ncchi2 far tails ===")
    print(f"ncf_cdf(1,1,100,500) = {fmt(ncf_cdf(1, 1, 100, 500))}")
    print(f"ncf_cdf(0.05,1,10,400) = {fmt(ncf_cdf('0.05', 1, 10, 400))}")
    print(f"ncchi2_cdf(0.5,1,500) = {fmt(ncchi2_tail('0.5', 1, 500, upper=False))}")
    print(f"ncf_cdf(1/99,0.02,0.02,400) = {fmt(ncf_cdf(mp.mpf(1)/99, '0.02', '0.02', 400))}")
    print(f"ncf_cdf(1/99,0.02,0.02,1200) = {fmt(ncf_cdf(mp.mpf(1)/99, '0.02', '0.02', 1200))}")
    print(f"ncchi2_sf(1500,1,200) = {fmt(ncchi2_tail(1500, 1, 200, upper=True))}")

    print("\n=== d1_hypergeom_and_survival_power: confluent_u ===")
    for a_v, b_v, x_v in [
        ("800", "801", "1.001"),
        ("850", "851", "1.001"),
        ("1000", "1001", "1.001"),
        ("800", "800", "1"),
        ("1", "150", "1"),
        ("-250", "-180", "1"),
        ("-50", "10", "100"),
        ("-50", "-30.5", "1"),
        ("-50", "-30.5", "-1"),
        ("-50", "-60.5", "-1"),
        ("-60.7", "20.5", "0.01"),
        ("-60.7", "20.5", "1"),
        ("-60.7", "20.5", "200"),
        ("-60.7", "20.5", "500"),
        ("-60.5", "20.5", "1"),
        ("-60.7", "20", "1"),
        ("-60.7", "1", "1"),
        ("-30.3", "15.5", "0.5"),
        ("-30.3", "-15.5", "0.5"),
        ("-80.3", "0.5", "100"),
        ("-10.3", "50.5", "500"),
        ("-60.7", "100.5", "500"),
    ]:
        val = mp.hyperu(mp.mpf(a_v), mp.mpf(b_v), mp.mpf(x_v))
        print(f"U({a_v}, {b_v}, {x_v}) = {fmt(val)}")

    print("\n=== d1_hypergeom_and_survival_power: hyp1f1 ===")
    for a_v, b_v, x_v in [
        ("1", "-0.5", "-40"),
        ("1", "-0.5", "-60"),
        ("10", "-0.5", "-50"),
        ("-5.5", "-2.5", "-40"),
        ("1", "2", "-701"),
        ("1", "2", "-800"),
        ("0.5", "1.5", "-800"),
        ("1", "-0.5", "-800"),
        ("-50.5", "0.5", "-650"),
        ("1", "2", "-1e6"),
        ("0.5", "1.5", "-1e6"),
        ("1", "-0.5", "-1e6"),
        ("1e-16", "600", "1000"),
    ]:
        val = mp.hyp1f1(mp.mpf(a_v), mp.mpf(b_v), mp.mpf(x_v))
        print(f"1F1({a_v}; {b_v}; {x_v}) = {fmt(val)}")

    print("\n=== d1_hypergeom_and_survival_power: hyp2f1 ===")
    for a_v, b_v, c_v, x_v in [
        ("1", "1", "101.5", "0.75"),
        ("1", "1", "101", "0.75"),
        ("1.5", "1", "2", "-1e17"),
        ("1", "1", "2", "-1e17"),
        ("1", "0.001", "1.001", "0.75"),
        ("1", "0.001", "1.00101", "0.75"),
        ("0.5", "0.01", "1.51", "0.9"),
        ("0.5", "0.01", "1.51001", "0.9"),
        ("1", "0.999", "1.001", "0.75"),
        ("1", "0.999", "1.00101", "0.75"),
        ("1", "1e-8", "1.00000001", "0.99"),
        ("1", "1e-8", "1.00001001", "0.99"),
        ("1", "0.99999999", "1", "0.95"),
        ("1", "1", "2", "0.9999"),
        ("0.5", "0.5", "1", "0.999"),
        ("-0.5", "-0.5", "1", "0.995"),
        ("-0.5", "-0.5", "1.00001", "0.995"),
        ("-0.5", "-0.5", "1e-5", "0.995"),
        ("-1.5", "-1.5", "-1.99999", "0.995"),
        ("-1.25", "-1.25", "-1.5", "0.995"),
        ("-1.25", "-1.25", "-3.5", "0.995"),
    ]:
        val = mp.hyp2f1(mp.mpf(a_v), mp.mpf(b_v), mp.mpf(c_v), mp.mpf(x_v))
        print(f"2F1({a_v}, {b_v}; {c_v}; {x_v}) = {fmt(val)}")

    print("\n=== d1_hypergeom_and_survival_power: survival_power ===")
    z_a = norm_isf("0.025")
    z_b = norm_isf("0.20")
    s_z = z_a + z_b
    k200 = mp.mpf("1e200")
    k307 = mp.mpf("1e307")
    # Schoenfeld (1983): D = (z_a + z_b)^2 * (1 + k)^2 / (k * ln(HR)^2)
    d_sch = (s_z**2) * (1 + k200) ** 2 / (k200 * mp.log(mp.mpf("0.5")) ** 2)
    # Freedman (1982): D = (z_a + z_b)^2 * (1 + k * HR)^2 / (k * (HR - 1)^2)
    d_fr2 = (s_z**2) * (1 + k200 * 2) ** 2 / (k200 * (2 - 1) ** 2)
    d_fr05 = (s_z**2) * (1 + k200 * mp.mpf("0.5")) ** 2 / (k200 * (mp.mpf("0.5") - 1) ** 2)
    # Freedman detectable HR < 1 for D = 100, k = 1e307:
    # sqrt(D * k) * (1 - HR) / (1 + k * HR) = s_z => HR = (sqrt(D*k) - s_z) / (sqrt(D*k) + s_z * k)
    r_dk = mp.sqrt(100 * k307)
    hr_fr = (r_dk - s_z) / (r_dk + s_z * k307)
    print(f"schoenfeld_events(0.5, 0.05, 0.8, 1e200) = {fmt(d_sch)}")
    print(f"freedman_events(2.0, 0.05, 0.8, 1e200)   = {fmt(d_fr2)}")
    print(f"freedman_events(0.5, 0.05, 0.8, 1e200)   = {fmt(d_fr05)}")
    print(f"freedman_detectable_hr(100, 0.05, 0.8, 1e307, <1) = {fmt(hr_fr)}")

    print("\n=== fa_sec01_07 & rv_70: scipy.stats.studentized_range ===")
    print(f"studentized_range.sf(5000, 3, 1.99)   = {fmt(studentized_range.sf(5000, 3, 1.99))}")
    print(f"studentized_range.logsf(60, 50, 5)    = {fmt(studentized_range.logsf(60, 50, 5))}")


if __name__ == "__main__":
    main()
