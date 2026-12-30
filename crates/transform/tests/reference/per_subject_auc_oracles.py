# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "numpy==2.5.5",
#   "scipy==1.18.1",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent black-box SciPy 1.18.1 D1 oracle generator for per-subject longitudinal AUC
(Matthews et al., 1990) on y_replicates XY tables (#1.7).

Updates:
  - crates/transform/tests/oracles/per_subject_auc.json

Run via:
    uv run --offline --script crates/transform/tests/reference/per_subject_auc_oracles.py
"""

from __future__ import annotations

import json
import pathlib
import platform

import numpy as np
import scipy
from scipy import integrate, stats


def approx(name: str, expected: float, abs_tol: float, rel_tol: float) -> dict:
    return {
        "name": name,
        "expected": float(expected),
        "comparator": {"kind": "approx", "abs_tol": abs_tol, "rel_tol": rel_tol},
    }


def summarize_subject_aucs(aucs: list[float], conf: float = 0.95) -> dict[str, float]:
    arr = np.asarray(aucs, dtype=np.float64)
    n = len(arr)
    mean = float(np.mean(arr))
    sd = float(np.std(arr, ddof=1))
    sem = sd / float(np.sqrt(n))
    t_crit = float(stats.t.ppf(0.5 + conf / 2.0, df=n - 1))
    return {
        "n": float(n),
        "mean": mean,
        "sd": sd,
        "sem": sem,
        "ci_lo": mean - t_crit * sem,
        "ci_hi": mean + t_crit * sem,
    }


def clipped_trapezoid(xs: list[float], ys: list[float], x_min: float, x_max: float, first_point_baseline: bool = False) -> float:
    x_arr = np.asarray(xs, dtype=np.float64)
    y_arr = np.asarray(ys, dtype=np.float64)
    y_start = float(np.interp(x_min, x_arr, y_arr))
    y_end = float(np.interp(x_max, x_arr, y_arr))
    mask = (x_arr > x_min) & (x_arr < x_max)
    cx = np.concatenate(([x_min], x_arr[mask], [x_max]))
    cy = np.concatenate(([y_start], y_arr[mask], [y_end]))
    baseline = y_start if first_point_baseline else 0.0
    return float(integrate.trapezoid(cy - baseline, cx))


def main() -> None:
    cases: list[dict] = []

    # Case 1: Complete 2-group longitudinal PK trajectories + downstream Welch t-test
    times_1 = [0.0, 1.0, 2.0, 4.0, 8.0, 12.0]
    # 4 subjects per group (stored as rows = timepoints, cols = subjects)
    ctrl_rows = [
        [0.0, 0.0, 0.0, 0.0],
        [4.2, 3.8, 4.6, 3.9],
        [7.5, 6.9, 8.1, 7.2],
        [6.1, 5.5, 6.8, 5.9],
        [3.0, 2.6, 3.5, 2.8],
        [1.1, 0.9, 1.4, 1.0],
    ]
    drug_rows = [
        [0.0, 0.0, 0.0, 0.0],
        [6.4, 5.9, 7.0, 6.2],
        [11.2, 10.4, 12.1, 10.8],
        [9.8, 8.9, 10.5, 9.2],
        [5.4, 4.8, 6.1, 5.1],
        [2.2, 1.9, 2.7, 2.0],
    ]

    ctrl_aucs = [float(integrate.trapezoid([row[s] for row in ctrl_rows], times_1)) for s in range(4)]
    drug_aucs = [float(integrate.trapezoid([row[s] for row in drug_rows], times_1)) for s in range(4)]
    ctrl_sum = summarize_subject_aucs(ctrl_aucs, 0.95)
    drug_sum = summarize_subject_aucs(drug_aucs, 0.95)
    welch = stats.ttest_ind(ctrl_aucs, drug_aucs, equal_var=False)

    assertions_1 = []
    for s in range(4):
        assertions_1.append(approx(f"ctrl_subj_{s}", ctrl_aucs[s], 1e-11, 1e-11))
        assertions_1.append(approx(f"drug_subj_{s}", drug_aucs[s], 1e-11, 1e-11))
    for prefix, summ in [("ctrl", ctrl_sum), ("drug", drug_sum)]:
        for k, v in summ.items():
            assertions_1.append(approx(f"{prefix}_{k}", v, 1e-11, 1e-11))
    assertions_1.append(approx("downstream_welch_t", float(welch.statistic), 1e-10, 1e-10))
    assertions_1.append(approx("downstream_welch_df", float(welch.df), 1e-10, 1e-10))
    assertions_1.append(approx("downstream_welch_p", float(welch.pvalue), 1e-11, 1e-10))

    cases.append(
        {
            "id": "per_subject_complete_two_group_pk",
            "kind": "tool",
            "source": f"SciPy {scipy.__version__} integrate.trapezoid + stats.t.ppf + stats.ttest_ind(equal_var=False)",
            "inputs": {"times": times_1, "control": ctrl_rows, "drug": drug_rows},
            "settings": {"baseline": 0.0, "confidence": 0.95},
            "assertions": assertions_1,
        }
    )

    # Case 2: Missing interior timepoint (bridged) + missing upper endpoint (subject excluded)
    times_2 = [0.0, 2.0, 5.0, 10.0]
    # Subject 0: complete
    # Subject 1: missing X=2.0 (interior -> linearly bridged between X=0 and X=5)
    # Subject 2: complete
    # Subject 3: missing X=10.0 (upper endpoint -> excluded from comparable summary)
    mixed_rows = [
        [1.0, 2.0, 1.5, 2.5],
        [5.0, None, 4.5, 6.0],
        [4.0, 5.0, 3.5, 4.0],
        [1.0, 2.0, 0.5, None],
    ]
    s0_auc = float(integrate.trapezoid([1.0, 5.0, 4.0, 1.0], [0.0, 2.0, 5.0, 10.0]))
    s1_auc = float(integrate.trapezoid([2.0, 5.0, 2.0], [0.0, 5.0, 10.0]))
    s2_auc = float(integrate.trapezoid([1.5, 4.5, 3.5, 0.5], [0.0, 2.0, 5.0, 10.0]))
    mixed_sum = summarize_subject_aucs([s0_auc, s1_auc, s2_auc], 0.95)

    cases.append(
        {
            "id": "per_subject_missing_interior_and_endpoint",
            "kind": "tool",
            "source": f"SciPy {scipy.__version__} integrate.trapezoid + stats.t.ppf (interior missing bridged, endpoint missing excluded)",
            "inputs": {"times": times_2, "rows": mixed_rows},
            "settings": {"baseline": 0.0, "confidence": 0.95},
            "assertions": [
                approx("subj_0", s0_auc, 1e-11, 1e-11),
                approx("subj_1_bridged", s1_auc, 1e-11, 1e-11),
                approx("subj_2", s2_auc, 1e-11, 1e-11),
                approx("n_subjects", mixed_sum["n"], 1e-12, 0.0),
                approx("omitted_subjects", 1.0, 1e-12, 0.0),
                approx("bridged_missing", 1.0, 1e-12, 0.0),
                approx("mean", mixed_sum["mean"], 1e-11, 1e-11),
                approx("sd", mixed_sum["sd"], 1e-11, 1e-11),
                approx("sem", mixed_sum["sem"], 1e-11, 1e-11),
                approx("ci_lo", mixed_sum["ci_lo"], 1e-11, 1e-11),
                approx("ci_hi", mixed_sum["ci_hi"], 1e-11, 1e-11),
            ],
        }
    )

    # Case 3: Partial window [1.5, 10.0] with FirstPoint per-subject baseline
    times_3 = [0.0, 1.0, 3.0, 6.0, 12.0]
    win_rows = [
        [2.0, 1.0, 3.0],
        [4.0, 2.5, 5.0],
        [8.0, 6.5, 9.0],
        [6.0, 5.0, 7.0],
        [3.0, 2.0, 4.0],
    ]
    win_aucs = [clipped_trapezoid(times_3, [row[s] for row in win_rows], 1.5, 10.0, first_point_baseline=True) for s in range(3)]
    win_sum = summarize_subject_aucs(win_aucs, 0.95)
    cases.append(
        {
            "id": "per_subject_partial_window_first_point",
            "kind": "tool",
            "source": f"SciPy {scipy.__version__} integrate.trapezoid + numpy.interp + stats.t.ppf (partial window [1.5, 10.0], FirstPoint baseline)",
            "inputs": {"times": times_3, "rows": win_rows},
            "settings": {"x_min": 1.5, "x_max": 10.0, "baseline": "first_point", "confidence": 0.95},
            "assertions": [
                approx("subj_0", win_aucs[0], 1e-11, 1e-11),
                approx("subj_1", win_aucs[1], 1e-11, 1e-11),
                approx("subj_2", win_aucs[2], 1e-11, 1e-11),
                approx("mean", win_sum["mean"], 1e-11, 1e-11),
                approx("sd", win_sum["sd"], 1e-11, 1e-11),
                approx("sem", win_sum["sem"], 1e-11, 1e-11),
                approx("ci_lo", win_sum["ci_lo"], 1e-11, 1e-11),
                approx("ci_hi", win_sum["ci_hi"], 1e-11, 1e-11),
            ],
        }
    )

    out_path = pathlib.Path(__file__).resolve().parents[1] / "oracles" / "per_subject_auc.json"
    payload = {
        "schema_version": 1,
        "generator": "crates/transform/tests/reference/per_subject_auc_oracles.py",
        "versions": {
            "numpy": np.__version__,
            "python": platform.python_version(),
            "scipy": scipy.__version__,
        },
        "notes": "Independent SciPy D1 oracles for per-subject longitudinal trapezoidal AUC (Yeh & Kwan 1978; Matthews et al. 1990), missing-timepoint bridging/omission, partial-window FirstPoint baseline, and downstream Welch t-test.",
        "cases": cases,
    }
    out_path.write_text(json.dumps(payload, indent=2) + "\n", encoding="utf-8")
    print(f"Wrote {len(cases)} cases to {out_path}")


if __name__ == "__main__":
    main()
