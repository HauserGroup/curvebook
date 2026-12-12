#!/usr/bin/env python3
# /// script
# requires-python = ">=3.12"
# dependencies = [
#   "numpy==2.5.5",
#   "scipy==1.18.1",
# ]
# ///
"""Generate D1 oracle fixture `crates/stats/tests/oracles/robust_spread_quantiles.json`.

Uses SciPy (`scipy.stats.median_abs_deviation`, `scipy.stats.mstats.hdquantiles`)
for MAD, Harrell-Davis quantiles, and Doksum shift-function decile differences,
and published Rousseeuw & Croux (1993) / Croux & Rousseeuw (1992) Tables 1-2
exact finite-sample definitions for Sn and Qn.
"""

from __future__ import annotations

import json
import math
import platform
from pathlib import Path

import numpy as np
import scipy
from scipy import stats
from scipy.stats import mstats


def approx(name: str, expected: float, abs_tol: float = 1e-10, rel_tol: float = 1e-10) -> dict:
    return {
        "name": name,
        "expected": float(expected),
        "comparator": {"kind": "approx", "abs_tol": abs_tol, "rel_tol": rel_tol},
    }


def sn_published(xs: list[float]) -> float:
    """Exact Rousseeuw & Croux (1993) eq. 2.1 with Croux & Rousseeuw (1992) Table 1 c_n."""
    n = len(xs)
    cn_table = {2: 0.743, 3: 1.851, 4: 0.954, 5: 1.351, 6: 0.993, 7: 1.198, 8: 1.005, 9: 1.131}
    cn = cn_table[n] if n <= 9 else (n / (n - 0.9) if n % 2 == 1 else 1.0)
    row_meds = []
    for xi in xs:
        dists = sorted(abs(xi - xj) for xj in xs)
        # himed: 1-based floor(n/2) + 1 -> 0-based n // 2
        row_meds.append(dists[n // 2])
    row_meds.sort()
    # lomed: 1-based floor((n+1)/2) -> 0-based (n - 1) // 2
    return cn * 1.1926 * row_meds[(n - 1) // 2]


def qn_published(xs: list[float]) -> float:
    """Exact Rousseeuw & Croux (1993) eq. 3.1 with Croux & Rousseeuw (1992) Table 2 d_n."""
    n = len(xs)
    dn_table = {2: 0.399, 3: 0.994, 4: 0.512, 5: 0.844, 6: 0.611, 7: 0.857, 8: 0.669, 9: 0.872}
    dn = dn_table[n] if n <= 9 else (n / (n + 1.4) if n % 2 == 1 else n / (n + 3.8))
    diffs = sorted(abs(xs[i] - xs[j]) for i in range(n) for j in range(i + 1, n))
    h = n // 2 + 1
    k = h * (h - 1) // 2
    d_asym = 1.0 / (math.sqrt(2.0) * float(stats.norm.ppf(5.0 / 8.0)))
    return dn * d_asym * diffs[k - 1]


def main() -> None:
    odd_sample = [1.0, 2.0, 4.0, 7.0, 12.0, 20.0, 35.0]
    even_sample = [2.5, 3.1, 4.0, 4.2, 5.8, 9.4, 15.0, 42.0]
    n11_sample = [-3.2, -1.5, 0.0, 0.4, 1.1, 2.3, 3.8, 5.5, 7.9, 12.0, 25.0]
    n12_sample = [10.1, 10.4, 11.2, 11.9, 12.5, 13.0, 14.2, 15.8, 17.1, 19.5, 24.0, 38.5]

    shift_a = [12.1, 13.4, 14.0, 15.2, 16.5, 18.1, 20.4, 23.0, 28.5, 35.0]
    shift_b = [10.0, 10.5, 11.2, 11.8, 12.4, 13.1, 14.0, 15.2, 16.8, 19.0]

    probs = [0.1, 0.25, 0.5, 0.75, 0.9]
    deciles = [0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9]

    hd_odd = [float(v) for v in mstats.hdquantiles(odd_sample, prob=probs)]
    hd_even = [float(v) for v in mstats.hdquantiles(even_sample, prob=probs)]

    hd_shift_a = [float(v) for v in mstats.hdquantiles(shift_a, prob=deciles)]
    hd_shift_b = [float(v) for v in mstats.hdquantiles(shift_b, prob=deciles)]

    payload = {
        "schema_version": 1,
        "generator": "crates/stats/tests/reference/robust_spread_quantiles_oracles.py",
        "versions": {
            "python": platform.python_version(),
            "numpy": np.__version__,
            "scipy": scipy.__version__,
        },
        "notes": (
            "D1 oracles for R26.14: MAD (SciPy median_abs_deviation), Harrell-Davis quantiles "
            "(SciPy mstats.hdquantiles), Rousseeuw & Croux (1993) Sn/Qn (published definitions and "
            "Croux & Rousseeuw 1992 Tables 1-2 finite-sample factors), and Doksum (1974) shift "
            "function decile differences."
        ),
        "cases": [
            {
                "id": "mad_unscaled_and_scaled_scipy",
                "kind": "tool",
                "source": f"SciPy {scipy.__version__} scipy.stats.median_abs_deviation(scale=1.0 | 'normal')",
                "inputs": {"odd_sample": odd_sample, "even_sample": even_sample},
                "assertions": [
                    approx("odd_mad_unscaled", stats.median_abs_deviation(odd_sample, scale=1.0)),
                    approx("odd_mad_scaled", stats.median_abs_deviation(odd_sample, scale="normal")),
                    approx("even_mad_unscaled", stats.median_abs_deviation(even_sample, scale=1.0)),
                    approx("even_mad_scaled", stats.median_abs_deviation(even_sample, scale="normal")),
                ],
            },
            {
                "id": "harrell_davis_quantiles_scipy",
                "kind": "tool",
                "source": f"SciPy {scipy.__version__} scipy.stats.mstats.hdquantiles",
                "inputs": {"odd_sample": odd_sample, "even_sample": even_sample, "probs": probs},
                "assertions": [
                    *[approx(f"odd_hd_p{int(round(p * 100))}", v) for p, v in zip(probs, hd_odd)],
                    *[approx(f"even_hd_p{int(round(p * 100))}", v) for p, v in zip(probs, hd_even)],
                ],
            },
            {
                "id": "rousseeuw_croux_1993_sn_qn_published",
                "kind": "published",
                "source": "Rousseeuw & Croux (1993) JASA 88(424):1273-1283 & Croux & Rousseeuw (1992) Tables 1-2",
                "inputs": {
                    "odd_sample": odd_sample,
                    "even_sample": even_sample,
                    "n11_sample": n11_sample,
                    "n12_sample": n12_sample,
                },
                "assertions": [
                    approx("odd_sn", sn_published(odd_sample)),
                    approx("odd_qn", qn_published(odd_sample)),
                    approx("even_sn", sn_published(even_sample)),
                    approx("even_qn", qn_published(even_sample)),
                    approx("n11_sn", sn_published(n11_sample)),
                    approx("n11_qn", qn_published(n11_sample)),
                    approx("n12_sn", sn_published(n12_sample)),
                    approx("n12_qn", qn_published(n12_sample)),
                ],
            },
            {
                "id": "doksum_shift_function_hd_deciles_scipy",
                "kind": "tool",
                "source": f"SciPy {scipy.__version__} scipy.stats.mstats.hdquantiles decile differences (Doksum 1974)",
                "inputs": {"group_a": shift_a, "group_b": shift_b, "deciles": deciles},
                "assertions": [
                    *[
                        approx(f"diff_d{int(round(q * 100))}", qa - qb)
                        for q, qa, qb in zip(deciles, hd_shift_a, hd_shift_b)
                    ],
                ],
            },
        ],
    }

    out_path = Path(__file__).resolve().parent.parent / "oracles" / "robust_spread_quantiles.json"
    out_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {out_path}")


if __name__ == "__main__":
    main()
