# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
# ]
#
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent 120-dps mpmath reference generator for
`crates/math/tests/oracles/dlmf_orthogonal.json` (NIST DLMF Ch. 18 & §3.11).

Run with:
    uv run --script crates/math/tests/reference/dlmf_orthogonal_oracles.py [case_file.json] [dps]
"""

from __future__ import annotations

import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.dont_write_bytecode = True
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

DEFAULT_CASE_FILE = REPO_ROOT / "crates" / "math" / "tests" / "oracles" / "dlmf_orthogonal.json"


def legendre_p_and_deriv(n: int, x):
    p = mp.legendre(n, x)
    if n == 0:
        dp = mp.mpf(0)
    elif x == 1:
        dp = mp.mpf(n) * (n + 1) / 2
    elif x == -1:
        sign = 1 if (n - 1) % 2 == 0 else -1
        dp = sign * mp.mpf(n) * (n + 1) / 2
    else:
        dp = mp.mpf(n) * (x * p - mp.legendre(n - 1, x)) / (x * x - 1)
    return p, dp


def hermite_he(n: int, x):
    # DLMF §18.7.E20: He_n(x) = 2^{-n/2} H_n(x / sqrt(2)).
    return mp.power(2, -mp.mpf(n) / 2) * mp.hermite(n, x / mp.sqrt(2))


def update_case_file(path: pathlib.Path) -> None:
    cf = oracle_io.load_case_file(path)

    for case in cf["cases"]:
        cid = case["id"]
        inp = case.get("inputs", {})

        if cid.startswith("legendre_"):
            n = int(inp["n"])
            x = mp.mpf(str(inp["x"]))
            p, dp = legendre_p_and_deriv(n, x)
            oracle_io.set_expected_many(cf, cid, {"p": float(p), "dp": float(dp)})
        elif cid.startswith("chebyshev_t_"):
            n = int(inp["n"])
            x = mp.mpf(str(inp["x"]))
            oracle_io.set_expected(cf, cid, float(mp.chebyt(n, x)))
        elif cid.startswith("chebyshev_u_"):
            n = int(inp["n"])
            x = mp.mpf(str(inp["x"]))
            oracle_io.set_expected(cf, cid, float(mp.chebyu(n, x)))
        elif cid.startswith("clenshaw_"):
            x = mp.mpf(str(inp["x"]))
            coeffs = [mp.mpf(str(c)) for c in inp["coeffs"]]
            val = mp.fsum(c * mp.chebyt(k, x) for k, c in enumerate(coeffs))
            oracle_io.set_expected(cf, cid, float(val))
        elif cid.startswith("laguerre_"):
            n = int(inp["n"])
            alpha = mp.mpf(str(inp["alpha"]))
            x = mp.mpf(str(inp["x"]))
            oracle_io.set_expected(cf, cid, float(mp.laguerre(n, alpha, x)))
        elif cid.startswith("hermite_h_"):
            n = int(inp["n"])
            x = mp.mpf(str(inp["x"]))
            oracle_io.set_expected(cf, cid, float(mp.hermite(n, x)))
        elif cid.startswith("hermite_he_"):
            n = int(inp["n"])
            x = mp.mpf(str(inp["x"]))
            oracle_io.set_expected(cf, cid, float(hermite_he(n, x)))
        else:
            raise ValueError(f"Unknown case id prefix: {cid}")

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
