#!/usr/bin/env python3
# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent high-precision mpmath reference generator for exact cases in
`crates/math/tests/oracles/math_src_oracles.json` (R28.7 Slice 1b).

Usage:
    uv run --script crates/math/tests/reference/math_src_oracles.py [path/to/math_src_oracles.json]
"""

from __future__ import annotations

import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.dont_write_bytecode = True
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

mp.dps = 80


def nct_cdf_exact(t: float, df: float, delta: float) -> float:
    """80-digit Benton & Krishnamoorthy (2003) / Lenth AS 243 Poisson-beta series."""
    t_m = mp.mpf(str(t))
    df_m = mp.mpf(str(df))
    d_m = mp.mpf(str(delta))
    x = (t_m * t_m) / (t_m * t_m + df_m)
    lam_half = d_m * d_m / 2
    k0 = int(mp.floor(lam_half))
    half_df = df_m / 2

    def term_pair(k: int) -> mp.mpf:
        pk = mp.exp(-lam_half + k * mp.log(lam_half) - mp.loggamma(k + 1))
        qk = mp.exp(
            mp.log(d_m)
            - mp.mpf("0.5") * mp.log(2)
            - lam_half
            + k * mp.log(lam_half)
            - mp.loggamma(k + mp.mpf("1.5"))
        )
        ix_e = mp.betainc(k + mp.mpf("0.5"), half_df, 0, x, regularized=True)
        ix_o = mp.betainc(k + 1, half_df, 0, x, regularized=True)
        return mp.mpf("0.5") * (pk * ix_e + qk * ix_o)

    total = mp.erfc(d_m / mp.sqrt(2)) / 2
    # Sum from k = 0 upward past both the Poisson mode k0 and the product peak.
    k = 0
    peak = mp.mpf(0)
    while True:
        term = term_pair(k)
        total += term
        if term > peak:
            peak = term
        if k > k0 and term < total * mp.mpf("1e-65") and term < peak * mp.mpf("1e-65"):
            break
        k += 1
    return float(total)


def main() -> None:
    case_path = (
        pathlib.Path(sys.argv[1])
        if len(sys.argv) >= 2
        else REPO_ROOT / "crates" / "math" / "tests" / "oracles" / "math_src_oracles.json"
    )
    cf = oracle_io.load_case_file(case_path)

    # §dottie: unique real root of cos(x) = x to 80 digits (50+ digits verified)
    dottie = mp.findroot(lambda x: mp.cos(x) - x, mp.mpf("0.7"))
    oracle_io.set_expected(cf, "dottie_number", float(dottie))

    # §nct_cdf_large_delta
    for cid in [
        "nct_cdf_t3_df300_delta25",
        "nct_cdf_t0_197_df1e5_delta14",
        "nct_cdf_t1_df20_delta20",
        "nct_cdf_t5_df50_delta30",
        "nct_cdf_t2_df100_delta35",
        "nct_cdf_t0_5_df1000_delta18",
    ]:
        inp = oracle_io.get_inputs(cf, cid)
        oracle_io.set_expected(cf, cid, nct_cdf_exact(inp["t"], inp["df"], inp["delta"]))

    # §hyp1f1
    for cid in [
        "hyp1f1_neg0_5_1_5_x20",
        "hyp1f1_neg0_5_1_5_x30",
        "hyp1f1_neg0_5_1_5_x40",
    ]:
        inp = oracle_io.get_inputs(cf, cid)
        val = mp.hyp1f1(mp.mpf(str(inp["a"])), mp.mpf(str(inp["b"])), mp.mpf(str(inp["x"])))
        oracle_io.set_expected(cf, cid, float(val))

    # §bessel_i
    inp = oracle_io.get_inputs(cf, "bessel_i_6000_4200")
    oracle_io.set_expected(cf, "bessel_i_6000_4200", float(mp.besseli(inp["n"], mp.mpf(str(inp["x"])))))

    oracle_io.record_versions(cf, packages=("mpmath",))
    oracle_io.save_case_file(case_path, cf)
    print(f"Updated mpmath exact cases in {case_path}")


if __name__ == "__main__":
    main()
