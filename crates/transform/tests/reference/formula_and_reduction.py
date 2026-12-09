#!/usr/bin/env python3
# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "numpy==2.5.5",
#   "pandas==3.1.2",
#   "scipy==1.18.1",
# ]
#
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent Python high-precision reference generator for CurveBook R23.1 & R23.3.

Uses 60-digit `decimal.Decimal` arithmetic (stdlib only) to compute arbitrary-precision
reference values for hypergeometric functions (`hyp1f1`, `hyp2f1`, `confluent_u`),
elementary/algebraic R23.1 functions, and exact R23.1 calculated-variable & window
semantics edge cases, then cross-checks against the R 4.6.1 JSON output from
`formula_and_reduction_r.R` and writes the merged verified oracle artifact
`crates/transform/tests/reference/r23_transform_oracles.json`.

Run from repository root:
    /usr/local/bin/Rscript crates/transform/tests/reference/formula_and_reduction_r.R
    /opt/homebrew/bin/python3 crates/transform/tests/reference/formula_and_reduction.py
"""

from __future__ import annotations

import decimal
from fractions import Fraction
import json
import math
import pathlib
import shutil
import subprocess
import sys
import tempfile

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

ORACLE_PATH = REPO_ROOT / "crates" / "transform" / "tests" / "oracles" / "d1_formula_and_reduction.json"
from decimal import Decimal

decimal.getcontext().prec = 60

D = Decimal


def _d_pi() -> Decimal:
    def atan_recip(n: int) -> Decimal:
        x2 = D(1) / D(n * n)
        term = D(1) / D(n)
        total = term
        k = 1
        while abs(term) > D("1e-58"):
            term = -term * x2
            total += term / D(2 * k + 1)
            k += 1
        return total

    return D(4) * (D(4) * atan_recip(5) - atan_recip(239))


_PI_D = _d_pi()


def _bernoulli_decimals(max_2k: int = 28) -> list[Decimal]:
    a = [Fraction(0)] * (max_2k + 1)
    b = [Fraction(0)] * (max_2k + 1)
    for m in range(max_2k + 1):
        a[m] = Fraction(1, m + 1)
        for j in range(m, 0, -1):
            a[j - 1] = j * (a[j - 1] - a[j])
        b[m] = a[0]
    return [D(x.numerator) / D(x.denominator) for x in b]


_BERN = _bernoulli_decimals(28)


def d_exp(x: Decimal) -> Decimal:
    return x.exp()


def d_ln(x: Decimal) -> Decimal:
    return x.ln()


def d_hyp1f1(a: Decimal, b: Decimal, z: Decimal, max_terms: int = 500) -> Decimal:
    """Kummer confluent hypergeometric M(a, b, z) = 1F1(a; b; z) via 60-digit power series.

    Uses Kummer's first transformation M(a, b, z) = exp(z) * M(b - a, b, -z) when z < 0
    to avoid alternating-series cancellation (DLMF 13.2.39).
    """
    if z < 0:
        return d_exp(z) * d_hyp1f1(b - a, b, -z, max_terms=max_terms)
    term = D(1)
    total = term
    for k in range(1, max_terms + 1):
        term = term * (a + k - 1) / (b + k - 1) * z / k
        total += term
        if abs(term) < D("1e-55") * max(D(1), abs(total)):
            break
    return total


def d_hyp2f1_series(a: Decimal, b: Decimal, c: Decimal, z: Decimal, max_terms: int = 2000) -> Decimal:
    """Gauss hypergeometric 2F1(a, b; c; z) via 60-digit power series for |z| < 1."""
    term = D(1)
    total = term
    for k in range(1, max_terms + 1):
        term = term * (a + k - 1) * (b + k - 1) / ((c + k - 1) * k) * z
        total += term
        if abs(term) < D("1e-55") * max(D(1), abs(total)):
            break
    return total


def d_hyp2f1(a: Decimal, b: Decimal, c: Decimal, z: Decimal) -> Decimal:
    """Gauss hypergeometric 2F1(a, b; c; z) with Pfaff linear transformation for z < -0.5.

    DLMF 15.8.1: 2F1(a, b; c; z) = (1 - z)^(-a) * 2F1(a, c - b; c; z / (z - 1)).
    """
    if z < D("-0.5"):
        w = z / (z - D(1))
        return (D(1) - z) ** (-a) * d_hyp2f1_series(a, c - b, c, w)
    return d_hyp2f1_series(a, b, c, z)


def d_gamma_lanczos(x: D) -> D:
    """Arbitrary-precision (~55-digit Decimal) Gamma(x) via shift recurrence + Bernoulli-Stirling series."""
    if x <= 0 and x == int(x):
        raise ValueError(f"Gamma pole at {x}")
    two_x = x * 2
    if two_x == int(two_x) and x > 0:
        n2 = int(two_x)
        if n2 % 2 == 0:
            return D(math.factorial(n2 // 2 - 1))
        k = (n2 - 1) // 2
        return _PI_D.sqrt() * D(math.factorial(2 * k)) / (D(4) ** k * D(math.factorial(k)))
    # Shift argument to Re(z) >= 24 so truncated Bernoulli-Stirling error < 10^-55
    shift_prod = D(1)
    z = x
    while z < D(24):
        shift_prod *= z
        z += D(1)
    ln_g = (z - D("0.5")) * z.ln() - z + D("0.5") * (D(2) * _PI_D).ln()
    z2 = z * z
    z_pow = z
    for k in range(1, 15):
        ln_g += _BERN[2 * k] / (D(2 * k * (2 * k - 1)) * z_pow)
        z_pow *= z2
    return ln_g.exp() / shift_prod


def d_confluent_u_nonint_b(a: Decimal, b: Decimal, z: Decimal) -> Decimal:
    """Tricomi U(a, b, z) via DLMF 13.2.42 connection formula in 60-digit Decimal."""
    ab1 = a - b + D(1)
    if ab1 <= 0 and ab1 == int(ab1):
        term1 = D(0)
    else:
        term1 = (d_gamma_lanczos(D(1) - b) / d_gamma_lanczos(ab1)) * d_hyp1f1(a, b, z)
    if a <= 0 and a == int(a):
        term2 = D(0)
    else:
        term2 = (d_gamma_lanczos(b - D(1)) / d_gamma_lanczos(a)) * (z ** (D(1) - b)) * d_hyp1f1(ab1, D(2) - b, z)
    return term1 + term2


def build_special_function_oracles() -> dict:
    """High-precision hypergeometric and elementary R23.1 scalar oracles."""
    hyp1f1_cases = [
        ("M(1.5, 3.0, 1.2)", "1.5", "3.0", "1.2"),
        ("M(0.5, 1.5, -2.0)", "0.5", "1.5", "-2.0"),
        ("M(2.0, 5.0, 3.5)", "2.0", "5.0", "3.5"),
        ("M(1.25, 2.75, -0.8)", "1.25", "2.75", "-0.8"),
        ("M(-2.0, 3.0, 1.5)", "-2.0", "3.0", "1.5"),  # polynomial Laguerre case
        ("M(3.0, 2.0, 0.75)", "3.0", "2.0", "0.75"),  # a > b case
    ]
    hyp2f1_cases = [
        ("2F1(0.5, 1.0; 1.5; 0.25)", "0.5", "1.0", "1.5", "0.25"),
        ("2F1(1.5, 2.0; 3.5; 0.5)", "1.5", "2.0", "3.5", "0.5"),
        ("2F1(0.75, 1.25; 2.5; -0.6)", "0.75", "1.25", "2.5", "-0.6"),
        ("2F1(2.0, 1.5; 4.0; -2.0)", "2.0", "1.5", "4.0", "-2.0"),
        ("2F1(-3.0, 2.0; 1.5; 0.4)", "-3.0", "2.0", "1.5", "0.4"),  # terminating polynomial
        ("2F1(1.0, 1.0; 2.0; 0.5)", "1.0", "1.0", "2.0", "0.5"),    # exact: -ln(1-z)/z = 2*ln(2)
    ]
    # Non-integer b cases via connection formula; integer b = 2.0 verified via R integral
    u_cases_nonint = [
        ("U(0.5, 1.5, 2.5)", "0.5", "1.5", "2.5"),
        ("U(2.0, 1.25, 3.0)", "2.0", "1.25", "3.0"),
        ("U(1.25, 0.75, 0.5)", "1.25", "0.75", "0.5"),
        ("U(-2.0, 1.5, 2.0)", "-2.0", "1.5", "2.0"),  # polynomial case: z^2 - 3z + 1.875? check exact!
    ]
    # Exact polynomial U(-n, b, z) = (-1)^n * (b)_n * 1F1(-n; b; z) (DLMF 13.2.7)
    u_poly_m2 = D(1) * D("1.5") * D("2.5") * d_hyp1f1(D("-2.0"), D("1.5"), D("2.0"))

    hyp1f1_out = {label: float(d_hyp1f1(D(a), D(b), D(z))) for label, a, b, z in hyp1f1_cases}
    hyp2f1_out = {label: float(d_hyp2f1(D(a), D(b), D(c), D(z))) for label, a, b, c, z in hyp2f1_cases}
    u_out = {}
    for label, a, b, z in u_cases_nonint:
        if D(a) < 0:
            u_out[label] = float(u_poly_m2)
        else:
            u_out[label] = float(d_confluent_u_nonint_b(D(a), D(b), D(z)))

    # R23.1 locked scalar formula functions
    scalar_funcs = {
        # Locked: log(x) is base-10; ln(x) is natural log
        "log_base10_100": math.log10(100.0),
        "log_base10_0_001": math.log10(0.001),
        "log_base10_25": math.log10(25.0),
        "ln_exp2": math.log(math.exp(2.0)),
        # Locked: int(x) truncates toward zero (NOT floor)
        "int_trunc_3_7": float(math.trunc(3.7)),
        "int_trunc_neg3_7": float(math.trunc(-3.7)),
        "int_trunc_neg0_9": float(math.trunc(-0.9)),
        "int_trunc_0_0": float(math.trunc(0.0)),
        # Additional R23.1 scalar functions
        "fact_0": float(math.factorial(0)),
        "fact_7": float(math.factorial(7)),
        "fact_12": float(math.factorial(12)),
        "mod_17_5": math.fmod(17.0, 5.0),
        "mod_neg17_5_trunc_rem": math.fmod(-17.0, 5.0),
        "perc_12_5": 12.5 / 100.0,
        "asinh_2_5": math.asinh(2.5),
        "acosh_2_5": math.acosh(2.5),
        "atanh_0_6": math.atanh(0.6),
        "rad_180": math.radians(180.0),
        "rad_45": math.radians(45.0),
        "deg_pi_over_3": math.degrees(math.pi / 3.0),
        "pi_default": math.pi,
        "pi_times_2": 2.0 * math.pi,
    }

    return {
        "hyp1f1": hyp1f1_out,
        "hyp2f1": hyp2f1_out,
        "confluent_u_nonint_b": u_out,
        "scalar_r23_1_functions": scalar_funcs,
    }


def build_formula_window_edge_cases() -> dict:
    """Black-box pandas DataFrame reference for R23.1 calculated-variable & window semantics.

    Dataset (8 rows):
      row | Group   | OrderKey | Value | MixedCol
      ----+---------+----------+-------+---------
       0  | "Ctrl"  | 20       | 10.0  | 10.0
       1  | "ctrl"  | 10       | 20.0  | "text"
       2  | "CTRL"  | 30       | 30.0  | None (Empty)
       3  | "Treat" | 10       | 40.0  | 40.0
       4  | "Treat" | 20       | 60.0  | "" (Blank string)
       5  | "Treat" | 30       | 80.0  | 80.0
       6  | None    | 10       | 50.0  | 50.0
       7  | ""      | 20       | 70.0  | "note"
    """
    import pandas as pd

    rows = [
        {"row": 0, "group": "Ctrl",  "order": 20, "value": 10.0, "mixed": 10.0},
        {"row": 1, "group": "ctrl",  "order": 10, "value": 20.0, "mixed": "text"},
        {"row": 2, "group": "CTRL",  "order": 30, "value": 30.0, "mixed": None},
        {"row": 3, "group": "Treat", "order": 10, "value": 40.0, "mixed": 40.0},
        {"row": 4, "group": "Treat", "order": 20, "value": 60.0, "mixed": ""},
        {"row": 5, "group": "Treat", "order": 30, "value": 80.0, "mixed": 80.0},
        {"row": 6, "group": None,    "order": 10, "value": 50.0, "mixed": 50.0},
        {"row": 7, "group": "",      "order": 20, "value": 70.0, "mixed": "note"},
    ]
    df = pd.DataFrame(rows)
    df["group_norm"] = df["group"].replace("", pd.NA).str.casefold()
    mixed_clean = df["mixed"].replace("", pd.NA)

    def to_opt_list(series):
        return [None if pd.isna(v) else float(v) for v in series]

    # 1. COUNT (numeric only) vs COUNTA (non-blank) via pandas to_numeric / notna
    count_numeric = int(pd.to_numeric(mixed_clean, errors="coerce").notna().sum())
    counta_nonempty = int(mixed_clean.notna().sum())

    # 2. Column-wide vs row-wise MIN/MAX
    min_col_value = float(df["value"].min())
    max_col_value = float(df["value"].max())
    min_2arg_rowwise = df[["value", "order"]].min(axis=1).astype(float).tolist()
    max_2arg_rowwise = df[["value", "order"]].max(axis=1).astype(float).tolist()

    # 3. Case-insensitive equality preserving blank/NA
    eq_ctrl_ci = [None if pd.isna(g) else bool(g == "ctrl") for g in df["group_norm"]]

    # 4. Full-partition groupby transform (dropna=True leaves blank keys as NA)
    mean_over_group = df.groupby("group_norm", dropna=True)["value"].transform("mean")
    sum_over_group = df.groupby("group_norm", dropna=True)["value"].transform("sum")

    # 5. Centered 3-row rolling mean (1 PRECEDING .. 1 FOLLOWING) ordered by (order, row)
    ordered = df.dropna(subset=["group_norm"]).sort_values(["group_norm", "order", "row"])
    roll_1p_1f = (
        ordered.groupby("group_norm")["value"]
        .rolling(window=3, min_periods=1, center=True)
        .mean()
        .droplevel(0)
        .reindex(df.index)
    )

    # 6. Filtered (value >= 20) trailing 2-row rolling mean (1 PRECEDING .. CURRENT ROW)
    filtered = ordered[ordered["value"] >= 20.0]
    roll_where = (
        filtered.groupby("group_norm")["value"]
        .rolling(window=2, min_periods=1)
        .mean()
        .droplevel(0)
        .reindex(df.index)
    )

    return {
        "dataset": rows,
        "count_mixed_numeric_only": count_numeric,
        "counta_mixed_non_empty": counta_nonempty,
        "min_1arg_value_col_agg": min_col_value,
        "max_1arg_value_col_agg": max_col_value,
        "min_2arg_value_order_rowwise": min_2arg_rowwise,
        "max_2arg_value_order_rowwise": max_2arg_rowwise,
        "group_eq_ctrl_case_insensitive": eq_ctrl_ci,
        "mean_value_over_group_orderby_no_rows_full_partition": to_opt_list(mean_over_group),
        "sum_value_over_group_orderby_no_rows_full_partition": to_opt_list(sum_over_group),
        "mean_value_over_group_orderby_rows_1prec_1foll": to_opt_list(roll_1p_1f),
        "mean_value_where_ge20_over_group_orderby_rows_1prec_curr": to_opt_list(roll_where),
    }


def main() -> None:
    r_script = REPO_ROOT / "crates" / "transform" / "tests" / "reference" / "formula_and_reduction_r.R"
    r_cmd = shutil.which("Rscript") or "Rscript"
    with tempfile.TemporaryDirectory(prefix="cb-formula-r-") as tmp_dir:
        r_json_path = pathlib.Path(tmp_dir) / "formula_and_reduction_r.json"
        proc = subprocess.run(
            [r_cmd, str(r_script), str(r_json_path)],
            cwd=REPO_ROOT,
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode != 0:
            raise SystemExit(
                f"formula_and_reduction_r.R failed ({proc.returncode}):\n{proc.stderr or proc.stdout}"
            )
        r_data = json.loads(r_json_path.read_text(encoding="utf-8"))

    py_special = build_special_function_oracles()
    py_windows = build_formula_window_edge_cases()

    # Cross-check Python 60-digit Decimal against R 4.5.2 numerical integration!
    r_spec = r_data["special_functions_r"]
    max_rel_err = 0.0
    for key, r_val in r_spec["hyp1f1_integral_crosscheck"].items():
        py_val = py_special["hyp1f1"][key]
        rel = abs(py_val - r_val) / max(1.0, abs(py_val))
        max_rel_err = max(max_rel_err, rel)
        assert rel < 1e-11, f"hyp1f1 mismatch on {key}: py={py_val}, R={r_val}, rel={rel}"
    for key, r_val in r_spec["hyp2f1_integral_crosscheck"].items():
        py_val = py_special["hyp2f1"][key]
        rel = abs(py_val - r_val) / max(1.0, abs(py_val))
        max_rel_err = max(max_rel_err, rel)
        assert rel < 1e-11, f"hyp2f1 mismatch on {key}: py={py_val}, R={r_val}, rel={rel}"
    for key, r_val in r_spec["confluent_u_integral_crosscheck"].items():
        if key in py_special["confluent_u_nonint_b"]:
            py_val = py_special["confluent_u_nonint_b"][key]
            rel = abs(py_val - r_val) / max(1.0, abs(py_val))
            max_rel_err = max(max_rel_err, rel)
            assert rel < 1e-11, f"confluent_u mismatch on {key}: py={py_val}, R={r_val}, rel={rel}"

    # Independent black-box SciPy verification & replacement for Savitzky-Golay and cumulative trapezoid
    import numpy as np
    from scipy.integrate import cumulative_trapezoid
    from scipy.signal import savgol_filter

    cc = r_data["curve_calculus"]
    nu_x = np.asarray(cc["nonuniform"]["x"], dtype=float)
    nu_y = np.asarray(cc["nonuniform"]["y"], dtype=float)
    u_x = np.asarray(cc["uniform"]["x"], dtype=float)
    u_y = np.asarray(cc["uniform"]["y"], dtype=float)

    for key, y_in, x_in in [
        ("integral_baseline_0", nu_y, nu_x),
        ("integral_baseline_1_5", nu_y - 1.5, nu_x),
    ]:
        sp_int = cumulative_trapezoid(y_in, x_in, initial=0.0)
        assert np.allclose(sp_int, cc["nonuniform"][key], rtol=1e-13, atol=1e-13), f"cumtrapz mismatch {key}"
        cc["nonuniform"][key] = sp_int.tolist()

    sp_u_int = cumulative_trapezoid(u_y, u_x, initial=0.0)
    assert np.allclose(sp_u_int, cc["uniform"]["integral_baseline_0"], rtol=1e-13, atol=1e-13)
    cc["uniform"]["integral_baseline_0"] = sp_u_int.tolist()

    for key, win, order, deriv in [
        ("sg_w5_p3_smooth", 5, 3, 0),
        ("sg_w7_p3_smooth", 7, 3, 0),
        ("sg_w9_p3_smooth", 9, 3, 0),
        ("sg_w5_p3_d1", 5, 3, 1),
        ("sg_w5_p3_d2", 5, 3, 2),
        ("sg_w7_p2_d1", 7, 2, 1),
        ("sg_w7_p2_d2", 7, 2, 2),
    ]:
        sp_sg = savgol_filter(u_y, window_length=win, polyorder=order, deriv=deriv, delta=1.0, mode="interp")
        assert np.allclose(sp_sg, cc["uniform"][key], rtol=1e-11, atol=1e-11), f"savgol mismatch {key}"
        cc["uniform"][key] = sp_sg.tolist()

    # Verify exact closed form 2F1(1, 1; 2; 0.5) = 2 * ln(2)
    closed_2f1 = 2.0 * math.log(2.0)
    assert abs(py_special["hyp2f1"]["2F1(1.0, 1.0; 2.0; 0.5)"] - closed_2f1) < 1e-15

    merged = {
        "provenance": {
            "r_script": "crates/transform/tests/reference/formula_and_reduction_r.R",
            "python_script": "crates/transform/tests/reference/formula_and_reduction.py",
            "r_version": r_data["r_version"],
            "python_version": sys.version.split()[0],
            "r_python_hypergeometric_max_rel_diff": max_rel_err,
        },
        "row_statistics": r_data["row_statistics"],
        "fraction_of_total": r_data["fraction_of_total"],
        "curve_calculus": cc,
        "lineweaver_burk": r_data["lineweaver_burk"],
        "baseline_removal": r_data["baseline_removal"],
        "special_functions_r": r_spec,
        "special_functions_python_60digit": py_special,
        "formula_window_semantics": py_windows,
    }

    py_special["scalar_r23_1"] = {
        "log_base10_100": math.log10(100.0),
        "log_base10_0_001": math.log10(0.001),
        "log_base10_25": math.log10(25.0),
        "ln_exp2": math.log(math.exp(2.0)),
        "int_trunc_3_7": float(math.trunc(3.7)),
        "int_trunc_neg3_7": float(math.trunc(-3.7)),
        "int_trunc_neg0_9": float(math.trunc(-0.9)),
        "int_trunc_0_0": float(math.trunc(0.0)),
        "fact_0": float(math.factorial(0)),
        "fact_7": float(math.factorial(7)),
        "fact_12": float(math.factorial(12)),
        "mod_17_5": math.fmod(17.0, 5.0),
        "mod_neg17_5_trunc_rem": math.fmod(-17.0, 5.0),
        "perc_12_5": 0.125,
        "asinh_2_5": math.asinh(2.5),
        "acosh_2_5": math.acosh(2.5),
        "atanh_0_6": math.atanh(0.6),
        "rad_180": math.radians(180.0),
        "rad_45": math.radians(45.0),
        "deg_pi_over_3": math.degrees(math.pi / 3.0),
        "pi_default": math.pi,
        "pi_times_2": 2.0 * math.pi,
    }

    cf = oracle_io.load_case_file(ORACLE_PATH)
    for case in cf["cases"]:
        cid = case["id"]
        if cid == "formula_window_semantics":
            src = py_windows
        else:
            sec, sub = cid.split(".", 1)
            if sec == "special_functions":
                if sub in r_spec:
                    src = r_spec[sub]
                elif sub in py_special:
                    src = py_special[sub]
                else:
                    raise KeyError(f"Unknown special_functions section: {sub}")
            elif sec == "fraction_of_total" and sub in merged[sec].get("cells", {}):
                src = merged[sec]["cells"][sub]
            elif sec == "baseline_removal" and sub.startswith("paired_"):
                src = merged[sec]["paired_every_other_column"][sub[len("paired_"):]]
            else:
                src = merged[sec][sub]
        results_sub = src.get("results", {}) if isinstance(src, dict) else {}
        updates = {}
        for a in case["assertions"]:
            name = a["name"]
            if name in src:
                updates[name] = src[name]
            elif name in results_sub:
                updates[name] = results_sub[name]
            elif name.endswith("_lo") and name[:-3] in src and isinstance(src[name[:-3]], list) and len(src[name[:-3]]) == 2:
                updates[name] = src[name[:-3]][0]
            elif name.endswith("_hi") and name[:-3] in src and isinstance(src[name[:-3]], list) and len(src[name[:-3]]) == 2:
                updates[name] = src[name[:-3]][1]
            else:
                raise KeyError(f"Missing assertion {name!r} in {cid}")
        oracle_io.set_expected_many(cf, cid, updates)

    oracle_io.record_versions(
        cf,
        packages=("numpy", "scipy"),
        extra={"R": str(r_data["r_version"])},
    )
    oracle_io.save_case_file(ORACLE_PATH, cf)
    print(f"Wrote {ORACLE_PATH} (R vs Python hypergeometric max rel diff = {max_rel_err:.3e})")


if __name__ == "__main__":
    main()
