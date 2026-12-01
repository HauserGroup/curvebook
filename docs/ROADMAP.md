# CurveBook Roadmap

Claimable engineering roadmap for **CurveBook**. Verified capabilities, live counts, and known limits live in [`STATUS.md`](STATUS.md); completed items live in the [archive index](#completed-roadmap-items) and [Roadmap History](history/roadmap.md).

**Baseline (`2026-11-28`):** Rust `1.99.1` (`edition = "2024"`, [`R0.18`](history/roadmap/r0.md#r018-upgrade-the-workspace-and-build-toolchains-to-rust-1991)), CurveBook identity (`R0.20`), `v0.1.0-alpha.1`, the `egui 0.37` desktop GUI (`R15`, `R20`, `R10.37`–`R10.41`), `65 / 65` five-stage desktop GUI workflows (`R10.25`–`R10.30`, `R13`), `.pzfx`/`.prism` interop & schema `v9` project merging (`R22`), live recompute of corpus-verified `.prism` analyses (`R25.1`), and local `GAP-01`–`GAP-07` / delta-audit fixes (`R0.36`) are complete. Hosted CI and the signed `v0.1.0-alpha.4` rehearsal release ([`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline)) passed on 2026-11-29, and the live Pages smoke check ([`R12.1`](history/roadmap/r12.md#r121-documentation-site-on-github-pages)) passed on 2026-11-30. All **Beta** gates are complete.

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
| **R8** Desktop/WASM shell, localization & `1.0` hardening | 1.0 / Store | in progress | Open: [`R8.5`](#r85-cross-os-hardware-cjkrtl-desktop-qa--installersigning-hardening), [`R8.9`](#r89-windows-msix-packaging--microsoft-store-distribution), [`R8.11`](#r811-windows-authenticode-signing-after-beta), [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate) (`ar`/`he` RTL unlikely), [`R8.14`](#r814-danish-da-interface-locale). Archived: [`r8.md`](history/roadmap/r8.md). |
| **R9** Scientific quality-of-life suite | Deferred | done (active scope) | Active items archived ([`r9.md`](history/roadmap/r9.md)); `R9.10`–`R9.11` deferred, `R9.13`/`R9.15` dropped ([scope](planning/qol-enhancements.md)). |
| **R10** Human-operable GUI & `65`-workflow completion | post-Beta / 1.0 | in progress | `65/65` automated workflows, `R10.29`–`R10.31`, `R10.34`–`R10.41` archived ([`r10.md`](history/roadmap/r10.md)); [`R10.42`](#r1042-make-ordinary-copy-work-for-figures) (done). Open: [`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa), [`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate) (**1.0**); [`R10.32`](#r1032-desktop-workbench-authoring-welcome-hub-paste-transpose--sheet-lifecycle-ergonomics)–[`R10.33`](#r1033-advanced-importpaste-special-live-link-persistence--export-figure-options) (post-Beta). |
| **R11** Usable browser app | None | parked | Browser delivery and parity are unscheduled. See [scope](#r11-usable-browser-app) and [proposal](history/roadmap/r11.md). |
| **R12** User documentation, Pages site & workflow guides | post-Beta / 1.0 | done | All items archived ([`r12.md`](history/roadmap/r12.md)). |
| **R13**, **R15**, **R19**–**R22** GUI overhaul, `WF-51`–`WF-65`, `D1` breadth, LOC reduction & interop | Beta / post-Beta | done | All items archived ([`r13.md`](history/roadmap/r13.md), [`r15.md`](history/roadmap/r15.md), [`r19.md`](history/roadmap/r19.md)–[`r22.md`](history/roadmap/r22.md)). |
| **R14** Releases & distribution | Beta / post-Beta | in progress | Open: [`R14.5`](#r145-mcp-bundle-mcpb-and-mcp-registry-listing-post-beta). Done: [`R14.4`](#r144-homebrew-tap-for-macos-post-beta). Archived: [`r14.md`](history/roadmap/r14.md). |
| **R16** Core- and GUI-crate maintainability | None | in progress | `R16.1`–`R16.19` archived ([`r16.md`](history/roadmap/r16.md)); [`R16.20`](#r1620-apply-graph-presets-through-one-engine-path) (done). Open: [`R16.21`](#r1621-slice-based-audits-by-trusted-contributors)–[`R16.24`](#r1624-unify-live-and-headless-control-dispatch-and-decompose-desktop-host). |
| **R17** Post-Beta adoption, interop & real-world polish | post-Beta | in progress | Open: [`R17.2`](#r172-downstream-vector-and-document-export-interoperability)–[`R17.4`](#r174-live-llm-mcp-usability-trials-and-ergonomics-fixes) (external QA), [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance), [`R17.9`](#r179-word-and-powerpoint-export)–[`R17.10`](#r1710-group-repeated-small-edits-into-one-undo-step) (office export, undo grouping). Archived: [`r17.md`](history/roadmap/r17.md). |
| **R23** Analytical, statistical, regression & formula breadth | Deferred | done (active scope) | Headless `L0`–`L5` complete; `R23.1`–`R23.2` archived ([`r23.md`](history/roadmap/r23.md)); `RowStatistics`, `FractionOfTotal`, `CurveCalculus`, 2-way RM GG/HF sphericity & survival power wired in desktop GUI; remaining [`R23.3`](#r233-data-reduction-curve-calculus-unwired-transforms--chained-monte-carlo-simulation)–[`R23.6`](#r236-nonlinear-regression-constraints-derived-ci-transforms-equation-catalog-dsl-depth--theoretical-plotting-62) desktop GUI forms deferred. |
| **R24** Advanced graph formatting, layouts & visual audit | post-Beta (deferred) | todo | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta). |
| **R25** Imported analysis live recompute & interop accuracy | Beta / post-Beta | in progress | `R25.1`–`R25.4` archived ([`r25.md`](history/roadmap/r25.md)). Open: [`R25.5`](#r255-probe-set-e-external-verification-for-data-only-archive-export-post-beta) (Probe Set E external check of the `.prism` writer), [`R25.6`](#r256-re-verify-the-fixed-imported-analysis-designs-against-the-corpus-post-beta) (corpus re-verification of the `#71`–`#79` fixes). |
| **R26** Modern statistical methods | post-Beta (non-blocking) | todo | Open: [`R26.1`](#r261-negative-binomial-regression-for-overdispersed-counts)–[`R26.6`](#r266-bayes-factors-for-t-tests) (negative binomial GLM, TOST, RMST, Brunner–Munzel, bootstrap CIs, *t*-test Bayes factors), [`R26.8`](#r268-complete-the-standard-p-value-adjustment-set)–[`R26.10`](#r2610-ar1-covariance-for-reml-mixed-models) (*p*-value adjustments, AUC score CI, REML AR(1) covariance); optional [`R26.7`](#r267-bootstrap-estimation-plots-optional) (bootstrap estimation plots). |

**Gate summary:**
- **Alpha:** Released 2026-11-17 as [`v0.1.0-alpha.1`](https://github.com/HauserGroup/curvebook/releases/tag/v0.1.0-alpha.1).
- **Beta (hosted-only; no manual human step required):** All local Beta code is complete. Hosted `ci.yml` on `main`, the signed rehearsal release ([`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline), `v0.1.0-alpha.4`), and the live Pages smoke check ([`R12.1`](history/roadmap/r12.md#r121-documentation-site-on-github-pages)) are done. All Beta gates are complete. Desktop RTL (`ar`/`he`) support is **unlikely** and unscheduled.
- **1.0:** Recorded desktop & README walkthroughs ([`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa)), Windows/Linux smoke & VM QA ([`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate), [`R8.5`](#r85-cross-os-hardware-cjkrtl-desktop-qa--installersigning-hardening)), native-speaker review of shipped LTR/CJK `[Draft]` translations ([`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate)), and Windows Authenticode signing ([`R8.11`](#r811-windows-authenticode-signing-after-beta)).

---

## R8 Desktop & WebAssembly live shell, localization & `1.0` hardening

### R8.5 Cross-OS hardware, CJK/RTL desktop QA & installer/signing hardening
Owner: open · Status: in progress · Was: G13, M7 (**1.0**)

Windows MSIX/Store lives in [`R8.9`](#r89-windows-msix-packaging--microsoft-store-distribution); Apple signing in [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline); Windows Authenticode signing in [`R8.11`](#r811-windows-authenticode-signing-after-beta).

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
Owner: maintainers · Status: in progress · Was: split from `R8.10` 2026-11-18 · Depends on: maintainer Windows signing account; [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) · Gate: **1.0** · Est. note: 4–8 h + account setup

Beta ships unsigned Windows installers (no `WINDOWS_CERTIFICATE*` / `AZURE_*` secrets exist yet).

- [x] Guarded Windows signing steps in [`.github/workflows/release.yml`](../.github/workflows/release.yml) with `github.event_name != 'schedule'` (2026-11-18).
- [ ] Create the protected `release` environment with required reviewers and move Apple + Windows signing credentials into it (never repository-wide secrets; deferred from Beta while all collaborators are admins). *(from R8.10)*
- [ ] Maintainer: set up Windows code signing (Azure Trusted Signing or CA cert with hardware/cloud-held key; prefer OIDC scoped to the `release` environment over stored secrets) and wire the `windows` job to use that environment for non-scheduled, non-Alpha runs.
- [ ] Authenticode-sign `curvebook.exe`, `curvebook-cli.exe`, and every `.msi` (`x64`, `arm64`) with RFC 3161 timestamps, verify every signature in CI (`signtool verify /pa` or `Get-AuthenticodeSignature`), and fail closed when credentials are missing on non-Alpha runs.
- [ ] Verify on clean Windows 11 `x64`/`arm64` machines (`R8.5` VMs) that the signed `.msi` shows the CurveBook publisher, record SmartScreen/Smart App Control behaviour, and update [`releasing.md`](release/releasing.md), [`get-started.md`](reference/get-started.md), and the release-notes template.

### R8.12 Desktop RTL GUI mirroring & native-speaker translation review (1.0 gate)
Owner: open · Status: todo · Was: localization & GUI spec audit 2026-11-24; RTL scope revised 2026-11-27 · Depends on: [`R15.5`](history/roadmap/r15.md#r155-default-desktop-egui-cutover-screenshot-refresh-and-beta-readiness) (done) · Gate: **1.0** · Est. note: external native-speaker review

**RTL scope note (2026-11-27):** Arabic (`ar`) and Hebrew (`he`) desktop GUI mirroring (along with `fa`/`ur`) is **unlikely** and unscheduled; existing `ar`/`he` catalog columns stay hidden behind `"en"` fallback in `normalize_beta_gui_locale`. The active **1.0** gate is native-speaker sign-off of the `13` shipped non-English LTR/CJK `[Draft]` locales.

- [ ] Complete native-speaker review of the `14` shipped non-English LTR/CJK `[Draft]` locales in `catalog.tsv` (`de`, `es`, `fr`, `it`, `nl`, `pl`, `pt-BR`, `ru`, `tr`, `da`, `ja`, `ko`, `zh-CN`, `zh-TW`), apply terminology/scientific-register fixes, and remove `[Draft]` markers as each locale is signed off.
- [ ] Update [`docs/evidence/localization.md`](evidence/localization.md) and [`docs/reference/troubleshooting.md`](reference/troubleshooting.md) as each locale clears review (keeping the explicit note that `ar`/`he` RTL desktop GUI support is unlikely / unscheduled).

### R8.14 Danish (`da`) interface locale
Owner: jsture · Status: in progress — claimed: jsture, branch `feature/R8.14-danish-locale` · Was: maintainer request 2026-12-01 · Depends on: none · Gate: none · Est. note: 1 day + native-speaker review under [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate)

- [x] Added a machine-drafted `da` column for every `catalog.tsv` row, registered `da` in `LOCALES` and `BETA_ACTIVE_LOCALES` (ahead of the hidden `ar`/`he` columns) with `da`/`da-DK` normalization, the `Dansk` autonym, the comma-decimal/semicolon-CSV preset, the macOS app and Window menu labels, and `ui.locale.set`.
- [x] Updated the pinned locale counts in tests and renamed count-named locale tests (for example `verify_beta_locales`) so later locales need no renames.
- [ ] Native-speaker review of the `da` strings is tracked with the other `[Draft]` locales in [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate).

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
Owner: maintainers · Status: in progress · Was: Human-GUI audit 2026-11-15 · Est. note: 50–80 h · Depends on: [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate), [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) · Gate: **1.0**

- [x] Automated `human_wf_*` suites (`65 / 65` five-stage complete), screenshot baselines (`cargo xtask screenshots --check`), and [`gui-workflows.md`](gui-workflows.md) §6.2 evidence table are complete and enforced by `cargo xtask status`.
- [ ] **Desktop (1.0):** Run and record a walkthrough of all 65 workflows (`WF-01`–`WF-65`, plus kinetic microplate/AUC spot-checks from [`R17.7`](history/roadmap/r17.md#r177-multi-block-tabular-import-standalone-auc-analysis-and-composable-microplate-mapping)) on the signed macOS RC build ([`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline)) using computer-use mouse/screen or a manual human (never `--control`, MCP, `--event-script`, or `dispatch_gui_action`), including real native open/save/export dialogs and system clipboard. Begin by importing a workbook, editing a dose-response measurement, inspecting the updated fit, and exporting a figure ([`R10.37`](history/roadmap/r10.md#r1037-simplify-the-core-desktop-workflow)). File defects against new `R10` items; **1.0** ships only when every workflow completes.
- [ ] **README first-time reader (1.0, from [`R0.27`](history/roadmap/r0.md#r027-user-first-readme-overhaul-beta-gate)):** Record a walkthrough of [`README.md`](../README.md) by a first-time reader who is not a developer.

### R10.24 Windows & Linux desktop GUI smoke QA (1.0 gate)
Owner: maintainers · Status: in progress · Was: Beta GUI scope review 2026-11-18 · Est. note: 12–24 h + Windows/Linux desktops · Depends on: [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline), [`R10.23`](history/roadmap/r10.md#r1023-close-the-remaining-desktop-gui-gaps-beta-gate) (done), [`R15.5`](history/roadmap/r15.md#r155-default-desktop-egui-cutover-screenshot-refresh-and-beta-readiness) (done) · Gate: **1.0**

- [x] Defined the smoke walkthrough in [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md) and scoped FreeBSD as Tier 2 CLI-only (2026-11-18).
- [ ] **Windows 11:** run on `x64` from the unsigned `.msi` (record the SmartScreen prompt for release notes) at 100% and 200% scaling, and on `arm64` where hardware is available.
- [ ] **Linux `x86_64`:** run from the AppImage in Wayland and X11 sessions using the XDG file-chooser portal at 1x and 2x scaling.
- [ ] Execute via computer-use or manual human on real/virtual desktops (hosted runners have no interactive session; semantic harnesses do not count per [pitfalls §6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)), record OS/build/results in [`STATUS.md`](STATUS.md), and file regressions against new `R10` items.

### R10.32 Desktop workbench authoring, Welcome Hub, Paste Transpose & sheet-lifecycle ergonomics
Owner: open · Status: in progress · Was: desktop workbench spec audit 2026-11-24 · Depends on: none · Gate: post-Beta · Est. note: 16–28 h

- [x] **Slice 1:** inline `welcome.sample.error` handling, Floating Notes authoring commands/UI/tutorial notes (`sheet.{add,update,delete}FloatingNote`), one-click `Edit › Paste Transpose` (`table.pasteTranspose`) & interactive row sorting (`table.sortRows`), `Clone a Graph` `override_replicates`, synced `docs/commands.md`/`ui_catalog.rs`/16-locale strings, and `EguiHumanPathDriver` coverage.
- [x] **Cascading auto-title rename propagation (Slice 2a):** `run_sheet_rename` (`crates/engine/src/cmd/sheet.rs`) propagates renames to linked auto-titled `ResultSheet` and `GraphSheet` titles while preserving user-edited `custom_title`s and custom graph titles, with atomic undo.
- [ ] **Layout placeholder frame on graph delete (Slice 2b, deferred):** replace hard `Conflict` rejection when deleting a `GraphSheet` embedded on a `LayoutSheet` with an unassigned placeholder frame on the layout.
- [x] **Recent files and folders (Slice 3):** persist recently used files and folders in `preferences.json` (`RecentItemsPreferences`), display and clear them in **Open a File** (`welcome_hub.rs`), sync across desktop windows, and cover with `EguiHumanPathDriver` + persistence tests and `16`-locale `catalog.tsv` entries (`R10.37` owns Welcome entry points; extra clone-source tabs and curated portfolio projects are out of scope).

### R10.33 Advanced Import/Paste Special live-link persistence & Export Figure options
Owner: open · Status: in progress · Was: import/export spec audit 2026-11-24 · Depends on: [`R10.29`](history/roadmap/r10.md#r1029-desktop-import-and-export-gaps-beta-gate) (done) · Gate: post-Beta · Est. note: 14–22 h

- [ ] Persist `missing_sentinels`, `filter_pattern`, `ByRows` (`values_per_row` + `wrap_after_rows` for 96/384-well plate reshapes), and `ByColumns` stacking in `ImportFilterSpec` / `ImportPlacementSpec` (`crates/doc/src/links.rs`, `crates/transform/src/import.rs`) so block/plate reshapes work on live-linked imports as well as static pastes.
- [ ] Add `skipRowsUntil`, `skipRowsAfter`, `skipEveryRowWhere` (row omission vs exclusion), `decimateCols`, `renameTableMode` (`imported_filename` / `fromSourceRow1Based`), `<Info>...</Info>` / `<Notes>...</Notes>` tag and explicit row-range extraction in `ImportWizard` (`crates/ui-egui/src/egui_shell/import_wizard.rs`), and optional OS file-watcher refresh (`autoUpdateOnChange`) for `LinkSource::ExternalDelimitedFile`.
- [ ] Complete `Export Figure` options (`crates/ui-egui/src/egui_shell/app_modals.rs`, `crates/render/`): `Grayscale` and `1-bit Monochrome` color spaces, `JPG` and `BMP` raster output options, `Save as default`, and `Open folder after export` *(alpha-channel `transparent_bg` export for SVG/PNG/TIFF landed locally)*.

*(Completed desktop workflow simplification items `R10.37`–`R10.41` are archived in [`history/roadmap/r10.md`](history/roadmap/r10.md#r1037-simplify-the-core-desktop-workflow).)*

### R10.42 Make ordinary Copy work for figures
Owner: open · Status: done · Was: Desktop simplification follow-up 2026-11-28 · Depends on: [`R10.40`](history/roadmap/r10.md#r1040-consolidate-graph-formatting-in-the-inspector) (done) · Gate: none

- [x] Use the existing slide-friendly clipboard bundle for ordinary Copy on the active graph or layout (keeping native vector + bitmap representations), retire **Copy for Slides & Documents**, and use SVG export for explicit SVG output.
- [x] Verify normal Copy for graphs and layouts, native paste paths in [`R17.2`](#r172-downstream-vector-and-document-export-interoperability), and ordinary inline-text, data-table, and result-table Copy.

### R10.43 Inspection-based usability guidelines
Owner: claimed (branch `docs/usability-guidelines`) · Status: in progress · Was: Maintainer request 2026-12-01 (guidelines that indicate user friendliness, without pilots or user tests) · Depends on: none · Gate: none

- [x] Add usability guidelines U1–U12 (inspection checks, rating method, key-task step counts, review rule, citations) as [`design-language.md` §8](design-language.md#8-usability-guidelines).

### R10.44 Settings-first Analyze flow (usability U3)
Owner: open · Status: todo · Was: U3 scoping 2026-12-01 (first inspection: U3 **Not met**) · Depends on: [`R10.43`](#r1043-inspection-based-usability-guidelines) · Gate: none · Est. note: 8–12 h

**Decision (maintainer, 2026-12-01): settings-first.** Every Analyze entry opens its pre-filled parameters dialog, and nothing is created until the user commits it. Today only **Fit a dose–response curve** works this way (`should_defer_nonlinear_create`); every other entry runs immediately on catalog defaults. Run-first was rejected.

**Scope:** `egui_shell/dialog_actions.rs` (`should_defer_nonlinear_create`, `stage_pending_nonlinear_create`), `dialogs_canvas/edit_params.rs` (`commit_intent`), the control-API copy in `control_io/host_routing.rs`, and the tests they affect.

- [ ] Generalise the pending-create path from nonlinear fits to every Analyze entry, keeping atomic undo and the duplicate-analysis prompt.
- [ ] Update tests that count result sheets right after the picker's **OK** (`run_analyze_entry` already handles pending-create) and the `inspect_bridge.rs` / `transform_modals.rs` unit tests; verify `human_wf_suite` (`65/65`) and `ci quick`.

### R10.45 One footer for analysis parameter dialogs (usability U3)
Owner: open · Status: todo · Was: U3 scoping 2026-12-01 · Depends on: [`R10.44`](#r1044-settings-first-analyze-flow-usability-u3) · Gate: none · Est. note: 6–10 h

**Problem.** Four dialogs build their own footers with six labels for two jobs (**Fit Curve**, **Run Analysis**, **OK**; **Update Fit**, **Update Analysis**, **Apply**), and `stat_params.rs` and `stat_anova_modal.rs` swap which button says **Update Analysis**.

**Scope:** one footer builder in `ui_kit`, used by `fit_modal.rs`, `stat_anova_modal.rs`, `stats_modals/stat_params.rs`, and `transform_modals.rs`. Other dialogs and the dialog bodies are untouched ([`R16.23`](#r1623-unified-self-recording-widget-kit-and-declarative-form-builders) later migrates bodies onto the same kit).

- [ ] Record the rule in [`design-language.md`](design-language.md) §4: footer order `Cancel · [Save as Default] · [Method Reference] · [Apply] · Primary`; create = **Run Analysis**; edit = **Apply** (keeps the dialog open) and **OK** (commits and closes).
- [ ] Add the builder (compact and wide layouts, keeping `modal.ok` / `modal.apply` / `modal.cancel` widget IDs), move the four dialogs onto it, and retire `fit.commit.create`, `fit.commit.update`, and `anova.update_analysis` with their locale strings.
- [ ] Add one test that restricts these four footers to the agreed labels; verify `ci quick` and `i18n-report`.

### R10.46 Consistent labels for analyses and commands (usability U3, U10)
Owner: open · Status: todo · Was: U3/U10 scoping 2026-12-01 · Depends on: none · Gate: none · Est. note: 10–16 h

**Scope:** label text only, no behaviour: `dialogs_canvas/analysis_catalog.rs` labels, `menus/ui_commands.rs` and engine command labels, `catalog.tsv` (16 locales, one translation pass), `menus/tooltips.rs`, regenerated `ui_catalog.rs` and `docs/commands.md`, and the manual pages that quote changed labels.

- [ ] Record the rule in [`design-language.md`](design-language.md) §4: Title Case for menu items, commands, buttons, and Analyze entries; Analyze entries as noun phrases (method lists in parentheses stay, since they help people find entries); one dash rule for eponyms (Kaplan–Meier, Brown–Forsythe, Passing–Bablok, Holm–Šídák).
- [ ] Apply it to the Analyze entries (for example **Fit a dose–response curve** → **Nonlinear Regression (Curve Fit)** with dose-response search keywords kept; **Linear regression** → **Linear Regression**).
- [ ] One name per concept: **Change Analysis Parameters** (replacing "Edit Analysis Parameters" and the stale `Cmd+T` fallback and remediation text), **Format Inspector**, one label for **Align Plot/Panel Origins**, one **Methods Report** verb, and one **File › Export** naming pattern.
- [ ] Shorten command labels longer than four words where meaning survives (for example **Color Vision Preview**, **Change Graph Type**, **Canvas Preset**), and move the hard-coded option labels in `stat_anova_modal.rs` into `catalog.tsv`, one label per method.
- [ ] Extend `r15_shell_suite/r15_8_curated_menus.rs` with a Title Case check; verify `ui-commands --check`, `commands --check`, `i18n-report`, and `docs-site --check`.

### R10.47 Draw fits on their linked graph (usability U5, U8)
Owner: open · Status: todo · Was: U5/U8 scoping 2026-12-01 (first inspection: U5 **Not met**) · Depends on: [`R10.44`](#r1044-settings-first-analyze-flow-usability-u3) · Gate: none · Est. note: 6–10 h

**Problem.** A fitted curve is never drawn on its linked graph; the only route is **Format › Data › Advanced › Regression Overlay**, four extra actions on the most common task. The survival number-at-risk table has no control in the Format Inspector.

**Scope:** the Analyze commit in `egui_shell/dialog_actions.rs` and the Data tab in `trailing_studio/graph_inspector/data_tab.rs`.

- [ ] When an overlay-compatible fit is committed and its source table has a linked XY graph without an overlay, add `graph.setRegressionOverlay` (with confidence band) to the same atomic batch, so one **Undo** removes both. GUI path only.
- [ ] Show **Regression Overlay** on the main **Data** tab instead of under **Advanced**, and add a **Number at Risk** toggle there for survival graphs (existing `survival_number_at_risk`).
- [ ] Cover both with `WorkflowRun` tests, then drop the attach step from [`desktop-gui.md`](reference/desktop-gui.md) and the [dose-response guide](reference/workflows/dose-response-curve-ec50.md).

### R10.48 Show what to do when something fails (usability U7)
Owner: open · Status: todo · Was: U7 scoping 2026-12-01 (first inspection: **Partly met**) · Depends on: none · Gate: none · Est. note: 4–6 h

**Problem.** A failed GUI action shows a red toast with the message only; the engine's `remediation` text never reaches the GUI, the toast's **Copy** and **×** strings are hard-coded English, and later errors in a batch are dropped.

**Scope:** the status toast (`apps/curvebook/src/gui_window.rs`, `render_status_banner_toast`) and first-error collection in `egui_shell/intents/mod.rs`.

- [ ] Carry `remediation` with the first error and show it under the message; add "and N more" when a batch had several failures; move the toast strings into `catalog.tsv`.
- [ ] Verify with a host test and `i18n-report`.

### R10.49 Explain multiple-comparison and confidence-interval choices (usability U2)
Owner: open · Status: todo · Was: U2 scoping 2026-12-01 · Depends on: [`R10.46`](#r1046-consistent-labels-for-analyses-and-commands-usability-u3-u10) (final option labels) · Gate: none · Est. note: 4–8 h

**Scope:** the **Multiple Comparisons** tab of `stat_anova_modal.rs` and the confidence-interval choices on the **Output** tab of `fit_modal.rs`.

- [ ] Add one-line hover help to each choice, worded from [`analyses.md`](reference/analyses.md) and [`fitting.md`](reference/fitting.md), with 16-locale strings; verify `i18n-report`.

### R10.50 Check manual menu paths against the app (usability U12, U9)
Owner: open · Status: todo · Was: U12/U9 scoping 2026-12-01 (first inspection: both **Partly met**) · Depends on: none · Gate: none · Est. note: 6–10 h

**Problem.** The manual drifted from the app unnoticed; the 2026-12-01 guide review found wrong menu paths, tabs, or shortcuts in every workflow guide.

**Scope:** one test in the `ui-egui` shell suite plus the manual fixes it forces.

- [ ] Add a test that extracts every bold menu path (**A › B › C**) from `docs/reference/**/*.md` and checks it against the headless-built curated menu tree, failing on paths that do not exist. No new `xtask` subcommand.
- [ ] Fix the mismatches it finds, and record the U1–U12 ratings and U9 key-task action counts in a dated `docs/evidence/usability-review.md`.

Not scheduled (each would sprawl or needs its own decision): changing statistical defaults (a `D1`-reviewed item under U5); remembering the last Welcome table setup (needs a `preferences.json` schema migration); a sweep adding `remediation` to every engine error or rerouting every discarded result in `egui_shell/` (handled incrementally by the U7 review rule in [`design-language.md` §8](design-language.md#8-usability-guidelines)); footers of non-analysis dialogs.

---

## R11 Usable browser app

**Parked (`2026-11-27`).** Browser delivery and parity have no release milestone. The current host is a strict-CSP WebAssembly placeholder while core `wasm32-unknown-unknown` support and on-demand `cargo xtask wasm` checks continue.

See the [parked implementation and QA proposal](history/roadmap/r11.md) for `R11.1`–`R11.11`.

---

## R12 User documentation

**Rules:** `cargo run -p xtask --features docs-site -- docs-site` renders `docs/reference/` and typed registries into a script-free static HTML manual staged purely in CI (gitignored `target/docs-manual/` -> `_site/manual/`; [`R12.10`](history/roadmap/r12.md#r1210-generate-manual-html-purely-in-ci), [`R21.4`](history/roadmap/r21.md#r214-reduce-documentation-footprint-audit-bloat-and-generated-files)). Document desktop GUI paths only once covered by a passing five-stage `WorkflowRun` or `R10.30` test ([pitfalls §6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)), and prefer lowercase `".pzfx files"` / `".prism files"` (`AGENTS.md` §1).


---

## R14 Releases & distribution

### R14.4 Homebrew tap for macOS (post-Beta)
Owner: maintainers · Status: done · Was: Maintainer request 2026-11-24 · Depends on: [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) · Gate: post-Beta · Est. note: 1–2 h

- [x] Create public repository `HauserGroup/homebrew-tap` with `Casks/curvebook.rb` pointing at the signed/notarized universal `.dmg` and `SHA256SUMS.txt`, installing `CurveBook.app`, symlinking `curvebook-cli` onto `PATH`, and declaring `zap trash` paths matching [`privacy.html`](privacy.html).
- [x] Document the per-release cask bump in [`releasing.md`](release/releasing.md) (keeping `curvebook`'s `release.yml` permissions/egress unchanged), add `brew install --cask hausergroup/tap/curvebook` to [`get-started.md`](reference/get-started.md) and [`README.md`](../README.md), and verify install/Gatekeeper/launch/CLI/uninstall on macOS *(submit to `Homebrew/homebrew-cask` after `1.0`)*.

### R14.5 MCP Bundle (`.mcpb`) and MCP Registry listing (post-Beta)
Owner: maintainers · Status: todo · Was: Maintainer request 2026-11-24 · Depends on: [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) · Gate: post-Beta · Est. note: 4–6 h

- [ ] Add an `.mcpb` packaging template (`manifest.json` with `server.type: "binary"`, `args: ["mcp", "--workdir", "${user_config.workdir}"]`, `user_config` directory picker, attributed icon) and build per-platform `.mcpb` archives in `release.yml` reusing signed platform CLI binaries.
- [ ] Extend `cargo xtask release-scan`, `SHA256SUMS.txt`, and Sigstore attestations to unpack, verify, and attest `.mcpb` ZIPs.
- [ ] Add `server.json` discovery metadata, publish to the official MCP Registry, document one-click install in [`mcp-for-beginners.md`](mcp-for-beginners.md), and verify end-to-end in a desktop MCP client on macOS, Windows, and Linux.

---

## R16 Core- and GUI-crate maintainability (no gate)

Completed maintainability items (`R16.1`–`R16.19`, including `R16.1` optional Tier 2 deferral notes) are archived in [`history/roadmap/r16.md`](history/roadmap/r16.md).

### R16.20 Apply graph presets through one engine path
Owner: open · Status: done · Was: Desktop simplification follow-up 2026-11-28 · Depends on: [`R10.40`](history/roadmap/r10.md#r1040-consolidate-graph-formatting-in-the-inspector) (done) · Gate: none

- [x] Give the engine one definition for each preset's graph kind, supported source types, arrangement, and series defaults (reused for graph creation and type changes; desktop supplies thumbnails and labels).
- [x] Extend `graph.setKind` so a preset change validates and applies kind, arrangement, and series options in one engine operation, removing duplicate desktop preset construction and follow-up `graph.setSpec`/`graph.setSeries` calls.
- [x] Verify equivalent preset results via desktop picker and headless commands for XY, grouped, histogram, and diagnostic graphs (one undo step on success; graph unchanged on rejection).

### R16.21 Slice-based audits by trusted contributors
Owner: open · Status: in progress — claimed: jsture, branch docs/R16.21-audit-slices · Was: maintainer request 2026-11-30 · Depends on: none · Gate: none

- [x] Split the codebase into 20 fixed audit slices by folder ([CONTRIBUTING.md §4](../CONTRIBUTING.md#auditing-a-slice)).
- [x] Add the **Audit report** issue form (`.github/ISSUE_TEMPLATE/audit_report.yml`) with a slice dropdown, commit, and a findings checklist marked verified or unverified.

### R16.22 Typed engine command enum and in-process execution path
Owner: open · Status: todo · Was: Maintainability follow-up 2026-12-01 ([#111](https://github.com/HauserGroup/curvebook/issues/111)) · Depends on: [`R16.4`](history/roadmap/r16.md#r164-typed-engine-command-parameters-wire-compatible), [`R16.5`](history/roadmap/r16.md#r165-retire-duplicate-parameter-spellings-after-the-egui-cutover), [`R16.20`](#r1620-apply-graph-presets-through-one-engine-path) (done) · Gate: none

- [ ] Promote `curvebook-engine` command `*Params` structs to `pub`, define `pub enum EngineCommand`, and add `Session::execute_typed` while keeping `Session::execute(&str, Value)` as the thin wire decoder (preserving RFC-6901 pointer errors and `DeprecationScope` alias warnings for MCP, CLI, control, and replay).
- [ ] Migrate the remaining hand-written `schema_*` functions in `crates/engine/src/cmd/{analysis,graph}.rs` onto `schemars::JsonSchema` derives while keeping `docs/commands.md` and MCP schemas in sync (`cargo xtask commands --check`, `cargo xtask schemas --check`).
- [ ] Migrate in-process `crates/ui-egui` (`dialogs_canvas/`, `egui_shell/intents/executors.rs`, `execute_command` call sites) and `apps/curvebook` / `apps/curvebook-cli` callers onto `EngineCommand` / `Session::execute_typed`, folding pass-through `UiIntent` variants into `UiIntent::Exec(EngineCommand)` where clean and keeping `curvebook-tools` decoupled behind a thin boundary adapter.

### R16.23 Unified self-recording widget kit and declarative form builders
Owner: open · Status: todo · Was: Maintainability follow-up 2026-12-01 ([#112](https://github.com/HauserGroup/curvebook/issues/112)) · Depends on: [`R16.20`](#r1620-apply-graph-presets-through-one-engine-path) (done); Stage 3 coordinates with [`R16.22`](#r1622-typed-engine-command-enum-and-in-process-execution-path) · Gate: none

- [ ] Consolidate `stat_anova_modal::render_modal_*` and duplicated generic widget/inspection wrappers in `stats_modals/helpers.rs`, `graph_modals/helpers.rs`, and `trailing_studio/helpers.rs` into one self-recording `ui_kit` + `FormCtx` (with `.reborrow(sub_ui)`), and migrate the 5 manual `FrameInspectEntryInput` screens (`import_wizard.rs`, `plate_editor.rs`, `manage_vars_modal.rs`, `transform_modals.rs`, `import_preview.rs`) onto it.
- [ ] Introduce scoped `AnalysisSpec` draft mutation (`edit_analysis_draft`) and typed declarative control builders (`radio_grid`, `segmented_row`, `check_list`, `stepper_row`) preserving `modal_predicates.rs` `ControlEnablement` tooltips and exact `widget_id`s, then migrate `egui_shell/stats_modals/*` and `stat_anova_modal.rs` onto them.
- [ ] Apply `FormCtx` and declarative section/patch builders across `egui_shell/trailing_studio/*` (`graph_inspector/`, `page_layout.rs`, `mv_formula.rs`, `results_interpret.rs`), prune redundant pass-through `UiIntent` variants, and verify zero regressions across `r15_shell_suite`, `human_wf_suite` (`65/65`), `design-tokens`, and `i18n-report`.

### R16.24 Unify live and headless control dispatch and decompose desktop host
Owner: open · Status: todo · Was: Maintainability follow-up 2026-12-01 · Depends on: [`R16.20`](#r1620-apply-graph-presets-through-one-engine-path) (done) · Gate: none

- [ ] Extract a shared `egui`-side GUI-action control bridge in `curvebook-ui-egui` (handling pointer gestures, text input, tab switching, screenshot limits, and pending-intent commit) used by both offscreen `inspect_bridge` and live `eframe`, moving the ~1,100 LOC of `--control-port` queue/channel glue out of `apps/curvebook/src/gui_window.rs` into `live_control.rs` while preserving zero-idle-repaint (`r17_3_idle_repaint`) and `control_loopback`.
- [ ] Decompose `apps/curvebook/src/desktop_host.rs` (`4.1k` prod LOC) into focused submodules (`mod.rs`, `file_ops.rs`, `recovery.rs`, `routing.rs`), deduplicate `DesktopCommandRoute` / `DesktopDialogOpener` against `curvebook_ui_egui::control_io::host_routing`, and audit the four live-unused `DesktopHostEvent` variants (`WindowOpened`, `WindowFocused`, `AnimationTick`, `RedrawRequested`).

---

## R17 Post-Beta adoption, interoperability & real-world polish

Completed local items (`R17.1`, `R17.5`–`R17.7`) are archived in [`history/roadmap/r17.md`](history/roadmap/r17.md).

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

### R17.8 Import OpenReadout plate reads with well provenance
Owner: open · Status: todo · Depends on: [`R17.7`](history/roadmap/r17.md#r177-multi-block-tabular-import-standalone-auc-analysis-and-composable-microplate-mapping) (done) · Gate: none (post-Beta)

Start with a single selected endpoint read from a 96- or 384-well plate. OpenReadout decodes the instrument export offline. CurveBook reviews the layout, imports the measurements, and owns the downstream analyses and figures. Each imported sheet represents one plate and read, and each measured cell can be traced to its well after reopening the project.

- [ ] **Pin the handoff.** Verify versioned JSON from OpenReadout's [`info`](https://openreadout.github.io/openreadout/reference/commands/info.html) and [`table`](https://openreadout.github.io/openreadout/reference/commands/table.html) on two export families (one 96-well, one 384-well). Specify the supported envelope version, source fingerprint, plate/table and read selectors, geometry, well ID, raw value, units, optional layout labels, and warnings. Check reported row counts against the fetched rows so truncation cannot look like missing wells. Pass saved JSON into CurveBook and acquire any missing metadata explicitly at export or import.
- [ ] **Map and preview.** Match by canonical well ID (`A1` → `A01`) within the selected plate/read. Preview the geometry, channel or wavelength, units, populated wells, and warnings. Enter or confirm geometry when the export is ambiguous. Reuse `.cbplate` for a reviewed layout with roles, groups, concentrations, and replicates. Show embedded labels alongside the chosen layout and surface conflicts for review. Keep missing or unreadable values empty, preserve measured zeroes, and reject duplicate or out-of-range wells and unsupported schema versions.
- [ ] **Import through the engine.** Reuse the mapping behind `table.importPlateMap` for headless and desktop use. Make confirmation one undoable operation. Preserve raw values and use CurveBook's existing analyses for blank correction or aggregation when chosen. Reuse `PlateCellOrigin` for cell-to-well mapping and persist a sheet-level import record with the source label and fingerprint, OpenReadout tool/schema versions, plate/read selection, units, applied layout, and warnings. Show plate/read alongside the existing **Source well** tooltip. Follow the [format migration and schema rules](file-formats.md#3-adding-a-versionstep-migration--updating-schemas) for any new persisted fields.
- [ ] **Prove the round trip.** With synthetic JSON fixtures derived from the public contract, verify exact values and source wells for shuffled, sparse 96- and 384-well reads, including the same well ID on different plates or reads. Check rejection before mutation, undo/redo, sorting, stale-origin removal after editing a value, and `.curvebook` save/reopen. Run a headless and a five-stage desktop workflow using the same expected mapping. Smoke-test the two real export families locally and record OpenReadout versions and any fields lost in transit.

Kinetic and spectral reads can follow once the endpoint path is verified. Extend provenance to identify the acquisition point or explicitly selected reduction window before mapping those reads.

### R17.9 Word and PowerPoint export
Owner: open · Status: todo · Was: feature comparison review 2026-12-01 · Depends on: none · Gate: none (post-Beta) · Est. note: 20–32 h

Scientists move figures and results into manuscripts and slide decks. Today that means exporting images one at a time or using the clipboard (`ui.clipboard.copyForSlides`). This item writes `.docx` and `.pptx` files directly.

- [ ] **Slides (`.pptx`).** Export selected graphs and layouts as one slide each, with the sheet title as an optional slide title and a 16:9 or 4:3 slide size. Embed each figure as a vector EMF picture (`crates/render/src/emf.rs`) with a PNG fallback so it stays sharp when resized.
- [ ] **Documents (`.docx`).** Export selected figures with numbered captions, results sheets as native Word tables, and the methods paragraph from `methods_report.rs` as ordinary paragraphs. Keep the styling plain so it adopts the journal or lab template it is pasted into.
- [ ] **Build it in pure Rust from the public spec.** Write the minimal package parts from ECMA-376 (Office Open XML) using the existing ZIP writer (`crates/format/src/zip.rs`). Don't base templates on files saved by office applications. Keep output deterministic (fixed timestamps and part order, so the same project gives byte-identical files), keep the writer `wasm32`-clean, and save through `curvebook-platform` atomic writes. Figures stay pictures; editable native office charts are out of scope.
- [ ] **Engine first, then GUI.** Add `export` commands per [`command-ids.md`](command-ids.md) with typed errors for empty selections and oversized output, regenerate `docs/commands.md` and the schemas, then add File ▸ Export entries and extend an export human-path workflow test.
- [ ] **Verify.** Test that every required part, content type, and relationship is present and well-formed, that output is byte-identical across runs, and that the existing ZIP reader opens it. Smoke-test locally in LibreOffice, Word, and PowerPoint and record the results under `docs/evidence/`; the interactive office-application checks can share a session with [`R17.2`](#r172-downstream-vector-and-document-export-interoperability).

### R17.10 Group repeated small edits into one undo step
Owner: open · Status: todo · Was: feature comparison review 2026-12-01 · Depends on: none · Gate: none (post-Beta) · Est. note: 4–8 h

Drags and typed values already save once per gesture, and multi-step commands collapse through `Session::execute_atomic_group`. The gap is controls that save on every key press or click, so a burst of small nudges leaves one undo step per press.

- [ ] Fix [HauserGroup/curvebook#125](https://github.com/HauserGroup/curvebook/issues/125): arrow keys on number spinners (`handle_chip_keyboard` in `crates/ui-egui/src/egui_shell/unit_spinners.rs`) show each step immediately but save once, on `Enter`, focus loss, or a short pause. A pending value must still be saved, never dropped, when the panel closes or the selection changes.
- [ ] Check the desktop GUI for other controls that save on every press or click (steppers, +/− buttons, keyboard moves of annotations or layout items) and buffer them the same way. List what was found and changed in the PR.
- [ ] Test through a human-path test: several presses, then one Undo restores the original value and one Redo restores the final value.
- Out of scope (decided 2026-12-01): time-window grouping inside the engine undo stack. Its interactions with redo, save state, crash-recovery replay, and MCP/CLI callers carry too much risk for the gain.

---

## R23 Analytical, statistical, regression & formula breadth (headless complete; remaining GUI deferred)

**Goal (decided 2026-11-26; GUI scope finalized 2026-12-01):** Close remaining analytical, statistical, multivariable regression, nonlinear modeling, curve-calculus, simulation, and formula gaps (`L0`–`L5` first, `D1` R `4.5.2`/`mpmath` oracles, `ALL_ANALYSIS_DESCRIPTORS`, thin UI wiring). All headless `L0`–`L5` math, CLI/MCP commands, and `.prism`/`.pzfx` live recompute are complete (`84ed032`). `R23.1`–`R23.2` are archived in [`history/roadmap/r23.md`](history/roadmap/r23.md), high-frequency desktop GUI controls (`CurveCalculus`, `RowStatistics`, `FractionOfTotal`, 2-way RM ANOVA Geisser–Greenhouse/Huynh–Feldt sphericity, `LogRankSurvival` power) are wired, and remaining niche desktop GUI forms in `R23.3`–`R23.6` are **deferred** until requested by Beta users.

### R23.3 Data reduction, curve calculus, unwired transforms & chained Monte Carlo simulation
Owner: maintainers · Status: deferred (headless L0–L5 core landed in `84ed032` / `c750756`; `CurveCalculus`, `RowStatistics`, and `FractionOfTotal` desktop GUI complete; remaining extended-transform & Monte Carlo GUI deferred) · Was: reference-coverage audit 2026-11-26 (Cluster 4a) · Depends on: none · Scheduling: no milestone assigned

- [x] Add standalone **`RowStatistics`** (`AnalysisKind` + `ALL_ANALYSIS_DESCRIPTORS`: per-row Totals, Means with SD/SEM/%CV/CI, Medians with Quartiles/Min–Max/Percentiles, and Geometric Means with GeoSD/CI, emitting an analyzable table + auto-graph) and standalone **`FractionOfTotal`** (row, column, grand, or all-three totals + exact/Wilson binomial proportion CIs, retiring dead `TransformKind::FractionOfTotal`). *(Headless core landed in `84ed032`; desktop Analyze catalog, parameter modals, 16-locale strings & `EguiHumanPathDriver` coverage completed 2026-12-01.)*
- [x] Wire `apply_curve_calculus_to_sheet` (`crates/transform/src/curve.rs`) end-to-end as first-class XY analyses for **1st Derivative**, **2nd Derivative**, **Cumulative Integral**, and **Savitzky–Golay Smoothing** (coordinating directly with [`R19.2`](history/roadmap/r19.md#r192-high-usage-statistical-analyses--graph-families) smoothing). *(Headless core landed in `84ed032`; picker/UI polish in `c750756`.)*
- [x] Expose the 4 already-implemented `BaselineKind` variants (`ColumnsMean`, `Constant`, `RowRangeMean`, `FirstAndLastLinear`) through `TransformAnalysisSpec::RemoveBaseline` alongside paired every-other-column, OLS-with-X, Add/Multiply, and retain-unselected-columns options; add pharmacology linearizing presets (Eadie–Hofstee, Hanes–Woolf, Hill, Scatchard), `Interchange X and Y`, zero-concentration substitution, asymmetric 95% CI error-bar transform policy, and extended `Extract & Rearrange` options (`Complete Rows Only`, `Subject Variable`, `Custom Row Titles`, Contingency count variable). *(Headless core landed in `84ed032`.)*
- [x] Implement **Chained Monte Carlo Simulation** (deterministic seeded loop over $N$ iterations driving downstream analyses, tabulating hooked constants, evaluating `"Hit"` criteria into `Hits`/`Not Hits`/`All` tabs, and wiring `FitFlagRules::exclude_flagged_from_summary`), plus **Simulate $2 \times 2$ Contingency** (4 sampling designs) and random-effects/outlier Column simulation; back all new routines with `D1` R/SciPy oracles and bounded iteration budgets. *(Headless core & `D1` oracles landed in `84ed032`.)*
- Deferred: remaining desktop GUI forms for extended `RemoveBaseline`/`Extract & Rearrange` options, contingency/column simulation, and chained `MonteCarloSimulation` (all remain available via CLI/MCP and `.prism`/`.pzfx` recompute).

### R23.4 RM 2-/3-way sphericity, ANOVA completeness, consensus K-means, PCA depth & survival power
Owner: maintainers · Status: deferred (headless L0–L5 core landed in `84ed032`; 2-way RM GG/HF sphericity & `LogRankSurvival` power desktop GUI complete; remaining GUI controls deferred) · Was: reference-coverage audit 2026-11-26 (Cluster 4b) · Depends on: none · Scheduling: no milestone assigned

- [x] Replace hardcoded `RmSphericityCorrection::None` in `crates/stats/src/anova/sheet/factorial.rs` with user-selectable Geisser–Greenhouse and Huynh–Feldt corrections on 2-way and 3-way RM ANOVA; add a 4-mode zero/negative REML variance-component policy, 2-way `"cells differing by only one factor"` + 3-tier family partitioning, preselected comparison pairs, 3-way all-8 RM factor combinations & `Consolidate Data`, Multifactor selective individual terms & `Swap direction`, and Spearman heteroscedasticity checks in 2-/3-way/Multifactor ANOVA. *(Headless core landed in `84ed032`; 2-way RM ANOVA Geisser–Greenhouse / Huynh–Feldt desktop GUI, REML/matching enablement predicates, 16-locale strings & `EguiHumanPathDriver` coverage completed 2026-12-01.)*
- [x] Add a **K-Means 17-index consensus optimal-$k$ engine** (`Calinski–Harabasz`, `Davies–Bouldin`, `Dunn`, `Gap`, `Hartigan`, `Ball–Hall`, `Krzanowski–Lai`, etc.) with `Cluster metrics` tab and Gap plot, Hartigan–Wong and MacQueen K-means algorithms, K-means ANOVA summary tab, hierarchical clustering direction (`Rows`/`Cols`/`Both`) + independent scaling + cut-height clustering, and PCA custom eigenvalue / fixed-$k$ / cumulative-% retention + extra diagnostic matrix tabs. *(Headless core landed in `84ed032`.)*
- [x] Add **Survival Power Analysis** (`PowerTestFamily::LogRankSurvival`, Schoenfeld / Freedman log-rank sample-size, power, and detectable hazard-ratio solves + sensitivity grid) and write formal implementation specs in [`statistics-implementation.md`](implementation/statistics-implementation.md) and [`graphing-and-layouts.md`](implementation/graphing-and-layouts.md) for [`R19.2`](history/roadmap/r19.md#r192-high-usage-statistical-analyses--graph-families) Frequency Distribution/Histogram and Gardner–Altman Estimation Plots; verify all statistical outputs against `D1` R `4.5.2` oracles. *(Headless core, specs, `D1` oracles & Power Studio GUI landed.)*
- Deferred: remaining desktop GUI controls for REML zero-variance policy, factorial comparison family modes/preselected pairs, 3-way all-8 RM flags, consensus K-means/HClust/PCA depth options (all remain available via CLI/MCP).

### R23.5 Multivariable GLM (§5.4) & Cox PH regression completeness
Owner: maintainers · Status: deferred (headless L0–L5 core landed in `84ed032`; desktop GUI controls deferred) · Was: reference-coverage audit 2026-11-26 (Cluster 3a; [`curve-fitting-implementation.md`](implementation/curve-fitting-implementation.md) §5.4) · Depends on: none · Scheduling: no milestone assigned

- [x] Implement [`curve-fitting-implementation.md`](implementation/curve-fitting-implementation.md) §5.4 on `GlmSpec` (`crates/doc/src/analysis.rs`, `crates/stats/src/regression.rs`): 2-way and 3-way interaction terms, polynomial powers ($X^2, X^3$) and $\sqrt{X}$ transforms, `include_intercept: bool`, nested GLM comparison (Extra-SS *F* / deviance LRT / $\Delta\text{AIC}_c$), linear observation weights, Poisson Pearson dispersion & quasi-Poisson / sandwich SE scaling, row-level leverage / Cook's $D$ / DFBETAs / residual plots, automatic out-of-sample row prediction (blank $Y$), text 2-level outcomes, configurable logistic classification cutoff, profile-likelihood vs. Wald CIs, SE of OR/IRR, parameter correlation heatmap, and Multiple Logistic diagnostic graphs. *(Headless core & `D1` oracles landed in `84ed032`.)*
- [x] Extend Cox PH & Kaplan–Meier (`crates/stats/src/survival.rs`): 2-/3-way interactions and predictor transforms in Cox PH, covariate-profile predicted survival curves, nested Cox likelihood-ratio model comparison, Cox VIF & parameter correlation matrix, Cox–Snell and covariate residual plots, configurable event/censoring codes & `"Treat other values as"` (enabling reverse-KM median follow-up via manual code swap), `MultipleVariables` multi-status/multi-grouping KM, and ratio of median survival + CI; verify every routine against `D1` R `4.5.2` (`stats::lm`, `stats::glm`, `survival::coxph`, `confint`) oracles. *(Headless core & `D1` oracles landed in `84ed032`.)*
- Deferred: desktop GUI forms for GLM §5.4 and Cox PH extensions (all remain available via CLI/MCP and `.prism`/`.pzfx` recompute).

### R23.6 Nonlinear regression constraints, derived-CI transforms, equation catalog, DSL depth & theoretical plotting (§6.2)
Owner: maintainers · Status: deferred (headless L0–L5 core landed in `84ed032`; desktop GUI controls deferred) · Was: reference-coverage audit 2026-11-26 (Cluster 3b; [`curve-fitting-implementation.md`](implementation/curve-fitting-implementation.md) §6.2) · Depends on: none · Scheduling: no milestone assigned

- [x] Add **relational parameter-vs-parameter inequality constraints** ($\theta_a > \theta_b$, e.g. `KFast > KSlow`, `KdLo > KdHi`), **derived-scalar SE/CI propagation** (extending `DerivedScalar` with delta-method / monotonic-endpoint CIs) and **`Y[expr]` / `X[expr]` curve-evaluation syntax** in `[Transforms]`, custom equation **`[Constraints]` block** (including mandatory-constant prompts), `"Clone built-in equation"`, persistent cross-project **User Equation Library**, and **`MultipleVariables` unknown interpolation** (retaining blank-$X$ / blank-$Y$ rows in `crates/fit/src/types.rs`). *(Headless core landed in `84ed032`.)*
- [x] Add the 7 missing modern built-in equations (`Padé (1,1)` approximant, `Horizontal line`, `Semilog X-linear / Y-log`, `Sum of two Lorentzians`, 3 fixed-scale `Cumulative Gaussian` forms) and 12 legacy reparameterizations (for `.pzfx` backward compatibility); resolve the 8 built-in parameterization divergences (`operational_model_agonist` `<A>` vs `<~A>`, `5PL`, `two_sites_fit_ki` `HotKdHi`/`HotKdLo`, `association_kinetics_one_conc`, `allosteric_ec50_shift`, `lorentzian` HWHM vs FWHM, wave `Wavelength`, and `LogisticGrowth`/`GompertzGrowth` inflection-point derived transforms) via clean additive IDs/aliases without breaking existing saved projects. *(Headless core landed in `84ed032`.)*
- [x] Close custom DSL syntax & diagnostic gaps (`Y' = ...`, `Y[0]`, `[]`/`{}` grouping, `\` line continuation, stepped `<A:J,3>` and multi-letter `<AA>` selectors, variadic `AND`/`OR`, missing aliases, Adjusted/Weighted $R^2$, RMSE, Poisson pseudo-$R^2$/dispersion, `HomoscedasticityPlot`, `ActualVsPredictedPlot`, `ResidualVsRowPlot`), and implement [`curve-fitting-implementation.md`](implementation/curve-fitting-implementation.md) §6.2 multi-dataset Info-hooked continuous ($z, t, F, \chi^2$) tail-shading and discrete (`Binomial`, `Poisson`) PMF plotting (`Plot a function`), backed by `D1` R `4.5.2` and `mpmath` oracles. *(Headless core & `D1` oracles landed in `84ed032`.)*
- Deferred: desktop GUI forms for relational constraints, User Equation Library / Clone built-in equation browser, and §6.2 `Plot a function` theoretical distribution overlays (all remain available via CLI/MCP and `.prism`/`.pzfx` recompute).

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

[`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate) (**Beta**) promoted 10 corpus-verified `.prism` analysis designs to live recompute with transient disagreement warnings and snapshot fallback (`includeInteractionTerm: false` translates to `max_interaction_order = 1` and stays unpromoted). Follow-up issues `#71`–`#82` are fixed and archived ([`R25.2`–`R25.4`](history/roadmap/r25.md#r252-imported-analysis-accuracy-gaps-post-beta)); remaining unpromoted designs stay read-only snapshots until [`R25.6`](#r256-re-verify-the-fixed-imported-analysis-designs-against-the-corpus-post-beta) promotes them via corpus re-verification into `VERIFIED_ANALYSIS_DESIGNS` (cached `.prism` values stay a consistency check, never ground truth `D1`).

### R25.6 Re-verify the fixed imported analysis designs against the corpus (post-Beta)
Owner: open · Status: todo · Was: split from [`R25.2`](history/roadmap/r25.md#r252-imported-analysis-accuracy-gaps-post-beta)–[`R25.3`](history/roadmap/r25.md#r253-imported-analysis-translation-coverage-post-beta) 2026-12-01 · Depends on: the local third-party corpus (gitignored `corpus/`) · Gate: post-Beta

- [ ] Re-run `cargo xtask interop-corpus` after the `#71`–`#79` fixes and add each design that now meets the [`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate) promotion bar (Mann–Whitney, Kruskal–Wallis with Dunn, two-way repeated-measures ANOVA, nonlinear regression, normality tests, selected-pairs and control-vs-all post-tests, expression transforms) to `VERIFIED_ANALYSIS_DESIGNS`, recording the results in [`evidence/interop-format-notes.md`](evidence/interop-format-notes.md). Designs that miss the bar stay read-only snapshots with the remaining disagreements explained.

### R25.5 Probe Set E external verification for data-only archive export (post-Beta)
Owner: open · Status: todo · Was: `.prism` writer Probe Set D follow-up 2026-11-29 · Depends on: Beta `.prism` data-only writer (Set D fixes) · Gate: post-Beta

Run a final confirmation pass on the Beta `.prism` data-only writer's Set D wire-format fixes in external `.prism` readers:

- [ ] Generate and run a compact **Probe Set E** pack directly from `curvebook-cli export` (without hand-edited patches) covering every Set D fix: inferred fractional `decimalsLength` (floats without integer rounding, pure integers without trailing `.00`, integer `N` subcolumns), `MultipleVariables` (`VariableDataSet` text/categorical/continuous columns and `categories`), `Nested` and `Grouped` per-group subcolumn titles (`DATASETS_USES_OWN_TITLES`), generated `series` X (`SeriesReplicate`), `timeSpan` X (`hh:mm:ss` CSV values and Title-Case units), `y_plus_minus` (`+Error`/`-Error`) vs. `y_high_low` (Upper/Lower Limits), non-overlapping rich-text title partitions, and data-sheet `FloatingNote` entries (plus optional `date` / `y_errorBar` X edge cases).
- [ ] Record the Probe Set E verification results in [`docs/evidence/interop-format-notes.md`](evidence/interop-format-notes.md) and [`docs/pzfx-format-specification.html`](pzfx-format-specification.html) (keeping clean-room boundaries: zero vendor screenshots or fixtures in the repository).

---

## R26 Modern statistical methods (post-Beta; non-blocking)

**Goal (proposed 2026-12-01):** Add widely cited modern methods that a 2026-12-01 gap review found missing from `crates/{math,stats,chart}`. Suggested order: [`R26.1`](#r261-negative-binomial-regression-for-overdispersed-counts) → [`R26.2`](#r262-equivalence-testing-with-two-one-sided-tests) → [`R26.3`](#r263-restricted-mean-survival-time) → [`R26.4`](#r264-brunnermunzel-rank-test-for-unequal-variances) → [`R26.5`](#r265-bootstrap-confidence-intervals-percentile-and-bca) → [`R26.6`](#r266-bayes-factors-for-t-tests); [`R26.7`](#r267-bootstrap-estimation-plots-optional) is optional. Each item lands `L0`–`L5` first with `D1` citations, degenerate-input tests, and R `4.5.2` / SciPy / `mpmath` oracles. Copyleft R packages may serve only as black-box numeric oracles: compare outputs, never read or translate their source ([`clean-room.md`](clean-room.md)). Persisted spec changes follow [`file-formats.md`](file-formats.md) and regenerate `docs/commands.md` and `docs/schemas/*.schema.json`. Then add thin GUI controls, extend an existing five-stage `WorkflowRun` test, and add a short Tier 1 methods paragraph.

### R26.1 Negative binomial regression for overdispersed counts
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 14–22 h

Count outcomes in biology (cells, colonies, events) are usually overdispersed. `GlmFamily` stops at `Linear`, `Logistic`, and `Poisson`, and quasi-Poisson scaling ([`R23.5`](#r235-multivariable-glm-54--cox-ph-regression-completeness)) does not give a likelihood for model comparison.

- [ ] Add `GlmFamily::NegativeBinomial` (NB2, log link) to `GlmSpec`. Estimate θ by maximum likelihood alternated with IRLS (Lawless 1987; Venables & Ripley 2002 §7.4; Hilbe 2011). Report θ with its SE, incidence-rate ratios with Wald and profile-likelihood CIs, deviance, AIC/AICc, and a Poisson-vs-NB likelihood-ratio test using the boundary ½χ²₀ + ½χ²₁ mixture (Self & Liang 1987).
- [ ] Define degenerate cases: θ → ∞ (report the Poisson limit, not a failure), all-zero or constant outcomes, negative or non-integer counts (typed error), and separation or non-convergence (bounded iterations, typed error).
- [ ] `D1` oracle: `MASS::glm.nb` and `stats::anova` on R `4.5.2` for coefficients, θ, SEs, and LRT, plus at least one overdispersed and one near-Poisson dataset.
- [ ] GUI: family choice in the GLM dialog; extend the GLM human-path workflow.
- [ ] Decide on and record whether zero-inflated or hurdle variants (Lambert 1992) join this item or stay parked.

### R26.2 Equivalence testing with two one-sided tests
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 8–12 h

- [ ] Add TOST (Schuirmann 1987; Lakens 2017) to one-sample, paired, and unpaired (Student and Welch) two-group comparisons, with lower and upper equivalence bounds in raw units or as a standardized effect. Report both one-sided *t*, df, and *p*, the overall TOST *p*, the 1 − 2α CI, and a plain-language decision. Standardized bounds use the pooled SD, and the result says so.
- [ ] Define degenerate cases: bounds not strictly ordered or non-finite, zero variance, and *n* < 2 (typed errors).
- [ ] `D1` oracle: R `4.5.2` `stats::t.test` with shifted `mu` and one-sided alternatives (both tests independently), cross-checked against Lakens 2017 worked examples.
- [ ] GUI: an "Equivalence test" option with bound inputs on the two-group dialog; extend an existing two-group workflow.

### R26.3 Restricted mean survival time
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 10–16 h

- [ ] Add RMST up to a horizon τ to the Kaplan–Meier output (`crates/stats/src/survival.rs`): per-group RMST with SE and CI (Greenwood-type variance; Klein & Moeschberger 2003), and between-group difference and ratio with CIs and *p* (Royston & Parmar 2013; Uno et al. 2014). Default τ is the smallest of the groups' largest follow-up times, and the result states the τ used.
- [ ] Define degenerate cases: τ ≤ 0 or beyond a group's last follow-up (typed error), groups with no events, all-censored data, tied times, and a single group (no comparison).
- [ ] `D1` oracle: `survRM2::rmst2` and `survival::survfit` restricted means (`print(..., rmean = τ)`) on R `4.5.2`.
- [ ] GUI: RMST horizon option in the survival dialog and a results tab; extend the survival human-path workflow.

### R26.4 Brunner–Munzel rank test for unequal variances
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 6–10 h

- [ ] Add the Brunner–Munzel test (Brunner & Munzel 2000) as an unpaired nonparametric option next to Mann–Whitney. Report the relative effect p̂ = P(X < Y) + ½P(X = Y) with its CI, the statistic, Satterthwaite-type df, and *p*. Add a seeded, bounded permutation version for small samples (Neubert & Brunner 2007).
- [ ] Define degenerate cases: complete separation (zero estimated variance; follow Neubert & Brunner's documented handling and state it in the result), all values tied, and *n* < 2 per group.
- [ ] `D1` oracle: `scipy.stats.brunnermunzel` plus R `4.5.2` `brunnermunzel::brunnermunzel.test` (black-box numbers).
- [ ] GUI: test choice on the two-group dialog; extend the nonparametric two-group workflow.

### R26.5 Bootstrap confidence intervals (percentile and BCa)
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 12–18 h

- [ ] Add a shared seeded, bounded, `wasm32`-clean resampling helper (reusing `crates/math/src/rng.rs`) with percentile and bias-corrected and accelerated (BCa) intervals: bias correction z₀ and jackknife acceleration *a* (Efron 1987; Efron & Tibshirani 1993; DiCiccio & Efron 1996). Store the seed and resample count with the result so reruns reproduce it exactly.
- [ ] Offer bootstrap CIs for mean and median differences, Hedges' *g*, and Cliff's δ in two-group comparisons, and for the median in descriptive statistics.
- [ ] Define degenerate cases: *n* < 2, constant data (z₀ undefined, so fall back to a typed error rather than infinite limits), non-finite resample statistics, and resample counts outside the bounded budget.
- [ ] `D1` verification: exact checks of z₀ and *a* on fixed resample sets against hand-computed and `mpmath` values; agreement with `boot::boot.ci` (R `4.5.2`) and `scipy.stats.bootstrap` within documented Monte Carlo tolerances; and a seeded coverage simulation on normal and skewed data.
- [ ] GUI: "Bootstrap CI" option with resample count and seed on the two-group and descriptive-statistics dialogs.

### R26.6 Bayes factors for t-tests
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 8–14 h

- [ ] Add the default JZS Bayes factor (Rouder et al. 2009; Jeffreys 1961; Ly, Verhagen & Wagenmakers 2016) to one-sample, paired, and pooled two-sample *t* tests, computed from *t*, effective *N*, and df by one-dimensional adaptive quadrature in log space (`crates/math/src/quad.rs`). Report BF₁₀, BF₀₁, and log₁₀ BF with the Cauchy prior scale *r* (default √2/2, presets 1 and √2) always shown, plus a BF-vs-*r* robustness curve. Welch tests show the option disabled with a reason (no standard JZS form).
- [ ] Define degenerate cases: *t* = 0, very large \|*t*\| (no overflow, via log space), df < 1, zero variance, and *r* ≤ 0 or non-finite (typed errors).
- [ ] `D1` oracle: Rouder et al. 2009 worked values, `BayesFactor::ttestBF` on R `4.5.2` (black-box numbers only), and independent `mpmath` quadrature of the same integral.
- [ ] GUI: "Bayes factor" option with prior-scale input on the *t*-test dialogs, and a short Tier 1 note on reading Bayes factors and why the prior scale matters.
- [ ] Optional follow-up (separate PR): one-sided Bayes factors (Morey & Wagenmakers 2014) and the correlation Bayes factor (Ly et al. 2016). ANOVA and regression Bayes factors (Rouder et al. 2012) stay out of scope.

### R26.7 Bootstrap estimation plots (optional)
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: [`R26.5`](#r265-bootstrap-confidence-intervals-percentile-and-bca) · Gate: optional, post-Beta (non-blocking) · Est. note: 16–26 h

Extends the existing two-group Gardner–Altman builder (`crates/chart/src/multivariate_layout/diagnostics/estimation_plot.rs`) toward the estimation graphics of Ho et al. 2019, keeping CurveBook's own visual design.

- [ ] Show the bootstrap sampling distribution of each effect as a half-violin with its BCa CI from `R26.5`, with effect size choices of mean difference, median difference, Hedges' *g*, and Cliff's δ.
- [ ] Add Cumming-style multi-group plots: shared control, several independent two-group pairs, and paired or repeated-measures designs with slope lines, with raw data drawn as a swarm and effects on an aligned lower panel (Cumming 2012; Ho et al. 2019).
- [ ] Verify through chart-suite layout invariants (axis alignment of zero difference with the control mean, CI endpoints matching `R26.5` results) and a GUI workflow; delta-delta and mini-meta-analysis stay out of scope.

### R26.8 Complete the standard p-value adjustment set
Owner: open · Status: todo · Was: feature comparison review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 8–12 h

`crates/stats/src/multiplicity.rs` already adjusts *p* values with Bonferroni, Šidák, Holm, Holm–Šidák, Benjamini–Hochberg, Benjamini–Yekutieli, and two-stage BKY. Hochberg and Hommel are missing, so the standard set of adjustments people expect (`holm`, `hochberg`, `hommel`, `bonferroni`, `BH`/`fdr`, `BY`) is incomplete.

- [ ] Add `MultiplicityProcedure::Hochberg` (step-up; Hochberg 1988, *Biometrika* 75:800–803, doi:10.2307/2336325) and `MultiplicityProcedure::Hommel` (Hommel 1988, *Biometrika* 75:383–386, doi:10.2307/2336190), both reported as adjusted *p* values (Wright 1992, *Biometrics* 48:1005–1013, doi:10.2307/2532694). Implement from the papers only; R's source is copyleft and must not be read ([`clean-room.md`](clean-room.md)).
- [ ] Offer both wherever Holm is offered today: the standalone *P*-value stack analysis (`pvalue_stack.rs`), multiple row *t* tests, and the post-test choices that use `adjust_p_values`. State in the result that both assume independent or positively dependent tests (Sarkar & Chang 1997, doi:10.2307/2965431; Sarkar 1998, doi:10.1214/aos/1028144846), and point to Holm or Benjamini–Yekutieli otherwise.
- [ ] Accept the short names `holm`, `hochberg`, `hommel`, `bonferroni`, `BH`, `fdr` (same as `BH`), and `BY` as input aliases for the matching procedures in commands and MCP, and list them in `docs/commands.md`. Methods-report prose cites Holm 1979, Benjamini & Hochberg 1995, Benjamini & Yekutieli 2001, and the two new papers, with Shaffer 1995 (doi:10.1146/annurev.ps.46.020195.003021) as the review reference.
- [ ] Define degenerate cases: an empty list, a single *p* value (every method returns it unchanged), ties, *p* values of exactly 0 or 1, and `NaN` or out-of-range input (typed error, or excluded and reported, matching the existing procedures).
- [ ] `D1` oracle: R `4.5.2` `stats::p.adjust` as a black-box oracle for all seven names on random, tied, and boundary inputs, plus hand-computed Hochberg and Hommel cases from the original papers. Check the invariants: adjusted values are monotone in the raw ordering, never below the raw value, never above 1, and Hommel ≤ Hochberg ≤ Holm.
- [ ] GUI: add both to the procedure choices and extend the *P*-value stack workflow test.

### R26.9 Newcombe score interval for the ROC AUC
Owner: open · Status: todo · Was: feature comparison review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 6–10 h

The ROC AUC interval (`crates/stats/src/roc.rs`) is a Wald interval from the DeLong or Hanley–McNeil SE, with a Wilson fallback under complete separation. Wald intervals behave poorly near 0 and 1, where good diagnostic markers live.

- [ ] Add the score-type interval recommended by Newcombe (2006, *Statistics in Medicine* 25(4):559–573, Part 2: asymptotic methods) as an AUC CI option, keeping DeLong as the default.
- [ ] Define degenerate cases: AUC of exactly 0 or 1 (the interval stays inside [0, 1] without a fallback), heavy ties, one subject in a group, and empty groups (typed error).
- [ ] `D1` oracle: Newcombe's published worked examples plus an independent `mpmath` root-finding implementation of the same interval.
- [ ] GUI: CI method choice in the ROC dialog; extend the ROC workflow test.

### R26.10 AR(1) covariance for REML mixed models
Owner: open · Status: todo · Was: feature comparison review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 10–16 h

Repeated-measures mixed models (`crates/stats/src/anova/reml.rs`) offer only compound symmetry and unstructured covariance (`ResidualCovariance`). Compound symmetry is often too strict for measurements over time, and unstructured needs many parameters for long series. Random slopes and other longitudinal structures are [parked](#parked).

- [ ] Add `ResidualCovariance::Ar1` (first-order autoregressive: correlation ρ^|i−j| between timepoints *i* and *j*) for equally spaced timepoints. Refuse unequal spacing with a typed error; continuous-time AR(1) is out of scope.
- [ ] Report AIC and BIC for every structure so users can compare them on the same fixed effects (Wolfinger 1993, *Communications in Statistics – Simulation and Computation* 22(4):1079–1106; Pinheiro & Bates 2000). Keep Satterthwaite and Kenward–Roger degrees of freedom working for AR(1).
- [ ] Define degenerate cases: ρ near ±1 (fit on a bounded transformed scale), two timepoints (AR(1) matches compound symmetry; say so in the result), subjects with missing timepoints, and non-convergence (bounded iterations, typed error).
- [ ] `D1` oracle: R `4.5.2` `nlme::gls` with `corAR1`, as black-box numbers only, on at least one balanced and one unbalanced dataset.
- [ ] The new `ResidualCovariance` variant is persisted, so follow the [format migration and schema rules](file-formats.md#3-adding-a-versionstep-migration--updating-schemas). Add the choice to the mixed-model dialog and extend the repeated-measures workflow test.

---

## Order and dependencies

Active tracks only; see [earlier sequencing](history/roadmap.md#earlier-sequencing) for completed work.

| Track | Open items | Depends on | Target gate |
|---|---|---|---|
| **Beta hosted checks & rehearsal** | [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline), [`R12.1`](history/roadmap/r12.md#r121-documentation-site-on-github-pages) (done) | Apple credentials (configured); all local Beta code complete | **Beta** |
| **Optional pre-Beta analytical wave** | [`R23.3`](#r233-data-reduction-curve-calculus-unwired-transforms--chained-monte-carlo-simulation)–[`R23.6`](#r236-nonlinear-regression-constraints-derived-ci-transforms-equation-catalog-dsl-depth--theoretical-plotting-62) (headless core landed locally; GUI controls open) | Coordinates with [`R19.2`](history/roadmap/r19.md#r192-high-usage-statistical-analyses--graph-families) (done) | Optional before **Beta** |
| **Contributor audits** | [`R16.21`](#r1621-slice-based-audits-by-trusted-contributors) | None | None |
| **Desktop & engine simplification follow-ups** | [`R16.20`](#r1620-apply-graph-presets-through-one-engine-path) (done), [`R16.22`](#r1622-typed-engine-command-enum-and-in-process-execution-path)–[`R16.24`](#r1624-unify-live-and-headless-control-dispatch-and-decompose-desktop-host), [`R10.42`](#r1042-make-ordinary-copy-work-for-figures) (done) | [`R10.40`](history/roadmap/r10.md#r1040-consolidate-graph-formatting-in-the-inspector) (done) | None |
| **Post-Beta distribution & citation** | [`R14.5`](#r145-mcp-bundle-mcpb-and-mcp-registry-listing-post-beta) | [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) | Post-**Beta** |
| **Post-Beta polish & external QA** | [`R10.32`](#r1032-desktop-workbench-authoring-welcome-hub-paste-transpose--sheet-lifecycle-ergonomics)–[`R10.33`](#r1033-advanced-importpaste-special-live-link-persistence--export-figure-options), [`R17.2`](#r172-downstream-vector-and-document-export-interoperability)–[`R17.4`](#r174-live-llm-mcp-usability-trials-and-ergonomics-fixes) | Independent (external apps/hardware for `R17.2`–`R17.4`) | Post-**Beta** |
| **Post-Beta plate-reader interoperability** | [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) | [`R17.7`](history/roadmap/r17.md#r177-multi-block-tabular-import-standalone-auc-analysis-and-composable-microplate-mapping) (done); verify the OpenReadout JSON contract on two export families | None (post-Beta) |
| **Post-Beta analytical & graphing backlog** | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta) | **Beta** release | Post-**Beta** |
| **Post-Beta imported-analysis accuracy & interop** | [`R25.5`](#r255-probe-set-e-external-verification-for-data-only-archive-export-post-beta) (Probe Set E `.prism` export verification), [`R25.6`](#r256-re-verify-the-fixed-imported-analysis-designs-against-the-corpus-post-beta) (corpus promotion of fixed designs) | [`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate)–[`R25.4`](history/roadmap/r25.md#r254-interop-follow-ups-saving-rebuilt-graphs--post-test-cost-post-beta) (done) | Post-**Beta** |
| **Post-Beta modern statistical methods** | [`R26.1`](#r261-negative-binomial-regression-for-overdispersed-counts)–[`R26.6`](#r266-bayes-factors-for-t-tests), [`R26.8`](#r268-complete-the-standard-p-value-adjustment-set)–[`R26.10`](#r2610-ar1-covariance-for-reml-mixed-models); optional [`R26.7`](#r267-bootstrap-estimation-plots-optional) | None (`R26.7` needs `R26.5`) | None (post-Beta) |
| **Post-Beta office export & undo polish** | [`R17.9`](#r179-word-and-powerpoint-export), [`R17.10`](#r1710-group-repeated-small-edits-into-one-undo-step) | None | None (post-Beta) |
| **1.0 desktop QA, signing & translations** | [`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa), [`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate), [`R8.5`](#r85-cross-os-hardware-cjkrtl-desktop-qa--installersigning-hardening), [`R8.11`](#r811-windows-authenticode-signing-after-beta), [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate) (`ar`/`he` RTL unlikely) | [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) | **1.0** |
| **Microsoft Store (MSIX)** | [`R8.9`](#r89-windows-msix-packaging--microsoft-store-distribution) | Packaging independent; submission needs `R14.1`, `R8.5`, `R10.13` | Store channel |

**Open decisions:** `R14.2` CI runner egress allowlist.
---

## Release Gates

Legacy `G1`–`G14`, `Slice 0`, `S1`–`S2`, `M0`–`M8+`, and `#known-defects` records live in [`history/legacy-ids-and-defects.md`](history/legacy-ids-and-defects.md). Under [`R0.21`](history/roadmap/r0.md#r021-strict-alpha-branding-and-asset-provenance-gate), [`R12.8`](history/roadmap/r12.md#r128-search-discoverability-for-the-pages-site), and [`R10.34`](history/roadmap/r10.md#r1034-main-gui-file-extension-naming-for-imported-project-files-beta-gate), lowercase `".pzfx files"` and `".prism files"` are allowed and preferred on user-facing surfaces; all other third-party names stay excluded (`cargo xtask brands`).

| Release Gate | Required Items | Status |
|---|---|---|
| **Alpha** | `R7.3`, `R7.4`, `R0.20`, `R0.21` | **Released 2026-11-17** as [`v0.1.0-alpha.1`](https://github.com/HauserGroup/curvebook/releases/tag/v0.1.0-alpha.1). |
| **Human GUI workflows** | `R10.23`, `R15.1`–`R15.10`, `R13.1`–`R13.10`, `R10.25`–`R10.28` (**Beta**); `R10.13`, `R10.24` (**1.0**) | **Beta automated gate done (`65 / 65` five-stage `EguiHumanPathDriver` runs).** Recorded human/computer-use walkthroughs (`R10.13`, `R10.24`) remain **1.0**. |
| **Beta** | **Alpha** + `R0.27`, `R0.36`, `R5.4`, `R10.23`, `R10.25`–`R10.30`, `R10.34`, `R12.4`–`R12.5`, `R13`, `R15`, `R20.19`, `R22`, `R25.1`, [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline), [`R12.1`](history/roadmap/r12.md#r121-documentation-site-on-github-pages) (done) | **All Beta gates complete:** hosted CI and signed `v0.1.0-alpha.4` rehearsal release (`R14.1`, 2026-11-29) and live Pages HTTP smoke check (`R12.1`, 2026-11-30). Zero manual human steps. |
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
- **Random slopes and other longitudinal covariance structures in mixed models:** deferred 2026-12-01. Random slopes need numeric time and regression-style longitudinal modelling, which falls outside table-based repeated measures; Unstructured already covers the short series typical of bench experiments. Only AR(1) is planned ([`R26.10`](#r2610-ar1-covariance-for-reml-mixed-models)).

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
| [R8 Desktop & WebAssembly live shell, localization & `1.0` hardening](history/roadmap/r8.md#r8-desktop--webassembly-live-shell-localization--10-hardening) | [`R8.1`](history/roadmap/r8.md#r81-pure-rust-uiapp-shell-software-rgba-compositor-hidpirtl-input--webworkspacehost)–[`R8.4`](history/roadmap/r8.md#r84-live-wasm32-unknown-unknown-trunk-webgpuwebgl2-browser-hosting), [`R8.6`](history/roadmap/r8.md#r86-semantic-ui-inspection-gui-mcp-toolset--strict---gui-only-lock)–[`R8.8`](history/roadmap/r8.md#r88-clean-room-28-workflow-gui_only-acceptance-suite), [`R8.10`](history/roadmap/r8.md#r810-signed-macos-installers--download-verification-beta-gate) *(merged)*, [`R8.13`](history/roadmap/r8.md#r813-older-macos-metal-device-lost-hardening--windows-console-suppression) |
| [R9 Post-parity scientific quality-of-life suite](history/roadmap/r9.md#r9-post-parity-scientific-quality-of-life-suite) | [`R9.1`](history/roadmap/r9.md#r91-non-destructive-table-archetype-conversion-qol-1)–[`R9.9`](history/roadmap/r9.md#r99-live-color-vision-deficiency--grayscale-canvas-preview-qol-9), [`R9.12`](history/roadmap/r9.md#r912-categorical--continuous-table-analysis-completions-qol-12), [`R9.14`](history/roadmap/r9.md#r914-experimental-subject-randomization--random-subset-sampling-qol-14), [`R9.16`](history/roadmap/r9.md#r916-live-best-fit-tex-equation-annotations-equations-only-qol-16)–[`R9.17`](history/roadmap/r9.md#r917-extended-multivariable-clustering-glm--statistical-graphing-gui_only-acceptance-suite-qol-17); dropped `R9.13`, `R9.15` |
| [R10 Human-operable GUI & 50-workflow human completion](history/roadmap/r10.md#r10-human-operable-gui--50-workflow-human-completion) | [`R10.1`](history/roadmap/r10.md#r101-interactive-chrome-architecture-decision--spike)–[`R10.12`](history/roadmap/r10.md#r1012-import--paste-special-and-linked-region-provenance), [`R10.14`](history/roadmap/r10.md#r1014-external-branding-exclusion-sweep--gate)–[`R10.23`](history/roadmap/r10.md#r1023-close-the-remaining-desktop-gui-gaps-beta-gate), [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate)–[`R10.31`](history/roadmap/r10.md#r1031-desktop-graph-image-gallery--linked-region-ui-parity-fixes), [`R10.34`](history/roadmap/r10.md#r1034-main-gui-file-extension-naming-for-imported-project-files-beta-gate)–[`R10.41`](history/roadmap/r10.md#r1041-simplify-workspace-layout-and-result-navigation) |
| [R12 User documentation](history/roadmap/r12.md#r12-user-documentation) | [`R12.1`](history/roadmap/r12.md#r121-documentation-site-on-github-pages)–[`R12.5`](history/roadmap/r12.md#r125-getting-started-files-settings-and-support), [`R12.6`](history/roadmap/r12.md#r126-contributor-documentation-on-pages) *(dropped)*, [`R12.7`](history/roadmap/r12.md#r127-desktop-application-user-guide)–[`R12.14`](history/roadmap/r12.md#r1214-manual-rendering--layout-bug-fixes) |
| [R13 Advanced regression, composite graphing & layout objects](history/roadmap/r13.md#r13-advanced-regression-diagnostics-composite-graphing-layout-objects--65-workflow-human-completion) | [`R13.1`](history/roadmap/r13.md#r131-domain-restricted-regression-fit-identifiability-replicate-unknown-interpolation--outlier-overlays)–[`R13.10`](history/roadmap/r13.md#r1310-missing-format-graph-controls-and-65-workflow-control-gap-sweep) |
| [R14 Releases & distribution](history/roadmap/r14.md#r14-releases--distribution) | [`R14.2`](history/roadmap/r14.md#r142-release-sbom-and-ci-runner-hardening), [`R14.3`](history/roadmap/r14.md#r143-retry-transient-release-verification-failures), [`R14.6`](history/roadmap/r14.md#r146-alpha-to-beta-project-upgrade-test), [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline), [`R14.7`](history/roadmap/r14.md#r147-software-citation-citationcff-zenodo-doi--versioned-methods-paragraph-post-beta), [`R14.8`](history/roadmap/r14.md#r148-capture-a-beta-compatibility-baseline) |
| [R15 Modern egui desktop GUI overhaul (Beta gate)](history/roadmap/r15.md#r15-modern-egui-desktop-gui-overhaul-beta-gate) | [`R15.1`](history/roadmap/r15.md#r151-duplicate-menu-bar-suppression-backend-switch-accesskit-inspection-cpu-screenshot-fallback-driver-and-fontlocale-gates)–[`R15.10`](history/roadmap/r15.md#r1510-scientific-visual-design-language-derived-oklaboklch-tokens--structural-hierarchy-gates) |
| [R16 Core- and GUI-crate maintainability](history/roadmap/r16.md#r16-core--and-gui-crate-maintainability-no-gate) | [`R16.1`](history/roadmap/r16.md#r161-split-the-stats-anova-module-by-method-family)–[`R16.19`](history/roadmap/r16.md#r1619-replace-egui-combo-boxes-with-a-dropdown-that-can-grow-while-open) |
| [R17 Post-Beta adoption, interoperability & real-world polish](history/roadmap/r17.md#r17-post-beta-adoption-interoperability--real-world-polish) | [`R17.1`](history/roadmap/r17.md#r171-direct-xlsx-import-os-drag-and-drop-and-messy-spreadsheet-clipboard-paste), [`R17.5`](history/roadmap/r17.md#r175-real-world-legacy-project-import-hardening)–[`R17.7`](history/roadmap/r17.md#r177-multi-block-tabular-import-standalone-auc-analysis-and-composable-microplate-mapping) |
| [R19 Statistical, fitting & `D1` oracle breadth](history/roadmap/r19.md#r19-statistical-fitting--d1-oracle-breadth) | [`R19.1`](history/roadmap/r19.md#r191-descriptive-statistics-resultui-parity--nonlinear-identifiability-formatting)–[`R19.7`](history/roadmap/r19.md#r197-nonlinear-fit-report-clarity-per-dataset-goodness-of-fit--null-model-diagnostics) |
| [R20 Desktop GUI visual system & layout overhaul](history/roadmap/r20.md#r20-desktop-gui-visual-system--layout-overhaul) | [`R20.1`](history/roadmap/r20.md#r201-visual-design-system--layout-specification-overhaul)–[`R20.22`](history/roadmap/r20.md#r2022-apple-hig-alertmodal-button-order-macos-window-menu--menu-bar-parity) |
| [R21 Structural LOC, test-layer & documentation reduction](history/roadmap/r21.md#r21-structural-loc-test-layer--documentation-reduction-no-gate) | [`R21.1`](history/roadmap/r21.md#r211-retire---gui-only-and-synthetic-ui-automation-plumbing)–[`R21.4`](history/roadmap/r21.md#r214-reduce-documentation-footprint-audit-bloat-and-generated-files) |
| [R22 External scientific file compatibility & project merging](history/roadmap/r22.md#r22-external-scientific-file-compatibility--project-merging-beta-gate) | [`R22.1`](history/roadmap/r22.md#r221-external-interop-corpus-harness-and-real-file-import-defect-fixes-beta-gate)–[`R22.6`](history/roadmap/r22.md#r226-generic-curvebook-project-merging-consolidated-sheetid-renumbering--navigator-origin-badges-beta-gate) |
| [R23 Analytical, statistical, regression & formula breadth](history/roadmap/r23.md#r23-analytical-statistical-regression--formula-breadth) | [`R23.1`](history/roadmap/r23.md#r231-calculated-variables-formula-engine-parity-bug-fixes--window-semantics)–[`R23.2`](history/roadmap/r23.md#r232-complete-lognormal-hypothesis-testing-suite--standalone-normalitylognormality) |
| [R25 Imported analysis live recompute & interop accuracy](history/roadmap/r25.md#r25-imported-analysis-live-recompute--interop-accuracy) | [`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate)–[`R25.4`](history/roadmap/r25.md#r254-interop-follow-ups-saving-rebuilt-graphs--post-test-cost-post-beta) |
