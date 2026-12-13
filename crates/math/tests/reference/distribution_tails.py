# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
# ]
#
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Regenerate `crates/math/tests/oracles/distribution_tails.json` with 120-dps mpmath.

Run with:
    uv run --script crates/math/tests/reference/distribution_tails.py [case_file.json] [dps]
"""

from __future__ import annotations

import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.dont_write_bytecode = True
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

DEFAULT_CASE_FILE = REPO_ROOT / "crates" / "math" / "tests" / "oracles" / "distribution_tails.json"


def beta(a, b, x):
    # DLMF 8.17.1-2. Swap shapes and endpoints to integrate the upper tail.
    return mp.betainc(a, b, 0, x, regularized=True), mp.betainc(b, a, 0, 1 - x, regularized=True)


def gamma(a, x):
    # DLMF 8.2.1-4. Evaluate both integrals directly.
    return mp.gammainc(a, 0, x, regularized=True), mp.gammainc(a, x, regularized=True)


def t_tail(t, df, delta, upper):
    # Condition (Z + delta) / sqrt(V / df) on V, with V distributed as chi-square.
    # Integrate over u = sqrt(V / df) and use erfc for the requested Gaussian tail.
    shape = df / 2
    scale = 2 * shape**shape / mp.gamma(shape)
    sign = 1 if upper else -1

    def integrand(u):
        if u == 0:
            return mp.mpf(0)
        tail = mp.erfc(sign * (t * u - delta) / mp.sqrt(2)) / 2
        return tail * u ** (df - 1) * mp.exp(-shape * u * u)

    # With df >= 1.5 the omitted chi-square mass past u=32 is < 1e-330.
    return scale * mp.quad(integrand, [0, mp.mpf("0.25"), 1, 3, 6, 10, 16, 32])


def poisson_mixture(noncentrality, term):
    # Sum fresh central probabilities from k=0. Once past the mode, bound the
    # omitted mass by the geometric series of successive weight ratios.
    mean = noncentrality / 2
    weight = mp.exp(-mean)
    k = 0
    terms = [[], []]
    while True:
        lower, upper = term(k)
        terms[0].append(weight * lower)
        terms[1].append(weight * upper)
        k += 1
        weight *= mean / k
        ratio = mean / (k + 1)
        if ratio < 1 and weight / (1 - ratio) < mp.mpf("1e-100"):
            return tuple(mp.fsum(tail) for tail in terms)


def f_tails(f, df1, df2, noncentrality):
    x = (df1 * f) / (df1 * f + df2)
    return poisson_mixture(noncentrality, lambda k: beta(df1 / 2 + k, df2 / 2, x))


def chi2_tails(x, df, noncentrality):
    return poisson_mixture(noncentrality, lambda k: gamma(df / 2 + k, x / 2))


def invert(probability, forward, guesses):
    target = mp.mpf(probability)
    return mp.findroot(lambda x: forward(x) / target - 1, tuple(map(mp.mpf, guesses)), tol=mp.mpf("1e-90"))


def exact_mpf(val: float) -> mp.mpf:
    # Convert binary64 float to exact mpmath value without decimal rounding drift.
    return mp.mpf(val)


def update_case_file(path: pathlib.Path) -> None:
    cf = oracle_io.load_case_file(path)

    # beta_tails
    for cid in ["beta_small_shape", "beta_underflow", "beta_before_fraction_switch", "beta_after_fraction_switch"]:
        inp = oracle_io.get_inputs(cf, cid)
        lo, hi = beta(exact_mpf(inp["a"]), exact_mpf(inp["b"]), exact_mpf(inp["x"]))
        oracle_io.set_expected_many(
            cf,
            cid,
            {
                "lower": float(lo),
                "upper": float(hi),
                "ln_lower": float(mp.log(lo)),
                "ln_upper": float(mp.log(hi)),
            },
        )

    # beta_quantiles
    inp = oracle_io.get_inputs(cf, "beta_tiny_quantile_complement")
    a_v, b_v, q_v = exact_mpf(inp["a"]), exact_mpf(inp["b"]), mp.mpf(str(inp["q"]))
    y_comp = mp.exp(invert(q_v, lambda log_y: beta(b_v, a_v, mp.exp(log_y))[0], ("-190", "-188")))
    oracle_io.set_expected_many(cf, "beta_tiny_quantile_complement", {"x": float(1 - y_comp), "y": float(y_comp)})

    # gamma_tails
    for cid in ["gamma_small_shape", "gamma_underflow", "gamma_before_temme", "gamma_at_temme"]:
        inp = oracle_io.get_inputs(cf, cid)
        lo, hi = gamma(exact_mpf(inp["a"]), exact_mpf(inp["x"]))
        oracle_io.set_expected_many(
            cf,
            cid,
            {
                "lower": float(lo),
                "upper": float(hi),
                "ln_lower": float(mp.log(lo)),
                "ln_upper": float(mp.log(hi)),
            },
        )

    # gamma_quantiles
    inp = oracle_io.get_inputs(cf, "gamma_lower_quantile")
    a_v, p_v = exact_mpf(inp["a"]), mp.mpf(str(inp["p"]))
    x_q = mp.exp(invert(p_v, lambda log_x: gamma(a_v, mp.exp(log_x))[0], ("-186", "-184")))
    oracle_io.set_expected(cf, "gamma_lower_quantile", float(x_q))

    # nct_tails
    for cid in ["nct_small_lower_tail", "nct_small_upper_tail", "nct_ordinary"]:
        inp = oracle_io.get_inputs(cf, cid)
        t_v, df_v, delta_v = exact_mpf(inp["t"]), exact_mpf(inp["df"]), exact_mpf(inp["delta"])
        lo = t_tail(t_v, df_v, delta_v, False)
        hi = t_tail(t_v, df_v, delta_v, True)
        oracle_io.set_expected_many(cf, cid, {"lower": float(lo), "upper": float(hi)})

    # ncf_tails
    for cid in ["ncf_tiny_lower_tail", "ncf_large_noncentrality"]:
        inp = oracle_io.get_inputs(cf, cid)
        lo, hi = f_tails(exact_mpf(inp["f"]), exact_mpf(inp["df1"]), exact_mpf(inp["df2"]), exact_mpf(inp["lambda"]))
        oracle_io.set_expected_many(cf, cid, {"lower": float(lo), "upper": float(hi)})

    # ncchi2_tails
    for cid in ["ncchi2_small_df", "ncchi2_tiny_upper_tail", "ncchi2_ordinary"]:
        inp = oracle_io.get_inputs(cf, cid)
        lo, hi = chi2_tails(exact_mpf(inp["x"]), exact_mpf(inp["df"]), exact_mpf(inp["lambda"]))
        oracle_io.set_expected_many(cf, cid, {"lower": float(lo), "upper": float(hi)})

    # chi2_log_density: form the gamma density directly with arbitrary exponent range.
    for cid in ["chi2_log_density_subnormal", "chi2_log_density_min_subnormal", "chi2_log_density_rounded_half"]:
        inp = oracle_io.get_inputs(cf, cid)
        x, shape = exact_mpf(inp["x"]), exact_mpf(inp["df"]) / 2
        density = x ** (shape - 1) * mp.exp(-x / 2) / (2**shape * mp.gamma(shape))
        oracle_io.set_expected(cf, cid, float(mp.log(density)))

    # noncentral_intervals (95% => alpha/2 = 0.025)
    inp = oracle_io.get_inputs(cf, "noncentral_t_ci_95")
    t_v, df_v = exact_mpf(inp["t"]), exact_mpf(inp["df"])
    alpha2 = (1 - mp.mpf(str(inp["confidence_pct"])) / 100) / 2
    lo = invert(alpha2, lambda ncp: t_tail(t_v, df_v, ncp, True), ("0.1", "0.5"))
    hi = invert(alpha2, lambda ncp: t_tail(t_v, df_v, ncp, False), ("5", "6"))
    oracle_io.set_expected_many(cf, "noncentral_t_ci_95", {"lower": float(lo), "upper": float(hi)})

    inp = oracle_io.get_inputs(cf, "noncentral_f_ci_95")
    f_v, df1_v, df2_v = exact_mpf(inp["f"]), exact_mpf(inp["df1"]), exact_mpf(inp["df2"])
    alpha2 = (1 - mp.mpf(str(inp["confidence_pct"])) / 100) / 2
    lo = invert(alpha2, lambda ncp: f_tails(f_v, df1_v, df2_v, ncp)[1], ("285", "300"))
    hi = invert(alpha2, lambda ncp: f_tails(f_v, df1_v, df2_v, ncp)[0], ("510", "525"))
    oracle_io.set_expected_many(cf, "noncentral_f_ci_95", {"lower": float(lo), "upper": float(hi)})

    inp = oracle_io.get_inputs(cf, "noncentral_chi2_ci_95")
    x_v, df_v = exact_mpf(inp["x"]), exact_mpf(inp["df"])
    alpha2 = (1 - mp.mpf(str(inp["confidence_pct"])) / 100) / 2
    lo = invert(alpha2, lambda ncp: chi2_tails(x_v, df_v, ncp)[1], ("17", "23"))
    hi = invert(alpha2, lambda ncp: chi2_tails(x_v, df_v, ncp)[0], ("67", "75"))
    oracle_io.set_expected_many(cf, "noncentral_chi2_ci_95", {"lower": float(lo), "upper": float(hi)})

    oracle_io.record_versions(cf, packages=("mpmath",))
    oracle_io.save_case_file(path, cf)


def main() -> None:
    case_path = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_CASE_FILE
    dps = int(sys.argv[2]) if len(sys.argv) > 2 else 120
    if dps < 120:
        raise ValueError("use at least 120 decimal digits to compute the beta complements")
    mp.dps = dps
    update_case_file(case_path)


if __name__ == "__main__":
    main()
