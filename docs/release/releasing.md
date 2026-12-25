# Releasing CurveBook

Releases are built and published by [.github/workflows/release.yml](../../.github/workflows/release.yml) when a version tag (`vX.Y.Z`) is pushed, with packaging metadata linted continuously by [.github/workflows/packaging-lint.yml](../../.github/workflows/packaging-lint.yml).

Single source of truth for the release version: `[workspace.package] version` in [Cargo.toml](../../Cargo.toml), updated via `cargo xtask version`.

## Alpha and Beta releases with the release workflow

Use the **Release** GitHub Actions workflow (`release.yml`); Alpha and Beta are both built by the same pipeline and classified by SemVer pre-release identifiers (`packaging/release-channel.sh`). Store MSIX packaging was shipped under `R8.9`.

1. Open the repository's **Actions → Release → Run workflow** and choose the branch to build (or push a matching `v<version>` tag on `main` for Beta/RC/stable releases).
2. Leave **version** empty to use `Cargo.toml`. If supplied, it must exactly match the workspace version.
3. Choose **alpha**:
   - **Checked (`true`, manual default):** builds an Alpha prerelease (`CurveBook Alpha v<version>`) using ad-hoc macOS signing without notarization and unsigned Windows `.msi` installers. Manual Alpha runs on arbitrary non-`main` branches stay completely credential-free and upload Actions artifacts only without entering `publish`. Manual Alpha runs on `main` enter the `release`-environment `publish` job to draft the prerelease.
   - **Unchecked (`false`, or `v*` tag push):** enforces **fail-closed Apple Developer ID signing and notarization** on macOS (`R8.10`), **fail-closed Authenticode signing with RFC 3161 timestamps** on Windows when `WINDOWS_SIGNING_ENABLED=true` (`R8.11`), and restricts credentialed signing and publishing to commits reachable from protected `main` (`packaging/verify-release-ref.sh`) plus the approval-gated `release` GitHub Environment. Non-Alpha manual dispatches from any branch other than `refs/heads/main` and `v*` tags whose peeled commit is outside `origin/main` or disagrees with `GITHUB_SHA` fail closed in `git-sources` before any secret materialization. Unprivileged `macos`, `windows`, and `jsign-tool` jobs run with zero signing secrets and hand SHA-256 verified artifacts to minimal `macos-sign` and `windows-sign` jobs in `environment: release`. If any of `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `KEYCHAIN_PASSWORD`, `APPLE_ID`, `APPLE_PASSWORD`, or `APPLE_TEAM_ID` is missing, `macos-sign` stops with an error instead of falling back to ad-hoc output.
4. **Weekly schedule & single rehearsal run (`R8.11`):** scheduled dry runs skip the `macos`, `macos-sign`, `windows-sign`, and `publish` jobs, keep all build jobs credential-free, and upload Actions artifacts only. Run a single integrated rehearsal dispatch (e.g. `v0.1.0-beta.1` after changes land on `main`) rather than separate per-branch hosted dry runs.
5. The `licenses` job verifies crate licences (`cargo deny`, `cargo about`, `cargo xtask licenses`), generates `THIRD-PARTY-LICENSES.html`, and builds a deterministic CycloneDX 1.5 JSON SBOM (`curvebook-<version>.cdx.json`) via CI-only `cargo-cyclonedx` (`packaging/sbom.sh`, validated immediately with `cargo xtask release-scan --no-checksums sbom`). Every platform packaging path (`linux`, `macos`/`macos-sign`, `windows`/`windows-sign`, and `freebsd`) runs `cargo xtask release-scan` and uploads a `scan-report-*` artifact. Before `publish`, dedicated credential-free clean-VM smoke-test jobs (`smoke-linux`, `smoke-macos`, `smoke-windows`) download only the final desktop installers into fresh runners without build dependencies, install or extract them (`packaging/linux/smoke-test.sh`, `packaging/macos/smoke-test.sh`, `packaging/windows/smoke-test.ps1`), launch the desktop executable (`curvebook --headless-once`) and bundled `curvebook-cli`, and (on Windows) verify clean MSI uninstall. The `publish` job (`environment: release`) depends on all build, required signing, and clean-VM smoke-test jobs passing, combines the installers, `THIRD-PARTY-LICENSES.html`, and `curvebook-<version>.cdx.json`, generates `SHA256SUMS.txt`, runs `release-scan --expect-beta-set "$ver" --cross-os-reports dist/scan-reports` to verify exact Beta asset parity and native scan records, creates keyless Sigstore build provenance attestations (`actions/attest-build-provenance`) for all files plus CycloneDX SBOM attestations (`actions/attest`) bound to the platform packages, verifies every file's attestations, and drafts the GitHub Release.
6. After all jobs pass, review the draft release under **Releases**, roll any staged bullets from [`unreleased-notes.md`](unreleased-notes.md) into the notes using the [Release Notes Template](#release-notes-template), publish when ready, clear the rolled-in bullets from `unreleased-notes.md` so it stays ready for the next release, and update the website pages listed in [§5 Updating the Website (curvebook.org)](#5-updating-the-website-curvebookorg). Draft assets require repository access; public distribution begins only when a maintainer publishes the reviewed release.

Rerunning a version updates its existing draft and replaces matching assets **only** when the release is still a draft, its `targetCommitish` equals the approved build commit (`GITHUB_SHA`), and any existing `refs/tags/v<version>` on `origin` peels (`^{commit}`, covering both lightweight and annotated tags) to that same commit (`packaging/verify-draft-binding.sh`, enforced both before attestation and again immediately before upload). The workflow refuses to modify a published release or a draft/tag bound to a different commit before creating any attestations. To move an unpublished draft `v<version>` to a new commit, delete the stale draft release (and any unpushed or stale tag) first before rerunning.

**Release channel.** [`packaging/release-channel.sh`](../../packaging/release-channel.sh) classifies the resolved version for every draft. Any SemVer pre-release version is drafted as a GitHub **prerelease** that never becomes **Latest**, whatever the trigger, and is named by its first pre-release identifier: `-alpha.N` → **CurveBook Alpha v…**, `-beta.N` → **CurveBook Beta v…**, `-rc.N` → **CurveBook Release Candidate v…**, anything else → **CurveBook Prerelease v…**. A stable version (`X.Y.Z`) is a normal release unless **alpha** is checked. To cut a release, first set the workspace version (`cargo xtask version set 0.1.0-beta.1`) and commit it; a pushed tag `v0.1.0-beta.1` must match it exactly, or the version-parity check fails. Regression test: `xtask/tests/xtask_suite/release_gates.rs`.

**Signing posture & user documentation (`R8.10` / `R8.11`):**
- **macOS (Beta+):** signed with Developer ID Application and notarized with stapled tickets on both `CurveBook.app` and the `.dmg`; historical Alpha prereleases were ad-hoc signed.
- **Windows (Beta `v0.1.0-beta.4`+):** `x64` and `arm64` `.msi` installers (and bundled `curvebook.exe` / `curvebook-cli.exe`) are Authenticode-signed with RFC 3161 timestamps via Certum Cloud (`R8.11`), while the Microsoft Store package remains recommended for automatic updates (`R8.9`; `x86` and `-portable.zip` were retired in `R0.28`; see [`windows-signing.md`](windows-signing.md)).
- User-facing install steps, `PATH` setup for bundled CLI binaries, *"which file do I need?"*, and OS trust prompts live in [Get Started](https://curvebook.org/manual/latest/get-started.html) and [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).

---

## 1. Pre-Publish Package Verification

Before tagging or publishing a release, verify both source invariants and packaging outputs across target platforms:

1. **Workspace gates & licences:**
   - Bump version cleanly: `cargo xtask version set <X.Y.Z>` (updates `[workspace.package] version` in `Cargo.toml`, refreshes `Cargo.lock`, and synchronizes `version:` in root `CITATION.cff`; update `date-released` in `crates/doc/src/citation.rs` and `CITATION.cff` when cutting a release, then check synced outputs with `git diff`).
   - **Zenodo DOI (`R14.7`, done 2026-11-30):** the Zenodo↔GitHub integration archives each published release and mints a version DOI automatically. The concept DOI `10.5281/zenodo.24687273` is recorded in `CURVEBOOK_CITATION.concept_doi` and never changes, so releases need no DOI edits.
   - Run the Zero-Telemetry & static security hygiene gate:
     ```sh
     cargo xtask telemetry
     ```
     This asserts zero telemetry/analytics/crash-uploader egress across workspace sources, strict GitHub workflow `permissions` / `${{ }}` hygiene, and no-egress web headers.
   - Verify (or refresh on UI changes) clean-room workspace screenshots & `ASSETS.md` attribution:
     ```sh
     cargo xtask screenshots --check
     # or regenerate all 6 PNGs on demand:
     cargo xtask screenshots
     ```
   - Run licence compliance & regenerate licence compendium:
     ```sh
     cargo xtask licenses
     ```
     This verifies crates offline against [docs/licences.md](../licences.md) (`deny.toml`), and runs `cargo deny check licenses` when installed (mandatory when `CI=true`); add `--html` to write `THIRD-PARTY-LICENSES.html`.
   - Verify the offline documentation site (`docs-site`), and when cutting a release, refresh screenshots and `404.html`, and verify the generated manual plus `_root/{sitemap.xml,llms.txt,llms-full.txt,agents.md,skill.md,.well-known/mcp/server-card.json}` build in `target/docs-manual/` (manual HTML and SEO/LLM/agent-discovery outputs are built purely in CI by `.github/workflows/pages.yml` and are not committed under `docs/`):
     ```sh
     cargo run -p xtask --features docs-site -- docs-site --check
     cargo run -p xtask --features docs-site -- docs-site --release <version> --refresh-screenshots --check
     ```
   - Run the default CI gate suite:
     ```sh
     cargo xtask ci
     ```
2. **Mandatory `release-scan` asset verification (`R0.26` / `R0.28`):**
   - Every release build **must** pass `cargo xtask release-scan` before drafting a GitHub Release:
     ```sh
     # Per-platform build check (no combined SHA256SUMS.txt yet):
     cargo run --locked -p xtask -- release-scan --no-checksums --report dist/scan-report-<platform>.json dist/release

     # Full Beta release-directory check in publish (verifies SHA256SUMS.txt, exact Beta set,
     # native Linux/FreeBSD/license containers, and matching macOS/Windows native scan reports):
     cargo run --locked -p xtask -- release-scan \
       --expect-beta-set "$ver" \
       --cross-os-reports dist/scan-reports \
       --report dist/release-scan-publish.json \
       dist/release
     ```
   - `release-scan` unpacks containers through bounded `curvebook-platform` subprocesses (`.zip`, `.tar.gz`/`.tgz`, `.AppImage`, `.dmg` on macOS, `.msi` on Windows, plus historical `.deb`/`.rpm`/`.flatpak`/`.zsync` for Alpha backfill), validates CycloneDX SBOM JSON (`.cdx.json` with `"bomFormat": "CycloneDX"`, non-empty `specVersion`, valid `urn:uuid:...` `serialNumber`, and `components`, plus `brands`, `cleanroom`, and `secrets` scans), enforces zip-slip/tar-slip guards, fails closed on unknown or unextractable formats, checks `SHA256SUMS.txt`, and runs `brands`, `cleanroom`, and `assets` over every unpacked entry.
3. **Cross-platform packaging integrity scripts:**
   - Shared packaging metadata / brand hygiene check:
     ```sh
     sh packaging/check-app-specific.sh
     ```
   - **macOS:** Build and verify the universal `.dmg` (`packaging/macos/package.sh --arch universal --require-signing` for non-Alpha releases) and run:
     ```sh
     sh packaging/macos/verify.sh --arch universal --require-notarized
     ```
     On local developer builds without Apple credentials, omit `--require-signing` and `--require-notarized` for ad-hoc verification (`cargo xtask bundle` also checks `Info.plist` + ad-hoc codesign).
   - **Linux:** Verify the `.tar.gz` archive, GLIBC symbol ceiling, and isolated `install.sh` / `uninstall.sh` flow before upload:
     ```sh
     bash packaging/linux/smoke-test.sh --skip-headless --check-help --check-glibc dist/release
     ```
   - **Windows:** Verify Windows `.ico` completeness (`cargo xtask ico` if regenerating) and WiX v5 installer policy (`x64` and `arm64`):
     ```powershell
     pwsh packaging/windows/check-icons.ps1
     pwsh packaging/windows/test-install-policy.ps1 -OutputDirectory ./target/install-policy-tests
     ```

---

## Capturing the Beta compatibility baseline

The macOS release job runs the [compatibility batch](../../apps/curvebook-cli/tests/fixtures/release_compatibility/batch.json) with the CLI inside the mounted DMG. It retains the archive, batch recipe, and `writer.txt` with the CLI version and DMG digest in the workflow artifact **compatibility-baseline-macos**. The archive contains synthetic measurements, an audited exclusion, a linked fit, and a live layout.

The baseline in `apps/curvebook-cli/tests/fixtures/release_compatibility/` was captured from `v0.1.0-beta.1` (writer, DMG digest, and release run are recorded in [ASSETS.md](../../ASSETS.md)). Never regenerate it: later releases must keep opening it. Run `cargo test --locked -p curvebook-cli --test cli_suite release_compatibility` to check the frozen archive and batch against the current CLI. If you check a capture against the published release, use the run whose `writer.txt` DMG digest matches the release's `SHA256SUMS.txt`.

## 2. Shipped Beta Release Artefacts (`R0.28`)

Beta releases ship one installer format per OS and one file per architecture (desktop installers bundle both `curvebook` and `curvebook-cli`; FreeBSD ships a Tier 2 CLI-only archive), plus compliance notices and checksums:

| Platform | Asset Filename | Builder / Config | Notes |
| :--- | :--- | :--- | :--- |
| **macOS** | `curvebook-<version>-macos-universal.dmg` | `packaging/macos/package.sh`, `Info.plist.in`, `entitlements.plist` | Universal `arm64` + `x86_64` DMG containing `CurveBook.app` (with `curvebook-cli` inside `Contents/MacOS/`). Signed with Developer ID + hardened runtime, notarized, and stapled (`R8.10`; non-Alpha runs fail closed if credentials are missing). Separate CLI `.zip` dropped (`R0.28`). |
| **Windows (`x64`, `arm64`)** | `curvebook-<version>-windows-x64.msi`, `curvebook-<version>-windows-arm64.msi` | `packaging/windows/package.ps1`, `sign.ps1`, `curvebook.wxs`, `install-policy.wxi`, [`INSTALLATION.md`](../../packaging/windows/INSTALLATION.md) | Dual-scope WiX v5 MSI (`PerUser` default, optional `PerMachine`) with static MSVC CRT bundling `curvebook.exe` + `curvebook-cli.exe`. Authenticode-signed with RFC 3161 timestamps via Certum Cloud (`R8.11`). `x86` and `-portable.zip` dropped (`R0.28`). |
| **Linux (`x86_64`, `aarch64`)** | `curvebook-<version>-linux-x86_64.tar.gz`, `curvebook-<version>-linux-aarch64.tar.gz` | `packaging/linux/package.sh`, `install.sh`, `uninstall.sh`, `smoke-test.sh`, `.github/workflows/flatpak.yml` | Self-contained desktop + CLI archive bundling `bin/{curvebook,curvebook-cli}`, `.desktop`, AppStream metadata, MIME associations, hicolor icons, OFL font notices, and zero-root `install.sh`/`uninstall.sh` (no FUSE required). Manual Flathub Flatpak submission files are staged via `.github/workflows/flatpak.yml` (`packaging/linux/flatpak/org.curvebook.CurveBook.yml`). `.AppImage`, `.AppImage.zsync`, `.deb`, `.rpm`, and OCI are not in the `R0.28` Beta release set. |
| **FreeBSD (`x86_64`)** | `curvebook-<version>-freebsd-x86_64.tar.gz` | `packaging/freebsd/package.sh` | Tier 2 CLI-only tarball (`curvebook-cli` + MCP; no desktop GUI) built on FreeBSD VM and scanned on Ubuntu host. |
| **MCP Bundles (`.mcpb`)** | `curvebook-<version>-{macos-universal,windows-x64,windows-arm64,linux-x86_64,linux-aarch64}.mcpb` | `packaging/mcpb/package.py`, `packaging/mcpb/render-server-json.py` | Platform-specific MCP bundles wrapping `curvebook-cli` for MCP client registries. |
| **Compliance, SBOM & Checksums** | `curvebook-<version>.cdx.json`, `THIRD-PARTY-LICENSES.html`, `SHA256SUMS.txt` | `packaging/sbom.sh` (`cargo-cyclonedx`), `cargo xtask licenses`, `sha256sum`, `actions/attest-build-provenance`, `actions/attest` | `curvebook-<version>.cdx.json` is a deterministic, path-normalized CycloneDX 1.5 JSON SBOM covering `curvebook` and `curvebook-cli` across all Cargo targets (`R14.2`, CI-only tool, never a workspace dependency). Every asset in the Beta set receives a keyless GitHub Sigstore build provenance attestation, the platform packages (macOS `.dmg`, Windows `.msi`, Linux `.tar.gz`, FreeBSD `.tar.gz`, and `.mcpb` bundles) also receive a CycloneDX SBOM attestation (`https://cyclonedx.org/bom`), and all files are verified by `release-scan --expect-beta-set`. |

### Release Notes Template

Use this template when editing a drafted GitHub Release (`v<version>`) before publishing. Its sections are adapted from The Good Docs Project's [release-notes template](https://gitlab.com/tgdp/templates) (`MIT-0`). Delete any section that has no entries, except **Known issues**.

```markdown
## CurveBook v<version> (Beta)

**Beta prerelease:** Intended for evaluation and workflow testing; back up important work before opening files.

- **Install, "which file do I need?", and download verification:** [Get Started](https://curvebook.org/manual/latest/get-started.html)
- **Known issues and platform status:** [Troubleshooting & Known Issues](https://curvebook.org/manual/latest/troubleshooting.html#known-issues)

### Action needed

- <What changed> — <what you need to do, and by when>. See <manual page>.

### Highlights

- **<Short name of the feature>.** You can now <what the reader can do>. This means <benefit>. See <manual page>.

### Improvements

- <What now works better>. See <manual page>.

### Fixes

- <Feature> now <correct behaviour> (#<issue>).

### Known issues

- <Scenario or problem>. Workaround: <steps, or "none yet">. See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).

### Release Assets & Signatures

- **macOS (`curvebook-<version>-macos-universal.dmg`):** Developer ID signed and notarized (`CurveBook.app` bundles `curvebook-cli` inside `Contents/MacOS/`).
- **Windows (`curvebook-<version>-windows-x64.msi`, `curvebook-<version>-windows-arm64.msi`):** Authenticode-signed with RFC 3161 timestamps (also available from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ)); verify `SHA256SUMS.txt` and `gh attestation verify` as needed.
- **Linux (`curvebook-<version>-linux-x86_64.tar.gz`, `curvebook-<version>-linux-aarch64.tar.gz`):** Self-contained desktop + CLI archives with zero-root `install.sh`/`uninstall.sh`; verify via `SHA256SUMS.txt` and `gh attestation verify`.
- **FreeBSD (`curvebook-<version>-freebsd-x86_64.tar.gz`):** Tier 2 CLI-only archive (`curvebook-cli` + MCP; no desktop GUI); verify via `SHA256SUMS.txt` and `gh attestation verify`.
- **Notices, SBOM & Checksums:** `curvebook-<version>.cdx.json` (CycloneDX 1.5 SBOM), `THIRD-PARTY-LICENSES.html`, and `SHA256SUMS.txt`.
```

For a release candidate or stable release, change the heading and drop the **Beta prerelease** line.

**Writing the notes:**

| Section | What goes in it | How to write it |
|---|---|---|
| **Action needed** | Anything that stops working or needs the reader to act: a removed flag or command, a changed default, a file-format version bump, a deprecation | Say what changed, what to do, and by which release. Put it first so nobody misses it. |
| **Highlights** | New features, most useful first | "You can now …", then the benefit and a manual link. |
| **Improvements** | Better behaviour in an existing feature | Present tense; describe the effect, not the code change. |
| **Fixes** | Bugs fixed in this release | Say what now happens, not how it was fixed. Do not start each line with "Fixed". Link the issue. |
| **Known issues** | Problems that ship in this release | The scenario, then the workaround or "none yet". Keep it in step with the known-issues list in [`troubleshooting.md`](../reference/troubleshooting.md#known-issues). |

- List only changes that landed on the tagged commit with their gates passing.
- Write for scientists: second person, plain language, and the manual page as the full source of truth.
- Keep roadmap IDs (`R<m>.<n>`), internal tags, crate names, and test names out of the notes. Issue numbers are fine.
- Never hardcode counts that change between releases, and never name competitor products.

### Verifying Downloaded Release Artefacts

User-facing verification steps live only in the [Get Started verification section](../reference/get-started.md#verifying-downloads), published as [Get Started](https://curvebook.org/manual/latest/get-started.html). The `publish` job runs `gh attestation verify` on every file in the `R0.28` Beta asset set before upload and stops the release if any file fails.

1. **Verify Sigstore build provenance (and CycloneDX SBOM attestation)** with the GitHub CLI (`gh`):
   ```sh
   gh attestation verify <file> --repo HauserGroup/curvebook \
     --signer-workflow HauserGroup/curvebook/.github/workflows/release.yml
   ```
   To verify the CycloneDX SBOM attestation bound to a release package (`.dmg`, `.msi`, `.tar.gz`, `.mcpb`):
   ```sh
   gh attestation verify <package-file> --repo HauserGroup/curvebook \
     --predicate-type https://cyclonedx.org/bom \
     --signer-workflow HauserGroup/curvebook/.github/workflows/release.yml
   ```
   Without `--signer-workflow`, `gh` accepts an attestation signed by any workflow in the repository. A release built from a tag push also records the tag; check it with `--source-ref refs/tags/v<version>`. A manually dispatched run records the branch it ran from instead; for example, `v0.1.0-alpha.1` was built from `refs/heads/main`.

   The `publish` job refuses to modify an already-published release before it attests anything, so a rerun cannot create attestations for rebuilt files that are never uploaded. To regenerate the CycloneDX SBOM locally (with `cargo-cyclonedx` installed out-of-tree), run `./packaging/sbom.sh sbom`.
2. **Verify SHA-256 checksums** after downloading `SHA256SUMS.txt` alongside your release files:
   ```sh
   sha256sum -c SHA256SUMS.txt
   ```
   *(If you downloaded only one platform's files into the current directory, pass `sha256sum -c --ignore-missing SHA256SUMS.txt`; on macOS without GNU coreutils, use `shasum -a 256 -c SHA256SUMS.txt`.)*

**CI-only provenance & zero binary egress:** Keyless OIDC/Sigstore attestation calls (`id-token: write` and `attestations: write`, scoped strictly to the `publish` job in `.github/workflows/release.yml`) run exclusively in GitHub Actions during release publishing. Shipped CurveBook binaries (`curvebook`, `curvebook-cli`) gain **zero** network access, update checks, or telemetry (`cargo xtask telemetry`).

### Why Linux and FreeBSD Downloads Have No Separate Signature File

Neither plain Linux tarballs nor FreeBSD archives enforce an OS package signature on unpack, so a detached signature only helps people who check it by hand. The release attestation already gives that check. It ties each file to the release workflow, uses no long-lived signing key that could leak, and records every signature in a public log.

A separate GPG or Minisign signature would only add protection if its key were kept off GitHub. Kept as a GitHub secret, it can be used by anyone who can run the release workflow, which is the same group that can produce an attestation. An offline key would need manual signing on every release and its own key management, and would add one more file per download. We will revisit this if a downstream packager needs a signing key, if an update channel that checks signatures is added, or if releases move off GitHub. This decision is recorded under `R8.10` in the [roadmap](../ROADMAP.md).

### Repository Settings That Protect Release Provenance and Signing Authority

Signing secrets (`APPLE_*`, `KEYCHAIN_PASSWORD`, and Windows signing secrets) and write-authority release publishing (`contents: write`, `id-token: write`, `attestations: write`) are scoped strictly to the `release` GitHub Environment (`macos-sign`, `windows-sign`, and `publish` in `.github/workflows/release.yml`, enforced statically by `cargo xtask telemetry`). Maintainers must configure **Settings → Environments → `release`**:

| Setting | Value | Why |
|---|---|---|
| Required reviewers | Release maintainers | Prevents any unattended workflow run from materializing Apple signing credentials or minting release attestations. |
| Deployment branches and tags | Selected branches and tags: `main` and `v*` | Server-side enforcement matching `packaging/verify-release-ref.sh` so unapproved branches can never access `release` environment secrets. |
| Environment secrets | `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `KEYCHAIN_PASSWORD`, `APPLE_ID`, `APPLE_PASSWORD`, `APPLE_TEAM_ID`, plus Windows signing secrets (`CERTUM_EMAIL`, `CERTUM_TOTP_SECRET`, optional `CERTUM_CARD`/`CERTUM_ALIAS`, or `AZURE_*` / `WINDOWS_CERTIFICATE*`) and `WINDOWS_SIGNING_ENABLED=true` | Keeps signing credentials scoped to the approval-gated `release` environment rather than repository-wide secrets. |

An attestation names the source commit and ref a file was built from. If someone moves or deletes a release tag afterwards, the tag no longer matches what users can verify. These settings belong to the repository, not to the workflow, so maintainers configure them in GitHub. **Settings → Rules → Rulesets → New tag ruleset**:

| Field | Value | Why |
|---|---|---|
| Name | `Release tags` | |
| Enforcement status | **Active** | A disabled ruleset applies no rules. |
| Bypass list | Empty | Admins can still edit or turn off the ruleset, and the change appears in the audit log. |
| Target tags | Include by pattern `v*` | Covers every `v<version>` release tag. |
| Restrict updates | On | Nobody can repoint a published tag to a different commit. |
| Restrict deletions | On | Nobody can delete a published tag. |
| Block force pushes | On | Closes the force-push path to moving a tag. |
| Restrict creations | **Off** | Releases create tags through `git push` and `gh release create --target` (manual Alpha runs). Restricting creation would block both for anyone not on the bypass list. |

Leave the other rules off; they apply to branches, not release tags. Also turn on **Settings → General → Releases → immutable releases**, so a published release's assets cannot be replaced.

To check the ruleset from a terminal:

```sh
gh api repos/HauserGroup/curvebook/rulesets --jq '.[] | select(.target == "tag") | [.name, .enforcement] | @tsv'
```

---

## 3. App-Specific Packaging Notes

- **Canonical identity (`packaging/env.sh`):** All installers share App ID `org.curvebook.CurveBook`, repository `HauserGroup/curvebook`, binary/CLI slug `curvebook` / `curvebook-cli`, and project/template/interchange file associations (`.curvebook`, `.cbtemplate`, `.pzfx`, `.prism`). `packaging/check-app-specific.sh` must pass cleanly without template leftover strings.
- **Full breaking cutover & separate install identity (`R0.20`):** CurveBook is a full breaking cutover with zero legacy file readers, executable/env aliases, settings/recovery migrations, or browser-storage migrations. Fresh CurveBook installers use a fresh Windows installer identity and never claim legacy associations or uninstall/upgrade earlier pre-cutover software. See [`file-formats.md` §4](../file-formats.md#4-breaking-cutover-legacy-rejection--residual-name-allowlist) for the narrow residual-name allowlist.
- **Zero Telemetry:** CurveBook ships zero telemetry, analytics, crash uploaders, update-check pings, or external third-party cloud scanners (`cargo xtask telemetry`).
- **Zero committed font binaries & staged release export font:** The repository tracks zero font binaries (`cargo xtask assets` rejects tracked `.ttf`/`.otf`/`.woff`/`.woff2`). Official release packages (macOS, Linux, FreeBSD, Flatpak, Windows MSI, and Microsoft Store MSIX) stage pinned **Liberation Sans 2.1.5** (SIL OFL 1.1) at build time via `packaging/fonts/stage-export-fonts.{sh,ps1}` with `CURVEBOOK_FONTS_REQUIRED=1` and ship `OFL-LiberationSans.txt` alongside the legal notices ([docs/licences.md](../licences.md)). Custom source builds without `CURVEBOOK_FONTS_DIR` remain font-free and fall back to OS fonts at runtime (`--ttf-font <path>` overrides the PDF export font).
- **macOS specifics:** `packaging/macos/Info.plist.in` registers UTIs/document handlers for `.curvebook`, `.cbtemplate`, `.pzfx`, and `.prism`; hardened runtime entitlements live in `packaging/macos/entitlements.plist`; [Get Started](https://curvebook.org/manual/latest/get-started.html) (`docs/reference/get-started.md`) covers `.dmg` and Homebrew (`brew install --cask hausergroup/tap/curvebook`) installation, and [CLI reference](../reference/automation/cli.md#install-locations) covers `PATH` setup for `CurveBook.app/Contents/MacOS/curvebook-cli`.
- **Homebrew tap (`HauserGroup/homebrew-tap`, `R14.4`):** After publishing a signed and notarized GitHub Release (never for ad-hoc Alpha prereleases or unpublished drafts), bump `Casks/curvebook.rb` in [`HauserGroup/homebrew-tap`](https://github.com/HauserGroup/homebrew-tap) without adding cross-repo tokens or permissions to `curvebook`'s `.github/workflows/release.yml`:
  1. Copy the SHA-256 digest for `curvebook-<version>-macos-universal.dmg` from the published release's `SHA256SUMS.txt`.
  2. Update `version` and `sha256` in `Casks/curvebook.rb` (keep `depends_on :macos`, `app "CurveBook.app"`, `binary "#{appdir}/CurveBook.app/Contents/MacOS/curvebook-cli"`, and `zap trash` paths in sync with [privacy.html](../privacy.html)).
  3. Verify locally on macOS:
     ```sh
     brew style Casks/curvebook.rb
     brew livecheck hausergroup/tap/curvebook
     brew audit --cask --strict --online hausergroup/tap/curvebook
     ```
  4. Commit and push to `HauserGroup/homebrew-tap` `main`. (Submitting to official `Homebrew/homebrew-cask` is deferred until `1.0`.)
- **MCP Bundles (`.mcpb`) & MCP Registry (`R14.5`):** `release.yml` packages per-platform `.mcpb` archives (`packaging/mcpb/package.py`, reusing the signed/notarized `curvebook-cli` binaries), verifies them via `cargo xtask release-scan`, and attests them alongside the installers. After publishing a non-Alpha GitHub Release (never for unpublished drafts, because MCP Registry versions are immutable and the registry verifies the live download URL and SHA-256), publish `server.json` manually without adding registry egress or tokens to `release.yml`:
  1. Download the published release's `SHA256SUMS.txt` and render `server.json`:
     ```sh
     python3 packaging/mcpb/render-server-json.py \
       --version <version> \
       --checksums SHA256SUMS.txt \
       --output server.json
     ```
  2. Validate, authenticate, and publish with `mcp-publisher`:
     ```sh
     mcp-publisher validate
     mcp-publisher login github
     mcp-publisher publish
     ```
  3. Confirm the live listing at `https://registry.modelcontextprotocol.io/v0.1/servers?search=curvebook` and remove the untracked local `server.json` (or keep only the template in `packaging/mcpb/server.json.in`).
- **Linux specifics:** `packaging/linux/package.sh` builds self-contained `.tar.gz` archives (`x86_64`, `aarch64`) containing `bin/{curvebook,curvebook-cli}`, `.desktop`, AppStream metainfo, hicolor icons, MIME definitions (`org.curvebook.CurveBook`), OFL font notices, and zero-root `install.sh`/`uninstall.sh` scripts, verified via `desktop-file-validate`, `appstreamcli validate`, and `packaging/linux/smoke-test.sh`.
- **Windows specifics:** WiX v5 dual-scope MSI supports unprivileged per-user installation by default and elevated per-machine deployment ([packaging/windows/INSTALLATION.md](../../packaging/windows/INSTALLATION.md)) on `x64` and `arm64`, linking the static CRT to avoid external redistributable prompts.
- **Windows signing and Store distribution:** [`windows-signing.md`](windows-signing.md) covers Certum Cloud Authenticode signing (`R8.11`) for standalone `.msi` installers and the unsigned x64 MSIX route submitted to Partner Center via the separate **Windows Store package** workflow (`R8.9`), which stages Liberation Sans 2.1.5 via `packaging/fonts/stage-export-fonts.ps1` with `CURVEBOOK_FONTS_REQUIRED=1` and packages `OFL-LiberationSans.txt` in the MSIX payload.

---

## 4. Closing Roadmap Items After Release

Once the release build passes verification and is published:

1. Confirm the release-gate table in [docs/ROADMAP.md](../ROADMAP.md) (`Legacy Milestone & Gate Mapping`).
2. Remove shipped `R<m>.<n>` items from [docs/ROADMAP.md](../ROADMAP.md) (their history is preserved in git).
3. Refresh and verify [docs/STATUS.md](../STATUS.md) and open-item summaries:
   ```sh
   cargo xtask status
   cargo xtask pending
   ```
4. Confirm release notes link only verified changes, `curvebook-<version>.cdx.json`, `THIRD-PARTY-LICENSES.html`, and `SHA256SUMS.txt` are published cleanly alongside installers, and open issues closed by `(R<m>.<n>)` PRs are updated.
5. Tell reporters their fix shipped. List the issues completed since the previous release tag and add a short comment to each naming the new release (for example *"Included in `v0.1.0-beta.1`."*):
   ```sh
   gh issue list --state closed --search "reason:completed closed:>=<previous tag date, YYYY-MM-DD>" --limit 200
   ```
   Skip issues whose fixing commit is not in the release (check with `git merge-base --is-ancestor <sha> <new tag>`).

---

## 5. Updating the Website (`curvebook.org`)

Before or immediately after publishing a release, update the static website pages so `curvebook.org` reflects the new version (see [`github-pages.md`](github-pages.md#publish-alongside-beta) for full Pages checks):

1. **Releases page ([`docs/releases.html`](../releases.html)):** Add the new release section at the top (moving the previous current release from *Current release* to *Previous release*), add it to the "On this page" list, and point its GitHub assets button at the new `v<version>` tag.
2. **Homepage Download version and installer links ([`docs/index.html`](../index.html)):** Update `<meta itemprop="softwareVersion">`, the version tag on the hero **Download** button (`v<version>`), the `#downloads` heading badge (`v<version>`), and every direct download URL in the macOS, Windows (`.msi`), and Linux platform cards.
3. **Homepage Release section ([`docs/index.html`](../index.html), `#release`):** Update the release date kicker, heading (`What’s new in CurveBook v<version>`), one-sentence summary, and 3–4 short plain-language highlight bullets so the homepage snippet matches the new entry in `docs/releases.html` and links to `releases.html`.
4. **Homepage Features section & screenshots ([`docs/index.html`](../index.html), `#features`):** Review the `#features` grid to make sure headline capabilities are current and accurate for the shipped release, and refresh screenshots (`cargo xtask screenshots`) if the UI changed.
5. **Verify before pushing:**
   ```sh
   cargo run -p xtask --features docs-site -- docs-site --build-manual target/docs-manual --check
   cargo run -p xtask --features docs-site -- pages-stage --manual-dir target/docs-manual --check
   cargo xtask brands
   ```
