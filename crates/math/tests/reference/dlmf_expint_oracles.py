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
"""Independent 120-dps mpmath reference generator for DLMF Ch. 6 & §8.19 exponential,
generalized exponential, sine, and cosine integral oracles in
`crates/math/tests/oracles/dlmf_expint.json` (R43.4).

Run with:
    uv run --script crates/math/tests/reference/dlmf_expint_oracles.py [case_file.json] [dps]
"""

from __future__ import annotations

import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.dont_write_bytecode = True
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

DEFAULT_CASE_FILE = REPO_ROOT / "crates" / "math" / "tests" / "oracles" / "dlmf_expint.json"


def eval_case(fn: str, inp: dict) -> float:
    # Convert exact IEEE-754 binary64 float to mpf so near-zero and huge inputs match Rust's f64 bits.
    x_f = float(inp["x"])
    x = mp.mpf(x_f)

    if fn == "expint_e1":
        return float(mp.e1(x))
    if fn == "expint_e1_scaled":
        if x_f >= 1e50:
            # For x >= 1e50, mp.exp(x) * mp.e1(x) = 1/x * (1 - 1/x + 2/x^2 - ...) via DLMF §6.12.E1.
            return float(mp.mpf(1) / x * (1 - 1 / x + 2 / (x * x)))
        return float(mp.exp(x) * mp.e1(x))
    if fn == "expint_ei":
        return float(mp.ei(x))
    if fn == "expint_en":
        n = int(inp["n"])
        return float(mp.expint(n, x))
    if fn == "expint_en_scaled":
        n = int(inp["n"])
        if x_f >= 1e50:
            nf = mp.mpf(n)
            return float(mp.mpf(1) / x * (1 - nf / x + nf * (nf + 1) / (x * x)))
        return float(mp.exp(x) * mp.expint(n, x))
    if fn == "sine_integral":
        if abs(x_f) > 1e50:
            with mp.workdps(400):
                return float(mp.si(mp.mpf(x_f)))
        return float(mp.si(x))
    if fn == "cosine_integral":
        if abs(x_f) > 1e50:
            with mp.workdps(400):
                xh = mp.mpf(x_f)
                # For x > 1e50, Ci(x) = sin(x)/x - cos(x)/x^2 + O(1/x^3) with 400-dps range reduction.
                return float(mp.sin(xh) / xh - mp.cos(xh) / (xh * xh))
        return float(mp.ci(x))
    raise ValueError(f"Unknown oracle function {fn!r}")


def update_case_file(path: pathlib.Path) -> None:
    cf = oracle_io.load_case_file(path)

    for case in cf["cases"]:
        cid = case["id"]
        inp = case["inputs"]
        val = eval_case(inp["fn"], inp)
        oracle_io.set_expected(cf, cid, val)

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
