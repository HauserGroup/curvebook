#!/usr/bin/env python3
# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent 80-dps mpmath reference generator for
`crates/math/tests/oracles/special_asymptotics.json` covering:
- Regularized incomplete gamma `P(a, x)`, `Q(a, x)`, logs, and quantiles (GST §8.3.3, §10.3)
- Regularized incomplete beta `I_x(a, b)`, logs, and quantiles (GST §10.5)
- Gauss hypergeometric `2F1(1, b; c; x)` via `mpmath.hyp2f1` (GST §6.7.2)
- Chebyshev series `sum c_k T_k(x)` via `mpmath.chebyt` (GST §3.7.1 Alg. 3.2)

Usage:
    uv run --script crates/math/tests/reference/special_asymptotics_oracles.py [case_file.json]
"""

from __future__ import annotations

import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.dont_write_bytecode = True
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

DEFAULT_CASE_FILE = REPO_ROOT / "crates" / "math" / "tests" / "oracles" / "special_asymptotics.json"
mp.dps = 80


def exact_f64(val: float | int) -> mp.mpf:
    """Convert a JSON/Python binary64 number without decimal rounding drift."""
    return mp.mpf(float(val))


def gammainc_mp(a: mp.mpf, x: mp.mpf, upper: bool) -> mp.mpf:
    """80-dps DLMF §8.2.4 regularized incomplete gamma via `mp.gammainc` for `a < 1e5`
    and `mp.quad` on the exact standardized Gamma PDF integral for huge `a >= 1e5`."""
    if a < 100000:
        return mp.gammainc(a, x, mp.inf, regularized=True) if upper else mp.gammainc(a, 0, x, regularized=True)
    # Integrate whichever tail does not cross the mode at t = a (so the integrand is unimodal/monotone)
    if (x < a and upper) or (x >= a and not upper):
        return mp.mpf(1) - gammainc_mp(a, x, not upper)
    ln_ga = mp.loggamma(a)
    sigma = mp.sqrt(a)
    if not upper:
        u_min = -x / sigma

        def integrand(u: mp.mpf) -> mp.mpf:
            t = x + u * sigma
            if t <= 0:
                return mp.mpf(0)
            return sigma * mp.exp((a - 1) * mp.log(t) - t - ln_ga)

        pts = [u_min, mp.mpf(-25), mp.mpf(-8), mp.mpf(-2), mp.mpf(0)] if u_min < -25 else [u_min, mp.mpf(0)]
        pts = sorted(set(p for p in pts if u_min <= p <= 0))
        return mp.quad(integrand, pts)

    def integrand_hi(u: mp.mpf) -> mp.mpf:
        t = x + u * sigma
        return sigma * mp.exp((a - 1) * mp.log(t) - t - ln_ga)

    return mp.quad(integrand_hi, [mp.mpf(0), mp.mpf(2), mp.mpf(8), mp.mpf(25), mp.inf])


def gamma_pq_and_logs(a: float, x: float) -> dict[str, float]:
    am = exact_f64(a)
    xm = exact_f64(x)
    p = gammainc_mp(am, xm, upper=False)
    q = gammainc_mp(am, xm, upper=True)
    return {
        "p": float(p),
        "q": float(q),
        "ln_p": float(mp.log(p)),
        "ln_q": float(mp.log(q)),
    }


def gamma_quantile(a: float, prob: float, upper: bool) -> dict[str, float]:
    am = exact_f64(a)
    pm = exact_f64(prob)
    target_ln = mp.log(pm)

    def log_tail(ln_x: mp.mpf) -> mp.mpf:
        xm = mp.exp(ln_x)
        val = gammainc_mp(am, xm, upper=upper)
        return mp.log(val) - target_ln

    # Monotone bisection in ln(x) followed by high-precision secant polish.
    lo = mp.log(am) - mp.mpf(1)
    hi = mp.log(am) + mp.mpf(1)
    if upper:
        while log_tail(lo) < 0:
            hi = lo
            lo -= mp.mpf(2)
        while log_tail(hi) > 0:
            lo = hi
            hi += mp.mpf(2)
        for _ in range(280):
            mid = (lo + hi) / 2
            if log_tail(mid) > 0:
                lo = mid
            else:
                hi = mid
            if hi - lo < mp.mpf("1e-70"):
                break
    else:
        while log_tail(lo) > 0:
            hi = lo
            lo -= mp.mpf(2)
        while log_tail(hi) < 0:
            lo = hi
            hi += mp.mpf(2)
        for _ in range(280):
            mid = (lo + hi) / 2
            if log_tail(mid) < 0:
                lo = mid
            else:
                hi = mid
            if hi - lo < mp.mpf("1e-70"):
                break
    ln_x = (lo + hi) / 2
    return {"x": float(mp.exp(ln_x)), "ln_x": float(ln_x)}


def betainc_mp(a: mp.mpf, b: mp.mpf, x: mp.mpf, y: mp.mpf) -> mp.mpf:
    """80-dps DLMF §8.17.2 incomplete beta via `mp.betainc` for small/moderate parameters
    and `mp.quad` on the exact standardized Beta PDF integral for huge `(a, b) >= 1e3`."""
    s = x + y
    x = x / s
    y = y / s
    if max(a, b) < 2000:
        return mp.betainc(a, b, 0, x, regularized=True)
    if x * (a + b) > a:
        return mp.mpf(1) - betainc_mp(b, a, y, x)
    ln_b = mp.loggamma(a) + mp.loggamma(b) - mp.loggamma(a + b)
    sigma = mp.sqrt(a * b / ((a + b) ** 3))
    u_min = -x / sigma

    def integrand(u: mp.mpf) -> mp.mpf:
        t = x + u * sigma
        if t <= 0:
            return mp.mpf(0)
        return sigma * mp.exp((a - 1) * mp.log(t) + (b - 1) * mp.log(mp.mpf(1) - t) - ln_b)

    pts = [u_min, mp.mpf(-25), mp.mpf(-8), mp.mpf(-2), mp.mpf(0)] if u_min < -25 else [u_min, mp.mpf(0)]
    pts = sorted(set(p for p in pts if u_min <= p <= 0))
    return mp.quad(integrand, pts)


def beta_lower_and_ln(x: float, y: float, a: float, b: float) -> dict[str, float]:
    val = betainc_mp(exact_f64(a), exact_f64(b), exact_f64(x), exact_f64(y))
    return {"p": float(val), "ln_p": float(mp.log(val))}


def beta_quantile(a: float, b: float, p: float) -> dict[str, float]:
    am = exact_f64(a)
    bm = exact_f64(b)
    pm = exact_f64(p)
    target_ln = mp.log(pm)

    # Parameterize in log-odds u = ln(x / (1 - x)) so x and 1 - x never cancel.
    def log_cdf(u: mp.mpf) -> mp.mpf:
        if u <= 0:
            eu = mp.exp(u)
            x = eu / (1 + eu)
            y = mp.mpf(1) / (1 + eu)
        else:
            emu = mp.exp(-u)
            x = mp.mpf(1) / (1 + emu)
            y = emu / (1 + emu)
        return mp.log(betainc_mp(am, bm, x, y)) - target_ln

    u0 = mp.log(am / bm)
    lo = u0 - mp.mpf(1)
    hi = u0 + mp.mpf(1)
    while log_cdf(lo) > 0:
        hi = lo
        lo -= mp.mpf(4)
    while log_cdf(hi) < 0:
        lo = hi
        hi += mp.mpf(4)
    for _ in range(280):
        mid = (lo + hi) / 2
        if log_cdf(mid) < 0:
            lo = mid
        else:
            hi = mid
        if hi - lo < mp.mpf("1e-70"):
            break
    u = (lo + hi) / 2
    if u <= 0:
        eu = mp.exp(u)
        ln_y = -mp.log1p(eu)
        ln_x = u + ln_y
    else:
        emu = mp.exp(-u)
        ln_x = -mp.log1p(emu)
        ln_y = -u + ln_x
    return {
        "x": float(mp.exp(ln_x)),
        "y": float(mp.exp(ln_y)),
        "ln_x": float(ln_x),
        "ln_y": float(ln_y),
    }


def chebyshev_series_exact(x: float, coeffs: list[float]) -> float:
    xm = exact_f64(x)
    total = mp.mpf(0)
    for k, ck in enumerate(coeffs):
        total += exact_f64(ck) * mp.chebyt(k, xm)
    return float(total)


def main() -> None:
    case_path = pathlib.Path(sys.argv[1]) if len(sys.argv) >= 2 else DEFAULT_CASE_FILE
    cf = oracle_io.load_case_file(case_path)

    for case in cf["cases"]:
        cid = case["id"]
        inp = case["inputs"]
        if cid.startswith("inc_gamma_inv_"):
            res = gamma_quantile(inp["a"], inp["prob"], bool(inp["upper"]))
            oracle_io.set_expected_many(cf, cid, res)
        elif cid.startswith("inc_gamma_"):
            res = gamma_pq_and_logs(inp["a"], inp["x"])
            oracle_io.set_expected_many(cf, cid, res)
        elif cid.startswith("inc_beta_inv_"):
            res = beta_quantile(inp["a"], inp["b"], inp["p"])
            oracle_io.set_expected_many(cf, cid, res)
        elif cid.startswith("inc_beta_temme_"):
            res = beta_lower_and_ln(inp["x"], inp["y"], inp["a"], inp["b"])
            oracle_io.set_expected_many(cf, cid, res)
        elif cid.startswith("hyp2f1_cf_"):
            val = mp.hyp2f1(
                exact_f64(inp["a"]),
                exact_f64(inp["b"]),
                exact_f64(inp["c"]),
                exact_f64(inp["x"]),
            )
            oracle_io.set_expected(cf, cid, float(val))
        elif cid.startswith("clenshaw_"):
            val = chebyshev_series_exact(inp["x"], inp["coeffs"])
            oracle_io.set_expected(cf, cid, val)
        else:
            raise ValueError(f"Unhandled case id prefix: {cid!r}")

    oracle_io.record_versions(cf, packages=("mpmath",))
    oracle_io.save_case_file(case_path, cf)
    print(f"Updated {len(cf['cases'])} mpmath exact cases in {case_path}")


if __name__ == "__main__":
    main()
