"""Regression tests for oracle drift checking and R oracle loader (CB-202, CB-204, CB-209, CB-210)."""

from __future__ import annotations

import copy
import io
import json
import pathlib
import shutil
import subprocess
import sys
import tempfile
import unittest
from contextlib import redirect_stdout

REF_DIR = pathlib.Path(__file__).resolve().parent
REPO_ROOT = REF_DIR.parents[2]
sys.path.insert(0, str(REF_DIR))

import check_oracle_drift as drift  # noqa: E402


def _make_doc(
    case_id: str = "case_1",
    x_val: float = 1.0,
    setting_val: str = "default",
    expected: float = 42.0,
    comparator: dict | None = None,
) -> dict:
    if comparator is None:
        comparator = {"kind": "abs", "tol": 1e-12}
    return {
        "schema_version": 1,
        "generator": "crates/stats/tests/reference/example.R",
        "cases": [
            {
                "id": case_id,
                "kind": "tool",
                "source": "synthetic",
                "inputs": {"x": [x_val, 2.0]},
                "settings": {"mode": setting_val},
                "assertions": [
                    {
                        "name": "estimate",
                        "expected": expected,
                        "comparator": comparator,
                    }
                ],
            }
        ],
    }


class TestOracleDrift(unittest.TestCase):
    def test_cb202_check_only_detects_deleted_head_fixture_and_reports_skipped_generators(self) -> None:
        with tempfile.TemporaryDirectory(prefix="cb202-") as tmp:
            repo = pathlib.Path(tmp)
            env = {
                "GIT_AUTHOR_NAME": "Test",
                "GIT_AUTHOR_EMAIL": "test@example.com",
                "GIT_COMMITTER_NAME": "Test",
                "GIT_COMMITTER_EMAIL": "test@example.com",
                "PATH": subprocess.os.environ.get("PATH", ""),
            }

            def git(*args: str) -> None:
                res = subprocess.run(
                    ["git", *args],
                    cwd=repo,
                    env=env,
                    capture_output=True,
                    text=True,
                    check=False,
                )
                self.assertEqual(res.returncode, 0, f"git {args} failed: {res.stderr}")

            git("init", "-b", "main")
            oracle_dir = repo / "crates" / "demo" / "tests" / "oracles"
            oracle_dir.mkdir(parents=True)
            f1 = oracle_dir / "one.json"
            f2 = oracle_dir / "two.json"
            f1.write_text(json.dumps(_make_doc("c1")), encoding="utf-8")
            f2.write_text(json.dumps(_make_doc("c2")), encoding="utf-8")
            git("add", ".")
            git("commit", "-m", "add two oracle fixtures")

            # Clean check-only run passes and explicitly reports generators were skipped.
            buf = io.StringIO()
            with redirect_stdout(buf):
                rc = drift.main(["--check-only"], repo_root=repo)
            self.assertEqual(rc, 0, buf.getvalue())
            self.assertIn("generators skipped", buf.getvalue())
            self.assertNotIn("generators succeeded", buf.getvalue())

            # Deleting one tracked file on disk must fail check-only mode.
            f2.unlink()
            buf = io.StringIO()
            err = io.StringIO()
            with redirect_stdout(buf):
                old_stderr = sys.stderr
                sys.stderr = err
                try:
                    rc = drift.main(["--check-only"], repo_root=repo)
                finally:
                    sys.stderr = old_stderr
            self.assertEqual(rc, 1, "check-only must fail when a HEAD fixture is deleted")
            self.assertIn("crates/demo/tests/oracles/two.json", err.getvalue())

    def test_cb204_changed_inputs_or_settings_fail_even_when_expected_unchanged(self) -> None:
        base = {"crates/demo/tests/oracles/a.json": _make_doc(x_val=1.0, setting_val="a")}
        changed_input = {"crates/demo/tests/oracles/a.json": _make_doc(x_val=99.0, setting_val="a")}
        report = drift.compare_case_files(base, changed_input, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL)
        self.assertTrue(
            any(":inputs.x[0]" in f for f in report.failures),
            f"expected input change failure, got: {report.failures}",
        )

        changed_settings = {"crates/demo/tests/oracles/a.json": _make_doc(x_val=1.0, setting_val="b")}
        report2 = drift.compare_case_files(base, changed_settings, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL)
        self.assertTrue(
            any(":settings.mode" in f for f in report2.failures),
            f"expected settings change failure, got: {report2.failures}",
        )

    def test_cb209_one_ulp_comparator_rounding_passes_and_real_change_still_checks_expected(self) -> None:
        # 1-ULP rounding on tolerance metadata (1e-12 -> 1.0000000000000002e-12) must pass.
        base = {"crates/demo/tests/oracles/a.json": _make_doc(comparator={"kind": "abs", "tol": 1e-12})}
        one_ulp = {
            "crates/demo/tests/oracles/a.json": _make_doc(
                comparator={"kind": "abs", "tol": 1.0000000000000002e-12}
            )
        }
        report = drift.compare_case_files(base, one_ulp, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL)
        self.assertEqual(report.failures, [], f"1-ULP tolerance rounding should pass: {report.failures}")

        # Real comparator change must fail AND still evaluate expected-value drift using committed tolerance.
        real_change = copy.deepcopy(base)
        real_change["crates/demo/tests/oracles/a.json"]["cases"][0]["assertions"][0]["comparator"] = {
            "kind": "abs",
            "tol": 1e-6,
        }
        real_change["crates/demo/tests/oracles/a.json"]["cases"][0]["assertions"][0]["expected"] = 999.0
        report2 = drift.compare_case_files(base, real_change, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL)
        self.assertTrue(
            any("comparator changed" in f for f in report2.failures),
            f"expected comparator change failure: {report2.failures}",
        )
        self.assertTrue(
            any("numeric drift exceeded tolerance" in f for f in report2.failures),
            f"expected-value drift must still be checked when committed comparator is valid: {report2.failures}",
        )

    def test_cb210_base_r_parser_preserves_null_slots_and_matches_jsonlite(self) -> None:
        rscript = shutil.which("Rscript")
        if rscript is None:
            self.skipTest("Rscript not installed")
        oracle_io_r = REF_DIR / "oracle_io.R"
        cox_fixture = REPO_ROOT / "crates" / "stats" / "tests" / "oracles" / "survival_and_cox_r452.json"
        r_code = r"""
args <- commandArgs(trailingOnly = TRUE)
source(args[[1]])
cox_path <- args[[2]]

# 1. Synthetic array and object containing explicit JSON nulls.
sample_json <- '{"arr": [1, null, 3, null, 5], "obj": {"a": 1, "b": null, "c": "ok"}}'
parsed <- .oracle_parse_json(sample_json)
stopifnot(length(parsed$arr) == 5L)
stopifnot(is.null(parsed$arr[[2L]]))
stopifnot(is.null(parsed$arr[[4L]]))
stopifnot(identical(parsed$arr[[5L]], 5L))
stopifnot(identical(names(parsed$obj), c("a", "b", "c")))
stopifnot(is.null(parsed$obj[["b"]]))

# 2. Verify agreement with jsonlite (when installed) on both synthetic and Cox fixture.
if (requireNamespace("jsonlite", quietly = TRUE)) {
  jl <- jsonlite::fromJSON(sample_json, simplifyVector = FALSE)
  stopifnot(identical(parsed$arr, jl$arr))
  stopifnot(identical(parsed$obj, jl$obj))
}

if (file.exists(cox_path)) {
  txt <- paste(readLines(cox_path, warn = FALSE, encoding = "UTF-8"), collapse = "\n")
  cf_base <- .oracle_parse_json(txt)
  case_base <- oracle_get_case(cf_base, "cox_complete_case_droplevels_efron")
  stopifnot(length(case_base$inputs$time) == 12L)
  stopifnot(length(case_base$inputs$x) == 12L)
  if (requireNamespace("jsonlite", quietly = TRUE)) {
    cf_jl <- jsonlite::fromJSON(cox_path, simplifyVector = FALSE)
    case_jl <- oracle_get_case(cf_jl, "cox_complete_case_droplevels_efron")
    stopifnot(length(case_base$inputs$x) == length(case_jl$inputs$x))
    stopifnot(identical(vapply(case_base$inputs$x, is.null, logical(1L)),
                        vapply(case_jl$inputs$x, is.null, logical(1L))))
  }
}
"""
        res = subprocess.run(
            [rscript, "-e", r_code, str(oracle_io_r), str(cox_fixture)],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(res.returncode, 0, f"Rscript failed:\nSTDOUT:\n{res.stdout}\nSTDERR:\n{res.stderr}")

    def test_cb412_unwritten_target_file_fails_closed(self) -> None:
        with tempfile.TemporaryDirectory(prefix="cb412-") as tmp:
            repo = pathlib.Path(tmp)
            oracle_dir = repo / "crates" / "demo" / "tests" / "oracles"
            ref_dir = repo / "crates" / "demo" / "tests" / "reference"
            oracle_dir.mkdir(parents=True)
            ref_dir.mkdir(parents=True)
            gen_rel = "crates/demo/tests/reference/noop.py"
            (repo / gen_rel).write_text("print('stdout only')\n", encoding="utf-8")
            doc = _make_doc("c1")
            doc["generator"] = gen_rel
            target_rel = "crates/demo/tests/oracles/one.json"
            (repo / target_rel).write_text(json.dumps(doc), encoding="utf-8")

            # Use python3 directly via a tiny wrapper script in place of uv.
            fake_uv = repo / "fake_uv.sh"
            fake_uv.write_text("#!/bin/sh\nexec python3 \"$3\"\n", encoding="utf-8")
            fake_uv.chmod(0o755)

            failures = drift.run_generators(
                repo,
                [gen_rel],
                gen_to_files={gen_rel: [target_rel]},
                r_cmd="Rscript",
                uv_cmd=str(fake_uv),
            )
            self.assertTrue(
                any("did not write declared target file" in f and target_rel in f for f in failures),
                f"expected unwritten target failure, got: {failures}",
            )

    def test_ulp_non_finite_lre_validation_and_64bit_int_drift(self) -> None:
        # (a) Valid `ulp` and `non_finite` comparators are accepted; invalid forms are rejected.
        self.assertTrue(drift.is_valid_comparator({"kind": "non_finite"}))
        self.assertFalse(drift.is_valid_comparator({"kind": "non_finite", "extra": 1}))
        self.assertTrue(drift.is_valid_comparator({"kind": "ulp", "max_ulps": 0}))
        self.assertTrue(drift.is_valid_comparator({"kind": "ulp", "max_ulps": 4}))
        self.assertTrue(drift.is_valid_comparator({"kind": "ulp", "max_ulps": (1 << 64) - 1}))
        for bad_ulp in [
            {"kind": "ulp"},
            {"kind": "ulp", "max_ulps": -1},
            {"kind": "ulp", "max_ulps": True},
            {"kind": "ulp", "max_ulps": 1.5},
            {"kind": "ulp", "max_ulps": 1 << 64},
            {"kind": "ulp", "max_ulps": 2, "extra": 0},
        ]:
            self.assertFalse(drift.is_valid_comparator(bad_ulp), f"expected invalid ulp comparator: {bad_ulp!r}")

        self.assertEqual(drift.drift_tolerances({"kind": "non_finite"}, 1e-11, 1e-9), (True, 0.0, 0.0))
        self.assertEqual(drift.drift_tolerances({"kind": "ulp", "max_ulps": 0}, 1e-11, 1e-9), (True, 0.0, 0.0))
        is_exact, atol, rtol = drift.drift_tolerances({"kind": "ulp", "max_ulps": 4}, 1e-11, 1e-9)
        self.assertFalse(is_exact)
        self.assertEqual(atol, 0.0)
        self.assertEqual(rtol, 1e-9)

        # End-to-end compare_case_files with `non_finite` and `ulp` comparators.
        nf_base = {
            "crates/demo/tests/oracles/nf.json": _make_doc(
                expected={"non_finite": "NaN"},
                comparator={"kind": "non_finite"},
            )
        }
        nf_same = copy.deepcopy(nf_base)
        self.assertEqual(
            drift.compare_case_files(nf_base, nf_same, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL).failures,
            [],
        )
        nf_changed = {
            "crates/demo/tests/oracles/nf.json": _make_doc(
                expected={"non_finite": "+Inf"},
                comparator={"kind": "non_finite"},
            )
        }
        nf_report = drift.compare_case_files(nf_base, nf_changed, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL)
        self.assertTrue(
            any("non-finite mismatch" in f for f in nf_report.failures),
            f"expected non-finite mismatch, got: {nf_report.failures}",
        )

        ulp_base = {
            "crates/demo/tests/oracles/u.json": _make_doc(
                expected=1.0,
                comparator={"kind": "ulp", "max_ulps": 2},
            )
        }
        ulp_same = copy.deepcopy(ulp_base)
        self.assertEqual(
            drift.compare_case_files(ulp_base, ulp_same, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL).failures,
            [],
        )

        # (b) `lre` requires finite min_digits >= 0.0.
        self.assertTrue(drift.is_valid_comparator({"kind": "lre", "min_digits": 0.0}))
        self.assertTrue(drift.is_valid_comparator({"kind": "lre", "min_digits": 12.5}))
        for bad_lre in [
            {"kind": "lre", "min_digits": -0.1},
            {"kind": "lre", "min_digits": -5},
            {"kind": "lre", "min_digits": float("nan")},
            {"kind": "lre", "min_digits": float("inf")},
            {"kind": "lre", "min_digits": True},
        ]:
            self.assertFalse(drift.is_valid_comparator(bad_lre), f"expected invalid lre comparator: {bad_lre!r}")

        bad_lre_doc = {
            "crates/demo/tests/oracles/lre.json": _make_doc(
                expected=1.0,
                comparator={"kind": "lre", "min_digits": -2.0},
            )
        }
        bad_lre_report = drift.compare_case_files(
            bad_lre_doc, copy.deepcopy(bad_lre_doc), drift.DEFAULT_ATOL, drift.DEFAULT_RTOL
        )
        self.assertTrue(
            any("invalid committed comparator" in f for f in bad_lre_report.failures),
            f"expected invalid comparator failure for negative lre min_digits, got: {bad_lre_report.failures}",
        )

        # (c) Exact 64-bit integer drift beyond 2**53 must be detected before float() conversion.
        for big_a, big_b in [
            (1 << 53, (1 << 53) + 1),
            ((1 << 54) + 1, (1 << 54) + 2),
        ]:
            self.assertEqual(float(big_a), float(big_b))  # confirm float() loses precision here
            int_base = {
                "crates/demo/tests/oracles/i64.json": _make_doc(
                    expected=big_a,
                    comparator={"kind": "exact"},
                )
            }
            int_same = copy.deepcopy(int_base)
            self.assertEqual(
                drift.compare_case_files(int_base, int_same, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL).failures,
                [],
            )
            int_drift = {
                "crates/demo/tests/oracles/i64.json": _make_doc(
                    expected=big_b,
                    comparator={"kind": "exact"},
                )
            }
            int_report = drift.compare_case_files(int_base, int_drift, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL)
            self.assertTrue(
                any("exact numeric mismatch" in f for f in int_report.failures),
                f"expected 64-bit exact int drift failure for {big_a} vs {big_b}, got: {int_report.failures}",
            )
        # Booleans must never be treated as ints (isinstance(True, int) is True in Python).
        bool_vs_int_failures: list[str] = []
        drift.compare_values("flag", True, 1, True, 0.0, 0.0, drift.FileJitter(), bool_vs_int_failures)
        self.assertTrue(
            any("bool mismatch" in f for f in bool_vs_int_failures),
            f"expected bool mismatch for True vs 1, got: {bool_vs_int_failures}",
        )

    def test_base_r_parser_decodes_unicode_surrogates_and_bf_escapes(self) -> None:
        rscript = shutil.which("Rscript")
        if rscript is None:
            self.skipTest("Rscript not installed")
        oracle_io_r = REF_DIR / "oracle_io.R"
        sample_json = r'{"bmp": "caf\u00e9 \u03b1\u2264\u03b2", "surrogate": "\uD83D\uDE00\uD835\uDC00", "ctrl": "a\bb\fc"}'
        bad_cases = [
            r'"\u123"',
            r'"\u12ZZ"',
            r'"\uD83D"',
            r'"\uD83Dabc"',
            r'"\uD83D\u0041"',
            r'"\uDE00"',
        ]
        r_code = r"""
args <- commandArgs(trailingOnly = TRUE)
source(args[[1]])
sample_json <- args[[2]]
bad_cases <- args[-(1:2)]

# Confirm raw JSON escape sequences reached R undecoded.
bs <- intToUtf8(92L)
stopifnot(grepl(paste0(bs, "u00e9"), sample_json, fixed = TRUE))
stopifnot(grepl(paste0(bs, "uD83D", bs, "uDE00"), sample_json, fixed = TRUE))
stopifnot(grepl(paste0(bs, "b"), sample_json, fixed = TRUE))
stopifnot(grepl(paste0(bs, "f"), sample_json, fixed = TRUE))

# 1. Valid BMP \uXXXX, UTF-16 surrogate pairs, and \b / \f escapes.
parsed <- .oracle_parse_json(sample_json)
expected_bmp <- paste0("caf", intToUtf8(0x00E9L), " ", intToUtf8(0x03B1L), intToUtf8(0x2264L), intToUtf8(0x03B2L))
expected_surrogate <- paste0(intToUtf8(0x1F600L), intToUtf8(0x1D400L))
stopifnot(identical(parsed$bmp, expected_bmp))
stopifnot(identical(parsed$surrogate, expected_surrogate))
stopifnot(identical(parsed$ctrl, paste0("a", intToUtf8(8L), "b", intToUtf8(12L), "c")))

if (requireNamespace("jsonlite", quietly = TRUE)) {
  jl <- jsonlite::fromJSON(sample_json, simplifyVector = FALSE)
  stopifnot(identical(parsed$bmp, jl$bmp))
  stopifnot(identical(parsed$surrogate, jl$surrogate))
  stopifnot(identical(parsed$ctrl, jl$ctrl))
}

# 2. Malformed hex and unpaired/invalid surrogates must fail cleanly.
for (bad in bad_cases) {
  errored <- tryCatch({
    .oracle_parse_json(bad)
    FALSE
  }, error = function(e) TRUE)
  stopifnot(errored)
}
"""
        res = subprocess.run(
            [rscript, "-e", r_code, str(oracle_io_r), sample_json, *bad_cases],
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(res.returncode, 0, f"Rscript check failed:\nSTDOUT:\n{res.stdout}\nSTDERR:\n{res.stderr}")

    def test_cb1953_relative_drift_detects_sub_1e11_changes_and_zero_collapse(self) -> None:
        # Pure relative comparators must not inherit a 1e-11 absolute floor for nonzero values.
        for comp in [
            {"kind": "rel", "tol": 1e-6},
            {"kind": "lre", "min_digits": 6.0},
            {"kind": "ulp", "max_ulps": 4},
            {"kind": "approx", "abs_tol": 0.0, "rel_tol": 1e-6},
        ]:
            is_exact, atol, _ = drift.drift_tolerances(comp, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL)
            self.assertFalse(is_exact)
            self.assertEqual(atol, 0.0, f"expected zero atol for {comp!r}")

            base = {"crates/demo/tests/oracles/tail.json": _make_doc(expected=8.2e-25, comparator=comp)}
            collapsed = {"crates/demo/tests/oracles/tail.json": _make_doc(expected=0.0, comparator=comp)}
            rep_zero = drift.compare_case_files(base, collapsed, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL)
            self.assertTrue(
                any("numeric drift exceeded tolerance" in f for f in rep_zero.failures),
                f"{comp!r}: 8.2e-25 -> 0.0 must fail drift check, got {rep_zero.failures}",
            )

            shifted = {"crates/demo/tests/oracles/tail.json": _make_doc(expected=8.5e-25, comparator=comp)}
            rep_shift = drift.compare_case_files(base, shifted, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL)
            self.assertTrue(
                any("numeric drift exceeded tolerance" in f for f in rep_shift.failures),
                f"{comp!r}: 8.2e-25 -> 8.5e-25 must fail drift check, got {rep_shift.failures}",
            )

            # Exact 0.0 still permits tiny zero-noise within base_atol.
            zero_base = {"crates/demo/tests/oracles/zero.json": _make_doc(expected=0.0, comparator=comp)}
            zero_tiny = {"crates/demo/tests/oracles/zero.json": _make_doc(expected=1e-15, comparator=comp)}
            rep_zero_ok = drift.compare_case_files(zero_base, zero_tiny, drift.DEFAULT_ATOL, drift.DEFAULT_RTOL)
            self.assertEqual(rep_zero_ok.failures, [], f"{comp!r}: 0.0 -> 1e-15 should pass: {rep_zero_ok.failures}")

    def test_cb1954_unwritten_case_in_inplace_generator_fails_closed(self) -> None:
        with tempfile.TemporaryDirectory(prefix="cb1954-") as tmp:
            repo = pathlib.Path(tmp)
            oracle_dir = repo / "crates" / "demo" / "tests" / "oracles"
            ref_dir = repo / "crates" / "demo" / "tests" / "reference"
            oracle_dir.mkdir(parents=True)
            ref_dir.mkdir(parents=True)
            gen_rel = "crates/demo/tests/reference/partial.py"
            target_rel = "crates/demo/tests/oracles/two_cases.json"
            doc = _make_doc("written_case", expected=1.5)
            doc["generator"] = gen_rel
            doc["cases"].append(
                {
                    "id": "forgotten_case",
                    "kind": "tool",
                    "source": "synthetic",
                    "inputs": {},
                    "settings": {},
                    "assertions": [
                        {
                            "name": "stale_metric",
                            "expected": 9.25,
                            "comparator": {"kind": "abs", "tol": 1e-12},
                        }
                    ],
                }
            )
            (repo / target_rel).write_text(json.dumps(doc, indent=2) + "\n", encoding="utf-8")

            # Generator rewrites the file in place, updating ONLY `written_case`.
            (repo / gen_rel).write_text(
                "import json, pathlib\n"
                f"p = pathlib.Path({target_rel!r})\n"
                "d = json.loads(p.read_text(encoding='utf-8'))\n"
                "d['cases'][0]['assertions'][0]['expected'] = 1.5\n"
                "p.write_text(json.dumps(d, indent=2) + '\\n', encoding='utf-8')\n",
                encoding="utf-8",
            )
            fake_uv = repo / "fake_uv.sh"
            fake_uv.write_text('#!/bin/sh\nexec python3 "$3"\n', encoding="utf-8")
            fake_uv.chmod(0o755)

            failures = drift.run_generators(
                repo,
                [gen_rel],
                gen_to_files={gen_rel: [target_rel]},
                r_cmd="Rscript",
                uv_cmd=str(fake_uv),
            )
            self.assertTrue(
                any("forgotten_case:stale_metric" in f and "was not written by generator" in f for f in failures),
                f"expected unwritten assertion failure, got: {failures}",
            )
            # Original expected value must be restored cleanly (no sentinel left on disk).
            after = json.loads((repo / target_rel).read_text(encoding="utf-8"))
            self.assertEqual(after["cases"][1]["assertions"][0]["expected"], 9.25)


if __name__ == "__main__":
    unittest.main()
