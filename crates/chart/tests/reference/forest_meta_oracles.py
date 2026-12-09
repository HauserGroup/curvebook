# /// script
# requires-python = "==3.13.*"
# dependencies = [
#   "numpy==2.5.5",
#   "scipy==1.18.1",
#   "statsmodels==0.15.0",
# ]
# [tool.uv]
# exclude-newer = "2026-12-04"
# ///
"""Independent statsmodels fixed-effect meta-analysis oracle generator for chart forest plots.

Updates:
  - crates/chart/tests/oracles/forest_meta_oracles.json

Run via:
    uv run --script crates/chart/tests/reference/forest_meta_oracles.py
"""

from __future__ import annotations

import pathlib
import sys
import warnings

import numpy as np
import scipy
from scipy import stats
import statsmodels
from statsmodels.stats.meta_analysis import combine_effects

REPO_ROOT = pathlib.Path(__file__).resolve().parents[4]
sys.path.insert(0, str(REPO_ROOT / "crates" / "testkit" / "reference"))
import oracle_io  # noqa: E402

CASE_PATH = REPO_ROOT / "crates" / "chart" / "tests" / "oracles" / "forest_meta_oracles.json"
GENERATOR_REL = "crates/chart/tests/reference/forest_meta_oracles.py"


def main() -> None:
    cf = oracle_io.load_case_file(CASE_PATH)

    # 1. forest_pooled_fixed_effect_linear
    cid = "forest_pooled_fixed_effect_linear"
    inp = oracle_io.get_inputs(cf, cid)
    settings = oracle_io.get_settings(cf, cid)
    alpha = 1.0 - float(settings["confidence_level"])
    est = np.asarray(inp["estimates"], dtype=float)
    var = np.asarray(inp["se"], dtype=float) ** 2
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", RuntimeWarning)
        res = combine_effects(est, var, method_re="dl")
        ci_fe = res.conf_int(alpha=alpha)[0]
    oracle_io.set_expected(cf, cid, float(res.mean_effect_fe), "estimate")
    oracle_io.set_expected(cf, cid, float(ci_fe[0]), "lower")
    oracle_io.set_expected(cf, cid, float(ci_fe[1]), "upper")

    # 2. forest_pooled_fixed_effect_ratio
    cid = "forest_pooled_fixed_effect_ratio"
    inp = oracle_io.get_inputs(cf, cid)
    settings = oracle_io.get_settings(cf, cid)
    alpha = 1.0 - float(settings["confidence_level"])
    log_est = np.log(np.asarray(inp["estimates"], dtype=float))
    log_var = np.asarray(inp["log_se"], dtype=float) ** 2
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", RuntimeWarning)
        res = combine_effects(log_est, log_var, method_re="dl")
        ci_fe = res.conf_int(alpha=alpha)[0]
    oracle_io.set_expected(cf, cid, float(np.exp(res.mean_effect_fe)), "estimate")
    oracle_io.set_expected(cf, cid, float(np.exp(ci_fe[0])), "lower")
    oracle_io.set_expected(cf, cid, float(np.exp(ci_fe[1])), "upper")

    # 3. forest_raw_table_pooled_ci_label
    cid = "forest_raw_table_pooled_ci_label"
    inp = oracle_io.get_inputs(cf, cid)
    settings = oracle_io.get_settings(cf, cid)
    alpha = 1.0 - float(settings["confidence_level"])
    dec = int(settings["display_decimals"])
    est = np.asarray(inp["estimates"], dtype=float)
    var = np.asarray(inp["se"], dtype=float) ** 2
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", RuntimeWarning)
        res = combine_effects(est, var, method_re="dl")
        ci_fe = res.conf_int(alpha=alpha)[0]
    label = f"{res.mean_effect_fe:.{dec}f} [{ci_fe[0]:.{dec}f}, {ci_fe[1]:.{dec}f}]"
    oracle_io.set_expected(cf, cid, label)

    cf["generator"] = GENERATOR_REL
    cf["versions"] = {
        "python": f"{sys.version_info.major}.{sys.version_info.minor}.{sys.version_info.micro}",
        "numpy": np.__version__,
        "scipy": scipy.__version__,
        "statsmodels": statsmodels.__version__,
    }
    oracle_io.save_case_file(CASE_PATH, cf)
    print(f"Updated {CASE_PATH} (statsmodels {statsmodels.__version__})")


if __name__ == "__main__":
    main()
