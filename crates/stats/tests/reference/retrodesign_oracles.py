# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "numpy==2.5.5",
#   "scipy==1.18.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent black-box SciPy 1.18.1 D1 reference generator for Gelman & Carlin (2014)
design analysis (Type S error rate and exaggeration ratio under shifted central-t and normal models).

Updates:
  - crates/stats/tests/oracles/retrodesign.json

Run via:
    uv run --script crates/stats/tests/reference/retrodesign_oracles.py
"""

from __future__ import annotations

import json
import math
import pathlib
import platform

import numpy as np
import scipy
from scipy import integrate, stats


def scipy_retrodesign(d: float, s: float, alpha: float, df: float | None) -> dict[str, float]:
    """Compute exact power, Type S error rate, and exaggeration ratio via SciPy distributions
    and scipy.integrate.quad over the truncated rejection tails (never Monte Carlo)."""
    dist = stats.norm if df is None else stats.t(df=df)
    z = float(dist.isf(alpha / 2.0))
    delta = abs(d) / s
    p_hi = float(dist.sf(z - delta))
    p_lo = float(dist.sf(z + delta))
    power = p_hi + p_lo
    type_s = p_lo / power

    # Direct 1-D numerical integration of E[|D + s * T| * 1{|D + s * T| > s * z}] / (|D| * power)
    # over (-inf, -z - delta) and (z - delta, +inf) using scipy.integrate.quad.
    i_hi, _ = integrate.quad(
        lambda t: (delta + t) * dist.pdf(t),
        z - delta,
        math.inf,
        epsabs=1e-13,
        epsrel=1e-12,
        limit=200,
    )
    i_lo, _ = integrate.quad(
        lambda t: (-delta - t) * dist.pdf(t),
        -math.inf,
        -z - delta,
        epsabs=1e-13,
        epsrel=1e-12,
        limit=200,
    )
    exaggeration = (i_hi + i_lo) / (delta * power)
    return {
        "critical_value": z,
        "power": power,
        "type_s": type_s,
        "exaggeration": exaggeration,
    }


def approx(name: str, expected: float, abs_tol: float, rel_tol: float) -> dict:
    return {
        "name": name,
        "expected": expected,
        "comparator": {"kind": "approx", "abs_tol": abs_tol, "rel_tol": rel_tol},
    }


def main() -> None:
    cases: list[dict] = []

    # 1. Published Gelman & Carlin (2014) normal-case reference values (pp. 643, 646)
    cases.append(
        {
            "id": "gelman_carlin_2014_p643_published_normal",
            "kind": "published",
            "source": "Gelman & Carlin (2014), Perspectives on Psychological Science 9(6), p. 643 (normal case: D=2.8, s=1, alpha=0.05)",
            "inputs": {"d": 2.8, "s": 1.0, "alpha": 0.05, "df": None},
            "assertions": [
                approx("power", 0.80, 0.005, 0.0),
                approx("type_s", 1.2e-6, 1e-7, 0.05),
                approx("exaggeration", 1.12, 0.01, 0.0),
            ],
        }
    )
    cases.append(
        {
            "id": "gelman_carlin_2014_p646_published_normal",
            "kind": "published",
            "source": "Gelman & Carlin (2014), Perspectives on Psychological Science 9(6), p. 646 (normal case: D=2, s=8.1, alpha=0.05)",
            "inputs": {"d": 2.0, "s": 8.1, "alpha": 0.05, "df": None},
            "assertions": [
                approx("power", 0.06, 0.005, 0.0),
                approx("type_s", 0.24, 0.005, 0.0),
            ],
        }
    )

    # 2. Independent SciPy exact numerical integration cases (normal & finite df)
    tool_specs = [
        ("scipy_normal_d2p8_s1", 2.8, 1.0, 0.05, None),
        ("scipy_normal_d2_s8p1", 2.0, 8.1, 0.05, None),
        ("scipy_t_df2_low_power", 0.5, 1.0, 0.05, 2.0),
        ("scipy_t_df5_moderate", 1.2, 0.8, 0.05, 5.0),
        ("scipy_t_df10_high_power", 2.5, 0.9, 0.05, 10.0),
        ("scipy_t_df14p37_welch_fractional", 0.75, 0.55, 0.05, 14.37),
        ("scipy_t_df18_negative_d_symmetry", -0.5, 0.4, 0.05, 18.0),
        ("scipy_t_df12_power_near_alpha", 0.05, 1.0, 0.05, 12.0),
        ("scipy_t_df20_strict_alpha_0p01", 1.5, 0.7, 0.01, 20.0),
        ("scipy_t_df30_regression_slope", 0.4, 0.25, 0.05, 30.0),
        ("scipy_t_df1e6_normal_convergence", 2.8, 1.0, 0.05, 1e6),
    ]

    for case_id, d, s, alpha, df in tool_specs:
        res = scipy_retrodesign(d, s, alpha, df)
        df_desc = "normal (df=+inf)" if df is None else f"t(df={df})"
        cases.append(
            {
                "id": case_id,
                "kind": "tool",
                "source": f"SciPy {scipy.__version__} scipy.stats ({df_desc}) + scipy.integrate.quad",
                "inputs": {"d": d, "s": s, "alpha": alpha, "df": df},
                "assertions": [
                    approx("critical_value", res["critical_value"], 1e-10, 1e-10),
                    approx("power", res["power"], 1e-10, 1e-10),
                    approx("type_s", res["type_s"], 1e-10, 1e-9),
                    approx("exaggeration", res["exaggeration"], 1e-9, 1e-9),
                ],
            }
        )

    out_path = pathlib.Path(__file__).resolve().parents[1] / "oracles" / "retrodesign.json"
    payload = {
        "schema_version": 1,
        "generator": "crates/stats/tests/reference/retrodesign_oracles.py",
        "versions": {
            "numpy": np.__version__,
            "python": platform.python_version(),
            "scipy": scipy.__version__,
        },
        "notes": "Gelman & Carlin (2014) published normal-case values and independent SciPy 1.18.1 numerical integration oracles for finite df.",
        "cases": cases,
    }
    out_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {len(cases)} cases to {out_path}")


if __name__ == "__main__":
    main()
