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
"""Independent 120-dps mpmath reference generator for DLMF Ch. 5 gamma, factorial,
trigamma, polygamma, and Pochhammer oracles in
`crates/math/tests/oracles/dlmf_polygamma.json` (R43.1).

Run with:
    uv run --script crates/math/tests/reference/dlmf_polygamma_oracles.py [case_file.json] [dps]
"""

from __future__ import annotations

import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.dont_write_bytecode = True
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

DEFAULT_CASE_FILE = REPO_ROOT / "crates" / "math" / "tests" / "oracles" / "dlmf_polygamma.json"


def ln_gamma_sign_exact(x_val: float) -> tuple[float, float]:
    # Convert the exact IEEE-754 binary64 float to mpf so near-pole inputs match Rust's f64 bits.
    x = mp.mpf(x_val)
    g = mp.gamma(x)
    sign = 1.0 if g >= 0 else -1.0
    ln_abs = float(mp.log(abs(g)))
    return ln_abs, sign


def update_case_file(path: pathlib.Path) -> None:
    cf = oracle_io.load_case_file(path)

    for case in cf["cases"]:
        cid = case["id"]
        inp = case["inputs"]
        fn = inp["fn"]

        if fn == "ln_gamma_sign":
            ln_abs, sign = ln_gamma_sign_exact(float(inp["x"]))
            oracle_io.set_expected_many(cf, cid, {"ln_abs": ln_abs, "sign": sign})
        elif fn == "factorial":
            val = mp.factorial(int(inp["n"]))
            oracle_io.set_expected(cf, cid, float(val))
        elif fn == "trigamma":
            val = mp.psi(1, mp.mpf(float(inp["x"])))
            oracle_io.set_expected(cf, cid, float(val))
        elif fn == "polygamma":
            val = mp.psi(int(inp["m"]), mp.mpf(float(inp["x"])))
            oracle_io.set_expected(cf, cid, float(val))
        elif fn == "pochhammer":
            val = mp.rf(mp.mpf(float(inp["a"])), int(inp["n"]))
            oracle_io.set_expected(cf, cid, float(val))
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
