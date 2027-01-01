#!/usr/bin/env python3
# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
# ]
#
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent 120-dps mpmath reference generator for DLMF §4.13 Lambert W
(`lambert_w0`, `lambert_wm1`, `lambert_w0_branch_offset`, `lambert_wm1_branch_offset`)
oracles in `crates/math/tests/oracles/dlmf_lambert_w.json` (R43.2).

Run with:
    uv run --script crates/math/tests/reference/dlmf_lambert_w_oracles.py [case_file.json] [dps]
"""

from __future__ import annotations

import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.dont_write_bytecode = True
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

DEFAULT_CASE_FILE = REPO_ROOT / "crates" / "math" / "tests" / "oracles" / "dlmf_lambert_w.json"


def _real_lambertw(z, branch: int) -> float:
    val = mp.lambertw(z, branch)
    if abs(mp.im(val)) > mp.mpf("1e-80"):
        raise ValueError(f"Non-real Lambert W result {val} for z={z}, branch={branch}")
    return float(mp.re(val))


def update_case_file(path: pathlib.Path) -> None:
    cf = oracle_io.load_case_file(path)

    for case in cf["cases"]:
        cid = case["id"]
        inp = case["inputs"]
        fn = inp["fn"]

        if fn == "lambert_w0":
            # Convert exact IEEE-754 binary64 float to mpf so near-branch-point inputs match Rust f64 bits.
            x = mp.mpf(float(inp["x"]))
            oracle_io.set_expected(cf, cid, _real_lambertw(x, 0))
        elif fn == "lambert_wm1":
            x = mp.mpf(float(inp["x"]))
            oracle_io.set_expected(cf, cid, _real_lambertw(x, -1))
        elif fn == "lambert_w0_branch_offset":
            delta = mp.mpf(float(inp["delta"]))
            if delta == 0:
                val = -1.0
            else:
                val = _real_lambertw(-1 / mp.e + delta, 0)
            oracle_io.set_expected(cf, cid, val)
        elif fn == "lambert_wm1_branch_offset":
            delta = mp.mpf(float(inp["delta"]))
            if delta == 0:
                val = -1.0
            else:
                val = _real_lambertw(-1 / mp.e + delta, -1)
            oracle_io.set_expected(cf, cid, val)
        else:
            raise ValueError(f"Unknown oracle function {fn!r} in case {cid!r}")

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
