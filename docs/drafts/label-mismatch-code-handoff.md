# Handoff: app text and output that do not match the code

Written 2026-12-30 against `main` at `2916e3658`.

| | |
|---|---|
| Documentation | Corrected in the same pull request as this file |
| Code | Nothing changed. Every item below is open |
| How it was checked | By reading the code. The app was not run, so reproduce each item first |

**Who should do this:** a fresh session, working from this file alone. The pages under `docs/reference/` describe what the app does today. If a fix changes behaviour, search them for it and update what they say in the same pull request.

Paths starting with `shell/` are under `crates/ui-egui/src/egui_shell/`.

## Fix first: can mislead about results or files

### 1. A curve that was never fitted says "Converged"

- **Where:** `crates/fit/src/solver/fit.rs:300` and `:373` set the status; `crates/fit/src/result/tabs.rs:450` prints it.
- **Problem:** Plotting a function from entered parameters prints `Status: Converged`, with R², DF, RSS and 0 iterations.
- **Needed:** Say that no fit was run, and leave out fit statistics that have no meaning here.

### 2. The import wizard calls working links broken

- **Where:** `shell/import_wizard/wizard_stages/source.rs:127`; colours come from `crates/doc/src/link_types.rs:160`.
- **Problem:** The label is chosen from the source type, not the link's state. A working link to a result sheet that cannot be analysed further reads "Broken link (red)". A live link to an external file reads "Static copy (neutral)".
- **Needed:** Name the source type, and say "broken" only when the link is broken.

### 3. "Selected pairs" in factorial ANOVA has no way to select pairs

- **Where:** `shell/stats_modals/factorial_question.rs:326`.
- **Problem:** Choosing it compares the first two levels of the factor. No control shows or changes that. One-way ANOVA has a picker (`shell/stat_anova_modal/multiple_comparisons.rs:191`), and so does the separate preselected cell pairs mode.
- **Needed:** Add a picker, or remove the option until there is one.

### 4. Dunn comparisons appear after choosing no follow-up

- **Where:** `crates/stats-anova/src/sheet/one_way/mod.rs:187` and `:226`.
- **Problem:** With no follow-up selected, Kruskal–Wallis still prints uncorrected Dunn comparisons for every pair.
- **Needed:** Print no comparisons for "None". Keep uncorrected Dunn for an explicit uncorrected choice, which currently shares the same branch.

### 5. "Graph ranks" does not match the Wilcoxon test

- **Where:** `crates/ui-state/src/dialogs_canvas/edit_params/commit_intents.rs:90`; the test is called at `crates/stats/src/two_group/sheet/mod.rs:759`.
- **Problem:** The graph leaves out zero differences before ranking, but the test includes them (Pratt 1959). If any pair is tied, the graphed ranks do not add up to the reported W+ and W−. The code comment says they do.
- **Needed:** Rank the same way as the test. Add a test with one zero difference. The one-sample branch at line 115 looks the same; check it too.

### 6. K-means runs when the label says it will not

- **Where:** `shell/stats_modals/mv_design.rs:496`; `crates/stats-multivariate/src/multivariate/sheet/mod.rs:356`.
- **Problem:** The label says "0 = hierarchical only". With 0, the code still sweeps K-means, picks the count with the best silhouette and reports it.
- **Needed:** Either make 0 skip K-means or label it as automatic. `multivariate.md` now says automatic.

### 7. "Graph differences" graphs raw values

- **Where:** `shell/stats_modals/two_group.rs:393`.
- **Problem:** It makes a before–after graph of the raw values, not of the differences.
- **Needed:** Graph the differences, or rename the option.

### 8. Save As is described as saving a copy

- **Where:** `crates/ui-egui/src/menus/menu_bar.rs:118`; `crates/i18n/locales/catalog.tsv:641`.
- **Problem:** The open project switches to the new file (`apps/curvebook/src/desktop_host/runtime.rs`), so later saves go there.
- **Needed:** Reword the text. The behaviour is normal for Save As.

### 9. Retained components do not limit scores and loadings

- **Where:** `crates/i18n/locales/catalog.tsv:2822`; tables in `crates/stats-multivariate/src/multivariate/sheet/pca_pcr.rs`.
- **Problem:** The tooltip says the choice applies to scores, loadings and the PCR model. Only PCR uses it.
- **Needed:** Reword the tooltip, or limit the tables.

## Wrong labels: change the text or add what it promises

| Where | It says | What happens |
|---|---|---|
| `shell/stats_modals/stat_params_tabs.rs:209` | Residual QQ plots are enabled automatically | None are made for ANCOVA, GLM, Passing–Bablok, simple logistic or Bland–Altman |
| `shell/stat_anova_modal/options_diagnostics.rs:56` | One-way ANOVA gives residuals and Q–Q quantiles | The results contain neither |
| `shell/fit_modal/output.rs:196` | One checkbox for the normality and runs tests | It controls normality only; the runs test always runs (`crates/fit/src/result/nonlinear.rs:291`) |
| `shell/stats_modals/factorial_mv.rs:88` | Reports omega-squared | Factorial results do not contain it |
| `shell/stats_modals/factorial_mv.rs:50` | Offers Type I, II and III sums of squares | Only I and III exist |
| `shell/stats_modals/contingency.rs:206` and `:376`, `catalog.tsv:2902` | Wilson–Brown interval | The code computes the plain Wilson score interval |
| `catalog.tsv:50` | Clusters standardized variables | Rows are clustered on raw values; only columns are standardized |
| `shell/data_grid/multi_archetype/context_menus.rs:173` | Style Selected Points on Graph | Styles the clicked cell or row and ignores the selection |
| `shell/data_grid/multi_archetype/context_menus.rs:188` | Show Row Titles on Graph | Adds one text box for the clicked row, not placed beside its point |
| `shell/trailing_studio/graph_inspector/data_tab/advanced.rs:329` | Horizontal Nudge on column, grouped and survival graphs | Only XY graphs move |
| `crates/chart-core/src/column_grouped/brackets_cld.rs:1254` | Four bracket styles | Horizontal graphs always draw square brackets |
| `crates/ui-os/src/os_integration/printing.rs:119` and `:430`, `catalog.tsv:3565` | Opens the native print dialog | macOS opens Preview and Windows opens the default PDF app |
| `crates/chart-core/src/column_grouped/nested.rs:215` | Use a SuperPlot view | There is none. Tests pin the wording (`crates/chart/tests/chart_suite/xy_col.rs:3537`, `:3556`) |
| `crates/ui-state/src/dialogs_canvas/graph_type.rs:51` | Point-to-point or spline curve | Always straight lines, with no control to change it |
| `crates/ui-state/src/dialogs_canvas/graph_type.rs:68` | Tukey / Min-Max | Always Tukey |
| `crates/ui-state/src/dialogs_canvas/graph_type.rs:82` | Beeswarm or aligned points | No aligned-points choice |
| `catalog.tsv:776` | Can override row labels | The dialog has no such control |
| `shell/app_modals/help_modals.rs:595` | Save preferred methods as defaults | Among analyses, only Descriptive Statistics can be saved |
| `crates/engine/src/cmd/command_groups_core.rs:928` | Menu path `Insert/Simulate Data` | No such menu item. Fix it here and run `cargo xtask commands`; `docs/commands.md:670` is generated |
| `crates/doc/src/analysis/biostats_anova.rs:674` | Fisher's test uses a network generalization above 2×2 | It uses 10,000 seeded Monte Carlo draws. Check whether a generated schema repeats this |

`catalog.tsv` is `crates/i18n/locales/catalog.tsv`. Every text change there needs all locales.

## Unclear labels: low priority

- `shell/stats_modals/descriptive_outlier.rs:491`: "Iterative outlier removal" only lists outliers; the data stay unchanged.
- `catalog.tsv:1845`: "Heatmap Labels & Borders" has a tile gap but no border control.
- `catalog.tsv:3626`: "95% confidence bands" are drawn as dashed lines by default, not as a filled band.

## Decisions for the maintainer

- **Direction of paired differences.** The estimation plot shows second minus first, while the *t* test reports first minus second. The plot's axis states its direction, and a code comment shows this is deliberate, so it is not a labelling error. Decide whether both should use one direction.
- **Features that work only by command.** The pages now say "automation only". Adding a desktop control is new work that needs its own reason and roadmap item. The main ones are:
  - **Analyses:** combined Brown–Forsythe and Welch ANOVA, the Cox–Snell, martingale and deviance residuals, and Monte Carlo studies
  - **Curve fitting:** ROUT Q, 1/X and general power weighting
  - **Graphs:** spline and staircase lines, whisker rules, and five diagnostic graphs

## Working rules

- Items 4 to 6 change statistical output or its graph, so they need an independent reference value and tests (`D1` in `AGENTS.md`).
- Use small pull requests, for example one for the results items, one for label text and one for graph controls.
- For each text fix, search the tests for the old wording first.
- Not checked: whether `ImportReshapeMode::ByColumns`, `row_title_column` and the Welcome Hub inputs in roadmap item `R34.6` are still missing. That roadmap line was left as it was.
