# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "mpmath==1.4.1",
#   "numpy==2.5.5",
#   "scipy==1.18.1",
# ]
#
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent 120-dps mpmath + scipy reference generator for
`crates/math/tests/oracles/special_and_hypergeom.json`.

Run with:
    uv run --script crates/math/tests/reference/special_and_hypergeom_oracles.py [case_file.json] [dps]
"""

from __future__ import annotations

import pathlib
import sys

from mpmath import mp
from scipy.stats import studentized_range

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.dont_write_bytecode = True
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

DEFAULT_CASE_FILE = REPO_ROOT / "crates" / "math" / "tests" / "oracles" / "special_and_hypergeom.json"


def norm_sf(z):
    return mp.erfc(mp.mpf(z) / mp.sqrt(2)) / 2


def norm_ln_sf(z):
    z = mp.mpf(z)
    if z < 0:
        return mp.log1p(-norm_sf(-z))
    return mp.log(norm_sf(z))


def norm_isf(q):
    target = mp.mpf(q)
    log_q = mp.log(target)
    z0 = mp.sqrt(-2 * log_q - mp.log(-4 * mp.pi * log_q))
    return mp.findroot(lambda z: mp.log(norm_sf(z)) - log_q, z0, tol=mp.mpf("1e-80"))


def erfc_inv(p):
    target = mp.mpf(p)
    log_p = mp.log(target)
    z0 = mp.sqrt(-log_p - mp.log(mp.pi * (-log_p)) / 2)
    return mp.findroot(lambda z: mp.log(mp.erfc(z)) - log_p, z0, tol=mp.mpf("1e-80"))


def nct_tail(t, df, delta, upper=False):
    t = mp.mpf(t)
    df = mp.mpf(df)
    delta = mp.mpf(delta)
    shape = df / 2
    scale = 2 * shape**shape / mp.gamma(shape)
    sign = 1 if upper else -1

    def integrand_raw(u):
        if u <= 0:
            return mp.mpf(0)
        p = mp.erfc(sign * (t * u - delta) / mp.sqrt(2)) / 2
        return p * u ** (df - 1) * mp.exp(-shape * u * u)

    # Locate the mode of the integrand (works for both same-sign and opposite-sign tails)
    # and peak-normalize so mp.quad does not terminate early when the integral is << 10^(-dps).
    if sign * (-delta) > 0 and sign * t > 0:
        u_mode = (t * delta + mp.sqrt((t * delta) ** 2 + 4 * (t * t + df) * max(df - 1, mp.mpf("1e-6")))) / (
            2 * (t * t + df)
        )
    elif t > 0 and delta > 0:
        u_mode = delta / t
    else:
        u_mode = mp.mpf(1)
    u_mode = max(mp.mpf("1e-12"), u_mode)
    peak = integrand_raw(u_mode)
    if peak == 0:
        peak = mp.mpf(1)

    def integrand(u):
        return integrand_raw(u) / peak

    pts = sorted(
        {
            mp.mpf(0),
            max(mp.mpf("1e-12"), u_mode / 4),
            u_mode,
            u_mode * 4,
            mp.mpf(1),
            mp.mpf(5),
            mp.mpf(15),
            mp.mpf(40),
        }
    )
    return scale * peak * mp.quad(integrand, pts)


def ncchi2_tail(x, df, nc, upper=False):
    x = mp.mpf(x)
    df = mp.mpf(df)
    nc = mp.mpf(nc)
    lam = nc / 2
    k0 = int(lam)
    total = mp.mpf(0)
    for k in range(k0, -1, -1):
        w = mp.exp(-lam + k * mp.log(lam) - mp.loggamma(k + 1))
        if upper:
            t = mp.gammainc(df / 2 + k, x / 2, mp.inf, regularized=True)
        else:
            t = mp.gammainc(df / 2 + k, 0, x / 2, regularized=True)
        term = w * t
        total += term
        if k < k0 - 10 and term < total * mp.mpf("1e-60"):
            break
    k = k0 + 1
    while True:
        w = mp.exp(-lam + k * mp.log(lam) - mp.loggamma(k + 1))
        if upper:
            t = mp.gammainc(df / 2 + k, x / 2, mp.inf, regularized=True)
        else:
            t = mp.gammainc(df / 2 + k, 0, x / 2, regularized=True)
        term = w * t
        total += term
        if k > k0 + 10 and term < total * mp.mpf("1e-60"):
            break
        k += 1
    return total


def ncf_cdf(f, df1, df2, nc):
    f = mp.mpf(f)
    df1 = mp.mpf(df1)
    df2 = mp.mpf(df2)
    nc = mp.mpf(nc)
    x = (df1 * f) / (df1 * f + df2)
    lam = nc / 2
    k0 = int(lam)
    total = mp.mpf(0)
    for k in range(k0, -1, -1):
        w = mp.exp(-lam + k * mp.log(lam) - mp.loggamma(k + 1))
        b = mp.betainc(df1 / 2 + k, df2 / 2, 0, x, regularized=True)
        term = w * b
        total += term
        if k < k0 - 10 and term < total * mp.mpf("1e-60"):
            break
    k = k0 + 1
    while True:
        w = mp.exp(-lam + k * mp.log(lam) - mp.loggamma(k + 1))
        b = mp.betainc(df1 / 2 + k, df2 / 2, 0, x, regularized=True)
        term = w * b
        total += term
        if k > k0 + 10 and term < total * mp.mpf("1e-60"):
            break
        k += 1
    return total


def update_case_file(path: pathlib.Path) -> None:
    cf = oracle_io.load_case_file(path)

    for case in cf["cases"]:
        cid = case["id"]
        inp = case.get("inputs", {})

        if cid.startswith("confluent_u_"):
            val = mp.hyperu(mp.mpf(str(inp["a"])), mp.mpf(str(inp["b"])), mp.mpf(str(inp["x"])))
            oracle_io.set_expected(cf, cid, float(val))
        elif cid.startswith("hyp1f1_"):
            val = mp.hyp1f1(mp.mpf(str(inp["a"])), mp.mpf(str(inp["b"])), mp.mpf(str(inp["x"])))
            oracle_io.set_expected(cf, cid, float(val))
        elif cid.startswith("hyp2f1_"):
            val = mp.hyp2f1(
                mp.mpf(str(inp["a"])),
                mp.mpf(str(inp["b"])),
                mp.mpf(str(inp["c"])),
                mp.mpf(str(inp["x"])),
            )
            oracle_io.set_expected(cf, cid, float(val))
        elif cid == "survival_schoenfeld_events_k1e200":
            z_a = norm_isf(mp.mpf(str(inp["alpha"])) / 2)
            z_b = norm_isf(1 - mp.mpf(str(inp["power"])))
            s_z = z_a + z_b
            k_v = mp.mpf(str(inp["k"]))
            hr_v = mp.mpf(str(inp["hr"]))
            val = (s_z**2) * (1 + k_v) ** 2 / (k_v * mp.log(hr_v) ** 2)
            oracle_io.set_expected(cf, cid, float(val))
        elif cid in ("survival_freedman_events_hr2_k1e200", "survival_freedman_events_hr0_5_k1e200"):
            z_a = norm_isf(mp.mpf(str(inp["alpha"])) / 2)
            z_b = norm_isf(1 - mp.mpf(str(inp["power"])))
            s_z = z_a + z_b
            k_v = mp.mpf(str(inp["k"]))
            hr_v = mp.mpf(str(inp["hr"]))
            val = (s_z**2) * (1 + k_v * hr_v) ** 2 / (k_v * (hr_v - 1) ** 2)
            oracle_io.set_expected(cf, cid, float(val))
        elif cid == "survival_freedman_detectable_hr_lt1_k1e307":
            z_a = norm_isf(mp.mpf(str(inp["alpha"])) / 2)
            z_b = norm_isf(1 - mp.mpf(str(inp["power"])))
            s_z = z_a + z_b
            k_v = mp.mpf(str(inp["k"]))
            d_v = mp.mpf(str(inp["total_events"]))
            r_dk = mp.sqrt(d_v * k_v)
            val = (r_dk - s_z) / (r_dk + s_z * k_v)
            oracle_io.set_expected(cf, cid, float(val))
        elif cid == "reg_gamma_q_inv_1e8_1e_12":
            a_v = mp.mpf(str(inp["a"]))
            q_v = mp.mpf(str(inp["q"]))
            log_q = mp.log(q_v)
            x0 = a_v + norm_isf(q_v) * mp.sqrt(a_v)
            val = mp.findroot(lambda x: mp.log(mp.gammainc(a_v, x, mp.inf, regularized=True)) - log_q, x0, tol=mp.mpf("1e-40"))
            oracle_io.set_expected(cf, cid, float(val))
        elif cid == "nct_large_delta_1e10_df1":
            cdf_v = nct_tail(str(inp["t"]), str(inp["df"]), str(inp["delta"]), upper=False)
            oracle_io.set_expected_many(cf, cid, {"cdf": float(cdf_v), "sf": float(1 - cdf_v)})
        elif cid in ("nct_large_delta_1_6e9_df1", "nct_large_delta_1e9_df10", "nct_ultra_delta_1e20_df1"):
            val = nct_tail(str(inp["t"]), str(inp["df"]), str(inp["delta"]), upper=False)
            oracle_io.set_expected(cf, cid, float(val))
        elif cid.startswith("ncf_cdf_"):
            val = ncf_cdf(mp.mpf(inp["f"]), str(inp["df1"]), str(inp["df2"]), str(inp["lambda"]))
            oracle_io.set_expected(cf, cid, float(val))
        elif cid == "ncchi2_cdf_0_5_1_500":
            val = ncchi2_tail(str(inp["x"]), str(inp["df"]), str(inp["lambda"]), upper=False)
            oracle_io.set_expected(cf, cid, float(val))
        elif cid == "ncchi2_sf_1500_1_200":
            val = ncchi2_tail(str(inp["x"]), str(inp["df"]), str(inp["lambda"]), upper=True)
            oracle_io.set_expected(cf, cid, float(val))
        elif cid == "studentized_range_sf_5000_k3_df1_99":
            oracle_io.set_expected(cf, cid, float(studentized_range.sf(inp["q"], inp["k"], inp["df"])))
        elif cid == "subnormal_erfc_inv_and_norm_two_sided_isf":
            p_v = mp.mpf(inp["p"])
            oracle_io.set_expected_many(
                cf,
                cid,
                {
                    "erfc_inv": float(erfc_inv(p_v)),
                    "norm_two_sided_isf": float(norm_isf(p_v / 2)),
                },
            )
        elif cid == "nct_opposite_tail_2_df10_neg10":
            sf_v = nct_tail(str(inp["t"]), str(inp["df"]), str(inp["delta"]), upper=True)
            cdf_sym = nct_tail(str(-inp["t"]), str(inp["df"]), str(-inp["delta"]), upper=False)
            oracle_io.set_expected_many(cf, cid, {"sf": float(sf_v), "cdf_sym": float(cdf_sym)})
        elif cid == "nct_opposite_tail_2_df10_neg30":
            sf_v = nct_tail(str(inp["t"]), str(inp["df"]), str(inp["delta"]), upper=True)
            oracle_io.set_expected(cf, cid, float(sf_v))
        elif cid == "logit_percent_subnormal_min":
            x_v = mp.mpf(inp["x"])
            oracle_io.set_expected(cf, cid, float(mp.log(x_v / (100 - x_v))))
        elif cid == "gamma_neg_half_integers":
            oracle_io.set_expected_many(
                cf,
                cid,
                {
                    "gamma_neg173_5": float(mp.gamma(mp.mpf(str(inp["x1"])))),
                    "gamma_neg172_5": float(mp.gamma(mp.mpf(str(inp["x2"])))),
                },
            )
        elif cid == "norm_ln_sf_negative_z":
            vals = [float(norm_ln_sf(str(z))) for z in inp["zs"]]
            oracle_io.set_expected(cf, cid, vals)
        elif cid == "chi2_huge_df_1e7_7sigma":
            df_v = mp.mpf(str(inp["df"]))
            k_sig = mp.mpf(str(inp["k_sigma"]))
            sd_v = mp.sqrt(2 * df_v)
            x_lo = df_v - k_sig * sd_v
            x_hi = df_v + k_sig * sd_v
            oracle_io.set_expected_many(
                cf,
                cid,
                {
                    "cdf_lo": float(mp.gammainc(df_v / 2, 0, x_lo / 2, regularized=True)),
                    "sf_hi": float(mp.gammainc(df_v / 2, x_hi / 2, mp.inf, regularized=True)),
                },
            )
        elif cid == "studentized_range_ln_sf_60_k50_df5":
            oracle_io.set_expected(cf, cid, float(studentized_range.logsf(inp["q"], inp["k"], inp["df"])))
        elif cid == "norm_isf_deep_tail":
            vals = [float(norm_isf(str(q))) for q in inp["qs"]]
            oracle_io.set_expected(cf, cid, vals)
        elif cid == "gamma_integer_factorials":
            oracle_io.set_expected_many(
                cf,
                cid,
                {
                    "gamma_22": float(mp.gamma(mp.mpf(str(inp["n22"])))),
                    "gamma_23": float(mp.gamma(mp.mpf(str(inp["n23"])))),
                    "gamma_171": float(mp.gamma(mp.mpf(str(inp["n171"])))),
                },
            )

    oracle_io.record_versions(cf, packages=("mpmath", "numpy", "scipy"))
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
