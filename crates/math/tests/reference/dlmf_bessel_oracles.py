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
`crates/math/tests/oracles/dlmf_bessel.json` (NIST DLMF Ch. 10: scaled integer,
real/fractional-order, and spherical Bessel functions).

Run with:
    uv run --script crates/math/tests/reference/dlmf_bessel_oracles.py [case_file.json] [dps]
"""

from __future__ import annotations

import pathlib
import sys

from mpmath import mp

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.dont_write_bytecode = True
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

DEFAULT_CASE_FILE = REPO_ROOT / "crates" / "math" / "tests" / "oracles" / "dlmf_bessel.json"
SOURCE_PREFIX = "crates/math/tests/reference/dlmf_bessel_oracles.py"


def _hankel_large_x(nu, x):
    """`(J_nu(x), Y_nu(x))` from Hankel's expansion (DLMF 10.17.3-4), for `x` where the power
    series needs too many terms. Extra digits absorb the cancellation when `nu**2 > x`."""
    with mp.workdps(mp.dps + 30 + int(nu * nu / (2 * x))):
        tol = mp.mpf(10) ** -(mp.dps + 5)
        p = q = mp.mpf(0)
        term, k = mp.mpf(1), 0
        while k <= nu + 1 or abs(term) > tol:
            if k % 2 == 0:
                p += term if k % 4 == 0 else -term
            else:
                q += term if k % 4 == 1 else -term
            k += 1
            term *= (4 * nu * nu - (2 * k - 1) ** 2) / (8 * k * x)
            if term == 0 or (k > nu + 1 and abs(term) < tol):
                break
        omega = x - nu * mp.pi / 2 - mp.pi / 4
        amp = mp.sqrt(2 / (mp.pi * x))
        c, s = mp.cos(omega), mp.sin(omega)
        return amp * (c * p - s * q), amp * (s * p + c * q)


def _eval_case(fn_name: str, inp: dict) -> float:
    x = mp.mpf(str(inp["x"]))
    if x >= 100_000:
        nu = mp.mpf(str(inp["nu"])) if "nu" in inp else mp.mpf(int(inp["n"])) + mp.mpf("0.5")
        j, y = _hankel_large_x(nu, x)
        if fn_name in ("bessel_j_nu", "bessel_y_nu"):
            return float(j if fn_name == "bessel_j_nu" else y)
        if fn_name == "spherical_bessel_j":
            return float(mp.sqrt(mp.pi / (2 * x)) * j)
    if fn_name == "bessel_i_scaled":
        n = int(inp["n"])
        return float(mp.exp(-abs(x)) * mp.besseli(n, x))
    if fn_name == "bessel_k_scaled":
        n = int(inp["n"])
        return float(mp.exp(x) * mp.besselk(n, x))
    if fn_name == "bessel_j_nu":
        nu = mp.mpf(str(inp["nu"]))
        return float(mp.besselj(nu, x))
    if fn_name == "bessel_y_nu":
        nu = mp.mpf(str(inp["nu"]))
        return float(mp.bessely(nu, x))
    if fn_name == "bessel_i_nu":
        nu = mp.mpf(str(inp["nu"]))
        return float(mp.besseli(nu, x))
    if fn_name == "bessel_i_nu_scaled":
        nu = mp.mpf(str(inp["nu"]))
        return float(mp.exp(-abs(x)) * mp.besseli(nu, x))
    if fn_name == "bessel_k_nu":
        nu = mp.mpf(str(inp["nu"]))
        return float(mp.besselk(nu, x))
    if fn_name == "bessel_k_nu_scaled":
        nu = mp.mpf(str(inp["nu"]))
        return float(mp.exp(x) * mp.besselk(nu, x))
    if fn_name == "spherical_bessel_j":
        n = int(inp["n"])
        ax = abs(x)
        val = mp.sqrt(mp.pi / (2 * ax)) * mp.besselj(mp.mpf(n) + mp.mpf("0.5"), ax)
        if x < 0 and (n & 1):
            val = -val
        return float(val)
    if fn_name == "spherical_bessel_y":
        n = int(inp["n"])
        ax = abs(x)
        val = mp.sqrt(mp.pi / (2 * ax)) * mp.bessely(mp.mpf(n) + mp.mpf("0.5"), ax)
        if x < 0 and ((n & 1) == 0):
            val = -val
        return float(val)
    if fn_name == "spherical_bessel_i":
        n = int(inp["n"])
        ax = abs(x)
        val = mp.sqrt(mp.pi / (2 * ax)) * mp.besseli(mp.mpf(n) + mp.mpf("0.5"), ax)
        if x < 0 and (n & 1):
            val = -val
        return float(val)
    if fn_name == "spherical_bessel_k":
        n = int(inp["n"])
        # NIST DLMF §10.47.9: k_n(x) = sqrt(pi / (2x)) * K_{n + 1/2}(x)
        val = mp.sqrt(mp.pi / (2 * x)) * mp.besselk(mp.mpf(n) + mp.mpf("0.5"), x)
        return float(val)
    raise ValueError(f"Unknown Bessel oracle function: {fn_name!r}")


def _initial_case_file() -> dict:
    specs: list[tuple[str, str, dict, float]] = [
        # Scaled integer I_n: exp(-|x|) * I_n(x)
        ("bessel_i_scaled_0_0p5", "bessel_i_scaled", {"n": 0, "x": 0.5}, 1e-13),
        ("bessel_i_scaled_3_1p25", "bessel_i_scaled", {"n": 3, "x": 1.25}, 1e-13),
        ("bessel_i_scaled_0_10", "bessel_i_scaled", {"n": 0, "x": 10.0}, 1e-13),
        ("bessel_i_scaled_5_15", "bessel_i_scaled", {"n": 5, "x": 15.0}, 1e-13),
        ("bessel_i_scaled_40_35", "bessel_i_scaled", {"n": 40, "x": 35.0}, 1e-12),
        ("bessel_i_scaled_neg3_neg10", "bessel_i_scaled", {"n": -3, "x": -10.0}, 1e-13),
        ("bessel_i_scaled_0_750", "bessel_i_scaled", {"n": 0, "x": 750.0}, 1e-13),
        ("bessel_i_scaled_50_710", "bessel_i_scaled", {"n": 50, "x": 710.0}, 1e-12),
        ("bessel_i_scaled_0_1e6", "bessel_i_scaled", {"n": 0, "x": 1e6}, 1e-13),
        ("bessel_i_scaled_25_1e6", "bessel_i_scaled", {"n": 25, "x": 1e6}, 1e-13),
        # Scaled integer K_n: exp(x) * K_n(x)
        ("bessel_k_scaled_0_0p25", "bessel_k_scaled", {"n": 0, "x": 0.25}, 1e-13),
        ("bessel_k_scaled_3_1p5", "bessel_k_scaled", {"n": 3, "x": 1.5}, 1e-13),
        ("bessel_k_scaled_0_10", "bessel_k_scaled", {"n": 0, "x": 10.0}, 1e-13),
        ("bessel_k_scaled_5_15", "bessel_k_scaled", {"n": 5, "x": 15.0}, 1e-13),
        ("bessel_k_scaled_40_35", "bessel_k_scaled", {"n": 40, "x": 35.0}, 1e-12),
        ("bessel_k_scaled_neg4_5", "bessel_k_scaled", {"n": -4, "x": 5.0}, 1e-13),
        ("bessel_k_scaled_0_750", "bessel_k_scaled", {"n": 0, "x": 750.0}, 1e-13),
        ("bessel_k_scaled_50_710", "bessel_k_scaled", {"n": 50, "x": 710.0}, 1e-12),
        ("bessel_k_scaled_0_1e6", "bessel_k_scaled", {"n": 0, "x": 1e6}, 1e-13),
        ("bessel_k_scaled_25_1e6", "bessel_k_scaled", {"n": 25, "x": 1e6}, 1e-13),
        # Real-order J_nu
        ("bessel_j_nu_0p25_0p1", "bessel_j_nu", {"nu": 0.25, "x": 0.1}, 1e-13),
        ("bessel_j_nu_0p001_1p1", "bessel_j_nu", {"nu": 0.001, "x": 1.1}, 1e-13),
        ("bessel_j_nu_0p5_1p5", "bessel_j_nu", {"nu": 0.5, "x": 1.5}, 1e-13),
        ("bessel_j_nu_2p75_0p5", "bessel_j_nu", {"nu": 2.75, "x": 0.5}, 1e-13),
        ("bessel_j_nu_0p33_2p5", "bessel_j_nu", {"nu": 0.33, "x": 2.5}, 1e-13),
        ("bessel_j_nu_5p25_5", "bessel_j_nu", {"nu": 5.25, "x": 5.0}, 1e-13),
        ("bessel_j_nu_15p7_12", "bessel_j_nu", {"nu": 15.7, "x": 12.0}, 1e-12),
        ("bessel_j_nu_3p5_10", "bessel_j_nu", {"nu": 3.5, "x": 10.0}, 1e-12),
        ("bessel_j_nu_0p25_50", "bessel_j_nu", {"nu": 0.25, "x": 50.0}, 1e-12),
        ("bessel_j_nu_3p7_100", "bessel_j_nu", {"nu": 3.7, "x": 100.0}, 1e-12),
        ("bessel_j_nu_neg0p25_1p5", "bessel_j_nu", {"nu": -0.25, "x": 1.5}, 1e-12),
        ("bessel_j_nu_neg0p5_2p5", "bessel_j_nu", {"nu": -0.5, "x": 2.5}, 1e-12),
        ("bessel_j_nu_neg2p75_3p5", "bessel_j_nu", {"nu": -2.75, "x": 3.5}, 1e-12),
        ("bessel_j_nu_neg5p3_10", "bessel_j_nu", {"nu": -5.3, "x": 10.0}, 1e-12),
        ("bessel_j_nu_neg0p75_50", "bessel_j_nu", {"nu": -0.75, "x": 50.0}, 1e-12),
        # Real-order Y_nu
        ("bessel_y_nu_0p25_0p1", "bessel_y_nu", {"nu": 0.25, "x": 0.1}, 1e-13),
        ("bessel_y_nu_0p001_1p1", "bessel_y_nu", {"nu": 0.001, "x": 1.1}, 1e-12),
        ("bessel_y_nu_0p5_1p5", "bessel_y_nu", {"nu": 0.5, "x": 1.5}, 1e-12),
        ("bessel_y_nu_2p75_0p8", "bessel_y_nu", {"nu": 2.75, "x": 0.8}, 1e-13),
        ("bessel_y_nu_0p33_2p5", "bessel_y_nu", {"nu": 0.33, "x": 2.5}, 1e-13),
        ("bessel_y_nu_5p25_5", "bessel_y_nu", {"nu": 5.25, "x": 5.0}, 1e-13),
        ("bessel_y_nu_15p7_12", "bessel_y_nu", {"nu": 15.7, "x": 12.0}, 1e-12),
        ("bessel_y_nu_0p25_50", "bessel_y_nu", {"nu": 0.25, "x": 50.0}, 1e-12),
        ("bessel_y_nu_3p7_100", "bessel_y_nu", {"nu": 3.7, "x": 100.0}, 1e-12),
        ("bessel_y_nu_neg0p25_1p5", "bessel_y_nu", {"nu": -0.25, "x": 1.5}, 1e-12),
        ("bessel_y_nu_neg0p5_2p5", "bessel_y_nu", {"nu": -0.5, "x": 2.5}, 1e-12),
        ("bessel_y_nu_neg2p75_3p5", "bessel_y_nu", {"nu": -2.75, "x": 3.5}, 1e-12),
        ("bessel_y_nu_neg5p3_10", "bessel_y_nu", {"nu": -5.3, "x": 10.0}, 1e-12),
        # Real-order I_nu and scaled I_nu
        ("bessel_i_nu_0p25_0p5", "bessel_i_nu", {"nu": 0.25, "x": 0.5}, 1e-13),
        ("bessel_i_nu_1p5_2p5", "bessel_i_nu", {"nu": 1.5, "x": 2.5}, 1e-13),
        ("bessel_i_nu_5p25_8", "bessel_i_nu", {"nu": 5.25, "x": 8.0}, 1e-12),
        ("bessel_i_nu_neg0p25_1p5", "bessel_i_nu", {"nu": -0.25, "x": 1.5}, 1e-12),
        ("bessel_i_nu_neg1p75_3", "bessel_i_nu", {"nu": -1.75, "x": 3.0}, 1e-12),
        ("bessel_i_nu_0p33_45", "bessel_i_nu", {"nu": 0.33, "x": 45.0}, 1e-12),
        ("bessel_i_nu_scaled_0p25_0p5", "bessel_i_nu_scaled", {"nu": 0.25, "x": 0.5}, 1e-13),
        ("bessel_i_nu_scaled_0p33_15", "bessel_i_nu_scaled", {"nu": 0.33, "x": 15.0}, 1e-13),
        ("bessel_i_nu_scaled_15p7_12", "bessel_i_nu_scaled", {"nu": 15.7, "x": 12.0}, 1e-12),
        ("bessel_i_nu_scaled_neg0p25_2p5", "bessel_i_nu_scaled", {"nu": -0.25, "x": 2.5}, 1e-12),
        ("bessel_i_nu_scaled_neg2p75_5", "bessel_i_nu_scaled", {"nu": -2.75, "x": 5.0}, 1e-12),
        ("bessel_i_nu_scaled_0p25_1000", "bessel_i_nu_scaled", {"nu": 0.25, "x": 1000.0}, 1e-13),
        ("bessel_i_nu_scaled_7p5_1e6", "bessel_i_nu_scaled", {"nu": 7.5, "x": 1e6}, 1e-13),
        # Real-order K_nu and scaled K_nu
        ("bessel_k_nu_0p25_0p1", "bessel_k_nu", {"nu": 0.25, "x": 0.1}, 1e-13),
        ("bessel_k_nu_0p001_1p1", "bessel_k_nu", {"nu": 0.001, "x": 1.1}, 1e-13),
        ("bessel_k_nu_0p5_2p5", "bessel_k_nu", {"nu": 0.5, "x": 2.5}, 1e-13),
        ("bessel_k_nu_5p25_5", "bessel_k_nu", {"nu": 5.25, "x": 5.0}, 1e-13),
        ("bessel_k_nu_neg2p75_3p5", "bessel_k_nu", {"nu": -2.75, "x": 3.5}, 1e-13),
        ("bessel_k_nu_0p33_45", "bessel_k_nu", {"nu": 0.33, "x": 45.0}, 1e-12),
        ("bessel_k_nu_0p25_710", "bessel_k_nu", {"nu": 0.25, "x": 710.0}, 1e-11),
        ("bessel_k_nu_scaled_0p25_0p5", "bessel_k_nu_scaled", {"nu": 0.25, "x": 0.5}, 1e-13),
        ("bessel_k_nu_scaled_0p33_15", "bessel_k_nu_scaled", {"nu": 0.33, "x": 15.0}, 1e-13),
        ("bessel_k_nu_scaled_15p7_12", "bessel_k_nu_scaled", {"nu": 15.7, "x": 12.0}, 1e-12),
        ("bessel_k_nu_scaled_neg2p75_3p5", "bessel_k_nu_scaled", {"nu": -2.75, "x": 3.5}, 1e-13),
        ("bessel_k_nu_scaled_0p25_1000", "bessel_k_nu_scaled", {"nu": 0.25, "x": 1000.0}, 1e-13),
        ("bessel_k_nu_scaled_7p5_1e6", "bessel_k_nu_scaled", {"nu": 7.5, "x": 1e6}, 1e-13),
        # Spherical Bessel j_n, y_n, i_n, k_n (DLMF §10.47)
        ("spherical_j_0_1e_6", "spherical_bessel_j", {"n": 0, "x": 1e-6}, 1e-14),
        ("spherical_j_1_1e_6", "spherical_bessel_j", {"n": 1, "x": 1e-6}, 1e-14),
        ("spherical_j_2_0p25", "spherical_bessel_j", {"n": 2, "x": 0.25}, 1e-13),
        ("spherical_j_3_2p5", "spherical_bessel_j", {"n": 3, "x": 2.5}, 1e-13),
        ("spherical_j_5_pi", "spherical_bessel_j", {"n": 5, "x": 3.141592653589793}, 1e-12),
        ("spherical_j_15_12", "spherical_bessel_j", {"n": 15, "x": 12.0}, 1e-12),
        ("spherical_j_4_50", "spherical_bessel_j", {"n": 4, "x": 50.0}, 1e-12),
        ("spherical_j_3_neg2p5", "spherical_bessel_j", {"n": 3, "x": -2.5}, 1e-13),
        ("spherical_y_0_0p5", "spherical_bessel_y", {"n": 0, "x": 0.5}, 1e-13),
        ("spherical_y_1_0p5", "spherical_bessel_y", {"n": 1, "x": 0.5}, 1e-13),
        ("spherical_y_3_2p5", "spherical_bessel_y", {"n": 3, "x": 2.5}, 1e-13),
        ("spherical_y_10_8", "spherical_bessel_y", {"n": 10, "x": 8.0}, 1e-12),
        ("spherical_y_4_50", "spherical_bessel_y", {"n": 4, "x": 50.0}, 1e-12),
        ("spherical_y_2_neg2p5", "spherical_bessel_y", {"n": 2, "x": -2.5}, 1e-13),
        ("spherical_i_0_1e_6", "spherical_bessel_i", {"n": 0, "x": 1e-6}, 1e-14),
        ("spherical_i_1_1e_6", "spherical_bessel_i", {"n": 1, "x": 1e-6}, 1e-14),
        ("spherical_i_2_0p5", "spherical_bessel_i", {"n": 2, "x": 0.5}, 1e-13),
        ("spherical_i_5_5", "spherical_bessel_i", {"n": 5, "x": 5.0}, 1e-13),
        ("spherical_i_15_12", "spherical_bessel_i", {"n": 15, "x": 12.0}, 1e-12),
        ("spherical_i_3_45", "spherical_bessel_i", {"n": 3, "x": 45.0}, 1e-12),
        ("spherical_i_3_neg2p5", "spherical_bessel_i", {"n": 3, "x": -2.5}, 1e-13),
        ("spherical_k_0_0p5", "spherical_bessel_k", {"n": 0, "x": 0.5}, 1e-13),
        ("spherical_k_1_0p5", "spherical_bessel_k", {"n": 1, "x": 0.5}, 1e-13),
        ("spherical_k_3_2p5", "spherical_bessel_k", {"n": 3, "x": 2.5}, 1e-13),
        ("spherical_k_10_8", "spherical_bessel_k", {"n": 10, "x": 8.0}, 1e-12),
        ("spherical_k_4_50", "spherical_bessel_k", {"n": 4, "x": 50.0}, 1e-12),
        ("spherical_k_0_710", "spherical_bessel_k", {"n": 0, "x": 710.0}, 1e-11),
        ("j_nu_500_250000", "bessel_j_nu", {"nu": 500.0, "x": 250000.0}, 1e-10),
        ("j_nu_700p5_300000", "bessel_j_nu", {"nu": 700.5, "x": 300000.0}, 1e-10),
        ("y_nu_700p5_300000", "bessel_y_nu", {"nu": 700.5, "x": 300000.0}, 1e-10),
        ("j_nu_90000p25_250000", "bessel_j_nu", {"nu": 90000.25, "x": 250000.0}, 1e-10),
        ("spherical_j_1000_200000", "spherical_bessel_j", {"n": 1000, "x": 200000.0}, 1e-10),
    ]
    cases = []
    for cid, fn_name, inputs, tol in specs:
        cases.append(
            {
                "id": cid,
                "kind": "exact",
                "source": f"{SOURCE_PREFIX}#{fn_name}",
                "inputs": {"fn": fn_name, **inputs},
                "expected": 0.0,
                "comparator": {"kind": "rel", "tol": tol},
            }
        )
    return {
        "schema_version": 1,
        "generator": SOURCE_PREFIX,
        "versions": {},
        "notes": "120-dps mpmath reference oracles for NIST DLMF Ch. 10 scaled integer, real/fractional-order, and spherical Bessel functions (R43.5).",
        "cases": cases,
    }


def update_case_file(path: pathlib.Path) -> None:
    cf = oracle_io.load_case_file(path) if path.exists() else _initial_case_file()
    for case in cf["cases"]:
        cid = case["id"]
        inp = case.get("inputs", {})
        fn_name = inp["fn"]
        val = _eval_case(fn_name, inp)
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
