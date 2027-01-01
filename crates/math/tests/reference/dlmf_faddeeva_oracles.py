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
    # For |x| >= 25, exp(-x^2) < 10^-270 so black-box mp.hyp2f0(1/2, 1; ; 1/x^2) / (2*x)
    # (DLMF §7.12.E1) agrees with F(x) to > 250 decimal digits without precision blowup.
    if abs(xm) >= 25:
        return mp.hyp2f0(mp.mpf("0.5"), mp.mpf(1), mp.mpf(1) / (xm * xm)) / (2 * xm)
    extra = int(float(xm * xm) / 2.0) + 40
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
    if ym == 0:
        return mp.exp(-xm * xm) + 1j * (2 / mp.sqrt(mp.pi)) * mp_dawson(x)
    # DLMF §13.6.E7: erfc(t) = (1/sqrt(pi)) * exp(-t^2) * U(1/2, 1/2, t^2) for Re(t) > 0.
    # Substituting t = -i*z (Re(t) = Im(z) = y > 0) gives w(z) = U(1/2, 1/2, -z^2) / sqrt(pi),
    # evaluated directly by black-box mp.hyperu at full working precision with no exp(-z^2) factor.
    z = mp.mpc(xm, ym)
    return mp.hyperu(mp.mpf("0.5"), mp.mpf("0.5"), -z * z) / mp.sqrt(mp.pi)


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
