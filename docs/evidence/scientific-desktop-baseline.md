# Scientific and Desktop Release Baseline Evidence (R39.27)

<!-- Unpublished Tier 3 verification evidence (not part of the published website). -->

- **Branch / Base:** `test/R39.27-scientific-desktop-baseline` on `chore/base-R39.27` (`9ef68db59`)
- **Schema version:** `v17` (unchanged by `R39.27`; `R38.7` owns `v17 -> v18` separately)
- **Scope:** End-to-end verification of the `R39.*` scientific and everyday desktop baseline across `engine`, `format`, `ui-egui`, CLI, and MCP callers, covering `SC-A1.1`–`SC-A7.2` and `EW-A01`–`EW-A14`.

## 1. End-to-End Cross-Client Pipeline Test

Executed inside existing canonical suites (no extra top-level test binaries, no wave-named files):

1. **Engine / CLI / MCP:** `group_references::scientific_baseline_import_pair_analyse_exclude_save_reopen_export_matches_across_clients` (`crates/engine/tests/core_suite/group_references.rs`)
   - **Fixture:** Shuffled tidy `MultipleVariables` CSV (`Subject,Group,Response`), 4 paired subjects (`S1`–`S4`) plus 1 unpaired subject (`S5`, `Pre = 50`).
   - **Flow:** `table.importCsv` -> `stats.run` (`paired_t`, `subject_variable: 0`, `difference_direction: "second_minus_first"`) -> direction flip (`first_minus_second` and back) -> `table.excludeCells` (`S4` `Post = 46`, row 8 col 2) -> `project.save` (CLI, `return_bytes: true`) -> `project.open` (CLI `path` & MCP `bytes_base64`) -> `table.exportCsv` (`marked`, `blank` headerless, and result sheet CSV across CLI and MCP).
   - **Expected vs. observed:** Exact paired counts (`4` pairs / `df = 3` before exclusion, `|mean diff| = 4.5`; `3` pairs / `df = 2` after exclusion, `|mean diff| = 4.0`, `|t| = 4.0`); exact sign reversal on direction flip; bit-exact `f64` parity (`to_bits()`) across CLI and MCP reopen; byte-for-byte identical data and result CSV exports across CLI and MCP; `46*` preserved under `marked`; `excluded_flags_dropped` warning emitted under `blank` with omitted header row when `include_column_titles: false`.
2. **Desktop UI / AccessKit (`ui_inspect`):** `stats_modals_option_effectivity::scientific_baseline_reopened_paired_analysis_matches_ui_inspect_and_direction` (`crates/ui-egui/tests/ui_shell_suite/stats_modals_option_effectivity.rs`)
   - **Flow:** Opens the exact saved/reopened `.curvebook` bytes in `UiApp`, launches `EditAnalysisParameters` on `res-base`, and checks `driver.frame_meta()`.
   - **Expected vs. observed:** Saved `res-base` retains `Number of pairs = 3`, `|Mean of differences| = 4.0`, `subject_variable = Some(0)`, and `difference_direction = SecondMinusFirst`; `edit.two_group.subj.0` exposes `role = "button"`, `enabled = true`, and a non-empty accessible label.

## 2. Requirement Evidence Matrix (`SC-A1.1`–`SC-A7.2`)

| ID | Summary | Owner Commit | Status | Verification Evidence |
|---|---|---|---|---|
| `SC-A1.1` | 2×2 interaction contrast (SE, CI, *t*, df, *P*) | `R39.14` (`9de00bd05`) | Automated pass | Merged into `chore/base-R39.27`; REML 2×2 interaction contrast tests |
| `SC-A1.2` | Automatic `Group Descriptives` tab across ANOVA variants | `R39.14` (`9de00bd05`) | Automated pass | Merged into `chore/base-R39.27`; ANOVA descriptives suite |
| `SC-A1.3` | Per-group descriptives & subject-ID pairing integrity | `R39.8` (`ea1cc2041`) | Automated pass | Re-verified end-to-end in `R39.27` CLI/MCP/UI tests (`S5` omitted, shuffled rows) |
| `SC-A1.4` | Per-row SE & marginal CI in `MultipleRowTTests` | `R39.9` (`6f0269055`) | Automated pass | Merged into `chore/base-R39.27`; planned/estimable/tested count reporting |
| `SC-A1.5` | Pearson & Spearman correlation CIs | `R39.10` (`53e436b90`) | Automated pass | Merged into `chore/base-R39.27`; pairwise & matrix correlation CI suite |
| `SC-A1.6` | Name constant (zero-variance) correlation variables | `R39.10` (`53e436b90`) | Automated pass | Merged into `chore/base-R39.27`; constant-variable reporting tests |
| `SC-A1.7` | Explanations for undefined contingency effect-size CIs | `R39.11` (`c8f1cdc5e`) | Automated pass | Merged into `chore/base-R39.27`; categorical hypothesis validation tests |
| `SC-A1.8` | Explicit notes for undefined geometric/harmonic means | `R39.12` (`ce0993725`) | Automated pass | Merged into `chore/base-R39.27`; column statistics note tests |
| `SC-A1.9` | Factual notice when AUC averages repeated/tied *X* | `R39.12` (`ce0993725`) | Automated pass | Merged into `chore/base-R39.27`; AUC tied-abscissa tests |
| `SC-A1.10` | Logistic ROC apparent vs. external DeLong AUC & `None` CI | `R39.13` (`2c022eb57`) | Automated pass | Merged into `chore/base-R39.27`; ROC direction & provenance tests |
| `SC-A2.1` | Consistent Greenhouse–Geisser $\hat{\varepsilon}$ & adjusted df | `R39.15` (`78b18dd2c`) | Automated pass | Merged into `chore/base-R39.27`; RM ANOVA & multiplicity tests |
| `SC-A3.1` | Cole (2015) SE-aware & significant-digit rounding | `R39.16` (`842ca433d`) | Automated pass | Merged into `chore/base-R39.27`; formatting preserves stored values |
| `SC-A3.2` | Unified `PValueFormat` preference across result sheets | `R39.16` (`842ca433d`) | Automated pass | Merged into `chore/base-R39.27`; unified P-value formatting tests |
| `SC-A4.1` | Linear regression unconditional slope *F* df | `R39.17` (`ed9d9c510`) | Automated pass | Merged into `chore/base-R39.27`; linear regression reporting tests |
| `SC-A4.2` | Linear regression analyzed/omitted/excluded counts | `R39.17` (`ed9d9c510`) | Automated pass | Merged into `chore/base-R39.27`; regression ledger tests |
| `SC-A4.3` | Linear regression fitted equation & Y-intercept CI | `R39.17` (`ed9d9c510`) | Automated pass | Merged into `chore/base-R39.27`; intercept CI & equation tests |
| `SC-A4.4` | Omit invalid bands on ambiguous/perfect/robust/constrained fits | `R39.18` (`c3e06d2ba`) | Automated pass | Ancestor of `chore/base-R39.27`; perfect/unsupported fit guard tests |
| `SC-A4.5` | Back-transformed $K_i$ with asymmetric CI | `R39.19` (`dd7f01bd0`) | Automated pass | Merged into `chore/base-R39.27`; natural-scale $K_i$ tests |
| `SC-A4.6` | Distinguish saturated, exact, near-exact, underdetermined fits | `R39.18` (`c3e06d2ba`) | Automated pass | Ancestor of `chore/base-R39.27`; fit classification & unsupported inference tests |
| `SC-A5.1` | Model-appropriate residuals & Shapiro–Wilk caveats | `R39.20` (`b6fcc62cf`) | Automated pass | Ancestor of `chore/base-R39.27`; model-specific residual tests |
| `SC-A5.2` | Structured `Residuals` result tab across ANOVA | `R39.21` (`36932e5ce`) | Automated pass | Ancestor of `chore/base-R39.27`; residual table binding tests |
| `SC-A5.3` | Residual Normal Q–Q Blom quantile & reference lines | `R39.21` (`36932e5ce`) | Automated pass | Ancestor of `chore/base-R39.27`; Blom Q–Q quantile contract tests |
| `SC-A5.4` | `ActualVsPredictedPlot` coordinates & `ResultSheet` binding | `R39.22` (`d2726dc6c`) | Automated pass | Merged into `chore/base-R39.27`; diagnostic coordinate tests |
| `SC-A5.5` | `HomoscedasticityPlot` coordinates & `ResultSheet` binding | `R39.22` (`d2726dc6c`) | Automated pass | Merged into `chore/base-R39.27`; linear residuals tab tests |
| `SC-A6.1` | KM Greenwood SE & `None` boundary CI at $S(t) \in \{0, 1\}$ | `R39.24` (`fa567e645`) | Automated pass | Merged into `chore/base-R39.27`; boundary/interior KM oracle tests |
| `SC-A6.2` | KM per-time `Censored` column | `R39.24` (`fa567e645`) | Automated pass | Merged into `chore/base-R39.27`; `number-at-risk` cols 6–7 tests |
| `SC-A6.3` | Survival table scale & orientation parity | `R39.24` (`fa567e645`) | Automated pass | Merged into `chore/base-R39.27`; 4-mode KM display parity tests |
| `SC-A6.4` | Custom text & numeric survival status codes | `R39.23` (`87e9db16a`) | Automated pass | Ancestor of `chore/base-R39.27`; survival status code accounting tests |
| `SC-A6.5` | Accounting of blank rows & negative survival times | `R39.23` (`87e9db16a`) | Automated pass | Ancestor of `chore/base-R39.27`; blank/negative survival input accounting tests |
| `SC-A7.1` | Power Studio unequal allocation ratio & single pooled SD | `R39.25` (`2e96a83b8`) | Automated pass | Merged into `chore/base-R39.27`; R oracle (`r=1,2,3,0.5`), extreme ratio floor, AccessKit readout |
| `SC-A7.2` | Reproducible `seed: u64` across XY, Column & headless 2×2 | `R39.26` (`50970bddf`) | Automated pass | Merged into `chore/base-R39.27`; zero redraw on recalc/reopen, no Monte Carlo desktop copy |

## 3. Requirement Evidence Matrix (`EW-A01`–`EW-A14`)

| ID | Summary | Owner Commit | Status | Verification Evidence |
|---|---|---|---|---|
| `EW-A01` | Carry Row Titles through interpolated unknown results | `R39.5` (`5b92b63c4`) | Automated pass | Merged into `chore/base-R39.27`; duplicate `[row N]` disambiguation & CSV export |
| `EW-A02` | Import Preview: headers, variable types, parse errors | `R39.1` (`7fb3e06ea`) | Automated pass | Ancestor of `chore/base-R39.27`; import preview tests |
| `EW-A03` | Explicit missing/excluded sentinels in Paste & File Import | `R39.2` (`2efde8f75`) | Automated pass | Ancestor of `chore/base-R39.27`; sentinel token mapping tests |
| `EW-A04` | CSV/TSV export excluded-value modes | `R39.3` (`18180c08a`) | Automated pass | Re-verified in `R39.27` (`marked` keeps `46*`, `blank` warns `excluded_flags_dropped`) |
| `EW-A05` | CSV/TSV export header-title toggle | `R39.3` (`18180c08a`) | Automated pass | Re-verified in `R39.27` (`include_column_titles: false`) |
| `EW-A06` | Warn before formula overwrites manual data | `R39.4` (`2590387f5`) | Automated pass | Merged into `chore/base-R39.27`; formula overwrite guard tests |
| `EW-A07` | Searchable variable & function lists in formula editor | `R39.4` (`2590387f5`) | Automated pass | Merged into `chore/base-R39.27`; variable insertion tests |
| `EW-A08` | Editable two-way ANOVA column factor name | `R39.14` (`9de00bd05`) | Automated pass | Merged into `chore/base-R39.27`; factorial setup UI tests |
| `EW-A09` | Uniform subtraction-direction & reference-cohort control | `R39.7` (`1ab83d52b`) | Automated pass | Ancestor of `chore/base-R39.27`; direction round-trip re-verified in `R39.27` paired-t CLI/MCP/UI tests |
| `EW-A10` | Editable null proportion ($p_0$) in exact binomial dialog | `R39.11` (`c8f1cdc5e`) | Automated pass | Merged into `chore/base-R39.27`; categorical editor tests |
| `EW-A11` | Subject ID pairing selector on tidy/MV tables | `R39.8` (`ea1cc2041`) | Automated pass | Re-verified in `R39.27` CLI/MCP/UI (`edit.two_group.subj.0` AccessKit `role = "button"`, `enabled = true`, non-empty label) |
| `EW-A12` | Goodness-of-fit expected counts or percentages editor | `R39.11` (`c8f1cdc5e`) | Automated pass | Merged into `chore/base-R39.27`; GoF validation & UI tests |
| `EW-A13` | Pre-specified abnormal test direction in ROC setup | `R39.13` (`2c022eb57`) | Automated pass | Merged into `chore/base-R39.27`; ROC direction persistence tests |
| `EW-A14` | Shared decimal confidence-level input across dialogs | `R39.6` (`167329dbd`) | Automated pass | Ancestor of `chore/base-R39.27`; shared confidence-level entry tests |

Cross-cutting foundation & oracle branches all verified as ancestors of `chore/base-R39.27`:
- `R39.28` (`8bf09399a`), `R39.29` (`a59a01374`), `R39.30` (`01b0fc762`), `R39.32` (`7b0ff9c99`), `R39.33` (`13ab6b3c1`): survival boundary/input, ROC validation, fit uncertainty, and categorical limits oracles.
- `R39.31` (`f4d4e3961`): Public result keys documented and pinned by automation compatibility tests.
- `R39.34` (`1598bb9b1`): Producer calculation provenance recorded and affected advisories surfaced.

## 4. Automated vs. Manual Observations & Open Exceptions

- **Automated checks passed (on `test/R39.27-scientific-desktop-baseline`):**
  - `group_references::scientific_baseline_import_pair_analyse_exclude_save_reopen_export_matches_across_clients`
  - `stats_modals_option_effectivity::scientific_baseline_reopened_paired_analysis_matches_ui_inspect_and_direction`
  - `cargo xtask ci quick --direct` results recorded in the PR handoff summary below.
- **Manual checks still required before final release (`R10.24` / `R14.9`):**
  - Physical print-size visual review (89 mm single-column / full-width journal figures) on macOS, Windows, and Linux.
  - Native screen-reader walkthrough (VoiceOver / NVDA / Orca) over `EditAnalysisParameters` subject-ID pairing and `Power Studio` unequal-allocation readouts.
  - Full combined release-candidate integration check with the `R38.*` figure baseline (`R38.17`).
