"""Shared Python I/O helpers for CurveBook oracle case files (R28.4).

Reads a case file's `inputs` and `settings`, updates expected values at full
IEEE-754 binary64 precision (`%.17g` with explicit `{"non_finite": ...}`
encoding for `NaN`, `+Inf`, and `-Inf`), records interpreter and package
`versions`, and writes the file back leaving every other field and ordering
untouched so diffs stay minimal.
"""

from __future__ import annotations

import importlib.metadata
import json
import math
import os
import pathlib
import platform
import re
import tempfile
from typing import Any

_FLOAT_TOKEN_RE = re.compile(r'"__CB_FLOAT__:(-?(?:0|[1-9]\d*)(?:\.\d+)?(?:[eE][+-]?\d+)?)"')


def _encode_value(val: Any) -> Any:
    """Convert Python values (including floats, lists, nested matrices) into JSON-safe form.

    Finite floats are tagged temporarily so they serialize at full `%.17g` precision
    without trailing-noise drift, and non-finite floats become `{"non_finite": ...}`.
    """
    if val is None or isinstance(val, (bool, int, str)):
        return val
    if isinstance(val, float):
        if math.isnan(val):
            return {"non_finite": "NaN"}
        if math.isinf(val):
            return {"non_finite": "+Inf" if val > 0 else "-Inf"}
        # Normalise -0.0 to 0.0 and format at full 17-significant-digit precision.
        v = 0.0 if val == 0.0 else val
        return f"__CB_FLOAT__:{v:.17g}"
    if isinstance(val, (list, tuple)):
        return [_encode_value(item) for item in val]
    if isinstance(val, dict):
        return {k: _encode_value(v) for k, v in val.items()}
    # Support numpy scalars / arrays without importing numpy unconditionally.
    if hasattr(val, "tolist"):
        return _encode_value(val.tolist())
    if hasattr(val, "item"):
        return _encode_value(val.item())
    raise TypeError(f"Unsupported oracle expected value type: {type(val).__name__}")


def load_case_file(path: str | pathlib.Path) -> dict[str, Any]:
    """Load an oracle JSON case file preserving insertion order."""
    p = pathlib.Path(path)
    with p.open("r", encoding="utf-8") as fh:
        data = json.load(fh)
    if not isinstance(data, dict) or not isinstance(data.get("cases"), list):
        raise ValueError(f"{p}: invalid oracle case file (expected object with `cases` list)")
    return data


def get_case(case_file: dict[str, Any], case_id: str) -> dict[str, Any]:
    """Return the mutable case dict with `id == case_id`."""
    for case in case_file["cases"]:
        if case.get("id") == case_id:
            return case
    raise KeyError(f"Case id {case_id!r} not found")


def get_inputs(case_file: dict[str, Any], case_id: str) -> dict[str, Any]:
    """Return the `inputs` object for `case_id`."""
    return get_case(case_file, case_id).get("inputs", {})


def get_settings(case_file: dict[str, Any], case_id: str) -> dict[str, Any]:
    """Return the `settings` object for `case_id`."""
    return get_case(case_file, case_id).get("settings", {})


def set_expected(
    case_file: dict[str, Any],
    case_id: str,
    value: Any,
    assertion_name: str | None = None,
) -> None:
    """Update one expected value in-place without touching comparator, source, or other fields.

    - For single-assertion shorthand cases (`"expected"` at case level), omit `assertion_name`
      (or pass `None`).
    - For multi-assertion cases (`"assertions"` list), pass `assertion_name`.
    """
    case = get_case(case_file, case_id)
    encoded = _encode_value(value)
    if assertion_name is None:
        if "expected" in case:
            case["expected"] = encoded
            return
        if "assertions" in case and len(case["assertions"]) == 1:
            case["assertions"][0]["expected"] = encoded
            return
        raise KeyError(
            f"Case {case_id!r} has multiple assertions; pass `assertion_name` explicitly"
        )
    assertions = case.get("assertions")
    if not isinstance(assertions, list):
        raise KeyError(f"Case {case_id!r} has no `assertions` list for {assertion_name!r}")
    for entry in assertions:
        if entry.get("name") == assertion_name:
            entry["expected"] = encoded
            return
    raise KeyError(f"Assertion {assertion_name!r} not found in case {case_id!r}")


def set_expected_many(
    case_file: dict[str, Any],
    case_id: str,
    mapping: dict[str, Any],
) -> None:
    """Update multiple named assertions in `case_id` in-place."""
    for name, value in mapping.items():
        set_expected(case_file, case_id, value, assertion_name=name)


def record_versions(
    case_file: dict[str, Any],
    packages: list[str] | tuple[str, ...] = (),
    extra: dict[str, str] | None = None,
) -> dict[str, str]:
    """Record Python interpreter version and installed package versions into `case_file["versions"]`."""
    versions = dict(case_file.get("versions", {}))
    versions["python"] = platform.python_version()
    for pkg in packages:
        versions[pkg] = importlib.metadata.version(pkg)
    if extra:
        versions.update(extra)
    case_file["versions"] = dict(sorted(versions.items()))
    return case_file["versions"]


def dumps_case_file(case_file: dict[str, Any]) -> str:
    """Serialize `case_file` to deterministic 2-space-indented JSON with `%.17g` floats."""
    raw = json.dumps(case_file, indent=2, ensure_ascii=False, allow_nan=False)
    rendered = _FLOAT_TOKEN_RE.sub(r"\1", raw)
    return rendered + "\n"


def save_case_file(path: str | pathlib.Path, case_file: dict[str, Any]) -> None:
    """Write `case_file` atomically to `path` with minimal diffs."""
    p = pathlib.Path(path)
    p.parent.mkdir(parents=True, exist_ok=True)
    rendered = dumps_case_file(case_file)
    tmp_path: pathlib.Path | None = None
    try:
        with tempfile.NamedTemporaryFile(
            mode="w",
            encoding="utf-8",
            dir=p.parent,
            prefix=f".{p.name}.",
            suffix=".tmp",
            delete=False,
        ) as fh:
            tmp_path = pathlib.Path(fh.name)
            fh.write(rendered)
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp_path, p)
        tmp_path = None
    finally:
        if tmp_path is not None:
            tmp_path.unlink(missing_ok=True)
