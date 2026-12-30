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

Active tracks grouped by horizon.

| Track | Open items | Depends on | Horizon |
|---|---|---|---|
| **Scientific figures and comparisons** | [R38.1–R38.34](#scientific-figures-and-comparisons-r38) | Start with R38.1 and R38.2 | Foundations through R38.17 before 1.0, extensions in 1.x |
| **1.0 stability & RC soak** | [`R14.9`](#r149-10-stability-freeze-desktop-triage-and-release-candidate-soak-10-gate) | Everyday desktop triage (`R34.6`–`R34.8`) and R38.17 | **1.0 gate** |
| **1.0 cross-OS desktop QA** | [`R10.24`](#r1024-cross-os-release-candidate-desktop-qa-10-gate) (absorbs `R10.13`) | `1.0.0-rc.1` signed installers on macOS, Windows 11, Linux | **1.0 gate** |
| **Legal & copyright (administrative)** | [`R12.20`](#r1220-website-privacy-contact-and-institutional-copyright-confirmation) (website privacy contact done; institutional/copyright confirmation separate) | Written institutional / copyright confirmation | Ongoing (administrative track) |
| **Spec-vs-code gap closure** | [`R34.6`](#r346-wire-headless-transform-simulation-and-welcome-hub-controls-into-the-desktop-gui)–[`R34.8`](#r348-complete-data-table-structure-info-sheet-creation-and-live-link-ux), [`R34.15`](#r3415-linear-replicatefitmode-contingency-ratios-and-safe-archive-live-recompute) (partial) | Independent (`R34.1`–`R34.5`, `R34.9`–`R34.14`, `R34.16` done) | Triage everyday items before `1.0` |
| **Desktop polish & analysis UX** | [`R30.9`](#r309-macos-finder-open-file-delegate-binding-blocked-upstream), [`R31.9`](#r319-contextual-text-toolbar-scientific-text-formatting--toolbarspec-sync), [`R26.12`](#r2612-exclusion-sensitivity-comparison-manual-exclusions) | Independent (`R30.9` blocked on safe `winit`/`eframe` hook; `R10.65` done) | Post-`1.0` (non-blocking) |
| **Lab & office interoperability** | [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) (OpenReadout) | `R17.7`, `R17.9`, `R17.12`, `R10.33` done | Post-`1.0` (non-blocking) |
| **Curve comparison & independent-run pooling** | [`R26.17`](#r2617-two-stage-comparison-of-independent-experiment-curves) | Builds on `crates/fit` global fitting | Post-`1.0` (non-blocking) |
| **GPCR pharmacology** | [`R26.18`](#r2618-gpcr-ligand-bias-workflow-iuphar-review-32) | Builds on `crates/fit` operational models; pairs with `R26.17` | Post-`1.0` (non-blocking) |
| **Engine ergonomics & compiler-grade patterns** | Deferred situational: [`R37.4`](#r374-coverage-mark-branch-assertions-for-subtle-regression-tests)–[`R37.6`](#r376-inline-snapshot-testing-expect-test-for-structured-text-outputs) | Independent (`R37.1`–`R37.3` done) | Deferred |
| **Flow cytometry standard files** | [`R17.13`](#r1713-read-fcs-31-and-32-flow-cytometry-files) (FCS) → [`R17.14`](#r1714-compensation-and-cytometry-display-transforms) (transforms) → [`R17.15`](#r1715-read-gating-ml-20-gates-and-assign-events-to-populations) (Gating-ML) → [`R17.16`](#r1716-population-statistics-tables-from-fcs-files-and-a-gating-file) (statistics tables) | Chain in order; `R17.16` builds on `R17.12` (done) and [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) | Nice to have at some point |
| **Advanced graphing & visual backlog** | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta) | None | Deferred backlog |

**Release gates:** **Alpha** (`v0.1.0-alpha.1`), **Beta** (`v0.1.0-beta.1`–`v0.1.0-beta.5`), **`v0.2.0`**, **`v0.3.0`**, and **`v0.4.0`** are shipped; Microsoft Store (`R8.9`), Windows Authenticode signing (`R8.11`), and MCP Registry / `.mcpb` setup (`R14.5`) are live. **1.0** requires a schema/defaults stability freeze and real-world RC soak ([`R14.9`](#r149-10-stability-freeze-desktop-triage-and-release-candidate-soak-10-gate)) and one unified cross-OS release-candidate desktop QA pass ([`R10.24`](#r1024-cross-os-release-candidate-desktop-qa-10-gate)). Website GDPR controller and private contact disclosures are complete, while written institutional/copyright confirmation is tracked on its own administrative track ([`R12.20`](#r1220-website-privacy-contact-and-institutional-copyright-confirmation)).

---

## 1.0 release gate

### R14.9 1.0 stability freeze, desktop triage, and release-candidate soak (1.0 gate)
Owner: maintainers · Status: todo · Was: 1.0 readiness review 2026-12-28 · Depends on: R38.17 · Gate: **1.0**

**Pre-1.0 vs. `1.x` compatibility policy:** Breaking `.curvebook` schema bumps (forward-migrated by newer versions, refused by older versions) and analysis/visual default refinements remain **likely throughout `0.x`** as remaining desktop features land. Starting at `v1.0.0-rc.1` / `v1.0.0`, CurveBook commits to a **stable `1.x` contract**: every `1.x` release opens all earlier `.curvebook` files, avoids gratuitous schema bumps so collaborators on different `1.x` patch/minor versions can share files cleanly, and never silently changes saved analysis defaults.

- [ ] **Scientific figures.** Confirm the [R38 foundations](#scientific-figures-and-comparisons-r38) through R38.17, including the R38.2 storage decision before rc.1. Broader comparison previews and advanced exports can follow in 1.x.
- [ ] **Triage everyday desktop gaps:** Close or explicitly defer to `1.x` the remaining everyday desktop-GUI gaps in `R34.6`–`R34.8` (especially basic table edits such as `Delete Rows/Columns`, `Reverse Row Order`, `Create/Fill Series`, `Insert › New Info…`, and core fit/stats parameter pickers; `R10.65` GUI polish inbox is done). Document `R30.9` (macOS Finder double-click) as a known `1.0` limitation unless upstream `winit`/`eframe` lands a safe hook first.
- [ ] **Freeze schema and analysis defaults (`v1.0.0-rc.1`):** Cut `v1.0.0-rc.1` with no further breaking `.curvebook` schema bumps or statistical/visual default flips during the RC window, and publish the `1.x` stability commitment in the release notes and user manual.
- [ ] **Real-world RC soak:** Run `v1.0.0-rc.1` (and any bugfix-only `rc.N` spins) with real lab workflows and external user feedback for at least two weeks with zero open P0/P1 data-loss, crash, or numerical-correctness regressions before tagging `v1.0.0`.

<a id="r1024-windows--linux-desktop-gui-smoke-qa-10-gate"></a>
<a id="r1013-human-operable-50-workflow-acceptance--manual-qa"></a>
### R10.24 Cross-OS release-candidate desktop QA (1.0 gate)
Owner: maintainers · Status: in progress · Was: Beta GUI scope review 2026-11-18 (absorbed `R8.5`, `R17.2`, `R17.3`, `R17.9` cross-OS checks; consolidated `R10.13` macOS walkthrough and automated CI scope on 2026-12-28) · Depends on: `R14.1` (done), `v1.0.0-rc.1` signed installers · Gate: **1.0**

Automated `human_wf_*` suites (`65 / 65` five-stage complete), screenshot baselines (`cargo xtask screenshots --check`), README usability review (`R0.27`), and [`gui-workflows.md`](gui-workflows.md) §6.2 evidence already cover in-app widget parity. This gate verifies only what CI cannot: installing and running the real signed `v1.0.0-rc.1` artifacts on physical or VM macOS, Windows 11, and Linux desktops using [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md) (never `--control`, MCP, `--event-script`, or `dispatch_gui_action` per [Pitfall #6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)). Native macOS Finder double-click (`R30.9`) is blocked upstream and excluded from this gate.

- [x] Defined the smoke walkthrough in [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md), scoped FreeBSD as Tier 2 CLI-only, completed `65 / 65` automated five-stage `human_wf_*` suites (`R10.25`), and completed the `1.0` README usability inspection (`R0.27`).
- [x] **Cross-platform render baseline (`R29.14` / `R29.15`):** Reviewed `1.0×` (`1440×900`) and `2.0×` (`2880×1800`) full-window renders across `ubuntu-latest`, `macos-latest`, and `windows-latest` from [`.github/workflows/renders.yml`](../.github/workflows/renders.yml) run [`52376332286`](https://github.com/HauserGroup/curvebook/actions/runs/52376332286) (`main` `adb7b4cb065d8fd9bed7701102d821ee7cf08177`, 2026-12-28; `66` PNGs) against [`design-language.md` §12](design-language.md#12-visual-review-checklist) — clean pass with zero OS-specific visual regressions (recorded in [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md) §2 and [`STATUS.md`](STATUS.md)).
- [x] **Automated cross-OS CI & LibreOffice OOXML coverage (2026-12-28):** Automated headless LibreOffice `.pptx`/`.docx` -> PDF -> `pdftoppm` non-blank & `pdftotext` verification in [`.github/workflows/export-parity.yml`](../.github/workflows/export-parity.yml) (`compare`, `export_parity verify-ooxml`), expanded [`.github/workflows/cross-os-check.yml`](../.github/workflows/cross-os-check.yml) (`Check & desktop OS tests`) on `macos-latest` and `windows-latest` to run `platform_suite`, `curvebook-ui-os` (incl. `macos_clipboard_live`), `desktop_suite` (crash recovery, concurrent write-conflict locks, read-only guards, macOS `muda` menu parity, zero-idle-repaint), `desktop_host_loop`, and `control_loopback`, and extended `packaging/{linux,macos,windows}/smoke-test.*` in [`.github/workflows/release.yml`](../.github/workflows/release.yml) with end-to-end `curvebook-cli batch` fit/SVG/PDF/PNG export + `--headless-once <smoke.curvebook>` plus opt-in `--check-window-idle` / `-CheckWindowIdle`.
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

### R34.6 Wire headless transform, simulation and Welcome Hub controls into the desktop GUI
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Bridges the gap between `crates/transform` / `crates/engine` capabilities and desktop transform/Welcome dialogs.

- [ ] **Simulation modals:** Register `AnalysisKind::MonteCarloSimulation` in `ANALYSIS_CATALOG` with a desktop configuration modal, and expose `Column` and `Contingency2x2` modes in `transform_modals/simulate.rs` (currently hardcoded to `XyCurve`).
- [ ] **`TransformValues` & `Transpose` parity (`transform_modals/`):** Expose `PharmacologyTransformPreset::Hill`, a `"Create a new graph of the results"` checkbox (on both `TransformValues` and `Transpose`; `Normalize` has one), the `MathTransformPreset` variants still missing for *Y* (`Exp`, `Square`, `Probit`, `ArcsinSqrt`) and *X* (all except `Log10`, `Ln`, `Exp10` and concentration to molar logs), and `asymmetric_ci_policy`. *(`interchange_xy`, `zero_x_substitute`, concentration units, linear constants and constant linking for `K` are already wired.)*
- [ ] **`Normalize` linked anchors:** Expose `NormalizeAnchor::Hooked` in `normalize.rs`. *(The other anchors, all 7 `BaselineKind` × 6 `BaselineOperation` variants and `retain_unselected_columns` are already wired.)*
- [ ] **Import reshape, Extract & Welcome Hub drafts:** Expose `ImportReshapeMode::ByColumns` in the Import Wizard, wire `ExtractRearrangeDraft::row_title_column`, and wire Welcome Hub inputs for `x_title`, factor titles, sequence `start`/`step`/`Geometric`, elapsed-time unit, `MeanSd`/`MeanSem`, and full Column pre-summarized subcolumn modes.

### R34.7 Wire missing core statistics and curve-fitting modal controls and engine completions
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Completes desktop modal access for core statistics/fitting parameters and closes verified numerical specification omissions (`D1`).

- [ ] **Nonlinear Fit modal completeness (`fit_modal/`):** Add ROUT `fdr_q_percent` control in `range_weight.rs`; add per-rule threshold inputs for `FitFlagRules`; expose `WeightingScheme::{GeneralPowerY, InverseX}`, `ParameterScope::PerDatasetConstant`, `y_range_filter`, `plot_x_min`/`plot_x_max`, `replicates_lack_of_fit_test`, and `homoscedasticity_test`. *(The parameter pickers and theoretical value input in `fit_modal/compare.rs` are already wired.)*
- [ ] **Statistics & Power modal completeness (`stats_modals/`, `stat_anova_modal.rs`, `power_studio.rs`):** Allow arbitrary confidence levels (including `99.9%`, removing fixed `90/95/99%` and ANOVA `<= 99.5%` limits); expose `DescriptiveSpec::hypothetical_value`; expose missing multiplicity methods (`DunnettT3`, `TamhaneT2`, `NewmanKeuls`, `LinearTrend` in One-Way ANOVA and 8 methods incl. `BenjaminiYekutieliFdr` in Factorial/ANCOVA/KM/Row-*t*); expose `Contingency` (`compute_phi_and_cramers_v`, `expected_proportions`, `null_proportion`, NNT orientation), `CmhSpec` and `CompetingRisksSpec` MV column/status-code pickers, `BlandAltmanSpec` column pickers, `SplineLowessSpec` custom `lowess_fraction` and plot range, `PowerStudio` unequal `allocation_ratio`/`sd_group2`/`target_events`/per-group event probabilities and the remaining 2 correlation power methods, `ChangeDataAnalyzed` retargeting onto analyzable `ResultSheet`s, and persistent `Save as Default` across restarts for ANOVA/Fit modals.
- [ ] **Core engine numerical completions (`D1` oracles):** Add optional Working–Hotelling simultaneous confidence bands on simple linear regression, Clopper–Pearson exact CIs for 2×2 diagnostic metrics, wire `duplicate_pair_repeatability_sd` for Deming regression, allow `HuynhFeldt` primary correction selection on `OneWayMethod::RepeatedMeasures`, and allow optional X-column inclusion in XY Descriptive Statistics.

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

### R37.5 Resilient error-recovering parser for the equation DSL
Owner: open · Status: deferred · Was: rust-analyzer pattern review 2026-12-16 (situational) · Depends on: none · Gate: deferred

Extend `crates/fit/src/dsl/parser.rs` with recovery token sets and partial `Error` AST nodes so the parser yields a partial syntax tree plus multiple diagnostics on incomplete input instead of stopping at the first syntax error.

- [ ] Trigger when investing in live-as-you-type equation-editor diagnostics, parameter highlighting, or inline autocomplete; preserve strict parser work/memory budgets ([`pitfalls.md` #12](pitfalls.md#12-unbounded-parser-solver-and-control-plane-budgets-and-shutdown-reply-races)).

### R37.6 Inline snapshot testing (expect-test) for structured text outputs
Owner: open · Status: deferred · Was: rust-analyzer pattern review 2026-12-16 (situational) · Depends on: none · Gate: deferred

Adopt `expect-test` (`UPDATE_EXPECT=1`) for inline reviewable snapshots of DSL AST/diagnostic dumps, `methods_report` prose, CLI/MCP JSON envelopes, and `ui.inspect` accessibility trees while keeping all `D1` numerical oracles in pinned external R/Python JSON files.

- [ ] Trigger if maintaining multi-line string assertions in `crates/{fit,engine,mcp,ui-egui}` becomes a recurring friction point in PR diffs.

---

## Scientific figures and comparisons (R38)

**R38.0 · Planning.** The [product scope](visualisation-philosophy-scope.md) sets the defaults. The [scientific figure contract](implementation/scientific-figure-contract.md) supplies fixtures and source ownership. This planning entry covers the track definition only. Claim implementation items below individually once their dependencies land.

Start with R38.1 and R38.2 in parallel. Prove 10/8/5 before generalising. R38.1–R38.17 are the pre-1.0 foundation. Settle R38.2 before rc.1. R38.18–R38.34 may ship through 1.x and can start earlier when unblocked. Phase numbers in the scope describe the product work, not additional dependencies.

For every item, preserve saved figures, use engine commands for mutations and verify the corresponding [everyday tasks](visualisation-philosophy-scope.md#protect-five-everyday-tasks). Cover every affected entry point, follow D1 for numerical changes and use five-stage workflow tests plus accessibility inspection for changed desktop paths. Record each consequential default, its evidence limits and an alternative. Keep tests and human inspection results distinct.

### R38.1 Baseline everyday graphing and figure evidence
Owner: open · Status: todo · Depends on: none · Gate: 1.0 · Touchpoints: chart, ui-egui, engine

- [ ] Record existing routes, interruptions and export gaps for the five everyday tasks and four workflows. Probe VPD2 and VPD7 before assigning a failure.
- [ ] Capture the three-column, equal-means and 10/8/5 inputs with exact expected answers. Record untested paths separately. Preserve prior LegacyV1 and UnifiedV1 graph and layout baselines.

### R38.2 Decide storage before the release candidate
Owner: open · Status: todo · Depends on: none · Gate: 1.0 · Touchpoints: doc, format, engine

- [ ] Document the minimum persistent facts for study roles, quantity references, caption edits, stable source links and saved appearance. Compare sparse and cell-level bounds, visit schedules and imputation provenance.
- [ ] Exercise old-reader refusal, migration, memory cost, sorting, copying and reopening on representative inputs. Record what can safely wait for 1.x and any required pre-RC migration in the file format guide.

### R38.3 Reconcile recorded and analysed membership
Owner: open · Status: todo · Depends on: R38.1 · Gate: 1.0 · Touchpoints: doc, stats, fit, chart

- [ ] Resolve the counting unit, input selection and linked result separately for each fit. Reuse ObservationAccounting and preserve omission precedence. Report unavailable identities honestly.
- [ ] Test two different fits on one selection, incomplete pairs, summary-only input and stale results. Never subtract unlike populations or units.

### R38.4 Account for displayed measurements once
Owner: open · Status: todo · Depends on: R38.3 · Gate: 1.0 · Touchpoints: chart-core, chart

- [ ] Expose mapping reasons per series and layer alongside the scene. Deduplicate repeated passes and overlapping reasons without parsing warnings.
- [ ] Run the contract fixture through five, seven, eight and ten visible points. Verify that zero contributes once, fitted membership stays fixed and frame clipping differs from a scale break.

### R38.5 Generate factual captions and methods context
Owner: open · Status: todo · Depends on: R38.4 · Gate: 1.0 · Touchpoints: chart, methods-report, engine, i18n

- [ ] Resolve scoped clauses and figure-specific display facts from the same revision. Keep analysis-only reports scene independent. Include independent n per group where known, selection rules, adjustments and normalisation provenance.
- [ ] Reconcile 10/8/5 and both reasons across caption and methods. Check unknown units, unequal groups, stale results, display-only normalisation and localised wording.

### R38.6 Describe figures and expose exact values
Owner: open · Status: todo · Depends on: R38.5 · Gate: 1.0 · Touchpoints: chart, engine, ui-egui, cli, mcp

- [ ] Expose the overview, signed comparisons, units, omissions and exact-value table to headless and desktop readers. Explain an empty view and retain access to source observations.
- [ ] Verify VPD7 on linear and log displays and after restyling. Recover 60%, 35% and +25 percentage points at 4 nM without a fitted model. Inspect the accessibility tree and record a screen-reader check.

### R38.7 Persist reusable study and quantity declarations
Owner: open · Status: todo · Depends on: R38.2 · Gate: 1.0 · Touchpoints: doc, engine, format

- [ ] Bind allocation, block, parent, independent replication, quantity, reference and normalisation to stable sources. Copy compatible defaults into new analyses only.
- [ ] Round-trip unnamed groups, nested cultures and day blocks. Rename and reorder sources, undo a change and flag conflicts without rewriting an existing analysis.

### R38.8 Edit study facts without interrupting graphing
Owner: open · Status: todo · Depends on: R38.7 · Gate: 1.0 · Touchpoints: ui-egui, ui-nav, engine

- [ ] Expose optional design fields and review differences in context. Treat inferred nouns as suggestions requiring acceptance. Preserve the ordinary graph path.
- [ ] Verify neutral and suggestive headings, positional pairing and no implicit independence. Paste three columns and graph without a setup prompt or extra action.

### R38.9 Preserve author edits in live captions
Owner: open · Status: todo · Depends on: R38.2, R38.5 · Gate: 1.0 · Touchpoints: doc, engine, ui-egui

- [ ] Keep linked clauses, author prose, overridden typed values and review state distinct. Support reset and undo. List typed-over facts in preflight.
- [ ] Change one group only, review six to five complete days, remove a unit label, switch locale and reopen. Check that lost links never relabel another group.

### R38.10 Correct quantity baselines and ranges
Owner: open · Status: todo · Depends on: R38.7 · Gate: 1.0 · Touchpoints: chart-core, doc, ui-egui

- [ ] Anchor linear amounts and filled areas at zero and declared ratios at one. Preserve range endpoints. Offer dots for log amounts and a dismissible warning for hidden baselines.
- [ ] Check a manual 10–60 frame, mixed layers and a log axis without ratio semantics. Preserve saved geometry and the chosen limits (VPD4).

### R38.11 Distinguish fitted support and extrapolation
Owner: open · Status: todo · Depends on: R38.3 · Gate: 1.0 · Touchpoints: fit, doc, chart-core

- [ ] Default to the predictor range actually fitted. Mark requested extensions, out-of-range midpoints and band type. Keep poorly supported plateaus at normal opacity.
- [ ] Check example d at 8 and 12 hours, refit after excluding the final point, test a dashed series and a separate extrapolated EC50 (VPD5).

### R38.12 Identify uncertainty by series
Owner: open · Status: todo · Depends on: R38.5 · Gate: 1.0 · Touchpoints: chart-core, methods-report, engine

- [ ] Take FD24 and FD25 from R24.1. Name each series’ interval, dispersion or whisker rule in the figure and report. Warn quietly at export for unlabelled saved figures.
- [ ] Mix SD, confidence intervals and whiskers. Test small groups, explicit overrides and legacy preflight without changing saved scenes.

### R38.13 Disclose selected comparison families
Owner: open · Status: todo · Depends on: R38.5 · Gate: 1.0 · Touchpoints: chart-core, engine, methods-report

- [ ] Take SPD19 and VPD9 from R24.1. Keep all results, never preselect a subset and show the count on new subset figures. Give the selection rule in the caption and retain numeric P values and adjustments.
- [ ] Test manual and filtered 3 of 10, empty subsets and unavailable family size. Preserve saved scenes with a dismissible notice. Verify paired export under R38.14 before closing the deviation.

### R38.14 Keep preview and publication in agreement
Owner: open · Status: todo · Depends on: R38.6, R38.9, R38.12, R38.13 · Gate: 1.0 · Touchpoints: chart, engine, format-xlsx, ui-egui

- [ ] Keep standalone labels by default. Allow an explicit visible DOCX caption composition to carry duplicates only. Render the preview scene unchanged and restore labels if the caption loses a required fact.
- [ ] Check PNG, detached text and DOCX at 89 mm, including a mixed-interval figure and the subset rule. Verify accessible caption and table recovery without opening the project.

### R38.15 Resolve blocked contrasts from a linked result
Owner: open · Status: todo · Depends on: R38.3, R38.7 · Gate: 1.0 · Touchpoints: doc, stats-anova, chart

- [ ] Bind the two within-day estimates and their own intervals to the selected result. Identify coverage and missing intervals. Never mix methods or infer an effect from table layout.
- [ ] Verify +2.5 and +4.5, identifier-preserving shuffle, changed daily differences on a day swap and a +1 Drug 1 shift. Compare five complete blocks with 17 available dishes after one exclusion.

### R38.16 Open estimation first from an eligible result
Owner: open · Status: todo · Depends on: R38.6, R38.8, R38.15 · Gate: 1.0 · Touchpoints: engine, ui-nav, ui-egui

- [ ] Deliver the first complete result-to-graph workflow with the blocked example. On explicit Graph Result open the linked observations and contrasts by default. Keep conventional choices directly accessible. Running the analysis creates no graph.
- [ ] Exercise table, analysis, result graph, exclusion, refreshed caption and exact values, undo and reopen. Confirm both paths preserve source and result identities.

### R38.17 Verify the publication and everyday defaults
Owner: open · Status: todo · Depends on: R38.10, R38.11, R38.14, R38.16 · Gate: 1.0 · Touchpoints: chart, ui-egui, engine

- [ ] Review the five everyday tasks at final size. Correct default layout defects on the ordinary fixture. Require no manual formatting, retyped interval or added graphing step.
- [ ] Check the 89 mm print, mixed group sizes, greyscale, long labels and empty output. Test removal of each new cue and compare saved graphs and layouts under fixed conditions. Record the pre-RC evidence for R14.9.

### R38.18 Offer quiet contextual guidance
Owner: open · Status: todo · Depends on: R38.17 · Gate: 1.x · Touchpoints: ui-egui, i18n

- [ ] Give one relevant inspector suggestion with a reason, alternative and dismissal. Keep required qualifications and actionable data warnings separate.
- [ ] Try dense summary bars and long category labels. Dismiss, redraw and revisit unchanged data. Verify no modal, automatic restyle or extra prompt on ordinary graph creation.

### R38.19 Preview matched differences from a selection
Owner: open · Status: todo · Depends on: R38.6, R38.7 · Gate: 1.x · Touchpoints: chart, engine, ui-egui

- [ ] Offer Show difference in one action for eligible series, with shared X, a zero line, reversible order and source lookup. Keep only by explicit undoable action.
- [ ] Verify example c, flat +5, repeated and missing doses, incompatible references and keyboard return to the same selection. Cancelling leaves the project and history unchanged.

### R38.20 Show nested measurements and independent units
Owner: open · Status: todo · Depends on: R38.8, R38.14 · Gate: 1.x · Touchpoints: chart-core, ui-egui

- [ ] Prioritise three culture summaries over 300 linked cells. Preserve the descriptive small-group rule. Use a reproducible density fallback only with disclosure and individual lookup.
- [ ] Verify every assignment, ties, dense clusters and loss of the unit name versus loss of independent replication. Confirm the printed and accessible counts (VPD1, VPD8).

### R38.21 Extend estimation to eligible comparisons
Owner: open · Status: todo · Depends on: R38.16 · Gate: 1.x · Touchpoints: chart, engine, ui-egui

- [ ] Cover two-group, paired and shared-control results, larger contrast families and unavailable intervals. Keep unmatched observations and coverage visible.
- [ ] Check a paired signed-rank example with separate median change and Hodges–Lehmann estimate, its symmetry assumption and correct interval. Check a simultaneous shared-control result and no mismatched sampling curve.

### R38.22 Preview meaningful ratios
Owner: open · Status: todo · Depends on: R38.19 · Gate: 1.x · Touchpoints: chart, engine, ui-egui

- [ ] Offer a ratio only with compatible quantities and an explicit denominator. Use the original values and label equality at one.
- [ ] Check 60/35 and its reciprocal, valid zero numerators, undefined denominators and log display. Never substitute relative potency.

### R38.23 Inspect fit diagnostics and comparison sources
Owner: open · Status: todo · Depends on: R38.16, R38.19 · Gate: 1.x · Touchpoints: engine, chart, ui-egui

- [ ] Link residuals and contrasts back to observations and offer current model comparisons with reference and uncertainty. Offer analysis setup separately when a result is absent.
- [ ] Return to the same observation, test excluded inputs and aggregate-only records, and show that navigating between views fits no model.

### R38.24 Compose aligned comparison panels
Owner: open · Status: todo · Depends on: R38.14, R38.19 · Gate: 1.x · Touchpoints: chart, doc, ui-egui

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
Owner: open · Status: todo · Depends on: R38.14, R38.24 · Gate: 1.x · Touchpoints: format-xlsx, engine, ui-egui

- [ ] Support visible slide captions, clipboard and sidecar sharing. Keep speaker notes and detachable content standalone-safe.
- [ ] Verify spoken descriptions, attachment loss and explicit composition changes. Compare desktop and headless output for identical choices.

### R38.28 Preserve reported bounds through entry and import
Owner: open · Status: todo · Depends on: R38.2, R38.7 · Gate: 1.x · Touchpoints: doc, engine, format-core, format-xlsx

- [ ] Implement the approved storage path for typed upper and lower bounds. Preserve exclusion independently. Report unsupported format losses before writing.
- [ ] Round-trip two different limits, zero, an excluded bound and literal text through native files and supported spreadsheet and delimited paths. Verify migration and refusal.

### R38.29 Represent scheduled visits and imputation
Owner: open · Status: todo · Depends on: R38.2, R38.7 · Gate: 1.x · Touchpoints: doc, engine, transform

- [ ] Keep expected visits independent of cells and imputed provenance linked to the generating result.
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
Owner: open · Status: todo · Depends on: R38.17 · Gate: 1.x · Touchpoints: chart-core, chart, palette

- [ ] Preserve equal distance per unit for identity plots. Review 5 pt symbols, direct labels, legend order and shape cycling for overlapping series.
- [ ] Test unequal spans, crossing curves, missing cells, diverging arms and key reversal at final size under greyscale and colour-vision simulations. Keep sequential direction and FD22 unchanged.

### R38.34 Verify all four workflows across outputs
Owner: open · Status: todo · Depends on: R38.18, R38.20, R38.21, R38.22, R38.23, R38.25, R38.26, R38.27, R38.30, R38.31, R38.32, R38.33 · Gate: 1.x · Touchpoints: engine, chart, ui-egui

- [ ] Run the scope review across desktop, headless, print and accessible paths. Record format-specific evidence, removal tests and remaining gaps in the issue log.
- [ ] Reopen saved work, compare source links and undo edits. Report actual reader and application versions. Close only demonstrated deviations and retain unverified cases.

---

## Post-Beta & deferred backlog

### R17.8 Import OpenReadout plate reads with well provenance
Owner: open · Status: todo · Depends on: `R17.7` (done) · Gate: none (post-Beta)

Start with a single selected endpoint read from a 96- or 384-well plate. OpenReadout decodes the instrument export offline. CurveBook reviews the layout, imports the measurements, and owns the downstream analyses and figures. Each imported sheet represents one plate and read, and each measured cell can be traced to its well after reopening the project.

- [ ] **Pin the handoff.** Verify versioned JSON from OpenReadout's [`info`](https://openreadout.github.io/openreadout/reference/commands/info.html) and [`table`](https://openreadout.github.io/openreadout/reference/commands/table.html) on two export families (one 96-well, one 384-well). Specify the supported envelope version, source fingerprint, plate/table and read selectors, geometry, well ID, raw value, units, optional layout labels, and warnings. Check reported row counts against the fetched rows so truncation cannot look like missing wells. Pass saved JSON into CurveBook and acquire any missing metadata explicitly at export or import.
- [ ] **Map and preview.** Match by canonical well ID (`A1` → `A01`) within the selected plate/read. Preview the geometry, channel or wavelength, units, populated wells, and warnings. Enter or confirm geometry when the export is ambiguous. Reuse `.cbplate` for a reviewed layout with roles, groups, concentrations, and replicates. Show embedded labels alongside the chosen layout and surface conflicts for review. Keep missing or unreadable values empty, preserve measured zeroes, and reject duplicate or out-of-range wells and unsupported schema versions.
- [ ] **Import through the engine.** Reuse the mapping behind `table.importPlateMap` for headless and desktop use. Make confirmation one undoable operation. Preserve raw values and use CurveBook's existing analyses for blank correction or aggregation when chosen. Reuse `PlateCellOrigin` for cell-to-well mapping and persist a sheet-level import record with the source label and fingerprint, OpenReadout tool/schema versions, plate/read selection, units, applied layout, and warnings. Show plate/read alongside the existing **Source well** tooltip. Follow the [format migration and schema rules](file-formats.md#3-adding-a-versionstep-migration--updating-schemas) for any new persisted fields.
- [ ] **Prove the round trip.** With synthetic JSON fixtures derived from the public contract, verify exact values and source wells for shuffled, sparse 96- and 384-well reads, including the same well ID on different plates or reads. Check rejection before mutation, undo/redo, sorting, stale-origin removal after editing a value, and `.curvebook` save/reopen. Run a headless and a five-stage desktop workflow using the same expected mapping. Smoke-test the two real export families locally and record OpenReadout versions and any fields lost in transit.

Kinetic and spectral reads can follow once the endpoint path is verified. Extend provenance to identify the acquisition point or explicitly selected reduction window before mapping those reads.

### R30.9 macOS Finder open-file delegate binding (blocked upstream)
Owner: open · Status: blocked · Was: code audit 2026-12-04 (`CB-183`, sole remaining open finding when `docs/audit/` was retired 2026-12-08) · Depends on: safe `NSApplicationDelegate` hook in `winit` / `eframe` · Gate: none (post-Beta)

The safe startup file queue, URL parser, and warm-launch routing seam landed in `R30.4` (`apps/curvebook/src/mac_menu.rs`), but actual macOS Finder double-click / Open With events (`application:openFile:` / `openURLs:`) cannot be bound while `#![forbid(unsafe_code)]` is enforced and `winit 0.30.13` / `eframe 0.38` expose no safe delegate hook.

- [ ] Bind native macOS `application:openFile:` / `openURLs:` events to the existing `R30.4` intake queue once upstream `winit` / `eframe` exposes a safe hook, and verify cold-launch and warm-launch Finder double-click on a signed macOS bundle.

### R10.65 GUI polish backlog from the screenshot loop
Owner: maintainers · Status: done — #378, #392–#396, #503, #504, #513, #515, #603, #718, #719, #721 · Was: GUI polish loop 2026-12-05; Design Philosophy pass 2026-12-13–15 · Depends on: none · Gate: none (post-Beta)

All screenshot-loop and Design Philosophy polish items landed (final 14 items in #718, #719, and #721); the working `docs/gui-polish-inbox.md` backlog is retired and preserved in git history.

### R31.9 Contextual `Text` toolbar, scientific text formatting & toolbar/spec sync
Owner: open · Status: todo · Was: desktop shell sanity check 2026-12-11 · Depends on: none · Gate: post-Beta (non-blocking)

Keep the Graph/Layout toolbar uncluttered when no text object is selected, unlock scientific text-formatting controls (`x²`, `x₂`, Greek/scientific symbols) without adding idle width, restore clear `Import` / `Export` group labels on data tables, and sync the tracked layout spec with the current shell.

- [ ] **Contextual `Text` group collapse (`crates/ui-egui`):** When no text annotation or editable title is selected on a `GraphSheet` or `LayoutSheet`, collapse the `Text` toolbar group into a single compact `Text ▾` button (~44 pt) instead of six grayed-out buttons; expand automatically to the full formatting group whenever a text object is selected or edited. Preserve deterministic narrow-viewport overflow and zero `Role::ScrollBar` / chrome overlaps down to `640 × 420 pt`.
- [ ] **Superscript, subscript & scientific symbol picker (`crates/doc`, `crates/engine`, `crates/render`, `crates/ui-egui`):** Add headless-backed superscript (`x²`) and subscript (`x₂`) formatting controls to the expanded `Text` group (updating `UI_COMMANDS` in `crates/ui-nav` and regenerating `docs/commands.md`) and a compact Greek/scientific symbol popover (`μ`, `α`, `β`, `γ`, `Δ`, `±`, `°`, `≤`, `≥`, `×`, `χ`, `²`, `³`) in the `Write` group for inserting into active labels/annotations, verified in both on-screen and exported SVG/PDF text output.
- [ ] **Split `Transfer` back into `Import` and `Export` (`crates/ui-egui`):** Replace the hardcoded English `"Transfer"` toolbar group on structured and multiple-variable `DataSheet`s with separate localized `Import` and `Export` captioned groups (`menu.file.import`, `menu.file.export`, matching §15.1a and `gui-layout-spec.md`). Keep `Print` inside the 2×2 `Export` block on `GraphSheet`/`LayoutSheet`, and keep `Home` + `Pane`.
- [x] **Expanded `Family` pane by default (`crates/ui-egui`):** Default `family_open = true` on new/loaded projects so the connected lineage (`Data → Analysis → Graph → Layout`) is visible at the bottom of the leading dock without requiring discovery, while respecting user collapse state and narrow-height floors (`>= 420 pt`) *(landed in PR #515)*.
- [ ] **`Arrange` group on `GraphSheet` (`crates/doc`, `crates/engine`, `crates/ui-egui`):** Add headless-backed annotation alignment and stacking-order commands (`Bring to Front`, `Bring Forward`, `Send Backward`, `Send to Back`, and horizontal/vertical alignment for graph text boxes, shapes, and callouts) and surface the `Arrange` toolbar group on `GraphSheet` (updating `UI_COMMANDS` in `crates/ui-nav` and regenerating `docs/commands.md`).
- [ ] **Sync tracked specs & reference screenshots:** Update `docs/implementation/gui-layout-spec.md` (§3.1, §3.2, §4.2, §7) to reflect the current `Edit`/`Change` menu placement, `Export`+`Print` grouping, contextual `Text` group, Graph `Arrange`, expanded `Family` default, and simplified `#324` status footer; refresh `docs/images/reference-workspace-*.png` via `cargo xtask screenshots` and verify with `cargo xtask ci quick` and `ui_inspect` / `ui_screenshot`.

### R26.12 Exclusion sensitivity comparison (manual exclusions)
Owner: open · Status: todo · Was: rescoped 2026-12-28 after closing PR `#663` · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 1.5–2 weeks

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
Owner: open · Status: deferred · Was: statistical-philosophy curve-comparison review 2026-12-11 (rescoped to slimmer two-stage extraction design 2026-12-28) · Depends on: none · Gate: deferred (post-Beta)

Support the standard bench workflow of running *n* = 3–4 independent dose–response experiments per condition without pooling raw points across experiments (pseudoreplication, `SPA6`; Lazic et al., 2018) and without building a separate Stage 2 pooling engine or NLME solver.

- [ ] **One XY sheet per run (initial scope) & `ResultSheet::analyzable_data` output:** Start with one XY `DataSheet` per independent run (fitting the chosen curve model per run/condition) and emit a `ResultSheet::analyzable_data` table of extracted per-run parameters (e.g. `LogEC50`, `Emax`, `HillSlope`) — modeled on CurveBook's per-subject AUC extraction (`#664`) — so each independent experiment is *n* = 1 unit (`SP3.1`, `SP6.1`).
- [ ] **Feed existing Stage 2 analyses:** Chain the extracted `ResultSheet::analyzable_data` table directly into CurveBook's existing lognormal, ratio-paired, repeated-measures, and run-blocked (`R33.18`) tests rather than duplicating pooling statistics—reporting geometric means and fold-change ratios with back-transformed asymmetric CIs for log-scale potency parameters (`SP6.1`; Christopoulos, 1998) and preserving the small-*n* details-drawer note at *n* ≤ 5 (`SP7.5`).
- [ ] **Include/exclude run screening on the `ResultSheet`:** Render the screening table directly on the extraction `ResultSheet`—one row per run and condition with tested concentrations, parameter estimate and CI where available, fit status, and (for potency) the estimate/interval against the tested concentration range so extrapolation is visible, keeping failed, `Ambiguous`, and excluded fits visible (`SP6.3`, `SPA24`; [Jiang & Kopp-Schneider, 2015, Fig. 6](statistical-philosophy-sources.md#jiang-and-kopp-schneider-2015-averaging-ec50-across-experiments)). Let the scientist toggle per-run inclusion with recorded reasons on the `ResultSheet` (`SP5.1`, `SP5.2`).
- [ ] **Post-selection labelling & unselected summary (`SP3.2`):** Whenever runs are excluded using observed fit results or diagnostics, label the filtered downstream summary and methods report as post-selection (`SP3.2`), report contributing independent *n* and per-run exclusion reasons, and keep the unselected (all-eligible-runs) summary one choice away.
- [ ] **Verification & wiring:** Add headless engine round-trip tests covering one-XY-sheet-per-run extraction, `analyzable_data` chaining into existing lognormal/ratio-paired/RM/run-blocked tests, ambiguous/failed runs, and `SP3.2` post-selection labelling + unselected summary; verify in the GUI that the `ResultSheet` screening table retains flagged/excluded runs and updates downstream analyses reactively. Register through the [`extending.md`](extending.md) seams.

### R26.18 GPCR ligand-bias workflow (IUPHAR Review 32)
Owner: open · Status: todo · Was: pharmacology triage of Kolb et al. (2022) & Kenakin et al. (2012), 2026-12-11 · Depends on: none · Gate: post-Beta (non-blocking)

Provide an end-to-end GPCR biased-signalling workflow following the NC-IUPHAR / COST ERNEST consensus guidelines (Kolb et al., 2022, *British Journal of Pharmacology* 179(14), 3651–3674, doi:10.1111/bph.15811) and the Black–Leff transduction-coefficient framework (Kenakin, Watson, Muniz-Medina, Christopoulos & Novick, 2012, *ACS Chemical Neuroscience* 3, 193–203, doi:10.1021/cn200111m), building on CurveBook's existing Black–Leff operational models (`operational_model_agonist`, `operational_model_depletion_log` in `crates/fit/src/library/pharma.rs`) so pharmacology labs do not need external spreadsheet templates or ad-hoc full-agonist constraints. Ship as a dedicated GPCR pharmacology analysis rather than extra toggles on generic 4PL/5PL dialogs.

- [ ] **Direct transduction-coefficient parameterization & `E_m` identifiability:** Add a numerically stable `log R = log(τ / K_A)` reparameterization of the Black–Leff operational model (Kolb et al., §6.2.1b; Kenakin et al., 2012, Appendix 1 Eq. A2, p. 201) that defaults to **fixing or globally sharing system maximum `E_m`** (e.g. from a known maximal stimulant or shared full-agonist plateau) and flags free-`E_m` fits as nearly unidentifiable/skewed (Kenakin et al., 2012, p. 201), eliminating full-agonist non-identifiability (no arbitrary `K_A = 100 × EC50` workaround) and yielding direct profile-likelihood CIs on `log(τ / K_A)` (`SP6.1`, `SP6.8`).
- [ ] **Error-propagated bias-factor table & multi-run pooling:** Compute both the minimal model `ΔΔlog(Emax / EC50)` (Kolb et al., §6.2.1a; Ehlert, 2008) and the receptor-density-invariant operational-model `ΔΔlog(τ / K_A)` (Kolb et al., §6.2.1b; Kenakin et al., 2012, Figs. 2–3), plus the back-transformed bias factor `10^(ΔΔlog)` with propagated 95 % CIs relative to a user-chosen reference ligand (supporting an optional separate `Emax` reference ligand, Kolb et al., §3.1.2d). When pooling `log(τ / K_A)` across replicate plates/runs (Kenakin et al., 2012, Appendix 2 Eq. A3–A9, p. 202; pairs with `R26.17`), support plate blocking when plate effects are present (`SP3.1`, decision 13) and Welch/Satterthwaite degrees of freedom when variances differ (`SP4`). Automatically flag Hill slopes departing from 1 on `ΔΔlog(Emax / EC50)` (§6.2.1a) and flag low-efficacy / `Ambiguous` weak partial agonists where high `R²` masks unstable parameter SEs (Kolb et al., §7.1, p. 3664, `SP6.3`).
- [ ] **Bias plots & CI visualisations:** Add a companion qualitative equimolar **Bias Plot** of Pathway 2 (%) vs. Pathway 1 (%) at matched concentrations for each ligand with the reference curve as visual benchmark (Kolb et al., Fig. 2, p. 3657; Kenakin et al., 2012, Fig. 8, p. 198, noting best readability within ~10–100× bias), plus a `Δlog(τ / K_A)` and `ΔΔlog(τ / K_A)` 95 % CI summary plot (Kenakin et al., 2012, Fig. 7, p. 198).
- [ ] **IUPHAR-aligned methods-report block:** Record the bias classification (`benchmark-bias`, `pathway-bias`, `physiology-bias`, `pathway-preference`, or `modality bias`; Kolb et al., §3.1 Table 1), reference ligand(s), how `E_m` was fixed or shared, and a structured summary table of `Emax`, `EC50` (`pEC50`), Hill slopes, and `log(τ / K_A)` with CIs (Kolb et al., §6.2.2, §8.1.2 Table 3).
- [ ] **Oracles (`D1`) & wiring:** Reproduce both the Kolb et al. Box 1 worked example (p. 3664: five κ-opioid ligands — Salvinorin A reference, GR 89696, ICI 199,441, RB 48, RB 64 — across G protein and Arrestin pathways, bias factors 1.0, 3.6, 3.2, 26, 72) and the Kenakin et al. (2012) Table 3 CCR5 IP1 vs. internalization example (p. 197: CCL3 reference, CCL4 7.8×, CCL5 21×, CCL3L1 23.7× with 95 % CIs), plus an independent `scipy` oracle for direct `log(τ / K_A)` operational fits and error propagation; test edge cases (free vs. fixed `E_m`, weak partial agonist with flat curve, non-unit Hill slope, missing/unmatched concentrations on bias plot, `NaN`/`±Inf`); register through [`extending.md`](extending.md) seams.

### R24.1 Advanced graph formatting, axes, scale bars, heatmaps & multivariate visuals (post-Beta)
Owner: open · Status: deferred · Was: reference-coverage audit 2026-11-26 (Cluster 1; deferred post-Beta) · Gate: deferred · Est. note: 40–65 h

- [ ] Extend `AxisSpec` and `Format Axes`: general reversed axis direction, hidden axes paired with L-shaped **Scale Bars**, `First tick` starting offset, independent axis show/hide, separate Major vs. Minor gridlines, tick length, tick prefix/suffix (with sign placement) & manual decimals, `"Show INSTEAD OF regular ticks"`, hooked `AdditionalTick` (`HookSource`), reference-line z-order (`over data`), Origin Placement presets (`Lower-Left/Right`, `Upper-Left/Right`, `Custom (X0, Y0)`), graph aspect presets (`Tall`/`Wide`/`Square`), and `Format Axes > Titles & Fonts`.
- [ ] Extend `GraphSpec` and `Format Graph`: independent plot-area fill & axis color, custom user-defined named Color Schemes, bar/box/violin/shape fill patterns & hatching, per-dataset heterogeneous Grouped bar arrangements, custom bar baseline $\ne 0$, granular bar spacing %, bar/point value annotations, connecting-line `"gap at symbols"`, XY per-dataset row skipping, subset bulk editing (`Select Datasets…`), reset individual point formatting, independent canvas axis-length drag vs. proportional `Resize Graph`, and multi-table compound graph UI (`SeriesSpec::source_sheet_id`). *(Cross-file/recent-donor `ApplyStyleFrom`, `ScatterAndLine::area_fill`, and `Sheet::color_tag` moved to `R34.3`/`R34.5`/`R34.14`.)*
- [ ] Extend Heatmaps, Multivariate graphs, Survival & Post-hoc overlays: heatmap square-cell lock, cell borders, group-separator gaps, 3-stop diverging midpoint, `'×'` missing/excluded marker, and **2D categorical aggregation** (`Count`/`Mean`/`Median`/`SD`/`Sum`); optional box-plot enhancements (notched medians $m \pm 1.58 \times \text{IQR}/\sqrt{n}$ with IQR-bounds guard, $\sqrt{n}$-scaled box widths, embedded mean + 95% CI, and methods-report output of per-group $n$, whisker rule, and quartile method; Krzywinski & Altman, 2014); MV bubble sizing modes (smallest-only/largest-only/categorical, clamp-vs-omit, 3-circle & combined fill+size legends, decoupled grouping & configurable CI level on Confidence Ellipses/Convex Hulls); MV categorical summary lines / error bars / before–after strips; `Format Number at Risk Table`; CLD outside-graph/direction/numeric modes; and `PairwiseBracketSpec` custom prefix & split asterisk/text sizes.
- [ ] Heatmap leaf order and cluster gaps (`figure-design.md` `F4.14`): add optimal leaf ordering (Bar-Joseph, Gifford & Jaakkola, 2001) to `crates/stats/src/multivariate/clustering.rs` under `D1` (citation, edge cases, and a pinned SciPy `optimal_leaf_ordering` oracle in `tests/oracles/`), use it for heatmap rows, columns, and dendrograms with saved projects keeping their order (`F2.11`), draw `4 pt` gaps (or `2 pt` when cells are narrower than `4 pt`) between clusters when a cut height is set (the "group-separator gaps" above), and add the chart tests (closes `FD22`; `FD19` landed in `R34.14`).

Comparison disclosure (SPD19 / VPD9) moved to [R38.13](#r3813-disclose-selected-comparison-families) and uncertainty labels (FD24 / FD25) to [R38.12](#r3812-identify-uncertainty-by-series).

### R24.2 Sheet freezing, figure layouts, printing & lab preferences (post-Beta)
Owner: open · Status: deferred · Was: reference-coverage audit 2026-11-26 (Cluster 6; deferred post-Beta) · Gate: deferred

- [ ] Scope snapshot freezing on graph sheets (`ResultSheet` freezing landed in `R34.14`).
- [ ] Improve figure layout with shared legends, bulk resize, panel and legend positioning, and ruler guides (separate row/column grid gutters `F6.3` and reverse legend order landed in `R34.14`).
- [ ] Add paginated Data/Info/Results table printing, pure-black print mode, cell background highlighting, extended raster/vector export formats (CMYK TIFF, 8-bit indexed RGB / PackBits TIFF, Grayscale SVG, multi-page PDF batch bundling, export-time width scaling), and lab standardization (read-only locked teaching-lab prefs, shared lab templates and equation folders, and rich application defaults beyond `settings.md`).

General-purpose drawing, Gallery contact sheets, and tiled poster printing are dropped. In-project pipeline application onto populated tables shipped (`R24.9`); cross-file donors are tracked in [`R34.3`](#r343-apply-analysis-pipelines-to-populated-tables-and-cross-file-donors); revisit a standalone `.cbmethod` format only if labs report a gap.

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
Owner: open · Status: deferred · Was: flow-cytometry standards scope 2026-12-03 · Depends on: [`R17.14`](#r1714-compensation-and-cytometry-display-transforms) · Gate: nice to have (unscheduled) · Est. note: 35–50 h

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
- **Remaining niche `R23.3`–`R23.6` & `R34.5` desktop GUI forms:** deferred until requested by users (interactive GLM/Cox `ModelFormulaSpec` builder, Theoretical Distribution Plotting UI, project-level `ProjectDocument::figure_style` engine setter, `ErrorBarMetric::GeometricSd`, error-bar z-order, EPS export, manual free-form non-statistical brackets, and niche per-chart toggles trimmed from `R34.5` `#639`); all underlying headless `L0`–`L5` capabilities remain available via CLI, MCP, and `.prism`/`.pzfx` recompute.
- **Optional third-party R/Python package oracles for `R26.13`–`R26.14` (`R26.19`):** `R26.13`–`R26.16` desktop GUI wiring landed in `#641`; optional cross-checks against third-party R/Python packages for paired Yuen / trimmed ANOVA / shift-function bands / *S*<sub>n</sub>/*Q*<sub>n</sub> remain parked (currently verified against 50-digit `mpmath`, Wilcox 2017, Rousseeuw & Croux 1993, and SciPy point deciles).
- **Unscheduled desktop usability tweaks:** remembering the last Welcome table setup (`preferences.json` migration), sweeping `remediation` onto every engine error (handled incrementally by the U7 review rule in [`interface-design.md` §11](interface-design.md#11-usability-guidelines)), and footers of non-analysis dialogs.
- <a id="r812-desktop-rtl-gui-mirroring--native-speaker-translation-review"></a>**Arabic (`ar`) & Hebrew (`he`) desktop RTL GUI mirroring & manual translation review (`R8.12`):** Desktop RTL layout mirroring for `ar`/`he` (and `fa`/`ur`) is **unlikely / unscheduled** (existing `ar`/`he` catalog columns stay hidden behind `"en"` fallback). Non-English LTR/CJK locales are machine-translated with automatic English fallback and no `[Draft]` picker badges; formal native-speaker sign-off tracking (`R8.12`) is retired.
- **Statistical Philosophy Wave 4 — parked items ([scope](statistical-philosophy-scope.md#wave-4-curve-fitting-and-doseresponse)):** remaining Wave 4 curve-fitting items explicitly parked (`SPD3`, `SP6.5`, `SP6.6`, `R26.19` (`#641`), `R33.20` (`#726`), `R33.21` (`#727`), and solver-side exact dose `0` in linear-X 4PL/5PL are landed):
  - **ROUT all-points fit comparison (`SPD4`, explicitly parked):** keep the all-points fit alongside when `OutlierHandling::Eliminate` removes points and report the shift (`crates/fit/src/result/`); explicitly parked and *not* redirected to [`R26.12`](#r2612-exclusion-sensitivity-comparison-manual-exclusions) (which is scoped to manual exclusions only).
  - **Robust-fit uncertainty (`SPD10`, explicitly parked):** replace `InferenceAvailability::NotApplicableInRobustMode` on pure `FitMethod::RobustCauchy` pending [Open Call 1](statistical-philosophy-scope.md#open-calls) (a small-sample 4PL coverage/runtime benchmark comparing analytic sandwich covariance vs. residual bootstrap, or amending `SP6.8`); model comparison stays disabled in robust mode.
- **Design Philosophy deferred backlog ([scope](design-philosophy-scope.md#out-of-initial-scope-deferred-backlog)):** parked 2026-12-15 so `R36.1`–`R36.12` stay shippable. Covers user-controlled toolbar customization (Decision #4), full object/sheet-scoped selective undo UI (builds on `R36.12`), persistent tweakable Layout alignment guides and hackable Layout substrates, linked cross-panel figure styles and localized style reset (builds on `R24.4`), residual sparklines (routed to the planned Visualisation Philosophy), an optional deleted/replaced analysis history appendix (needs a schema/privacy design note), and Windows/Linux `Alt` menu mnemonics.
- **Random slopes and other longitudinal covariance structures in mixed models:** deferred 2026-12-01; AR(1) is landed (`R26.10`).
- **Zero-inflated and hurdle count models (ZIP/ZINB/hurdle, Lambert 1992):** deferred 2026-12-03 during `R26.1`; NB2 negative binomial regression is landed.
- **Custom Windows title bar (`R29` follow-up):** a merged title bar on Windows (caption buttons on the trailing side) is deferred; Windows and Linux keep native title bars (`R29.12` is macOS-only).
- **Offline manual search in the Command Palette (`R10.64`):** parked 2026-12-04; the palette already indexes sheets, analyses, built-in equations, columns, and all commands with plain-language summaries, while website manual search lives on `curvebook.org` (`R12.18`–`R12.19`). Avoids expanding the desktop OS URL-launcher allowlist, handing off from an offline search to online browser links, and mixing English-only manual hits into the 17-locale palette.
- **Legacy text-import flags, OS file-watcher, and 1-bit/BMP export (trimmed from `R10.33`):** parked 2026-12-04. Niche `ImportWizard` text-slicing flags (`skipRowsUntil`, `skipRowsAfter`, `skipEveryRowWhere`, `decimateCols`, `renameTableMode`, `<Info>`/`<Notes>` tags), `1-bit Monochrome` / `BMP` raster formats, and background OS file-watching (`autoUpdateOnChange`) add UI and cross-OS complexity for legacy workflows better served by `.xlsx`, OpenReadout (`R17.8`), long-format Extract & Rearrange (`R17.12`), vector PDF/SVG or TIFF/PNG export, and explicit Refresh Links (`project.recalculate`). Reconsider a non-destructive focus-time mtime banner ("Source file changed — Reload") only if users ask.
- **Native `arm64` Microsoft Store `.msix`/`.msixbundle` and local MSIX test self-signing (deferred from `R8.9`):** `x64` Store MSIX (`9PJ2H7W5LDWJ`) runs natively on x64 and via Windows 11 emulation on Windows on Arm, and native `windows-arm64.msi` ships on GitHub Releases; revisit a native `arm64` Store package if Arm Store users request it.
- **Deferred 2026-12-11 desktop UI & website nitpicks:**
  - Top-toolbar header polish: subtle semantic hover tint on toolbar icons + red/`error_bg` destructive hover (`#44`), and subordinating toolbar group captions (`File`, `Sheet`, …) below clickable action labels (`#45`).
  - Maybe / revisit later: `Open Example` duplication in the `File` toolbar group (`#8`), self-deprecating humor in the homepage `"We know it’s Beta."` callout (`#14a`), and splitting field-level tooltips (on left labels) from statistical enum option-definition tooltips (`#54`).
- **Translated READMEs, Plugin SDK / dynamic plugins, multi-project in-window document tabs / multi-window tiling, and external corpus mining:** deferred post-`1.0`.
- **Color, Gradients & Print CMYK (Typst audit, parked 2026-12-16):** ICC-calibrated CMYK conversion (`moxcms` + CC0 Compact-ICC-Profile `CGATS TR 001-1995` replacing device-dependent GCR in `crates/palette/src/space.rs`), PDF `Separation` spot colors, adaptive dyadic bisection for perceptual OkLab/OkLCH gradients in SVG/PDF, and sharp-stop discrete gradients (`Gradient::sharp`). Deferred until journal print-CMYK fidelity, spot inks, or perceptual gradient banding are requested by users.
