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


if __name__ == "__main__":
    unittest.main()
