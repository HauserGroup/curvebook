#!/usr/bin/env python3
# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent 80-digit mpmath reference generator for `Symlog10` and `Asinh`
axis scale transforms in `crates/math/tests/oracles/axis_scales.json` (R24.10).

Definitions:
- Webber (2012), *Meas. Sci. Technol.* 24(2), 027001 (`doi:10.1088/0957-0233/24/2/027001`):
  `symlog10(u; C) = sgn(u) * log10(1 + |u| / C)`,
  `symlog10^{-1}(t; C) = sgn(t) * C * (10^{|t|} - 1)`.
- Burbidge, Magee & Robb (1988), *JASA* 83(401), 123-127:
  `asinh_scale(u; s) = asinh(u / s)`,
  `asinh_scale^{-1}(t; s) = s * sinh(t)`.

Usage:
    uv run --script crates/math/tests/reference/axis_scales_oracles.py [path/to/axis_scales.json]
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


def symlog10_forward_exact(u: float, linthresh: float) -> float:
    u_m = mp.mpf(repr(u))
    lt_m = mp.mpf(repr(linthresh))
    if u_m == 0:
        return 0.0
    val = mp.sign(u_m) * mp.log1p(abs(u_m) / lt_m) / mp.log(10)
    return float(val)


def symlog10_inverse_exact(t: float, linthresh: float) -> float:
    t_m = mp.mpf(repr(t))
    lt_m = mp.mpf(repr(linthresh))
    if t_m == 0:
        return 0.0
    val = mp.sign(t_m) * lt_m * mp.expm1(abs(t_m) * mp.log(10))
    return float(val)


def asinh_forward_exact(u: float, scale: float) -> float:
    u_m = mp.mpf(repr(u))
    s_m = mp.mpf(repr(scale))
    if u_m == 0:
        return 0.0
    return float(mp.asinh(u_m / s_m))


def asinh_inverse_exact(t: float, scale: float) -> float:
    t_m = mp.mpf(repr(t))
    s_m = mp.mpf(repr(scale))
    if t_m == 0:
        return 0.0
    return float(s_m * mp.sinh(t_m))


def main() -> None:
    case_path = (
        pathlib.Path(sys.argv[1])
        if len(sys.argv) >= 2
        else REPO_ROOT / "crates" / "math" / "tests" / "oracles" / "axis_scales.json"
    )
    cf = oracle_io.load_case_file(case_path)

    for case in cf["cases"]:
        cid = case["id"]
        inp = case["inputs"]
        scale_kind = inp["scale"]
        if scale_kind == "symlog10":
            u = float(inp["u"])
            lt = float(inp["linthresh"])
            t = symlog10_forward_exact(u, lt)
            inv_u = symlog10_inverse_exact(t, lt)
            oracle_io.set_expected_many(cf, cid, {"forward": t, "inverse_of_forward": inv_u})
        elif scale_kind == "symlog10_inverse":
            t = float(inp["t"])
            lt = float(inp["linthresh"])
            oracle_io.set_expected(cf, cid, symlog10_inverse_exact(t, lt))
        elif scale_kind == "asinh":
            u = float(inp["u"])
            s = float(inp["param"])
            t = asinh_forward_exact(u, s)
            inv_u = asinh_inverse_exact(t, s)
            oracle_io.set_expected_many(cf, cid, {"forward": t, "inverse_of_forward": inv_u})
        elif scale_kind == "asinh_inverse":
            t = float(inp["t"])
            s = float(inp["param"])
            oracle_io.set_expected(cf, cid, asinh_inverse_exact(t, s))
        else:
            raise ValueError(f"Unknown scale kind {scale_kind!r} in case {cid!r}")

    oracle_io.record_versions(cf, packages=("mpmath",))
    oracle_io.save_case_file(case_path, cf)
    print(f"Updated mpmath axis scale oracles in {case_path}")


if __name__ == "__main__":
    main()
