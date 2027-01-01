# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
# ]
#
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent 120-dps mpmath reference generator for DLMF Ch. 7 Faddeeva `w(z)`,
normalized Voigt profile, Dawson's integral `F(x)`, `erfi(x)`, and `erf_inv(x)`
(`crates/math/tests/oracles/dlmf_faddeeva.json`).

Run with:
    uv run --script crates/math/tests/reference/dlmf_faddeeva_oracles.py [case_file.json] [dps]
"""

from __future__ import annotations

import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.dont_write_bytecode = True
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

DEFAULT_CASE_FILE = REPO_ROOT / "crates" / "math" / "tests" / "oracles" / "dlmf_faddeeva.json"


def mp_dawson(x):
    xm = mp.mpf(x)
    # Use extra working digits when x^2 is large so exp(-x^2) * erfi(x) has >120 accurate digits.
    extra = int(float(xm * xm) / 2.0) + 40 if abs(xm) < 100 else 0
    if abs(xm) >= 100:
        inv2x2 = mp.mpf(1) / (2 * xm * xm)
        s = mp.mpf(1)
        term = mp.mpf(1)
        for k in range(1, 50):
            term *= (2 * k - 1) * inv2x2
            s += term
            if abs(term) < mp.mpf("1e-80"):
                break
        return s / (2 * xm)
    with mp.workdps(max(mp.dps, 120 + extra)):
        xm = mp.mpf(x)
        return (mp.sqrt(mp.pi) / 2) * mp.exp(-xm * xm) * mp.erfi(xm)


def mp_erfi(x):
    xm = mp.mpf(x)
    return mp.erfi(xm)


def mp_erf_inv(x):
    xm = mp.mpf(x)
    if xm == 0:
        return mp.mpf(0)
    sign = 1 if xm > 0 else -1
    ax = abs(xm)
    if ax > mp.mpf("0.75"):
        tail = 1 - ax
        log_t = mp.log(tail)
        w0 = mp.sqrt(-log_t - mp.log(mp.pi * (-log_t)) / 2)
        w = mp.findroot(lambda t: mp.log(mp.erfc(t)) - log_t, w0, tol=mp.mpf("1e-80"))
    else:
        w0 = (mp.sqrt(mp.pi) / 2) * ax
        w = mp.findroot(lambda t: mp.erf(t) - ax, w0, tol=mp.mpf("1e-80"))
    return sign * w


def mp_faddeeva_w(x, y):
    xm = mp.mpf(x)
    ym = mp.mpf(y)
    # For |z| >= 25 (r2 >= 625), use mpmath's complex Laplace continued fraction / asymptotic
    # series when y is non-tiny or x^2 - y^2 > 400; for moderate r2 < 1200, workdps(120 + r2/2)
    # computes exp(-z^2) * erfc(-i*z) directly to >120 accurate digits in milliseconds.
    r2 = float(xm * xm + ym * ym)
    if r2 >= 1200.0:
        z = mp.mpc(xm, ym)
        inv_z2 = 1 / (z * z)
        s = mp.mpf(1)
        term = mp.mpf(1)
        for k in range(1, 80):
            term *= (k - mp.mpf("0.5")) * inv_z2
            s += term
            if abs(term) < mp.mpf("1e-130"):
                break
        return (1j / (mp.sqrt(mp.pi) * z)) * s
    extra = int(r2 / 2.0) + 60
    with mp.workdps(max(mp.dps, 120 + extra)):
        z = mp.mpc(mp.mpf(x), mp.mpf(y))
        return mp.exp(-z * z) * mp.erfc(-1j * z)


def mp_voigt_profile(x, sigma, gamma):
    xm = mp.mpf(x)
    sm = mp.mpf(sigma)
    gm = mp.mpf(gamma)
    if sm == 0:
        return gm / (mp.pi * (xm * xm + gm * gm))
    if gm == 0:
        return mp.exp(-(xm * xm) / (2 * sm * sm)) / (sm * mp.sqrt(2 * mp.pi))
    u = xm / (sm * mp.sqrt(2))
    v = gm / (sm * mp.sqrt(2))
    w = mp_faddeeva_w(u, v)
    return w.real / (sm * mp.sqrt(2 * mp.pi))


def update_case_file(path: pathlib.Path) -> None:
    cf = oracle_io.load_case_file(path)

    for case in cf["cases"]:
        cid = case["id"]
        inp = case.get("inputs", {})

        if cid.startswith("dawson_"):
            val = mp_dawson(str(inp["x"]))
            oracle_io.set_expected(cf, cid, float(val))
        elif cid.startswith("erfi_"):
            val = mp_erfi(str(inp["x"]))
            oracle_io.set_expected(cf, cid, float(val))
        elif cid.startswith("erf_inv_"):
            # Pass the exact IEEE-754 binary64 float (not decimal string) because near |x| = 1
            # the condition number of erf_inv(x) amplifies 0.5-ULP decimal-to-binary64 rounding.
            val = mp_erf_inv(inp["x"])
            oracle_io.set_expected(cf, cid, float(val))
        elif cid.startswith("faddeeva_w_"):
            val = mp_faddeeva_w(str(inp["x"]), str(inp["y"]))
            oracle_io.set_expected_many(cf, cid, {"re": float(val.real), "im": float(val.imag)})
        elif cid.startswith("voigt_"):
            val = mp_voigt_profile(str(inp["x"]), str(inp["sigma"]), str(inp["gamma"]))
            oracle_io.set_expected(cf, cid, float(val))
        else:
            raise ValueError(f"Unhandled case id {cid!r}")

    oracle_io.record_versions(cf, packages=("mpmath",))
    oracle_io.save_case_file(path, cf)


def main() -> None:
    case_path = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else DEFAULT_CASE_FILE
    dps = int(sys.argv[2]) if len(sys.argv) > 2 else 120
    if dps < 120:
        raise ValueError("use at least 120 decimal digits")
    mp.dps = dps
    update_case_file(case_path)


if __name__ == "__main__":
    main()
