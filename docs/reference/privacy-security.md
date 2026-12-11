# Privacy, security, licensing, and clean-room policy

<!-- Audience: Tier 2 Technical Reference (explanation) — zero-egress architecture, local IPC trust boundaries, dependency licence rules, and vulnerability reporting belong here; keep ../index.html and ../faq.html concise for scientists. -->

CurveBook is built for confidential laboratory and clinical research data. The desktop app, the headless CLI, the MCP server, and the statistical libraries all run offline on your machine, with zero telemetry and zero network egress.

This reference covers local trust boundaries, build attestations, licensing, and vulnerability reporting. For a plain-language overview, see [CurveBook home](../index.html), the [FAQ](../faq.html), or the full [Privacy Policy](../privacy.html). The repository's own policies are in the [Security Policy](../../SECURITY.md) and the [Licence and Attribution Policy](../licences.md).

---

## Zero telemetry and zero network egress {#zero-egress}

CurveBook's binaries (`curvebook`, `curvebook-cli`) and core libraries contain no network clients, crash reporters, analytics, or background update checks.

- **Offline enforcement:** An automated repository check verifies that the source code and dependencies contain no telemetry, no HTTP client crates, and no outbound network calls.
- **Static documentation site:** The manual is static HTML and CSS, served with a strict Content-Security-Policy (`default-src 'none'`) and `Referrer-Policy: no-referrer`. It has no scripts, cookies, or third-party web fonts. Its one form is the search box, which sends your search words to `search.curvebook.org` only when you search ([Privacy Policy](../privacy.html)).
- **Manual updates:** Shipped binaries never connect to the internet, so you install updates manually from verified release downloads ([Get started and installation](get-started.md#updating)).

---

## Local IPC, MCP confinement, and trust boundaries {#local-security}

### `--workdir` filesystem confinement (CLI and MCP) {#workdir-confinement}

- Passing `--workdir <dir>` to `curvebook-cli` or `curvebook-cli mcp` confines all reads, saves, archives, linked imports, and exports to the canonicalized `<dir>` folder.
- Path traversal (`..`), absolute paths outside `<dir>`, and symlinks that point outside `<dir>` fail with `path_escape`. CurveBook does not create missing parent directories in these cases.
- Without `--workdir`, commands run with the permissions of your OS user account. Always pass `--workdir <dir>` for AI assistants and untrusted MCP sessions (see [Automation: MCP](automation/mcp.md)).

### Loopback-only `--control` socket {#control-socket}

When you enable the control socket with `--control <port>` (or `CURVEBOOK_CONTROL_PORT`, with a port from `1` to `65535`):

- CurveBook binds only to the local loopback address (`127.0.0.1` / `::1`; `--control <port>` listens on `127.0.0.1:<port>` and refuses any non-loopback address), never to `0.0.0.0`, `::`, or an external network interface.
- Every request needs a bearer token, which CurveBook checks in constant time. Supply the token through the auto-generated `control-<port>.token` file, a private `--control-token-file <path>` (`0600` on Unix), or `CURVEBOOK_CONTROL_TOKEN`. CurveBook rejects raw `--control-token` command-line arguments so bearer secrets are never exposed in process listings. Using `CURVEBOOK_CONTROL_TOKEN` avoids cross-user `argv` exposure in process listings, but environment variables do not protect a secret from hostile processes running under the same user account.

---

## GitHub Pages and GitHub Releases policies {#pages-and-releases}

- **GitHub Pages:** The documentation is served as static pages directly from GitHub's infrastructure, with no application tracking, analytics beacons, or scripts. Search is the one exception: the search box sends your search words and IP address to Cloudflare, which serves `search.curvebook.org`, and only when you search. See the [Privacy Policy](../privacy.html) for details of the GitHub hosting and search.
- **GitHub Releases and build attestations:** GitHub Actions publishes the release packages, the CycloneDX 1.5 SBOM (`curvebook-<version>.cdx.json`), `THIRD-PARTY-LICENSES.html`, and `SHA256SUMS.txt`. Each release carries a keyless Sigstore build provenance attestation, and the platform packages carry CycloneDX SBOM attestations ([Releasing](../release/releasing.md)). The attestation steps run only in CI and add no network code to CurveBook binaries.

To verify the signed CycloneDX 1.5 SBOM attestation attached to an installer or a FreeBSD archive, run:

```sh
gh attestation verify <downloaded-file> \
  --repo HauserGroup/curvebook \
  --predicate-type https://cyclonedx.org/bom \
  --signer-workflow HauserGroup/curvebook/.github/workflows/release.yml
```

---

### Download verification and what a passing check means {#verification-meaning}

Step-by-step commands to check `SHA256SUMS.txt` and `gh attestation verify` against downloaded packages live in [Verifying downloads step by step](troubleshooting.md#verify-download-steps). A passing check establishes three distinct guarantees:

- Your file's SHA-256 hash matches an attestation signed by CurveBook's release workflow, confirming the download was not corrupted or altered in transit.
- The attestation records the exact commit and tag that the release was built from (Linux and FreeBSD archives use Sigstore build provenance attestations rather than separate GPG or Minisign signatures).
- Build provenance is separate from operating-system code signing: macOS installers are Developer ID signed and notarized, the Windows Microsoft Store package is signed by Microsoft, and standalone Windows `.msi` installers are Authenticode-signed with RFC 3161 timestamps from `v0.1.0-beta.4` onward.

### If a check fails {#verification-fails}

**Do not open or install the file.** Delete it, download a fresh copy from [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases), and check again. If the mismatch persists, report it as described in [Vulnerability reporting](#security-reporting) or [SECURITY.md](../../SECURITY.md).

---

## Licensing, dependencies, and attributions {#licensing}

- **Dual licence:** CurveBook source code is dual-licensed under `MIT OR Apache-2.0` ([Cargo.toml](../../Cargo.toml), [NOTICE](../../NOTICE)).
- **Permissive dependency allowlist:** Automated dependency checks allow only dependencies with permissive SPDX licences (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`, `CC0-1.0`). Copyleft dependencies (`GPL-*`, `AGPL-*`, `LGPL-*`) are forbidden (see the [Licence and Attribution Policy](../licences.md)).
- **Release notices and fonts:** Releases include `THIRD-PARTY-LICENSES.html`, [`ATTRIBUTION.md`](../../ATTRIBUTION.md), and [`NOTICE`](../../NOTICE). No font binaries are committed to the source repository; release builds stage **Liberation Sans 2.1.5** (SIL Open Font License 1.1) at build time for reproducible figure exports and ship its licence notice alongside the package. Custom builds that use `CURVEBOOK_FONTS_DIR` read only fonts that the user supplies.

---

## Clean-room implementation statement {#clean-room}

CurveBook is an original, clean-room scientific software suite. Its statistical methods, nonlinear least-squares solvers, probability distributions, vector graphics renderers, container parsers, and UI components are written independently in Rust, based on peer-reviewed literature.

Citations appear throughout the numerical modules, the [Analysis Kinds Registry](registry/tables.html#analysis-kinds), and the [Parametric Equations Registry](registry/equations.html). Results are validated against NIST StRD and open-source reference oracles. Automated repository checks continuously enforce the clean-room, trademark, and citation rules. Code that reads and writes `.pzfx files` and `.prism files` is kept at the file-format import and export boundary.

---

## Vulnerability reporting {#security-reporting}

Report security vulnerabilities, crashes, parser bugs, path-escape bypasses, or archive integrity defects as described in [SECURITY.md](../../SECURITY.md). The trust boundaries in scope include:

- Parsing of untrusted `.curvebook`, `.cbtemplate`, `.csv`, `.pzfx`, or `.prism` files (ZIP, XML, cell-count, and float checks)
- Path traversal or symlink escapes through `--workdir` or unpacked `.curvebook.d/` saves
- Loopback `--control` token checks and request framing caps
- Dimension and memory limits for PDF, SVG, PNG, TIFF, and EMF export
