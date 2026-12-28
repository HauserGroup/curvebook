# CurveBook Roadmap

Claimable engineering roadmap for **CurveBook**, organized by current horizon rather than historical milestone number. Verified capabilities, live counts, and known limits live in [`STATUS.md`](STATUS.md); completed items are removed from this file and preserved in git history.

**Baseline (`2026-12-22`):** `v0.3.0` (`051ee3e10`, released 2026-12-21, following `v0.2.0` `d5020e0e`, Zenodo DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273)), following `v0.1.0-alpha.1` and Beta releases `v0.1.0-beta.1`–`v0.1.0-beta.5`, is shipped across GitHub Releases (with Developer ID macOS DMG, Certum Cloud Authenticode-signed Windows `x64`/`arm64` MSIs (`R8.11`), and FUSE-free Linux `.tar.gz` archives), the Homebrew tap (`R14.4`), the Microsoft Store ([`9PJ2H7W5LDWJ`](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ), `R8.9`), the official MCP Registry (`R14.5`), and `curvebook.org`. All **Beta** gates, post-`v0.2.0`, and post-`v0.3.0` waves are landed on `main` (`egui 0.38` desktop shell with `65 / 65` five-stage workflows, schema `v15`, `R33.1`–`R33.19` Statistical Philosophy Waves 1–3, `R36.1`–`R36.12` Design Philosophy Waves 1–4 with `R36.9` retired under English-first + Draft-fallback i18n, `R24.4`–`R24.7`/`R24.10`/`R24.11` figure style & plotting consistency, `R31.10` modal tooltips, `R34.1`/`R34.2`/`R34.4`/`R34.9`–`R34.14` spec-vs-code gap closures, `R35.1`–`R35.3`/`R35.5` audit hardening, `R37.1`–`R37.3` engine ergonomics, `harfrust`/`kurbo` shaping and curve geometry, modular workspace crate extractions, `#612`–`#618` post-`v0.3.0` polish/QoL/MCP/hardening waves including Canvas/Layout direct-manipulation QoL, theme-aware README SVG lockup, desktop security/stability/export, Settings Keyboard Shortcuts redesign, MCP verb-noun unification + `create_project`, and atomic saves/image decoding/control auth/macOS menus/fonts/strict export/pseudo-locale QA/packaging, plus `#619`–`#624` 6-PR Menu & Sub-Menu Design Conformance Audit wave); see [`STATUS.md`](STATUS.md) and git history for completed items.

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
| **1.0 desktop QA** | [`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate), [`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa) | Windows/Linux desktops for `R10.24` | **1.0 gate** |
| **Legal & copyright (administrative)** | [`R12.20`](#r1220-website-privacy-contact-and-institutional-copyright-confirmation) (website privacy contact done; institutional/copyright confirmation separate) | Written institutional / copyright confirmation | Ongoing (administrative track) |
| **Lab & office interoperability** | [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) (OpenReadout) | `R17.7`, `R17.9`, `R17.12`, `R10.33` done | Post-Beta (non-blocking) |
| **Post-Beta polish & analysis UX** | [`R10.65`](#r1065-gui-polish-backlog-from-the-screenshot-loop) (GUI polish inbox), [`R30.9`](#r309-macos-finder-open-file-delegate-binding-blocked-upstream), [`R31.9`](#r319-contextual-text-toolbar-scientific-text-formatting--toolbarspec-sync), [`R26.12`](#r2612-one-click-sensitivity-comparison-does-the-conclusion-hold) | Independent (`R30.9` blocked on safe `winit`/`eframe` hook) | Post-Beta (non-blocking) |
| **R26.13–R26.16 desktop GUI wiring** | [`R26.19`](#r2619-desktop-gui-controls-and-companion-graph-for-r2613r2616) (**unwired in desktop GUI — must wire before user-facing release**) | Headless `R26.13`–`R26.16` (done) | Post-Beta (non-blocking) |
| **Spec-vs-code gap closure** | [`R34.3`](#r343-apply-analysis-pipelines-to-populated-tables-and-cross-file-donors), [`R34.5`](#r345-wire-headless-graphing-layout-and-export-controls-into-the-desktop-gui)–[`R34.8`](#r348-complete-data-table-structure-info-sheet-creation-and-live-link-ux), [`R34.15`](#r3415-linear-replicatefitmode-contingency-ratios-and-safe-archive-live-recompute) (partial), [`R34.16`](#r3416-confirm-and-align-pzfx-low-high-asymmetric-error-subcolumn-order) | Independent (`R34.2` done) | Post-Beta (non-blocking) |
| **Engine ergonomics & compiler-grade patterns** | Deferred situational: [`R37.4`](#r374-coverage-mark-branch-assertions-for-subtle-regression-tests)–[`R37.6`](#r376-inline-snapshot-testing-expect-test-for-structured-text-outputs) | Independent (`R37.1`–`R37.3` done) | Deferred |
| **Curve comparison & independent-run pooling** | [`R26.17`](#r2617-two-stage-comparison-of-independent-experiment-curves) | Builds on `crates/fit` global fitting | Post-Beta (non-blocking) |
| **GPCR pharmacology** | [`R26.18`](#r2618-gpcr-ligand-bias-workflow-iuphar-review-32) | Builds on `crates/fit` operational models; pairs with `R26.17` | Post-Beta (non-blocking) |
| **Community translation sign-off** | [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review) (`es`, `da` reviewed; `12` `[Draft]` LTR/CJK locales remaining; `ar`/`he` RTL unlikely) | Native-speaker volunteers | Ongoing (non-blocking) |
| **Flow cytometry standard files** | [`R17.13`](#r1713-read-fcs-31-and-32-flow-cytometry-files) (FCS) → [`R17.14`](#r1714-compensation-and-cytometry-display-transforms) (transforms) → [`R17.15`](#r1715-read-gating-ml-20-gates-and-assign-events-to-populations) (Gating-ML) → [`R17.16`](#r1716-population-statistics-tables-from-fcs-files-and-a-gating-file) (statistics tables) | Chain in order; `R17.16` builds on `R17.12` (done) and [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) | Nice to have at some point |
| **Advanced graphing & visual backlog** | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta) | None | Deferred backlog |

**Release gates:** **Alpha** (`v0.1.0-alpha.1`), **Beta** (`v0.1.0-beta.1`–`v0.1.0-beta.5`), **v0.2.0**, and **v0.3.0** are shipped; Microsoft Store (`R8.9`), Windows Authenticode signing (`R8.11`), and MCP Registry / Claude Desktop `.mcpb` setup (`R14.5`) are live. **1.0** requires cross-OS desktop smoke QA ([`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate)) and a representative macOS manual walkthrough ([`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa)). Website GDPR controller and private contact disclosures are complete, while written institutional/copyright confirmation is tracked on its own administrative track ([`R12.20`](#r1220-website-privacy-contact-and-institutional-copyright-confirmation)).

---

## 1.0 release gate

### R10.24 Windows & Linux desktop GUI smoke QA (1.0 gate)
Owner: maintainers · Status: in progress · Was: Beta GUI scope review 2026-11-18 (absorbed `R8.5`, `R17.2`, and `R17.3` cross-OS checks 2026-12-02; absorbed `R17.9` `.pptx`/`.docx` desktop smoke-test 2026-12-08) · Depends on: `R14.1` (done) · Gate: **1.0**

- [x] Defined the smoke walkthrough in [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md) and scoped FreeBSD as Tier 2 CLI-only (2026-11-18).
- [ ] **Cross-platform render baseline (`R29.14` / `R29.15`):** Linux `1.0×` and `2.0×` renders (`docs/images/*.png` and `1280×800`, `1440×600`, `640×420` across `Light`/`Dark`/`HighContrast`) passed [`design-language.md` §12](design-language.md#12-visual-review-checklist) review in `R29.14`, and [`.github/workflows/renders.yml`](../.github/workflows/renders.yml) (`R29.15`) runs green across Linux, macOS, and Windows; review and record the final macOS and Windows `1.0×`/`2.0×` render artifacts as the cross-platform visual baseline.
- [ ] **Windows 11:** run the smoke walkthrough on `x64` from the `.msi` at 100% and 200% scaling (and `arm64` where hardware is available), including interactive vector/bitmap clipboard paste into Word/PowerPoint/Illustrator (from `R17.2`), opening exported `.pptx`/`.docx` files in PowerPoint/Word/LibreOffice (from `R17.9`), and an idle Task Manager CPU/GPU sanity check (from `R17.3`).
- [ ] **Linux `x86_64`:** run from the AppImage in Wayland and X11 sessions using the XDG file-chooser portal at 1x and 2x scaling, open exported `.pptx`/`.docx` files in LibreOffice (from `R17.9`), and run an idle `powertop` / system-monitor sanity check.
- [ ] Execute via computer-use or manual human on real/virtual desktops (hosted runners have no interactive session; semantic harnesses do not count per [pitfalls §6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)), record OS/build/results in [`STATUS.md`](STATUS.md), and file regressions against new `R10` items.

### R10.13 Human-operable 50-workflow acceptance & manual QA
Owner: maintainers · Status: in progress · Was: Human-GUI audit 2026-11-15 (right-sized for 1.0 on 2026-12-02) · Depends on: `R10.25`, `R14.1` (done) · Gate: **1.0**

- [x] Automated `human_wf_*` suites (`65 / 65` five-stage complete), screenshot baselines (`cargo xtask screenshots --check`), manual menu-path check (`R10.50`), and [`gui-workflows.md`](gui-workflows.md) §6.2 evidence table are complete and enforced by `cargo xtask status`.
- [x] Verified signed/notarized macOS launch on `v0.1.0-beta.3` (including primary recovery-journal isolation from PR `#243`, 2026-12-08).
- [ ] **Desktop (1.0):** Run and record **10–15 representative end-to-end journeys** on the signed macOS RC build (`R14.1`) using computer-use mouse/screen or a manual human (never `--control`, MCP, `--event-script`, or `dispatch_gui_action`), covering each core table archetype, dose-response fit + live cell edit, microplate/AUC import, page layout, real native open/save/export dialogs (including opening exported `.pptx`/`.docx` files from `R17.9` in Word/PowerPoint/LibreOffice), clipboard paste into Word/PowerPoint/Illustrator, print preview, and crash recovery. File regressions against new `R10` items.
- [x] **README inspection (1.0, from `R0.27`):** Scored [`README.md`](../README.md) against the [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12) text-applicable U guidelines (`U2`, `U3`, `U5`, `U7`–`U12`), the download-to-first-result path, and terms-before-explanation, and applied fixes (2026-12-08).

---

## Administrative & legal

### R12.20 Website privacy contact and institutional copyright confirmation
Owner: maintainers · Status: in progress (website privacy contact done; institutional/copyright confirmation tracked independently) · Was: Denmark/EU legal review 2026-12-21 (follow-up to PR `#610`, split from outdated KU-as-controller wording 2026-12-28) · Depends on: written institutional / copyright confirmation for the administrative track · Gate: administrative track (website privacy done)

Tracks website GDPR controller/contact disclosures separately from written institutional copyright and release-authority confirmation.

- [x] **Website operator & private contact channel (`docs/privacy.html`):** Named Jakob Madsen as the website operator and GDPR data controller for `curvebook.org` and `search.curvebook.org`, and published `jakob@curvebook.org` for privacy and GDPR Arts. 15–21 requests (replacing the public GitHub issue tracker fallback). Site affiliation and Schema.org metadata already reflect Jakob Madsen / Hauser Group (`#630`).
- [ ] **Institutional copyright & release-authority confirmation (separate administrative track):** Confirm in writing, as soon as practical and independently of website operations, copyright ownership and release authority under applicable law (including Danish Copyright Act § 59 where relevant) for the dual `MIT OR Apache-2.0` licence and distribution channels (GitHub Releases, Microsoft Store `JakobSture.CurveBook`). Revisit `docs/privacy.html`, `FOOTER_AFFILIATION`, or Danish E-Commerce Act § 7 establishment disclosures only if a different legal publisher or operator is established.

---

## Spec-vs-code gap closure (R34)

Closes remaining pipeline-cloning, headless-only desktop GUI, and `.pzfx`/`.prism` import gaps identified during the 2026-12-14 specification-vs-implementation audit across `docs/` and `crates/*` / `apps/*` (`R34.1`, `R34.2`, `R34.4`, `R34.9`, `R34.11`, `R34.12`, and `R34.14` are done and preserved in git history). Items are scoped to one pull request each; any change that alters persisted schema follows [`file-formats.md`](file-formats.md#3-adding-a-versionstep-migration--updating-schemas), any new statistical calculation adds `D1` oracles, and new user-facing strings go through `crates/i18n/locales/catalog.tsv`.

### R34.3 Apply analysis pipelines to populated tables and cross-file donors
Owner: open · Status: done · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Extends `sheet.clonePipeline` and `graph.applyStyleFrom` beyond single-project cloning into a new empty table.

- [x] **Apply pipeline onto an already-populated table (`crates/engine`, `crates/ui-egui`):** Add an undoable engine command and desktop dialog to attach a donor data table's downstream analyses and graphs (and optional layout) onto an existing populated `DataSheet`, validating archetype and column compatibility cleanly without overwriting existing cells.
- [x] **Cross-file and recent-project donors:** Allow selecting donor pipelines in Welcome Hub / Clone Pipeline and donor graph styles in `Apply Style From` (coordinating with [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)) from another `.curvebook` / `.cbtemplate` file on disk or recent projects.
- [x] **Clone Options UI completeness (`welcome_hub/gallery/clone_pipeline.rs`):** Expose checkboxes for the already-implemented `clone_clear_column_titles` and `clone_clear_row_titles` fields, and extend subcolumn override beyond raw replicate count `N` to compatible `SubcolumnMode` conversions.

### R34.5 Wire headless graphing, layout and export controls into the desktop GUI
Owner: r34-5-graph-ui · Status: in progress — claimed: r34-5-graph-ui, 2026-12-22, branch feature/R34.5-high-value-graph-layout-export-controls · Was: spec-vs-code gap audit 2026-12-14 · Depends on: `R34.2` (done) · Gate: post-Beta (non-blocking)

Surfaces already-implemented `crates/chart` and `crates/engine` visual controls in the Graph Inspector, Layout Composer, and Export dialog.

- [x] **Figure style, axis linking, legend, advisory & bracket controls:** Wired graph-level `FigureStyle` overrides, reset, and `LegacyV1 -> UnifiedV1` upgrade (`F2.7`), `graph.linkAxes` / `graph.unlinkAxes` with linked-group propagation (`F5.3`), `LegendSpec::mode` (`DirectIfFits` / `LegendOnly`, `F5.8`), `graph.restoreAdvisories` (`F5.10`), `GraphSpec::hide_excluded_points` (`F4.3`), `LayoutSpec::{share_linked_grid_labels, row_labels, col_labels, keep_own_axis_label_panel_ids}` (`F6.6`), `BracketLabelMode::Custom` text entry (`F4.6`), undoable dataset series reordering (`Move Up` / `Move Down` via `graph.setSpec`), and localized **Open folder after exporting** + **Restore Original Defaults** in `export_figure.rs`.
- [ ] **Parked headless-dependent follow-ups:** Project-level `ProjectDocument::figure_style` engine setter, `ErrorBarMetric::GeometricSd`, and error-bar z-order (`On top` / `Underneath`) remain parked pending headless `crates/doc` / `crates/chart-core` / `crates/engine` support.
- [ ] **Intentionally trimmed / deferred scope:** EPS vector export, manual free-form non-statistical significance brackets, `LayoutSheet` `Draw` shape/line annotations (`tier2_groups.rs`), and niche per-chart toggles (`ScatterAndLine::area_fill`, `SeriesSpec::x_error_bars`, `KaplanMeierStep::{show_censored_ticks, ci_dashed}`, `PartsOfWhole::show_center_total`, `HistogramSpec::{bin_alignment, show_gaussian_overlay, multi_series_mode, bar_alpha}`, `VolcanoSpec::{pinned_labels, up_color, down_color, ns_color, ns_render_mode}`, `GraphSpec::{forest_include_intercept, forest_ratio_scale}`).

### R34.6 Wire headless transform, simulation and Welcome Hub controls into the desktop GUI
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Bridges the gap between `crates/transform` / `crates/engine` capabilities and desktop transform/Welcome dialogs.

- [ ] **Simulation modals:** Register `AnalysisKind::MonteCarloSimulation` in `ANALYSIS_CATALOG` with a desktop configuration modal, and expose `Column` and `Contingency2x2` modes in `transform_modals/simulate.rs` (currently hardcoded to `XyCurve`).
- [ ] **`TransformValues` & `Transpose` parity (`transform_modals/`):** Expose `interchange_xy` ("Interchange X and Y"), `PharmacologyTransformPreset::Hill`, `"Create a new graph of the results"` checkbox (on both `TransformValues` and `Transpose`), remaining `MathTransformPreset` variants (`Log2`, `Exp`, `Reciprocal`, `Sqrt`, `Square`, `Logit`, `Probit`, `ArcsinSqrt`, `LinearScale`, full molar factors), `zero_x_substitute`, `asymmetric_ci_policy`, and live `HookSource` constant linking.
- [ ] **`Normalize` & `RemoveBaseline` parity:** Expose all 8 `NormalizeAnchor` variants in `normalize.rs` (including `LastRow`, arbitrary `FixedValue`, `ControlColumnMean`, `Hooked`), and expose all 7 `BaselineKind` × 6 `BaselineOperation` variants plus `retain_unselected_columns` in `remove_baseline.rs`.
- [ ] **Import reshape, Extract & Welcome Hub drafts:** Expose `ImportReshapeMode::ByColumns` in the Import Wizard, wire `ExtractRearrangeDraft::row_title_column`, and wire Welcome Hub inputs for `x_title`, factor titles, sequence `start`/`step`/`Geometric`, elapsed-time unit, `MeanSd`/`MeanSem`, and full Column pre-summarized subcolumn modes.

### R34.7 Wire missing core statistics and curve-fitting modal controls and engine completions
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Completes desktop modal access for core statistics/fitting parameters and closes verified numerical specification omissions (`D1`).

- [ ] **Nonlinear Fit modal completeness (`fit_modal/`):** Add parameter picker for `ParameterInvarianceAcrossDatasets` and parameter + constant `c` inputs for `ParameterEqualsTheoretical` in `fit_modal/compare.rs` (replacing hardcoded `first_param` and `1.0`); add ROUT `fdr_q_percent` control in `range_weight.rs`; add per-rule threshold inputs for `FitFlagRules`; expose `WeightingScheme::{GeneralPowerY, InverseX}`, `ParameterScope::PerDatasetConstant`, `y_range_filter`, `plot_x_min`/`plot_x_max`, `replicates_lack_of_fit_test`, and `homoscedasticity_test`.
- [ ] **Statistics & Power modal completeness (`stats_modals/`, `stat_anova_modal.rs`, `power_studio.rs`):** Allow arbitrary confidence levels (including `99.9%`, removing fixed `90/95/99%` and ANOVA `<= 99.5%` limits); expose `DescriptiveSpec::hypothetical_value`; expose missing multiplicity methods (`DunnettT3`, `TamhaneT2`, `NewmanKeuls`, `LinearTrend` in One-Way ANOVA and 8 methods incl. `BenjaminiYekutieliFdr` in Factorial/ANCOVA/KM/Row-*t*); expose `Contingency` (`compute_phi_and_cramers_v`, `expected_proportions`, `null_proportion`, NNT orientation), `CmhSpec` and `CompetingRisksSpec` MV column/status-code pickers, `BlandAltmanSpec` column pickers, `SplineLowessSpec` custom `lowess_fraction` and plot range, `PowerStudio` unequal `allocation_ratio`/`sd_group2`/`target_events`/per-group event probabilities and the remaining 2 correlation power methods, `ChangeDataAnalyzed` retargeting onto analyzable `ResultSheet`s, and persistent `Save as Default` across restarts for ANOVA/Fit modals.
- [ ] **Core engine numerical completions (`D1` oracles):** Add optional Working–Hotelling simultaneous confidence bands on simple linear regression, Clopper–Pearson exact CIs for 2×2 diagnostic metrics, wire `duplicate_pair_repeatability_sd` for Deming regression, allow `HuynhFeldt` primary correction selection on `OneWayMethod::RepeatedMeasures`, and allow optional X-column inclusion in XY Descriptive Statistics.

### R34.8 Complete data table structure, Info sheet creation and live-link UX
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Closes data-table, Info-sheet, and external live-link workflow gaps across `crates/doc`, `crates/engine`, and `crates/ui-egui`.

- [ ] **Info sheets & file constants:** Add `info.create` engine command + `Insert > New Info…` + Navigator creator, and add `FileConstant` variants to `HookSource` (`crates/doc/src/ids.rs`: filename, version, saved date, sheet counts).
- [ ] **Table structure & grid state:** Honor and persist per-sheet `row_titles_expanded` in `data_grid/` (`ColumnTable`), add retroactive `ColumnDesignHint` (`Unpaired` ↔ `Paired`) and `XyTable::x_mode` change commands, add engine/UI setters for `GroupedTable::{three_way_grouping, row_numeric_spacing}`, and either wire or retire the unused `GroupedTable::replicate_stacking` field.
- [ ] **Table editing & menu commands:** Add `Reverse Row Order`, `Create/Fill Series`, `Delete Rows/Columns`, `Edit > Select ▸`, `Edit > Linked Data ▸` submenu (`menu_bar.rs`), header-title propagation on `Edit > Paste Transpose`, and a `(blank)` row + unique-level count footer in `Manage Variables`.
- [ ] **External live-link re-authorization & wizard fidelity:** Add a desktop UI action to re-authorize persisted external CSV/TSV links after reopening a `.curvebook` file (`UnauthorizedExternal` in `cmd/project.rs`), pass `missing_tokens_draft`, `filter_predicate_draft`, and `block_reshape` into live-link specs in `import_wizard/wizard_stages/steps.rs`, support arbitrary 2-column live-link unstacking (`unstack_value_column`), expose thousands-separator parsing in GUI, and persist Import Wizard presets across restarts.

### R34.15 Linear `ReplicateFitMode`, contingency ratios and safe archive live recompute
Owner: open · Status: partial (PR #527 landed linear ReplicateFitMode and contingency ratios; .prism corpus promotion deferred pending local .prism corpus run) · Was: spec-vs-code gap audit 2026-12-14 (promoted safe subset from `R24.3` and `.prism` interop) · Depends on: none · Gate: post-Beta (non-blocking)

Closes small self-contained statistical parity items (`D1`) and promotes the two deterministic already-mapped `.prism` analysis classes.

- [x] **Linear regression `ReplicateFitMode` (`crates/fit/src/linear.rs`, `fit_modal/`):** Support `Individual` vs `MeanY` replicate fitting on `LinearRegressionSpec` (matching `NonlinearFitSpec::replicate_fit_mode`), with pinned `D1` oracles and a desktop modal toggle.
- [x] **Contingency `1/OR`, percentage sub-tables & large-$N$ fallback (`crates/stats/src/categorical/`):** Report reciprocal odds ratio `1/OR` with inverted CI bounds, emit Row/Column/Total `%` sub-tables, and add automatic Fisher-to-Chi-square fallback with an explicit note when $N > 1{,}000{,}000$, verified with `D1` oracles.
- [ ] **Safe `.prism` live-recompute promotion (`NORMALITY_TESTS`, `NORMALIZE`):** Verify and promote the already-mapped `NORMALITY_TESTS` and `NORMALIZE` designs in `VERIFIED_ANALYSIS_DESIGNS` using the `R25.1`/`R25.6` corpus verification harness (leaving `SURVIVAL`, `NONLINEAR_REGRESSION`, and unmapped classes as read-only snapshots). *(Deferred pending local `.prism` corpus run: `translate_normalize` tests and `"NORMALIZE"` cached `data.csv` diagnostics comparison wired without fabricating corpus evidence.)*

### R34.16 Confirm and align `.pzfx` `low-high` asymmetric error subcolumn order
Owner: open · Status: todo · Was: issue #644 item 10 (2026-12-25) · Depends on: none · Gate: post-Beta (non-blocking)

Resolves the last remaining unconfirmed `.pzfx` asymmetric error-bar wire-order question from `#644` (`YFormat="low-high"` with `Subcolumns="3"`, where both error subcolumns store positive offsets and cannot be inferred unambiguously from value ordering alone).

- [ ] **External `.pzfx` probe:** Save a controlled `YFormat="low-high"` table with unequal asymmetric offsets (`+Error` vs. `-Error`, e.g. Mean = `10`, `+Error` = `3`, `-Error` = `1`) from an external `.pzfx` reader (and open a CurveBook-exported `.pzfx` file in it) to confirm whether the XML subcolumn order is `[Mean, +Error, -Error]` (upper-first, matching `upper-lower-limits` and `.prism` `mean_low_high`) or `[Mean, -Error, +Error]` (lower-first), and record the verified finding in [`docs/evidence/interop-format-notes.md`](evidence/interop-format-notes.md) §3.
- [ ] **Importer, exporter & `(layout 3)` compatibility (if upper-first):** Update `normalize_error_subcolumns` in `crates/format-pzfx/src/import/summary_format.rs` and `pzfx_wire_subcol_index` / `collect_dataset_subcolumn_titles` in `crates/format-pzfx/src/export.rs` to swap subcolumns `1` ↔ `2` for `SubcolumnMode::MeanLowHigh`, bump `CURVEBOOK_CREATED_LABEL` to `(layout 3)` so pre-layout and `(layout 2)` CurveBook exports remain lower-first on import (`crates/format-pzfx/src/import/mod.rs`), add regression and `.pzfx` ↔ `.prism` round-trip tests, and update [`docs/file-formats.md`](file-formats.md) §1.1.

---

## Design Philosophy follow-ups (R36)

### R36.13 Dialog method lists, active-choice disclosure headers, and redundant cycle-button cleanup
Owner: method-lists · Status: in progress — claimed: method-lists, 2026-12-26, branch feature/R36.13-dialog-method-lists · Was: dialog hygiene follow-up 2026-12-26 · Depends on: none · Gate: post-Beta (non-blocking)

Tightens dialog scannability (`I5.6`–`I5.8`, `U10`) by removing redundant Cycle/Toggle buttons duplicating adjacent radio groups, naming the active specialist choice on collapsed single-select method disclosures across all 17 locales, and staging specialist contingency and Y-transform options behind bounded disclosures without mutating drafts on toggle (Pitfall #36).

- [x] **Remove redundant Cycle/Toggle controls (`transform_modals/`):** Remove the 5 redundant `modal_secondary_btn` Cycle/Toggle buttons (`edit.transform.x_transform`, `edit.transform.y_transform`, `edit.transform.error_propagation`, `edit.transform.baseline_operation` + dead `next_baseline_operation`, `edit.transform.target_archetype`) while keeping `edit.transform.hook_k` (`Insert Constant`).
- [x] **Active-choice disclosure headers (`form_ctx/choices.rs`, `catalog.tsv`):** Add `FormCtx::modal_method_disclosure_with_tooltip` displaying localized `form.disclosure.active_label` (`"{label}: {choice}"`) when collapsed with a specialist choice active across all 5 single-select method lists (Two-Group, Statistics post-hoc, One-Way ANOVA post-hoc, Contingency, Transform Y) while keeping `"(n modified)"` on multi-option settings sections (`Advanced`).
- [x] **Stage specialist Contingency & Transform Y choices (`stats_modals/`, `transform_modals/`):** Consolidate `stat_params.rs` disclosure resets via `reset_disclosures`, collapse specialist Contingency methods (`Other tests` and `Agreement`) under `edit.cont.more_methods_toggle`, collapse specialist Transform Y presets under `edit.transform.y_more_toggle`, auto-open on reopen of saved specialist specs, and verify zero draft mutations on toggle plus German (`de`) fit at `640×420`.

### R36.14 Shorter new-analysis default for Descriptive Statistics and `More statistics` staging
Owner: descriptive-stats · Status: in progress — claimed: descriptive-stats, 2026-12-26, branch feature/R36.14-descriptive-default-staging · Depends on: none · Gate: post-Beta (non-blocking)

Shortens the default Descriptive Statistics output for brand-new analyses to the five core everyday groups (Min/Max/Range, Quartiles/Median/IQR, Mean/SD/SEM, CI of Mean, and %CV) while preserving all 12 groups for legacy saved `.curvebook` files (`SP4.3`), archive imports, and partial JSON scripts, and stages specialist metrics and options under a bounded `More statistics` disclosure (`I5.6`–`I5.9`).

- [x] **Shorter new-analysis preset (`crates/doc`):** Added `DescriptiveMetricVisibility::default_for_new_analysis()` and `DescriptiveSpec::for_new_analysis()` while keeping `Default::default()` (`Self::all()`) unchanged for legacy `.curvebook` deserialization (`SP4.3`).
- [x] **Unified entry points, preferences & methods report (`crates/ui-state`, `crates/engine`, `crates/ui-egui`, `crates/methods-report`):** Wired new-analysis entry points (`analysis_catalog.rs`, `analyze_dialog/mod.rs`, `descriptive.rs`, `spec_build.rs`) to `for_new_analysis()` while preserving archive import `Default` and partial JSON `visible_metrics` overrides; updated `workspace_prefs.rs` to preserve saved all-12 defaults; updated `methods-report` so the new default is not labelled a customized subset.
- [x] **Modal staging & validation guard (`crates/ui-egui`, `crates/i18n`, `docs/reference/analyses/descriptive.md`):** Staged the 7 specialist metric groups, robust spread, trimmed mean, custom percentiles, quantile estimator, and bootstrap CI inside `edit.desc.more_metrics_toggle` (`More statistics`) with `(n modified)` badge, titled sub-groups (`I5.8`), forced auto-open on hidden validation errors, all-17-locale translations, and updated user documentation.

### R36.15 Clustering and PCA dialog cleanup and staging
Owner: cluster-pca · Status: in progress — claimed: cluster-pca, 2026-12-26, branch feature/R36.15-clustering-pca-staging · Was: Design Philosophy dialog staging follow-up 2026-12-26 (`I5.6`–`I5.9`, `U10`) · Depends on: none · Gate: post-Beta (non-blocking)

Removes the redundant hierarchical-only checkbox in Clustering and stages specialist Clustering and PCA controls behind bounded `Advanced` disclosures with modified-count badges and hidden-error auto-expansion.

- [x] **Clustering cleanup (`U10`):** Remove the duplicate `"Hierarchical only (no fixed K-means)"` checkbox (`edit.cluster.k_means_auto`) and its `dialog_actions.rs` handler so the `edit.cluster.k_means_k` stepper (`0 = hierarchical only`) is the single control.
- [x] **Clustering `Advanced` staging (`I5.6`, `I5.8`):** Keep distance metric, linkage, direction, K-Means `k`, and dendrogram visible; move cut height, silhouette/elbow sweep max K, K-Means algorithm, and consensus optimal-K suite under `edit.cluster.advanced_toggle` in titled sub-groups with a `(n modified)` badge and hidden-error auto-expansion on invalid cut height.
- [x] **PCA `Advanced` staging (`I5.6`, `I5.8`):** Keep matrix choice, component retention rule, Horn's parallel analysis (+ seed), and biplot visible; move the optional supervised PCR outcome variable selector under `edit.pca.advanced_toggle` with a `(n modified)` badge.
- [x] **Verification & modularity:** Extract `mv_design.rs` to stay below the 1,200-LOC source ceiling, update affected workflow and shell tests, and add unit tests covering default/modified badges, invalid cut-height auto-expansion, and zero draft edits on disclosure toggle.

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

## Post-Beta & deferred backlog

### R17.8 Import OpenReadout plate reads with well provenance
Owner: open · Status: todo · Depends on: `R17.7` (done) · Gate: none (post-Beta)

Start with a single selected endpoint read from a 96- or 384-well plate. OpenReadout decodes the instrument export offline. CurveBook reviews the layout, imports the measurements, and owns the downstream analyses and figures. Each imported sheet represents one plate and read, and each measured cell can be traced to its well after reopening the project.

- [ ] **Pin the handoff.** Verify versioned JSON from OpenReadout's [`info`](https://openreadout.github.io/openreadout/reference/commands/info.html) and [`table`](https://openreadout.github.io/openreadout/reference/commands/table.html) on two export families (one 96-well, one 384-well). Specify the supported envelope version, source fingerprint, plate/table and read selectors, geometry, well ID, raw value, units, optional layout labels, and warnings. Check reported row counts against the fetched rows so truncation cannot look like missing wells. Pass saved JSON into CurveBook and acquire any missing metadata explicitly at export or import.
- [ ] **Map and preview.** Match by canonical well ID (`A1` → `A01`) within the selected plate/read. Preview the geometry, channel or wavelength, units, populated wells, and warnings. Enter or confirm geometry when the export is ambiguous. Reuse `.cbplate` for a reviewed layout with roles, groups, concentrations, and replicates. Show embedded labels alongside the chosen layout and surface conflicts for review. Keep missing or unreadable values empty, preserve measured zeroes, and reject duplicate or out-of-range wells and unsupported schema versions.
- [ ] **Import through the engine.** Reuse the mapping behind `table.importPlateMap` for headless and desktop use. Make confirmation one undoable operation. Preserve raw values and use CurveBook's existing analyses for blank correction or aggregation when chosen. Reuse `PlateCellOrigin` for cell-to-well mapping and persist a sheet-level import record with the source label and fingerprint, OpenReadout tool/schema versions, plate/read selection, units, applied layout, and warnings. Show plate/read alongside the existing **Source well** tooltip. Follow the [format migration and schema rules](file-formats.md#3-adding-a-versionstep-migration--updating-schemas) for any new persisted fields.
- [ ] **Prove the round trip.** With synthetic JSON fixtures derived from the public contract, verify exact values and source wells for shuffled, sparse 96- and 384-well reads, including the same well ID on different plates or reads. Check rejection before mutation, undo/redo, sorting, stale-origin removal after editing a value, and `.curvebook` save/reopen. Run a headless and a five-stage desktop workflow using the same expected mapping. Smoke-test the two real export families locally and record OpenReadout versions and any fields lost in transit.

Kinetic and spectral reads can follow once the endpoint path is verified. Extend provenance to identify the acquisition point or explicitly selected reduction window before mapping those reads.

### R8.12 Desktop RTL GUI mirroring & native-speaker translation review
Owner: open · Status: todo (demoted from **1.0** gate to ongoing community review on 2026-12-02) · Was: localization & GUI spec audit 2026-11-24; RTL scope revised 2026-11-27 · Gate: none (ongoing)

**Scope note:** Shipped non-English locales carry honest `[Draft]` markers in the UI picker until reviewed by native speakers; they do not block `1.0`. Arabic (`ar`) and Hebrew (`he`) desktop GUI mirroring (along with `fa`/`ur`) stays unlikely and unscheduled behind `"en"` fallback in `normalize_beta_gui_locale`.

- [ ] Review remaining shipped non-English LTR/CJK `[Draft]` locales in `catalog.tsv` (`de`, `fr`, `it`, `nl`, `pl`, `pt-BR`, `ru`, `tr`, `ja`, `ko`, `zh-CN`, `zh-TW`; `es` signed off 2026-12-02 in PR #147, `da` signed off 2026-12-02) incrementally with native speakers, apply terminology/scientific-register fixes, remove `[Draft]` markers as each locale is signed off, and update [`docs/localization.md`](localization.md) and [`docs/STATUS.md`](STATUS.md).

### R30.9 macOS Finder open-file delegate binding (blocked upstream)
Owner: open · Status: blocked · Was: code audit 2026-12-04 (`CB-183`, sole remaining open finding when `docs/audit/` was retired 2026-12-08) · Depends on: safe `NSApplicationDelegate` hook in `winit` / `eframe` · Gate: none (post-Beta)

The safe startup file queue, URL parser, and warm-launch routing seam landed in `R30.4` (`apps/curvebook/src/mac_menu.rs`), but actual macOS Finder double-click / Open With events (`application:openFile:` / `openURLs:`) cannot be bound while `#![forbid(unsafe_code)]` is enforced and `winit 0.30.13` / `eframe 0.38` expose no safe delegate hook.

- [ ] Bind native macOS `application:openFile:` / `openURLs:` events to the existing `R30.4` intake queue once upstream `winit` / `eframe` exposes a safe hook, and verify cold-launch and warm-launch Finder double-click on a signed macOS bundle.

### R10.65 GUI polish backlog from the screenshot loop
Owner: maintainers · Status: in progress (umbrella; each fix is its own PR ending in `(R10.65)`) · Was: GUI polish loop 2026-12-05; Design Philosophy pass 2026-12-13–15 · Depends on: none · Gate: none (post-Beta) · Est. note: 2–6 h per finding

Rough edges in the live GUI and screenshots (layout, styling, labels, controls, navigation; not statistics) are captured and ticked off in the [GUI polish inbox](gui-polish-inbox.md), which keeps fixed findings as the record. Landed so far: #378, #392, #393, #394, #395, #396, #503, #504, #513, #515, #603.

### R31.9 Contextual `Text` toolbar, scientific text formatting & toolbar/spec sync
Owner: open · Status: todo · Was: desktop shell sanity check 2026-12-11 · Depends on: none · Gate: post-Beta (non-blocking)

Keep the Graph/Layout toolbar uncluttered when no text object is selected, unlock scientific text-formatting controls (`x²`, `x₂`, Greek/scientific symbols) without adding idle width, restore clear `Import` / `Export` group labels on data tables, and sync the tracked layout spec with the current shell.

- [ ] **Contextual `Text` group collapse (`crates/ui-egui`):** When no text annotation or editable title is selected on a `GraphSheet` or `LayoutSheet`, collapse the `Text` toolbar group into a single compact `Text ▾` button (~44 pt) instead of six grayed-out buttons; expand automatically to the full formatting group whenever a text object is selected or edited. Preserve deterministic narrow-viewport overflow and zero `Role::ScrollBar` / chrome overlaps down to `640 × 420 pt`.
- [ ] **Superscript, subscript & scientific symbol picker (`crates/doc`, `crates/engine`, `crates/render`, `crates/ui-egui`):** Add headless-backed superscript (`x²`) and subscript (`x₂`) formatting controls to the expanded `Text` group (updating `UI_COMMANDS` and regenerating `crates/mcp/src/ui_catalog.rs` and `docs/commands.md`) and a compact Greek/scientific symbol popover (`μ`, `α`, `β`, `γ`, `Δ`, `±`, `°`, `≤`, `≥`, `×`, `χ`, `²`, `³`) in the `Write` group for inserting into active labels/annotations, verified in both on-screen and exported SVG/PDF text output.
- [ ] **Split `Transfer` back into `Import` and `Export` (`crates/ui-egui`):** Replace the hardcoded English `"Transfer"` toolbar group on structured and multiple-variable `DataSheet`s with separate localized `Import` and `Export` captioned groups (`menu.file.import`, `menu.file.export`, matching §15.1a and `gui-layout-spec.md`). Keep `Print` inside the 2×2 `Export` block on `GraphSheet`/`LayoutSheet`, and keep `Home` + `Pane`.
- [x] **Expanded `Family` pane by default (`crates/ui-egui`):** Default `family_open = true` on new/loaded projects so the connected lineage (`Data → Analysis → Graph → Layout`) is visible at the bottom of the leading dock without requiring discovery, while respecting user collapse state and narrow-height floors (`>= 420 pt`) *(landed in PR #515)*.
- [ ] **`Arrange` group on `GraphSheet` (`crates/doc`, `crates/engine`, `crates/ui-egui`):** Add headless-backed annotation alignment and stacking-order commands (`Bring to Front`, `Bring Forward`, `Send Backward`, `Send to Back`, and horizontal/vertical alignment for graph text boxes, shapes, and callouts) and surface the `Arrange` toolbar group on `GraphSheet` (updating `UI_COMMANDS`, `docs/commands.md`, and `crates/mcp/src/ui_catalog.rs`).
- [ ] **Sync tracked specs & reference screenshots:** Update `docs/implementation/gui-layout-spec.md` (§3.1, §3.2, §4.2, §7) to reflect the current `Edit`/`Change` menu placement, `Export`+`Print` grouping, contextual `Text` group, Graph `Arrange`, expanded `Family` default, and simplified `#324` status footer; refresh `docs/images/reference-workspace-*.png` via `cargo xtask screenshots` and verify with `cargo xtask ci quick` and `ui_inspect` / `ui_screenshot`.

### R26.12 One-click sensitivity comparison ("Does the conclusion hold?")
Owner: open · Status: todo · Was: post-Beta feature review 2026-12-07 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 1.5–2.5 weeks (ephemeral view) / 3+ weeks (persisted sheet)

A compact side-by-side sensitivity comparison for an existing analysis that answers common peer-review and lab-meeting scrutiny without manually duplicating sheets. Reuses 100% of existing `D1`-verified statistical and fitting engines with explicit, narrow perturbation pairs.

- [ ] **Explicit perturbation pairs & estimand labelling:** Support narrow, well-defined sensitivity pairs over an existing analysis: (1) with vs. without excluded points (same estimand), (2) parametric vs. nonparametric (e.g. Welch *t* ↔ Mann–Whitney — explicitly labelled as comparing *different* target estimands: mean difference vs. rank-based shift / stochastic dominance), and (3) unweighted OLS vs. $1/Y^2$ weighting vs. robust Cauchy fit (same model parameters under different error models). State clearly in the view whether each branch holds the target estimand fixed or asks a different question.
- [ ] **Ephemeral view first:** Ship as a read-only on-demand comparison command and desktop sheet/panel first (`1.5–2.5` weeks) rather than a persisted `ResultSheet` (`3+` weeks, which would require schema migration, DAG live-recompute wiring, and `R28.17` coherence coverage); revisit persistence only if users ask to save sensitivity tables inside `.curvebook` files.
- [ ] **Apples-to-apples headline extraction:** Define a typed summary schema that aligns comparable headline metrics (effect estimate/center, CI, *p*-value/decision, fit parameters/AICc) across heterogeneous result sheets without conflating incompatible statistics.
- [ ] **Partial-failure resilience:** Handle branches that fail to converge, hit singular matrices, or collapse to zero variance when un-excluding points cleanly—displaying the intact baseline alongside a typed failure reason on the failing branch.
- [ ] **Verification:** Add headless engine comparison tests (including partial-failure and zero-variance cases) and a desktop GUI test exercising the one-click entry point from an existing result sheet.

### R26.19 Desktop GUI controls and companion graph for R26.13–R26.16
Owner: r26-19-gui (branch `feature/R26.19-desktop-gui-r26-13-16`) · Status: in-progress · Was: split from headless `R26.13`–`R26.16` landing 2026-12-11 · Depends on: `R26.13`–`R26.16` (headless done) · Gate: post-Beta (non-blocking)

**Reminder:** `R26.13`–`R26.16` are implemented headlessly (CLI, MCP, engine, schemas, methods report) and wired through desktop GUI controls, live readouts, companion graph, localization, and five-stage `WorkflowRun` verification.

- [x] **`R26.13` (Trimmed means & Yuen's test):** Descriptive Stats trimmed-mean checkbox + trimming % input; Two-Group Yuen & Paired Yuen radios + trimming % + paired estimand selector (`WithinPairDifferences` / `MarginalTrimmedMeans`); One-Way ANOVA Trimmed Means segment + trimming %; Analyze catalog keywords. *(`YuenT` and `PairedYuenT` radios exposed in `two_group.rs`, PR `#623`.)*
- [x] **`R26.14` (Robust spread, Harrell–Davis quantiles & shift function):** Descriptive Stats robust-spread checkbox (MAD, *S*<sub>n</sub>, *Q*<sub>n</sub> labelled as data spread, not precision); Harrell–Davis quantile radio; Two-Group Shift Function radio + decile/bootstrap guidance. *(`ShiftFunction` radio exposed in `two_group.rs`, PR `#623`.)*
- [x] **`R26.15` (Design analysis / retrodesign):** `PowerStudio` "assumed true effect (from outside this study)" single-value/range input + source label, live Type S / exaggeration readouts, and companion graph (Type S & exaggeration vs. power/sample size, reference line at 1, planned-design marker).
- [x] **`R26.16` (Direct curve parameter contrasts):** `fit_modal/compare.rs` pairwise family selector (vs. control / all pairs), control picker, and Holm / unadjusted / BH-FDR toggle.
- [x] **Shared wiring & verification:** `modal_predicates.rs` rules, `locales/catalog.tsv` (`cargo xtask i18n-report`), `ui_commands.rs` / `ui_catalog.rs` regeneration (`cargo xtask ui-commands`), and five-stage `WorkflowRun` GUI tests.
- [ ] **Optional oracle follow-up (if third-party R/Python packages are ever allowed):** add independent external-package cross-checks for `R26.13` paired Yuen / trimmed one-way ANOVA / studentized bootstrap-*t* (currently verified via 50-digit `mpmath` + Wilcox 2017 formulas) and `R26.14` shift-function simultaneous bootstrap bands / Harrell–Davis BCa CIs / live *S*<sub>n</sub>/*Q*<sub>n</sub> package check (currently verified via published Rousseeuw & Croux 1993 values + SciPy point deciles). (`R26.15` and `R26.16` already have complete independent external oracles via SciPy and base R 4.6.1.)

### R26.17 Two-stage comparison of independent-experiment curves
Owner: open · Status: todo · Was: statistical-philosophy curve-comparison review 2026-12-11 · Depends on: none · Gate: post-Beta (non-blocking)

Support the standard bench workflow of running *n* = 3–4 independent dose–response experiments per condition without pooling raw points across experiments (pseudoreplication, `SPA6`; Lazic et al., 2018) and without requiring a full nonlinear mixed-effects (NLME) engine.

- [ ] **Per-experiment parameter extraction:** Provide a clean headless engine command and UI action to fit one curve per independent experiment and extract a chosen parameter (e.g. `LogEC50`, `Emax`, `HillSlope`) into a linked Column or Paired/Blocked summary comparison where each independent experiment is *n* = 1 unit (`SP3.1`, `SP6.1`).
- [ ] **Reporting & log-scale back-transformation:** For log-scale potency parameters (`LogEC50` / `LogIC50` / `LogKd`), compare on the log scale and report geometric means and fold-change ratios with back-transformed asymmetric CIs (`SP6.1`; Christopoulos, 1998).
- [ ] **Run screening:** Show one row per run and condition with the tested concentrations, parameter estimate and CI where available, and fit status. For potency, show the estimate and interval against the tested concentration range so extrapolation is visible. Keep every run visible, including failed, `Ambiguous`, or excluded fits (`SP6.3`, `SPA24`). [Jiang & Kopp-Schneider, 2015, Fig. 6](statistical-philosophy-sources.md#jiang-and-kopp-schneider-2015-averaging-ec50-across-experiments)
- [ ] **Pooling decisions:** Let the scientist choose which runs or matched run pairs contribute and select a supported pooling method. Fit flags and run counts inform that choice. If a selected run lacks an estimate required by the chosen method, show that the pooled result is unavailable for that selection. Report the pooling method, contributing independent *n*, and included and excluded runs with any recorded reasons. Keep the small-*n* Details note at *n* ≤ 5 (`SP5.1`, `SP5.2`, `SP7.5`).
- [ ] **Verification & wiring:** Add headless engine round-trip tests for paired and unpaired independent-run curves, including an ambiguous fit. Verify in the GUI that the screening view retains flagged and excluded runs and that the pooled result and methods report reflect the scientist’s selection. Register through the [`extending.md`](extending.md) seams.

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
- **Layout placeholder frame on graph delete (`R10.32` Slice 2b):** replacing hard `Conflict` rejection when deleting a `GraphSheet` embedded on a `LayoutSheet` with an unassigned placeholder frame is deferred.
- **Remaining niche `R23.3`–`R23.6` desktop GUI forms:** deferred 2026-12-01 until requested by Beta users (interactive GLM/Cox `ModelFormulaSpec` builder and Theoretical Distribution Plotting UI remain parked; User Equation Library, relational constraints, and everyday KM/Cox/Factorial/PCA/Clustering modal options landed in `R34.13`); all underlying headless `L0`–`L5` capabilities remain complete via CLI, MCP, and `.prism`/`.pzfx` recompute.
- **Unscheduled desktop usability tweaks:** remembering the last Welcome table setup (`preferences.json` migration), sweeping `remediation` onto every engine error (handled incrementally by the U7 review rule in [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12)), and footers of non-analysis dialogs.
- **Arabic (`ar`) & Hebrew (`he`) desktop RTL GUI mirroring:** **unlikely / unscheduled** (`fa`/`ur` likewise unscheduled); existing `ar`/`he` catalog columns stay hidden behind `"en"` fallback ([`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review)).
- **Statistical Philosophy curve-fitting wave (Wave 4 of the [scope](statistical-philosophy-scope.md#wave-4-curve-fitting-and-doseresponse-parked-until-curve-fitting-unpins)):** parked 2026-12-13 until curve fitting unpins. Covers the ROUT all-points fit (`SPD4`; keep the all-points fit when `OutlierHandling::Eliminate` removes points and report the shift, `crates/fit/src/result.rs`), robust-fit uncertainty (`SPD10`; replace `InferenceAvailability::NotApplicableInRobustMode` after a small-sample 4PL coverage/runtime benchmark, model comparison stays disabled in robust mode), dose–response guardrails (`SP6.1`–`SP6.7`; exact dose 0 on linear-X 4PL/5PL, Sebaugh bend-point notice beside `append_midpoint_extrapolation_checks`), and fit wording (`SPD3` curve-fitting checklists, `SP6.5`, `SP6.6`).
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
