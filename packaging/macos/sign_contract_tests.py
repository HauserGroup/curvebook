#!/usr/bin/env python3
"""Zero-secret behavioral contract tests for packaging/macos/package.sh.

Runs on Linux (or macOS) using stdlib-only PATH shims for Apple and Cargo tools
(codesign, xcrun, spctl, ditto, plutil, security, lipo, xattr, hdiutil, cargo,
sleep). Verifies behavioral invariants rather than brittle script text:
  - xattr -cr clears CurveBook.app before any codesign invocation
  - lipo -archs rejects architecture mismatches against --arch
  - python3 runs isolated (-I) when Apple signing secrets are in the environment
  - fail-closed refusal on missing or partial signing/notarization secrets
  - signing/notarization secrets are scrubbed from cargo build and CLI execution
  - mounted DMG CurveBook.app is verified both in-place and via a ditto copy
    before DMG notarization, dumping xattr -lr and detaching on failure
"""

import json
import os
from pathlib import Path
import plistlib
import shlex
import shutil
import subprocess
import sys
import tempfile
import unittest
import zipfile

HERE = Path(__file__).resolve().parent
REPO_ROOT = HERE.parents[1]
TEAM = "ABCDE12345"
IDENTITY = f"Developer ID Application: Example Placeholder ({TEAM})"
VERSION = "0.3.0"
BUILD_SHA = "a" * 40

SIGNING_SECRETS = {
    "MACOS_SIGN_IDENTITY": IDENTITY,
    "APPLE_ID": "example@example.invalid",
    "APPLE_PASSWORD": "example-placeholder-password",
    "APPLE_TEAM_ID": TEAM,
    "APPLE_CERTIFICATE": "example-placeholder-value",
    "APPLE_CERTIFICATE_PASSWORD": "example-placeholder-password",
    "KEYCHAIN_PASSWORD": "example-placeholder-password",
}

LEGAL_DOCS = (
    "LICENSE-MIT",
    "LICENSE-APACHE",
    "NOTICE",
    "ATTRIBUTION.md",
    "ASSETS.md",
)

# One stand-in for every shimmed tool, dispatched on argv[0]. Each invocation
# appends its argv as a JSON array to SHIM_LOG.
SHIM_CODE = r"""
import json
import os
import plistlib
import shutil
import sys
import zipfile
from pathlib import Path

name = os.environ["SHIM_TOOL_NAME"]
args = sys.argv[1:]
with open(os.environ["SHIM_LOG"], "a", encoding="utf-8") as log:
    log.write(json.dumps([name] + args) + "\n")

secret_vars = (
    "APPLE_ID",
    "APPLE_PASSWORD",
    "APPLE_TEAM_ID",
    "APPLE_CERTIFICATE",
    "APPLE_CERTIFICATE_PASSWORD",
    "KEYCHAIN_PASSWORD",
    "MACOS_KEYCHAIN",
    "MACOS_SIGN_IDENTITY",
)


def write_stub_binary(path: Path, arch_label: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    # The stub binary verifies that signing secrets are scrubbed whenever it runs.
    script = (
        "#!/bin/sh\n"
        "for v in APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID APPLE_CERTIFICATE "
        "APPLE_CERTIFICATE_PASSWORD KEYCHAIN_PASSWORD MACOS_KEYCHAIN MACOS_SIGN_IDENTITY; do\n"
        "  eval \"val=\\${$v:-}\"\n"
        "  if [ -n \"$val\" ]; then\n"
        "    echo \"error: leaked secret env var $v into binary\" >&2\n"
        "    exit 99\n"
        "  fi\n"
        "done\n"
        f"# arch:{arch_label}\n"
        "echo 'curvebook-cli 0.3.0'\n"
    )
    path.write_text(script, encoding="utf-8")
    path.chmod(0o755)


if name == "cargo":
    leaked = [v for v in secret_vars if os.environ.get(v)]
    if leaked:
        sys.stderr.write(f"error: signing secrets leaked to cargo: {leaked}\n")
        sys.exit(98)
    target_dir = Path(os.environ["CARGO_TARGET_DIR"])
    targets = []
    i = 0
    while i < len(args):
        if args[i] == "--target" and i + 1 < len(args):
            targets.append(args[i + 1])
            i += 2
        else:
            i += 1
    for target in targets:
        arch_label = "arm64" if target.startswith("aarch64-") else "x86_64"
        for binary in ("curvebook", "curvebook-cli"):
            write_stub_binary(target_dir / target / "release" / binary, arch_label)
elif name == "lipo":
    if "-create" in args:
        out_idx = args.index("-output") + 1
        out_path = Path(args[out_idx])
        inputs = args[out_idx + 1 :]
        out_path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(inputs[0], out_path)
        out_path.chmod(0o755)
    elif args and args[0] == "-info":
        print(f"Architectures in the fat file: {args[1]} are: {os.environ.get('SHIM_LIPO_ARCHS', 'arm64 x86_64')}")
    elif args and args[0] == "-archs":
        print(os.environ.get("SHIM_LIPO_ARCHS", "arm64 x86_64"))
elif name == "xattr":
    if args and args[0] == "-lr":
        print("com.apple.FinderInfo: 00000000")
elif name == "plutil":
    if args and args[0] == "-lint":
        with Path(args[1]).open("rb") as fh:
            plistlib.load(fh)
    elif args and args[0] == "-extract":
        key, fmt, source = args[1], args[2], args[-1]
        raw = sys.stdin.read() if source == "-" else Path(source).read_bytes()
        data = json.loads(raw) if source == "-" else plistlib.loads(raw)
        if key not in data:
            sys.exit(1)
        print(data[key] if fmt == "raw" else "<present/>")
elif name == "ditto":
    paths = [a for a in args if not a.startswith("-")]
    src, dst = Path(paths[0]), Path(paths[1])
    if "-c" in args:
        dst.parent.mkdir(parents=True, exist_ok=True)
        with zipfile.ZipFile(dst, "w") as zf:
            for item in sorted([src] + list(src.rglob("*"))):
                arc = (Path(src.name) / item.relative_to(src)).as_posix()
                if item.is_dir():
                    zf.writestr(arc + "/", b"")
                else:
                    zf.write(item, arc)
    else:
        if dst.exists():
            shutil.rmtree(dst)
        shutil.copytree(src, dst, symlinks=True)
elif name == "hdiutil":
    verb = args[0] if args else ""
    if verb == "create":
        src_folder = Path(args[args.index("-srcfolder") + 1])
        dmg_path = Path(args[-1])
        dmg_path.parent.mkdir(parents=True, exist_ok=True)
        dmg_path.write_bytes(b"simulated-dmg")
        sidecar = Path(f"{dmg_path}.contents")
        if sidecar.exists():
            shutil.rmtree(sidecar)
        shutil.copytree(src_folder, sidecar, symlinks=True)
    elif verb == "convert":
        src_dmg = Path(args[1])
        dst_dmg = Path(args[args.index("-o") + 1])
        dst_dmg.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(src_dmg, dst_dmg)
        src_sidecar = Path(f"{src_dmg}.contents")
        dst_sidecar = Path(f"{dst_dmg}.contents")
        if dst_sidecar.exists():
            shutil.rmtree(dst_sidecar)
        shutil.copytree(src_sidecar, dst_sidecar, symlinks=True)
    elif verb == "attach":
        mountpoint = Path(args[args.index("-mountpoint") + 1])
        dmg_path = Path(args[-1])
        sidecar = Path(f"{dmg_path}.contents")
        mountpoint.mkdir(parents=True, exist_ok=True)
        for child in sidecar.iterdir():
            target = mountpoint / child.name
            if child.is_symlink():
                if target.exists() or target.is_symlink():
                    target.unlink()
                target.symlink_to(os.readlink(child))
            elif child.is_dir():
                if target.exists():
                    shutil.rmtree(target)
                shutil.copytree(child, target, symlinks=True)
            else:
                shutil.copy2(child, target)
    elif verb == "detach":
        mountpoint = Path(args[1])
        if mountpoint.is_dir():
            for child in list(mountpoint.iterdir()):
                if child.is_symlink() or child.is_file():
                    child.unlink()
                else:
                    shutil.rmtree(child)
elif name == "codesign":
    target = args[-1]
    if "--verify" in args:
        fail_substr = os.environ.get("SHIM_FAIL_CODESIGN_VERIFY", "")
        if fail_substr and fail_substr in target:
            sys.stderr.write(f"{target}: resource fork, Finder information, or similar detritus not allowed\n")
            sys.exit(1)
elif name == "xcrun":
    if args[:2] == ["notarytool", "submit"]:
        status = os.environ.get("SHIM_NOTARY_STATUS", "Accepted")
        print(json.dumps({"id": "example-submission-id", "status": status}))
elif name == "spctl":
    fail_substr = os.environ.get("SHIM_FAIL_SPCTL", "")
    if fail_substr and fail_substr in args[-1]:
        sys.stderr.write(f"{args[-1]}: rejected\n")
        sys.exit(1)
    sys.stderr.write(f"{args[-1]}: accepted\nsource=Notarized Developer ID\n")
elif name in ("security", "sleep"):
    pass
"""

SHIM_TOOLS = (
    "cargo",
    "codesign",
    "ditto",
    "hdiutil",
    "lipo",
    "plutil",
    "security",
    "sleep",
    "spctl",
    "xattr",
    "xcrun",
)


class PackagingFixture:
    """Isolated checkout copy + tool shims so tests never touch the real repository."""

    def __init__(self, test: unittest.TestCase) -> None:
        self._tmpdir = tempfile.TemporaryDirectory(prefix="curvebook-macos-contract-")
        test.addCleanup(self._tmpdir.cleanup)
        self.root = Path(self._tmpdir.name).resolve()
        self.repo = self.root / "repo"
        self.repo.mkdir()
        self._stage_repo()

        self.bin = self.root / "bin"
        self.bin.mkdir()
        shim_script = self.bin / "shim.py"
        shim_script.write_text(SHIM_CODE, encoding="utf-8")
        for tool in SHIM_TOOLS:
            wrapper = self.bin / tool
            wrapper.write_text(
                "#!/bin/sh\n"
                f"SHIM_TOOL_NAME={shlex.quote(tool)} exec {shlex.quote(sys.executable)} -I {shlex.quote(str(shim_script))} \"$@\"\n",
                encoding="utf-8",
            )
            wrapper.chmod(0o755)

        self.log = self.root / "shim.log"
        self.target_dir = self.root / "target"
        self.dist = self.root / "dist"
        self.fonts_dir = self.root / "fonts"
        (self.fonts_dir / "fonts" / "example-sans").mkdir(parents=True)
        (self.fonts_dir / "fonts" / "manifest.txt").write_text("example-sans\n", encoding="utf-8")
        (self.fonts_dir / "fonts" / "example-sans" / "OFL.txt").write_text("OFL fixture\n", encoding="utf-8")

        # Plant a poisoned plistlib.py in both CWD and PYTHONPATH to prove `python3 -I`
        # refuses to import untrusted modules while signing secrets are in the env.
        self.cwd = self.root / "cwd"
        self.cwd.mkdir()
        self.pypath = self.root / "poison-pypath"
        self.pypath.mkdir()
        self.hijack_sentinel = self.root / "python-hijacked"
        poison = (
            f"from pathlib import Path\n"
            f"Path({str(self.hijack_sentinel)!r}).write_text('hijacked', encoding='utf-8')\n"
            f"raise RuntimeError('poisoned plistlib imported')\n"
        )
        (self.cwd / "plistlib.py").write_text(poison, encoding="utf-8")
        (self.pypath / "plistlib.py").write_text(poison, encoding="utf-8")

    def _stage_repo(self) -> None:
        files_to_copy = (
            "Cargo.toml",
            *LEGAL_DOCS,
            "packaging/env.sh",
            "packaging/macos/package.sh",
            "packaging/macos/Info.plist.in",
            "packaging/macos/entitlements.plist",
            "assets/app-icon/curvebook.icns",
        )
        for rel in files_to_copy:
            dst = self.repo / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(REPO_ROOT / rel, dst)
        licenses_html = self.repo / "licenses" / "THIRD-PARTY-LICENSES.html"
        licenses_html.parent.mkdir(parents=True, exist_ok=True)
        licenses_html.write_text("<html><body>fixture</body></html>\n", encoding="utf-8")

    def seed_prebuilt_binaries(self, targets: tuple[str, ...]) -> None:
        for target in targets:
            for binary in ("curvebook", "curvebook-cli"):
                path = self.target_dir / target / "release" / binary
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_text(
                    "#!/bin/sh\n"
                    "for v in APPLE_ID APPLE_PASSWORD APPLE_TEAM_ID APPLE_CERTIFICATE "
                    "APPLE_CERTIFICATE_PASSWORD KEYCHAIN_PASSWORD MACOS_KEYCHAIN MACOS_SIGN_IDENTITY; do\n"
                    "  eval \"val=\\${$v:-}\"\n"
                    "  if [ -n \"$val\" ]; then\n"
                    "    echo \"error: leaked secret env var $v into binary\" >&2\n"
                    "    exit 99\n"
                    "  fi\n"
                    "done\n"
                    "echo 'curvebook-cli 0.3.0'\n",
                    encoding="utf-8",
                )
                path.chmod(0o755)

    def run(self, *args: str, env_overrides: dict[str, str | None] | None = None) -> subprocess.CompletedProcess[str]:
        if self.log.exists():
            self.log.unlink()
        if self.hijack_sentinel.exists():
            self.hijack_sentinel.unlink()
        env: dict[str, str | None] = {
            "PATH": f"{self.bin}:{os.environ.get('PATH', '/usr/bin:/bin')}",
            "HOME": str(self.root),
            "SHIM_LOG": str(self.log),
            "SHIM_LIPO_ARCHS": "arm64 x86_64",
            "CARGO_TARGET_DIR": str(self.target_dir),
            "DIST": str(self.dist),
            "CURVEBOOK_VERSION": VERSION,
            "CURVEBOOK_BUILD_SHA": BUILD_SHA,
            "CURVEBOOK_BUILD_DATE": "2026-12-21",
            "CURVEBOOK_FONTS_DIR": str(self.fonts_dir),
            "PYTHONPATH": str(self.pypath),
            **SIGNING_SECRETS,
        }
        if env_overrides:
            env.update(env_overrides)
        clean_env = {k: v for k, v in env.items() if v is not None}
        return subprocess.run(
            ["bash", str(self.repo / "packaging/macos/package.sh"), *args],
            cwd=self.cwd,
            env=clean_env,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            timeout=60,
        )

    def calls(self) -> list[list[str]]:
        if not self.log.exists():
            return []
        return [json.loads(line) for line in self.log.read_text(encoding="utf-8").splitlines() if line.strip()]


class MacOSPackageContractTests(unittest.TestCase):
    def test_xattr_clears_before_codesign_python_isolated_and_ditto_dmg_verified_before_notarize(self) -> None:
        f = PackagingFixture(self)
        result = f.run("--arch", "universal", "--require-signing")
        self.assertEqual(result.returncode, 0, result.stdout)
        self.assertFalse(
            f.hijack_sentinel.exists(),
            "python3 must run in isolated mode (-I) so CWD/PYTHONPATH cannot hijack imports beside Apple secrets",
        )

        # Verify Info.plist was actually rendered by isolated python3.
        plist_path = f.target_dir / "macos-package" / "CurveBook.app" / "Contents" / "Info.plist"
        with plist_path.open("rb") as fh:
            plist = plistlib.load(fh)
        self.assertEqual(plist["CFBundleShortVersionString"], VERSION)
        self.assertEqual(plist["CurveBookVersion"], VERSION)
        self.assertEqual(plist["CurveBookBuildSHA"], BUILD_SHA)

        calls = f.calls()

        # xattr -cr on CurveBook.app must precede the first codesign call.
        xattr_clear_indices = [
            i
            for i, call in enumerate(calls)
            if call[0] == "xattr" and "-cr" in call and call[-1].endswith("CurveBook.app")
        ]
        codesign_indices = [i for i, call in enumerate(calls) if call[0] == "codesign"]
        self.assertTrue(xattr_clear_indices, "expected xattr -cr on CurveBook.app")
        self.assertTrue(codesign_indices, "expected codesign invocations")
        self.assertLess(
            xattr_clear_indices[0],
            codesign_indices[0],
            "xattr -cr must run before any codesign invocation",
        )

        # Inside-out signing order: curvebook-cli, curvebook, CurveBook.app, then DMG.
        sign_targets = [Path(call[-1]).name for call in calls if call[0] == "codesign" and "--sign" in call]
        self.assertEqual(
            sign_targets,
            ["curvebook-cli", "curvebook", "CurveBook.app", f"curvebook-{VERSION}-macos-universal.dmg"],
        )

        # Mounted DMG verification must verify in-place, copy out via ditto, verify the ditto copy,
        # assess the ditto copy with spctl, and detach — all strictly before notarizing the DMG.
        dmg_name = f"curvebook-{VERSION}-macos-universal.dmg"
        dmg_notarize_indices = [
            i
            for i, call in enumerate(calls)
            if call[:3] == ["xcrun", "notarytool", "submit"] and Path(call[3]).name == dmg_name
        ]
        self.assertEqual(len(dmg_notarize_indices), 1, "expected DMG notarization submit")
        dmg_notarize_idx = dmg_notarize_indices[0]

        mount_verify_indices = [
            i
            for i, call in enumerate(calls)
            if call[0] == "codesign"
            and "--verify" in call
            and "--deep" in call
            and "--strict" in call
            and "dmg-check/CurveBook.app" in call[-1]
        ]
        ditto_copy_indices = [
            i
            for i, call in enumerate(calls)
            if call[0] == "ditto"
            and "-c" not in call
            and "dmg-check/CurveBook.app" in call[1]
            and "dmg-check-copy/CurveBook.app" in call[2]
        ]
        copy_verify_indices = [
            i
            for i, call in enumerate(calls)
            if call[0] == "codesign"
            and "--verify" in call
            and "--deep" in call
            and "--strict" in call
            and "dmg-check-copy/CurveBook.app" in call[-1]
        ]
        copy_spctl_indices = [
            i
            for i, call in enumerate(calls)
            if call[0] == "spctl" and "dmg-check-copy/CurveBook.app" in call[-1]
        ]
        self.assertTrue(mount_verify_indices, "expected strict codesign --verify on mounted CurveBook.app")
        self.assertTrue(ditto_copy_indices, "expected ditto copy out of mounted DMG")
        self.assertTrue(copy_verify_indices, "expected strict codesign --verify on ditto copy")
        self.assertTrue(copy_spctl_indices, "expected spctl --assess on ditto copy when notarizing")
        self.assertLess(mount_verify_indices[0], ditto_copy_indices[0])
        self.assertLess(ditto_copy_indices[0], copy_verify_indices[0])
        self.assertLess(copy_verify_indices[0], copy_spctl_indices[0])
        self.assertLess(copy_spctl_indices[0], dmg_notarize_idx)

        # Cleanup removes the temporary notary keychain profile.
        self.assertTrue(
            any(call[:2] == ["security", "delete-generic-password"] for call in calls),
            "expected cleanup to remove temporary notary keychain profile",
        )

    def test_lipo_archs_accepts_reordered_universal_and_rejects_mismatches(self) -> None:
        # Reordered universal arch output still matches the required set.
        f_ok = PackagingFixture(self)
        f_ok.seed_prebuilt_binaries(("aarch64-apple-darwin", "x86_64-apple-darwin"))
        ok = f_ok.run(
            "--arch",
            "universal",
            "--skip-build",
            "--require-signing",
            env_overrides={"SHIM_LIPO_ARCHS": "x86_64 arm64"},
        )
        self.assertEqual(ok.returncode, 0, ok.stdout)

        # Mismatched arch sets must fail before any signing occurs.
        cases = (
            ("universal", ("aarch64-apple-darwin", "x86_64-apple-darwin"), "arm64"),
            ("universal", ("aarch64-apple-darwin", "x86_64-apple-darwin"), "arm64 x86_64 i386"),
            ("aarch64", ("aarch64-apple-darwin",), "x86_64"),
            ("aarch64", ("aarch64-apple-darwin",), "arm64 x86_64"),
            ("x86_64", ("x86_64-apple-darwin",), "arm64"),
        )
        for arch, targets, reported in cases:
            with self.subTest(arch=arch, reported=reported):
                f = PackagingFixture(self)
                f.seed_prebuilt_binaries(targets)
                res = f.run(
                    "--arch",
                    arch,
                    "--skip-build",
                    "--require-signing",
                    env_overrides={"SHIM_LIPO_ARCHS": reported},
                )
                self.assertNotEqual(res.returncode, 0, res.stdout)
                self.assertIn("architectures mismatch", res.stdout)
                self.assertNotIn("codesign", [c[0] for c in f.calls()])

    def test_fail_closed_refusal_on_missing_or_partial_signing_secrets(self) -> None:
        # Missing identity, ad-hoc identity, or any single missing notarization variable must fail
        # closed before running cargo, lipo, codesign, or xcrun.
        refusal_cases = (
            ("missing_identity", {"MACOS_SIGN_IDENTITY": None}, ("--require-signing",)),
            ("adhoc_identity", {"MACOS_SIGN_IDENTITY": "-"}, ("--require-signing",)),
            ("missing_apple_id", {"APPLE_ID": None}, ("--require-signing",)),
            ("missing_apple_password", {"APPLE_PASSWORD": None}, ("--require-signing",)),
            ("missing_apple_team_id", {"APPLE_TEAM_ID": None}, ("--require-signing",)),
            (
                "env_enforced_missing_identity",
                {"MACOS_SIGN_IDENTITY": None, "CURVEBOOK_REQUIRE_MACOS_SIGNING": "1"},
                (),
            ),
            (
                "github_actions_enforced_partial_notary",
                {"APPLE_PASSWORD": None, "GITHUB_ACTIONS": "true"},
                (),
            ),
        )
        for label, overrides, cli_args in refusal_cases:
            with self.subTest(case=label):
                f = PackagingFixture(self)
                res = f.run("--arch", "aarch64", *cli_args, env_overrides=overrides)
                self.assertNotEqual(res.returncode, 0, res.stdout)
                self.assertEqual(
                    f.calls(),
                    [],
                    f"no external tool should run on missing/partial secrets ({label}): {f.calls()}",
                )

    def test_ditto_copy_verification_failure_dumps_xattrs_detaches_and_blocks_dmg_notarization(self) -> None:
        for fail_target in ("dmg-check/CurveBook.app", "dmg-check-copy/CurveBook.app"):
            with self.subTest(fail_target=fail_target):
                f = PackagingFixture(self)
                f.seed_prebuilt_binaries(("aarch64-apple-darwin",))
                res = f.run(
                    "--arch",
                    "aarch64",
                    "--skip-build",
                    "--require-signing",
                    env_overrides={
                        "SHIM_LIPO_ARCHS": "arm64",
                        "SHIM_FAIL_CODESIGN_VERIFY": fail_target,
                    },
                )
                self.assertNotEqual(res.returncode, 0, res.stdout)
                calls = f.calls()
                self.assertTrue(
                    any(call[0] == "xattr" and "-lr" in call and "dmg-check/CurveBook.app" in call[-1] for call in calls),
                    "expected xattr -lr diagnostic dump when DMG verification fails",
                )
                self.assertTrue(
                    any(call[:2] == ["hdiutil", "detach"] and "dmg-check" in call[2] for call in calls),
                    "expected mounted DMG to be detached after verification failure",
                )
                dmg_submits = [
                    call
                    for call in calls
                    if call[:3] == ["xcrun", "notarytool", "submit"] and call[3].endswith(".dmg")
                ]
                self.assertEqual(dmg_submits, [], "failed DMG verification must block DMG notarization")


if __name__ == "__main__":
    unittest.main()
