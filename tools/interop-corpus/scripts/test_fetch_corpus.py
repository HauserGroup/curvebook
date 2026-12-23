#!/usr/bin/env python3
"""Unit tests for tools/interop-corpus/scripts/fetch_corpus.py."""

from __future__ import annotations

import csv
import hashlib
import os
import pathlib
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import fetch_corpus  # noqa: E402


class FetchCorpusTests(unittest.TestCase):
    def test_sanitize_filename_matches_corpus_rules(self) -> None:
        self.assertEqual(
            fetch_corpus.sanitize_filename("Fig6F_Th cells_1°2° infection_day4.pzfx"),
            "Fig6F_Th cells_1_2_ infection_day4.pzfx",
        )
        self.assertEqual(
            fetch_corpus.sanitize_filename("Low_Tyto_Fig5F_1:relativeEC50.pzfx"),
            "Low_Tyto_Fig5F_1_relativeEC50.pzfx",
        )
        self.assertEqual(
            fetch_corpus.sanitize_filename("F2 atoh1a & Hs7\uf022Sox2.pzfx"),
            "F2 atoh1a & Hs7_Sox2.pzfx",
        )
        self.assertEqual(
            fetch_corpus.sanitize_filename("αβ_数据分析 (v1) + [ok],-1.pzfx"),
            "αβ_数据分析 (v1) + [ok],-1.pzfx",
        )
        with self.assertRaises(ValueError):
            fetch_corpus.sanitize_filename("")
        with self.assertRaises(ValueError):
            fetch_corpus.sanitize_filename("..")

    def test_classify_magic(self) -> None:
        archive_ext = fetch_corpus.ARCHIVE_EXT
        self.assertEqual(fetch_corpus.classify_magic(archive_ext, b"PK\x03\x04rest"), "zip")
        self.assertEqual(
            fetch_corpus.classify_magic("pzfx", b"PCFFGRA4\x01\x80"),
            "legacy-binary-PCFFGRA4",
        )
        self.assertEqual(
            fetch_corpus.classify_magic("pzfx", b'<?xml version="1.0"?>'),
            "xml",
        )
        self.assertEqual(
            fetch_corpus.classify_magic(archive_ext, b"dtmc\n// model"),
            "model-checker-dtmc (not a graph project)",
        )
        self.assertEqual(fetch_corpus.classify_magic("pzfx", b"unknown"), "other")

    def test_extract_manifest_rows_from_hits(self) -> None:
        archive_ext = fetch_corpus.ARCHIVE_EXT
        hits = [
            {
                "id": 12345,
                "doi": "10.5281/zenodo.12345",
                "metadata": {
                    "license": {"id": "cc-by-4.0"},
                    "publication_date": "2025-01-10",
                },
                "files": [
                    {
                        "key": "Plot_A.PZFX",
                        "size": 42,
                        "links": {"self": "https://zenodo.org/api/records/12345/files/Plot_A.PZFX/content"},
                    },
                    {
                        "key": f"Project.{archive_ext}",
                        "size": 100,
                        "links": {"self": f"https://zenodo.org/api/records/12345/files/Project.{archive_ext}/content"},
                    },
                    {
                        "key": "README.txt",
                        "size": 12,
                        "links": {"self": "https://zenodo.org/api/records/12345/files/README.txt/content"},
                    },
                ],
            }
        ]
        rows = fetch_corpus.extract_manifest_rows_from_hits(hits)
        self.assertEqual(sorted(rows.keys()), [(12345, "Plot_A.PZFX"), (12345, f"Project.{archive_ext}")])
        self.assertEqual(rows[(12345, "Plot_A.PZFX")]["ext"], "pzfx")
        self.assertEqual(rows[(12345, f"Project.{archive_ext}")]["ext"], archive_ext)

    def test_offline_build_and_verify_only_roundtrip(self) -> None:
        archive_ext = fetch_corpus.ARCHIVE_EXT
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            xml_bytes = b'<?xml version="1.0"?><Root/>'
            zip_bytes = b"PK\x03\x04dummy-zip-payload"

            xml_rel = "zenodo/100/pzfx/Fig_1_test.pzfx"
            zip_rel = f"zenodo/200/{archive_ext}/Study.{archive_ext}"
            for rel, data in ((xml_rel, xml_bytes), (zip_rel, zip_bytes)):
                fp = root / rel
                fp.parent.mkdir(parents=True, exist_ok=True)
                fp.write_bytes(data)

            manifest = root / "zenodo_manifest.tsv"
            with manifest.open("w", encoding="utf-8", newline="") as f:
                w = csv.writer(f, delimiter="\t", lineterminator="\n")
                w.writerow(["record", "file", "ext", "licence", "bytes", "published", "doi", "url"])
                w.writerow([
                    "100",
                    "Fig_1:test.pzfx",
                    "pzfx",
                    "cc-by-4.0",
                    str(len(xml_bytes)),
                    "2024-01-01",
                    "10.5281/zenodo.100",
                    "https://zenodo.org/api/records/100/files/Fig_1:test.pzfx/content",
                ])
                w.writerow([
                    "150",
                    "SkipMe.pzfx",
                    "pzfx",
                    "cc-by-sa-4.0",
                    "10",
                    "2024-01-01",
                    "10.5281/zenodo.150",
                    "https://zenodo.org/api/records/150/files/SkipMe.pzfx/content",
                ])
                w.writerow([
                    "200",
                    f"Study.{archive_ext}",
                    archive_ext,
                    "cc-zero",
                    str(len(zip_bytes)),
                    "2024-02-01",
                    "10.5281/zenodo.200",
                    f"https://zenodo.org/api/records/200/files/Study.{archive_ext}/content",
                ])

            rc = fetch_corpus.build_provenance(root, offline=True, verify_only=False, token=None)
            self.assertEqual(rc, 0)

            prov_raw = (root / "provenance.tsv").read_bytes()
            self.assertIn(b"\r\n", prov_raw)
            with (root / "provenance.tsv").open("r", encoding="utf-8", newline="") as f:
                prows = list(csv.DictReader(f, delimiter="\t"))
            self.assertEqual(len(prows), 2)
            self.assertEqual(prows[0]["path"], xml_rel)
            self.assertEqual(prows[0]["licence"], "CC-BY-4.0")
            self.assertEqual(prows[0]["sha256"], hashlib.sha256(xml_bytes).hexdigest())
            self.assertEqual(prows[1]["path"], zip_rel)
            self.assertEqual(prows[1]["licence"], "CC0-1.0")
            self.assertEqual(prows[1]["sha256"], hashlib.sha256(zip_bytes).hexdigest())

            with (root / "classification.tsv").open("r", encoding="utf-8", newline="") as f:
                crows = list(csv.DictReader(f, delimiter="\t"))
            self.assertEqual(
                [(r["path"], r["ext"], r["container"]) for r in crows],
                [(xml_rel, "pzfx", "xml"), (zip_rel, archive_ext, "zip")],
            )

            # Verify-only must succeed on identical generated output.
            rc_verify = fetch_corpus.build_provenance(root, offline=False, verify_only=True, token=None)
            self.assertEqual(rc_verify, 0)

    def test_rejects_non_https_and_symlinks(self) -> None:
        with self.assertRaises(ValueError):
            fetch_corpus.validate_https_url("http://zenodo.org/api/records")
        with self.assertRaises(ValueError):
            fetch_corpus.validate_https_url("file:///etc/passwd")
        with self.assertRaises(ValueError):
            fetch_corpus.build_relative_path("../evil", "pzfx", "a.pzfx")

        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            target = root / "real.pzfx"
            target.write_bytes(b"<?xml?>")
            link = root / "link.pzfx"
            os.symlink(target, link)
            with self.assertRaises(ValueError):
                fetch_corpus.resolve_confined_dest(root, "link.pzfx")
            with self.assertRaises(ValueError):
                fetch_corpus.hash_and_classify(link, "pzfx")

    def test_download_verifies_byte_count_and_checksum(self) -> None:
        from unittest import mock

        class _FakeResp:
            def __init__(self, payload: bytes, content_length: int | None = None) -> None:
                self._chunks = [payload]
                self.headers = {"Content-Length": str(content_length)} if content_length is not None else {}

            def read(self, _n: int = -1) -> bytes:
                return self._chunks.pop(0) if self._chunks else b""

            def __enter__(self) -> "_FakeResp":
                return self

            def __exit__(self, *_args: object) -> None:
                return None

        with tempfile.TemporaryDirectory() as tmp:
            dest = pathlib.Path(tmp) / "file.pzfx"
            payload = b"<?xml version='1.0'?><Root/>"
            good_md5 = f"md5:{hashlib.md5(payload).hexdigest()}"

            with mock.patch("urllib.request.urlopen", return_value=_FakeResp(payload[:5], len(payload))):
                with self.assertRaises(ValueError):
                    fetch_corpus.download_file(
                        "https://zenodo.org/api/records/1/files/a.pzfx/content",
                        dest,
                        expected_bytes=len(payload),
                        expected_checksum=good_md5,
                    )
            self.assertFalse(dest.exists())
            self.assertFalse(dest.with_name(dest.name + ".part").exists())

            with mock.patch("urllib.request.urlopen", return_value=_FakeResp(payload, len(payload))):
                with self.assertRaises(ValueError):
                    fetch_corpus.download_file(
                        "https://zenodo.org/api/records/1/files/a.pzfx/content",
                        dest,
                        expected_bytes=len(payload),
                        expected_checksum="md5:00000000000000000000000000000000",
                    )
            self.assertFalse(dest.exists())

            with mock.patch("urllib.request.urlopen", return_value=_FakeResp(payload, len(payload))):
                fetch_corpus.download_file(
                    "https://zenodo.org/api/records/1/files/a.pzfx/content",
                    dest,
                    expected_bytes=len(payload),
                    expected_checksum=good_md5,
                )
            self.assertEqual(dest.read_bytes(), payload)

    def test_build_provenance_refuses_silent_hash_change_and_partial_overwrite(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            original = b'<?xml version="1.0"?><A/>'
            tampered = b'<?xml version="1.0"?><B/>'
            rel = "zenodo/100/pzfx/Fig.pzfx"
            fp = root / rel
            fp.parent.mkdir(parents=True, exist_ok=True)
            fp.write_bytes(original)

            manifest = root / "zenodo_manifest.tsv"
            with manifest.open("w", encoding="utf-8", newline="") as f:
                w = csv.writer(f, delimiter="\t", lineterminator="\n")
                w.writerow(["record", "file", "ext", "licence", "bytes", "published", "doi", "url"])
                w.writerow(["100", "Fig.pzfx", "pzfx", "cc-by-4.0", str(len(original)), "2024-01-01", "10.5281/zenodo.100", "https://zenodo.org/100"])

            self.assertEqual(fetch_corpus.build_provenance(root, offline=True, verify_only=False, token=None), 0)
            orig_prov = (root / "provenance.tsv").read_bytes()
            orig_cls = (root / "classification.tsv").read_bytes()

            # Same byte length, different SHA-256: must fail and leave TSVs untouched without allow_hash_update.
            fp.write_bytes(tampered)
            self.assertEqual(fetch_corpus.build_provenance(root, offline=True, verify_only=False, token=None), 1)
            self.assertEqual((root / "provenance.tsv").read_bytes(), orig_prov)
            self.assertEqual((root / "classification.tsv").read_bytes(), orig_cls)

            # Explicit opt-in updates the recorded hash.
            self.assertEqual(
                fetch_corpus.build_provenance(root, offline=True, verify_only=False, token=None, allow_hash_update=True),
                0,
            )
            self.assertIn(hashlib.sha256(tampered).hexdigest().encode("ascii"), (root / "provenance.tsv").read_bytes())

    def test_auth_scoped_to_zenodo_and_redirect_handler_strips_auth_and_blocks_http(self) -> None:
        import urllib.request

        self.assertTrue(fetch_corpus.is_zenodo_auth_host("https://zenodo.org/api/records/1"))
        self.assertFalse(fetch_corpus.is_zenodo_auth_host("https://files.example.org/data.pzfx"))

        handler = fetch_corpus.SafeHttpsRedirectHandler()
        orig_req = urllib.request.Request(
            "https://zenodo.org/api/records/1/files/a.pzfx/content",
            headers={"User-Agent": fetch_corpus.USER_AGENT, "Authorization": "Bearer secret-tok"},
        )
        # Cross-host HTTPS redirect strips Authorization header.
        cross_req = handler.redirect_request(orig_req, None, 302, "Found", {}, "https://cdn.example.org/object/1")
        assert cross_req is not None
        self.assertFalse(any(k.lower() == "authorization" for k in cross_req.headers))
        self.assertFalse(any(k.lower() == "authorization" for k in cross_req.unredirected_hdrs))

        # Same-host Zenodo HTTPS redirect preserves Authorization header.
        same_req = handler.redirect_request(orig_req, None, 302, "Found", {}, "https://zenodo.org/records/1/files/a.pzfx")
        assert same_req is not None
        self.assertTrue(any(k.lower() == "authorization" for k in same_req.headers))

        # HTTP downgrade redirect is rejected.
        with self.assertRaises(ValueError):
            handler.redirect_request(orig_req, None, 302, "Found", {}, "http://zenodo.org/records/1/files/a.pzfx")

    def test_resolves_default_corpus_dir_from_workspace(self) -> None:
        repo_root = fetch_corpus.workspace_root_from_script()
        old_env = os.environ.pop(fetch_corpus.CORPUS_ENV_VAR, None)
        try:
            resolved = fetch_corpus.resolve_default_corpus_dir(repo_root)
            self.assertTrue(resolved.is_relative_to(repo_root))
            self.assertEqual(resolved.parent.name, "corpus")
        finally:
            if old_env is not None:
                os.environ[fetch_corpus.CORPUS_ENV_VAR] = old_env


if __name__ == "__main__":
    unittest.main()
