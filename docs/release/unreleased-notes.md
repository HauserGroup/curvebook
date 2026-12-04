# Unreleased Release Notes (Staging)

<!-- Staging file for the next CurveBook GitHub Release. Add user-facing bullets as breaking changes, highlights, improvements, or fixes land, following the writing rules in releasing.md. When publishing a release, roll these notes into the GitHub Release body (replacing `<version>` and deleting any empty sections except Known issues) and clear the rolled-in bullets here. -->

## CurveBook v<version> (Beta)

**Beta prerelease:** Intended for evaluation and workflow testing; back up important work before opening files.

- **Install, "which file do I need?", and download verification:** [Get Started](https://curvebook.org/manual/latest/get-started.html)
- **Known issues and platform status:** [Troubleshooting & Known Issues](https://curvebook.org/manual/latest/troubleshooting.html#known-issues)

### Action needed

- **Deprecated command parameter aliases removed from live automation** — Live CLI commands, MCP tool calls, and `--control` requests no longer accept the legacy parameter aliases that emitted deprecation warnings in `v0.1.0-beta.1`, and now reject them with a `bad_input` error. Update your scripts, MCP clients, and `--control` integrations before upgrading to use the canonical `snake_case` parameter names listed by `curvebook-cli commands`. Saved `.curvebook` project files, crash-recovery journals, and `curvebook.batch.v1` scripts continue to open and replay without changes. See the [CLI reference](https://curvebook.org/manual/latest/automation/cli.html), [MCP server reference](https://curvebook.org/manual/latest/automation/mcp.html), and [Control protocol and batch reference](https://curvebook.org/manual/latest/automation/control-and-batch.html).

### Known issues

- **Unsigned Windows Beta installers:** The Windows `x64` and `arm64` `.msi` installers ship unsigned during Beta, so Microsoft Defender SmartScreen shows an unknown-publisher warning (and Windows 11 Smart App Control blocks unsigned installers in enforcement mode). Workaround: verify `SHA256SUMS.txt` and the GitHub build attestation, then select **More info** and **Run anyway** in SmartScreen. See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
- **Draft translations:** Interface translations other than English, Spanish, and Danish carry a `[Draft]` label in **View › Set UI Locale** until native-speaker scientific review is complete. Workaround: switch back to English, Spanish, or Danish if a label looks unclear. See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
- **FreeBSD scope:** The FreeBSD `x86_64` archive provides `curvebook-cli` and the MCP server without the desktop GUI. Workaround: none yet (Tier 2 CLI-only target). See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).

### Release Assets & Signatures

- **macOS (`curvebook-<version>-macos-universal.dmg`):** Developer ID signed and notarized (`CurveBook.app` bundles `curvebook-cli` inside `Contents/MacOS/`).
- **Windows (`curvebook-<version>-windows-x64.msi`, `curvebook-<version>-windows-arm64.msi`):** Ships **unsigned** until Windows code signing is available; verify `SHA256SUMS.txt` and the GitHub Sigstore attestation before running.
- **Linux (`curvebook-<version>-linux-x86_64.AppImage`, `curvebook-<version>-linux-aarch64.AppImage`):** Self-contained desktop + CLI downloads; verify via `SHA256SUMS.txt` and `gh attestation verify`.
- **FreeBSD (`curvebook-<version>-freebsd-x86_64.tar.gz`):** Tier 2 CLI-only archive (`curvebook-cli` + MCP; no desktop GUI); verify via `SHA256SUMS.txt` and `gh attestation verify`.
- **Notices, SBOM & Checksums:** `curvebook-<version>.cdx.json` (CycloneDX 1.5 SBOM), `THIRD-PARTY-LICENSES.html`, and `SHA256SUMS.txt`.
