#!/usr/bin/env python3
"""Fetch or rebuild the Zenodo .pzfx / .prism interop corpus, provenance.tsv, and classification.tsv.

Usage:
  # Verify existing corpus and TSVs byte-for-byte without modifying anything:
  python3 tools/interop-corpus/scripts/fetch_corpus.py --verify-only

  # Rebuild provenance.tsv and classification.tsv from cached files on disk:
  python3 tools/interop-corpus/scripts/fetch_corpus.py --offline

  # Download missing files listed in zenodo_manifest.tsv and write TSVs:
  python3 tools/interop-corpus/scripts/fetch_corpus.py

  # Refresh zenodo_manifest.tsv from the public Zenodo REST API first, then fetch:
  python3 tools/interop-corpus/scripts/fetch_corpus.py --discover
"""

from __future__ import annotations

import argparse
import csv
import hashlib
import io
import json
import os
import pathlib
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

ALLOWED_SUFFIXES: tuple[str, ...] = (".pzfx", ".prism")
ALLOWED_EXTS: tuple[str, ...] = tuple(s.lstrip(".") for s in ALLOWED_SUFFIXES)
ARCHIVE_EXT: str = ALLOWED_SUFFIXES[1].lstrip(".")

LICENCE_MAP: dict[str, str] = {
    "cc-by-4.0": "CC-BY-4.0",
    "cc-zero": "CC0-1.0",
}

SAFE_NAME_RE = re.compile(r"[^\w .\-+&(),\[\]]")
DEFAULT_DIR_RE = re.compile(r'const\s+DEFAULT_CORPUS_DIR\s*:\s*&str\s*=\s*"([^"]+)"')

ZENODO_API = "https://zenodo.org/api/records"
ZENODO_AUTH_HOSTS = frozenset({"zenodo.org", "www.zenodo.org"})
CORPUS_ENV_VAR = "CURVEBOOK_EXTERNAL_INTEROP_CORPUS"
USER_AGENT = "curvebook-interop-corpus-fetch/1.0"
MAX_CORPUS_FILE_BYTES = 256 * 1024 * 1024
CHUNK_BYTES = 1 << 20
HTTP_RETRY_CODES = frozenset({429, 500, 502, 503, 504})


def workspace_root_from_script(script_path: pathlib.Path | None = None) -> pathlib.Path:
    """Resolve the repository root from tools/interop-corpus/scripts/fetch_corpus.py."""
    here = (script_path or pathlib.Path(__file__)).resolve()
    return here.parents[3]


def resolve_default_corpus_dir(repo_root: pathlib.Path) -> pathlib.Path:
    """Resolve the default local corpus directory from env or tools/interop-corpus/src/lib.rs."""
    env_val = os.environ.get(CORPUS_ENV_VAR, "").strip()
    if env_val:
        p = pathlib.Path(env_val)
        return p if p.is_absolute() else (repo_root / p)

    lib_rs = repo_root / "tools" / "interop-corpus" / "src" / "lib.rs"
    if lib_rs.is_file():
        match = DEFAULT_DIR_RE.search(lib_rs.read_text(encoding="utf-8"))
        if match:
            return repo_root / match.group(1)

    raise RuntimeError(
        f"could not determine default corpus directory; pass --corpus-dir or set {CORPUS_ENV_VAR}"
    )


def sanitize_filename(name: str) -> str:
    """Sanitize a Zenodo filename while preserving Unicode word chars and safe punctuation."""
    safe = SAFE_NAME_RE.sub("_", name)
    if not safe or safe in (".", "..") or "/" in safe or "\\" in safe or "\x00" in safe:
        raise ValueError(f"unsafe filename after sanitization: {name!r}")
    return safe


def build_relative_path(record: str, ext: str, filename: str) -> str:
    """Validate manifest fields and construct the corpus-relative path."""
    if not record.isdigit():
        raise ValueError(f"invalid Zenodo record id: {record!r}")
    if ext not in ALLOWED_EXTS:
        raise ValueError(f"unsupported extension {ext!r}; expected one of {ALLOWED_EXTS}")
    safe_name = sanitize_filename(filename)
    return f"zenodo/{record}/{ext}/{safe_name}"


def validate_https_url(url: str) -> None:
    parsed = urllib.parse.urlparse(url)
    if parsed.scheme != "https" or not parsed.netloc:
        raise ValueError(f"refusing non-HTTPS download URL: {url!r}")


def is_zenodo_auth_host(url: str) -> bool:
    host = (urllib.parse.urlparse(url).hostname or "").lower()
    return host in ZENODO_AUTH_HOSTS


class SafeHttpsRedirectHandler(urllib.request.HTTPRedirectHandler):
    """Require HTTPS on every redirect target and strip Authorization on cross-host redirects."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        validate_https_url(newurl)
        new_req = super().redirect_request(req, fp, code, msg, headers, newurl)
        if new_req is None:
            return None
        old_host = (urllib.parse.urlparse(req.full_url).hostname or "").lower()
        new_host = (urllib.parse.urlparse(new_req.full_url).hostname or "").lower()
        if old_host != new_host or new_host not in ZENODO_AUTH_HOSTS:
            for hdr_name in list(new_req.headers):
                if hdr_name.lower() == "authorization":
                    del new_req.headers[hdr_name]
            for hdr_name in list(new_req.unredirected_hdrs):
                if hdr_name.lower() == "authorization":
                    del new_req.unredirected_hdrs[hdr_name]
        return new_req


def _build_http_opener() -> urllib.request.OpenerDirector:
    return urllib.request.build_opener(SafeHttpsRedirectHandler())


def _urlopen_safe(req: urllib.request.Request, *, timeout: float):
    # Tests may patch urllib.request.urlopen directly; delegate via safe opener when unpatched.
    if urllib.request.urlopen.__module__ == "urllib.request":
        return _build_http_opener().open(req, timeout=timeout)
    return urllib.request.urlopen(req, timeout=timeout)


def classify_magic(ext: str, head: bytes) -> str:
    """Classify the container format from the leading file bytes."""
    if head.startswith(b"PK\x03\x04"):
        return "zip"
    if head.startswith(b"PCFFGRA4"):
        return "legacy-binary-PCFFGRA4"
    if head.startswith(b"PCFF"):
        return "legacy-binary-PCFF"
    if head.lstrip().startswith(b"<?xml"):
        return "xml"
    if ext == ARCHIVE_EXT and head.lstrip().startswith((b"dtmc", b"mdp", b"ctmc", b"pta")):
        return "model-checker-dtmc (not a graph project)"
    return "other"


def retry_delay(attempt: int, exc: Exception) -> float:
    if isinstance(exc, urllib.error.HTTPError):
        retry_after = exc.headers.get("Retry-After") if exc.headers else None
        if retry_after and retry_after.isdigit():
            return min(float(retry_after), 60.0)
    return float(min(2 ** (attempt + 1), 30))


def http_get_json(url: str, token: str | None = None, max_attempts: int = 5) -> dict:
    validate_https_url(url)
    headers = {"User-Agent": USER_AGENT, "Accept": "application/json"}
    if token and is_zenodo_auth_host(url):
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(url, headers=headers)
    for attempt in range(max_attempts):
        try:
            with _urlopen_safe(req, timeout=60) as resp:
                return json.loads(resp.read().decode("utf-8"))
        except (urllib.error.HTTPError, urllib.error.URLError, TimeoutError) as exc:
            if isinstance(exc, urllib.error.HTTPError) and exc.code not in HTTP_RETRY_CODES:
                raise
            if attempt + 1 >= max_attempts:
                raise
            time.sleep(retry_delay(attempt, exc))
    raise RuntimeError(f"failed to fetch JSON from {url}")


def extract_manifest_rows_from_hits(hits: list[dict]) -> dict[tuple[int, str], dict[str, str]]:
    """Extract normalized zenodo_manifest.tsv rows from a page of Zenodo API record hits."""
    rows: dict[tuple[int, str], dict[str, str]] = {}
    for rec in hits:
        rec_id = int(rec["id"])
        meta = rec.get("metadata") or {}
        lic = (meta.get("license") or {}).get("id") or "?"
        published = meta.get("publication_date") or ""
        doi = rec.get("doi") or meta.get("doi") or ""
        for fobj in rec.get("files") or []:
            key = fobj.get("key") or ""
            suffix = pathlib.Path(key).suffix.lower()
            if suffix not in ALLOWED_SUFFIXES:
                continue
            ext = suffix.lstrip(".")
            url = (fobj.get("links") or {}).get("self") or ""
            if not url:
                encoded = urllib.parse.quote(key, safe="/&+(),[]-._")
                url = f"{ZENODO_API}/{rec_id}/files/{encoded}/content"
            rows[(rec_id, key)] = {
                "record": str(rec_id),
                "file": key,
                "ext": ext,
                "licence": lic,
                "bytes": str(fobj.get("size", "")),
                "checksum": str(fobj.get("checksum") or ""),
                "published": published,
                "doi": doi,
                "url": url,
            }
    return rows


def atomic_write_bytes(target: pathlib.Path, payload: bytes) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    tmp = target.with_name(target.name + ".part")
    try:
        with tmp.open("wb") as fh:
            fh.write(payload)
            fh.flush()
            os.fsync(fh.fileno())
        os.replace(tmp, target)
    except BaseException:
        tmp.unlink(missing_ok=True)
        raise


def discover_zenodo_manifest(out_path: pathlib.Path, token: str | None = None) -> int:
    """Query the public Zenodo REST API for records containing .pzfx or .prism files."""
    seen: dict[tuple[int, str], dict[str, str]] = {}
    for ext in ALLOWED_EXTS:
        page = 1
        while True:
            params = urllib.parse.urlencode(
                {"q": f"files.type:{ext}", "size": 100, "page": page, "sort": "mostrecent"}
            )
            data = http_get_json(f"{ZENODO_API}?{params}", token=token)
            hits = (data.get("hits") or {}).get("hits") or []
            if not hits:
                break
            seen.update(extract_manifest_rows_from_hits(hits))
            if not (data.get("links") or {}).get("next"):
                break
            page += 1

    ordered = [seen[k] for k in sorted(seen)]
    buf = io.StringIO()
    writer = csv.DictWriter(
        buf,
        fieldnames=["record", "file", "ext", "licence", "bytes", "checksum", "published", "doi", "url"],
        delimiter="\t",
        lineterminator="\n",
    )
    writer.writeheader()
    writer.writerows(ordered)
    atomic_write_bytes(out_path, buf.getvalue().encode("utf-8"))
    return len(ordered)


def resolve_confined_dest(corpus_root: pathlib.Path, rel_path: str) -> pathlib.Path:
    """Resolve rel_path inside corpus_root, rejecting escapes and symlinks."""
    dest = corpus_root / rel_path
    if dest.is_symlink():
        raise ValueError(f"refusing symlink destination: {dest}")
    resolved_root = corpus_root.resolve()
    resolved_parent = dest.parent.resolve()
    if resolved_parent != resolved_root and resolved_root not in resolved_parent.parents:
        raise ValueError(f"path escapes corpus root: {rel_path!r}")
    return dest


def _parse_expected_checksum(raw: str | None) -> tuple[str, str] | None:
    text = (raw or "").strip()
    if not text:
        return None
    if ":" not in text:
        raise ValueError(f"malformed checksum (expected alg:hex): {text!r}")
    alg, hex_val = text.split(":", 1)
    alg = alg.strip().lower()
    hex_val = hex_val.strip().lower()
    if alg not in ("md5", "sha256") or not re.fullmatch(r"[0-9a-f]+", hex_val):
        raise ValueError(f"unsupported or malformed checksum: {text!r}")
    return alg, hex_val


def download_file(
    url: str,
    dest: pathlib.Path,
    token: str | None = None,
    max_attempts: int = 5,
    expected_bytes: int | None = None,
    expected_checksum: str | None = None,
) -> None:
    validate_https_url(url)
    parsed_checksum = _parse_expected_checksum(expected_checksum)
    dest.parent.mkdir(parents=True, exist_ok=True)
    tmp = dest.with_name(dest.name + ".part")
    headers = {"User-Agent": USER_AGENT}
    if token and is_zenodo_auth_host(url):
        headers["Authorization"] = f"Bearer {token}"
    req = urllib.request.Request(url, headers=headers)
    for attempt in range(max_attempts):
        try:
            written = 0
            hasher = hashlib.new(parsed_checksum[0]) if parsed_checksum else None
            with _urlopen_safe(req, timeout=120) as resp, tmp.open("wb") as out:
                raw_cl = resp.headers.get("Content-Length") if resp.headers else None
                content_length = int(raw_cl.strip()) if raw_cl and raw_cl.strip().isdigit() else None
                if expected_bytes is not None and content_length is not None and content_length != expected_bytes:
                    raise ValueError(
                        f"Content-Length {content_length} != manifest bytes {expected_bytes} for {url}"
                    )
                while chunk := resp.read(CHUNK_BYTES):
                    written += len(chunk)
                    if written > MAX_CORPUS_FILE_BYTES:
                        raise ValueError(
                            f"download exceeded {MAX_CORPUS_FILE_BYTES} byte limit for {url}"
                        )
                    if hasher is not None:
                        hasher.update(chunk)
                    out.write(chunk)
                if content_length is not None and written != content_length:
                    raise ValueError(
                        f"truncated download for {url}: received {written} of {content_length} bytes"
                    )
                if expected_bytes is not None and written != expected_bytes:
                    raise ValueError(
                        f"byte count mismatch for {url}: received {written}, expected {expected_bytes}"
                    )
                if parsed_checksum is not None and hasher is not None:
                    actual_hex = hasher.hexdigest().lower()
                    if actual_hex != parsed_checksum[1]:
                        raise ValueError(
                            f"{parsed_checksum[0]} checksum mismatch for {url}: got {actual_hex}, expected {parsed_checksum[1]}"
                        )
                out.flush()
                os.fsync(out.fileno())
            os.replace(tmp, dest)
            return
        except (urllib.error.HTTPError, urllib.error.URLError, TimeoutError) as exc:
            tmp.unlink(missing_ok=True)
            if isinstance(exc, urllib.error.HTTPError) and exc.code not in HTTP_RETRY_CODES:
                raise
            if attempt + 1 >= max_attempts:
                raise
            time.sleep(retry_delay(attempt, exc))
        except BaseException:
            tmp.unlink(missing_ok=True)
            raise


def hash_and_classify(fp: pathlib.Path, ext: str) -> tuple[int, str, str]:
    """Stream-hash a file with SHA-256 and classify its container from leading magic bytes."""
    if fp.is_symlink():
        raise ValueError(f"refusing symlink corpus file: {fp}")
    digest = hashlib.sha256()
    size = 0
    with fp.open("rb") as fh:
        head = fh.read(32)
        digest.update(head)
        size += len(head)
        while chunk := fh.read(CHUNK_BYTES):
            digest.update(chunk)
            size += len(chunk)
    return size, digest.hexdigest(), classify_magic(ext, head)


def load_existing_provenance_hashes(prov_path: pathlib.Path) -> dict[str, str]:
    """Read previously recorded `path -> sha256` hashes from `provenance.tsv`, if present."""
    if not prov_path.is_file():
        return {}
    existing: dict[str, str] = {}
    with prov_path.open("r", encoding="utf-8", newline="") as fh:
        for row in csv.DictReader(fh, delimiter="\t"):
            rel = (row.get("path") or "").strip()
            sha = (row.get("sha256") or "").strip().lower()
            if rel and sha:
                existing[rel] = sha
    return existing


def build_provenance(
    corpus_dir: pathlib.Path,
    *,
    offline: bool,
    verify_only: bool,
    token: str | None,
    allow_hash_update: bool = False,
) -> int:
    manifest_path = corpus_dir / "zenodo_manifest.tsv"
    if not manifest_path.is_file():
        print(
            f"missing {manifest_path}; run with --discover or supply zenodo_manifest.tsv",
            file=sys.stderr,
        )
        return 1

    prov_path = corpus_dir / "provenance.tsv"
    cls_path = corpus_dir / "classification.tsv"
    log_path = corpus_dir / "fetch.log"
    existing_hashes = load_existing_provenance_hashes(prov_path)

    prov_buf = io.StringIO()
    prov_w = csv.writer(prov_buf, delimiter="\t")  # CRLF matches existing provenance.tsv
    prov_w.writerow(["source", "id", "doi", "licence", "url", "path", "bytes", "sha256"])

    cls_buf = io.StringIO()
    cls_w = csv.writer(cls_buf, delimiter="\t")
    cls_w.writerow(["path", "ext", "container"])

    stats = {"new": 0, "cached": 0, "fail": 0}
    log_lines: list[str] = []
    seen_paths: set[str] = set()

    with manifest_path.open("r", encoding="utf-8", newline="") as f:
        for row in csv.DictReader(f, delimiter="\t"):
            licence = LICENCE_MAP.get(row["licence"])
            if licence is None:
                continue

            rel_path = build_relative_path(row["record"], row["ext"], row["file"])
            if rel_path in seen_paths:
                raise ValueError(f"sanitized path collision in manifest: {rel_path}")
            seen_paths.add(rel_path)

            dest = resolve_confined_dest(corpus_dir, rel_path)
            raw_bytes = (row.get("bytes") or "").strip()
            expected_bytes = int(raw_bytes) if raw_bytes.isdigit() else None
            expected_checksum = (row.get("checksum") or "").strip() or None

            if dest.is_file() and (expected_bytes is None or dest.stat().st_size == expected_bytes):
                stats["cached"] += 1
            elif offline or verify_only:
                stats["fail"] += 1
                print(f"missing on disk: {rel_path}", file=sys.stderr)
                continue
            else:
                try:
                    download_file(
                        row["url"],
                        dest,
                        token=token,
                        expected_bytes=expected_bytes,
                        expected_checksum=expected_checksum,
                    )
                    stats["new"] += 1
                except Exception as exc:
                    stats["fail"] += 1
                    print(f"download failed for {rel_path}: {exc}", file=sys.stderr)
                    continue

            size, sha256, container = hash_and_classify(dest, row["ext"])
            if expected_bytes is not None and size != expected_bytes:
                stats["fail"] += 1
                print(f"byte count mismatch on disk for {rel_path}: got {size}, expected {expected_bytes}", file=sys.stderr)
                continue
            prior_sha = existing_hashes.get(rel_path)
            if prior_sha is not None and sha256.lower() != prior_sha and not allow_hash_update and not verify_only:
                stats["fail"] += 1
                print(
                    f"hash mismatch for {rel_path}: got {sha256}, recorded {prior_sha} (pass --allow-hash-update to accept)",
                    file=sys.stderr,
                )
                continue
            prov_w.writerow(
                ["zenodo", row["record"], row["doi"], licence, row["url"], rel_path, size, sha256]
            )
            cls_w.writerow([rel_path, row["ext"], container])

            done = stats["new"] + stats["cached"] + stats["fail"]
            if done % 100 == 0:
                line = str(stats)
                log_lines.append(line)
                print(line, flush=True)

    final_line = f"zenodo done {stats}"
    log_lines.append(final_line)
    print(final_line, flush=True)

    prov_bytes = prov_buf.getvalue().encode("utf-8")
    cls_bytes = cls_buf.getvalue().encode("utf-8")

    if verify_only:
        ok_prov = prov_path.is_file() and prov_path.read_bytes() == prov_bytes
        ok_cls = cls_path.is_file() and cls_path.read_bytes() == cls_bytes
        print(f"provenance.tsv match: {ok_prov}; classification.tsv match: {ok_cls}")
        return 0 if (ok_prov and ok_cls and stats["fail"] == 0) else 1

    if stats["fail"] > 0:
        atomic_write_bytes(log_path, ("\n".join(log_lines) + "\n").encode("utf-8"))
        print(
            f"refusing to overwrite provenance.tsv/classification.tsv with {stats['fail']} failed entries",
            file=sys.stderr,
        )
        return 1

    atomic_write_bytes(prov_path, prov_bytes)
    atomic_write_bytes(cls_path, cls_bytes)
    atomic_write_bytes(log_path, ("\n".join(log_lines) + "\n").encode("utf-8"))
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument(
        "--corpus-dir",
        type=pathlib.Path,
        default=None,
        help=f"Target corpus directory (default: ${CORPUS_ENV_VAR} or harness default)",
    )
    ap.add_argument(
        "--discover",
        action="store_true",
        help="Refresh zenodo_manifest.tsv from the public Zenodo REST API before fetching",
    )
    ap.add_argument(
        "--offline",
        action="store_true",
        help="Rebuild provenance.tsv and classification.tsv from cached files without downloading",
    )
    ap.add_argument(
        "--verify-only",
        action="store_true",
        help="Verify byte-for-byte match against existing provenance.tsv and classification.tsv",
    )
    ap.add_argument(
        "--allow-hash-update",
        action="store_true",
        help="Explicitly allow updating an existing recorded SHA-256 hash in provenance.tsv",
    )
    args = ap.parse_args(argv)

    corpus_dir = args.corpus_dir or resolve_default_corpus_dir(workspace_root_from_script())
    token = os.environ.get("ZENODO_TOKEN")

    if args.discover:
        if args.offline or args.verify_only:
            print("--discover cannot be combined with --offline or --verify-only", file=sys.stderr)
            return 2
        corpus_dir.mkdir(parents=True, exist_ok=True)
        count = discover_zenodo_manifest(corpus_dir / "zenodo_manifest.tsv", token=token)
        print(f"discovered {count} Zenodo manifest entries", flush=True)

    return build_provenance(
        corpus_dir,
        offline=args.offline,
        verify_only=args.verify_only,
        token=token,
        allow_hash_update=args.allow_hash_update,
    )


if __name__ == "__main__":
    raise SystemExit(main())
