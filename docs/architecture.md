# Architecture

CurveBook is organized as a strictly layered Rust workspace (`L0` through `L7`). `cargo xtask layers` parses `cargo metadata` on every CI run and rejects upward dependencies, undeclared sideways dependencies, `curvebook-testkit` outside `[dev-dependencies]`, external suite crates (`craft-*`), and any UI/windowing crate (`egui`, `eframe`, `winit`, `rfd`, `bevy*`) below `L6`; it also rejects raw process spawning outside `crates/platform/src/`.

```mermaid
flowchart TD
    L7["L7 Apps: curvebook, curvebook-cli"]
    L6["L6 Front-Ends: ui-os, ui-egui, mcp"]
    L5["L5 Session & Navigation: engine, ui-nav"]
    L4["L4 Interactive Tools & Localization: tools, i18n"]
    L3["L3 Rendering & File I/O: render, format-core, format-pzfx, format-archive, format-xlsx, format, svg, pdf"]
    L2["L2 Scientific Engines: transform-core, transform-curve, transform-formula, transform, stats, fit, text, chart-core, chart"]
    L1["L1 Pure Project Model: doc"]
    L0["L0 Foundations: math, palette, platform"]

    L7 --> L6
    L6 --> L5
    L5 --> L4
    L4 --> L3
    L3 --> L2
    L2 --> L1
    L1 --> L0
```

## Layers

### L0 — Numerical & Color Foundations
- **`curvebook-math`**: Pure IEEE-754 numerical primitives, compensated summation (Kahan/Neumaier), special functions (`ln_gamma`, regularized incomplete beta $I_x(a,b)$ and gamma $P(a,x)$, `erf`/`erfc`, Student *t*, Snedecor *F*, $\chi^2$, normal CDF/quantile), QR/SVD/Cholesky dense linear algebra for design matrices and Jacobians, and deterministic PRNG helpers for Monte Carlo / permutation tests.
- **`curvebook-palette`** *(may depend on `math`)*: Perceptual color spaces (sRGB, linear RGB, OkLab/OkLCH), print CMYK conversion, colorblind-safe scientific palettes (Okabe–Ito, Viridis, Cividis, Paul Tol), and color-vision-deficiency simulation matrices.
- **`curvebook-platform`**: OS shims kept out of the headless core: atomic temp-file + sync + rename writes (`fs.rs`), bounded subprocesses with cleaned environments (`process.rs`), and `WorkdirGuard` / `PathResolver` path confinement (`path_guard.rs`).

### L1 — Pure Document & Sheet Model
- **`curvebook-doc`**: Immutable/serializable value types representing a CurveBook project:
  - **Data sheets** across the eight experimental table archetypes (`Xy`, `Column`, `Grouped`, `Contingency`, `Survival`, `PartsOfWhole`, `MultipleVariables`, `Nested`), typed cells (numeric `f64`, censored/missing states, excluded-value masks, text/categorical columns with role-inference and level-ordering metadata), replicate subcolumn configurations (`N` raw replicates vs. pre-summarized `Mean + SD/SEM/N` or `Mean + Upper/Lower error`), and provenance-tracked **`LinkedDataRegion`** bindings (internal cross-table links, reactive transpose slices, and external file links).
  - **Info sheets & Floating notes** (structured laboratory metadata, constants hookable into equations/titles, freeform notes, plus collapsible `FloatingNote` callouts attachable to any sheet).
  - **Analysis specs & Result sheets** (parameterized statistical or curve-fitting specifications referencing upstream data/result sheets by stable `SheetId`, auto-derived vs. user-pinned sheet titles, and structured tabular/diagnostic outputs).
  - **Graph specs & Layout specs** (first-visit initialization state, data-series bindings, axis models, error-bar styles, regression curve overlays, pairwise comparison brackets, annotations, and multi-graph + live-table publication page layouts).

### L2 — Scientific Domain Engines
- **`curvebook-transform-core`**: Shared transform error types (`TransformError`), hook/context resolution (`TransformContext`), summary-tab/warning builders (`TransformOutput`, `WarningAggregator`), coordinate remapping, and `DataSheet` plumbing.
- **`curvebook-transform-curve`**: Curve calculus (trapezoidal & windowed Area Under the Curve with Bailer SE, Savitzky–Golay / moving-average / LOWESS smoothing, differentiation, cumulative integration) and model-free XY curve fitting (natural cubic spline, Akima subspline, Reinsch smoothing spline, Cleveland LOWESS, point-to-point interpolation).
- **`curvebook-transform-formula`**: Calculated-variable formula parser, AST, vectorized/window evaluator (`OVER`, `WHERE`, `FILTER`, `ORDER BY`, `ROWS`), and topological DAG solver.
- **`curvebook-transform`**: Data transformations ($Y = \log_{10}(Y)$, Hill/logit/probit transforms, baseline subtraction, `[0, 100%]` normalization, transpose, pruning, and binning) producing derived result tables.
- **`curvebook-stats-core`**: Shared statistical core types (`StatsError`), assumption checklist helpers, tabular builders, multiplicity procedures (Dunnett, Tukey, Šídák, Bonferroni, Holm–Šídák, Benjamini–Hochberg/Krieger–Yekutieli FDR), exact discrete minimum-*P* bounds, linear-predictor formula compilation, and pure statistical primitives (Shapiro–Wilk normality, trimmed/pooled summaries, Levene variance core, Spearman rank correlation).
- **`curvebook-stats-anova`**: One-, two-, three-, and *N*-way factorial ANOVA, general *k*-group ANCOVA, repeated-measures sphericity corrections (Mauchly, Greenhouse–Geisser, Huynh–Feldt), mixed-effects REML (`CompoundSymmetry`, `AR(1)`, `Unstructured`, `MultiVc` with Satterthwaite & Kenward–Roger *df*), nested hierarchical ANOVA / nested *t*-test, nonparametric rank-based ANOVA (Kruskal–Wallis, Friedman), post-hoc multiple-comparison families, and effect sizes with noncentral-*F* confidence intervals.
- **`curvebook-stats-categorical`**: Contingency tables (`chi2`, Fisher's exact `2x2` & `RxC`, Barnard's unconditional exact, Cochran–Armitage trend, McNemar paired), stratified `2 x 2 x K` Cochran–Mantel–Haenszel with Breslow–Day / Tarone homogeneity, inter-rater agreement (Cohen's & Fleiss's kappa), exact binomial tests and CIs (Clopper–Pearson, Wilson, Agresti–Coull), `2 x 2` effect ratios & Altman NNT (Baptista–Pike, Koopman, Newcombe), DeLong / Hanley–McNeil / Newcombe ROC curve analysis, and frequency distribution / histogram binning.
- **`curvebook-stats-regression`**: Multiple linear (OLS/WLS with Type I/III partial *F*, VIF, leverage, Cook's *D*, DFBETAs, HC1 sandwich covariance), multiple logistic, Poisson / quasi-Poisson, and negative binomial (NB2) GLMs with Venzon–Moolgavkar profile-likelihood CIs and out-of-sample predictions, standalone simple binary logistic regression, and Passing–Bablok method-comparison regression.
- **`curvebook-stats`**: Parametric and nonparametric hypothesis tests, descriptive statistics, normality/lognormality tests, outlier detection (Grubbs, ROUT), Kaplan–Meier & Cox survival analysis, power & sample size, and multivariate methods (PCA, MANOVA, clustering, multiple imputation); re-exports `curvebook-stats-core`, `curvebook-stats-anova` (`anova`), `curvebook-stats-categorical` (`categorical`, `frequency`, `roc`), and `curvebook-stats-regression` (`glm_ext`, `regression`, `simple_logistic`).
- **`curvebook-fit`**: Nonlinear and linear least-squares / robust regression engine: damped Levenberg–Marquardt with analytical or forward/central-difference Jacobians, differential weighting ($1/Y$, $1/Y^2$, $1/X$, Poisson), Cauchy/ROUT robust loss, box/equality/shared global parameter constraints, AICc and extra-sum-of-squares *F* model comparison, replicate test for lack of fit, confidence/prediction bands, and asymptotic vs. profile-likelihood confidence intervals.
- **`curvebook-text`**: Scientific text shaping and measurement (axis tick notation $10^{-6}$, inline superscripts/subscripts, Greek symbols, optional embedded SIL OFL fonts via `CURVEBOOK_FONTS_DIR` gated behind the `bundled-fonts` Cargo feature).
- **`curvebook-chart-core`** *(may depend on `transform`, `stats`, `fit`, `text`)*: Core device-independent 2D scene IR (`ChartScene`), figure typography/style tokens, axis scales/breaks/ticks, XY/column/grouped/nested/survival/contingency/parts-of-whole/histogram compilers, error bars, fitted regression overlays, legends, and significance brackets.
- **`curvebook-chart`** *(may depend on `transform`, `stats`, `fit`, `text`, `chart-core`)*: Multivariate bubble/categorical plots, all diagnostic plot subtypes, multi-panel publication `LayoutSheet` scene compilation with protrusion/origin equalization, and the unified `compile_graph` / `compile_layout` entry points (re-exporting `curvebook-chart-core`).

### L3 — Rendering & Persistence
- **`curvebook-render`**: Deterministic CPU rasterizer and compositor for compiled chart scenes and multi-panel page layouts (PNG/TIFF/EMF exports and golden snapshots). The desktop host (`apps/curvebook`) uploads this CPU RGBA chart/layout output as an `egui` texture (`canvas_view.rs`).
- **`curvebook-format-core`**: Core `.curvebook` / `.cbtemplate` ZIP and `.curvebook.d/` unpacked archive I/O, schema migrations (`MIGRATION_STEPS`), ZIP/XML/CSV/TSV codecs, image-asset ingestion, embedded thumbnail extraction, bounded `ImportReport`/`FormatError` diagnostics, and shared import/preflight/rich-text foundations.
- **`curvebook-format-pzfx`**: Clean-room `.pzfx` XML importer and deterministic data-only `.pzfx` exporter (`preflight_pzfx_export`, `export_pzfx_bytes`, `PZFX_FEATURE_CORPUS_COVERAGE`, `compare_pzfx_data_layer`).
- **`curvebook-format-archive`**: Clean-room external `.prism` ZIP container importer, analysis translator, preview ingestor, and deterministic data-only `.prism` structural writer (`preflight_archive_export`, `ANALYSIS_MAPPINGS`).
- **`curvebook-format-xlsx`**: Pure-Rust OOXML workbook (`.xlsx`) importer (lazy ZIP indexing, merged-cell and date-epoch normalization, bounded cell budgets) and clean-room ECMA-376 `.pptx`/`.docx` package writers.
- **`curvebook-format`**: High-level format adapters (`FormatRegistry`), facade re-exports for `format-core`, `format-xlsx`, `.pzfx`, and `.prism` crates, crash-recovery `ops.journal` WAL (`recovery/`), `.cbplate`, `preferences.json` / batch manifests, and persisted JSON schema generation.
- **`curvebook-svg`**: Lossless vector SVG serializer for single graphs and multi-panel layouts (preserving editable `<text>` or optional outlined glyphs).
- **`curvebook-pdf`**: Direct PDF 1.7 vector writer for journal submission figures and print layouts.

### L4 — Interactive Tools & Localization
- **`curvebook-tools`**: Stateful pointer/keyboard interaction controllers for spreadsheet range selection, data brushing/exclusion, graph object dragging, significance-bracket drawing, axis-break placement, and page-layout alignment guides, plus the `Cursor` catalog verified against `crates/tools/src/cursors.toml`.
- **`curvebook-i18n`**: OS-free localization catalog registry compiled from `crates/i18n/locales/catalog.tsv` (`17` registered BCP-47 locales, binary-searched `CATALOG`, `LocalePreset` regional number/CSV conventions, placeholder-token verification, and Beta/RTL locale normalization policy).

### L5 — Engine & Reactive Recalculation
- **`curvebook-engine`**: Owns the live `Session`, undo/redo transaction log, topological dependency graph (`DataSheet -> LinkedDataRegion / Transform / Analysis -> ResultSheet -> Graph -> Layout`), incremental dirty-node invalidation and recalculation, in-place analysis parameter updates and cross-family dataset retargeting (`Change Data Analyzed`), typed workflow services (`curvebook-engine::services`), and the JSON-serializable command dispatcher shared identically by the GUI, CLI, `--control` TCP server, and MCP server.
- **`curvebook-ui-nav`**: UI-toolkit-free (`L5`, zero `egui`, zero `engine`, OS-free) workspace navigation, family dependency tree, Welcome / New Table + Clone Pipeline wizard state, built-in tutorial sample fixtures, and `frizbee`/`unicode-normalization` scientific search matching (`workspace_nav`, `search_match`). Re-exported by `curvebook-ui-egui`.

### L6 — Thin Front-Ends
- **`curvebook-ui-os`**: Host OS integration adapters (`os_integration` multi-flavor pasteboard bundles, `lp`/`lpr` & XDG print portal spoolers, exact-match allowlisted external URL launcher, injectable `PlatformClipboardAdapter`/`PlatformFileDialogAdapter`/`PlatformUrlOpener` traits + test stubs, and bounded host/`CURVEBOOK_FONTS_DIR` SFNT `font_discovery`), isolated from `egui` widget state.
- **`curvebook-ui-kit`**: Pure, cycle-free `egui` UI foundation primitives (zero dependency on `curvebook-engine` or `curvebook-ui-egui`): OKLab/OKLCH theme derivation (`theme.rs`), WCAG 2.2 AA/AAA semantic tokens (`tokens.rs`), declarative SVG icon/thumbnail registry, bounded `quick-xml` subset parser, `curvebook-render` rasterizer, and pixel-snapped texture cache (`icons/`), `ThumbnailGlyphKind` (`thumbnail_glyph.rs`), `EguiMemoryGc` (`memory_gc.rs`), responsive layout metrics (`layout.rs`), `ZLayer` ordering (`z_layer.rs`), and pixel-snapping helpers (`snap.rs`).
- **`curvebook-ui-egui`**: Declarative `egui 0.38` desktop shell (`UiApp` session/state host, `egui_shell/*` top chrome, `Navigator`/`Family` dock, multi-mode `CenterStage`, `TrailingDock` inspector/studio, and modal hosts using `FormCtx` in `egui_shell/form_ctx.rs` for unified layout, `FrameInspectMeta`, and AccessKit parity), `UI_COMMANDS` registry (`menus/ui_commands.rs`) with curated 10-menu specification (`menus/menu_bar.rs`), OKLab/OKLCH token palettes and priority-overflow toolbar (`theme.rs`, `egui_shell/top_bar_fit.rs`, governed by [`docs/design-language.md`](design-language.md)), compiled externalized multi-locale `catalog.tsv` + Beta/RTL policy (`curvebook-i18n`, re-exported via `i18n.rs`), `egui::accesskit`-projected `ui.inspect` (`inspect.rs`) and semantic action dispatch (`egui_shell/inspect_bridge/`), shared `--control` wire/screenshot/tab contract helpers (`egui_shell/control_bridge.rs`) and TCP framing/host routing (`control_io/host_routing.rs`), pure-Rust CPU tessellation rasterizer and theme specimen renderer (`egui_shell/{rasterizer.rs,specimen.rs}`), and automated human-path/layout geometry verification (`EguiHumanPathDriver`, `WorkflowRun`, `tests/zz_overlap_probe.rs`). Contains zero statistical math; every user intent commits once per settled frame through `curvebook-engine::services` or typed `EngineCommand` dispatch (`Session::execute_typed`). The legacy manual `LayoutTree` software compositor (`compositor.rs`, `layout/paint.rs`) was retired in `R15.5`.
- **`curvebook-mcp`**: Headless Model Context Protocol server over stdio exposing project inspection, data entry, statistical analysis execution, curve fitting, and SVG/PDF/PNG figure rendering to AI coding and research agents, plus the `gui` toolset (`tools/live_control.rs`) that drives `UiApp` in process or over a `--control` TCP session (see [mcp.md](mcp.md)).

### L7 — Executables & Workspace Tooling
- **`apps/curvebook`**: Native desktop binary (`macOS`, `Linux`, `Windows`; no browser/WASM host): `DesktopHostRuntime` (`desktop_host/{mod.rs,file_ops.rs,recovery.rs,routing.rs}`) owns the `UiApp` session, native file/template/export flows, crash recovery, and host routing; `live_control.rs` (`LiveControlBridge`, `LiveControlChannel`) serves the `--control` TCP live-window bridge backed by `curvebook_ui_egui::egui_shell::control_bridge`; `gui_window.rs` (`run_native_desktop`, `CurveBookNativeApp`) runs stock `eframe`/`egui 0.38` (`wgpu` + AccessKit) with `rfd` native file dialogs and `mac_menu.rs` (`muda` macOS menus, `R15`).
- **`apps/curvebook-cli`**: Headless batch CLI, format converter, analysis runner, and `mcp` subcommand host (backed by `curvebook-engine::services`).
- **`xtask`**: Workspace task runner (`default = []`: `curvebook-platform` as its sole non-optional workspace crate, plus `crc32fast`, `flate2`, `png`, `semver`, `serde_json`; opt-in `docs-site` and `interop-corpus` Cargo features enable optional workspace crates and `pulldown-cmark` for registry/docs-site and external interop-corpus pipelines) enforcing formatting, clippy, tests, layer rules, asset attribution, clean-room checks, brand hygiene, telemetry/secrets/licence gates, design-token drift checks, generated-doc sync (`commands`, `schemas`, `ui-commands`, `docs-site`), and macOS `.app` / Windows MSIX bundling. Run `cargo xtask --help` for the full list.
