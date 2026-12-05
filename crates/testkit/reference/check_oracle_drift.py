# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Discover, run, and drift-check CurveBook oracle case-file generators (R28.11).

Discovers every unique `.R` and `.py` generator referenced by `"generator"` across
`crates/*/tests/oracles/*.json`, snapshots the committed JSON case files before
regeneration (or compares against `git show HEAD:<path>` in `--check-only` mode),
runs each generator, and compares every case and assertion with explicit numerical
drift tolerances.

Failure conditions:
- Missing/extra oracle JSON files, cases, or assertions
- Changed case `kind` or assertion `comparator`
- Exact-comparator mismatches, type mismatches, list-length mismatches, or
  non-finite (`NaN`/`+Inf`/`-Inf`) mismatches
- Numeric drift exceeding the explicit drift tolerance:
    abs_err > allowed_abs + allowed_rel * max(|old|, |new|)
  where `allowed_abs` and `allowed_rel` combine a floor (`atol=1e-11`, `rtol=1e-9`)
  with `0.1 * comparator_tol` for non-exact comparators (`abs`, `rel`, `approx`, `lre`).

Sub-tolerance floating-point jitter (e.g. BLAS/LAPACK or cross-platform optimizer
noise) is reported separately as informational output without failing the check.
"""

from __future__ import annotations

import argparse
import json
import math
import os
import pathlib
import subprocess
import sys
from dataclasses import dataclass, field
from typing import Any

DEFAULT_ATOL = 1e-11
DEFAULT_RTOL = 1e-9
COMPARATOR_FRACTION = 0.1


@dataclass
class FileJitter:
    perturbed_values: int = 0
    max_abs_err: float = 0.0
    max_rel_err: float = 0.0
    worst_label: str = ""

    def record(self, label: str, abs_err: float, rel_err: float) -> None:
        if abs_err == 0.0:
            return
        self.perturbed_values += 1
        if abs_err > self.max_abs_err or rel_err > self.max_rel_err:
            if rel_err >= self.max_rel_err:
                self.worst_label = label
            self.max_abs_err = max(self.max_abs_err, abs_err)
            self.max_rel_err = max(self.max_rel_err, rel_err)


@dataclass
class DriftReport:
    failures: list[str] = field(default_factory=list)
    jitter_by_file: dict[str, FileJitter] = field(default_factory=dict)
    files_checked: int = 0
    cases_checked: int = 0
    assertions_checked: int = 0


def discover_oracle_files(repo_root: pathlib.Path) -> list[pathlib.Path]:
    return sorted(repo_root.glob("crates/*/tests/oracles/*.json"))


def rel_posix(repo_root: pathlib.Path, path: pathlib.Path) -> str:
    return path.relative_to(repo_root).as_posix()


def load_json_file(path: pathlib.Path) -> dict[str, Any]:
    with path.open("r", encoding="utf-8") as fh:
        data = json.load(fh)
    if not isinstance(data, dict) or not isinstance(data.get("cases"), list):
        raise ValueError(f"{path}: expected JSON object with `cases` list")
    return data


def load_git_head_json(repo_root: pathlib.Path, rel_path: str) -> dict[str, Any] | None:
    proc = subprocess.run(
        ["git", "show", f"HEAD:{rel_path}"],
        cwd=repo_root,
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        return None
    data = json.loads(proc.stdout)
    if not isinstance(data, dict) or not isinstance(data.get("cases"), list):
        raise ValueError(f"HEAD:{rel_path}: expected JSON object with `cases` list")
    return data


def discover_generators(
    baselines: dict[str, dict[str, Any]],
) -> tuple[list[str], dict[str, list[str]]]:
    gen_to_files: dict[str, list[str]] = {}
    for rel_path, data in sorted(baselines.items()):
        gen = data.get("generator")
        if gen is None:
            continue
        if not isinstance(gen, str) or not gen.strip():
            raise ValueError(f"{rel_path}: invalid `generator` field {gen!r}")
        gen_to_files.setdefault(gen, []).append(rel_path)
    return sorted(gen_to_files.keys()), gen_to_files


def run_generators(
    repo_root: pathlib.Path,
    generators: list[str],
    r_cmd: str,
    uv_cmd: str,
) -> list[str]:
    failures: list[str] = []
    for idx, gen in enumerate(generators, start=1):
        gen_path = repo_root / gen
        if not gen_path.is_file():
            failures.append(f"generator missing on disk: {gen}")
            continue
        suffix = gen_path.suffix.lower()
        if suffix == ".r":
            cmd = [r_cmd, gen]
        elif suffix == ".py":
            cmd = [uv_cmd, "run", "--script", gen]
        else:
            failures.append(f"unsupported generator extension: {gen}")
            continue
        print(f"[{idx}/{len(generators)}] running {' '.join(cmd)}", flush=True)
        env = os.environ.copy()
        env["PYTHONDONTWRITEBYTECODE"] = "1"
        proc = subprocess.run(
            cmd,
            cwd=repo_root,
            env=env,
            capture_output=True,
            text=True,
            check=False,
        )
        if proc.returncode != 0:
            snippet = (proc.stderr or proc.stdout or "").strip()
            if len(snippet) > 1200:
                snippet = snippet[-1200:]
            failures.append(
                f"generator failed ({proc.returncode}): {gen}\n{snippet}"
            )
    return failures


def is_number(val: Any) -> bool:
    return isinstance(val, (int, float)) and not isinstance(val, bool)


def is_non_finite_tag(val: Any) -> bool:
    return (
        isinstance(val, dict)
        and set(val.keys()) == {"non_finite"}
        and isinstance(val["non_finite"], str)
    )


def drift_tolerances(
    comparator: Any,
    base_atol: float,
    base_rtol: float,
) -> tuple[bool, float, float]:
    """Return `(is_exact, allowed_abs, allowed_rel)` for a comparator dict."""
    if not isinstance(comparator, dict):
        return (True, 0.0, 0.0)
    kind = comparator.get("kind")
    if kind == "exact":
        return (True, 0.0, 0.0)
    if kind == "abs":
        tol = float(comparator.get("tol", 0.0))
        return (False, max(base_atol, COMPARATOR_FRACTION * tol), base_rtol)
    if kind == "rel":
        tol = float(comparator.get("tol", 0.0))
        return (False, base_atol, max(base_rtol, COMPARATOR_FRACTION * tol))
    if kind == "approx":
        abs_tol = float(comparator.get("abs_tol", 0.0))
        rel_tol = float(comparator.get("rel_tol", 0.0))
        return (
            False,
            max(base_atol, COMPARATOR_FRACTION * abs_tol),
            max(base_rtol, COMPARATOR_FRACTION * rel_tol),
        )
    if kind == "lre":
        min_digits = float(comparator.get("min_digits", 15.0))
        rel_tol = 10.0 ** (-min_digits)
        return (False, base_atol, max(base_rtol, COMPARATOR_FRACTION * rel_tol))
    return (True, 0.0, 0.0)


def compare_values(
    label: str,
    old: Any,
    new: Any,
    is_exact: bool,
    allowed_abs: float,
    allowed_rel: float,
    jitter: FileJitter,
    failures: list[str],
) -> None:
    if old is None or new is None:
        if old is not new:
            failures.append(f"{label}: null mismatch (old={old!r}, new={new!r})")
        return

    if isinstance(old, bool) or isinstance(new, bool):
        if type(old) is not type(new) or old != new:
            failures.append(f"{label}: bool mismatch (old={old!r}, new={new!r})")
        return

    if is_non_finite_tag(old) or is_non_finite_tag(new):
        if old != new:
            failures.append(f"{label}: non-finite mismatch (old={old!r}, new={new!r})")
        return

    if is_number(old) and is_number(new):
        old_f = float(old)
        new_f = float(new)
        if not (math.isfinite(old_f) and math.isfinite(new_f)):
            if old_f != new_f:
                failures.append(f"{label}: non-finite float mismatch (old={old_f!r}, new={new_f!r})")
            return
        if is_exact:
            if old_f != new_f:
                failures.append(f"{label}: exact numeric mismatch (old={old!r}, new={new!r})")
            return
        abs_err = abs(new_f - old_f)
        max_mag = max(abs(old_f), abs(new_f))
        rel_err = (abs_err / max_mag) if max_mag > 0.0 else 0.0
        limit = allowed_abs + allowed_rel * max_mag
        if abs_err > limit:
            failures.append(
                f"{label}: numeric drift exceeded tolerance "
                f"(old={old_f:.17g}, new={new_f:.17g}, "
                f"abs_err={abs_err:.3e}, rel_err={rel_err:.3e}, "
                f"limit={limit:.3e} [atol={allowed_abs:.3e}, rtol={allowed_rel:.3e}])"
            )
        else:
            jitter.record(label, abs_err, rel_err)
        return

    if isinstance(old, str) and isinstance(new, str):
        if old != new:
            failures.append(f"{label}: string mismatch (old={old!r}, new={new!r})")
        return

    if isinstance(old, list) and isinstance(new, list):
        if len(old) != len(new):
            failures.append(f"{label}: list length mismatch (old={len(old)}, new={len(new)})")
            return
        for idx, (o_item, n_item) in enumerate(zip(old, new)):
            compare_values(
                f"{label}[{idx}]",
                o_item,
                n_item,
                is_exact,
                allowed_abs,
                allowed_rel,
                jitter,
                failures,
            )
        return

    if isinstance(old, dict) and isinstance(new, dict):
        if set(old.keys()) != set(new.keys()):
            failures.append(
                f"{label}: object keys mismatch (old={sorted(old.keys())}, new={sorted(new.keys())})"
            )
            return
        for key in sorted(old.keys()):
            compare_values(
                f"{label}.{key}",
                old[key],
                new[key],
                is_exact,
                allowed_abs,
                allowed_rel,
                jitter,
                failures,
            )
        return

    failures.append(
        f"{label}: type mismatch (old={type(old).__name__} {old!r}, new={type(new).__name__} {new!r})"
    )


def extract_assertions(case: dict[str, Any]) -> list[tuple[str, Any, Any]]:
    """Return list of `(assertion_name, comparator, expected)` for a case."""
    if "assertions" in case:
        out: list[tuple[str, Any, Any]] = []
        for idx, entry in enumerate(case["assertions"]):
            name = entry.get("name", f"#{idx}")
            out.append((str(name), entry.get("comparator"), entry.get("expected")))
        return out
    return [("<expected>", case.get("comparator"), case.get("expected"))]


def compare_case_files(
    baselines: dict[str, dict[str, Any]],
    regenerated: dict[str, dict[str, Any]],
    base_atol: float,
    base_rtol: float,
) -> DriftReport:
    report = DriftReport()
    base_keys = set(baselines.keys())
    regen_keys = set(regenerated.keys())

    for missing in sorted(base_keys - regen_keys):
        report.failures.append(f"{missing}: oracle case file missing after regeneration")
    for extra in sorted(regen_keys - base_keys):
        report.failures.append(f"{extra}: unexpected new oracle case file after regeneration")

    for rel_path in sorted(base_keys & regen_keys):
        report.files_checked += 1
        jitter = FileJitter()
        old_doc = baselines[rel_path]
        new_doc = regenerated[rel_path]

        old_cases: dict[str, dict[str, Any]] = {}
        for c in old_doc.get("cases", []):
            cid = c.get("id")
            if cid in old_cases:
                report.failures.append(f"{rel_path}: duplicate baseline case id {cid!r}")
            old_cases[str(cid)] = c

        new_cases: dict[str, dict[str, Any]] = {}
        for c in new_doc.get("cases", []):
            cid = c.get("id")
            if cid in new_cases:
                report.failures.append(f"{rel_path}: duplicate regenerated case id {cid!r}")
            new_cases[str(cid)] = c

        for missing_id in sorted(set(old_cases) - set(new_cases)):
            report.failures.append(f"{rel_path}:{missing_id}: case missing after regeneration")
        for extra_id in sorted(set(new_cases) - set(old_cases)):
            report.failures.append(f"{rel_path}:{extra_id}: extra case added after regeneration")

        for cid in sorted(set(old_cases) & set(new_cases)):
            report.cases_checked += 1
            oc = old_cases[cid]
            nc = new_cases[cid]

            if oc.get("kind") != nc.get("kind"):
                report.failures.append(
                    f"{rel_path}:{cid}: case `kind` changed (old={oc.get('kind')!r}, new={nc.get('kind')!r})"
                )

            old_asserts = extract_assertions(oc)
            new_asserts = extract_assertions(nc)
            old_map = {name: (comp, exp) for name, comp, exp in old_asserts}
            new_map = {name: (comp, exp) for name, comp, exp in new_asserts}

            if len(old_map) != len(old_asserts):
                report.failures.append(f"{rel_path}:{cid}: duplicate assertion names in baseline")
            if len(new_map) != len(new_asserts):
                report.failures.append(f"{rel_path}:{cid}: duplicate assertion names in regenerated file")

            for missing_a in sorted(set(old_map) - set(new_map)):
                report.failures.append(f"{rel_path}:{cid}:{missing_a}: assertion missing after regeneration")
            for extra_a in sorted(set(new_map) - set(old_map)):
                report.failures.append(f"{rel_path}:{cid}:{extra_a}: extra assertion added after regeneration")

            for aname in sorted(set(old_map) & set(new_map)):
                report.assertions_checked += 1
                old_comp, old_exp = old_map[aname]
                new_comp, new_exp = new_map[aname]
                label = f"{rel_path}:{cid}:{aname}"
                if old_comp != new_comp:
                    report.failures.append(
                        f"{label}: comparator changed (old={old_comp!r}, new={new_comp!r})"
                    )
                    continue
                is_exact, allowed_abs, allowed_rel = drift_tolerances(
                    old_comp, base_atol=base_atol, base_rtol=base_rtol
                )
                compare_values(
                    label,
                    old_exp,
                    new_exp,
                    is_exact,
                    allowed_abs,
                    allowed_rel,
                    jitter,
                    report.failures,
                )

        if jitter.perturbed_values > 0:
            report.jitter_by_file[rel_path] = jitter

    return report


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Run CurveBook oracle generators and check numerical drift against committed case files."
    )
    parser.add_argument(
        "--check-only",
        action="store_true",
        help="Do not execute generators; compare current files on disk against `git show HEAD:<path>`.",
    )
    parser.add_argument(
        "--r-cmd",
        default="Rscript",
        help="Command used to run `.R` generators (default: Rscript).",
    )
    parser.add_argument(
        "--uv-cmd",
        default="uv",
        help="Command used to run `.py` generators via `<uv> run --script` (default: uv).",
    )
    parser.add_argument(
        "--atol",
        type=float,
        default=DEFAULT_ATOL,
        help=f"Floor absolute drift tolerance for non-exact comparators (default: {DEFAULT_ATOL:g}).",
    )
    parser.add_argument(
        "--rtol",
        type=float,
        default=DEFAULT_RTOL,
        help=f"Floor relative drift tolerance for non-exact comparators (default: {DEFAULT_RTOL:g}).",
    )
    parser.add_argument(
        "--restore",
        action="store_true",
        help="Restore original file bytes after checking (useful for local verification).",
    )
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    repo_root = pathlib.Path(__file__).resolve().parents[3]
    oracle_paths = discover_oracle_files(repo_root)
    if not oracle_paths:
        print("error: no oracle case files found under crates/*/tests/oracles/*.json", file=sys.stderr)
        return 1

    original_bytes: dict[str, bytes] = {}
    baselines: dict[str, dict[str, Any]] = {}

    if args.check_only:
        for p in oracle_paths:
            rel = rel_posix(repo_root, p)
            head_doc = load_git_head_json(repo_root, rel)
            if head_doc is not None:
                baselines[rel] = head_doc
    else:
        for p in oracle_paths:
            rel = rel_posix(repo_root, p)
            raw = p.read_bytes()
            original_bytes[rel] = raw
            baselines[rel] = json.loads(raw.decode("utf-8"))

    generators, _ = discover_generators(baselines)
    print(
        f"Discovered {len(oracle_paths)} oracle case files and {len(generators)} unique generators.",
        flush=True,
    )

    gen_failures: list[str] = []
    if not args.check_only:
        gen_failures = run_generators(repo_root, generators, r_cmd=args.r_cmd, uv_cmd=args.uv_cmd)

    regenerated: dict[str, dict[str, Any]] = {}
    for p in discover_oracle_files(repo_root):
        rel = rel_posix(repo_root, p)
        regenerated[rel] = load_json_file(p)

    report = compare_case_files(
        baselines,
        regenerated,
        base_atol=args.atol,
        base_rtol=args.rtol,
    )

    if args.restore and original_bytes:
        for rel, raw in original_bytes.items():
            (repo_root / rel).write_bytes(raw)

    print(
        f"\nOracle drift summary: {report.files_checked} files, "
        f"{report.cases_checked} cases, {report.assertions_checked} assertions checked."
    )
    if report.jitter_by_file:
        print("Sub-tolerance float jitter (informational, within drift tolerance):")
        for rel, jit in sorted(report.jitter_by_file.items()):
            print(
                f"  {rel}: {jit.perturbed_values} value(s), "
                f"max_abs={jit.max_abs_err:.3e}, max_rel={jit.max_rel_err:.3e} "
                f"(worst: {jit.worst_label})"
            )
    else:
        print("Sub-tolerance float jitter: none (all numeric outputs matched bit-for-bit).")

    all_failures = gen_failures + report.failures
    if all_failures:
        print(f"\nFAILED: {len(all_failures)} oracle regeneration/drift failure(s):", file=sys.stderr)
        for msg in all_failures:
            print(f"  - {msg}", file=sys.stderr)
        return 1

    print("PASSED: all oracle generators succeeded and all case files are within drift tolerance.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
