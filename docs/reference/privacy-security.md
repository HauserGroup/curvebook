# Privacy, security, licensing, and clean-room policy

<!-- Audience: Tier 2 Technical Reference (explanation) — zero-egress architecture, local IPC trust boundaries, dependency licence rules, and vulnerability reporting belong here; keep ../index.html and ../faq.html concise for scientists. -->

CurveBook is built for confidential laboratory and clinical research data. The desktop app, headless CLI, MCP server, and statistical libraries all run offline on your machine, with zero telemetry and zero network egress. CurveBook is general-purpose research software; it is not a medical device and is not validated or intended for clinical diagnosis or patient-specific treatment decisions.

This page explains CurveBook's local trust boundaries, build attestations, licensing, and vulnerability reporting. For a plain-language overview, see [CurveBook home](../index.html), the [FAQ](../faq.html), or the full [Privacy Policy](../privacy.html).

---

## Zero telemetry and zero network egress {#zero-egress}

CurveBook's binaries (`curvebook`, `curvebook-cli`) and core libraries contain no network clients, crash reporters, analytics, or background update checks.

- **Offline enforcement:** Automated repository checks verify that the source code and dependencies contain no telemetry, no HTTP client crates, and no outbound network calls.
- **Static documentation site:** The manual is static HTML and CSS served with a strict Content-Security-Policy (`default-src 'none'`) and `Referrer-Policy: no-referrer`, with no scripts, cookies, or third-party web fonts. Its one form is the search box, which sends your search words to `search.curvebook.org` only when you search ([Privacy Policy](../privacy.html)).
- **Manual updates:** Shipped binaries never connect to the internet, so you install updates manually from verified release downloads ([Install CurveBook](get-started.md#updating)).

---

## Local IPC, MCP confinement, and trust boundaries {#local-security}

### `--workdir` filesystem confinement (CLI and MCP) {#workdir-confinement}

- Passing `--workdir <dir>` to `curvebook-cli` or `curvebook-cli mcp` confines all reads, saves, archives, linked imports, and exports to the canonicalized `<dir>` folder.
- Path traversal (`..`), absolute paths outside `<dir>`, and symlinks pointing outside `<dir>` fail with `path_escape`, without creating missing parent directories.
- Without `--workdir`, commands run with the permissions of your OS user account. Always pass `--workdir <dir>` for AI assistants and untrusted MCP sessions (see [Automation: MCP](automation/mcp.md)).

### Loopback-only `--control` socket {#control-socket}

When you enable the control socket with `--control <port>` (or `CURVEBOOK_CONTROL_PORT`, ports `1`–`65535`):

- CurveBook binds only to the local loopback address (`127.0.0.1` / `::1`), never to `0.0.0.0`, `::`, or an external network interface.
- Every request requires a bearer token checked in constant time. Supply the token through the auto-generated `control-<port>.token` file, a private `--control-token-file <path>` (`0600` on Unix), or `CURVEBOOK_CONTROL_TOKEN`. A token you choose yourself must be at least 16 bytes long and should be random. Raw `--control-token` command-line arguments are rejected so bearer secrets never appear in process listings (note that environment variables still do not protect a secret from hostile processes running under the same OS user account).

---

## GitHub Pages and GitHub Releases policies {#pages-and-releases}

- **GitHub Pages:** Documentation is served as static pages directly from GitHub's infrastructure with no application tracking, analytics beacons, or scripts. Search is the one exception: the search box sends your search words and IP address to Cloudflare (`search.curvebook.org`) only when you submit a search. CurveBook's search worker stores and logs nothing, while Cloudflare's edge network processes request metadata under its Privacy Policy ([Privacy Policy](../privacy.html)).
- **GitHub Releases and build attestations:** GitHub Actions publishes release packages, the CycloneDX 1.5 SBOM (`curvebook-<version>.cdx.json`), `THIRD-PARTY-LICENSES.html`, and `SHA256SUMS.txt`. Each release carries a keyless Sigstore build provenance attestation, and platform packages carry CycloneDX 1.5 SBOM attestations. Attestation runs only in CI and adds no network code to CurveBook binaries.

### Download verification and what a passing check means {#verification-meaning}

Step-by-step commands to verify `SHA256SUMS.txt`, build provenance, and CycloneDX SBOM attestations live in [Verifying downloads step by step](troubleshooting.md#verify-download-steps). A passing check establishes three guarantees:

- Your file's SHA-256 hash matches an attestation signed by CurveBook's release workflow, confirming the download was not corrupted or altered in transit.
- The attestation records the exact commit and tag that built the release (Linux and FreeBSD archives rely on Sigstore build provenance attestations rather than separate GPG or Minisign signatures).
- Build provenance is separate from operating-system code signing: macOS installers are Developer ID signed and notarized, the Windows Microsoft Store package is signed by Microsoft, and standalone Windows `.msi` installers are Authenticode-signed with RFC 3161 timestamps.

### If a check fails {#verification-fails}

**Do not open or install the file.** Delete it, download a fresh copy from [CurveBook Releases](https://github.com/HauserGroup/curvebook/releases), and check again. If the mismatch persists, report it as described in [Vulnerability reporting](#security-reporting).

---

## Licensing, dependencies, and attributions {#licensing}

- **Dual licence:** CurveBook source code is dual-licensed under `MIT OR Apache-2.0` (see the `LICENSE-MIT`, `LICENSE-APACHE`, and `NOTICE` files in the repository).
- **Permissive dependency allowlist:** Automated dependency checks allow only permissive SPDX licences (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `ISC`, `Zlib`, `Unicode-3.0`, `CC0-1.0`). Copyleft dependencies (`GPL-*`, `AGPL-*`, `LGPL-*`) are forbidden.
- **Release notices and fonts:** Releases include `THIRD-PARTY-LICENSES.html`, `ATTRIBUTION.md`, and `NOTICE`. No font binaries are committed to the source repository; release builds stage **Liberation Sans 2.1.5** (SIL Open Font License 1.1) at build time for reproducible figure exports and ship its licence notice alongside the package. Custom builds using `CURVEBOOK_FONTS_DIR` read only user-supplied fonts.

---

## Clean-room implementation statement {#clean-room}

CurveBook is an original, clean-room scientific software suite. Its statistical methods, nonlinear least-squares solvers, probability distributions, vector graphics renderers, container parsers, and UI components are written independently based on peer-reviewed literature.

Citations appear throughout the reference manual, the [Analysis Kinds Registry](registry/tables.html#analysis-kinds), and the [Parametric Equations Registry](registry/equations.html). Results are validated against NIST StRD and open-source reference oracles. Automated repository checks continuously enforce clean-room, trademark, and citation rules, and `.pzfx` / `.prism` interoperability stays isolated at the file-format import/export boundary.

---

## Vulnerability reporting {#security-reporting}

Report security vulnerabilities, crashes, parser bugs, path-escape bypasses, or archive integrity defects privately using the instructions in `SECURITY.md` in the CurveBook repository. Trust boundaries in scope include:

- Parsing untrusted `.curvebook`, `.cbtemplate`, `.csv`, `.pzfx`, or `.prism` files (ZIP, XML, cell-count, and floating-point checks)
- Path traversal or symlink escapes through `--workdir` or unpacked `.curvebook.d/` saves
- Loopback `--control` token verification and request framing caps
- Dimension and memory limits for PDF, SVG, PNG, TIFF, and EMF export
