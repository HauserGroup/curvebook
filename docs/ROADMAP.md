# CurveBook Roadmap

Claimable engineering roadmap for **CurveBook**, organized by current horizon rather than historical milestone number. Verified capabilities, live counts, and known limits live in [`STATUS.md`](STATUS.md); completed items are removed from this file and preserved in git history.

**Baseline (`2026-12-28`):** `v0.4.0` (`64eafbdf8`, released 2026-12-27, following `v0.3.0` `051ee3e10`, `v0.2.0` `d5020e0e`, and Beta `v0.1.0-beta.1`–`v0.1.0-beta.5`; Zenodo DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273)) is shipped across GitHub Releases (Developer ID macOS DMG, Certum Cloud Authenticode-signed Windows `x64`/`arm64` MSIs (`R8.11`), and FUSE-free Linux `.tar.gz` archives), the Homebrew tap (`R14.4`), the Microsoft Store ([`9PJ2H7W5LDWJ`](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ), `R8.9`), the official MCP Registry (`R14.5`), and `curvebook.org`. Post-`v0.4.0` `main` carries schema `v17`, `65 / 65` five-stage `egui 0.38` desktop workflows, `R33.1`–`R33.19` Statistical Philosophy Waves 1–3, `R36.1`–`R36.15` Design Philosophy waves (including `#688`, `#689`, `#695` dialog staging and Descriptive Statistics default trimming), `R26.19` (`#641`, desktop GUI controls and retrodesign companion graph for `R26.13`–`R26.16`), `R34.1`–`R34.5`/`R34.9`–`R34.14`/`R34.16` spec-vs-code gap closures (including `#639`, `#640`, and the untitled external `.pzfx` `low-high` import warning), `R35.1`–`R35.3`/`R35.5` audit hardening, `R37.1`–`R37.3` engine ergonomics, the Curvebook default palette (`#704`), pre-flight `project.audit` / CLI / MCP (`#665`), one-sample multiplicity & per-subject AUC (`#664`), statistical guardrails & normality/survival refinements (`#666`, `#667`), Nested two-tier hierarchy headers (`#668`), Linked sheets rename & parity (`#672`, `#674`, `#676`, `#677`), keyboard-only critical route & modal polish (`#691`–`#694`), and refreshed tutorials (`#705`); see [`STATUS.md`](STATUS.md) and git history for completed items.

---

## How to use this file

1. **Pick & claim:** pick an unblocked item from [Order and dependencies](#order-and-dependencies), mark `Status: in progress — claimed: <handle>, YYYY-MM-DD, branch <branch-name>` before branching (claims expire without visible progress per [`CONTRIBUTING.md` §3](../CONTRIBUTING.md#3-claiming-work-in-docsroadmapmd)), and read [`AGENTS.md`](../AGENTS.md), [`pitfalls.md`](pitfalls.md), and [`extending.md`](extending.md).
2. **One item per PR:** scope PRs to one `R<m>.<n>` item, use standard branch prefixes (`feature/`, `bugfix/`, `hotfix/`, `refactor/`, `docs/`, `test/`, `chore/`, `audit/`), and end squash PR titles with `(R<m>.<n>)`. Bug fixes outside planned work use `bugfix/issue-<N>-<slug>` and `Fixes #<N>`.
3. **Checkboxes & completion:** `- [ ]` lines track pending sub-tasks (`cargo xtask pending`); mark `- [x]` only after verification. When the item is finished, set its own line to `Status: done — <PR>` and leave its section in place until the next roadmap tidy. Hour estimates are single-agent notes only.
4. **Edit only your own item:** a feature, bugfix, or audit PR changes only its item's section (its `Owner · Status` line, checkboxes, and notes). It leaves the **Baseline** line, the [Order and dependencies](#order-and-dependencies) table, and other items alone, because every PR rewriting those shared lines made this file the most-conflicted one in integration merges. A maintainer updates them in a separate `docs/` roadmap-tidy PR after a wave or release lands: refresh the Baseline line and the table, remove `done` and dropped items (preserved in git history), fix inbound links, and keep Column 1 keys unique across every table in `ROADMAP.md` and `STATUS.md` (`cargo xtask status`). Planning PRs that add, split, or reorder items may edit the table too.
5. **Architecture rules:** follow [`AGENTS.md`](../AGENTS.md) §3 (headless-first `L0`–`L5` mutations, declarative seams per [`extending.md`](extending.md), typed errors, versioned files with forward-refusal per [`file-formats.md`](file-formats.md), and `curvebook-platform` atomic writes/checked locks/bounded subprocesses).

---

## Order and dependencies

Start with the [integrated development plan](development-plan.md). It explains the first parallel claims, the shared release evidence and the decisions behind this order. Search **Owns** below for the single delivery item for any [capability ID](specs/README.md). Historical references in the specs describe where a gap was found.

Active tracks grouped by horizon. The planning review uses v0.5.0 (`de6208e13`). The earlier release summary above is historical.

| Track | Open items | Depends on | Horizon |
|---|---|---|---|
| **Scientific figures and comparisons** | [R38](#scientific-figures-and-comparisons-r38) | R38.1–2 and R38.43–44 alongside R39 | R38.1–17 and R38.35–44 before 1.0, R38.18–34 in 1.x |
| **Scientific and everyday foundations** | [R39](#scientific-and-desktop-foundations-r39) | Independent entry points and shared R38 contracts | R39.27 before 1.0 |
| **Additive capabilities** | [R40](#additive-capabilities-r40) and [R26.12](#r2612-exclusion-sensitivity-comparison-manual-exclusions) | Named producers per item | 1.x |
| **Publication typography & micro-craft** | [R41](#publication-typography-and-rendering-micro-craft-r41) (`R41.1`–`R41.9`) | Independent (`R41.1` soft-precedes `R41.6`; `R41.5` coordinates with `R38.5`/`R38.9`) | R41.1–5 before 1.0, R41.6–9 in 1.x |
| **Performance & responsiveness micro-craft** | [R42](#performance-and-responsiveness-micro-craft-r42) (`R42.1`–`R42.10`) | Independent (`R42.3` coordinates with `R38.5`/`R38.6`) | R42.1–4, R42.8–9 before 1.0, R42.5–7, R42.10 in 1.x |
| **1.0 stability & RC soak** | [`R14.9`](#r149-10-stability-freeze-desktop-triage-and-release-candidate-soak-10-gate) | R38.17 and R39.27 | **1.0 gate** |
| **1.0 cross-OS desktop QA** | [`R10.24`](#r1024-cross-os-release-candidate-desktop-qa-10-gate) (absorbs `R10.13`) | `1.0.0-rc.1` signed installers on macOS, Windows 11, Linux | **1.0 gate** |
| **Legal & copyright (administrative)** | [`R12.20`](#r1220-website-privacy-contact-and-institutional-copyright-confirmation) (website privacy contact done; institutional/copyright confirmation separate) | Written institutional / copyright confirmation | Ongoing (administrative track) |
| **Examples, tutorials & reference docs** | [`R12.21`](#r1221-refresh-and-tightly-connect-examples-tutorials-and-references) | None | Independent of `1.0` (non-blocking) |
| **Spec-vs-code gap closure** | [`R34.6`](#r346-wire-headless-transform-simulation-and-welcome-hub-controls-into-the-desktop-gui) and [`R34.7`](#r347-wire-missing-core-statistics-and-curve-fitting-modal-controls-and-engine-completions), [`R34.15`](#r3415-linear-replicatefitmode-contingency-ratios-and-safe-archive-live-recompute) (partial) | See individual dependencies (`R34.1`–`R34.5`, `R34.9`–`R34.14`, `R34.16` done) | R34.6–7 residuals in 1.x, R34.8 done |
| **Desktop polish & analysis UX** | [`R36.16`](#r3616-show-what-undo-and-redo-changed), [`R36.17`](#r3617-os-system-darklight-theme-following-macos-windows-and-linux-freedesktop-portal), [`R30.9`](#r309-macos-finder-open-file-delegate-binding-blocked-upstream), [`R31.9`](#r319-contextual-text-toolbar-scientific-text-formatting--toolbarspec-sync), [`R26.12`](#r2612-exclusion-sensitivity-comparison-manual-exclusions) | Independent (`R30.9` blocked on safe `winit`/`eframe` hook; `R10.65` done) | Post-`1.0` (non-blocking) |
| **Lab & office interoperability** | [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) (OpenReadout) | `R17.7`, `R17.9`, `R17.12`, `R10.33` done | Post-`1.0` (non-blocking) |
| **NIST DLMF Core Math Foundation (`R43`)** | [R43](#nist-dlmf-core-math-foundation-r43) (`R43.1`–`R43.8`) | `R43.1`, `R43.3`, `R43.5` depend on `R42.1` (`#846`, done); `R43.6` independent; `R43.2`, `R43.4` depend on `R43.1`; `R43.7` depends on `R43.1`–`R43.6`; `R43.8` depends on `R43.2`, `R43.3` | Post-`1.0` (non-blocking additive foundation) |
| **Nonlinear regression diagnostics & kinetics (R44)** | [R44](#nonlinear-regression-diagnostics--kinetics-r44) (`R44.1`–`R44.4`) | Independent (`R44.2` pairs with `R40.18` / `R38.23`) | `R44.1` additive / `R44.2`–`R44.4` in `1.x` |
| **Curve comparison & independent-run pooling** | [`R26.17`](#r2617-two-stage-comparison-of-independent-experiment-curves), [`R26.20`](#r2620-extended-bioassay-potency-ratios-tost-parallelism-and-hormetic-families-1x) | Builds on `crates/fit` global fitting; `R26.20` depends on `R39.35`, `R38.38` | Post-`1.0` (non-blocking) |
| **GPCR pharmacology** | [`R26.18`](#r2618-gpcr-ligand-bias-workflow-iuphar-review-32) | `R39.35`; builds on `crates/fit-models` operational models; pairs with `R26.17` | Post-`1.0` (non-blocking) |
| **Engine ergonomics & compiler-grade patterns** | [`R37.5`](#r375-resilient-equation-dsl-parser-and-ide-grade-editor-polish) (`1.x`), [`R37.7`](#r377-shipped-release-fat-lto-and-single-cgu-build-settings), [`R37.8`](#r378-targeted-text-and-error-path-hygiene), [`R37.9`](#r379-extract-zero-dependency-curvebook-special-core-for-optional-cratesio-publishing-cratesmath) (after `R14.9`, `R42.1`); deferred situational: [`R37.4`](#r374-coverage-mark-branch-assertions-for-subtle-regression-tests), [`R37.6`](#r376-inline-snapshot-testing-expect-test-for-structured-text-outputs) | Independent (`R37.1`–`R37.3` done) | `1.x` / post-`0.5.0` / deferred |
| **Flow cytometry standard files** | [`R17.13`](#r1713-read-fcs-31-and-32-flow-cytometry-files) (FCS) → [`R17.14`](#r1714-compensation-and-cytometry-display-transforms) (transforms) → [`R17.15`](#r1715-read-gating-ml-20-gates-and-assign-events-to-populations) (Gating-ML) → [`R17.16`](#r1716-population-statistics-tables-from-fcs-files-and-a-gating-file) (statistics tables) | Chain in order; `R17.16` builds on `R17.12` (done) and [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) | Nice to have at some point |
| **Advanced graphing & visual backlog** | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta) | None | Deferred backlog |

**Release gates:** **Alpha** (`v0.1.0-alpha.1`), **Beta** (`v0.1.0-beta.1`–`v0.1.0-beta.5`), **`v0.2.0`**, **`v0.3.0`**, and **`v0.4.0`** are shipped; Microsoft Store (`R8.9`), Windows Authenticode signing (`R8.11`), and MCP Registry / `.mcpb` setup (`R14.5`) are live. **1.0** requires a schema/defaults stability freeze and real-world RC soak ([`R14.9`](#r149-10-stability-freeze-desktop-triage-and-release-candidate-soak-10-gate)) and one unified cross-OS release-candidate desktop QA pass ([`R10.24`](#r1024-cross-os-release-candidate-desktop-qa-10-gate)). Website GDPR controller and private contact disclosures are complete, while written institutional/copyright confirmation is tracked on its own administrative track ([`R12.20`](#r1220-website-privacy-contact-and-institutional-copyright-confirmation)).

---

## 1.0 release gate

### R14.9 1.0 stability freeze, desktop triage, and release-candidate soak (1.0 gate)
Owner: maintainers · Status: todo · Was: 1.0 readiness review 2026-12-28 · Depends on: R38.17, R39.27 · Gate: **1.0**

**Pre-1.0 vs. `1.x` compatibility policy:** Breaking `.curvebook` schema bumps (forward-migrated by newer versions, refused by older versions) and analysis/visual default refinements remain **likely throughout `0.x`** as remaining desktop features land. Starting at `v1.0.0-rc.1` / `v1.0.0`, CurveBook commits to a **stable `1.x` contract**: every `1.x` release opens all earlier `.curvebook` files, avoids gratuitous schema bumps so collaborators on different `1.x` patch/minor versions can share files cleanly, and never silently changes saved analysis defaults.

- [ ] **Functional readiness.** Review [R39.27](#r3927-verify-the-scientific-and-desktop-release-baseline) and [R38.17](#r3817-verify-the-publication-and-everyday-defaults) together. Require evidence for each [Phase A blocker and foundation](specs/README.md), the R38 workflows scheduled before 1.0 and the cross-cutting checks in spec 01 A2. A missing check stays open. Include the R38.43–44 and R39.28–35 regressions and compatibility cases. Scope changes require an explicit roadmap decision. R34.8 is complete. R34.6–7 residuals, Phase B, headless-only controls and parked requests are outside this gate.
- [ ] **Compatibility rehearsal before rc.1.** Review R38.2, R39.31 and R39.34. Reopen representative projects across every table archetype. Check every released migration, command IDs, CLI flags, MCP schemas, scalar lookups, saved and corrected results, both saved style profiles, newer-file refusal and the [1.x compatibility tests](specs/04-1x-compatibility-and-extensibility.md). Document R30.9 as a known limitation unless the upstream hook lands.

- [ ] **Freeze schema and analysis defaults (`v1.0.0-rc.1`):** Cut `v1.0.0-rc.1` with no breaking changes to files, published automation or result keys, and no statistical or visual default flips during the RC window, and publish the `1.x` stability commitment in the release notes and user manual.
- [ ] **1.x schema-train budget & pre-1.0 frontload:** Enforce the two-train `1.x` schema budget ([`storage-contract.md` §5.1](implementation/storage-contract.md#51-1x-schema-train-schedule--admission-gate)) after `v1.0.0-rc.1` (no isolated single-feature `CURRENT_SCHEMA_VERSION` bumps); land only the two approved caller-backed pre-1.0 frontload items (`R40.70` `FileConstantKind::{SaveDate, SheetName}` and `R40.61` `TemplateMetadata`) before the freeze.
- [ ] **Real-world RC soak:** Run `v1.0.0-rc.1` (and any bugfix-only `rc.N` spins) with real lab workflows and external user feedback for at least two weeks with zero open P0/P1 data-loss, crash, or numerical-correctness regressions before tagging `v1.0.0`.

<a id="r1024-windows--linux-desktop-gui-smoke-qa-10-gate"></a>
<a id="r1013-human-operable-50-workflow-acceptance--manual-qa"></a>
### R10.24 Cross-OS release-candidate desktop QA (1.0 gate)
Owner: maintainers · Status: in progress · Was: Beta GUI scope review 2026-11-18 (absorbed `R8.5`, `R17.2`, `R17.3`, `R17.9` cross-OS checks; consolidated `R10.13` macOS walkthrough and automated CI scope on 2026-12-28) · Depends on: `R14.1` (done), `v1.0.0-rc.1` signed installers · Gate: **1.0**

Automated `human_wf_*` suites (`65 / 65` five-stage complete), screenshot baselines (`cargo xtask screenshots --check`), README usability review (`R0.27`), and [`gui-workflows.md`](gui-workflows.md) §6.2 evidence already cover in-app widget parity. This gate verifies only what CI cannot: installing and running the real signed `v1.0.0-rc.1` artifacts on physical or VM macOS, Windows 11, and Linux desktops using [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md) (never `--control`, MCP, `--event-script`, or `dispatch_gui_action` per [Pitfall #6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)). Native macOS Finder double-click (`R30.9`) is blocked upstream and excluded from this gate.

- [x] Defined the smoke walkthrough in [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md), scoped FreeBSD as Tier 2 CLI-only, completed `65 / 65` automated five-stage `human_wf_*` suites (`R10.25`), and completed the `1.0` README usability inspection (`R0.27`).
- [x] **Cross-platform render baseline (`R29.14` / `R29.15`):** Reviewed `1.0×` (`1440×900`) and `2.0×` (`2880×1800`) full-window renders across `ubuntu-latest`, `macos-latest`, and `windows-latest` from [`.github/workflows/renders.yml`](../.github/workflows/renders.yml) run [`52376332286`](https://github.com/HauserGroup/curvebook/actions/runs/52376332286) (`main` `adb7b4cb065d8fd9bed7701102d821ee7cf08177`, 2026-12-28; `66` PNGs) against [`design-language.md` §12](design-language.md#12-visual-review-checklist) — clean pass with zero OS-specific visual regressions (recorded in [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md) §2 and [`STATUS.md`](STATUS.md)).
- [x] **Automated cross-OS CI & LibreOffice OOXML coverage (2026-12-28):** Automated headless LibreOffice `.pptx`/`.docx` -> PDF -> `pdftoppm` non-blank & `pdftotext` verification in [`.github/workflows/export-parity.yml`](../.github/workflows/export-parity.yml) (`compare`, `export_parity verify-ooxml`), expanded [`.github/workflows/cross-os-check.yml`](../.github/workflows/cross-os-check.yml) (`Check & desktop OS tests`) on `macos-latest` and `windows-latest` to run `platform_suite`, `curvebook-ui-os` (incl. `macos_clipboard_live`), `desktop_suite` (crash recovery, concurrent write-conflict locks, read-only guards, macOS `muda` menu parity, zero-idle-repaint), `desktop_host_loop`, and `control_loopback`, and extended `packaging/{linux,macos,windows}/smoke-test.*` in [`.github/workflows/release.yml`](../.github/workflows/release.yml) with end-to-end `curvebook-cli batch` fit/SVG/PDF/PNG export + `--headless-once <smoke.curvebook>` plus opt-in `--check-window-idle` / `-CheckWindowIdle`.
- [ ] **Screen-reader walkthrough on signed builds.** A maintainer checks VoiceOver on macOS, NVDA on Windows and Orca on Linux against the [same examples](visualisation-philosophy-issues.md#verification-plan). Record exact OS, reader version, selected inputs, spoken values, focus return and limits. Track untested combinations explicitly. Automated accessibility trees alone cannot establish this result.

- [ ] **Human-only `1.0` RC smoke (~15 min per OS, [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md) §3):** Execute via computer-use or manual human on real/virtual desktops (semantic harnesses never count per [Pitfall #6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)):
  - **Windows 11 (`x64` `.msi` / Microsoft Store, `arm64` if available):** SmartScreen / Smart App Control trust check at `100%`/`200%` scaling, native file picker + drag-and-drop, Print Preview, proprietary Microsoft Word / PowerPoint / Adobe Illustrator clipboard paste & `.docx`/`.pptx` opening, live Task Manager idle glance, and clean uninstall.
  - **Linux (`x86_64` `.tar.gz`, `R0.28`):** `./install.sh` / `uninstall.sh` on real Wayland and X11 sessions at `1×`/`2×` scaling, XDG file-chooser portal + drag-and-drop, Print Preview, and live `powertop` / system-monitor idle glance.
  - **macOS (`universal` `.dmg`):** Gatekeeper first-launch check, Retina scaling, native file picker, Print Preview, proprietary Word / PowerPoint / Illustrator clipboard paste & `.docx`/`.pptx` opening, crash recovery, and clean uninstall. *(Native Finder double-click [`R30.9`](#r309-macos-finder-open-file-delegate-binding-blocked-upstream) is blocked upstream and explicitly non-blocking for `1.0`.)*
  - Record exact OS version, build artifact, scaling/session config, and results in [`STATUS.md`](STATUS.md), and file regressions as new `R10` items.

---

## Administrative & legal

<a id="r1220-website-legal-controller-contact-disclosures-and-institutional-release-authority-10-gate"></a>
### R12.20 Website privacy contact and institutional copyright confirmation
Owner: maintainers · Status: in progress (website privacy contact done; institutional/copyright confirmation tracked independently) · Was: Denmark/EU legal review 2026-12-21 (follow-up to PR `#610`, split from outdated KU-as-controller wording 2026-12-28) · Depends on: written institutional / copyright confirmation for the administrative track · Gate: administrative track (website privacy done)

Tracks website GDPR controller/contact disclosures separately from written institutional copyright and release-authority confirmation.

- [x] **Website operator & private contact channel (`docs/privacy.html`):** Named Jakob Madsen as the website operator and GDPR data controller for `curvebook.org` and `search.curvebook.org`, and published `jakob@curvebook.org` for privacy and GDPR Arts. 15–21 requests (replacing the public GitHub issue tracker fallback). Site affiliation and Schema.org metadata already reflect Jakob Madsen / Hauser Group (`#630`).
- [ ] **Institutional copyright & release-authority confirmation (separate administrative track):** Confirm in writing, as soon as practical and independently of website operations, copyright ownership and release authority under applicable law (including Danish Copyright Act § 59 where relevant) for the dual `MIT OR Apache-2.0` licence and distribution channels (GitHub Releases, Microsoft Store `JakobSture.CurveBook`). Revisit `docs/privacy.html`, `FOOTER_AFFILIATION`, or Danish E-Commerce Act § 7 establishment disclosures only if a different legal publisher or operator is established.

---

## Spec-vs-code gap closure (R34)

Closes remaining headless-only desktop GUI and `.prism` live-recompute gaps identified during the 2026-12-14 specification-vs-implementation audit across `docs/` and `crates/*` / `apps/*` (`R34.1`–`R34.5`, `R34.9`–`R34.14`, and `R34.16` are done and preserved in git history). Items are scoped to one pull request each; any change that alters persisted schema follows [`file-formats.md`](file-formats.md#3-adding-a-versionstep-migration--updating-schemas), any new statistical calculation adds `D1` oracles, and new user-facing strings go through `crates/i18n/locales/catalog.tsv`.

<a id="r346-wire-headless-transform-simulation-and-welcome-hub-controls-into-the-desktop-gui"></a>
### R34.6 Connect everyday transforms and table setup
Owner: open · Status: todo · Depends on: R39.26, R40.28, R40.30, R40.32 · Gate: 1.x · Owns: EW-B03 · Schema: 1.x Train 1

- [ ] Add one explicit linked-graph option to Transform Values and Transpose. Default it off. Check one undo, source refresh and unchanged ordinary transforms. Retain desktop column simulation from R39.26.
- [ ] Audit remaining Welcome titles, sequences, elapsed units and summary modes plus arcsine square root, baseline, normalisation and constant snapshots. Fill only missing everyday controls. No duplicate preset or import work. Follow [spec 04](specs/04-1x-compatibility-and-extensibility.md) for headless Monte Carlo, 2 × 2 simulation, Hill, probit and live transform hooks. Preserve saved values.

<a id="r347-wire-missing-core-statistics-and-curve-fitting-modal-controls-and-engine-completions"></a>
### R34.7 Complete remaining statistics and fit controls
Owner: open · Status: todo · Depends on: R39.27 · Gate: 1.x · Schema: 1.x Train 1

- [ ] Cover remaining fit flags, general Y power, per-dataset constants, Y filtering and homoscedasticity. Check supported multiplicity choices, hypothetical values, NNT direction, CMH, competing risks, agreement and smoother pickers, result retargeting and residual power inputs. Preserve saved headless choices. Named methods belong to R40.62.
- [ ] Retain numerical follow-ups for Working–Hotelling bands, exact diagnostic intervals, Deming repeatability, Huynh–Feldt selection and optional descriptive X inclusion. Split independent numerical changes into individual D1 claims before implementation. Exclude all requirements with a named owner below, including fit Q and inverse-X (R40.42), lack-of-fit (R40.18) and categorical associations (R40.4).

### R34.8 Complete data table structure, Info sheet creation and live-link UX
Owner: open · Status: done · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Closes data-table, Info-sheet, and external live-link workflow gaps across `crates/doc`, `crates/engine`, and `crates/ui-egui`.

- [x] **Info sheets & file constants:** Add `info.create` engine command + `Insert > New Info…` + Navigator creator. `FileConstantKind` covers `FileName`, `FileStem`, `CurveBookVersion`, `DataSheetCount`, and `GraphSheetCount`; a saved-date variant was not built.
- [x] **Table structure & grid state:** Honor and persist per-sheet `row_titles_expanded` in `data_grid/` (`ColumnTable`), add retroactive `ColumnDesignHint` (`Unpaired` ↔ `Paired`) and `XyTable::x_mode` change commands, add engine/UI setters for `GroupedTable::{three_way_grouping, row_numeric_spacing}`, and either wire or retire the unused `GroupedTable::replicate_stacking` field.
- [x] **Table editing & menu commands:** Add `Reverse Row Order`, `Create/Fill Series`, `Delete Rows/Columns`, `Edit > Select ▸`, header-title propagation on `Edit > Paste Transpose`, and a `(blank)` row + unique-level count footer in `Manage Variables`. *(External-link controls under `Edit > Linked Data ▸` are already wired.)*
- [x] **Import wizard fidelity & presets:** Wired `block_reshape` into live-link `ImportReshapeMode` specs, exposed explicit GUI `Thousands separator` selection (`import_paste.opt.thousands_sep`) with decimal-conflict rejection and one-off `table.importCsv`/`table.paste` forwarding, and persisted `ImportWizardSavedPreset` across restarts in `preferences.json`. *(Desktop `Authorize External Links…` re-authorization, `missing_tokens_draft`, `filter_predicate_draft`, and `unstack_value_column` were already wired.)*

### R34.15 Linear `ReplicateFitMode`, contingency ratios and safe archive live recompute
Owner: open · Status: partial (PR #527 landed linear ReplicateFitMode and contingency ratios; .prism corpus promotion deferred pending local .prism corpus run) · Was: spec-vs-code gap audit 2026-12-14 (promoted safe subset from `R24.3` and `.prism` interop) · Depends on: none · Gate: post-Beta (non-blocking)

Closes small self-contained statistical parity items (`D1`) and promotes the two deterministic already-mapped `.prism` analysis classes.

- [x] **Linear regression `ReplicateFitMode` (`crates/fit/src/linear.rs`, `fit_modal/`):** Support `Individual` vs `MeanY` replicate fitting on `LinearRegressionSpec` (matching `NonlinearFitSpec::replicate_fit_mode`), with pinned `D1` oracles and a desktop modal toggle.
- [x] **Contingency `1/OR`, percentage sub-tables & large-$N$ fallback (`crates/stats/src/categorical/`):** Report reciprocal odds ratio `1/OR` with inverted CI bounds, emit Row/Column/Total `%` sub-tables, and add automatic Fisher-to-Chi-square fallback with an explicit note when $N > 1{,}000{,}000$, verified with `D1` oracles.
- [ ] **Safe `.prism` live-recompute promotion (`NORMALITY_TESTS`, `NORMALIZE`):** Verify and promote the already-mapped `NORMALITY_TESTS` and `NORMALIZE` designs in `VERIFIED_ANALYSIS_DESIGNS` using the `R25.1`/`R25.6` corpus verification harness (leaving `SURVIVAL`, `NONLINEAR_REGRESSION`, and unmapped classes as read-only snapshots). *(Deferred pending local `.prism` corpus run: `translate_normalize` tests and `"NORMALIZE"` cached `data.csv` diagnostics comparison wired without fabricating corpus evidence.)*

---

## Engine ergonomics & compiler-grade patterns (R37)

Targeted workspace ergonomics, invariant-checking, and incremental-recalculation patterns inspired by `rust-lang/rust-analyzer` (MIT/Apache-2.0). `R37.1`–`R37.3` landed (`#496`); `R37.4`–`R37.6` are situational patterns deferred until a concrete workflow justifies them.

### R37.4 Coverage-mark branch assertions for subtle regression tests
Owner: open · Status: deferred · Was: rust-analyzer pattern review 2026-12-16 (situational; Pitfall #25) · Depends on: none · Gate: deferred

Opportunistically adopt lightweight coverage marks (`cov_mark` or an internal `curvebook-testkit` helper, zero-cost in release builds) when writing regression tests for subtle numerical guards, statistical fallbacks, or cache-invalidation branches where output assertions alone could pass via an unrelated error path.

- [ ] Revisit when adding regression tests for non-trivial fallback/guard branches in `crates/{stats,fit,engine}`; do not retrofit existing suites.

### R37.5 Resilient equation DSL parser and IDE-grade editor polish
Owner: open · Status: todo · Was: rust-analyzer pattern review 2026-12-16 (promoted for `1.x` after DSL editor quick wins) · Depends on: none · Gate: 1.x (non-blocking)

Remaining heavier Equation DSL editor shine building on the baseline scrollable editor, surfaced compile warnings, reversible preset restore guard, i18n, and collapsible searchable function/syntax picker (`crates/ui-egui/src/egui_shell/fit_modal/dsl_editor.rs`), following [`desktop-and-interop-notes.md` §5](implementation/desktop-and-interop-notes.md#5-equation-dsl-editor-guarded-latex-layout-and-dependency-admission-gates):

- [ ] **Resilient error-recovering parser (`crates/fit-models/src/dsl/parser.rs`):** Add recovery token sets and partial `Error` AST nodes so incomplete drafts yield a partial syntax tree plus multiple byte-span diagnostics instead of stopping at the first syntax error, preserving strict parser work/memory budgets ([`pitfalls.md` #12](pitfalls.md#12-unbounded-parser-solver-and-control-plane-budgets-and-shutdown-reply-races)).
- [ ] **Pure-function token syntax highlighting & inline error underlines (`crates/ui-egui/src/egui_shell/fit_modal/dsl_editor.rs`):** Color parameters, built-in functions, reserved constants, locals, numbers, and comments using WCAG-verified theme tokens, and underline offending diagnostic byte spans on char boundaries.
- [ ] **Caret-aware editing & inline autocomplete:** Add in-order `Tab`/`Shift+Tab` indentation, `Enter` auto-indent, and inline completion for built-in functions, parameters, and section headers without dropping or reordering buffered keystrokes.
- [ ] **Optional live typeset equation preview:** Evaluate a cached, budget-guarded mathematical preview (using the third-party parser admission gate in [`desktop-and-interop-notes.md` §5.2](implementation/desktop-and-interop-notes.md#52-guarded-latex-math-layout-ratex-and-third-party-parser-admission-gates) if a pure-Rust LaTeX layout crate such as `ratex-*` is adopted; never parse during paint).

### R37.6 Inline snapshot testing (expect-test) for structured text outputs
Owner: open · Status: deferred · Was: rust-analyzer pattern review 2026-12-16 (situational) · Depends on: none · Gate: deferred

Adopt `expect-test` (`UPDATE_EXPECT=1`) for inline reviewable snapshots of DSL AST/diagnostic dumps, `methods_report` prose, CLI/MCP JSON envelopes, and `ui.inspect` accessibility trees while keeping all `D1` numerical oracles in pinned external R/Python JSON files.

- [ ] Trigger if maintaining multi-line string assertions in `crates/{fit,engine,mcp,ui-egui}` becomes a recurring friction point in PR diffs.

### R37.7 Shipped-release Fat LTO and single-CGU build settings
Owner: maintainers · Status: in progress — claimed: agent, 2026-12-30, branch chore/R37.7-release-fat-lto · Was: binary-size & runtime audit 2026-12-30 (follow-up to `#770`) · Depends on: none · Gate: post-Beta (non-blocking)

Enable whole-program Fat LTO (`CARGO_PROFILE_RELEASE_LTO=fat`) and `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1` on the 5 shipped-binary build jobs (`linux`, `macos`, `windows-x64`, `windows-arm64`, `freebsd`) in `.github/workflows/release.yml` while keeping local `[profile.release]` (`lto = "thin"`, `codegen-units = 16`) and `[profile.release-perf]` fast.

- [x] Configure `CARGO_PROFILE_RELEASE_LTO=fat` and `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1` across all 5 platform build jobs in `.github/workflows/release.yml` (forwarding both env vars into the FreeBSD VM) and raise build-job timeouts from `60` to `90` minutes.
- [x] Verify via `cargo xtask telemetry`, `cargo xtask status`, and a local Fat LTO `curvebook-cli` release build comparing stripped size against the ThinLTO baseline (`56 MB` / `21.38 MB` gzipped → `46 MB` / `19.52 MB` gzipped).

### R37.8 Targeted `.text` and error-path hygiene
Owner: open · Status: todo · Was: binary-size & runtime audit 2026-12-30 · Depends on: none · Gate: post-Beta (non-blocking)

Reduce generated `.text` size and happy-path stack frames without sacrificing runtime speed:

- [ ] Replace inline `json!({ ... })` schema codegen in `crates/mcp/src/tools/catalog.rs` (`build_core_tools`, ~295 KB of `.text`) with static JSON schema definitions parsed once via `OnceLock`, preserving exact `mcp_suite` schema-parity output.
- [ ] Box `EngineError`'s ~88-byte payload behind `Box<EngineErrorInner>` (`#[serde(transparent)]` with `Deref`/`DerefMut`) in `crates/engine/src/error.rs` so `Result<T, EngineError>` shrinks to 8 B on the stack across all 153 commands, and enable `clippy::result_large_err = "warn"` in `Cargo.toml`.

### R37.9 Extract zero-dependency `curvebook-special` core for optional crates.io publishing (`crates/math`)
Owner: open · Status: todo · Was: post-1.0 math crate evaluation 2027-01-01 · Depends on: R14.9, R42.1 · Gate: 1.x

- [ ] Split the pure `f64 → Result<f64, MathError>` special-functions kernel (`crates/math/src/special/`, plus optional `dist/`, `sum.rs`, `quad.rs`, `roots.rs`) into a zero-dependency, `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]` workspace crate (`curvebook-special`) re-exported by `curvebook-math`, keeping CurveBook-specific helpers (`format.rs`, `pvalue.rs`, `rout.rs`, `normality.rs`, `quantile.rs`, `linalg/`, `serde` types) internal.
- [ ] Harden the public API for SemVer: mark `MathError` `#[non_exhaustive]`, keep internal helpers `pub(crate)`, and document `# Domain & Edge Cases`, `# Accuracy`, `# References` (DLMF/peer-reviewed), and runnable `# Examples` doctests on every public function (`RUSTDOCFLAGS="-D warnings" cargo doc --no-deps`).
- [ ] Verify with 50-digit `mpmath` oracles across interior, subnormal, huge, near-pole, and internal branch-switchover boundaries, oracle-free identity `proptest!` checks (recurrences, Wronskians, reflection/transformation/complement identities), bounded-work tests, and a clean `cargo-mutants` pass (`cargo xtask citations`, `cargo xtask layers`).
- [ ] Decide post-`1.0` whether to publish on crates.io (adding `README.md`, `CHANGELOG.md`, explicit MSRV/no-SLA policy, and passing `cargo package --list` + `cargo publish --dry-run`) or keep it workspace-only.

---

## Scientific figures and comparisons (R38)

**R38.0 · Planning.** The [product scope](visualisation-philosophy-scope.md) sets the defaults. The [scientific figure contract](specs/03a-scientific-figure-contract.md) supplies fixtures and source ownership. This planning entry covers the track definition only. Claim implementation items below individually once their dependencies land.

Start the [independent correctness checks](development-plan.md#fix-existing-output-first), R38.1 and R38.2 together with the independent [R39](#scientific-and-desktop-foundations-r39) work. Prove 10/8/5 before generalising. Follow the dependency lines across tracks. R38.35–44 extend the pre-1.0 scope while keeping the original claim IDs stable. R38.17 verifies the entire pre-1.0 figure set. R38.18–34 extend it in 1.x.

After R38.6, R38.8, R38.9 and R38.41, repeat the five everyday tasks and record any new actions, interruptions or manual repairs in the [issue log](visualisation-philosophy-issues.md). Fix regressions in the introducing claim before R38.17.

For every item, preserve saved figures, use engine commands for mutations and verify the corresponding [everyday tasks](visualisation-philosophy-scope.md#protect-five-everyday-tasks). Cover every affected entry point, follow D1 for numerical changes and use five-stage workflow tests plus accessibility inspection for changed desktop paths. Record each consequential default, its evidence limits and an alternative. Keep tests and human inspection results distinct.

### R38.43 Check the source of linked estimation intervals
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: chart

- [ ] Trace a linked parametric result through the two-group and Cumming paths. Compare its estimate, confidence level and method with the actual plotted interval and density. Reproduce any mismatch before changing the renderer.
- [ ] Suppress an unrelated bootstrap distribution even on a cache hit. For a linked result without usable inference, show the estimate if available and explain the missing uncertainty. Keep an explicitly requested matching bootstrap working. Feed the regression cases into R38.15 and R38.37.

### R38.44 Keep raw observations out of residual diagnostics
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: chart

- [ ] Request a residual Q–Q plot from a linked result with missing, stale or unrelated residuals. Explain unavailability without substituting a raw column or another fit. Cover the existing signed scatter route too.
- [ ] Keep an explicitly requested raw normal or lognormal Q–Q plot functional. Pin source identity, axis wording and both positive controls before expanding the gallery in R38.39.

### R38.1 Baseline everyday graphing and figure evidence
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: chart, ui-egui, engine

- [ ] Record existing routes, interruptions and export gaps for the five everyday tasks and four workflows. Probe VPD2 and VPD7 before assigning a failure.
- [ ] Capture the three-column, equal-means and 10/8/5 inputs with exact expected answers. Record untested paths separately. Preserve prior LegacyV1 and UnifiedV1 graph and layout baselines. Capture an affected live graph, a frozen copy and an unaffected control from the same historical version for the F2.11 correction check.

### R38.2 Decide storage before the release candidate
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: doc, format, engine

- [ ] Settle the 1.0 fields for direction, pairing, model inputs, seeds, calculation provenance and old defaults. Record owner, migration and refusal fixtures per field. Each adopting item implements its own approved change. Keep previews transient.

- [ ] Document the minimum persistent facts for study roles, quantity references, caption edits, stable source links and saved appearance. For bounds, visits, imputation and civil dates demonstrate a viable additive migration with no collision. Defer their layouts and storage benchmarks to R38.28–29 and R40.65.
- [ ] Exercise old-reader refusal, migration, memory cost, sorting, copying and reopening on representative inputs. Coordinate writers through [spec 04](specs/04-1x-compatibility-and-extensibility.md). Never reopen a released schema step to insert later fields.

### R38.3 Reconcile recorded and analysed membership
Owner: open · Status: done · Depends on: R38.1 · Gate: 1.0 · Touchpoints: doc, stats, fit, chart

- [ ] Resolve the counting unit, input selection and linked result separately for each fit. Reuse ObservationAccounting and preserve omission precedence. Report unavailable identities honestly.
- [ ] Test two different fits on one selection, incomplete pairs, summary-only input and stale results. Never subtract unlike populations or units.

### R38.4 Account for displayed measurements once
Owner: open · Status: done · Depends on: R38.3 · Gate: 1.0 · Touchpoints: chart-core, chart

- [ ] Expose mapping reasons per series and layer alongside the scene. Deduplicate repeated passes and overlapping reasons without parsing warnings.
- [ ] Run the contract fixture through five, seven, eight and ten visible points. Verify that zero contributes once, fitted membership stays fixed and frame clipping differs from a scale break.

### R38.5 Generate factual captions and methods context
Owner: open · Status: done · Depends on: R38.4 · Gate: 1.0 · Touchpoints: chart, methods-report, engine, i18n

- [ ] Resolve scoped clauses and figure-specific display facts from the same revision. Keep analysis-only reports scene independent. Include independent n per group where known, selection rules, adjustments and normalisation provenance.
- [ ] Reconcile 10/8/5 and both reasons across caption and methods. Check unknown units, unequal groups, stale results, display-only normalisation and localised wording.

### R38.6 Describe figures and expose exact values
Owner: open · Status: done · Depends on: R38.5 · Gate: 1.0 · Touchpoints: chart, engine, ui-egui, cli, mcp

- [ ] Expose the overview, signed comparisons, units, omissions and exact-value table to headless and desktop readers. Explain an empty view and retain access to source observations.
- [ ] Verify VPD7 on linear and log displays and after restyling. Recover 60%, 35% and +25 percentage points at 4 nM without a fitted model. Inspect the accessibility tree and record a screen-reader check.

### R38.7 Persist reusable study and quantity declarations
Owner: open · Status: done · Depends on: R38.2 · Gate: 1.0 · Touchpoints: doc, engine, format

- [ ] Bind allocation, block, parent, independent replication, quantity, reference and normalisation to stable sources. Copy compatible defaults into new analyses only.
- [ ] Round-trip unnamed groups, nested cultures and day blocks. Rename and reorder sources, undo a change and flag conflicts without rewriting an existing analysis.

### R38.8 Edit study facts without interrupting graphing
Owner: open · Status: done · Depends on: R38.7 · Gate: 1.0 · Touchpoints: ui-egui, ui-nav, engine

- [ ] Expose optional design fields and review differences in context. Treat inferred nouns as suggestions requiring acceptance. Preserve the ordinary graph path.
- [ ] Verify neutral and suggestive headings, positional pairing and no implicit independence. Paste three columns and graph without a setup prompt or extra action.

### R38.9 Preserve author edits in live captions
Owner: open · Status: done · Depends on: R38.2, R38.5 · Gate: 1.0 · Touchpoints: doc, engine, ui-egui

- [ ] Use typed, source-bound spans for linked clauses, author prose, overridden facts and review state. Share the binding and invalidation rules with R40.27 and R40.70. Support reset and undo. List typed-over facts in preflight.
- [ ] Change one group only, review six to five complete days, remove a unit label, switch locale and reopen. Check that lost links never relabel another group.

### R38.10 Correct quantity baselines and ranges
Owner: open · Status: done · Depends on: R38.7, R38.4, R38.41 · Gate: 1.0 · Touchpoints: chart-core, doc, ui-egui · Owns: FIG-A9

- [ ] Consume R38.4 counts in structured warnings for domain, break and clipping losses. Separate dismissible baseline advice from omission facts. Test repeated passes and a preserved manual frame.

- [ ] Anchor linear amounts and filled areas at zero and declared ratios at one. Preserve range endpoints. Offer dots for log amounts and a dismissible warning for hidden baselines.
- [ ] Check a manual 10–60 frame, mixed layers and a log axis without ratio semantics. Preserve saved geometry and the chosen limits (VPD4).

### R38.11 Distinguish fitted support and extrapolation
Owner: open · Status: done · Depends on: R38.3, R39.17, R39.18, R38.41 · Gate: 1.0 · Touchpoints: fit, doc, chart-core · Owns: FIG-A7

- [ ] Default to the predictor range actually fitted. Mark requested extensions, out-of-range midpoints and band type. Keep poorly supported plateaus at normal opacity.
- [ ] Check example d at 8 and 12 hours, refit after excluding the final point, test a dashed series and a separate extrapolated EC50 (VPD5).

### R38.12 Identify uncertainty by series
Owner: open · Status: done · Depends on: R38.5, R38.41 · Gate: 1.0 · Touchpoints: chart-core, methods-report, engine

- [ ] Take FD24 and FD25 from R24.1. Name each series’ interval, dispersion or whisker rule in the figure and report. Warn quietly at export for unlabelled saved figures.
- [ ] Mix SD, confidence intervals and whiskers. Test small groups, explicit overrides and legacy preflight without changing saved scenes.

### R38.13 Disclose selected comparison families
Owner: open · Status: done · Depends on: R38.5, R39.9, R39.15, R38.41 · Gate: 1.0 · Touchpoints: chart-core, engine, methods-report, ui-egui · Owns: FIG-A8

- [ ] Bind brackets to live results, support undoable Remove All and label custom text. Test adjusted P or q, stale sources and compact letters ab versus bc with test and alpha. Sharing a letter does not establish equality.

- [ ] Take SPD19 and VPD9 from R24.1. Keep all results, never preselect a subset and show the count on new subset figures. Give the selection rule in the caption and retain numeric P values and adjustments.
- [ ] Test manual and filtered 3 of 10, then 3 shown of 10 planned with only 8 estimable. Keep the actual adjustment set separate. Check empty subsets and unknown family size. Preserve saved scenes with a dismissible notice. Verify paired export under R38.14 before closing the deviation.

### R38.14 Keep preview and publication in agreement
Owner: open · Status: done · Depends on: R38.6, R38.9, R38.12, R38.13, R38.42 · Gate: 1.0 · Touchpoints: chart, engine, format-xlsx, ui-egui

- [ ] Keep standalone labels by default. Allow an explicit visible DOCX caption composition to carry duplicates only. Render the preview scene unchanged and restore labels if the caption loses a required fact.
- [ ] Check scaled SVG and PDF alongside PNG, detached text and DOCX at 89 mm, including a mixed-interval figure and the subset rule. Follow the [format requirements](specs/03a-scientific-figure-contract.md#minimum-export-evidence-for-r3814-before-10) for DOCX reading order and accessible companions to PNG, SVG and PDF. Recover captions and exact values outside CurveBook. Record reader and application versions. R38.25–27 own the 1.x extensions.

### R38.15 Resolve blocked contrasts from a linked result
Owner: open · Status: done · Depends on: R38.3, R38.7, R39.14, R39.15, R38.43, R39.8 · Gate: 1.0 · Touchpoints: doc, stats-anova, chart

- [ ] Use the actual shared-control result, independently of the 2 × 2 interaction test. Bind the two within-day estimates and their own intervals to the selected result. Identify coverage and missing intervals. Never mix methods or infer an effect from table layout.
- [ ] Verify +2.5 and +4.5, identifier-preserving shuffle, changed daily differences on a day swap and a +1 Drug 1 shift. Compare five complete blocks with 17 available dishes after one exclusion. Repeat with the asymmetric fixture in [workflow 4](visualisation-philosophy-scope.md#workflow-4--does-each-drug-exceed-its-same-day-control). Check each interval against its own producer before and after reordering. Supply the paired controls to R38.37.

### R38.16 Open estimation first from an eligible result
Owner: open · Status: done · Depends on: R38.6, R38.8, R38.15 · Gate: 1.0 · Touchpoints: engine, ui-nav, ui-egui

- [ ] Deliver the first complete result-to-graph workflow with the blocked example. On explicit Graph Result open the linked observations and contrasts by default. Keep conventional choices directly accessible. Running the analysis creates no graph.
- [ ] Exercise table, analysis, result graph, exclusion, refreshed caption and exact values, undo and reopen. Confirm both paths preserve source and result identities.

### R38.35 Show independent units in nested figures
Owner: open · Status: done · Depends on: R38.8, R38.12 · Gate: 1.0 · Touchpoints: chart-core, ui-egui · Owns: FIG-A1

- [ ] For declared nested input, show prominent summaries over subordinate observations. Test three cultures of 100 cells, separate counts, no default descriptive CI, an explicit interval and disclosed density fallback. Never derive independence from column layout.

### R38.36 Expose all points on box and violin plots
Owner: open · Status: done · Depends on: R38.12, R38.41 · Gate: 1.0 · Touchpoints: chart-core, engine, ui-egui · Owns: FIG-A2

- [ ] Expose deterministic point overlays for boxes and full violins. Check ties, whisker and density definitions, small groups, overplotting and a saved half violin.

### R38.37 Extend linked estimation to paired and independent tests
Owner: open · Status: done · Depends on: R38.16, R39.8 · Gate: 1.0 · Touchpoints: stats, chart, ui-egui · Owns: FIG-A3

- [ ] Test explicit Graph Result for independent Welch, pooled and rank tests, positional and ID-matched pairs, signed ranks and positive ratios. Preserve the actual estimand and eligibility. Reverse direction twice, shuffle subject IDs with their rows, remove a partner and verify the saved result and graph. Distinguish median change from Hodges–Lehmann, and omit unmatched density or CI with a reason. Use both paired results from the asymmetric day fixture to catch swapped interval widths.

### R38.38 Draw the whole contrast family
Owner: open · Status: done · Depends on: R38.13, R39.15, R39.7 · Gate: 1.0 · Touchpoints: doc, chart, engine, ui-egui · Owns: FIG-A4

- [ ] Plot all contrasts against the correct null. Test simultaneous, marginal and omitted coverage with adjusted P or q as appropriate. Verify the same family identities in a selected bracket subset and a complete forest. Preserve unavailable rows with reasons and verify that filtering leaves the adjustment set unchanged.

### R38.39 Open residual diagnostics from results
Owner: open · Status: done · Depends on: R39.22, R38.6, R38.44 · Gate: 1.0 · Touchpoints: chart, ui-egui · Owns: FIG-A5

- [ ] Use real linked diagnostic rows for Q–Q, signed residuals, magnitude and actual versus predicted. Replace decorative placeholders. Test absent and stale tabs without raw-column fallback or automatic test choice.

### R38.40 Plot fit residuals against the predictor
Owner: open · Status: done · Depends on: R39.20, R38.11 · Gate: 1.0 · Touchpoints: fit, stats-regression, chart, ui-egui · Owns: FIG-A6

- [ ] Extend producer rows with predictor, observed value and weight information where needed. Verify linear and nonlinear plots against result rows, including weighted labels, zero line, exclusions and repeated X.

### R38.41 Resolve accessible styles and edit subsets
Owner: open · Status: done · Depends on: R38.1, R38.2 · Gate: 1.0 · Touchpoints: palette, chart-core, engine, ui-egui · Owns: FIG-A10

- [ ] Verify the inherited cascade and all four copy groups on new figures. Apply and reset selected overrides atomically. Check undo, grey and colour-vision views, and both saved style versions without changing data or saved defaults.

### R38.42 Size and crop the final publication scene
Owner: open · Status: done · Depends on: R38.41, R38.9 · Gate: 1.0 · Touchpoints: chart, engine, ui-egui, svg, pdf · Owns: FIG-A11

- [ ] Resolve final width and measure ink, captions and required marks across graph and layout formats before R38.14 checks the composed output. Check editable and outlined text, scaled vector width and crop at 89 mm. Recompile for the selected size before preview. Compare output to that preview and confirm unchanged sources.

### R38.17 Verify the publication and everyday defaults
Owner: open · Status: done · Depends on: R38.10, R38.14, R38.35, R38.36, R38.37, R38.38, R38.39, R38.40, R38.42 · Gate: 1.0 · Touchpoints: chart, ui-egui, engine

- [ ] Attach per-requirement evidence for FIG-A1 through FIG-A11. Recheck one changed exclusion across table, analysis, graph, caption, exact values and exported scene. Include keyboard and accessible output and list any missing evidence for R14.9.
- [ ] Reopen the R38.1 historical fixtures with the R38.43–44 corrections. Follow F2.11 for live omissions, notices and explicit recovery. Verify unchanged valid geometry, author choices, stored values and frozen snapshots across export and save/reopen.

- [ ] Review the five everyday tasks at final size. Correct default layout defects on the ordinary fixture. Require no manual formatting, retyped interval or added graphing step.
- [ ] Check the 89 mm print, mixed group sizes, greyscale, long labels and empty output. Compare with the R38.1 baseline and intermediate review. Test removal of each new cue and compare saved graphs and layouts under fixed conditions. Record the pre-RC evidence for R14.9.

**Comparison and publication extensions in 1.x**

### R38.18 Offer quiet contextual guidance
Owner: open · Status: todo · Depends on: R38.17 · Gate: 1.x · Touchpoints: ui-egui, i18n

- [ ] Give one relevant inspector suggestion with a reason, alternative and dismissal. Keep required qualifications and actionable data warnings separate.
- [ ] Try dense summary bars and long category labels. Dismiss, redraw and revisit unchanged data. Verify no modal, automatic restyle or extra prompt on ordinary graph creation.

### R38.19 Preview matched differences from a selection
Owner: open · Status: todo · Depends on: R38.6, R38.7 · Gate: 1.x · Touchpoints: chart, engine, ui-egui

- [ ] Offer Show difference in one action for eligible series, with shared X, a zero line, reversible order and source lookup. Keep only by explicit undoable action.
- [ ] Verify example c, flat +5, repeated and missing doses, incompatible references and keyboard return to the same selection. Cancelling leaves the project and history unchanged.

### R38.20 Show nested measurements and independent units
Owner: open · Status: todo · Depends on: R38.35, R38.14 · Gate: 1.x · Touchpoints: chart-core, ui-egui

- [ ] Extend the established hierarchy to linked nested analyses, dense drill-down and accessible retrieval. Reuse the R38.35 marks, counts and fallback. Trace a selected cell to its culture and back after sorting, exclusion and undo.
- [ ] Verify every assignment, ties, dense clusters and loss of the unit name versus loss of independent replication. Confirm the printed and accessible counts (VPD1, VPD8).

### R38.21 Extend estimation to eligible comparisons
Owner: open · Status: todo · Depends on: R38.37, R38.38, R40.11 · Gate: 1.x · Touchpoints: chart, engine, ui-egui · Owns: SC-B8.3

- [ ] Extend the existing paired and forest views to repeated-measures all-pairs and log-ratio contrasts. Keep the correct null on each display scale and show unavailable intervals.
- [ ] Verify missing visits, simultaneous shared-control intervals and a change of reference without mismatched sampling curves or loss of the full family.

### R38.22 Preview meaningful ratios
Owner: open · Status: todo · Depends on: R38.19 · Gate: 1.x · Touchpoints: chart, engine, ui-egui

- [ ] Offer a ratio only with compatible quantities and an explicit denominator. Use the original values and label equality at one.
- [ ] Check 60/35 and its reciprocal, valid zero numerators, undefined denominators and log display. Never substitute relative potency.

### R38.23 Inspect fit diagnostics and comparison sources
Owner: open · Status: todo · Depends on: R38.19, R38.20, R38.37, R38.39, R38.40 · Gate: 1.x · Touchpoints: engine, chart, ui-egui · Owns: FIG-B10, SC-B8.4

- [ ] Overlay both compared models and honour the chosen drawing range. Extend the existing residual and estimation routes to nested results and residuals by row order.

- [ ] Link residuals and contrasts back to observations and offer current model comparisons with reference and uncertainty. Offer analysis setup separately when a result is absent.
- [ ] Return to the same observation, test excluded inputs and aggregate-only records, and show that navigating between views fits no model.

### R38.24 Compose aligned comparison panels
Owner: open · Status: todo · Depends on: R38.14, R38.19, R40.59 · Gate: 1.x · Touchpoints: chart, doc, ui-egui

- [ ] Coordinate factor order, shared scales, units and stable series identity. Compose captions in final panel order with explicit letters respected.
- [ ] Reverse ranks, omit a group and rearrange panels. Identify intentional scale differences. Check reduced layouts, source independence and retained author edits.

### R38.25 Export accessible vector figures
Owner: open · Status: todo · Depends on: R38.14, R38.24 · Gate: 1.x · Touchpoints: chart, svg, engine

- [ ] Provide a meaningful title, description and exact-value route for standalone and layout SVG exports using resolved facts.
- [ ] Recover the dose gap and 10/8/5 from exported material alone. Record the reader and application, including unsupported navigation.

### R38.26 Verify accessible PDF output
Owner: open · Status: todo · Depends on: R38.14 · Gate: 1.x · Touchpoints: pdf, engine

- [ ] Carry meaningful descriptions, reading order and an exact-value route through PDF. Document any necessary accessible companion and limitations.
- [ ] Read a multi-panel comparison and its qualifications outside the project. Verify content through assistive technology independently of metadata checks.

### R38.27 Extend captioned sharing and slides
Owner: open · Status: todo · Depends on: R38.14, R38.24 · Gate: 1.x · Touchpoints: format-xlsx, engine, ui-egui · Owns: FIG-B33

- [ ] Test clipboard format selection and greyscale or monochrome document and slide output with the same visible qualifications.

- [ ] Support visible slide captions, clipboard and sidecar sharing. Keep speaker notes and detachable content standalone-safe.
- [ ] Verify spoken descriptions, attachment loss and explicit composition changes. Compare desktop and headless output for identical choices.

### R38.28 Preserve reported bounds through entry and import
Owner: open · Status: todo · Depends on: R38.2, R38.7, R39.2 · Gate: 1.x · Touchpoints: doc, engine, format-core, format-xlsx · Schema: 1.x Train 1

- [ ] Compare sparse and cell-level storage, then implement typed upper and lower bounds. Resolve missing, excluded and bounded inputs through the same parser. Preserve an unknown-limit token as distinct from a measured zero or a numerical bound. Preserve exclusion independently. Report unsupported format losses before writing.
- [ ] Round-trip two different limits, an unknown limit, zero, an excluded bound and literal text through native files and supported delimited paths. Verify spreadsheet import, migration and refusal. Hand this fixture to R40.68 for workbook export and reimport.

### R38.29 Represent scheduled visits and imputation
Owner: open · Status: todo · Depends on: R38.2, R38.7 · Gate: 1.x · Touchpoints: doc, engine, transform · Schema: 1.x Train 1

- [ ] Decide how schedules and imputation provenance survive copy, sort and reopen. Keep expected visits independent of cells and link imputed values to their generating result.
- [ ] Distinguish a missed visit, unscheduled gap, blank and imputed value after sorting, copying, undo and reopening.

### R38.30 Disclose measurement status across outputs
Owner: open · Status: todo · Depends on: R38.28, R38.29, R38.14 · Gate: 1.x · Touchpoints: chart-core, stats, fit, methods-report

- [ ] Show directional bounds, breaks at missed visits and distinct imputed series. Refuse silent substitution at analytical boundaries. Keep survival censoring distinct from events.
- [ ] Follow the same mixed-status fixture through calculation, drawing, accessible values and methods. Confirm no measured zero is invented (VPD3). Leave specialist estimators with SPA27.

### R38.31 Navigate figures without sight
Owner: open · Status: todo · Depends on: R38.6, R38.24 · Gate: 1.x · Touchpoints: ui-egui, tools

- [ ] Traverse overview, panel, series, group and observation, jump to source and restore focus through AccessKit.
- [ ] Find the largest dose gap by keyboard, inspect both responses and return. Exercise deleted observations, empty views and focus recovery after updates.

### R38.32 Respect density bounds and histogram units
Owner: open · Status: todo · Depends on: R38.7 · Gate: 1.x · Touchpoints: chart-core, ui-egui

- [ ] Keep smoothed distributions within declared support and report resolved histogram bin width in data units.
- [ ] Check boundary mass, ties, unbounded samples and a resized histogram. Never infer support from extrema. Apply D1 to any new numerical method.

### R38.33 Check identity geometry and series readability
Owner: open · Status: todo · Depends on: R38.17, R40.48 · Gate: 1.x · Touchpoints: chart-core, chart, palette · Owns: FIG-B3

- [ ] Check a 1:1 line against the actual data coordinates and explicit axis scaling. Distinguish equal units from equal physical axis lengths.

- [ ] Preserve equal distance per unit for identity plots. Review 5 pt symbols, direct labels, legend order and shape cycling for overlapping series.
- [ ] Test unequal spans, crossing curves, missing cells, diverging arms and key reversal at final size under greyscale and colour-vision simulations. Preserve sequential direction. R40.51 owns FD22.

### R38.34 Verify all four workflows across outputs
Owner: open · Status: todo · Depends on: R38.18, R38.20, R38.21, R38.22, R38.23, R38.25, R38.26, R38.27, R38.30, R38.31, R38.32, R38.33 · Gate: 1.x · Touchpoints: engine, chart, ui-egui

- [ ] Run the scope review across desktop, headless, print and accessible paths. Record format-specific evidence, removal tests and remaining gaps in the issue log.
- [ ] Reopen saved work, compare source links and undo edits. Report actual reader and application versions. Close only demonstrated deviations and retain unverified cases.

---

## Scientific and desktop foundations (R39)

Use [spec 01](specs/01-scientific-correctness-and-reporting.md) for computation and [spec 02](specs/02-everyday-desktop-workflows.md) for input and editing. The named requirements supply the full acceptance criteria. Each item must demonstrate its own entry points, negative cases and saved-project behaviour under the [shared checks](development-plan.md#evidence-for-completion).

**Independent correctness checks.** Start against the current release. Each claim first reproduces the suspected issue or records contrary evidence. A confirmed problem gets a focused correction and a regression in the owning suite. Leave any new representation to the linked integration claim and R38.2. These checks do not create a second owner for a capability.

### R39.28 Check survival limits at the calculation boundary
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: stats-survival, doc

- [ ] Inspect raw Kaplan–Meier steps, rendered cells and machine-readable output at survival zero and one. Trace any collapsed limits past the table mask. Represent unsupported limits explicitly and explain them. Keep valid interior limits and verify Greenwood SE independently.

### R39.29 Distinguish training predictions from external scores
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: stats-regression, stats-categorical

- [ ] Run apparent and external ROC cases with identical scores but different provenance. Check constant predictions and missing provenance. Suppress unsupported inference on the existing path without guessing validation from the numbers. R39.13 adds the persisted direction choice and cross-client review.

### R39.30 Check invalid fit uncertainty at source
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: fit, fit-models

- [ ] Distinguish exact positive-df, saturated, underdetermined and near-exact noisy fits. Compare the same data in different units, including the SC-A4.6 constant and nonlinear cases. Validate the precision criterion against an independent oracle. Preserve supported inference and prevent unsupported bands or comparisons. Check robust, ambiguous and bound-active fits separately. R39.18 owns persisted status and output integration.

### R39.31 Protect public result keys and automation
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: doc, stats-power, engine, cli, mcp

- [ ] Inventory published commands, flags, response fields and hookable keys. Pin old request and consumer fixtures, including batch extraction and a saved hook using AchievedPower. Verify read, rerun and re-export without inventing duplicate statistics.
- [ ] Settle public power key semantics before rc.1. Preserve existing readers and direct output consumers. Exercise lookup by dataset, stale or failed results and conflicting aliases. Defer display cleanup under SC-B7.11 to R40.25.

### R39.32 Check invalid survival inputs before fitting
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: stats-survival, stats-regression

- [ ] Exercise the table adapter and numerical routine separately with blanks, negative time, valid zero time and no valid rows. Account for each omission before a fit and return a typed failure when nothing is estimable. Preserve strict validation of direct numerical inputs. R39.23 verifies the new status mappings.

### R39.33 Explain absent categorical limits
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: stats-categorical, methods-report

- [ ] Check sparse and zero-cell tables on the current analysis route. Give a specific reason for an unavailable effect interval wherever it is reported. Retain available estimates. R39.11 checks the same cases after hypothesis editing.

### R39.34 Identify calculations affected by corrections
Owner: open · Status: done · Depends on: R38.2 · Gate: 1.0 · Touchpoints: doc, engine, format, ui-egui

- [ ] Record the producer revision on successful native calculation. Preserve unknown, imported and frozen provenance. Saving from a newer build cannot upgrade an old calculation. Test a mixed-version project and an unaffected result from the same build.
- [ ] Match documented affected methods, parameters and producer ranges in the inspector and preflight. Explain uncertainty when provenance is missing. Reopening never rewrites estimates. Offer an explicit recalculation for eligible results and verify dependent figures and hooks after success or failure. Distinguish historical calculation notices from the F2.11 live rendering correction verified by R38.17.

### R39.35 Complete relative potency ratios and parallelism diagnostics
Owner: open · Status: done · Depends on: R39.30 · Gate: 1.0 · Touchpoints: doc, fit, methods-report, ui-egui

- [x] Extend `CurveParameterContrastSpec` and `crates/fit/src/solver/contrasts/` (`R26.16`) to support all three potency parameter scales: base-10 log (`LogEC50`/`LogIC50`/`LogKd`/`LogKi`), negative base-10 log (`pEC50`/`pIC50`/`pKd`/`pKi` with correct sign inversion), and linear concentration (`EC50`/`IC50`/`ECF`/`AbsIC50`/`Kd`/`Ki`). Default table reporting to explicit `Relative potency (EC50_A / EC50_B)` (`> 1` indicates B is more potent than A) with a `potency_ratio_direction` selector (`RelativePotencyAOverB` default, `FoldChangeBOverA` option), testing against unity ($\text{ratio} = 1$, equivalent to $\Delta\text{LogEC}_{50} = 0$) while continuing to emit both `contrast_leading_relative_potency` and `contrast_leading_fold_change` in `ResultSheet::scalars`.
- [x] For linear-scale potency parameters, compute exact parameterization-invariant reparameterized profile-likelihood ratio CIs ($\theta_B / \theta_A = \rho$) when `prefer_profile_ci = true`, falling back to Fieller (1954) exact joint-covariance ratio CIs (`ContrastCiMethod::Fieller`) when $g < 1$ and explicit `CiBound::Open` when $g \ge 1$ (never a misleading symmetric Wald interval). Enforce `FitPrecisionClass` (`R39.30`) omission parity on exact/saturated or rank-deficient fits.
- [x] Extend parallelism diagnostics beyond pairwise `HillSlope` Wald *t* to flag incompatible unshared asymptotes (`Top`/`Bottom`, e.g. partial vs. full agonist) and report the joint extra-SS *F*-test of common `HillSlope` when curves are unshared—explicitly warning when slopes differ that a single relative potency ratio is not constant across response levels (`ED10`–`ED90`); surface executed ratio CI method, ratio direction, and parallelism status honestly in `crates/methods-report`.
- [x] Validate (`D1`) against pinned base R `4.6.1` `stats::{nls, confint, anova, vcov, qt, pt, uniroot}` oracles (`crates/fit/tests/reference/relative_potency_oracles.R` -> `crates/fit/tests/oracles/relative_potency.json`), verify scale invariance between `LogEC50` and `EC50` profile-likelihood ratio CIs, and cover degenerate cases (zero/negative `EC50`, unbounded Fieller $g \ge 1$, non-parallel slopes, partial-agonist asymptote mismatch, `df = 0`, Robust Cauchy).

### R39.1 Preview import before committing cells
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: ui-egui, engine, format-core · Owns: EW-A02

- [ ] Preview the same parse that commits headers, types and errors. A clean ordinary paste takes no extra step. Verify a malformed cell, changed mapping, cancel and undo. No partial table.

### R39.2 Distinguish missing and excluded input
Owner: open · Status: done · Depends on: R39.1, R38.2 · Gate: 1.0 · Touchpoints: doc, engine, ui-egui · Owns: EW-A03

- [ ] Use one mapping across paste, file and linked refresh. Retain raw detection-limit text and flag it for review pending R38.28. Never silently map it to missing, excluded or zero. Reject conflicting tokens. Verify literal zero, blank, excluded value and a quoted token against the same source identities.

### R39.3 Round-trip delimited exports
Owner: open · Status: done · Depends on: R39.2 · Gate: 1.0 · Touchpoints: engine, cli, ui-egui · Owns: EW-A04, EW-A05

- [ ] Choose exclusion representation and header policy explicitly. Reimport a mixed table with quoted titles and check that lossy choices are visible and headless flags agree.

### R39.4 Protect manual data during formula edits
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: ui-egui, engine · Owns: EW-A06, EW-A07

- [ ] First guard nonempty entered data in table.setCalculatedVariable for both index and matching title. Refuse by default in headless calls. Offer a new column first on desktop. Test cancellation, explicit replacement, undo and replay of older journals. Keep empty and calculated targets immediate.
- [ ] Verify searchable insertion, rename and syntax errors separately. Do not delay the overwrite guard for editor polish.

### R39.5 Carry identifiers into interpolation
Owner: open · Status: done · Depends on: R38.3 · Gate: 1.0 · Touchpoints: fit, engine · Owns: EW-A01

- [ ] Carry unknown row identities and titles through filtering, reordering and export. Distinguish duplicate labels and a failed interpolation without shifting later labels.

### R39.6 Share confidence-level entry
Owner: open · Status: done · Depends on: R38.2 · Gate: 1.0 · Touchpoints: doc, ui-kit, ui-egui, engine, stats, transform, fit · Owns: EW-A14

- [ ] Use one validated decimal entry across statistics and fits. Round-trip 99.9% in two locales, exercise both limits and reject invalid values without changing saved levels. Trace 90% and 99.9% through every existing configurable interval, including column and row statistics. Verify endpoints, achieved coverage where applicable, reopened values and reports across desktop, headless and export routes.

### R39.7 Make direction and reference explicit
Owner: open · Status: done · Depends on: R38.2 · Gate: 1.0 · Touchpoints: doc, stats, engine, ui-egui · Owns: EW-A09

- [ ] Save subtraction and survival reference choices. Reverse twice and recover the same estimates, transformed limits and labels. Keep historic direction on reopen and report undefined reciprocals.

### R39.8 Bind pairs to subjects
Owner: open · Status: done · Depends on: R38.3, R39.7 · Gate: 1.0 · Touchpoints: stats, doc, ui-egui · Owns: SC-A1.3, EW-A11

- [ ] Resolve declared subject IDs once for tidy input. Return group summaries, paired differences and omissions. Test reordered rows, duplicates, incomplete pairs and legacy positional pairs.

### R39.9 Report individual row contrasts
Owner: open · Status: done · Depends on: R39.6, R39.7 · Gate: 1.0 · Touchpoints: stats, methods-report · Owns: SC-A1.4

- [ ] Return SE and labelled marginal CI per eligible row. Compare paired, independent and ratio cases to oracles. Return separate planned, estimable and tested IDs with reasons for omissions. Supply the ten-row example with two unestimable rows to R38.13.

### R39.10 Explain correlation intervals
Owner: open · Status: done · Depends on: R39.6 · Gate: 1.0 · Touchpoints: stats, methods-report · Owns: SC-A1.5, SC-A1.6

- [ ] Check Pearson and Spearman pair and matrix parity with ties, tiny samples and named constants. Verify the method, effective n and reasons for missing limits.

### R39.11 Validate categorical hypotheses
Owner: open · Status: done · Depends on: R38.2, R39.33 · Gate: 1.0 · Touchpoints: stats-categorical, engine, ui-egui · Owns: EW-A10, EW-A12, SC-A1.7

- [ ] Set the binomial null and goodness-of-fit counts or percentages explicitly. Compare equivalent inputs, reject bad totals and explain undefined effect limits on sparse cells.

### R39.12 Explain undefined means and tied abscissae
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: stats, methods-report · Owns: SC-A1.8, SC-A1.9

- [ ] Check invalid geometric and harmonic means and repeated X values in area calculations. Retain the requested statistic and describe the actual averaging rule across outputs.

### R39.13 Separate apparent and external ROC evidence
Owner: open · Status: done · Depends on: R38.2, R39.29 · Gate: 1.0 · Touchpoints: stats-regression, stats, ui-egui · Owns: SC-A1.10, EW-A13

- [ ] Persist the prespecified abnormal direction. Distinguish training predictions from external scores. Test reversal, ties and constant predictions. Suppress unsupported inference with a reason.

### R39.14 Report factorial cells and contrasts
Owner: open · Status: done · Depends on: R39.7, R38.3 · Gate: 1.0 · Touchpoints: stats-anova, ui-egui · Owns: SC-A1.1, SC-A1.2, EW-A08

- [ ] Keep both factor names with cell descriptives. Verify a signed 2 × 2 interaction, unequal cells, missing cells and repeated subjects. Keep descriptive counts distinct from fitted membership.

### R39.15 Check repeated measures and multiplicity
Owner: open · Status: done · Depends on: R39.6 · Gate: 1.0 · Touchpoints: stats-anova, ui-egui, stats · Owns: SC-A2.1

- [ ] Verify Greenhouse–Geisser epsilon, both corrected df and P for repeated and mixed two- and three-factor models. Use the SC-A2.1 3 × 2 and 3 × 4 group-by-time fixtures to distinguish within-subject rank from interaction df.
- [ ] Keep planned comparisons, estimable effects and tests entering adjustment distinct. Verify an estimate without a valid test. Verify the existing KM Holm default and saved choices, expose Benjamini–Yekutieli in survival and check family counts, expected false positives and coverage under SPD17. R39.11 owns the contingency checks. Exclude Newman–Keuls from new desktop analyses.

### R39.16 Format results without changing values
Owner: open · Status: done · Depends on: none · Gate: 1.0 · Touchpoints: methods-report, ui-egui, engine · Owns: SC-A3.1, SC-A3.2

- [ ] Share display precision and P formatting across result tabs and reports. Test rounding boundaries and tiny P values. Preserve full-precision export, exact-value lookup and stored estimates.

### R39.17 Complete linear regression reporting
Owner: open · Status: done · Depends on: R38.3, R39.6 · Gate: 1.0 · Touchpoints: stats-regression, methods-report · Owns: SC-A4.1, SC-A4.2, SC-A4.3

- [ ] Verify slope F degrees of freedom, membership, equation and intercept interval against an independent fit. Exercise excluded rows and a constrained intercept. Reuse the same input ledger as the chart.

### R39.18 Handle perfect and unsupported fits
Owner: open · Status: done · Depends on: R38.2, R39.30 · Gate: 1.0 · Touchpoints: fit, doc, chart-core · Owns: SC-A4.6, SC-A4.4

- [ ] Carry the R39.30 distinctions and unit checks through persistence, reporting, charts and export. Never label zero df alone as perfect. Suppress unsupported SE, bands and comparisons at source. Preserve legitimate estimates and reasons, including ambiguous, robust and constrained cases.

### R39.19 Report inhibition constants on their natural scale
Owner: open · Status: done · Depends on: R39.18 · Gate: 1.0 · Touchpoints: fit, methods-report · Owns: SC-A4.5

- [ ] Check back-transformed Ki and asymmetric endpoints against an independent calculation. Exercise a missing limit and overflow without inventing precision.

### R39.20 Define model-specific residuals
Owner: open · Status: done · Depends on: R38.3 · Gate: 1.0 · Touchpoints: stats, stats-anova, stats-regression, fit · Owns: SC-A5.1

- [ ] Return residual kind, scale and identity with the model. Verify paired, unequal-variance, repeated, mixed and generalised cases. State calibration limits without switching tests.

### R39.21 Bind residual tables and quantiles
Owner: open · Status: done · Depends on: R39.20 · Gate: 1.0 · Touchpoints: stats-anova, stats, doc · Owns: SC-A5.2, SC-A5.3

- [ ] Produce structured rows for analysis diagnostics. Check ordering, Blom quantiles, line choice, ties and missing fits. Reconcile residual membership with the analysis.

### R39.22 Expose diagnostic coordinates
Owner: open · Status: done · Depends on: R39.21 · Gate: 1.0 · Touchpoints: stats, fit, doc · Owns: SC-A5.4, SC-A5.5

- [ ] Bind actual, fitted, signed and magnitude coordinates by result identity. Verify zero, negative and omitted rows independently of rendering. No raw-data substitution.

### R39.23 Account for survival inputs
Owner: open · Status: done · Depends on: R38.2, R38.3, R39.32 · Gate: 1.0 · Touchpoints: stats, stats-regression, ui-egui · Owns: SC-A6.4, SC-A6.5

- [ ] Validate typed event and censor codes in KM and Cox. Reconcile blanks, unknown codes and negative times. Reject collisions and retain old mappings on reopen.

### R39.24 Report survival boundaries and counts
Owner: open · Status: done · Depends on: R39.23, R39.28 · Gate: 1.0 · Touchpoints: stats, methods-report, ui-egui · Owns: SC-A6.1, SC-A6.2, SC-A6.3

- [ ] Verify tied events, censors and risk sets by time. Reuse the R39.28 boundary regression in report and export tests. Exercise both orientations and scales. Keep boundary intervals absent with reasons and verify Greenwood SE independently.

### R39.25 Plan unequal allocations
Owner: open · Status: done · Depends on: R38.2 · Gate: 1.0 · Touchpoints: stats-power, ui-egui · Owns: SC-A7.1

- [ ] Expose allocation with a single pooled SD. Compare equal and unequal designs to an oracle and recover the saved inputs and group sizes.

### R39.26 Reproduce simulated tables
Owner: open · Status: done · Depends on: R38.2 · Gate: 1.0 · Touchpoints: transform, doc, ui-egui · Owns: SC-A7.2

- [ ] Persist and expose the seed for XY and column simulation. Check headless 2 × 2 as well. Recalculate and reopen without a new draw. Keep Monte Carlo out of desktop setup.

### R39.27 Verify the scientific and desktop release baseline
Owner: open · Status: done · Depends on: R39.3, R39.4, R39.5, R39.8, R39.9, R39.10, R39.11, R39.12, R39.13, R39.14, R39.15, R39.16, R39.17, R39.19, R39.22, R39.24, R39.25, R39.26, R39.31, R39.34, R39.35 · Gate: 1.0 · Touchpoints: engine, format, ui-egui

- [ ] Follow import → pair by ID → analyse → exclude → save → reopen → export. Match counts, direction and exact values across all clients. Collect evidence and unresolved exceptions for each SC-A and EW-A requirement.

## Additive capabilities (R40)

Each item owns the listed Phase B requirements in [specs 01–04](specs/README.md). Use the same [evidence rules](development-plan.md#evidence-for-completion) and conservative reader and writer policy throughout 1.x. Dependencies describe technical order. No Phase B item blocks rc.1. Continue the [R38 extensions](#r3818-offer-quiet-contextual-guidance), R34.6–7 and R26.12 alongside these items.

| Find work by area | Claims |
|---|---|
| [Descriptive statistics and tests](#r401-propagate-uncertainty-through-transforms) | R40.1–8 |
| [Models, contrasts and survival](#r409-report-effects-and-mixed-model-predictions) | R40.9–21, R40.73 |
| [Multivariate results, planning and reporting](#r4022-link-pca-outputs-and-figures) | R40.22–27 |
| [Transforms, tables and workspace](#r4028-complete-logarithm-and-power-presets) | R40.28–38 |
| [Study design and setup](#r4039-preview-paired-and-repeated-designs) | R40.39–43 |
| [Graph editing and axes](#r4044-edit-titles-and-graph-objects-directly) | R40.44–50 |
| [Heatmaps, styling and layouts](#r4051-order-clustered-heatmaps) | R40.51–60 |
| [Templates, model terms and dates](#r4061-prepare-portable-templates) | R40.61–67 |
| [Interchange, recovery and automation](#r4068-export-workbooks-and-classify-loss) | R40.68–72 |

### R40.1 Propagate uncertainty through transforms
Owner: open · Status: todo · Depends on: R39.6 · Gate: 1.x · Owns: SC-B1.2

- [ ] Test SD and SEM omission with visible reasons after a nonlinear transform.

### R40.2 Validate exact small-sample tests
Owner: open · Status: todo · Depends on: R39.8 · Gate: 1.x · Owns: SC-B2.1, SC-B2.2

- [ ] Compare tied signed ranks and Friedman results to enumeration and verify the labelled fallback.

### R40.3 Complete paired and one-sample summaries
Owner: open · Status: todo · Depends on: R39.8 · Gate: 1.x · Owns: SC-B2.3, SC-B2.4, SC-B2.5

- [ ] Reverse pairs and verify the ratio spread, median discrepancy and signed statistic.

### R40.4 Complete diagnostic tables
Owner: open · Status: todo · Depends on: R39.11 · Gate: 1.x · Owns: SC-B2.6, SC-B2.7

- [ ] Check likelihood ratios, intervals and zero-cell boundaries against independent tables.

### R40.5 Select correlation pairs and data policy
Owner: open · Status: todo · Depends on: R39.10 · Gate: 1.x · Owns: EW-B38, EW-B39, SC-B2.8 · Schema: 1.x Train 1

- [ ] Reconcile matrix n, missingness and exactness per pair under each selection.

### R40.6 Report peak areas and replicate handling
Owner: open · Status: todo · Depends on: R39.12 · Gate: 1.x · Owns: SC-B2.9, SC-B2.10, SC-B2.11

- [ ] Exercise negative peaks, rejected peaks and tied replicates. Sum contributions independently.

### R40.7 Extend descriptive confidence levels
Owner: open · Status: todo · Depends on: R39.6 · Gate: 1.x · Owns: SC-B2.12, SC-B2.13

- [ ] Audit additional column and row interval capabilities under SC-B2.12–13. Extend only missing cases using R39.6. Verify requested and achieved levels, legacy defaults and export. All existing configurable intervals must already work before 1.0.

### R40.8 Return the exact empirical distribution
Owner: open · Status: todo · Depends on: R38.3 · Gate: 1.x · Owns: SC-B2.14

- [ ] Check ties and endpoints against sorted observations with no bin dependence.

### R40.9 Report effects and mixed-model predictions
Owner: open · Status: todo · Depends on: R39.14, R40.73 · Gate: 1.x · Owns: SC-B3.1, SC-B3.2, SC-B3.3 · Schema: 1.x Train 1

- [ ] Verify effect labels, marginal estimates and variance components on an unbalanced design.

### R40.10 Handle factorial summaries
Owner: open · Status: todo · Depends on: R39.14 · Gate: 1.x · Owns: SC-B3.4, SC-B3.5

- [ ] Compare valid unequal-cell summaries to expanded raw data. Reject insufficient summaries and the unweighted shortcut.

### R40.11 Qualify post-hoc families and trends
Owner: open · Status: todo · Depends on: R39.15, R38.38 · Gate: 1.x · Owns: SC-B3.6, SC-B3.7, SC-B3.8

- [ ] Verify non-spherical comparisons, source means and counts, and separate linear and nonlinear trend terms.

### R40.12 Complete Deming inference
Owner: open · Status: todo · Depends on: R39.17 · Gate: 1.x · Owns: SC-B4.1, SC-B4.2

- [ ] Check prediction, slope test and X intercept with near-flat and undefined cases.

### R40.13 Explain fitted regression datasets
Owner: open · Status: todo · Depends on: R39.17, R39.13 · Gate: 1.x · Owns: SC-B4.3, SC-B4.4, SC-B4.5

- [ ] Reconcile logistic and multiple regression equations, inputs and omissions with predictions.

### R40.14 Report regression model comparisons
Owner: open · Status: todo · Depends on: R40.13 · Gate: 1.x · Owns: SC-B4.6, SC-B4.7, SC-B4.8

- [ ] Compare likelihoods, weights and interval choices on common rows. Explain unavailable comparisons.

### R40.15 Inspect ROC thresholds and companion graphs
Owner: open · Status: todo · Depends on: R39.13, R39.9 · Gate: 1.x · Owns: SC-B4.9, FIG-B11

- [ ] Select volcano or ROC from results. Test overlay identities, cutoff uncertainty and apparent AUC limits. Running alone creates no sheet.

### R40.16 Explain equation scope
Owner: open · Status: todo · Depends on: R39.18 · Gate: 1.x · Owns: SC-B5.1, SC-B5.6

- [ ] Check per-dataset equation terms and parameter labels after retargeting.

### R40.17 Report decay and calibration quantities
Owner: open · Status: todo · Depends on: R39.19, R39.5 · Gate: 1.x · Owns: SC-B5.2, SC-B5.3

- [ ] Check time constants, back-calculation and recovery with a zero standard and missing limits.

### R40.18 Report fit adequacy and dependence
Owner: open · Status: todo · Depends on: R39.18, R38.40 · Gate: 1.x · Owns: SC-B5.4, SC-B5.5, SC-B8.1

- [ ] Match replicate lack-of-fit and the parameter heatmap to result rows. Explain non-estimable entries.

### R40.19 Report concordance and survival populations
Owner: open · Status: todo · Depends on: R39.24 · Gate: 1.x · Owns: SC-B6.1, SC-B6.2, SC-B6.3

- [ ] Verify concordance limits, ties and per-pair events with censored observations.

### R40.20 Compare Cox models
Owner: open · Status: todo · Depends on: R40.19, R40.64 · Gate: 1.x · Owns: SC-B6.4, SC-B6.5, SC-B6.6

- [ ] Check valid nested comparisons and common analysed subjects. Preserve excluded rows and report model evidence.

### R40.21 Expose proportional-hazards evidence
Owner: open · Status: todo · Depends on: R40.19, R38.39 · Gate: 1.x · Owns: SC-B6.7, FIG-B15

- [ ] Bind scaled residuals and transformed time to event rows. Check risk tables, censor marks and diagnostic axes after refit.

### R40.22 Link PCA outputs and figures
Owner: open · Status: todo · Depends on: R38.39 · Gate: 1.x · Owns: SC-B7.1, SC-B7.2, SC-B7.3, SC-B8.2, FIG-B12

- [ ] Check centring, loading conventions, scores and parallel analysis against the same fit and variable order.

### R40.23 Reproduce clustering inputs
Owner: open · Status: todo · Depends on: R39.26 · Gate: 1.x · Owns: SC-B7.4, SC-B7.5, SC-B7.6

- [ ] Repeat seeded fits with each scaling mode, constants and missing values.

### R40.24 Inspect cluster solutions
Owner: open · Status: todo · Depends on: R40.23 · Gate: 1.x · Owns: SC-B7.7, SC-B7.8, FIG-B13

- [ ] Verify target cut, transposed distances and observation diagnostics against the selected solution.

### R40.25 Extend prospective study planning
Owner: open · Status: todo · Depends on: R39.25, R39.31 · Gate: 1.x · Owns: SC-B7.9, SC-B7.10, SC-B7.11, FIG-B14

- [ ] Verify nested variance inputs, rounded sizes, detectable effects and the effect-size graph. Reuse R39.31 compatibility fixtures. Explain integer rounding only when it occurred and preserve planning-only interpretation.

### R40.26 Choose descriptive intervals and box rules
Owner: open · Status: todo · Depends on: R38.36, R39.6 · Gate: 1.x · Owns: SC-B8.5, SC-B8.6, SC-B8.7 · Schema: 1.x Train 1

- [ ] Compare whiskers and mean and median intervals with exact boundary fixtures and caption labels.

### R40.27 Reuse fitted equations and values
Owner: open · Status: todo · Depends on: R38.9 · Gate: 1.x · Owns: SC-B8.8, SC-B8.9, SC-B8.10

- [ ] Refit after pasting a live value and a static snapshot. Only the live value changes. Verify symbolic copy separately.

### R40.28 Complete logarithm and power presets
Owner: open · Status: todo · Depends on: R40.1 · Gate: 1.x · Owns: EW-B01, EW-B02, EW-B04, EW-B07 · Schema: 1.x Train 1

- [ ] Round-trip X and Y settings, check invalid domains and use one logarithm selector.

### R40.29 Scale and normalise quantities
Owner: open · Status: todo · Depends on: R38.7 · Gate: 1.x · Owns: EW-B05, EW-B06, EW-B08 · Schema: 1.x Train 1

- [ ] Test unit conversion, zero divisors and per-column references without silent log transforms.

### R40.30 Select and reshape rows
Owner: open · Status: todo · Depends on: R39.2 · Gate: 1.x · Owns: EW-B09, EW-B10, EW-B11, EW-B14

- [ ] Track row titles, complete-case membership and column reshaping through undo.

### R40.31 Help edit formulas
Owner: open · Status: todo · Depends on: R39.4 · Gate: 1.x · Owns: EW-B12, EW-B13

- [ ] Select a suggestion by keyboard and return to the exact syntax error in a multiline expression.

### R40.32 Expose table labels and summary modes
Owner: open · Status: todo · Depends on: R39.1 · Gate: 1.x · Owns: EW-B15, EW-B16, EW-B17

- [ ] Preserve values across notation changes and labelled subcolumns. Never invent n in summary-only input.

### R40.33 Size table columns
Owner: open · Status: todo · Depends on: R40.32 · Gate: 1.x · Owns: EW-B18, EW-B19

- [ ] Resize a selection, auto-fit long labels and verify hidden row titles after reopen.

### R40.34 Clarify text import and export routes
Owner: open · Status: todo · Depends on: R39.3 · Gate: 1.x · Owns: EW-B20, EW-B23, EW-B26

- [ ] Check delimited filters, every sheet menu and an unavailable preferred folder.

### R40.35 Restore workspace preferences
Owner: open · Status: todo · Depends on: R38.1 · Gate: 1.x · Owns: EW-B21, EW-B22, EW-B29

- [ ] Test OS appearance changes, removed monitors and missing opt-in launch files without changing figure style.

### R40.36 Find and rename variables
Owner: open · Status: todo · Depends on: R39.4 · Gate: 1.x · Owns: EW-B24, EW-B25, EW-B34

- [ ] Filter long lists by keyboard. Rename a duplicate label and verify identity, type and dependent formulas.

### R40.37 Make independent copies
Owner: open · Status: todo · Depends on: R38.2 · Gate: 1.x · Owns: EW-B27, EW-B30, EW-B31

- [ ] Copy a checkpoint, project and selected family. Verify dependency closure, external-link policy and untouched original paths and history.

### R40.38 Organise and search sheets
Owner: open · Status: todo · Depends on: R38.16 · Gate: 1.x · Owns: EW-B28, EW-B32, EW-B33

- [ ] Verify batch rename undo, search matches and graphable result badges after recalculation.

### R40.39 Preview paired and repeated designs
Owner: open · Status: todo · Depends on: R39.8, R39.15 · Gate: 1.x · Owns: EW-B35, EW-B36, EW-B37

- [ ] Check paired status, factor layout and two-level sphericity behaviour without changing the selected analysis.

### R40.40 Specify control and simple effects
Owner: open · Status: todo · Depends on: R40.11, R40.73 · Gate: 1.x · Owns: EW-B40, EW-B41, EW-B42, EW-B43 · Schema: 1.x Train 1

- [ ] Test nested pairs, reference cell, conditioning levels and explicit unadjusted choice. Preserve the full tested family.

### R40.41 Improve equation selection
Owner: open · Status: todo · Depends on: R40.16 · Gate: 1.x · Owns: EW-B44, EW-B45, EW-B46

- [ ] Filter by variable type, inspect the model preview and locate an unset constant without running a fit.

### R40.42 Choose fit weighting and outlier settings
Owner: open · Status: todo · Depends on: R38.40 · Gate: 1.x · Owns: EW-B47, EW-B48

- [ ] Test Q validation, invalid X and correctly labelled weighted residuals after reopening.

### R40.43 Regenerate a simulated dataset
Owner: open · Status: todo · Depends on: R39.26 · Gate: 1.x · Owns: EW-B49

- [ ] Require an explicit seed change, undo it and reproduce both draws.

### R40.44 Edit titles and graph objects directly
Owner: open · Status: todo · Depends on: R38.41 · Gate: 1.x · Owns: EW-B50, EW-B51, EW-B54

- [ ] Check multiline edits, automatic and overridden predictor labels and keyboard access to object actions.

### R40.45 Manage graph sources
Owner: open · Status: todo · Depends on: R38.3, R38.41 · Gate: 1.x · Owns: EW-B52, EW-B56

- [ ] Reorder, replace and remove cross-table series. Check stable IDs, undo and stale sources.

### R40.46 Build grouped graphs from tidy tables
Owner: open · Status: todo · Depends on: R38.35, R40.45 · Gate: 1.x · Owns: EW-B55, FIG-B7

- [ ] Verify two-factor groups, missing combinations, point identity and the independent-unit display rule.

### R40.47 Bind axis references and ticks
Owner: open · Status: todo · Depends on: R38.10 · Gate: 1.x · Owns: CE-B21, FIG-B1, FIG-B2 · Schema: 1.x Train 1

- [ ] Move a linked coordinate. Check lines, bands, ticks, optional grid weights and stale references on export.

### R40.48 Control scale bars and axis precision
Owner: open · Status: todo · Depends on: R40.47 · Gate: 1.x · Owns: FIG-B4, FIG-B5

- [ ] Verify reversed directions, hidden axes, physical scale, precision and geometry at export size.

### R40.49 Order categories and draw ranges
Owner: open · Status: todo · Depends on: R38.10, R38.41 · Gate: 1.x · Owns: FIG-B6, FIG-B8

- [ ] Reorder categories without colour drift. Preserve both interval endpoints and the amount baseline.

### R40.50 Extend XY layers
Owner: open · Status: todo · Depends on: R38.12, R38.41 · Gate: 1.x · Owns: FIG-B9, FIG-B24

- [ ] Check horizontal errors, bands, fills, agreement ratios and labelled hull or ellipse legends against source groups.

### R40.51 Order clustered heatmaps
Owner: open · Status: todo · Depends on: R40.24 · Gate: 1.x · Owns: FIG-B16, FIG-B17

- [ ] Verify optimal order against a pinned independent oracle, dendrogram alignment, narrow-cell gaps and unchanged saved order. Close FD22 with evidence.

### R40.52 Aggregate and inspect heatmap cells
Owner: open · Status: todo · Depends on: R38.6 · Gate: 1.x · Owns: CE-B25, EW-B53, FIG-B20 · Schema: 1.x Train 1

- [ ] Use the same statistic and denominator in grouped and tidy heatmaps. Reconcile hover and keyboard lookup with missing and excluded cells.

### R40.53 Format a heatmap without altering data
Owner: open · Status: todo · Depends on: R40.52 · Gate: 1.x · Owns: FIG-B18, FIG-B19, FIG-B21

- [ ] Check square cells, meaningful diverging midpoint, thinned labels and reversible orientation.

### R40.54 Place value and group labels
Owner: open · Status: todo · Depends on: R38.13 · Gate: 1.x · Owns: FIG-B22, FIG-B23

- [ ] Move labels outside dense groups and verify collision handling, live values and compact-letter meaning.

### R40.55 Position legends and colour scales
Owner: open · Status: todo · Depends on: R38.41 · Gate: 1.x · Owns: FIG-B25, FIG-B26

- [ ] Check drag and keyboard parity, colourbar units, bounds and undo.

### R40.56 Wrap text and embed live tables
Owner: open · Status: todo · Depends on: R40.27 · Gate: 1.x · Owns: FIG-B27

- [ ] Refit a linked table, resize the layout and verify wrapping, stale indicators and final-size output.

### R40.57 Edit and reuse accessible palettes
Owner: open · Status: todo · Depends on: R38.41 · Gate: 1.x · Owns: FIG-B28

- [ ] Check colour-vision previews and recent schemes. Saving a palette must leave existing graph colours intact.

### R40.58 Name and reuse figure styles
Owner: open · Status: todo · Depends on: R38.41 · Gate: 1.x · Owns: FIG-B29, CE-B23 · Schema: 1.x Train 1

- [ ] Use the existing cascade for reusable aspect and style choices. Check copy, precedence and reset without changing the study.

### R40.59 Assemble and align layout panels
Owner: open · Status: todo · Depends on: R38.42, R40.55 · Gate: 1.x · Owns: FIG-B30, FIG-B31

- [ ] Match inner scales, origins and shared legends. Check drag and keyboard placement with incompatible units and an independent source.

### R40.60 Freeze graph snapshots
Owner: open · Status: todo · Depends on: R38.14 · Gate: 1.x · Owns: FIG-B32 · Schema: 1.x Train 1

- [ ] Freeze, edit upstream, export and reopen. Keep the snapshot and provenance stable until explicit unfreeze.

### R40.61 Prepare portable templates
Owner: open · Status: todo · Depends on: R38.2 · Gate: 1.x · Owns: CE-B01, CE-B03, CE-B04 · Schema: pre-1.0 frontload

- [ ] Strip source data and private identifiers. Resolve built-in, personal and read-only lab starters with explicit metadata.

### R40.62 Apply named methods and share equation groups
Owner: open · Status: todo · Depends on: R40.61 · Gate: 1.x · Owns: CE-B02, CE-B05

- [ ] Apply an inspected donor through the existing pipeline. Reject incompatible mappings and unsafe equation bundles before mutation.

### R40.63 Build explicit model terms
Owner: open · Status: todo · Depends on: R39.13 · Gate: 1.x · Owns: CE-B14

- [ ] Round-trip a formula with interactions and existing saved terms through Advanced and the engine.

### R40.64 Select valid nested models
Owner: open · Status: todo · Depends on: R40.63 · Gate: 1.x · Owns: CE-B15

- [ ] Reject invalid model subsets and check fitted rows and parameter constraints before comparison.

### R40.65 Parse typed dates and durations
Owner: open · Status: todo · Depends on: R39.2 · Gate: 1.x · Owns: CE-B06, CE-B07, CE-B08 · Schema: 1.x Train 1

- [ ] Verify explicit date order, ambiguous input, elapsed times, clipboard parity and old project reads using one vetted date library.

### R40.66 Compute time coordinates
Owner: open · Status: todo · Depends on: R40.65, R39.23 · Gate: 1.x · Owns: CE-B09, CE-B10, CE-B11 · Schema: 1.x Train 1

- [ ] Check explicit offsets, date differences and reversed survival dates without modifying original values.

### R40.67 Label time axes
Owner: open · Status: todo · Depends on: R40.66 · Gate: 1.x · Owns: CE-B12, CE-B13 · Schema: 1.x Train 1

- [ ] Verify calendar boundaries and elapsed ticks across midnight and multi-day durations.

### R40.68 Export workbooks and classify loss
Owner: open · Status: todo · Depends on: R39.3, R38.14, R38.28, R40.65 · Gate: 1.x · Owns: CE-B16, CE-B17

- [ ] Export and reimport the R38.28 bounds and R40.65 date and duration fixtures. Verify full precision, bound direction, unknown limits, exclusion state, typed dates and elapsed units. Classify any loss of these semantics as critical before writing. Verify desktop and headless reports and cancellation with an existing destination.

### R40.69 Recover damaged information sheets
Owner: open · Status: todo · Depends on: R38.2 · Gate: 1.x · Owns: CE-B18

- [ ] Exercise a corrupt sheet and its stale hooks. Preserve unaffected data, original bytes and forward-version refusal.

### R40.70 Expose explicit provenance choices
Owner: open · Status: todo · Depends on: R38.9, R38.42 · Gate: 1.x · Owns: CE-B19, CE-B20 · Schema: pre-1.0 frontload

- [ ] Check file and sheet tokens and deterministic default exports with optional personal metadata absent. Verify explicit opt-in independently of visible qualifications.

### R40.71 Inspect project links
Owner: open · Status: todo · Depends on: R39.2 · Gate: 1.x · Owns: CE-B24

- [ ] Test source navigation, permission, update, relink and unlink with a missing file and cancellation. Never refresh silently.

### R40.72 Select and combine command-line output
Owner: open · Status: todo · Depends on: R39.3 · Gate: 1.x · Owns: EW-B57, EW-B58, EW-B59

- [ ] Check range and subset selection, headers and multi-file provenance against individual exports. Keep aggregation headless.

### R40.73 Unified post-estimation reference grid and linear-contrast engine
Owner: open · Status: todo · Was: post-estimation architecture review 2027-01-01 · Depends on: R14.9, R39.14, R39.15 · Gate: 1.x · Touchpoints: crates/stats-core, crates/stats-anova, crates/stats-regression · Schema: 1.x Train 1

Provides a single shared post-estimation path across linear, mixed, and generalized models so marginal means, simple effects, and contrasts never drift between analyses. Directly powers [`R40.9`](#r409-report-effects-and-mixed-model-predictions) (effects & mixed-model predictions) and [`R40.40`](#r4040-specify-control-and-simple-effects) (control & simple effects).

- [ ] Introduce a shared internal `ReferenceGrid` + linear-contrast engine (`c^T beta_hat`, SE `sqrt(c^T V c)`, residual/Satterthwaite/Kenward–Roger df, simultaneous CIs, and explicit planned/estimable/tested family accounting) in `crates/stats-core` so 1/2/3-way ANOVA, REML mixed models, ANCOVA, and GLMs share one post-estimation path instead of per-analysis contrast code.
- [ ] Support balanced/proportional marginal means, general `r × c` simple effects (`by =` conditioning with per-slice or whole-family multiplicity), general interaction contrasts beyond 2×2, and link-scale back-transformation (logit/log/log-hazard → probabilities, odds ratios, rate ratios, hazard ratios with asymmetric CIs).
- [ ] Expose custom linear contrast vectors headless-only (`curvebook-engine`, CLI, MCP) with no desktop contrast-matrix editor, keeping desktop controls limited to existing pairwise, control, and simple-effects choices (`U13`).
- [ ] Validate marginal means, SEs, df, simultaneous CIs, simple effects, and back-transformed ratios against pinned R `emmeans` `D1` oracles across unbalanced, mixed-model, and GLM fixtures, plus degenerate rank-deficient / empty-cell edge cases.

---

## Publication typography and rendering micro-craft (R41)

Small, self-contained publication-craft PRs (~100–350 LOC each) that build on CurveBook's existing `EqualArea` markers, OpenType `tnum`/kerning shaping, `kurbo::fit_to_bezpath` cubic curve fitting, and vector export backends with zero new UI knobs and zero `.curvebook` schema bumps. Gate visual and metric refinements on `FigureStyleProfile::UnifiedV1` so `LegacyV1` scene equivalence remains intact.

### Before 1.0 (obvious wins)

### R41.1 Wire tabular numerals (`tnum`) across numeric figure surfaces and exports
Owner: open · Status: todo · Was: typography & rendering micro-craft audit 2027-01-01 · Depends on: none · Gate: before 1.0

- [ ] Add `#[serde(default)] pub tabular_nums: bool` to `PositionedText` (`crates/chart-core/src/scene.rs`) and replace hardcoded `tabular_nums: false` in `crates/text/src/glyph_paths/mod.rs` (`ExportTypographyResolver::shape_export_run`) and `crates/text/src/shaping/ot_shape.rs` measurement so measured width and outlined glyphs match.
- [ ] Thread `tabular_nums` into embedded-font PDF shaping (`crates/pdf/src/writer/fonts.rs`, currently limited to `FontFamilyKind::GridTabular`), SVG live-text (`font-variant-numeric="tabular-nums"`), and the Vello rasterizer.
- [ ] Enable `tabular_nums = true` under `UnifiedV1` for Y-axis ticks, colorbar ticks, survival number-at-risk rows, and embedded result/summary tables, preserving `LegacyV1` byte-for-byte.

### R41.2 Axis spine corner crispness at meeting origins and frame corners
Owner: jsture · Status: done — #851 · Was: typography & rendering micro-craft audit 2027-01-01 · Depends on: none · Gate: before 1.0

- [x] Extend spine endpoints by `+0.5 * perpendicular_stroke_w` in `crates/chart-core/src/xy/chrome.rs` (`emit_frame_spines` / `draw_segmented_spine`) only at true meeting corners (`OpenL` origin, `PlainBoxed` all 4 corners, `DualYSecondaryRight` bottom corners) so `LineCap::Butt` spines form crisp square corners at high PDF/SVG zoom.
- [x] Leave free outer ends, `OffsetRangeTufte` range-frame endpoints, `OriginCrossing` ends, and interior `AxisBreakGap` endpoints untouched; gate under `UnifiedV1` and add scene-geometry regression tests.

### R41.3 Optical stroke and radius compensation for open/hollow markers
Owner: jsture · Status: done — #847 · Was: typography & rendering micro-craft audit 2027-01-01 · Depends on: none · Gate: before 1.0

- [x] In `crates/chart-core/src/markers.rs` (`emit_marker_with_mode`), under `MarkerSizingMode::EqualArea` (`UnifiedV1`), inset `MarkerFillMode::Open` centerline radii by `0.5 * stroke_w` (clamped so the inner hole stays open, ≥ `0.35 * base_r`) and apply a modest optical stroke boost at small sizes (`3–5 pt`) so hollow markers match the visual weight and outer envelope of filled `EqualArea` markers in print.
- [x] Preserve `MarkerSizingMode::LegacyInscribed` and add unit tests across all closed marker shapes and small sizes (`2–6 pt`).

### R41.4 Optical legend swatch spacing and column alignment
Owner: open · Status: todo · Was: typography & rendering micro-craft audit 2027-01-01 · Depends on: none · Gate: before 1.0

- [ ] Refine swatch slot sizing and placement in `crates/chart-core/src/scales/annotations.rs` (`render_legend_with_placement` and `emit_legend_swatch`) so marker-only and box-only legends tighten their swatch slot rather than leaving an oversized line-width void, while mixed legends keep label X-columns razor-aligned with uniform perceived swatch-to-label spacing.
- [ ] Keep `auto_legend_box_width_pt`, `auto_legend_reserve`, and `right_gutter_for_guides` in sync so wrapped labels never clip against the legend frame.

### R41.5 True thin spaces (`U+2009`), en-dashes (`U+2013`), and italic statistical symbols
Owner: open · Status: todo · Was: typography & rendering micro-craft audit 2027-01-01 · Depends on: none · Gate: before 1.0

- [ ] Switch `EngineeringSiOptions::chart_ticks()` (`crates/text/src/number.rs`) and figure number-unit pairs (`−1 k`, `10 µM`, `89 mm`) from ASCII spaces to `U+2009` thin space, verifying non-tofu glyph advance across Vello, outlined SVG/PDF, and embedded-font PDF (with scaled-space fallback when a user font lacks `U+2009`).
- [ ] Standardize numeric range labels on `U+2013` en-dashes (`1.2–3.4`) and apply `SpanSlope::Italic` consistently to single-letter statistical symbols (*n*, *p*/*P*, *t*, *F*, *R*²) across brackets (`brackets_cld.rs`), fit summaries (`fit_summary.rs`), and auto-generated captions/axis titles (coordinating prose spans with `R38.5`/`R38.9`) while keeping `RichText::plain_text()` intact.

### 1.x

### R41.6 Optical alignment for horizontal minus signs and vertical log superscripts
Owner: open · Status: todo · Was: typography & rendering micro-craft audit 2027-01-01 · Depends on: R41.1 · Gate: 1.x

- [ ] For unrotated (`rotation_deg == 0.0`) centered horizontal axis ticks starting with `U+2212` (`−`), shift `anchor_pt.x` left by `0.5 * width_pt("−")` so ticks sit visually centered under the digit rather than the combined sign+digit width (`crates/chart-core/src/xy/chrome.rs`, `cartesian.rs`).
- [ ] On vertical `PowerOfTenSuperscript` log axes (`10⁻⁶`, `10⁰`, `10³`), measure the segment's maximum superscript width and align all `10` bases vertically rather than letting varying superscript widths shift `10` horizontally, updating `cartesian.rs` left-margin reservation accordingly.

### R41.7 Curvature-adaptive fit sampling, asymptote breaks, and cubic band edges
Owner: open · Status: todo · Was: typography & rendering micro-craft audit 2027-01-01 · Depends on: none · Gate: 1.x

- [ ] Augment `build_curve_overlay_x_grid` (`crates/fit/src/solver/curves.rs`) with bounded recursive midpoint refinement near high-curvature regions (steep Hill/IC₅₀ inflections, rapid exponential decay) under a strict per-curve evaluation budget, feeding the existing `fit_polyline_to_cubics` (`crates/chart-core/src/xy/fit_overlay.rs`).
- [ ] Emit explicit discontinuity/asymptote breaks when `eval` returns `None`/non-finite or crosses a sign-flipping vertical pole so `fit_overlay.rs` flushes runs cleanly instead of bridging across asymptotes, and upgrade `emit_band_geometry` to emit cubic-fitted CI/prediction band boundaries under `UnifiedV1`.

### R41.8 Hairline background halo / knockout strokes on dense overlays
Owner: open · Status: todo · Was: typography & rendering micro-craft audit 2027-01-01 · Depends on: none · Gate: 1.x

- [ ] Pass resolved opaque plot background color (`Option<Rgba8>`, `None` on transparent exports) into `xy/fit_overlay.rs`, `column_grouped/summary_bars.rs`, and `column_grouped/items.rs`, emitting a subtle background-colored knockout stroke (`stroke_w + 1.5 pt`, round cap/join, clipped to plot rect) beneath fitted curves, summary crossbars, and median bars over dense scatter/beeswarm clouds under `UnifiedV1`.
- [ ] Suppress knockout halos automatically whenever the plot background is transparent (`alpha < 255`) so dark-slide exports never show white ghost outlines.

### R41.9 Dash-pattern phase and endpoint symmetry for reference lines and gridlines
Owner: open · Status: todo · Was: typography & rendering micro-craft audit 2027-01-01 · Depends on: none · Gate: 1.x

- [ ] Add `#[serde(default)] pub dash_offset_pt: f64` to `StrokePaint` (`crates/chart-core/src/scene.rs`) and thread it through SVG (`stroke-dashoffset`), PDF (`[...] phase d`, including quantized phase in `path_state.dash`), and Vello (`kurbo::Stroke::with_dashes`), documenting the GDI `ExtCreatePen` fallback in EMF.
- [ ] Center dash phase on straight reference lines, threshold lines, and gridlines (`xy/chrome.rs`, `scales/ticks.rs`) so dashes terminate symmetrically at axis spines without awkward 1 pt stubs.

---

## Performance and responsiveness micro-craft (R42)

Subtle, zero-UI-knob performance refinements that build on CurveBook's existing `Arc<UndoEntryInner>` deltas, `TrLoopScratch` solver buffers, `CB-1159` XY polyline decimator, and `PdfPathGraphicsState`/`PdfNum` PDF stream optimization (already shipped). Each item is self-contained, preserves exact numerical/export semantics, and targets instant responsiveness on large datasets (10k–100k points).

### Before 1.0 (obvious wins)

### R42.1 Subnormal and asymptotic early-outs across special functions (`crates/math`)
Owner: jsture · Status: done — #846 · Was: performance micro-craft audit 2027-01-01 · Depends on: none · Gate: before 1.0

- [x] Audit `crates/math/src/special/{bessel,erf,gamma,inc_beta,inc_gamma,hypergeom}` for extreme subnormal, near-zero, and large-argument series/continued-fraction cliffs (mirroring the `#818` `confluent_u(1e-308, ...)` fix) and add analytically justified early-outs with documented tolerances (`D1`).
- [x] Add bounded-latency regression tests exercising subnormal (`f64::MIN_POSITIVE`, `1e-308`), huge (`1e100`, `1e308`), and boundary inputs across all audited special functions without altering valid finite results.

### R42.2 Fast spatial hit-testing for dense scatter and beeswarm hover
Owner: jsture · Status: done — #845 · Was: performance micro-craft audit 2027-01-01 · Depends on: none · Gate: before 1.0

- [x] Replace the linear `O(N)` scan in `ChartScene::hit_test_point` (`crates/chart-core/src/scene.rs`) with a lazy compact spatial index (uniform grid or X-sorted binary search) for large point clouds (`plotted_points.len() >= 256`) so pointer hover over 50,000+ points completes in microseconds with identical tie-breaking semantics.
- [x] Keep `HoverMetaMode::Disabled` export compiles zero-overhead and add parity + 50k-point benchmark/regression tests.

### R42.3 Revision-gated `FigureCaptionFacts` and `FigureDescription` caching
Owner: open · Status: todo · Was: performance micro-craft audit 2027-01-01 · Depends on: none · Gate: before 1.0

- [ ] Cache resolved `FigureCaptionFacts` and `FigureDescription` keyed by source `DataSheet` / `ResultSheet` / `GraphSpec` revision (and scene/style fingerprint) across `crates/ui-egui/src/egui_shell/inspect_bridge/snapshot.rs` and `crates/engine/src/services/inspect.rs` so plain repaints, hover moves, and focus changes never recompute captions or AccessKit figure descriptions.
- [ ] Verify cache invalidation on data edits, analysis recomputes, and graph style/axis mutations with unit tests.

### R42.4 SVG `<defs>` marker symbols and grouped `<g>` paint styles
Owner: jsture · Status: done — #850 · Was: performance micro-craft audit 2027-01-01 · Depends on: none · Gate: before 1.0

- [x] Deduplicate repeated scatter/beeswarm marker shapes in `crates/svg/src/writer/` (mirroring `GlyphDefRegistry`) by emitting each canonical marker geometry once in `<defs>` and stamping `<use href="#m…" x="…" y="…"/>` inside a single styled `<g>` per shared paint state.
- [x] Verify 5–10× SVG size reduction on 10,000-point scatter plots and pixel-identical rasterization parity in SVG validation tests.

### R42.8 Automatic Grayscale and GrayscaleAlpha PNG encoding
Owner: jsture · Status: done — #848 · Was: export micro-craft audit 2027-01-01 · Depends on: none · Gate: before 1.0

- [x] Single-pass `(all_opaque, all_gray)` dispatch in `crates/render/src/png.rs` (`Grayscale`, `GrayscaleAlpha`, `Rgb`, `Rgba`) keeping `sRGB`/`pHYs` chunks intact with bit-exact RGBA roundtrip tests.

### R42.9 PDF Form XObjects for repeated markers and clean path graphics-state preservation
Owner: jsture · Status: done — #849 · Was: export micro-craft audit 2027-01-01 · Depends on: none · Gate: before 1.0

- [x] `/Subtype /Form` marker deduplication in `crates/pdf/src/writer/forms.rs` with miter-padded `/BBox`, clean unclipped/opaque/undashed path-state preservation across `Text`/`RasterImage`, and PDF/zlib buffer pre-sizing.

### 1.x

### R42.5 Scratch-buffer reuse in bootstrap loops and remaining solver outer loops
Owner: open · Status: todo · Was: performance micro-craft audit 2027-01-01 · Depends on: none · Gate: 1.x

- [ ] Hoist and reuse resample, sorted-copy, and quantile scratch buffers across the 10,000-draw inner loops in `crates/stats/src/bootstrap.rs` (percentile, BCa, and Harrell–Davis bootstrap CIs).
- [ ] Audit remaining outer-loop Jacobian/QR allocations in `crates/fit/src/solver/lm.rs` (complementing existing `TrLoopScratch` and `DeltaMeanSeScratch`) to eliminate per-iteration heap churn when fitting batch curves.

### R42.6 Frame-reused `ChartScene` and `Path2D` buffers during interactive drags
Owner: open · Status: todo · Was: performance micro-craft audit 2027-01-01 · Depends on: none · Gate: 1.x

- [ ] Add reusable `ChartScene` / `Path2D` buffer clearing and capacity retention across frames in `crates/chart-core` and `crates/render` during continuous inspector slider scrubs and axis-bound drags so interactive 120 Hz redraws avoid allocator jitter while preserving exact output equality with fresh compiles.

### R42.7 Preview-only sub-pixel LOD for dense scatter, area, and step series
Owner: open · Status: todo · Was: performance micro-craft audit 2027-01-01 · Depends on: none · Gate: 1.x

- [ ] Extend the existing `CB-1159` XY connecting-line decimator (`crates/chart-core/src/xy/series_paths.rs`) with explicit preview-only sub-pixel LOD for dense scatter clouds, area/band fills, and survival step polylines during desktop raster preview, while guaranteeing full exact coordinates for vector SVG/PDF export.

### R42.10 Faster profile-likelihood intervals in shared-parameter fits
Owner: open · Status: todo · Was: shared-fit timing review 2027-01-01 · Depends on: none (coordinate `lm.rs` edits with R42.5) · Gate: 1.x

Profile-likelihood intervals are on by default. When curves share a parameter, every interval endpoint refits all curves together through a dense QR, although each curve's own parameters affect only that curve. Fits of 16 or more curves become slow. Smaller fits are unaffected in practice.

| Fit size (4PL, 10 doses, shared `HillSlope`) | Profile intervals on | Profile intervals off |
|---|---|---|
| 8 curves | 0.16 s | not measured |
| 16 curves | 1.1 s | not measured |
| 32 curves | 7.8 s | 0.07 s |
| 48 curves | 30 s | not measured |
| 64 curves | over 45 s (stopped) | 0.18 s |
| 128 curves | over 45 s (stopped) | 0.98 s |

Single command-line runs of the installed `v0.5.0` on one Mac, including start-up. `lm.rs`, `profile.rs` and `qr.rs` are unchanged since that tag. In a 6 s sample of the 32-curve fit, about 87% of computing time was in Householder QR and its column norms.

- [ ] Reproduce the table on a release build of `main`. Count profile refits, LM iterations and factorizations per endpoint.
- [ ] Try the smaller fix first: fewer or cheaper refits per endpoint in `crates/fit/src/diagnostics.rs` and `crates/fit/src/solver/profile.rs`, with unchanged root tolerances and endpoint checks. Stop here if it meets the target below.
- [ ] Otherwise eliminate each curve's own parameters by QR and solve a reduced system for the shared ones, in both the undamped and damped steps of `LmSubproblemFactor`. Use orthogonal transformations, not normal equations. Cite a primary source for the block-angular method (`D1`).
- [ ] Keep the dense path for relational constraints, rank-deficient curves and any layout without separate per-curve parameters.
- [ ] Check estimates, standard errors, interval endpoints and open or unavailable bounds against the dense path and an independent shared-fit oracle. Cover active bounds, unequal curve sizes, weighting, Poisson and a curve that does not identify its own parameters. Existing tolerances stay as they are.
- [ ] Add a release-mode performance check. Proposed target: 32 curves in under 1 s, and 64 curves in no more than five times the 32-curve time.

**Out of scope:** changing the default interval method, switching to symmetric intervals above some curve count, and fits without shared parameters, which are already solved curve by curve.

---

## NIST DLMF Core Math Foundation (R43)

Builds a pure-Rust, OS-free `L0` special-function foundation in `crates/math` grounded in the NIST Digital Library of Mathematical Functions (`https://dlmf.nist.gov/`). Builds on `R42.1` (`#846`, done — DLMF subnormal and asymptotic early-outs across existing `crates/math/src/special/*` routines): `R43` adds new DLMF function families and cross-crate deduplication without duplicating `R42.1` early-outs on existing functions. Every item follows `D1` rigor (peer-reviewed / DLMF citations, degenerate edge-case coverage across `NaN`/`±Inf`/`-0.0`/subnormals/poles/near-overflow, `charge_math_work_step()` loop metering, `#![forbid(unsafe_code)]`, zero shipped panics, `1,200` LOC `src/` ceiling, and independent 120-dps `mpmath` oracles inside `crates/math/tests/math_suite/`). Non-blocking additive track post-`1.0`.

### R43.1 Shared double-double (`special::dd`), DLMF Ch. 5 gamma/polygamma, and cross-crate deduplication
Owner: open · Status: in progress — claimed: agent, 2027-01-01, branch feature/r43-1-dlmf-gamma-polygamma-dedup · Depends on: R42.1 (#846, done) · Gate: post-1.0 (non-blocking additive foundation)

- [ ] **Shared double-double arithmetic (`crates/math/src/special/dd.rs`):** Hoist compensated double-double arithmetic from `crates/math/src/special/hypergeom/dd.rs` into a shared `special::dd` module without regressing hypergeometric accuracy.
- [ ] **DLMF Ch. 5 gamma & polygamma (`crates/math/src/special/gamma.rs`):** Add `trigamma`, general `polygamma(n, x)`, `ln_gamma_sign`, `factorial`, and `pochhammer` citing `https://dlmf.nist.gov/5`, metered with `charge_math_work_step()` and verified against 120-dps `mpmath` oracles.
- [ ] **Cross-crate deduplication:** Replace local gamma/polygamma helpers in `crates/stats-regression/src/regression/negbin.rs`, `crates/fit-models/src/dsl/special.rs`, and `crates/transform-formula/src/builtins.rs` with calls to `curvebook_math::special`, keeping existing tests and numerical behavior green.

### R43.2 Lambert W function (`lambert_w0`, `lambert_wm1`, branch-offset helpers; DLMF §4.13)
Owner: open · Status: todo · Depends on: R43.1 · Gate: post-1.0 (non-blocking additive foundation)

- [ ] **Principal and lower branches (`crates/math/src/special/`):** Implement `lambert_w0` (`x >= -1/e`) and `lambert_wm1` (`-1/e <= x < 0`) plus branch-offset helpers around the `-1/e` branch point using `special::dd` compensation where cancellation occurs, citing `https://dlmf.nist.gov/4.13`.
- [ ] **Oracles & edge cases (`D1`):** Validate against 120-dps `mpmath` oracles across branch-point neighborhoods, subnormals, `-0.0`, large `x`, and out-of-domain inputs, with `charge_math_work_step()` budget tests.

### R43.3 Faddeeva `w(z)`, Voigt profile, Dawson's integral, `erfi`, and `erf_inv` (DLMF Ch. 7)
Owner: open · Status: in progress — claimed: agent, 2027-01-01, branch feature/r43-3-dlmf-faddeeva-voigt-dawson · Depends on: R42.1 (#846, done) · Gate: post-1.0 (non-blocking additive foundation)

- [ ] **Complex Faddeeva & real error-function family (`crates/math/src/special/`):** Implement Faddeeva `w(z)`, normalized Voigt profile, Dawson's integral `F(x)`, imaginary error function `erfi(x)`, and inverse error function `erf_inv(x)` citing `https://dlmf.nist.gov/7`, metered with `charge_math_work_step()`.
- [ ] **Oracles & edge cases (`D1`):** Validate against 120-dps `mpmath` oracles covering small/asymptotic regimes, narrow/broad Voigt limits (Gaussian and Lorentzian limits), `±1` poles of `erf_inv`, subnormals, `NaN`, and `±Inf`.

### R43.4 Exponential, logarithmic, and trigonometric integrals (DLMF Ch. 6 & §8.19)
Owner: open · Status: todo · Depends on: R43.1 · Gate: post-1.0 (non-blocking additive foundation)

- [ ] **Exponential & trigonometric integrals (`crates/math/src/special/`):** Implement `expint_e1`, `expint_e1_scaled`, `expint_ei`, `expint_en`, `expint_en_scaled`, `sine_integral` (`Si`), and `cosine_integral` (`Ci`) citing `https://dlmf.nist.gov/6` and `https://dlmf.nist.gov/8.19`, using `special::dd` where needed and metering iterative loops with `charge_math_work_step()`.
- [ ] **Oracles & edge cases (`D1`):** Validate against 120-dps `mpmath` oracles across small-`x` series, continued-fraction/asymptotic crossover regimes, high-order `E_n`, `x = 0` poles/limits, and near-overflow scaled regimes.

### R43.5 Real-order, exponentially scaled, and spherical Bessel functions + `bessel/` split (DLMF Ch. 10)
Owner: open · Status: in progress — claimed: agent, 2027-01-01, branch feature/r43-5-dlmf-real-scaled-spherical-bessel · Depends on: R42.1 (#846, done) · Gate: post-1.0 (non-blocking additive foundation)

- [ ] **Modular `bessel/` split & scaled integer Bessel (`crates/math/src/special/bessel/`):** Split `bessel.rs` into `mod.rs`, `integer.rs`, `real_order.rs`, `spherical.rs`, and `tests.rs` (keeping each `src/` file well below `1,200` LOC), preserving existing integer-order `bessel_{j,y,i,k}` bit-for-bit and adding `bessel_i_scaled` and `bessel_k_scaled`.
- [ ] **Real-order & spherical Bessel (`D1`):** Implement `bessel_{j,y,i,k}_nu`, `bessel_{i,k}_nu_scaled`, and `spherical_bessel_{j,y,i,k}` citing `https://dlmf.nist.gov/10`, metered with `charge_math_work_step()`, and validated against 120-dps `mpmath` oracles plus Wronskian and half-integer closed-form identities.

### R43.6 Classical orthogonal polynomials (DLMF Ch. 18) and `quad.rs` deduplication
Owner: open · Status: todo · Depends on: none · Gate: post-1.0 (non-blocking additive foundation)

- [ ] **Orthogonal polynomials (`crates/math/src/special/`):** Implement `legendre_p`, `legendre_p_and_deriv`, `chebyshev_t`, `chebyshev_u`, `clenshaw_chebyshev`, `laguerre_l`, `hermite_h`, and `hermite_he` citing `https://dlmf.nist.gov/18`, metered with `charge_math_work_step()` and verified against 120-dps `mpmath` oracles.
- [ ] **Quadrature deduplication (`crates/math/src/quad.rs`):** Route Legendre evaluation in `quad.rs` through `special::legendre_p_and_deriv` without regressing Gauss–Legendre node/weight accuracy or quadrature suites.

### R43.7 Cross-function DLMF identity suite, oracle consolidation, citation sweep, and docs
Owner: open · Status: todo · Depends on: R43.1, R43.2, R43.3, R43.4, R43.5, R43.6 · Gate: post-1.0 (non-blocking additive foundation)

- [ ] **Cross-function identity suite (`crates/math/tests/math_suite/d1_dlmf_identities.rs`):** Verify cross-family DLMF identities (reflection/duplication formulas, Wronskians, spherical-to-half-integer Bessel links, Faddeeva/Dawson/`erfc`/`erfi` relations, `E_n`/`Γ(1-n, x)` links, and orthogonal-polynomial recurrences) inside the canonical `math_suite` binary.
- [ ] **Oracle, citation & documentation consolidation:** Consolidate 120-dps `mpmath` oracle scripts, complete a canonical `https://dlmf.nist.gov/...` citation sweep (`cargo xtask citations`), and update [`docs/implementation/statistics-implementation.md`](implementation/statistics-implementation.md) to document the new `curvebook-math` special-function catalogue and tolerances.

### R43.8 Built-in scientific curve-fitting models powered by R43 DLMF primitives
Owner: open · Status: todo · Depends on: R43.2, R43.3 · Gate: post-1.0 (1.x-compatible additive models)

Adds built-in scientific curve-fitting models in `crates/fit-models` / `crates/fit` powered by `R43` `curvebook-math` primitives, with `1.x`-compatible additive schema registration (Equation DSL and Transform Formula DLMF exposure are already landed):

- [ ] **Voigt spectroscopy & chromatography peak (`voigt_profile`):** Add a built-in Voigt peak model backed by `curvebook_math::special::voigt_profile` (baseline, amplitude, center, Gaussian width $\sigma$, Lorentzian half-width $\gamma$, derived FWHM/area scalars, and data-driven initial-value heuristics).
- [ ] **Closed-form Schnell–Mendoza Michaelis–Menten progress curve (`lambert_w0`):** Add the exact closed-form substrate-depletion progress curve backed by `curvebook_math::special::lambert_w0` (Schnell & Mendoza 1997, *J. Theor. Biol.* 187:207–212), avoiding iterative ODE integration for single-substrate enzyme progress curves.
- [ ] **Independent `D1` fit oracles & `1.x`-compatible registration:** Validate best-fit parameters, SEs, and profile-likelihood CIs against independent pinned R/Python (`scipy.special` / `mpmath` + `scipy.optimize.curve_fit` / R `nls`) oracles, cover degenerate regimes (pure Gaussian/Lorentzian limits, zero-substrate/branch-point boundaries, `NaN`/`±Inf`), and register through canonical `1.x`-compatible additive model seams (`docs/extending.md`).

**Tier 2 deferred candidates (outside `R43`):** Airy functions (DLMF Ch. 9), Fresnel integrals (DLMF §7.2(iii)), Carlson and Legendre elliptic integrals (DLMF Ch. 19), and Riemann zeta and polylogarithm functions (DLMF Ch. 25). (Equation DSL and Transform Formula DLMF exposure are landed; built-in scientific curve-fitting models powered by `R43` primitives are tracked in `R43.8`.)

---

## Nonlinear regression diagnostics & kinetics (R44)

Nonlinear regression diagnostics, solver acceleration, and compartmental kinetics grounded in Bates & Watts (1988), *Nonlinear Regression Analysis and Its Applications* (Wiley). Builds on CurveBook's existing Moré trust-region LM solver (`crates/fit/src/solver/lm.rs`), profile-likelihood endpoint tracer (`crates/fit/src/diagnostics.rs`), and Hougaard skewness sweep (`crates/fit/src/diagnostics_hougaard.rs`) without duplicating already-shipped foundations or adding modal toggles (`DP2.5`, `U13`, `SP3.3`). Every numerical routine follows `D1` rigor (peer-reviewed citations, degenerate edge-case handling, `#![forbid(unsafe_code)]`, zero shipped panics, and independent pinned oracles).

### R44.1 Bates-Watts relative curvature measures (`c^iota` intrinsic & `c^theta` parameter-effects) and relative-offset orthogonality diagnostic
Owner: open · Status: in progress — claimed: agent, 2027-01-01, branch feature/r44-1-bates-watts-curvature · Was: Bates & Watts (1988) scoping audit 2027-01-01 · Depends on: none · Gate: additive (zero schema change)

- [ ] **Scale-safe thin-QR curvature & orthogonality (`crates/fit/src/diagnostics_curvature.rs`):** Compute Bates & Watts (1980, *JRSS-B* 42:1–25; 1988, Ch. 7 §7.2–7.3) RMS intrinsic curvature (`c^iota`, parameterization-invariant) and parameter-effects curvature (`c^theta`), critical guide `1 / (2 * sqrt(F_{p, df; alpha}))`, scaled ratios `c * sqrt(F)`, and the relative-offset orthogonality diagnostic (Bates & Watts 1988, §2.2.3). Share the existing `O(p^2)` scale-safe power-of-two finite-difference pass in `crates/fit/src/diagnostics_hougaard.rs` (zero extra model evaluations), using two-pass re-orthogonalization without allocating an `n × n` `Q_2` matrix and returning `None` cleanly on degenerate inputs (`p == 0`, `p > 10`, `df == 0`, `n <= p`, `exact_zero_var`, `RobustCauchy`, `PoissonDeviance`, `Ambiguous`, rank-deficient `R`, or non-finite inputs).
- [ ] **Additive result wiring & factual `SP3.3` reporting (`crates/fit/src/solver/`, `crates/fit/src/result/`):** Add optional `curvature` and `relative_offset_orthogonality` fields to `NonlinearFitResult` / `FittedDatasetResult` with zero `.curvebook` schema changes and zero dialog controls; emit diagnostic rows and scalar keys (`bates_watts_c_intrinsic`, `bates_watts_c_param_effects`, `relative_offset_orthogonality`) in the Goodness of Fit / Diagnostics tab, and surface a factual `SP3.3` checklist warning (`remediation: None`, no prescriptive switch wording) only when `c^iota * sqrt(F) > 0.5` or `c^theta * sqrt(F) > 0.5`.
- [ ] **Independent `D1` oracles (`crates/fit/tests/`):** Validate against an independent high-precision analytical `mpmath` oracle (cross-checked against R `MASS::rms.curv` where available) covering classic Bates & Watts benchmarks (`Puromycin`, `BOD`), 4PL linear `EC50` vs. `LogEC50` reparameterization invariance (`c^iota` unchanged, `c^theta` reduced per `SP6.1`), weighted `1/Y^2` fits, planar nonlinear models (`c^iota = 0`, `c^theta > 0`), extreme `1e±120` rescaling, and degenerate edge cases.

### R44.2 Profile-`t` curves and pairwise profile traces
Owner: open · Status: todo · Was: Bates & Watts (1988) scoping audit 2027-01-01 · Depends on: none (pairs with `R40.18`, `R38.23`) · Gate: 1.x

- [ ] **Retain profile-likelihood rays (`crates/fit/src/diagnostics.rs`):** Extend `trace_profile_endpoint` to retain bounded adaptive trace knots `(theta_k, tau, delta, tilde_theta_minus_k)` along each profiled ray instead of discarding intermediate solutions after finding CI endpoints (Bates & Watts 1988, Ch. 6 §6.1–6.1.3).
- [ ] **Profile-`t` & 2D Profile Trace diagnostics:** Emit structured Profile-`t` curves (`tau(theta_k)` vs. `theta_k`) and pairwise 2D Profile Trace curves (`tilde_theta_j(theta_k)` vs. `tilde_theta_k(theta_j)`) through canonical [`extending.md`](extending.md) result-tab and chart seams (pairing with `R40.18` and `R38.23`) to explain asymmetric/open intervals and curved parameter ridges (`SP6.3`, `SP6.8`), verified with `D1` oracles.

### R44.3 Conditional linearity / Variable Projection warm-start for separable built-in models
Owner: open · Status: todo · Was: Bates & Watts (1988) scoping audit 2027-01-01 · Depends on: none · Gate: 1.x

- [ ] **Separable linear-basis projection (`crates/fit`):** Add an internal linear-basis hook for separable built-in models (`f(x; alpha, beta) = sum_m alpha_m phi_m(x; beta)`, including multi-phase decay/association, 4PL/5PL plateaus, binding models, and Gaussian/Lorentzian sums) and run an exact QR linear projection warm-start (`alpha_0 = Phi(beta_0)^+ y`; Golub & Pereyra 1973; Bates & Watts 1988, §2.2.2) before Moré LM, falling back gracefully whenever linear parameters have active box or relational constraints and keeping final inference on the full `(alpha, beta)` parameter vector.
- [ ] **NIST StRD verification (`D1`):** Verify across NIST StRD `Start 1` and `Start 2` nonlinear regression benchmarks that warm-starting preserves or improves convergence and iteration counts with zero accuracy regressions, zero UI controls, and zero `.curvebook` schema changes.

### R44.4 Built-in 1- and 2-compartment pharmacokinetic models and coupled ODE Jacobian sensitivities
Owner: open · Status: todo · Was: Bates & Watts (1988) scoping audit 2027-01-01 · Depends on: none · Gate: 1.x

- [ ] **Built-in compartmental PK models (`crates/fit-models/src/library/`):** Add 1-compartment oral first-order absorption (`pk_one_comp_oral`; Bates & Watts 1988, Ch. 5 & Appendix A1.3) and 2-compartment IV bolus (`pk_two_comp_iv_bolus`; Ch. 5 & Appendix A1.4) with log-scale rate parameterizations (`SP6.1`), analytical gradients, data-driven initial values, and `D1` oracles.
- [ ] **Coupled multi-state ODEs & forward sensitivities (`crates/fit-models/src/dsl/ode.rs`):** Follow up with bounded coupled multi-state ODE systems and forward sensitivity equations for smooth Jacobian evaluation in the equation DSL, preserving strict parser/solver work budgets ([`pitfalls.md` #12](pitfalls.md#12-unbounded-parser-solver-and-control-plane-budgets-and-shutdown-reply-races)) and `D1` oracle verification.

---

## Post-Beta & deferred backlog

### R12.21 Refresh and tightly connect Examples, Tutorials, and References
Owner: open · Status: todo · Was: docs & onboarding review 2026-12-31 · Depends on: none · Gate: none (independent of 1.0)

Bring CurveBook's built-in examples, tutorials, workflow how-tos, and reference manual up to date with the current app, sharpen their prose and visual polish, and wire them into one cohesive, naturally connected learning path following [`documentation-design.md`](documentation-design.md) (`W1`–`W12`, `T1`–`T11`, `P1`–`P12`). Tracked independently of the `1.0.0` release gate so documentation and example quality can iterate without blocking or waiting on `1.0`.

- [ ] **Audit and refresh built-in Examples (`crates/engine/src/examples.rs`, `examples/*.curvebook`):** Review every built-in `StarterData` / `CompleteProject` example and committed `.curvebook` sample against current statistical defaults, figure styling, and desktop UX; retire or update stale figures, labels, and layouts so opening any example showcases CurveBook at its best.
- [ ] **Sharpen Tutorials and Workflow guides (`docs/tutorials.html`, `docs/reference/desktop-gui.md`, `docs/reference/workflows/*.md`):** Tighten copy for crispness (`W1`–`W3`), update outdated UI labels, defaults, expected numbers (`T5`), and full-window screenshots (`W12`, `T8`), and ensure every GUI step maps to a verified `WorkflowRun` path (`T10`) and matches its paired built-in example.
- [ ] **Update and tighten Reference & Explanation pages (`docs/reference/*.md`, `docs/reference/analyses/*.md`, `docs/reference/automation/*.md`):** Audit reference pages for drift against current analyses, options, defaults (`P12`), and CLI/MCP surfaces; trim redundant or stale prose while keeping Diátaxis boundaries clean (`P1`–`P5`).
- [ ] **Tightly and naturally connect Examples ↔ Tutorials ↔ References:** Establish consistent bidirectional handoffs across the entire surface — built-in examples point naturally to their matching tutorial/workflow, tutorials link at the moment of need (`T7`, `T9`) to the exact reference and explanation pages that unpack each method or option, and reference pages link back to concrete worked examples and tutorials where a reader benefits from seeing a feature in action.
- [ ] **Verify gates:** Pass `cargo xtask docs-site --check`, `cargo xtask brands`, `cargo xtask screenshots --check`, and `manual_menu_paths` with zero broken links, anchors, or stale menu paths.

### R17.8 Import OpenReadout plate reads with well provenance
Owner: open · Status: todo · Depends on: `R17.7` (done) · Gate: none (post-Beta) · Schema: 1.x Train 2

Start with a single selected endpoint read from a 96- or 384-well plate. OpenReadout decodes the instrument export offline. CurveBook reviews the layout, imports the measurements, and owns the downstream analyses and figures. Each imported sheet represents one plate and read, and each measured cell can be traced to its well after reopening the project.

- [ ] **Pin the handoff.** Verify versioned JSON from OpenReadout's [`info`](https://openreadout.github.io/openreadout/reference/commands/info.html) and [`table`](https://openreadout.github.io/openreadout/reference/commands/table.html) on two export families (one 96-well, one 384-well). Specify the supported envelope version, source fingerprint, plate/table and read selectors, geometry, well ID, raw value, units, optional layout labels, and warnings. Check reported row counts against the fetched rows so truncation cannot look like missing wells. Pass saved JSON into CurveBook and acquire any missing metadata explicitly at export or import.
- [ ] **Map and preview.** Match by canonical well ID (`A1` → `A01`) within the selected plate/read. Preview the geometry, channel or wavelength, units, populated wells, and warnings. Enter or confirm geometry when the export is ambiguous. Reuse `.cbplate` for a reviewed layout with roles, groups, concentrations, and replicates. Show embedded labels alongside the chosen layout and surface conflicts for review. Keep missing or unreadable values empty, preserve measured zeroes, and reject duplicate or out-of-range wells and unsupported schema versions.
- [ ] **Import through the engine.** Reuse the mapping behind `table.importPlateMap` for headless and desktop use. Make confirmation one undoable operation. Preserve raw values and use CurveBook's existing analyses for blank correction or aggregation when chosen. Reuse `PlateCellOrigin` for cell-to-well mapping and persist a sheet-level import record with the source label and fingerprint, OpenReadout tool/schema versions, plate/read selection, units, applied layout, and warnings. Show plate/read alongside the existing **Source well** tooltip. Follow the [format migration and schema rules](file-formats.md#3-adding-a-versionstep-migration--updating-schemas) for any new persisted fields.
- [ ] **Prove the round trip.** With synthetic JSON fixtures derived from the public contract, verify exact values and source wells for shuffled, sparse 96- and 384-well reads, including the same well ID on different plates or reads. Check rejection before mutation, undo/redo, sorting, stale-origin removal after editing a value, and `.curvebook` save/reopen. Run a headless and a five-stage desktop workflow using the same expected mapping. Smoke-test the two real export families locally and record OpenReadout versions and any fields lost in transit.

Kinetic and spectral reads can follow once the endpoint path is verified. Extend provenance to identify the acquisition point or explicitly selected reduction window before mapping those reads.

### R30.9 macOS Finder open-file delegate binding (blocked upstream)
Owner: open · Status: blocked · Was: code audit 2026-12-04 (`CB-183`, sole remaining open finding when `docs/audit/` was retired 2026-12-08) · Depends on: safe `NSApplicationDelegate` hook in `winit` / `eframe` · Gate: none (post-Beta)

The safe startup file queue, URL parser, and warm-launch routing seam landed in `R30.4` (`apps/curvebook/src/os_open_file.rs`), but actual macOS Finder double-click / Open With events (`application:openFile:` / `openURLs:`) cannot be bound via a custom `NSApplicationDelegate` while `#![forbid(unsafe_code)]` is enforced and `winit 0.30.13` / `eframe 0.38` expose no safe delegate hook. See [`desktop-and-interop-notes.md` §1](implementation/desktop-and-interop-notes.md#1-macos-finder-open-file-dock-quit-and-native-window-menu) for a candidate safe `NSAppleEventManager` path (`fmv-macos-events`, `MIT OR Apache-2.0`, pending licence/source audit) alongside Dock Quit activation and `set_as_windows_menu_for_nsapp()` + main-thread AppKit menu verification.

- [ ] Bind native macOS open-document events (`kAEOpenDocuments` via an audited safe `NSAppleEventManager` crate, or `application:openFile:` / `openURLs:` once upstream `winit` / `eframe` exposes a safe hook) to the existing `R30.4` intake queue, register the macOS `Window` submenu via `set_as_windows_menu_for_nsapp()`, and verify cold-launch and warm-launch Finder double-click on a signed macOS bundle.

### R10.65 GUI polish backlog from the screenshot loop
Owner: maintainers · Status: done — #378, #392–#396, #503, #504, #513, #515, #603, #718, #719, #721 · Was: GUI polish loop 2026-12-05; Design Philosophy pass 2026-12-13–15 · Depends on: none · Gate: none (post-Beta)

All screenshot-loop and Design Philosophy polish items landed (final 14 items in #718, #719, and #721); the working `docs/gui-polish-inbox.md` backlog is retired and preserved in git history.

### R36.16 Show what Undo and Redo changed
Owner: open · Status: todo · Depends on: R36.12 (done) · Gate: post-1.0 (non-blocking)

A scientist edits a value, moves to another cell and presses Undo. They should be able to identify the restored value without losing their place. Start with one visible data cell and one short, localized status message such as “Undid edit to B12”. Redo should identify the same cell. The cue must never imply that linked analyses have finished recalculating.

#### First implementation

- [ ] **Identify the completed action.** Trace menu, shortcut (including alternate Redo), palette and existing Undo affordances through the UI command paths in [app_commands.rs](../crates/ui-egui/src/app_commands.rs). After pending edits have been resolved, capture the relevant `Session::undo_metadata()` or `redo_metadata()` immediately before the history operation. Publish feedback once, only after a successful mutation and any enclosing group commits. Keep editor-local undo, cancelled drafts, empty history, errors and rollbacks silent.
- [ ] **Resolve one trustworthy target.** Start with the [single-cell delta](../crates/engine/src/undo.rs) for `table.setCell`. Verify sheet ID, row, column and subcolumn against the resulting table. Use the grid's own mapping for displayed addresses, including replicate subcolumns. Grouped edits can inherit a leading command and merge bounded, independently deduplicated target lists. Never infer a unique delta from list lengths, zip sheets to objects or report a count from those lists. If the UI cannot distinguish a delta from a group, add a read-only typed engine accessor for the actual history payload. Keep execution through the existing engine commands.
- [ ] **Preserve context.** Paint only in the focused pane when the verified cell is visible. For a known off-screen target, give the sheet and address in the status area. For ambiguous, removed or grouped targets, use a localized action summary without guessing an address. Never change selection, focus, scroll position or active sheet to show feedback. Avoid a second notice when the invoking control already confirms the same action.
- [ ] **Keep the cue transient.** Use an accent outline and subtle tint behind legible text, preserving focus, selection, exclusion and Find marks. Show immediately, hold for a proposed 500 ms, then fade within the [motion limit](design-language.md#9-motion) of 150 ms. Under Reduce Motion hold the same static indication and clear it instantly. Expose the message through AccessKit once, independently of paint timing. Give the text the usual status-message lifetime.
- [ ] **Bound the work.** Keep one transient cue per window. Replace it on rapid Undo/Redo and clear it on unrelated mutations, pane or sheet changes and project reset. Schedule a wake-up at the end of the hold, repaint only during the fade and stop on expiry. Avoid full-table scans and document clones. Keep overlays out of project files, undo history, recovery journals, chart scenes and exports.

#### Evidence before landing the implementation

| Exercise | Required result |
|---|---|
| Edit a replicate, move selection, undo by keyboard and redo from the menu | The right subcolumn changes, the address matches the visible cue, and focus and selection stay put. Compare values and history depth with a fresh engine session. |
| Undo a paste, a multi-sheet group or a change outside the viewport | No guessed target, false count, forced navigation or stale highlight. Include a group with repeated edits to one coordinate. |
| Cancel an inline edit, fail a command, repeat Undo/Redo rapidly, then reopen a different project with the same sheet ID | Only committed operations produce feedback. The newest cue wins and none leaks into the reopened project. |
| Inspect at onset, hold, fade and expiry with controlled time | Verify normal and reduced motion, light and dark themes, keyboard focus, a long translation and no idle repaint loop. Pair any screenshot with same-state AccessKit inspection under [I9.1](interface-design.md#91-known-accessibility-failure-modes). |

Extend an existing [five-stage workflow](extending.md#writing-a-workflow-test) through rendered controls and add focused tests for timing and ambiguous history entries. Compare the prototype with status text alone on a dense table. Keep the visual cue only if reviewers can locate the changed cell more easily without confusing it with selection.

#### Follow-ups to evaluate separately

1. Reuse the cue for explicit Find jumps and linked-sheet navigation while preserving existing persistent match highlighting. Give exclusion and restoration feedback only when the affected observations are known. Require stable source identities before cross-highlighting graphs and grids.
2. Audit remaining dialog friction, lost navigation state and UI-thread stalls. Reuse the existing [200 ms busy-card delay](../apps/curvebook/src/gui_window/background_task.rs) and cancellation policy. Review file exports separately because cancellation must preserve atomic writes.
3. Prototype a 120–150 ms viewport-only Fit or reveal transition on dense layouts if orientation remains a problem. Direct input interrupts immediately. Keep wheel zoom, panning and panel toggles instant. Never animate between scientific values, fitted curves or axis results.

### R36.17 OS System dark/light theme following (macOS, Windows, and Linux freedesktop portal)
Owner: open · Status: todo · Was: desktop & interop review 2026-12-30 ([`desktop-and-interop-notes.md` §2.3](implementation/desktop-and-interop-notes.md#23-linux-os-darklight-theme-following-system-mode-and-gnome-wayland-chrome)) · Depends on: none · Gate: post-1.0 (non-blocking)

Let desktop users follow the host operating system's light/dark appearance automatically via a `System` preference while keeping all rendering, token derivation, and contrast checks operating on resolved polarity (`UiThemeMode::Light | Dark | HighContrast`).

- [ ] **`System` theme preference across settings, UI, i18n, and CLI:** Add a `System` theme preference across `preferences.json`, the **Preferences** modal (`crates/ui-egui/src/egui_shell/app_modals/preferences.rs`), `crates/i18n`, and CLI `--theme`, while keeping `UiThemeMode` strictly as the resolved polarity (`Light | Dark | HighContrast`).
- [ ] **macOS & Windows following:** Resolve `System` against the host appearance via `egui` / `winit` system-theme state and update live when the OS switches between light and dark mode.
- [ ] **Linux freedesktop portal following (`zbus`):** Reuse `zbus` (already in `crates/ui-os/Cargo.toml` on Linux) on a non-blocking background thread to read `org.freedesktop.portal.Settings` — querying the standard XDG `org.freedesktop.appearance` / `color-scheme` (`u32`: `1` = prefer dark, `2` = prefer light, `0` = no preference) with GNOME `org.gnome.desktop.interface` / `color-scheme` string fallback — and subscribe to `SettingChanged` signals (with bounded per-call timeouts and reconnect/fallback on bus errors) to notify the UI on live OS theme changes.
- [ ] **Verification:** Cover `preferences.json` / CLI `--theme` parsing and resolution to `UiThemeMode`, XDG `u32` + GNOME string payload decoding, and non-blocking desktop UI switching.

### R31.9 Contextual `Text` toolbar, scientific text formatting & toolbar/spec sync
Owner: open · Status: todo · Was: desktop shell sanity check 2026-12-11 · Depends on: none · Gate: post-Beta (non-blocking) · Schema: 1.x Train 1

Keep the Graph/Layout toolbar uncluttered when no text object is selected, unlock scientific text-formatting controls (`x²`, `x₂`, Greek/scientific symbols) without adding idle width, restore clear `Import` / `Export` group labels on data tables, and sync the tracked layout spec with the current shell.

- [ ] **Contextual `Text` group collapse (`crates/ui-egui`):** When no text annotation or editable title is selected on a `GraphSheet` or `LayoutSheet`, collapse the `Text` toolbar group into a single compact `Text ▾` button (~44 pt) instead of six grayed-out buttons; expand automatically to the full formatting group whenever a text object is selected or edited. Preserve deterministic narrow-viewport overflow and zero `Role::ScrollBar` / chrome overlaps down to `640 × 420 pt`.
- [ ] **Superscript, subscript & scientific symbol picker (`crates/doc`, `crates/engine`, `crates/render`, `crates/ui-egui`):** Add headless-backed superscript (`x²`) and subscript (`x₂`) formatting controls to the expanded `Text` group (updating `UI_COMMANDS` in `crates/ui-nav` and regenerating `docs/commands.md`) and a compact Greek/scientific symbol popover (`μ`, `α`, `β`, `γ`, `Δ`, `±`, `°`, `≤`, `≥`, `×`, `χ`, `²`, `³`) in the `Write` group for inserting into active labels/annotations, verified in both on-screen and exported SVG/PDF text output.
- [ ] **Split `Transfer` back into `Import` and `Export` (`crates/ui-egui`):** Replace the hardcoded English `"Transfer"` toolbar group on structured and multiple-variable `DataSheet`s with separate localized `Import` and `Export` captioned groups (`menu.file.import`, `menu.file.export`, matching §15.1a and `gui-layout-spec.md`). Keep `Print` inside the 2×2 `Export` block on `GraphSheet`/`LayoutSheet`, and keep `Home` + `Pane`.
- [x] **Expanded `Family` pane by default (`crates/ui-egui`):** Default `family_open = true` on new/loaded projects so the connected lineage (`Data → Analysis → Graph → Layout`) is visible at the bottom of the leading dock without requiring discovery, while respecting user collapse state and narrow-height floors (`>= 420 pt`) *(landed in PR #515)*.
- [ ] **`Arrange` group on `GraphSheet` (`crates/doc`, `crates/engine`, `crates/ui-egui`):** Add headless-backed annotation alignment and stacking-order commands (`Bring to Front`, `Bring Forward`, `Send Backward`, `Send to Back`, and horizontal/vertical alignment for graph text boxes, shapes, and callouts) and surface the `Arrange` toolbar group on `GraphSheet` (updating `UI_COMMANDS` in `crates/ui-nav` and regenerating `docs/commands.md`).
- [ ] **Sync tracked specs & reference screenshots:** Update `docs/implementation/gui-layout-spec.md` (§3.1, §3.2, §4.2, §7) to reflect the current `Edit`/`Change` menu placement, `Export`+`Print` grouping, contextual `Text` group, Graph `Arrange`, expanded `Family` default, and simplified `#324` status footer; refresh `docs/images/reference-workspace-*.png` via `cargo xtask screenshots` and verify with `cargo xtask ci quick` and `ui_inspect` / `ui_screenshot`.

### R26.12 Exclusion sensitivity comparison (manual exclusions)
Owner: open · Status: todo · Depends on: R38.3, R39.27 · Gate: 1.x · Owns: SC-B1.1, CE-B22

- [ ] Use a single read-only comparison worker for the framework and its first manual-exclusion consumer. Preserve the active ROUT rule and label that fact. Leave SPD4 parked.

Keep the all-data result one click away and factually reported whenever manually excluded cells fall inside an analysis's scope (`SP5.4`), holding the model, weighting, and target estimand fixed. ROUT outlier elimination (`SPD4`) remains tracked separately under [Parked](#parked); automatic parametric↔rank and error-model *P*-value comparisons are dropped (`SP3.2`, `SPA12`).

- [ ] **Scope & `ResultStatus` contract:** Add a read-only (`Effects::IDEMPOTENT`), cancellable engine command that restores manually excluded cells in the analyzed scope of the direct source `DataSheet` (`source_sheet_id` resolving to a `DataSheet`) and re-evaluates the identical `AnalysisSpec`:
  - `UpToDate`: compare stored baseline against the in-memory un-excluded rerun.
  - `Dirty`: evaluate both baseline and un-excluded arms in memory on the current `DataSheet` so both arms share one snapshot.
  - `FrozenStale`, `Imported`, `ImportedStale`, `Failed`: refuse with a typed reason (never compare a frozen or imported snapshot against edited source data).
  - **Chained analyses** (source is a transform or cleaned-data `ResultSheet`): explicitly unsupported rather than labelling a downstream rerun "All data" while upstream exclusions remain dropped.
  - **Nonlinear fits with active ROUT elimination** (`effective_outlier_handling() == OutlierHandling::Eliminate`): restoring manual exclusions while ROUT remains active lets ROUT flag a different point set; label that branch *"Manual exclusions restored (ROUT elimination still active)"* rather than *"All data"*.
- [ ] **Supported analyses & transient typed headline:** Define a non-persisted (`#[serde(skip)]`, zero `.curvebook` schema change) typed headline summary emitted by `curvebook-stats` and `curvebook-fit` (no English `ResultTab` string scraping), with `SP1.6` uncertainty-driven rounding:

  | Analysis family | Headline estimate & CI | Scope note |
  |---|---|---|
  | Two-group & paired (Welch/Student/Lognormal/Yuen *t*, Paired/Ratio/Paired Yuen *t*, Mann–Whitney, Brunner–Munzel, Wilcoxon signed-rank, Sign test) | Primary contrast/shift/ratio + CI (with Wilcoxon symmetry assumption noted) | Single contrast |
  | One-sample (*t*, ratio *t*, Wilcoxon) | Discrepancy / GM ratio / HL pseudomedian + CI per analyzed column | Per-column; name raw vs. adjusted *P* when multi-column |
  | One-way & RM ANOVA (Welch, Ordinary, Lognormal, RM, Kruskal–Wallis, Friedman, Trimmed) | Omnibus statistic + effect size (with explicit subscript/CI where available); no single-pair cherry-picking | Multi-group family |
  | Simple linear regression | Slope + CI (and Y-intercept + CI) | Per dataset |
  | Nonlinear regression (fitted, non-`plot_function_only`) | All free fitted parameters + CIs (omitting invalid CIs when ambiguous/robust) + `Sy.x` / `RSDR` | Per dataset |
  | Descriptive stats, Contingency, Survival/Cox, Factorial/Nested ANOVA, ANCOVA, Multivariate/PCA/Clustering, ROC, Bland–Altman, Transforms, Power, Monte Carlo | **Not supported** | Return typed unsupported reason |

- [ ] **Non-blocking Methods Report prose (`SP5.4`, `SP3.2`, `SP7.2`):** Extend `methods-report` to accept an optional precomputed exclusion-sensitivity delta so `ResultsInterpret` never triggers synchronous refits or profile-likelihood CI solves on the UI draw thread. Compute the delta on a cancellable background worker (`I8.2`) cached by `(result_sheet_id, mutation_seq)` for the **Interpret** panel (and synchronously only in explicit headless/CLI/MCP report generation). Emit one plain-language sentence across `PlainText`, `Markdown`, and `LaTeX` reporting both estimates and both CIs (`SP1.6`), noting that data-dependent exclusions remain post-selection (`SP3.2`), never calling results "unchanged" (`SP7.2`), and passing branch failures through humanized three-part wording (`I7.1`) so raw internal identifiers never leak into manuscript prose.
- [ ] **Discoverable, quiet desktop UX (`I4.7`, `I7.1`):** Keep **Analyze › Compare with All Data** permanently visible in menus and the Command Palette (disabled with a stated reason when no manual in-scope exclusions exist or the analysis is unsupported, per `I4.7`). Upgrade the currently hover-only `Excluded source cells: N` pill (or add a contextual link inside **Interpret**) to open the read-only comparison panel in one click when manual exclusions are present. Preserve the intact baseline alongside a localized three-part failure message (`I7.1`) when restoring points triggers zero variance, domain violations, or solver failure.
- [ ] **Verification:** Headless engine tests covering manual exclusions across every supported family, `Dirty`/`FrozenStale`/`Imported`/`Failed` status guards, chained-analysis refusal, active-ROUT labelling, multi-column one-sample, multi-dataset nonlinear, and partial failures; `methods-report` golden tests across all 3 formats; and desktop `WorkflowRun` + AccessKit + cross-locale (`en` vs. `de`) tests confirming non-blocking UI behavior.

### R26.17 Two-stage comparison of independent-experiment curves
Owner: open · Status: deferred · Was: statistical-philosophy curve-comparison review 2026-12-11 (rescoped to slimmer two-stage extraction design 2026-12-28) · Depends on: none · Gate: deferred (post-Beta) · Schema: 1.x Train 2

Support the standard bench workflow of running *n* = 3–4 independent dose–response experiments per condition without pooling raw points across experiments (pseudoreplication, `SPA6`; Lazic et al., 2018) and without building a separate Stage 2 pooling engine or NLME solver.

- [ ] **One XY sheet per run (initial scope) & `ResultSheet::analyzable_data` output:** Start with one XY `DataSheet` per independent run (fitting the chosen curve model per run/condition) and emit a `ResultSheet::analyzable_data` table of extracted per-run parameters (e.g. `LogEC50`, `Emax`, `HillSlope`) — modeled on CurveBook's per-subject AUC extraction (`#664`) — so each independent experiment is *n* = 1 unit (`SP3.1`, `SP6.1`).
- [ ] **Feed existing Stage 2 analyses:** Chain the extracted `ResultSheet::analyzable_data` table directly into CurveBook's existing lognormal, ratio-paired, repeated-measures, and run-blocked (`R33.18`) tests rather than duplicating pooling statistics—reporting geometric means and fold-change ratios with back-transformed asymmetric CIs for log-scale potency parameters (`SP6.1`; Christopoulos, 1998) and preserving the small-*n* details-drawer note at *n* ≤ 5 (`SP7.5`).
- [ ] **Include/exclude run screening on the `ResultSheet`:** Render the screening table directly on the extraction `ResultSheet`—one row per run and condition with tested concentrations, parameter estimate and CI where available, fit status, and (for potency) the estimate/interval against the tested concentration range so extrapolation is visible, keeping failed, `Ambiguous`, and excluded fits visible (`SP6.3`, `SPA24`; [Jiang & Kopp-Schneider, 2015, Fig. 6](statistical-philosophy-sources.md#jiang-and-kopp-schneider-2015-averaging-ec50-across-experiments)). Let the scientist toggle per-run inclusion with recorded reasons on the `ResultSheet` (`SP5.1`, `SP5.2`).
- [ ] **Post-selection labelling & unselected summary (`SP3.2`):** Whenever runs are excluded using observed fit results or diagnostics, label the filtered downstream summary and methods report as post-selection (`SP3.2`), report contributing independent *n* and per-run exclusion reasons, and keep the unselected (all-eligible-runs) summary one choice away.
- [ ] **Verification & wiring:** Add headless engine round-trip tests covering one-XY-sheet-per-run extraction, `analyzable_data` chaining into existing lognormal/ratio-paired/RM/run-blocked tests, ambiguous/failed runs, and `SP3.2` post-selection labelling + unselected summary; verify in the GUI that the `ResultSheet` screening table retains flagged/excluded runs and updates downstream analyses reactively. Register through the [`extending.md`](extending.md) seams.

### R26.18 GPCR ligand-bias workflow (IUPHAR Review 32)
Owner: open · Status: todo · Was: pharmacology triage of Kolb et al. (2022) & Kenakin et al. (2012), 2026-12-11 · Depends on: R39.35 · Gate: post-Beta (non-blocking) · Schema: 1.x Train 2

Provide an end-to-end GPCR biased-signalling workflow following the NC-IUPHAR / COST ERNEST consensus guidelines (Kolb et al., 2022, *British Journal of Pharmacology* 179(14), 3651–3674, doi:10.1111/bph.15811) and the Black–Leff transduction-coefficient framework (Kenakin, Watson, Muniz-Medina, Christopoulos & Novick, 2012, *ACS Chemical Neuroscience* 3, 193–203, doi:10.1021/cn200111m), building on CurveBook's existing Black–Leff operational models (`operational_model_agonist`, `operational_model_depletion_log` in `crates/fit-models/src/library/pharma/`) and reusing the `R39.35` joint contrast, profile-likelihood/Fieller ratio-CI, and slope/asymptote diagnostic seam in `crates/fit/src/solver/contrasts/` so within-pathway $\Delta\log R$ / $\Delta\log(E_{\max}/\text{EC}_{50})$ inference is not duplicated. Ship as a dedicated GPCR pharmacology analysis rather than extra toggles on generic 4PL/5PL dialogs.

- [ ] **Direct transduction-coefficient parameterization & `E_m` identifiability:** Add a numerically stable `log R = log(τ / K_A)` reparameterization of the Black–Leff operational model (Kolb et al., §6.2.1b; Kenakin et al., 2012, Appendix 1 Eq. A2, p. 201) that defaults to **fixing or globally sharing system maximum `E_m`** (e.g. from a known maximal stimulant or shared full-agonist plateau) and flags free-`E_m` fits as nearly unidentifiable/skewed (Kenakin et al., 2012, p. 201), eliminating full-agonist non-identifiability (no arbitrary `K_A = 100 × EC50` workaround) and yielding direct profile-likelihood CIs on `log(τ / K_A)` (`SP6.1`, `SP6.8`).
- [ ] **Error-propagated bias-factor table & multi-run pooling:** Compute both the minimal model `ΔΔlog(Emax / EC50)` (Kolb et al., §6.2.1a; Ehlert, 2008) and the receptor-density-invariant operational-model `ΔΔlog(τ / K_A)` (Kolb et al., §6.2.1b; Kenakin et al., 2012, Figs. 2–3), plus the back-transformed bias factor `10^(ΔΔlog)` with propagated 95 % CIs relative to a user-chosen reference ligand (supporting an optional separate `Emax` reference ligand, Kolb et al., §3.1.2d). When pooling `log(τ / K_A)` across replicate plates/runs (Kenakin et al., 2012, Appendix 2 Eq. A3–A9, p. 202; pairs with `R26.17`), support plate blocking when plate effects are present (`SP3.1`, decision 13) and Welch/Satterthwaite degrees of freedom when variances differ (`SP4`). Automatically flag Hill slopes departing from 1 on `ΔΔlog(Emax / EC50)` (§6.2.1a) and flag low-efficacy / `Ambiguous` weak partial agonists where high `R²` masks unstable parameter SEs (Kolb et al., §7.1, p. 3664, `SP6.3`).
- [ ] **Bias plots & CI visualisations:** Add a companion qualitative equimolar **Bias Plot** of Pathway 2 (%) vs. Pathway 1 (%) at matched concentrations for each ligand with the reference curve as visual benchmark (Kolb et al., Fig. 2, p. 3657; Kenakin et al., 2012, Fig. 8, p. 198, noting best readability within ~10–100× bias), plus a `Δlog(τ / K_A)` and `ΔΔlog(τ / K_A)` 95 % CI summary plot (Kenakin et al., 2012, Fig. 7, p. 198).
- [ ] **IUPHAR-aligned methods-report block:** Record the bias classification (`benchmark-bias`, `pathway-bias`, `physiology-bias`, `pathway-preference`, or `modality bias`; Kolb et al., §3.1 Table 1), reference ligand(s), how `E_m` was fixed or shared, and a structured summary table of `Emax`, `EC50` (`pEC50`), Hill slopes, and `log(τ / K_A)` with CIs (Kolb et al., §6.2.2, §8.1.2 Table 3).
- [ ] **Oracles (`D1`) & wiring:** Reproduce both the Kolb et al. Box 1 worked example (p. 3664: five κ-opioid ligands — Salvinorin A reference, GR 89696, ICI 199,441, RB 48, RB 64 — across G protein and Arrestin pathways, bias factors 1.0, 3.6, 3.2, 26, 72) and the Kenakin et al. (2012) Table 3 CCR5 IP1 vs. internalization example (p. 197: CCL3 reference, CCL4 7.8×, CCL5 21×, CCL3L1 23.7× with 95 % CIs), plus an independent `scipy` oracle for direct `log(τ / K_A)` operational fits and error propagation; test edge cases (free vs. fixed `E_m`, weak partial agonist with flat curve, non-unit Hill slope, missing/unmatched concentrations on bias plot, `NaN`/`±Inf`); register through [`extending.md`](extending.md) seams.

### R26.20 Extended bioassay potency ratios, TOST parallelism, and hormetic families (1.x)
Owner: open · Status: todo · Depends on: R39.35, R38.38 · Gate: post-1.0 (non-blocking)

- [ ] **General $\text{ED}_p$ effective doses & pairwise $\text{ED}_p$ ratios:** Generalize potency estimation and ratios beyond $\text{EC}_{50}$/$\text{IC}_{50}$ to arbitrary effective-dose levels (`ED10`, `ED20`, `ED50`, `ED80`, `ED90` / `IC10`, `IC50`, `IC90`), explicitly distinguishing **relative** effective doses (percentage between fitted `Bottom` and `Top`) from **absolute** effective doses (at a fixed response value), with proper delta-method, Fieller, and profile-likelihood CIs plus pairwise $\text{ED}_p$ ratios across `ED10`–`ED90` when curves are non-parallel (`D1` validated against R `drc::ED` / `drc::EDcomp`).
- [ ] **USP `<1034>` equivalence-based parallelism (TOST):** Add two one-sided equivalence tests (TOST) on slope and asymptote ratios/differences with user-specified equivalence margins following USP `<1034>` bioassay guidance, complementing the `R39.35` difference-based parallelism *F*-test without conflating failure-to-reject with proven parallelism.
- [ ] **Linked potency-ratio forest plot:** Add a live-linked forest/ratio-CI companion graph showing pairwise relative potency ratios and confidence intervals relative to the reference curve on a log-ratio axis with the unity line (`1.0`), reusing `R38.38` contrast-family visuals.
- [ ] **Asymmetric & hormetic dose–response families & lack-of-fit comparison (`drc::mselect`):** Extend the built-in pharmacology/bioassay library (`crates/fit-models/src/library/pharma/`) with Weibull Type I/II (asymmetric inflection curves) and Brain–Cousens / Cedergreen–Ritz–Streibig hormesis models with analytical gradients, data-driven initial values, and `D1` oracles, paired with a side-by-side AICc + replicates lack-of-fit comparison table (**explicitly chosen by the scientist, never silently auto-switched**).

### R24.1 Advanced graph formatting, axes, scale bars, heatmaps & multivariate visuals (post-Beta)
Owner: open · Status: deferred · Gate: deferred

The [figure items](#scientific-figures-and-comparisons-r38) own baseline honesty, distribution overlays, uncertainty, disclosure, style and publication essentials. [R40](#additive-capabilities-r40) owns additional axes, data sources, geometry, labels, palettes and heatmaps including FD22. See R38.12 for FD24/25 and R38.13 for SPD19/VPD9.

- [ ] Reassess remaining tick and origin controls, grouped arrangements, geometric spacing, symbol gaps, explicit row skipping, cell borders, box width and notch options, bubble legends, risk-table formatting and bracket typography against the admission test. Any statistical addition needs D1 evidence. Use a render-time gap ratio, never dummy rows. No arbitrary magnitude baseline, decorative desktop hatching or per-mark contrast overrides.

### R24.2 Sheet freezing, figure layouts, printing & lab preferences (post-Beta)
Owner: open · Status: deferred · Gate: deferred

Graph freezing, layout and lab sharing now have owners in R40.55–62. R38.42 owns scaled vector output. The existing external donor route uses `sheet.applyPipeline` with `.curvebook`, `.cbtemplate` or `.curvebook.d/`. A separate `.cbmethod` needs demonstrated unmet demand.

- [ ] Reassess ruler guides, paginated table printing (see [`desktop-and-interop-notes.md` §4](implementation/desktop-and-interop-notes.md#4-paginated-table-printing-r242) for the shared paper-size catalog and headless pagination architecture), black-only print, cell highlights, additional TIFF and greyscale vector choices, multi-page PDF and managed lab preferences. Keep drawing suites, contact sheets and tiled poster printing out of scope.

### R24.3 Workflow specification backlog & full visual parity audit (post-Beta)
Owner: open · Status: deferred · Was: reference-coverage audit 2026-11-26 (Cluster 7; deferred post-Beta) · Gate: deferred · Est. note: 16–28 h

- [ ] Write clean-room functional specifications for remaining un-specced Series 02–06 statistical/graphing workflows (contingency `1/OR`, Row/Col/Total `%` sub-tables, $N > 1{,}000{,}000$ fallback, and linear regression `ReplicateFitMode` moved to [`R34.15`](#r3415-linear-replicatefitmode-contingency-ratios-and-safe-archive-live-recompute)).
- [ ] Complete the full visual parity audit beyond the 13-frame pilot across desktop surfaces (`egui 0.38`), recording neutral clean-room findings and triaging any actionable regressions into follow-up items.

### Flow cytometry standard files (nice to have at some point)

Read the two open ISAC standards — the FCS data file (3.1 and 3.2) and the Gating-ML 2.0 gating file — and turn a folder of gated samples into an ordinary CurveBook table: one row per sample, with population counts, percentages, and channel statistics next to sample and well metadata. Existing analyses, `.cbplate` layouts, and `R17.12` reshaping take over from there. Single events never become table rows: one file can approach `MAX_SHEET_CELLS` on its own, so FCS files stay outside the project and are referenced by path and fingerprint.

Out of scope: drawing or editing gates, automatic compensation from single-stain controls, clustering, event-level dot or density plots, writing FCS or Gating-ML, and proprietary analysis-workspace files. Read the published specifications only; never read or adapt copyleft cytometry packages ([`licences.md`](licences.md), [`clean-room.md`](clean-room.md)), and keep third-party product names out of code and copy. Real-instrument FCS files (for example from FlowRepository) belong in a gitignored local corpus after a per-dataset licence check; committed fixtures are synthetic or redistributable.

### R17.13 Read FCS 3.1 and 3.2 flow cytometry files
Owner: open · Status: deferred · Was: flow-cytometry standards scope 2026-12-03 · Depends on: none · Gate: nice to have (unscheduled) · Est. note: 30–45 h

Specifications: Spidlen et al., *Cytometry A* 2010;77(1):97–100 (FCS 3.1) and *Cytometry A* 2021;99(1):100–102 (FCS 3.2, `doi:10.1002/cyto.a.24225`). FCS 3.2 adds per-parameter data types that older readers cannot handle.

- [ ] **Bytes to typed data in `crates/format`.** Parse HEADER, primary and supplemental TEXT (first-byte delimiter, doubled-delimiter escapes), `$BEGINDATA`/`$ENDDATA` when header offsets are zero, and multiple data sets via `$NEXTDATA`. Decode `$DATATYPE` `I`/`F`/`D` in both `$BYTEORD` orders, `$PnB` widths, `$PnR` integer masking, `$PnE`/`$PnG` amplification, and 3.2 `$PnDATATYPE`. Accept FCS 2.0 and 3.0 files that still appear in the wild; refuse unknown versions with a typed error.
- [ ] **Metadata.** Expose channel names and stains (`$PnN`/`$PnS`, 3.2 `$PnTYPE`/`$PnANALYTE`), event count, acquisition date, `$PLATEID`/`$WELLID`, and the spillover matrix (`$SPILLOVER` plus older keyword spellings, recorded as such).
- [ ] **Hostile input.** Bounds-check every offset, require `$TOT` × `$PAR` × bytes to match the data segment, cap memory, and decode in chunks rather than reading multi-GB files whole. Add `proptest!` cases for truncated, overlapping, and inconsistent segments.

### R17.14 Compensation and cytometry display transforms
Owner: open · Status: deferred · Was: flow-cytometry standards scope 2026-12-03 · Depends on: [`R17.13`](#r1713-read-fcs-31-and-32-flow-cytometry-files) · Gate: nice to have (unscheduled) · Est. note: 25–40 h

- [ ] **Compensation (`D1`).** Apply a spillover matrix through the existing `crates/math/src/linalg` solvers; report singular or ill-conditioned matrices as typed errors. Keep negative compensated values.
- [ ] **Transforms (`D1`, `crates/transform`).** Linear, log, arcsinh, logicle (Parks, Roederer & Moore, *Cytometry A* 2006;69(6):541–551; Moore & Parks, *Cytometry A* 2012;81(4):273–277), hyperlog (Bagwell, *Cytometry A* 2005;64(1):34–42), and channel ratios, each with an inverse where the standard defines one. Cover zero, negative, saturated, `NaN`, and `±Inf` events.
- [ ] **Oracles.** Validate against the ISAC Gating-ML 2.0 compliance data and the logicle reference values; optionally cross-check against a permissively licensed implementation. Document tolerances.

### R17.15 Read Gating-ML 2.0 gates and assign events to populations
Owner: open · Status: deferred · Was: flow-cytometry standards scope 2026-12-03 · Depends on: [`R17.14`](#r1714-compensation-and-cytometry-display-transforms) · Gate: nice to have (unscheduled) · Est. note: 35–50 h · Schema: 1.x Train 2

Specification: Spidlen, Moore & ISAC Data Standards Task Force, *Cytometry A* 2015;87(7):683–687 (`doi:10.1002/cyto.a.22690`).

- [ ] **Parse with the existing `quick-xml`.** Rectangle (including one-sided ranges), polygon, ellipsoid, quadrant, and Boolean gates; parent hierarchy; per-dimension compensation (file matrix, embedded matrix, or none) and transformation references; ratio dimensions. Reject unknown elements and cyclic or dangling parents with typed errors.
- [ ] **Evaluate membership exactly as specified,** including boundary inclusion, and pass the ISAC compliance suite's expected per-event results.
- [ ] **Persist the gating file** as a small versioned source record with a fingerprint (forward migration and regenerated schemas). Test early against Gating-ML exported by common analysis tools, which may write only a subset of gate types.

### R17.16 Population statistics tables from FCS files and a gating file
Owner: open · Status: deferred · Was: flow-cytometry standards scope 2026-12-03 · Depends on: [`R17.15`](#r1715-read-gating-ml-20-gates-and-assign-events-to-populations); builds on `R17.12` and [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) well-ID matching · Gate: nice to have (unscheduled) · Est. note: 40–60 h

- [ ] **One engine command** (named per [`command-ids.md`](command-ids.md)) that takes FCS files, a gating file, and chosen statistics, and writes a table with one row per sample: count, % of parent, % of total, mean, median, geometric mean, CV/rCV, and percentiles of a chosen channel (quantile definitions from `crates/stats`), plus sample, well, plate, and date columns from FCS keywords.
- [ ] **Run file by file** on a background worker with progress and cancel; record source fingerprints, FCS versions, and the compensation used; warn when a source file has changed since import.
- [ ] **Join wells to a `.cbplate` layout** through the `R17.8` well-ID matching, so concentration, treatment, and replicate arrive without parsing sample names.
- [ ] **Desktop dialog:** pick the folder and gating file, preview the gate tree and per-sample event counts, choose statistics. Prove it with a headless test and a five-stage `WorkflowRun` desktop test.

---

## Parked

Items explicitly deferred, parked, or unlikely:

- <a id="r11-usable-browser-app"></a>**Browser delivery and parity (`R11`):** unscheduled; the `apps/curvebook-web` placeholder and `wasm32` shims were retired while browser delivery remains parked.
- **Virtual workspace folder & unpacked `.curvebook.d/` QoL (`R9.10`–`R9.11`):** existing `VirtualWorkspaceFolder`, `.curvebook.d/` I/O, and named checkpoints remain supported; further QoL work is deferred.
- **Layout placeholder frame on graph delete (`R10.32` Slice 2b):** replacing the current behaviour when deleting a `GraphSheet` embedded on a `LayoutSheet` (a `Conflict` error, or removal of the panel with `cascade`) with an unassigned placeholder frame is deferred.
- **Remaining niche `R23.3`–`R23.6` & `R34.5` desktop GUI forms:** deferred until requested by users (Theoretical Distribution Plotting UI, project-level `ProjectDocument::figure_style` engine setter, `ErrorBarMetric::GeometricSd`, error-bar z-order, structural grouping brackets without statistical claims, and niche per-chart toggles trimmed from `R34.5` `#639`); preserve existing headless settings on reopen. Statistical brackets stay linked. EPS export is excluded. R40.63–64 now own the formula builder.
- **Optional third-party R/Python package oracles for `R26.13`–`R26.14` (`R26.19`):** `R26.13`–`R26.16` desktop GUI wiring landed in `#641`; optional cross-checks against third-party R/Python packages for paired Yuen / trimmed ANOVA / shift-function bands / *S*<sub>n</sub>/*Q*<sub>n</sub> remain parked (currently verified against 50-digit `mpmath`, Wilcox 2017, Rousseeuw & Croux 1993, and SciPy point deciles).
- **Unscheduled desktop usability tweaks:** remembering the last Welcome table setup (`preferences.json` migration), sweeping `remediation` onto every engine error (handled incrementally by the U7 review rule in [`interface-design.md` §11](interface-design.md#11-usability-guidelines)), and footers of non-analysis dialogs.
- <a id="r812-desktop-rtl-gui-mirroring--native-speaker-translation-review"></a>**Arabic (`ar`) & Hebrew (`he`) desktop RTL GUI mirroring & manual translation review (`R8.12`):** Desktop RTL layout mirroring for `ar`/`he` (and `fa`/`ur`) is **unlikely / unscheduled** (existing `ar`/`he` catalog columns stay hidden behind `"en"` fallback). Non-English LTR/CJK locales are machine-translated with automatic English fallback and no `[Draft]` picker badges; formal native-speaker sign-off tracking (`R8.12`) is retired.
- **Statistical Philosophy Wave 4 — parked items ([scope](statistical-philosophy-scope.md#wave-4-curve-fitting-and-doseresponse)):** remaining Wave 4 curve-fitting items explicitly parked (`SPD3`, `SP6.5`, `SP6.6`, `R26.19` (`#641`), `R33.20` (`#726`), `R33.21` (`#727`), and solver-side exact dose `0` in linear-X 4PL/5PL are landed):
  - **ROUT all-points fit comparison (`SPD4`, explicitly parked):** keep the all-points fit alongside when `OutlierHandling::Eliminate` removes points and report the shift (`crates/fit/src/result/`); explicitly parked and *not* redirected to [`R26.12`](#r2612-exclusion-sensitivity-comparison-manual-exclusions) (which is scoped to manual exclusions only).
  - **Robust-fit uncertainty (`SPD10`, explicitly parked):** replace `InferenceAvailability::NotApplicableInRobustMode` on pure `FitMethod::RobustCauchy` pending [Open Call 1](statistical-philosophy-scope.md#open-calls) (a small-sample 4PL coverage/runtime benchmark comparing analytic sandwich covariance vs. residual bootstrap, or amending `SP6.8`); model comparison stays disabled in robust mode.
- **Design Philosophy deferred backlog ([scope](design-philosophy-scope.md#out-of-initial-scope-deferred-backlog)):** parked 2026-12-15 so `R36.1`–`R36.12` stay shippable. Covers user-controlled toolbar customization (Decision #4), full object/sheet-scoped selective undo UI (builds on `R36.12`), persistent tweakable Layout alignment guides and hackable Layout substrates, linked cross-panel figure styles and localized style reset (builds on `R24.4`), residual sparklines (routed to the planned Visualisation Philosophy), an optional deleted/replaced analysis history appendix (needs a schema/privacy design note), and Windows/Linux `Alt` menu mnemonics.
- **Random slopes and other longitudinal covariance structures in mixed models:** deferred 2026-12-01; AR(1) is landed (`R26.10`).
- **Zero-inflated and hurdle count models (ZIP/ZINB/hurdle, Lambert 1992):** deferred 2026-12-03 during `R26.1`; NB2 negative binomial regression is landed.
- **Box-Draper multiresponse estimation (`det(Z^T Z)`, Bates & Watts Ch. 4):** parked as `Demand-gated` (matching [`boundaries-and-non-goals.md` §4.3](specs/boundaries-and-non-goals.md#43-demand-gated-parked-until-demand-clears-u13)) until coupled multi-state ODEs (`R44.4`) land and correlated multi-channel kinetics demand clears `U13`.
- **Custom Windows title bar (`R29` follow-up):** a merged title bar on Windows (caption buttons on the trailing side) is deferred; Windows and Linux keep native title bars (`R29.12` is macOS-only).
- **Offline manual search in the Command Palette (`R10.64`):** parked 2026-12-04; the palette already indexes sheets, analyses, built-in equations, columns, and all commands with plain-language summaries, while website manual search lives on `curvebook.org` (`R12.18`–`R12.19`). Avoids expanding the desktop OS URL-launcher allowlist, handing off from an offline search to online browser links, and mixing English-only manual hits into the 17-locale palette.
- **Legacy text-import flags, OS file-watcher, and 1-bit/BMP export (trimmed from `R10.33`):** parked 2026-12-04. Niche `ImportWizard` text-slicing flags (`skipRowsUntil`, `skipRowsAfter`, `skipEveryRowWhere`, `decimateCols`, `renameTableMode`, `<Info>`/`<Notes>` tags), `1-bit Monochrome` / `BMP` raster formats, and background OS file-watching (`autoUpdateOnChange`) add UI and cross-OS complexity for legacy workflows better served by `.xlsx`, OpenReadout (`R17.8`), long-format Extract & Rearrange (`R17.12`), vector PDF/SVG or TIFF/PNG export, and explicit Refresh Links (`project.recalculate`). Reconsider a non-destructive focus-time mtime banner ("Source file changed — Reload") only if users ask.
- **Native `arm64` Microsoft Store `.msix`/`.msixbundle` and local MSIX test self-signing (deferred from `R8.9`):** `x64` Store MSIX (`9PJ2H7W5LDWJ`) runs natively on x64 and via Windows 11 emulation on Windows on Arm, and native `windows-arm64.msi` ships on GitHub Releases; revisit a native `arm64` Store package if Arm Store users request it.
- **Deferred 2026-12-11 desktop UI & website nitpicks:**
  - Top-toolbar header polish: subtle semantic hover tint on toolbar icons + red/`error_bg` destructive hover (`#44`), and subordinating toolbar group captions (`File`, `Sheet`, …) below clickable action labels (`#45`).
  - Maybe / revisit later: `Open Example` duplication in the `File` toolbar group (`#8`), self-deprecating humor in the homepage `"We know it’s Beta."` callout (`#14a`), and splitting field-level tooltips (on left labels) from statistical enum option-definition tooltips (`#54`).
- **Translated READMEs, Plugin SDK / dynamic plugins, multi-project in-window document tabs / multi-window tiling (see [`desktop-and-interop-notes.md` §6.7](implementation/desktop-and-interop-notes.md#67-native-multi-window-blueprint-on-stock-egui-immediate-viewports) for a stock-`egui` Immediate Viewports blueprint), and external corpus mining:** deferred post-`1.0`.
- **Color, Gradients & Print CMYK (Typst audit, parked 2026-12-16):** ICC-calibrated CMYK conversion (`moxcms` + CC0 Compact-ICC-Profile `CGATS TR 001-1995` replacing device-dependent GCR in `crates/palette/src/space.rs`), PDF `Separation` spot colors, adaptive dyadic bisection for perceptual OkLab/OkLCH gradients in SVG/PDF, and sharp-stop discrete gradients (`Gradient::sharp`). Deferred until journal print-CMYK fidelity, spot inks, or perceptual gradient banding are requested by users.
- **Desktop, interop & editor engineering follow-ups ([quick index](implementation/desktop-and-interop-notes.md#quick-index), recorded 2026-12-30):** Opportunistic fixes and post-`1.0` hardenings documented outside `R30.9` / `R36.17` / `R24.2` / `R37.5`, grouped by horizon: quick fixes (`Shift+Space` shadowing, grid CJK `IMEOutput`, inline `TextEditState` reset), host/GPU/Linux polish (`wgpu`/font sweeps, `log::` -> `startup.log`, Wayland CSD), interop & grid QoL (magic-byte sniffing, `.ods`, CSV `sep=`, HTML paste, Copy as Markdown, active-row highlight, touch pan, byte-budgeted caches), and automation/tooling (`agent-connection.json`, CLI completions/man pages, `egui_kittest`, corpus/bench diagnostics, no-install MSI preview).
