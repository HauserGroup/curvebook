# CurveBook Roadmap

Claimable engineering roadmap for **CurveBook**. Verified capabilities, live counts, and known limits live in [`STATUS.md`](STATUS.md); completed items live in the [archive index](#completed-roadmap-items) and [Roadmap History](history/roadmap.md).

**Baseline (`2026-11-28`):** Rust `1.99.1` (`edition = "2024"`, [`R0.18`](history/roadmap/r0.md#r018-upgrade-the-workspace-and-build-toolchains-to-rust-1991)), CurveBook identity (`R0.20`), `v0.1.0-alpha.1`, the `egui 0.37` desktop GUI (`R15`, `R20`, `R10.37`–`R10.41`), `65 / 65` five-stage desktop GUI workflows (`R10.25`–`R10.30`, `R13`), `.pzfx`/`.prism` interop & schema `v9` project merging (`R22`), live recompute of corpus-verified `.prism` analyses (`R25.1`), and local `GAP-01`–`GAP-07` / delta-audit fixes (`R0.36`) are complete. Remaining **Beta** gates are hosted-only: [`R14.1`](#r141-beta-release-pipeline) and [`R12.1`](#r121-documentation-site-on-github-pages).

---

## How to use this file

1. **Pick & claim:** pick an unblocked item from [Order and dependencies](#order-and-dependencies), mark `Status: in progress — claimed: <handle>, branch <branch-name>` before branching, and read [`AGENTS.md`](../AGENTS.md), [`pitfalls.md`](pitfalls.md), and [`extending.md`](extending.md).
2. **One item per PR:** scope PRs to one `R<m>.<n>` item, use standard branch prefixes (`feature/`, `bugfix/`, `hotfix/`, `refactor/`, `docs/`, `test/`, `chore/`, `audit/`), and end squash PR titles with `(R<m>.<n>)`. Bug fixes outside planned work use `bugfix/issue-<N>-<slug>` and `Fixes #<N>`.
3. **Checkboxes, archiving & tables:** `- [ ]` lines track pending sub-tasks (`cargo xtask pending`); mark `- [x]` only after verification. Move completed, merged, or dropped items to [`docs/history/roadmap/`](history/roadmap/), update the [archive index](#completed-roadmap-items) and inbound links, and keep Column 1 keys unique across every table in `ROADMAP.md` and `STATUS.md` (`cargo xtask status`). Hour estimates are single-agent notes only.
4. **Architecture rules:** follow [`AGENTS.md`](../AGENTS.md) §3 (headless-first `L0`–`L5` mutations, declarative seams per [`extending.md`](extending.md), typed errors, versioned files with forward-refusal per [`file-formats.md`](file-formats.md), and `curvebook-platform` atomic writes/checked locks/bounded subprocesses).

---

## Milestones at a glance

| Milestone | Target gate | Status | Open items / Archive |
|---|---|---|---|
| **R0**–**R7** Principles, math, tables, stats, fit, charts, MV, automation | Alpha / Beta / 1.0 | done | All items verified & archived ([`r0.md`](history/roadmap/r0.md)–[`r7.md`](history/roadmap/r7.md)). |
| **R8** Desktop/WASM shell, localization & `1.0` hardening | 1.0 / Store | in progress | Open: [`R8.5`](#r85-cross-os-hardware-cjkrtl-desktop-qa--installersigning-hardening), [`R8.9`](#r89-windows-msix-packaging--microsoft-store-distribution), [`R8.11`](#r811-windows-authenticode-signing-after-beta), [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate) (`ar`/`he` RTL unlikely), [`R8.13`](#r813-older-macos-metal-device-lost-hardening--windows-console-suppression). Archived: [`r8.md`](history/roadmap/r8.md). |
| **R9** Scientific quality-of-life suite | Deferred | done (active scope) | Active items archived ([`r9.md`](history/roadmap/r9.md)); `R9.10`–`R9.11` deferred, `R9.13`/`R9.15` dropped ([scope](planning/qol-enhancements.md)). |
| **R10** Human-operable GUI & `65`-workflow completion | post-Beta / 1.0 | in progress | `65/65` automated workflows, `R10.29`–`R10.31`, `R10.34`–`R10.41` archived ([`r10.md`](history/roadmap/r10.md)). Open: [`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa), [`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate) (**1.0**); [`R10.32`](#r1032-desktop-workbench-authoring-welcome-hub-paste-transpose--sheet-lifecycle-ergonomics)–[`R10.33`](#r1033-advanced-importpaste-special-live-link-persistence--export-figure-options), [`R10.42`](#r1042-make-ordinary-copy-work-for-figures) (post-Beta / ungated). |
| **R11** Usable browser app | None | parked | Browser delivery and parity are unscheduled. See [scope](#r11-usable-browser-app) and [proposal](history/roadmap/r11.md). |
| **R12** User documentation, Pages site & workflow guides | Beta / post-Beta / 1.0 | in progress | Open: [`R12.1`](#r121-documentation-site-on-github-pages) (**Beta** live check); [`R12.2`](#r122-example-workflow-guides), [`R12.3`](#r123-functionality-and-methods-reference), [`R12.7`](#r127-desktop-application-user-guide), [`R12.8`](#r128-search-discoverability-for-the-pages-site). Archived: [`r12.md`](history/roadmap/r12.md). |
| **R13**, **R15**, **R19**–**R22** GUI overhaul, `WF-51`–`WF-65`, `D1` breadth, LOC reduction & interop | Beta / post-Beta | done | All items archived ([`r13.md`](history/roadmap/r13.md), [`r15.md`](history/roadmap/r15.md), [`r19.md`](history/roadmap/r19.md)–[`r22.md`](history/roadmap/r22.md)). |
| **R14** Releases & distribution | Beta / post-Beta | in progress | Open: [`R14.1`](#r141-beta-release-pipeline) (**Beta**); [`R14.4`](#r144-homebrew-tap-for-macos-post-beta)–[`R14.5`](#r145-mcp-bundle-mcpb-and-mcp-registry-listing-post-beta), [`R14.7`](#r147-software-citation-citationcff-zenodo-doi--versioned-methods-paragraph-post-beta), [`R14.8`](#r148-capture-a-beta-compatibility-baseline). Archived: [`r14.md`](history/roadmap/r14.md). |
| **R16** Core- and GUI-crate maintainability | None | in progress | `R16.1`–`R16.19` archived ([`r16.md`](history/roadmap/r16.md)). Open: [`R16.20`](#r1620-apply-graph-presets-through-one-engine-path). |
| **R17** Post-Beta adoption, interop & real-world polish | post-Beta | in progress | Open (external/hardware QA only): [`R17.2`](#r172-downstream-vector-and-document-export-interoperability)–[`R17.4`](#r174-live-llm-mcp-usability-trials-and-ergonomics-fixes). Archived: [`r17.md`](history/roadmap/r17.md). |
| **R23** Analytical, statistical, regression & formula breadth | Optional before Beta | in progress | Open: [`R23.3`](#r233-data-reduction-curve-calculus-unwired-transforms--chained-monte-carlo-simulation)–[`R23.6`](#r236-nonlinear-regression-constraints-derived-ci-transforms-equation-catalog-dsl-depth--theoretical-plotting-62) (non-blocking). `R23.1`–`R23.2` archived ([`r23.md`](history/roadmap/r23.md)). |
| **R24** Advanced graph formatting, layouts & visual audit | post-Beta (deferred) | todo | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta). |
| **R25** Imported analysis live recompute & interop accuracy | Beta / post-Beta | in progress (`R25.1` archived; `#71`–`#82` landed locally) | [`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate) (**Beta**) archived. [`R25.2`](#r252-imported-analysis-accuracy-gaps-post-beta)–[`R25.4`](#r254-interop-follow-ups-saving-rebuilt-graphs--post-test-cost-post-beta) (`#71`–`#82`) landed locally; [`R25.5`](#r255-probe-set-e-external-verification-for-experimental-archive-export-post-beta) tracks Probe Set E external verification of the `.prism` writer. |

**Gate summary:**
- **Alpha:** Released 2026-11-17 as [`v0.1.0-alpha.1`](https://github.com/HauserGroup/curvebook/releases/tag/v0.1.0-alpha.1).
- **Beta (hosted-only; no manual human step required):** All local Beta code is complete. Remaining Beta gates are [`R14.1`](#r141-beta-release-pipeline) (green hosted `ci.yml` on `main` + one signed rehearsal release) and [`R12.1`](#r121-documentation-site-on-github-pages) (live Pages smoke check). Desktop RTL (`ar`/`he`) support is **unlikely** and unscheduled.
- **1.0:** Recorded desktop & README walkthroughs ([`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa)), Windows/Linux smoke & VM QA ([`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate), [`R8.5`](#r85-cross-os-hardware-cjkrtl-desktop-qa--installersigning-hardening)), native-speaker review of shipped LTR/CJK `[Draft]` translations ([`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate)), and Windows Authenticode signing ([`R8.11`](#r811-windows-authenticode-signing-after-beta)).

---

## R8 Desktop & WebAssembly live shell, localization & `1.0` hardening

### R8.5 Cross-OS hardware, CJK/RTL desktop QA & installer/signing hardening
Owner: open · Status: in progress · Was: G13, M7 (**1.0**)

Windows MSIX/Store lives in [`R8.9`](#r89-windows-msix-packaging--microsoft-store-distribution); Apple signing in [`R14.1`](#r141-beta-release-pipeline); Windows Authenticode signing in [`R8.11`](#r811-windows-authenticode-signing-after-beta).

- [x] Verified local macOS universal `.dmg` packaging/validation (`plutil`, `codesign`, `verify.sh`, `check-app-specific.sh`), keyless Sigstore build-provenance attestations, and active `Release tags` / immutable-releases GitHub settings (2026-11-18).
- [ ] Complete Windows VM and Linux X11/Wayland VM (AppImage) QA runs. FreeBSD is Tier 2 CLI-only.

### R8.9 Windows MSIX packaging & Microsoft Store distribution
Owner: maintainers · Status: in progress · Was: Windows distribution planning (2026-11-16)

Separate Store channel (not a **1.0** gate). Store identity (`JakobSture.CurveBook`, `packaging/windows/store-identity.json`) is registered, hosted x64 Store package construction passed ([run `44301984148`](https://github.com/HauserGroup/curvebook/actions/runs/44301984148)), and [`docs/privacy.html`](privacy.html) is ready locally; builds/checks run on GitHub-hosted Windows runners.

- [x] Documented Store vs. self-signing ([`windows-signing.md`](release/windows-signing.md)), recorded Partner Center identity, verified hosted x64 Store MSIX construction (`MakeAppx` in run `44301984148`), and wrote [`privacy.html`](privacy.html).
- [ ] Finish Rust `xtask` MSIX packaging (`curvebook-platform` bounded subprocesses & atomic writes) for all supported architectures and optional bundle, staging desktop + CLI binaries, attributed icons, and licence notices without bundled fonts while keeping MSI outputs intact (`cargo xtask msix` and the x64 `Windows Store package` workflow are in place; additional architecture builds and bundling remain to verify/complete).
- [ ] Finalize the desktop package manifest with Partner Center identity, stable publisher, Store-compatible version mapping, document associations, and a tested CLI execution alias for MCP clients (keeping dev identity separate).
- [ ] Add opt-in test self-signing mode alongside Store-submission mode (manual `workflow_dispatch` Windows job creating an ephemeral runner cert, trusting only the public `.cer` for that disposable session, and uploading packages/public `.cer`/thumbprint/reports with no private keys published).
- [ ] Verify MSIX on GitHub-hosted Windows runners (manifest, signature/publisher, install/launch, CLI/MCP, open/save/export, upgrade/uninstall, MSI coexistence, app data outside read-only package dir, and WACK where supported), noting runner limitations and arranging remote interactive QA for visual/hardware checks.
- [ ] Add MSIX build/validation artefacts, checksums, and browser-dispatch download instructions to release CI (zero telemetry/egress; Store delivers updates; test signing kept separate from public releases).
- [ ] Complete Partner Center registration, listing/screenshots/privacy disclosures, certification submission, and record the published Store URL and a verified Store update (maintainer action).

### R8.11 Windows Authenticode signing (after Beta)
Owner: maintainers · Status: in progress · Was: split from `R8.10` 2026-11-18 · Depends on: maintainer Windows signing account; [`R14.1`](#r141-beta-release-pipeline) · Gate: **1.0** · Est. note: 4–8 h + account setup

Beta ships unsigned Windows installers (no `WINDOWS_CERTIFICATE*` / `AZURE_*` secrets exist yet).

- [x] Guarded Windows signing steps in [`.github/workflows/release.yml`](../.github/workflows/release.yml) with `github.event_name != 'schedule'` (2026-11-18).
- [ ] Create the protected `release` environment with required reviewers and move Apple + Windows signing credentials into it (never repository-wide secrets; deferred from Beta while all collaborators are admins). *(from R8.10)*
- [ ] Maintainer: set up Windows code signing (Azure Trusted Signing or CA cert with hardware/cloud-held key; prefer OIDC scoped to the `release` environment over stored secrets) and wire the `windows` job to use that environment for non-scheduled, non-Alpha runs.
- [ ] Authenticode-sign `curvebook.exe`, `curvebook-cli.exe`, and every `.msi` (`x64`, `arm64`) with RFC 3161 timestamps, verify every signature in CI (`signtool verify /pa` or `Get-AuthenticodeSignature`), and fail closed when credentials are missing on non-Alpha runs.
- [ ] Verify on clean Windows 11 `x64`/`arm64` machines (`R8.5` VMs) that the signed `.msi` shows the CurveBook publisher, record SmartScreen/Smart App Control behaviour, and update [`releasing.md`](release/releasing.md), [`get-started.md`](reference/get-started.md), and the release-notes template.

### R8.12 Desktop RTL GUI mirroring & native-speaker translation review (1.0 gate)
Owner: open · Status: todo · Was: localization & GUI spec audit 2026-11-24; RTL scope revised 2026-11-27 · Depends on: [`R15.5`](history/roadmap/r15.md#r155-default-desktop-egui-cutover-screenshot-refresh-and-beta-readiness) (done) · Gate: **1.0** · Est. note: external native-speaker review

**RTL scope note (2026-11-27):** Arabic (`ar`) and Hebrew (`he`) desktop GUI mirroring (along with `fa`/`ur`) is **unlikely** and unscheduled; existing `ar`/`he` catalog columns stay hidden behind `"en"` fallback in `normalize_beta_gui_locale`. The active **1.0** gate is native-speaker sign-off of the `13` shipped non-English LTR/CJK `[Draft]` locales.

- [ ] Complete native-speaker review of the `13` shipped non-English LTR/CJK `[Draft]` locales in `catalog.tsv` (`de`, `es`, `fr`, `it`, `nl`, `pl`, `pt-BR`, `ru`, `tr`, `ja`, `ko`, `zh-CN`, `zh-TW`), apply terminology/scientific-register fixes, and remove `[Draft]` markers as each locale is signed off.
- [ ] Update [`docs/evidence/localization.md`](evidence/localization.md) and [`docs/reference/troubleshooting.md`](reference/troubleshooting.md) as each locale clears review (keeping the explicit note that `ar`/`he` RTL desktop GUI support is unlikely / unscheduled).

### R8.13 Older-macOS Metal device-lost hardening & Windows console suppression
Owner: open · Status: in progress · Was: platform & GPU compatibility audit 2026-11-24 · Depends on: none · Gate: post-Beta · Est. note: 4–8 h

- [x] Added `CREATE_NO_WINDOW` (`crates/platform/src/process.rs`), `gui_window.rs` init/surface/device-lost native error dialogs and stderr diagnostics, and documented older-macOS Metal / CPU-rasterizer fallback in [`troubleshooting.md#gpu-graphics`](reference/troubleshooting.md#gpu-graphics).
- [ ] Track and adopt the upstream `wgpu-hal` Metal shader-version fix when updating `wgpu`.

---

## R9 Post-parity scientific quality-of-life suite

Deferred items are unscheduled; existing persisted-file compatibility remains supported ([`qol-enhancements.md`](planning/qol-enhancements.md)).

### R9.10 Zero-install client-side WASM viewer & virtual workspace folder (`QOL-10`)
Owner: maintainers · Status: deferred · Was: QOL-10, M8+ · Scheduling: no milestone assigned

- Existing `VirtualWorkspaceFolder` code remains supported; further collaborator-viewer and folder-workspace QoL work is deferred.

### R9.11 Unpacked Git-friendly `.curvebook.d/` directory & checkpoints (`QOL-11`)
Owner: maintainers · Status: deferred · Was: QOL-11, M8+ · Scheduling: no milestone assigned

- Existing `.curvebook.d/` I/O and named checkpoints remain supported; revisit only with evidence from labs using Git (comparing in-place directory editing against snapshot export from `.curvebook` archives).

---

## R10 Human-operable GUI & 50-workflow human completion

Automated five-stage completion of all `65` reference workflows (`WF-01`–`WF-65`), desktop import/export gaps (`R10.29`–`R10.30`), graph/image/gallery/linked-region parity fixes (`R10.31`), `.pzfx`/`.prism` naming (`R10.34`), Portfolio Gallery (`R10.35`), Navigator rail icons (`R10.36`), and desktop workflow simplification (`R10.37`–`R10.41`) are **done** and archived in [`history/roadmap/r10.md`](history/roadmap/r10.md).

**Binding rules:** (1) A step counts only when driven by raw pointer, wheel, keyboard, or IME events against drawn widgets (`EguiHumanPathDriver` or physical OS input; [pitfalls §6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)). (2) All wording, icons, and styling are original (`xtask {brands,cleanroom,assets}`); lowercase `".pzfx files"` and `".prism files"` are explicitly allowed and preferred (`AGENTS.md` §1).

### R10.13 Human-operable 50-workflow acceptance & manual QA
Owner: maintainers · Status: in progress · Was: Human-GUI audit 2026-11-15 · Est. note: 50–80 h · Depends on: [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate), [`R14.1`](#r141-beta-release-pipeline) · Gate: **1.0**

- [x] Automated `human_wf_*` suites (`65 / 65` five-stage complete), screenshot baselines (`cargo xtask screenshots --check`), and [`gui-workflows.md`](gui-workflows.md) §6.2 evidence table are complete and enforced by `cargo xtask status`.
- [ ] **Desktop (1.0):** Run and record a walkthrough of all 65 workflows (`WF-01`–`WF-65`, plus kinetic microplate/AUC spot-checks from [`R17.7`](history/roadmap/r17.md#r177-multi-block-tabular-import-standalone-auc-analysis-and-composable-microplate-mapping)) on the signed macOS RC build ([`R14.1`](#r141-beta-release-pipeline)) using computer-use mouse/screen or a manual human (never `--control`, MCP, `--event-script`, or `dispatch_gui_action`), including real native open/save/export dialogs and system clipboard. Begin by importing a workbook, editing a dose-response measurement, inspecting the updated fit, and exporting a figure ([`R10.37`](history/roadmap/r10.md#r1037-simplify-the-core-desktop-workflow)). File defects against new `R10` items; **1.0** ships only when every workflow completes.
- [ ] **README first-time reader (1.0, from [`R0.27`](history/roadmap/r0.md#r027-user-first-readme-overhaul-beta-gate)):** Record a walkthrough of [`README.md`](../README.md) by a first-time reader who is not a developer.

### R10.24 Windows & Linux desktop GUI smoke QA (1.0 gate)
Owner: maintainers · Status: in progress · Was: Beta GUI scope review 2026-11-18 · Est. note: 12–24 h + Windows/Linux desktops · Depends on: [`R14.1`](#r141-beta-release-pipeline), [`R10.23`](history/roadmap/r10.md#r1023-close-the-remaining-desktop-gui-gaps-beta-gate) (done), [`R15.5`](history/roadmap/r15.md#r155-default-desktop-egui-cutover-screenshot-refresh-and-beta-readiness) (done) · Gate: **1.0**

- [x] Defined the smoke walkthrough in [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md) and scoped FreeBSD as Tier 2 CLI-only (2026-11-18).
- [ ] **Windows 11:** run on `x64` from the unsigned `.msi` (record the SmartScreen prompt for release notes) at 100% and 200% scaling, and on `arm64` where hardware is available.
- [ ] **Linux `x86_64`:** run from the AppImage in Wayland and X11 sessions using the XDG file-chooser portal at 1x and 2x scaling.
- [ ] Execute via computer-use or manual human on real/virtual desktops (hosted runners have no interactive session; semantic harnesses do not count per [pitfalls §6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)), record OS/build/results in [`STATUS.md`](STATUS.md), and file regressions against new `R10` items.

### R10.32 Desktop workbench authoring, Welcome Hub, Paste Transpose & sheet-lifecycle ergonomics
Owner: open · Status: in progress · Was: desktop workbench spec audit 2026-11-24 · Depends on: none · Gate: post-Beta · Est. note: 16–28 h

- [x] **Slice 1:** inline `welcome.sample.error` handling, Floating Notes authoring commands/UI/tutorial notes (`sheet.{add,update,delete}FloatingNote`), one-click `Edit › Paste Transpose` (`table.pasteTranspose`) & interactive row sorting (`table.sortRows`), `Clone a Graph` `override_replicates`, synced `docs/commands.md`/`ui_catalog.rs`/16-locale strings, and `EguiHumanPathDriver` coverage.
- [ ] **Sheet-lifecycle ergonomics (Slice 2):** add cascading auto-title rename propagation in `crates/engine/src/cmd/sheet.rs` (`run_sheet_rename` updates linked auto-titled `ResultSheet` and `GraphSheet` titles while preserving user-edited `custom_title`s), and replace hard `Conflict` rejection when deleting a `GraphSheet` embedded on a `LayoutSheet` with an unassigned placeholder frame on the layout.
- [ ] **Recent files and folders (Slice 3):** add recently used files and folders to **Open a File** ([`R10.37`](history/roadmap/r10.md#r1037-simplify-the-core-desktop-workflow) owns Welcome entry points; extra clone-source tabs and curated portfolio projects are out of scope).
- [ ] Add `EguiHumanPathDriver` regression coverage, `crates/mcp/src/ui_catalog.rs` updates, and `16`-locale catalog entries for Slice 2–3 additions.

### R10.33 Advanced Import/Paste Special live-link persistence & Export Figure options
Owner: open · Status: in progress · Was: import/export spec audit 2026-11-24 · Depends on: [`R10.29`](history/roadmap/r10.md#r1029-desktop-import-and-export-gaps-beta-gate) (done) · Gate: post-Beta · Est. note: 14–22 h

- [ ] Persist `missing_sentinels`, `filter_pattern`, `ByRows` (`values_per_row` + `wrap_after_rows` for 96/384-well plate reshapes), and `ByColumns` stacking in `ImportFilterSpec` / `ImportPlacementSpec` (`crates/doc/src/links.rs`, `crates/transform/src/import.rs`) so block/plate reshapes work on live-linked imports as well as static pastes.
- [ ] Add `skipRowsUntil`, `skipRowsAfter`, `skipEveryRowWhere` (row omission vs exclusion), `decimateCols`, `renameTableMode` (`imported_filename` / `fromSourceRow1Based`), `<Info>...</Info>` / `<Notes>...</Notes>` tag and explicit row-range extraction in `ImportWizard` (`crates/ui-egui/src/egui_shell/import_wizard.rs`), and optional OS file-watcher refresh (`autoUpdateOnChange`) for `LinkSource::ExternalDelimitedFile`.
- [ ] Complete `Export Figure` options (`crates/ui-egui/src/egui_shell/app_modals.rs`, `crates/render/`): `Grayscale` and `1-bit Monochrome` color spaces, `JPG` and `BMP` raster output options, `Save as default`, and `Open folder after export` *(alpha-channel `transparent_bg` export for SVG/PNG/TIFF landed locally)*.

*(Completed desktop workflow simplification items `R10.37`–`R10.41` are archived in [`history/roadmap/r10.md`](history/roadmap/r10.md#r1037-simplify-the-core-desktop-workflow).)*

### R10.42 Make ordinary Copy work for figures
Owner: open · Status: todo · Was: Desktop simplification follow-up 2026-11-28 · Depends on: [`R10.40`](history/roadmap/r10.md#r1040-consolidate-graph-formatting-in-the-inspector) (done) · Gate: none

- [ ] Use the existing slide-friendly clipboard bundle for ordinary Copy on the active graph or layout (keeping native vector + bitmap representations), retire **Copy for Slides & Documents**, and use SVG export for explicit SVG output.
- [ ] Verify normal Copy for graphs and layouts, native paste paths in [`R17.2`](#r172-downstream-vector-and-document-export-interoperability), and ordinary inline-text, data-table, and result-table Copy.

---

## R11 Usable browser app

**Parked (`2026-11-27`).** Browser delivery and parity have no release milestone. The current host is a strict-CSP WebAssembly placeholder while core `wasm32-unknown-unknown` support and on-demand `cargo xtask wasm` checks continue.

See the [parked implementation and QA proposal](history/roadmap/r11.md) for `R11.1`–`R11.11`.

---

## R12 User documentation

**Rules:** `cargo run -p xtask --features docs-site -- docs-site` renders `docs/reference/` and typed registries into a script-free static HTML manual staged purely in CI (gitignored `target/docs-manual/` -> `_site/manual/`; [`R12.10`](history/roadmap/r12.md#r1210-generate-manual-html-purely-in-ci), [`R21.4`](history/roadmap/r21.md#r214-reduce-documentation-footprint-audit-bloat-and-generated-files)). Document desktop GUI paths only once covered by a passing five-stage `WorkflowRun` or `R10.30` test ([pitfalls §6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)), and prefer lowercase `".pzfx files"` / `".prism files"` (`AGENTS.md` §1).

### R12.1 Documentation site on GitHub Pages
Owner: maintainers · Status: in progress · Was: Maintainer request 2026-11-18 · Est. note: 24–40 h · Gate: **Beta**

- [x] Built the deterministic static manual generator (`xtask/src/docs_site/`), flat readability template (`R12.11`), navigation/A–Z index/glossary, registry-generated pages, CI-only staged publication (`R12.9`–`R12.10`, `R21.4`), `--check` policy/readability/CSP gates, and Beta landing-page / `README.md` links (2026-11-18..2026-11-27).
- [ ] Confirm [`.github/workflows/pages.yml`](../.github/workflows/pages.yml) deploys cleanly to <https://curvebook.org/>, run an automated live HTTP smoke check (every `sitemap.xml` URL and `/manual/latest/` returns `200`; internal docs such as `/ROADMAP.md` return `404`), and record the result in [`github-pages.md`](release/github-pages.md).

### R12.3 Functionality and methods reference
Owner: open · Status: in progress · Was: split from `R12.1` 2026-11-18 · Depends on: `R12.1`, [`R0.30`](history/roadmap/r0.md#r030-api-documentation-for-numerical-and-model-crates) · Gate: none

- [x] Authored neutral clean-room reference guides under `docs/reference/` (`concepts.md`, `tables.md`, `analyses.md`, `fitting.md`, `graphs.md`, `qol.md`) verified by `docs-site --check`, `brands`, and `cleanroom` (2026-11-18..2026-11-23).
- [ ] **One wording for reported values:** align each reported value description with its [`R0.30`](history/roadmap/r0.md#r030-api-documentation-for-numerical-and-model-crates) field doc (copy or generate; fix the field doc first where they disagree). *(from R0.30)*

### R12.2 Example workflow guides
Owner: open · Status: todo · Was: Maintainer request 2026-11-18; pilot scoped 2026-11-24 · Est. note: 35–55 h for pilot · Depends on: `R12.1`, `R12.3`, [`R12.4`](history/roadmap/r12.md#r124-automation-reference-mcp-cli-control-protocol-and-batch), **Beta** release · Gate: post-Beta

- [ ] Write task-named step-by-step workflow guides with MCP/CLI paths and GUI paths citing passing [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate)/[`R10.30`](history/roadmap/r10.md#r1030-human-path-tests-for-import-and-export-beta-gate) human-path tests (omitting test-only guard steps).
- [ ] **Pilot (5 guides):**
  1. *Convert `.prism` and `.pzfx` files to CSV* (`curvebook-cli info`/`convert`, `--sheet`, TSV/decimal commas, `.curvebook` conversion; extend `r12_8_pzfx_landing_page.rs`, cite `human_wf_import_export.rs`).
  2. *One-way ANOVA with Tukey, and exporting the results* (`WF-10`, `WF-24`, `WF-50` — diagnostics, Tukey/Dunnett, Welch, brackets/CLD, Kruskal–Wallis, CSV/JSON/methods/SVG/PDF export; cite `human_wf_import_export.rs`).
  3. *Fit a dose-response curve and find the EC50* (`WF-17`, `WF-36`, `WF-51`, `WF-52` — log X, 4PL/5PL, EC50 CI, interpolation, outlier badge, unstable parameters).
  4. *Kaplan–Meier survival with log-rank and number at risk* (`WF-21`, `WF-47`, `WF-53` — median survival, log-rank/pairwise tests, hazard ratio, number-at-risk table, caveats).
  5. *Make a publication figure* (`WF-24`, `WF-25`, `WF-27`, `WF-28` — graph/error-bar choice, CVD-safe palettes, two-panel layout from guides 2 & 3, sized export).
- [ ] **Pilot groundwork & executability:** define one page template (goal, seeded original datasets with `ASSETS.md`/`ATTRIBUTION.md` rows, steps, reading results linking `R12.3`, export), decide manual-section vs. top-level URLs, back every guide's MCP steps with a CI-run batch test, and link published guides from `README.md` and `get-started.md`.

### R12.7 Desktop application user guide
Owner: open · Status: todo · Was: Maintainer scope decision 2026-11-18 · Est. note: 32–56 h · Depends on: `R12.1`, `R12.3`, [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate), [`R10.30`](history/roadmap/r10.md#r1030-human-path-tests-for-import-and-export-beta-gate) · Gate: none

- [ ] Add a **Using the app** section covering workspace layout, navigator/sheets, menus/dialogs and keyboard shortcuts (generated from `UI_COMMANDS`), accessibility/screen-reader support, and how each `R12.3` capability is reached in the GUI.
- [ ] Cite a passing human-path test or recorded walkthrough in page source for every documented GUI path ([pitfalls §6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)), using clean-room screenshots (`cargo xtask screenshots`, attributed in `ASSETS.md`).

### R12.8 Search discoverability for the Pages site
Owner: open · Status: in progress · Was: Maintainer request 2026-11-23 · Est. note: 4–8 h · Depends on: `R12.1` · Gate: none

- [x] Added CI-generated `sitemap.xml`, canonical `/manual/latest/` URLs, Open Graph/Microdata, LLM indexes, and [`open-pzfx-files.html`](open-pzfx-files.html) (`r12_8_pzfx_landing_page.rs`, [`github-pages.md`](release/github-pages.md#search--ai-discoverability-metadata-r128-r1210-r214)).
- [ ] **Search Console:** verify `curvebook.org` and submit the sitemap *(maintainer action)*; revisit task-oriented analysis pages once `R12.2` starts ([`seo-actions.md`](release/seo-actions.md)).

---

## R14 Releases & distribution

`R14.1` is the single consolidated tracker for hosted Beta CI and release verification (`R0.6`, `R0.14`, `R0.24`, `R0.26`, `R0.28`, `R0.32`–`R0.36`, `R8.10`, `R14.2`–`R14.3`, `R14.6`, `R16.19`, `R17.1`, `R17.6`–`R17.7`, `R20.1`, `R22`).

### R14.1 Beta release pipeline
Owner: maintainers · Status: in progress · Was: merged 2026-11-18; consolidated 2026-11-28 · Est. note: 18–34 h · Depends on: Apple credentials (configured 2026-11-18) · Gate: **Beta**

- [x] **Download set, macOS signing, SBOM, release-scan, NIST cache & maintainer docs:** reduced Beta asset set (`--expect-beta-set`, Windows `x86` & web `.zip` dropped), per-job `release-scan`, CycloneDX SBOM + `actions/attest` (`R14.2`), fail-closed Developer ID signing/notarization with bounded `verify.sh` retries (`R14.3`), cached NIST StRD fetch, and updated [`releasing.md`](release/releasing.md) / [`get-started.md#verifying-downloads`](reference/get-started.md#verifying-downloads).
- [ ] **Hosted CI (`main`):** Confirm [`ci.yml`](../.github/workflows/ci.yml) passes on `main` (including `prune-caches` from [`R0.35`](history/roadmap/r0.md#r035-keep-the-ci-cache-under-the-repository-budget), `cargo xtask workflows`, and all locally-landed waves folded into `R14.1`), and record the run URL.
- [ ] **Signed rehearsal release:** Push or dispatch the matching prerelease tag (workspace `0.1.0-alpha.3` / `v0.1.0-alpha.3`, matching `Cargo.toml`) through [`release.yml`](../.github/workflows/release.yml) with Apple credentials active and confirm:
  - every build job, hosted `cargo deny`/`cargo about`, CycloneDX SBOM (`R14.2`), Windows `x64`/`arm64` `.msi` `release-scan` fix (`6cb67c0`), and separated macOS/Windows signing steps (`R0.36` / `GAP-05-02`) pass;
  - the asset list matches the declared Beta set (no `-windows-x86`, no web `.zip`);
  - the app, bundled CLI, and `.dmg` pass Developer ID signing, notarization, and stapling (`verify.sh` retries, `R14.3`);
  - every asset passes `gh attestation verify --signer-workflow HauserGroup/curvebook/.github/workflows/release.yml --source-ref refs/tags/v<version>` and `SHA256SUMS.txt`;
  - spot-check the downloaded draft `.dmg` with quarantine active locally (replacing the bespoke clean-runner upgrade workflow; document "uninstall Alpha first" for Windows `x86` upgrades if needed).
  Record the run URL, version, and asset list.

### R14.4 Homebrew tap for macOS (post-Beta)
Owner: maintainers · Status: todo · Was: Maintainer request 2026-11-24 · Depends on: [`R14.1`](#r141-beta-release-pipeline) · Gate: post-Beta · Est. note: 1–2 h

- [ ] Create public repository `HauserGroup/homebrew-tap` with `Casks/curvebook.rb` pointing at the signed/notarized universal `.dmg` and `SHA256SUMS.txt`, installing `CurveBook.app`, symlinking `curvebook-cli` onto `PATH`, and declaring `zap trash` paths matching [`privacy.html`](privacy.html).
- [ ] Document the per-release cask bump in [`releasing.md`](release/releasing.md) (keeping `curvebook`'s `release.yml` permissions/egress unchanged), add `brew install --cask hausergroup/tap/curvebook` to [`get-started.md`](reference/get-started.md) and [`README.md`](../README.md), and verify install/Gatekeeper/launch/CLI/uninstall on macOS *(submit to `Homebrew/homebrew-cask` after `1.0`)*.

### R14.5 MCP Bundle (`.mcpb`) and MCP Registry listing (post-Beta)
Owner: maintainers · Status: todo · Was: Maintainer request 2026-11-24 · Depends on: [`R14.1`](#r141-beta-release-pipeline) · Gate: post-Beta · Est. note: 4–6 h

- [ ] Add an `.mcpb` packaging template (`manifest.json` with `server.type: "binary"`, `args: ["mcp", "--workdir", "${user_config.workdir}"]`, `user_config` directory picker, attributed icon) and build per-platform `.mcpb` archives in `release.yml` reusing signed platform CLI binaries.
- [ ] Extend `cargo xtask release-scan`, `SHA256SUMS.txt`, and Sigstore attestations to unpack, verify, and attest `.mcpb` ZIPs.
- [ ] Add `server.json` discovery metadata, publish to the official MCP Registry, document one-click install in [`mcp-for-beginners.md`](mcp-for-beginners.md), and verify end-to-end in a desktop MCP client on macOS, Windows, and Linux.

### R14.7 Software citation: `CITATION.cff`, Zenodo DOI & versioned methods paragraph (post-Beta)
Owner: maintainers · Status: in progress (local code/UI/docs landed; Zenodo DOI pending Beta release) · Was: Maintainer request 2026-11-26 · Depends on: [`R14.1`](#r141-beta-release-pipeline) · Gate: post-Beta · Est. note: 8–12 h + Zenodo setup

Use Zenodo's concept DOI wherever text is fixed at build time (a release's own version DOI is minted only after Zenodo archives that release).

- [x] Landed single-source `CURVEBOOK_CITATION` (`crates/doc/src/citation.rs`), root [`CITATION.cff`](../CITATION.cff) + `cargo xtask version` / `docs-site` sync gates, `SoftwareAttribution` / `generate_methods_report_for_software` (`wasm32`-clean), desktop `app.cite` dialog (Help menu, About, Result Methods panel, 16 locales, human-path tested), script-free [`index.html`](index.html) `popover` citation card, and citation docs (`0d60ebe`, 2026-11-27).
- [ ] Enable the Zenodo GitHub integration (Zenodo/GitHub side only; no workflow permission/egress changes), publish one release through it, and record the minted concept DOI in `CURVEBOOK_CITATION.concept_doi`, `CITATION.cff`, and synced docs.
- [ ] Only after the DOI resolves: allow website copy saying CurveBook is easy to cite *(enforced by `check_software_citation_sync` in `xtask/src/docs_site/verify.rs`)*.
- [ ] Verify the DOI resolves to the latest release, GitHub shows "Cite this repository", and generated plain/Markdown/LaTeX methods paragraphs include the running version and DOI.

### R14.8 Capture a Beta compatibility baseline
Owner: open · Status: in progress · Was: Beta readiness review 2026-11-28 · Gate: none

- [x] Generated local rehearsal archive and batch recipe (`release_compatibility` test passing) and wired `packaging/macos/verify.sh` + `release.yml` to upload `compatibility-baseline-macos` (`c5f5f96`).
- [ ] Confirm the hosted capture on the Beta candidate, promote its archive and recipe into `apps/curvebook-cli/tests/fixtures/release_compatibility/`, and record the release run in [`ASSETS.md`](../ASSETS.md).

---

## R16 Core- and GUI-crate maintainability (no gate)

Completed maintainability items (`R16.1`–`R16.19`, including `R16.1` optional Tier 2 deferral notes) are archived in [`history/roadmap/r16.md`](history/roadmap/r16.md).

### R16.20 Apply graph presets through one engine path
Owner: open · Status: todo · Was: Desktop simplification follow-up 2026-11-28 · Depends on: [`R10.40`](history/roadmap/r10.md#r1040-consolidate-graph-formatting-in-the-inspector) (done) · Gate: none

- [ ] Give the engine one definition for each preset's graph kind, supported source types, arrangement, and series defaults (reused for graph creation and type changes; desktop supplies thumbnails and labels).
- [ ] Extend `graph.setKind` so a preset change validates and applies kind, arrangement, and series options in one engine operation, removing duplicate desktop preset construction and follow-up `graph.setSpec`/`graph.setSeries` calls.
- [ ] Verify equivalent preset results via desktop picker and headless commands for XY, grouped, histogram, and diagnostic graphs (one undo step on success; graph unchanged on rejection).

---

## R17 Post-Beta adoption, interoperability & real-world polish

Completed local items (`R17.1`, `R17.5`–`R17.7`) are archived in [`history/roadmap/r17.md`](history/roadmap/r17.md). Only external commercial-app, Windows/Linux hardware, and GUI-MCP-host QA checks remain open.

### R17.2 Downstream vector and document export interoperability
Owner: open · Status: in progress · Was: post-Beta prioritization 2026-11-23 · Gate: post-Beta

- [x] Verified SVG/PDF/EMF/PNG/TIFF locally across Inkscape, Poppler, Ghostscript, `pdflatex`, and `sips`; shipped `ui.clipboard.copyForSlides` (`407c855`, [`evidence/r17-2-export-interop.md`](evidence/r17-2-export-interop.md)).
- [ ] Verify exported figures and native vector/bitmap clipboard paste interactively in Adobe Illustrator, Microsoft Word, and Microsoft PowerPoint on macOS and Windows.

### R17.3 Real-hardware idle power and large-project responsiveness pass
Owner: open · Status: in progress · Was: post-Beta prioritization 2026-11-23 · Gate: post-Beta

- [x] Eliminated continuous macOS idle repaint loops, optimized frame/undo hot paths (`resolve_cached_scene`, `Arc<UndoEntryInner>`, O(1) `SingleCellDelta`), and recorded `--release` benchmarks (`057329e`, [`evidence/r17-3-idle-power-perf.md`](evidence/r17-3-idle-power-perf.md)).
- [ ] Measure physical hardware idle CPU/GPU power draw on Windows (Task Manager / WPR / Battery & Energy Usage) and Linux (`powertop` / laptop power meter) laptops.

### R17.4 Live-LLM MCP usability trials and ergonomics fixes
Owner: open · Status: in progress · Was: post-Beta prioritization 2026-11-23 · Gate: post-Beta

- [x] Ran scripted live stdio JSON-RPC workflows, compacted MCP responses/schemas, refreshed MCP docs (`82d9243`), and added regression coverage (`a06addb`, [`evidence/r17-4-mcp-usability.md`](evidence/r17-4-mcp-usability.md)).
- [ ] Run interactive live-LLM trials inside external GUI MCP client hosts (Claude Desktop, Cursor, Codex GUI integrations).

---

## R23 Analytical, statistical, regression & formula breadth (optional before Beta; non-blocking)

**Goal (decided 2026-11-26):** Close remaining analytical, statistical, multivariable regression, nonlinear modeling, curve-calculus, simulation, and formula gaps (`L0`–`L5` first, `D1` R `4.5.2`/`mpmath` oracles, `ALL_ANALYSIS_DESCRIPTORS`, thin UI wiring). Non-blocking for **Beta**; `R23.1`–`R23.2` archived in [`history/roadmap/r23.md`](history/roadmap/r23.md).

### R23.3 Data reduction, curve calculus, unwired transforms & chained Monte Carlo simulation
Owner: open · Status: in progress (headless L0–L5 core landed in `84ed032` / `c750756`; desktop GUI controls open) · Was: reference-coverage audit 2026-11-26 (Cluster 4a) · Depends on: none · Gate: optional before Beta (non-blocking) · Est. note: 20–32 h

- [x] Add standalone **`RowStatistics`** (`AnalysisKind` + `ALL_ANALYSIS_DESCRIPTORS`: per-row Totals, Means with SD/SEM/%CV/CI, Medians with Quartiles/Min–Max/Percentiles, and Geometric Means with GeoSD/CI, emitting an analyzable table + auto-graph) and standalone **`FractionOfTotal`** (row, column, grand, or all-three totals + exact/Wilson binomial proportion CIs, retiring dead `TransformKind::FractionOfTotal`). *(Headless core landed in `84ed032`.)*
- [x] Wire `apply_curve_calculus_to_sheet` (`crates/transform/src/curve.rs`) end-to-end as first-class XY analyses for **1st Derivative**, **2nd Derivative**, **Cumulative Integral**, and **Savitzky–Golay Smoothing** (coordinating directly with [`R19.2`](history/roadmap/r19.md#r192-high-usage-statistical-analyses--graph-families) smoothing). *(Headless core landed in `84ed032`; picker/UI polish in `c750756`.)*
- [x] Expose the 4 already-implemented `BaselineKind` variants (`ColumnsMean`, `Constant`, `RowRangeMean`, `FirstAndLastLinear`) through `TransformAnalysisSpec::RemoveBaseline` alongside paired every-other-column, OLS-with-X, Add/Multiply, and retain-unselected-columns options; add pharmacology linearizing presets (Eadie–Hofstee, Hanes–Woolf, Hill, Scatchard), `Interchange X and Y`, zero-concentration substitution, asymmetric 95% CI error-bar transform policy, and extended `Extract & Rearrange` options (`Complete Rows Only`, `Subject Variable`, `Custom Row Titles`, Contingency count variable). *(Headless core landed in `84ed032`.)*
- [x] Implement **Chained Monte Carlo Simulation** (deterministic seeded loop over $N$ iterations driving downstream analyses, tabulating hooked constants, evaluating `"Hit"` criteria into `Hits`/`Not Hits`/`All` tabs, and wiring `FitFlagRules::exclude_flagged_from_summary`), plus **Simulate $2 \times 2$ Contingency** (4 sampling designs) and random-effects/outlier Column simulation; back all new routines with `D1` R/SciPy oracles and bounded iteration budgets. *(Headless core & `D1` oracles landed in `84ed032`.)*
- [ ] Complete remaining desktop GUI controls & human-path suites for `RowStatistics`, `FractionOfTotal`, extended transforms, and `MonteCarloSimulation` (optional before Beta).

### R23.4 RM 2-/3-way sphericity, ANOVA completeness, consensus K-means, PCA depth & survival power
Owner: open · Status: in progress (headless L0–L5 core landed in `84ed032`; desktop GUI controls open) · Was: reference-coverage audit 2026-11-26 (Cluster 4b) · Depends on: none · Gate: optional before Beta (non-blocking) · Est. note: 22–36 h

- [x] Replace hardcoded `RmSphericityCorrection::None` in `crates/stats/src/anova/sheet/factorial.rs` with user-selectable Geisser–Greenhouse and Huynh–Feldt corrections on 2-way and 3-way RM ANOVA; add a 4-mode zero/negative REML variance-component policy, 2-way `"cells differing by only one factor"` + 3-tier family partitioning, preselected comparison pairs, 3-way all-8 RM factor combinations & `Consolidate Data`, Multifactor selective individual terms & `Swap direction`, and Spearman heteroscedasticity checks in 2-/3-way/Multifactor ANOVA. *(Headless core landed in `84ed032`.)*
- [x] Add a **K-Means 17-index consensus optimal-$k$ engine** (`Calinski–Harabasz`, `Davies–Bouldin`, `Dunn`, `Gap`, `Hartigan`, `Ball–Hall`, `Krzanowski–Lai`, etc.) with `Cluster metrics` tab and Gap plot, Hartigan–Wong and MacQueen K-means algorithms, K-means ANOVA summary tab, hierarchical clustering direction (`Rows`/`Cols`/`Both`) + independent scaling + cut-height clustering, and PCA custom eigenvalue / fixed-$k$ / cumulative-% retention + extra diagnostic matrix tabs. *(Headless core landed in `84ed032`.)*
- [x] Add **Survival Power Analysis** (`PowerTestFamily::LogRankSurvival`, Schoenfeld / Freedman log-rank sample-size, power, and detectable hazard-ratio solves + sensitivity grid) and write formal implementation specs in [`statistics-implementation.md`](implementation/statistics-implementation.md) and [`graphing-and-layouts.md`](implementation/graphing-and-layouts.md) for [`R19.2`](history/roadmap/r19.md#r192-high-usage-statistical-analyses--graph-families) Frequency Distribution/Histogram and Gardner–Altman Estimation Plots; verify all statistical outputs against `D1` R `4.5.2` oracles. *(Headless core, specs & `D1` oracles landed in `84ed032`.)*
- [ ] Complete remaining desktop GUI controls & human-path suites for `R23.4` options (optional before Beta).

### R23.5 Multivariable GLM (§5.4) & Cox PH regression completeness
Owner: open · Status: in progress (headless L0–L5 core landed in `84ed032`; desktop GUI controls open) · Was: reference-coverage audit 2026-11-26 (Cluster 3a; [`curve-fitting-implementation.md`](implementation/curve-fitting-implementation.md) §5.4) · Depends on: none · Gate: optional before Beta (non-blocking) · Est. note: 24–38 h

- [x] Implement [`curve-fitting-implementation.md`](implementation/curve-fitting-implementation.md) §5.4 on `GlmSpec` (`crates/doc/src/analysis.rs`, `crates/stats/src/regression.rs`): 2-way and 3-way interaction terms, polynomial powers ($X^2, X^3$) and $\sqrt{X}$ transforms, `include_intercept: bool`, nested GLM comparison (Extra-SS *F* / deviance LRT / $\Delta\text{AIC}_c$), linear observation weights, Poisson Pearson dispersion & quasi-Poisson / sandwich SE scaling, row-level leverage / Cook's $D$ / DFBETAs / residual plots, automatic out-of-sample row prediction (blank $Y$), text 2-level outcomes, configurable logistic classification cutoff, profile-likelihood vs. Wald CIs, SE of OR/IRR, parameter correlation heatmap, and Multiple Logistic diagnostic graphs. *(Headless core & `D1` oracles landed in `84ed032`.)*
- [x] Extend Cox PH & Kaplan–Meier (`crates/stats/src/survival.rs`): 2-/3-way interactions and predictor transforms in Cox PH, covariate-profile predicted survival curves, nested Cox likelihood-ratio model comparison, Cox VIF & parameter correlation matrix, Cox–Snell and covariate residual plots, configurable event/censoring codes & `"Treat other values as"` (enabling reverse-KM median follow-up via manual code swap), `MultipleVariables` multi-status/multi-grouping KM, and ratio of median survival + CI; verify every routine against `D1` R `4.5.2` (`stats::lm`, `stats::glm`, `survival::coxph`, `confint`) oracles. *(Headless core & `D1` oracles landed in `84ed032`.)*
- [ ] Complete remaining desktop GUI controls & human-path suites for GLM §5.4 and Cox PH extensions (optional before Beta).

### R23.6 Nonlinear regression constraints, derived-CI transforms, equation catalog, DSL depth & theoretical plotting (§6.2)
Owner: open · Status: in progress (headless L0–L5 core landed in `84ed032`; desktop GUI controls open) · Was: reference-coverage audit 2026-11-26 (Cluster 3b; [`curve-fitting-implementation.md`](implementation/curve-fitting-implementation.md) §6.2) · Depends on: none · Gate: optional before Beta (non-blocking) · Est. note: 24–40 h

- [x] Add **relational parameter-vs-parameter inequality constraints** ($\theta_a > \theta_b$, e.g. `KFast > KSlow`, `KdLo > KdHi`), **derived-scalar SE/CI propagation** (extending `DerivedScalar` with delta-method / monotonic-endpoint CIs) and **`Y[expr]` / `X[expr]` curve-evaluation syntax** in `[Transforms]`, custom equation **`[Constraints]` block** (including mandatory-constant prompts), `"Clone built-in equation"`, persistent cross-project **User Equation Library**, and **`MultipleVariables` unknown interpolation** (retaining blank-$X$ / blank-$Y$ rows in `crates/fit/src/types.rs`). *(Headless core landed in `84ed032`.)*
- [x] Add the 7 missing modern built-in equations (`Padé (1,1)` approximant, `Horizontal line`, `Semilog X-linear / Y-log`, `Sum of two Lorentzians`, 3 fixed-scale `Cumulative Gaussian` forms) and 12 legacy reparameterizations (for `.pzfx` backward compatibility); resolve the 8 built-in parameterization divergences (`operational_model_agonist` `<A>` vs `<~A>`, `5PL`, `two_sites_fit_ki` `HotKdHi`/`HotKdLo`, `association_kinetics_one_conc`, `allosteric_ec50_shift`, `lorentzian` HWHM vs FWHM, wave `Wavelength`, and `LogisticGrowth`/`GompertzGrowth` inflection-point derived transforms) via clean additive IDs/aliases without breaking existing saved projects. *(Headless core landed in `84ed032`.)*
- [x] Close custom DSL syntax & diagnostic gaps (`Y' = ...`, `Y[0]`, `[]`/`{}` grouping, `\` line continuation, stepped `<A:J,3>` and multi-letter `<AA>` selectors, variadic `AND`/`OR`, missing aliases, Adjusted/Weighted $R^2$, RMSE, Poisson pseudo-$R^2$/dispersion, `HomoscedasticityPlot`, `ActualVsPredictedPlot`, `ResidualVsRowPlot`), and implement [`curve-fitting-implementation.md`](implementation/curve-fitting-implementation.md) §6.2 multi-dataset Info-hooked continuous ($z, t, F, \chi^2$) tail-shading and discrete (`Binomial`, `Poisson`) PMF plotting (`Plot a function`), backed by `D1` R `4.5.2` and `mpmath` oracles. *(Headless core & `D1` oracles landed in `84ed032`.)*
- [ ] Complete remaining desktop GUI controls & human-path suites for `R23.6` options (optional before Beta).

---

## R24 Advanced graph formatting, layouts & visual audit (post-Beta deferral)

### R24.1 Advanced graph formatting, axes, scale bars, heatmaps & multivariate visuals (post-Beta)
Owner: open · Status: todo · Was: reference-coverage audit 2026-11-26 (Cluster 1; deferred post-Beta) · Depends on: **Beta** release · Gate: post-Beta (deferred) · Est. note: 40–65 h

- [ ] Extend `AxisSpec` and `Format Axes`: general reversed axis direction, hidden axes paired with L-shaped **Scale Bars**, `First tick` starting offset, independent axis show/hide, separate Major vs. Minor gridlines, tick length, tick prefix/suffix (with sign placement) & manual decimals, `"Show INSTEAD OF regular ticks"`, hooked `AdditionalTick` (`HookSource`), reference-line z-order (`over data`), Origin Placement presets (`Lower-Left/Right`, `Upper-Left/Right`, `Custom (X0, Y0)`), graph aspect presets (`Tall`/`Wide`/`Square`), and `Format Axes > Titles & Fonts`.
- [ ] Extend `GraphSpec` and `Format Graph`: independent plot-area fill & axis color, custom user-defined named Color Schemes, bar/box/violin/shape fill patterns & hatching, per-dataset heterogeneous Grouped bar arrangements, custom bar baseline $\ne 0$, granular bar spacing %, bar/point value annotations, connecting-line `"gap at symbols"`, XY per-dataset row skipping, subset bulk editing (`Select Datasets…`), reset individual point formatting, independent canvas axis-length drag vs. proportional `Resize Graph`, multi-table compound graph UI (`SeriesSpec::source_sheet_id`), cross-file/recent-donor `ApplyStyleFrom`, and wiring dead visual fields (`ScatterAndLine::area_fill`, `KaplanMeierStep::show_all_points`, `Sheet::color_tag`).
- [ ] Extend Heatmaps, Multivariate graphs, Survival & Post-hoc overlays: heatmap square-cell lock, cell borders, group-separator gaps, 3-stop diverging midpoint, `'×'` missing/excluded marker, and **2D categorical aggregation** (`Count`/`Mean`/`Median`/`SD`/`Sum`); MV bubble sizing modes (smallest-only/largest-only/categorical, clamp-vs-omit, 3-circle & combined fill+size legends, decoupled grouping & configurable CI level on Confidence Ellipses/Convex Hulls); MV categorical summary lines / error bars / before–after strips; `Format Number at Risk Table`; CLD outside-graph/direction/numeric modes; and `PairwiseBracketSpec` custom prefix & split asterisk/text sizes.

### R24.2 Sheet freezing, figure layouts, printing & lab preferences (post-Beta)
Owner: open · Status: todo · Was: reference-coverage audit 2026-11-26 (Cluster 6; deferred post-Beta) · Depends on: **Beta** release · Gate: post-Beta (deferred)

- [ ] Scope snapshot freezing on result and graph sheets.
- [ ] Improve figure layout with shared legends, bulk resize, panel and legend positioning, ruler guides, and reverse legend order.
- [ ] Add paginated Data/Info/Results table printing, pure-black print mode, cell background highlighting, extended raster/vector export formats (CMYK TIFF, 8-bit indexed RGB / PackBits TIFF, Grayscale SVG, multi-page PDF batch bundling, export-time width scaling), and lab standardization (read-only locked teaching-lab prefs, shared lab templates and equation folders, and rich application defaults beyond `settings.md`).

General-purpose drawing, Gallery contact sheets, and tiled poster printing are dropped. Reconsider applying a pipeline to populated tables or introducing a `.cbmethod` format only if labs report a gap after using templates and pipeline cloning under [`R10.37`](history/roadmap/r10.md#r1037-simplify-the-core-desktop-workflow).

### R24.3 Workflow specification backlog & full visual parity audit (post-Beta)
Owner: open · Status: todo · Was: reference-coverage audit 2026-11-26 (Cluster 7; deferred post-Beta) · Depends on: **Beta** release · Gate: post-Beta (deferred) · Est. note: 16–28 h

- [ ] Write clean-room functional specifications for remaining un-specced Series 02–06 statistical/graphing workflows (including contingency `1/OR` + Row/Col/Total % sub-tables + $N > 1{,}000{,}000$ automatic Fisher-to-Chi-square fallback, and linear regression `ReplicateFitMode`).
- [ ] Complete the full visual parity audit beyond the 13-frame pilot across desktop surfaces (`egui 0.37`), recording neutral clean-room findings and triaging any actionable regressions into follow-up items.

---

## R25 Imported analysis live recompute & interop accuracy

[`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate) (**Beta**) promoted 10 corpus-verified `.prism` analysis designs to live recompute with transient disagreement warnings and snapshot fallback (`includeInteractionTerm: false` translates to `max_interaction_order = 1` and stays unpromoted). Follow-up issues `#71`–`#82` below landed locally; remaining unpromoted designs stay read-only snapshots until promoted via corpus re-verification into `VERIFIED_ANALYSIS_DESIGNS` (cached `.prism` values stay a consistency check, never ground truth `D1`).

### R25.2 Imported analysis accuracy gaps (post-Beta)
Owner: open · Status: done locally (`#71`–`#75` landed in `1f91aa1..3ea3d49`; promotion into `VERIFIED_ANALYSIS_DESIGNS` requires corpus re-verification) · Was: `R22.5` follow-up corpus sweep 2026-11-27 · Depends on: [#69](https://github.com/HauserGroup/curvebook/pull/69) · Gate: post-Beta · Est. note: 24–48 h

Explain each disagreement against published references and either fix CurveBook, translate a missing option, or document a method difference; never tune CurveBook output to match cached values.

- [x] Mann-Whitney p-values ([#71](https://github.com/HauserGroup/curvebook/issues/71)) *(landed in `1f91aa1`)*.
- [x] Kruskal-Wallis with Dunn post-tests ([#72](https://github.com/HauserGroup/curvebook/issues/72)) *(landed in `3f78f48`)*.
- [x] Two-way repeated-measures ANOVA, including the untranslated sphericity setting ([#73](https://github.com/HauserGroup/curvebook/issues/73)) *(landed in `9f5ec26`)*.
- [x] Nonlinear regression constraints, initial values and outlier settings ([#74](https://github.com/HauserGroup/curvebook/issues/74)) *(landed in `05a1d0a`)*.
- [x] Normality-test statistics as result scalars, so they can be verified ([#75](https://github.com/HauserGroup/curvebook/issues/75)) *(landed in `3ea3d49`)*.

### R25.3 Imported analysis translation coverage (post-Beta)
Owner: open · Status: done locally (`#76`–`#79` landed in `0340e6c..eed3545`) · Was: `R22.5` follow-up corpus sweep 2026-11-27 · Depends on: [#69](https://github.com/HauserGroup/curvebook/pull/69); [`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate) (done, pairwise crosswalk for [#77](https://github.com/HauserGroup/curvebook/issues/77)) · Gate: post-Beta · Est. note: 16–30 h

- [x] Selected-pairs post-test families ([#76](https://github.com/HauserGroup/curvebook/issues/76)) *(landed in `1d6ff20`)*.
- [x] Mapping of the `BONFERRONI_SIDAK` post-test identifier ([#77](https://github.com/HauserGroup/curvebook/issues/77)) *(landed in `0340e6c`)*.
- [x] Control-vs-all post-tests beyond one-way Dunnett ([#78](https://github.com/HauserGroup/curvebook/issues/78)) *(landed in `a28cb4f`)*.
- [x] Data-transform functions written as expressions ([#79](https://github.com/HauserGroup/curvebook/issues/79)) *(landed in `eed3545`)*.

### R25.4 Interop follow-ups: saving, rebuilt graphs & post-test cost (post-Beta)
Owner: open · Status: done locally (`#80`–`#82` landed in `884c488..b6c7155`) · Was: compatibility scorecard review 2026-11-27 · Depends on: none · Gate: post-Beta · Est. note: 16–28 h

- [x] Imported projects that cannot be saved as `.curvebook` files because of an archive security limit ([#80](https://github.com/HauserGroup/curvebook/issues/80)) *(landed in `884c488`)*.
- [x] Basic editable graphs rebuilt from each `.prism` graph's `inputDataSets`, without decoding binary graph blobs ([#81](https://github.com/HauserGroup/curvebook/issues/81)) *(landed in `6b45af5`)*.
- [x] Per-pair p-value cost in large post-test families ([#82](https://github.com/HauserGroup/curvebook/issues/82)) *(landed in `b6c7155`)*.

### R25.5 Probe Set E external verification for experimental archive export (post-Beta)
Owner: open · Status: todo · Was: `.prism` writer Probe Set D follow-up 2026-11-29 · Depends on: experimental `.prism` writer fixes (Set D) · Gate: post-Beta

Verify the Set D wire-format fixes in external `.prism` readers before deciding whether to promote data-only `.prism` export out of `--experimental` and into the desktop GUI (`File › Export › .prism file…`):

- [ ] Generate and run a compact **Probe Set E** pack directly from `curvebook-cli export --experimental` (without hand-edited patches) covering every Set D fix: inferred fractional `decimalsLength` (floats without integer rounding, pure integers without trailing `.00`, integer `N` subcolumns), `MultipleVariables` (`VariableDataSet` text/categorical/continuous columns and `categories`), `Nested` and `Grouped` per-group subcolumn titles (`DATASETS_USES_OWN_TITLES`), generated `series` X (`SeriesReplicate`), `timeSpan` X (`hh:mm:ss` CSV values and Title-Case units), `y_plus_minus` (`+Error`/`-Error`) vs. `y_high_low` (Upper/Lower Limits), non-overlapping rich-text title partitions, and data-sheet `FloatingNote` entries (plus optional `date` / `y_errorBar` X edge cases).
- [ ] Record the Probe Set E verification results in [`docs/evidence/interop-format-notes.md`](evidence/interop-format-notes.md) and [`docs/pzfx-format-specification.html`](pzfx-format-specification.html) (keeping clean-room boundaries: zero vendor screenshots or fixtures in the repository).
- [ ] If Probe Set E passes cleanly in external `.prism` readers, decide whether to un-gate data-only `.prism` export (`File › Export › .prism file…` with the same preflight summary and `ExportReport` pattern as `.pzfx`, while keeping analyses, graphs, and layouts documented as CurveBook-only).

---

## Order and dependencies

Active tracks only; see [earlier sequencing](history/roadmap.md#earlier-sequencing) for completed work.

| Track | Open items | Depends on | Target gate |
|---|---|---|---|
| **Beta hosted checks & rehearsal** | [`R14.1`](#r141-beta-release-pipeline), [`R12.1`](#r121-documentation-site-on-github-pages) | Apple credentials (configured); all local Beta code complete | **Beta** |
| **Beta compatibility baseline** | [`R14.8`](#r148-capture-a-beta-compatibility-baseline) | Beta candidate artifact from [`R14.1`](#r141-beta-release-pipeline) | None (capture at Beta) |
| **Optional pre-Beta analytical wave** | [`R23.3`](#r233-data-reduction-curve-calculus-unwired-transforms--chained-monte-carlo-simulation)–[`R23.6`](#r236-nonlinear-regression-constraints-derived-ci-transforms-equation-catalog-dsl-depth--theoretical-plotting-62) (headless core landed locally; GUI controls open) | Coordinates with [`R19.2`](history/roadmap/r19.md#r192-high-usage-statistical-analyses--graph-families) (done) | Optional before **Beta** |
| **Desktop & engine simplification follow-ups** | [`R16.20`](#r1620-apply-graph-presets-through-one-engine-path), [`R10.42`](#r1042-make-ordinary-copy-work-for-figures) | [`R10.40`](history/roadmap/r10.md#r1040-consolidate-graph-formatting-in-the-inspector) (done) | None |
| **Post-Beta distribution & citation** | [`R14.4`](#r144-homebrew-tap-for-macos-post-beta), [`R14.5`](#r145-mcp-bundle-mcpb-and-mcp-registry-listing-post-beta), [`R14.7`](#r147-software-citation-citationcff-zenodo-doi--versioned-methods-paragraph-post-beta) | [`R14.1`](#r141-beta-release-pipeline) | Post-**Beta** |
| **Post-Beta guides & search** | [`R12.2`](#r122-example-workflow-guides), [`R12.3`](#r123-functionality-and-methods-reference), [`R12.7`](#r127-desktop-application-user-guide), [`R12.8`](#r128-search-discoverability-for-the-pages-site) | `R12.1`, **Beta** release | Post-**Beta** / **1.0** |
| **Post-Beta polish & external QA** | [`R8.13`](#r813-older-macos-metal-device-lost-hardening--windows-console-suppression), [`R10.32`](#r1032-desktop-workbench-authoring-welcome-hub-paste-transpose--sheet-lifecycle-ergonomics)–[`R10.33`](#r1033-advanced-importpaste-special-live-link-persistence--export-figure-options), [`R17.2`](#r172-downstream-vector-and-document-export-interoperability)–[`R17.4`](#r174-live-llm-mcp-usability-trials-and-ergonomics-fixes) | Independent (external apps/hardware for `R17.2`–`R17.4`) | Post-**Beta** |
| **Post-Beta analytical & graphing backlog** | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta) | **Beta** release | Post-**Beta** |
| **Post-Beta imported-analysis accuracy & interop** | [`R25.2`](#r252-imported-analysis-accuracy-gaps-post-beta)–[`R25.4`](#r254-interop-follow-ups-saving-rebuilt-graphs--post-test-cost-post-beta) (done locally; corpus promotion check open), [`R25.5`](#r255-probe-set-e-external-verification-for-experimental-archive-export-post-beta) (Probe Set E `.prism` export verification) | [#69](https://github.com/HauserGroup/curvebook/pull/69); [`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate) (done) | Post-**Beta** |
| **1.0 desktop QA, signing & translations** | [`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa), [`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate), [`R8.5`](#r85-cross-os-hardware-cjkrtl-desktop-qa--installersigning-hardening), [`R8.11`](#r811-windows-authenticode-signing-after-beta), [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate) (`ar`/`he` RTL unlikely) | [`R14.1`](#r141-beta-release-pipeline) | **1.0** |
| **Microsoft Store (MSIX)** | [`R8.9`](#r89-windows-msix-packaging--microsoft-store-distribution) | Packaging independent; submission needs `R14.1`, `R8.5`, `R10.13` | Store channel |

**Open decisions:** `R14.2` CI runner egress allowlist.
---

## Release Gates

Legacy `G1`–`G14`, `Slice 0`, `S1`–`S2`, `M0`–`M8+`, and `#known-defects` records live in [`history/legacy-ids-and-defects.md`](history/legacy-ids-and-defects.md). Under [`R0.21`](history/roadmap/r0.md#r021-strict-alpha-branding-and-asset-provenance-gate), [`R12.8`](#r128-search-discoverability-for-the-pages-site), and [`R10.34`](history/roadmap/r10.md#r1034-main-gui-file-extension-naming-for-imported-project-files-beta-gate), lowercase `".pzfx files"` and `".prism files"` are allowed and preferred on user-facing surfaces; all other third-party names stay excluded (`cargo xtask brands`).

| Release Gate | Required Items | Status |
|---|---|---|
| **Alpha** | `R7.3`, `R7.4`, `R0.20`, `R0.21` | **Released 2026-11-17** as [`v0.1.0-alpha.1`](https://github.com/HauserGroup/curvebook/releases/tag/v0.1.0-alpha.1). |
| **Human GUI workflows** | `R10.23`, `R15.1`–`R15.10`, `R13.1`–`R13.10`, `R10.25`–`R10.28` (**Beta**); `R10.13`, `R10.24` (**1.0**) | **Beta automated gate done (`65 / 65` five-stage `EguiHumanPathDriver` runs).** Recorded human/computer-use walkthroughs (`R10.13`, `R10.24`) remain **1.0**. |
| **Beta** | **Alpha** + `R0.27`, `R0.36`, `R5.4`, `R10.23`, `R10.25`–`R10.30`, `R10.34`, `R12.4`–`R12.5`, `R13`, `R15`, `R20.19`, `R22`, `R25.1` (done) + [`R14.1`](#r141-beta-release-pipeline), [`R12.1`](#r121-documentation-site-on-github-pages) | **Local code complete; hosted checks open:** green `ci.yml` on `main`, `v0.1.0-alpha.3` / signed rehearsal release (`R14.1`), and live Pages HTTP smoke check (`R12.1`). Zero manual human steps. |
| **1.0** | **Beta** + [`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa), [`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate), [`R8.5`](#r85-cross-os-hardware-cjkrtl-desktop-qa--installersigning-hardening), [`R8.11`](#r811-windows-authenticode-signing-after-beta), [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate) (LTR/CJK native review, with `ar`/`he` RTL unlikely) | Open for full release after Beta. |

---

## Parked

Items explicitly deferred or unlikely:

- **Browser delivery and parity:** unscheduled under [`R11`](#r11-usable-browser-app).
- **Arabic (`ar`) & Hebrew (`he`) desktop RTL GUI mirroring:** **unlikely / unscheduled** (`fa`/`ur` likewise unscheduled); existing `ar`/`he` catalog columns stay hidden behind `"en"` fallback ([`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate)).
- **Translated READMEs:** deferred beyond initial `1.0` ([`R0.27`](history/roadmap/r0.md#r027-user-first-readme-overhaul-beta-gate)).
- **Plugin SDK / dynamic plugins:** deferred (`L0`–`L7` workspace stays self-contained with `#![forbid(unsafe_code)]`).
- **Multi-project in-window document tabs & multi-window tiling:** deferred post-`1.0` ([`gui-layout-spec.md`](planning/gui-layout-spec.md) §3.1).
- **External public-source teaching-workflow & pain-point corpus mining:** deferred (local corpora stay outside the tracked repository).

---

## Completed roadmap items

Each milestone links to its archive file and verification records.

| Milestone archive | Completed items |
|---|---|
| [R0 Align with house principles](history/roadmap/r0.md#r0-align-with-house-principles) | [`R0.1`](history/roadmap/r0.md#r01-governance-agent--contributor-docs)–[`R0.22`](history/roadmap/r0.md#r022-supply-chain-advisory-coverage-and-focused-contributor-guides), [`R0.24`](history/roadmap/r0.md#r024-bounded-tcp-fixtures-and-staged-ci)–[`R0.36`](history/roadmap/r0.md#r036-full-workspace-gap--delta-audit-remediation-beta-gate) (`R0.6`/`R0.14`/`R0.24`/`R0.26`/`R0.28` merged into `R14.1`; `R0.32`–`R0.36` hosted checks folded into `R14.1`; `R0.27` 1.0 walkthrough in `R10.13`) |
| [R1 Workspace, numerical foundations & NIST StRD oracle](history/roadmap/r1.md#r1-workspace-numerical-foundations--nist-strd-oracle) | [`R1.1`](history/roadmap/r1.md#r11-layered-workspace--clean-room-quality-gates)–[`R1.2`](history/roadmap/r1.md#r12-ieee-754-foundations-special-functions-linear-algebra--nist-strd--d1-corpus) |
| [R2 Typed data tables, reactive DAG, persistence & legacy import](history/roadmap/r2.md#r2-typed-data-tables-reactive-dag-persistence--legacy-import) | [`R2.1`](history/roadmap/r2.md#r21-palettes-8-typed-table-archetypes-subcolumns--dependency-links)–[`R2.4`](history/roadmap/r2.md#r24-clean-room-prism--pzfx-project-import-with-authoritative-cell-budget) |
| [R3 Core biostatistics, ANOVA/REML, survival, contingency, ROC & multivariate](history/roadmap/r3.md#r3-core-biostatistics-anovareml-survival-contingency-roc--multivariate) | [`R3.1`](history/roadmap/r3.md#r31-descriptive-statistics-normality-battery-outliers--two-group-tests)–[`R3.7`](history/roadmap/r3.md#r37-cox-ph-exact-ties-per-risk-set-stability--large-span-baptistapike-cis) |
| [R4 Nonlinear regression solver, equation library & custom DSL/ODE](history/roadmap/r4.md#r4-nonlinear-regression-solver-equation-library--custom-dslode) | [`R4.1`](history/roadmap/r4.md#r41-damped-lm-solver-weighting-robustrout-shared-globals-profile-cis--aiccflrt)–[`R4.6`](history/roadmap/r4.md#r46-fitting-method-fidelity-fixes-from-the-d1-citation-pass) |
| [R5 Publication graphing, vector export & Page Layouts](history/roadmap/r5.md#r5-publication-graphing-vector-export--page-layouts) | [`R5.1`](history/roadmap/r5.md#r51-scientific-scene-compiler-rich-typography-nonlinearbroken-axes--brackets)–[`R5.4`](history/roadmap/r5.md#r54-native-binary-os-vector-clipboard-interactive-print-dialogs--live-layout-drag-snap) |
| [R6 Multiple Variables workflows, Calculated Variables & Multifactor ANOVA](history/roadmap/r6.md#r6-multiple-variables-workflows-calculated-variables--multifactor-anova) | [`R6.1`](history/roadmap/r6.md#r61--calculated-variables-role-locking--level-ordering)–[`R6.3`](history/roadmap/r6.md#r63-window-clauses-over-where-order-by-rows--conditional-aggregations) |
| [R7 Headless automation, CLI, `--control`, MCP & performance budgets](history/roadmap/r7.md#r7-headless-automation-cli---control-mcp--performance-budgets) | [`R7.1`](history/roadmap/r7.md#r71-slice-0-headless-cli---control-tcp-jsonl--mcp-server)–[`R7.4`](history/roadmap/r7.md#r74-accessible-mcp-guide-and-minimal-readme) |
| [R8 Desktop & WebAssembly live shell, localization & `1.0` hardening](history/roadmap/r8.md#r8-desktop--webassembly-live-shell-localization--10-hardening) | [`R8.1`](history/roadmap/r8.md#r81-pure-rust-uiapp-shell-software-rgba-compositor-hidpirtl-input--webworkspacehost)–[`R8.4`](history/roadmap/r8.md#r84-live-wasm32-unknown-unknown-trunk-webgpuwebgl2-browser-hosting), [`R8.6`](history/roadmap/r8.md#r86-semantic-ui-inspection-gui-mcp-toolset--strict---gui-only-lock)–[`R8.8`](history/roadmap/r8.md#r88-clean-room-28-workflow-gui_only-acceptance-suite), [`R8.10`](history/roadmap/r8.md#r810-signed-macos-installers--download-verification-beta-gate) *(merged)* |
| [R9 Post-parity scientific quality-of-life suite](history/roadmap/r9.md#r9-post-parity-scientific-quality-of-life-suite) | [`R9.1`](history/roadmap/r9.md#r91-non-destructive-table-archetype-conversion-qol-1)–[`R9.9`](history/roadmap/r9.md#r99-live-color-vision-deficiency--grayscale-canvas-preview-qol-9), [`R9.12`](history/roadmap/r9.md#r912-categorical--continuous-table-analysis-completions-qol-12), [`R9.14`](history/roadmap/r9.md#r914-experimental-subject-randomization--random-subset-sampling-qol-14), [`R9.16`](history/roadmap/r9.md#r916-live-best-fit-tex-equation-annotations-equations-only-qol-16)–[`R9.17`](history/roadmap/r9.md#r917-extended-multivariable-clustering-glm--statistical-graphing-gui_only-acceptance-suite-qol-17); dropped `R9.13`, `R9.15` |
| [R10 Human-operable GUI & 50-workflow human completion](history/roadmap/r10.md#r10-human-operable-gui--50-workflow-human-completion) | [`R10.1`](history/roadmap/r10.md#r101-interactive-chrome-architecture-decision--spike)–[`R10.12`](history/roadmap/r10.md#r1012-import--paste-special-and-linked-region-provenance), [`R10.14`](history/roadmap/r10.md#r1014-external-branding-exclusion-sweep--gate)–[`R10.23`](history/roadmap/r10.md#r1023-close-the-remaining-desktop-gui-gaps-beta-gate), [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate)–[`R10.31`](history/roadmap/r10.md#r1031-desktop-graph-image-gallery--linked-region-ui-parity-fixes), [`R10.34`](history/roadmap/r10.md#r1034-main-gui-file-extension-naming-for-imported-project-files-beta-gate)–[`R10.41`](history/roadmap/r10.md#r1041-simplify-workspace-layout-and-result-navigation) |
| [R12 User documentation](history/roadmap/r12.md#r12-user-documentation) | [`R12.4`](history/roadmap/r12.md#r124-automation-reference-mcp-cli-control-protocol-and-batch)–[`R12.5`](history/roadmap/r12.md#r125-getting-started-files-settings-and-support), [`R12.6`](history/roadmap/r12.md#r126-contributor-documentation-on-pages) *(dropped)*, [`R12.9`](history/roadmap/r12.md#r129-publish-only-the-site-on-pages)–[`R12.14`](history/roadmap/r12.md#r1214-manual-rendering--layout-bug-fixes) |
| [R13 Advanced regression, composite graphing & layout objects](history/roadmap/r13.md#r13-advanced-regression-diagnostics-composite-graphing-layout-objects--65-workflow-human-completion) | [`R13.1`](history/roadmap/r13.md#r131-domain-restricted-regression-fit-identifiability-replicate-unknown-interpolation--outlier-overlays)–[`R13.10`](history/roadmap/r13.md#r1310-missing-format-graph-controls-and-65-workflow-control-gap-sweep) |
| [R14 Releases & distribution](history/roadmap/r14.md#r14-releases--distribution) | [`R14.2`](history/roadmap/r14.md#r142-release-sbom-and-ci-runner-hardening), [`R14.3`](history/roadmap/r14.md#r143-retry-transient-release-verification-failures), [`R14.6`](history/roadmap/r14.md#r146-alpha-to-beta-project-upgrade-test) |
| [R15 Modern egui desktop GUI overhaul (Beta gate)](history/roadmap/r15.md#r15-modern-egui-desktop-gui-overhaul-beta-gate) | [`R15.1`](history/roadmap/r15.md#r151-duplicate-menu-bar-suppression-backend-switch-accesskit-inspection-cpu-screenshot-fallback-driver-and-fontlocale-gates)–[`R15.10`](history/roadmap/r15.md#r1510-scientific-visual-design-language-derived-oklaboklch-tokens--structural-hierarchy-gates) |
| [R16 Core- and GUI-crate maintainability](history/roadmap/r16.md#r16-core--and-gui-crate-maintainability-no-gate) | [`R16.1`](history/roadmap/r16.md#r161-split-the-stats-anova-module-by-method-family)–[`R16.19`](history/roadmap/r16.md#r1619-replace-egui-combo-boxes-with-a-dropdown-that-can-grow-while-open) |
| [R17 Post-Beta adoption, interoperability & real-world polish](history/roadmap/r17.md#r17-post-beta-adoption-interoperability--real-world-polish) | [`R17.1`](history/roadmap/r17.md#r171-direct-xlsx-import-os-drag-and-drop-and-messy-spreadsheet-clipboard-paste), [`R17.5`](history/roadmap/r17.md#r175-real-world-legacy-project-import-hardening)–[`R17.7`](history/roadmap/r17.md#r177-multi-block-tabular-import-standalone-auc-analysis-and-composable-microplate-mapping) |
| [R19 Statistical, fitting & `D1` oracle breadth](history/roadmap/r19.md#r19-statistical-fitting--d1-oracle-breadth) | [`R19.1`](history/roadmap/r19.md#r191-descriptive-statistics-resultui-parity--nonlinear-identifiability-formatting)–[`R19.7`](history/roadmap/r19.md#r197-nonlinear-fit-report-clarity-per-dataset-goodness-of-fit--null-model-diagnostics) |
| [R20 Desktop GUI visual system & layout overhaul](history/roadmap/r20.md#r20-desktop-gui-visual-system--layout-overhaul) | [`R20.1`](history/roadmap/r20.md#r201-visual-design-system--layout-specification-overhaul)–[`R20.22`](history/roadmap/r20.md#r2022-apple-hig-alertmodal-button-order-macos-window-menu--menu-bar-parity) |
| [R21 Structural LOC, test-layer & documentation reduction](history/roadmap/r21.md#r21-structural-loc-test-layer--documentation-reduction-no-gate) | [`R21.1`](history/roadmap/r21.md#r211-retire---gui-only-and-synthetic-ui-automation-plumbing)–[`R21.4`](history/roadmap/r21.md#r214-reduce-documentation-footprint-audit-bloat-and-generated-files) |
| [R22 External scientific file compatibility & project merging](history/roadmap/r22.md#r22-external-scientific-file-compatibility--project-merging-beta-gate) | [`R22.1`](history/roadmap/r22.md#r221-external-interop-corpus-harness-and-real-file-import-defect-fixes-beta-gate)–[`R22.6`](history/roadmap/r22.md#r226-generic-curvebook-project-merging-consolidated-sheetid-renumbering--navigator-origin-badges-beta-gate) |
| [R23 Analytical, statistical, regression & formula breadth](history/roadmap/r23.md#r23-analytical-statistical-regression--formula-breadth) | [`R23.1`](history/roadmap/r23.md#r231-calculated-variables-formula-engine-parity-bug-fixes--window-semantics)–[`R23.2`](history/roadmap/r23.md#r232-complete-lognormal-hypothesis-testing-suite--standalone-normalitylognormality) |
| [R25 Imported analysis live recompute & interop accuracy](history/roadmap/r25.md#r25-imported-analysis-live-recompute--interop-accuracy) | [`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate) |
