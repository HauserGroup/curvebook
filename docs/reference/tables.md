# Data tables, calculated variables and transforms

<!-- Audience: Tier 2 Technical Reference (reference) — exhaustive table archetypes, subcolumn schemas, formula syntax, transforms, and import options belong here; link to Tier 1 guides (desktop-gui.md) for scientist walkthroughs. -->

This reference covers CurveBook's eight typed table archetypes, subcolumn modes, the formula language for `=` Calculated Variables, non-destructive transforms, tabular import options, and microplate mapping. For a hands-on walkthrough of creating a table and entering data, start with [Your first curve fit](desktop-gui.md).

---

## The eight table archetypes {#table-archetypes}

Every data table belongs to one of eight strictly typed archetypes:

| Archetype | Primary purpose | Column and subcolumn layout |
|---|---|---|
| **XY** | Continuous predictor $X$ against response $Y$ (regression, curves, correlation, Bland–Altman, ROC, AUC). | Optional $X$ column plus datasets A, B, … holding raw replicates or summaries. |
| **Column** | Comparing one factor across independent or matched groups (*t*-tests, one-way ANOVA, descriptive statistics, normality, outliers). | One column per group (A, B, …) holding single values, raw replicates, or summaries. |
| **Grouped** | Designs with two or three factors (Row Factor × Column Factor, with an optional third factor). | Row labels form Factor A; dataset columns form Factor B (or B × C). |
| **Contingency** | Cross-tabulated non-negative integer counts ($\chi^2$, Fisher's exact test, risk and odds ratios, McNemar, $\kappa$). | Non-negative whole-number counts in category rows and columns. |
| **Survival** | Right-censored time-to-event outcomes (Kaplan–Meier, log-rank, Gehan–Breslow–Wilcoxon, trend, hazard ratios). | Shared follow-up time column plus one column per cohort (`1` = event, `0` = censored by default). |
| **Parts of Whole** | Proportions that add up to a total (parts-of-whole charts, $\chi^2$ goodness of fit, exact binomial tests). | Single value column paired with slice labels holding counts or percentages. |
| **Multiple Variables** | Tidy observational tables with one row per subject and one column per variable (GLMs, Cox PH, PCA, clustering, multifactor ANOVA). | Typed columns with explicit roles (continuous, categorical, label, or calculated) and custom level order. |
| **Nested** | Hierarchical designs in which fixed treatment groups contain random clusters such as subjects, litters, or wells. | Treatment groups containing subcluster columns, each with subcolumns for technical replicates. |

Additional structural options:

- **XY predictor modes and Welcome staging:** The optional $X$ column accepts numeric values, dates, a sequence, or elapsed times, or can be omitted. On **Welcome › New Data Table**, XY tables present primary X formats (**Numbers**, **Numbers + X Error**) and raw Y replicate entry first, while specialist X formats (**More X formats**: Dates, Elapsed, Sequence) and the six pre-summarized Y error formats (**Summary error formats**) stay in collapsible disclosures (showing the active choice when collapsed). **Parts of Whole** sits under **Additional table types**.
- **Column designs:** A Column table can hold unpaired replicates, paired or repeated measures, or precomputed error values, with optional row titles.
- **Multiple Variables columns:** Each variable column holds either entered values or a live `=` calculated formula. CurveBook infers column roles automatically, and you can override roles or categorical level ordering at any time.
- **Nested two-tier hierarchy headers and live unit-count pill:** Nested tables display a two-tier header placing Tier-1 **Group** headers directly above Tier-2 **Biological Unit** subcolumn headers (with **Technical Replicates** on the row axis). A live summary pill pinned at the top of the table (`n = <units> biological units across <groups> groups · <measurements> technical measurements`, compacting automatically in narrow windows) stays visible while scrolling horizontally and counts only active finite numeric measurements, excluding blank, text, non-finite, and excluded cells so biological *n* stays distinct from technical sub-replicates.

### Subcolumn modes and pre-summarized entry {#subcolumn-modes}

Continuous tables (**XY**, **Column**, **Grouped**, and **Nested**) support these subcolumn modes:

| Mode | Subcolumns | Interpretation | Analysis compatibility |
|---|---|---|---|
| **Single (Y)** | 1 | One value per row or cell. | All standard analyses. |
| **Replicates** | 1 to 512 | Individual raw technical or biological replicates. | Full support for parametric and nonparametric analyses, normality, residuals, and robust/ROUT fits. |
| **Mean / SD** | 2 (Mean, SD) | Pre-summarized mean and SD, without sample size $N$. | Plotting and extracting central values. |
| **Mean / SEM** | 2 (Mean, SEM) | Pre-summarized mean and SEM, without sample size $N$. | Plotting and extracting central values. |
| **Mean / SD / N** | 3 (Mean, SD, N) | Pre-summarized normal moments. | Parametric *t*-tests, one-way/Welch/Brown–Forsythe ANOVA, regression, and descriptive moments. |
| **Mean / SEM / N** | 3 (Mean, SEM, N) | Mean, standard error ($\text{SD} = \text{SEM}\sqrt{N}$), and $N$. | Same routines as **Mean / SD / N**. |
| **Mean / %CV / N** | 3 (Mean, %CV, N) | Mean, %CV ($\text{SD} = |\text{Mean}|\cdot\%\text{CV}/100$), and $N$. | Same moment reconstruction and plotting as **Mean / SD / N**. |
| **Mean / -Err / +Err** | 3 (Mean, −Error, +Error) | Mean with lower and upper error spans. | Plotting and extracting central values. |
| **Mean / Lower / Upper** | 3 (Mean, Lower, Upper) | Mean with explicit lower and upper bounds. | Plotting with explicit error bounds. |
| **Median / Q1 / Q3** | 3 (Median, Q1, Q3) | Median and interquartile range bounds. | Box plots and error bars. |

Notes on switching modes and compatibility:

- **Changing subcolumn mode after creation:** On XY, Column, and Grouped tables (unless frozen), reshape subcolumns in place from **Change › Convert Table Type…** or the **Table Inspector**, with full atomic undo. Adding replicates preserves existing cells; shrinking subcolumns or changing semantics previews any dropped cells or exclusions and requires confirmation.
- **Analyses that need raw replicates:** Normality tests, ROUT and Grubbs outlier detection, and rank tests (such as Kruskal–Wallis and Mann–Whitney) reject pre-summarized modes with an insufficient-data error.
- **Analyses that need moments:** Analyses that require raw replicates or `(Mean, SD, N)` moments reject modes that omit $N$ (**Mean / SD**, **Mean / SEM**, **Mean / -Err / +Err**, **Mean / Lower / Upper**, and **Median / Q1 / Q3**).
- **Replicate stacking:** Replicate subcolumns can be plotted or summarized side by side or stacked.

---

## `=` calculated variables and formula language {#calculated-variables}

Data tables can hold live `=` calculated formulas (on Multiple Variables tables, click a variable header or choose **Insert › Calculated Variable**). CurveBook parses each formula into a verified syntax tree, evaluates it, and tracks its upstream column dependencies. You can unlink a calculated column to turn its computed values into ordinary editable cells while preserving undo history and marking downstream analyses for recalculation.

### Formula references and constants {#formula-references}

- **Prefix:** Formulas begin with `=`. CurveBook strips the leading `=` before parsing.
- **Column and cell references:**
  - Use bare identifiers (`Conc`, `logConc`, `Ctrl_1`) or bracketed names (`[Blank Sub]`) to refer to columns or variables by title.
  - Use `col("Title")` or `col(idx)` to look up a column explicitly by quoted title, 0-based index, or column letter.
  - Use `Info("Key")` to read an experiment constant from a linked Info sheet.
  - Use `$row` (1-based row number) and `$index` (0-based row index) for row positions.
  - On XY and Survival tables, `X` and `Y` refer to the archetype's primary columns.
- **Built-in constants:** `pi`, `e`, `tau` ($2\pi$), `true` (`1.0`), `false` (`0.0`), and `nan` (missing). A column with a matching title takes precedence over `pi`, `e`, or `tau` (checking an exact case-sensitive match for `e` first).
- **Circular dependencies:** References between columns form a directed acyclic graph. A self-reference or cycle across columns is rejected with a circular-dependency error.

### Operators and three-valued logic {#formula-operators}

| Precedence | Operators | Meaning |
|---:|---|---|
| Highest | `^` | Exponentiation (right-associative; domain errors propagate as missing). |
| Unary | `+`, `-`, `!` | Sign change and logical NOT (`!` maps missing to missing, `0` to `1`, nonzero to `0`). |
| Multiplicative | `*`, `/`, `%` | Multiplication, division (a `0` divisor gives missing), and remainder. |
| Additive | `+`, `-` | Addition and subtraction. |
| Comparison | `<`, `<=`, `>`, `>=`, `==`, `=`, `!=`, `<>` | Numeric ordering and numeric or text equality (missing operands give missing). |
| Unary word | `NOT` | Word negation; binds more loosely than comparisons (`NOT x == 0` parses as `NOT (x == 0)`). Arithmetic on a negated condition uses its result: `not(x > 5) * y` parses as `(NOT (x > 5)) * y`. Written without a space, `not(...)` works like a function: `not(x + y) * 2` negates `x + y` first. |
| Conjunction | `&&`, `AND` | Strong Kleene three-valued AND (`false && Missing` → `false`; `true && Missing` → `Missing`). |
| Disjunction | `\|\|`, `OR` | Strong Kleene three-valued OR (`true \|\| Missing` → `true`; `false \|\| Missing` → `Missing`). |

### Supported functions and clauses {#formula-functions}

| Category | Supported functions and syntax |
|---|---|
| Arithmetic, rounding and clamping | `abs`, `sqrt`, `cbrt`, `sqr`, `pow(x, p)`, `mod(x, y)`, `clamp(x, lo, hi)`, `floor`, `ceil`, `round(x[, digits])`, `trunc`, `int`, `sign` / `sgn`, `rad(deg)`, `deg(rad)`, `perc(x)`, `fact(n)`, `pi([n])`, `min(...)`, `max(...)`, `sum(...)`, `mean(...)`. |
| Logarithmic, exponential, trigonometric and hyperbolic | `ln`, `log(x[, base])`, `log10`, `log2`, `exp`, `exp10`, `sin`, `cos`, `tan`, `asin` / `arcsin`, `acos` / `arccos`, `atan` / `arctan`, `atan2` / `arctan2`, `sinh`, `cosh`, `tanh`, `asinh` / `arcsinh`, `acosh` / `arccosh`, `atanh` / `arctanh`. |
| Special and statistical: Gamma, Beta, and polygamma | `gamma`, `lgamma` / `gammaln` / `lngamma`, `igamma(a, x)`, `igammac(a, x)`, `beta(a, b)`, `lnbeta(a, b)` / `betaln`, `ibeta(a, b, x)`, `psi` / `digamma`, `trigamma(x)`, `polygamma(m, x)`, `pochhammer(a, n)`, `lnfact(n)` / `lnfactorial` / `factln`, `lnchoose(n, k)`. |
| Special and statistical: Error, Faddeeva, Voigt, and probability | `erf`, `erfc`, `erfcx(x)`, `erfinv(x)` / `erf_inv`, `erfcinv(q)` / `erfc_inv`, `erfi(x)`, `dawson(x)`, `voigt(x, sigma, gamma)` / `voigt_profile`, `faddeeva_re(x, y)`, `faddeeva_im(x, y)`, `logit(p)` ($p \in (0, 1)$), `probit(p)` ($5 + \Phi^{-1}(p)$, Finney scale), `norm_ppf` / `norm_inv` / `qnorm` / `inv_norm`, `arcsin_sqrt(p)` ($\arcsin\sqrt{p}$ for $p \in [0, 1]$). |
| Special: Lambert W and exponential/trigonometric integrals | `lambertw(x)` / `lambertw0` / `lambert_w0`, `lambertwm1(x)` / `lambert_wm1`, `lambertw0_offset(delta)` / `lambert_w0_branch_offset`, `lambertwm1_offset(delta)` / `lambert_wm1_branch_offset`, `expint_e1(x)` / `e1`, `expint_e1_scaled(x)` / `e1x`, `expint_ei(x)` / `ei`, `expint_en(n, x)` / `expint`, `expint_en_scaled(n, x)`, `si(x)` / `sine_integral`, `ci(x)` / `cosine_integral`. |
| Special: Bessel, orthogonal polynomials, and hypergeometric | `besselj(nu, x)` / `besselj_nu`, `bessely(nu, x)` / `bessely_nu`, `besseli(nu, x)` / `besseli_nu`, `besselk(nu, x)` / `besselk_nu` (real order $\nu$), `besselix(nu, x)` / `besseli_scaled` / `besseli_nu_scaled`, `besselkx(nu, x)` / `besselk_scaled` / `besselk_nu_scaled`, `sph_besselj(n, x)` / `spherical_bessel_j`, `sph_bessely(n, x)` / `spherical_bessel_y`, `sph_besseli(n, x)` / `spherical_bessel_i`, `sph_besselk(n, x)` / `spherical_bessel_k`, `legendre_p(n, x)`, `legendre_p_deriv(n, x)`, `chebyshev_t(n, x)`, `chebyshev_u(n, x)`, `clenshaw_chebyshev(x, c0, ...)`, `laguerre_l(n, x)` / `laguerre_l(n, alpha, x)`, `hermite_h(n, x)`, `hermite_he(n, x)`, `hypgeometricm` / `hyp1f1`, `hypgeometricu` / `confluent_u`, `hypgeometricf` / `hyp2f1`. |
| Text, seeded random values and missing values | `concatenate(...)` / `concat(...)` (text concatenation with a length limit), `gauss(...)` and `rnd(...)` (reproducible seeded random values), `nan` / `null`. |
| Logic and missing values | `if(cond, then_expr, else_expr)` (evaluates only the chosen branch), `isnan(x)`, `isvalid(x)` / `is_defined(x)`, `coalesce(a, b, ...)`, and variadic `and(...)`, `or(...)`, `not(x)`. |
| Whole-column aggregates | `sum`, `mean`, `count` (active numeric cells), `counta` (active non-empty cells), `sd` / `stdev`, `sem` / `stderr`, `var`, `median`, `iqr`, `min_col` / `col_min`, `max_col` / `col_max`, `geo_mean`, `percentile(col, p)` / `quantile(col, p)`. |
| Conditional `*if` aggregates | `countif`, `countaif`, `sumif`, `meanif`, `minif`, `maxif`, `stdevif` / `sdif`, `stderrif` / `semif`. |
| Window functions | `row_number()`, `rank()`, `dense_rank()`, `center(expr)`, `standardize(expr)` / `zscore(expr)`, `cumsum(expr)`, `cumprod(expr)`, `cummean(expr)`, `lag(expr[, offset[, default]])`, `lead(expr[, offset[, default]])`, `diff(expr[, offset])`, `rolling_mean(expr, window)` / `moving_avg(expr, window)`, `rolling_sum(expr, window)`. |

Clause syntax and evaluation rules:

- **Argument order for `*if` aggregates:** Pass `(values, condition)`. `countif` also accepts `countif(condition)`. A row matches when `condition` is finite and nonzero. `countaif` counts active non-empty numeric or text cells that match.
- **Filter clauses:** Use `FILTER (WHERE <cond>)` or `WHERE <cond>` inside aggregates and `OVER (...)` expressions.
- **Window frames:** `OVER ([PARTITION BY ...] [ORDER BY <expr> [ASC|DESC] [NULLS FIRST|LAST]] [ROWS <frame>])` supports `UNBOUNDED PRECEDING`, `<k> PRECEDING`, `CURRENT ROW`, `<k> FOLLOWING`, and `UNBOUNDED FOLLOWING`.
- **Types and missing values:** Values are 64-bit numbers, text, or missing. Date and calendar arithmetic are not yet included. Empty cells, excluded cells, division by zero, out-of-domain inputs (`ln(-1)`, `sqrt(-1)`, `probit(0)`), non-finite intermediate values, and type mismatches all propagate as missing (stored as an empty cell).
- **Special-function arguments:** `besselj`, `bessely`, `besseli`, `besselk`, `besselix`, and `besselkx` accept real orders $\nu$. `polygamma`, `pochhammer`, `expint_en`, `expint_en_scaled`, spherical Bessel functions, and orthogonal polynomials require exact non-negative integer orders within safety bounds; `lnfact` and `lnchoose` require exact non-negative integers. `clenshaw_chebyshev(x, c0, ...)` evaluates $\sum_k c_k T_k(x)$ for one or more coefficients, and `laguerre_l` defaults to $\alpha = 0$ with two arguments. Out-of-domain, non-integer-order, or over-bound calls propagate as missing.

---

## Table transforms, reshaping and simulation {#transforms-and-reshaping}

CurveBook runs transforms as derived operations, so upstream raw data are never overwritten. In the desktop app, reach transforms from **Analyze › Analyze…**, table conversions from **Change › Convert Table Type…**, randomization and sampling from **Change › Randomize Groups…** and **Change › Sample Rows…**, random columns from **Insert › Simulate Distributions…**, and simulated XY curves from **Analyze › Analyze…**. Simulated $2 \times 2$ tables and Monte Carlo studies are available through automation only. For batch and CLI automation commands, see the [CLI and MCP command registry](registry/commands.html).

| Transform or operation | Purpose |
|---|---|
| Math transforms | Applies element-wise transforms to $X$ or $Y$ (logs, powers, logit/probit, linear scaling, or concentration to $-\log\text{M}$). |
| Normalize | Scales each dataset to 0%–100% (or 0.0–1.0) using chosen 0% and 100% anchors. |
| Remove baseline | Subtracts or divides by a baseline (row-wise columns, column means, constant, row-range mean, first-to-last line, OLS trend, or paired controls). |
| Row statistics & fraction of total | Collapses row replicates into totals, means (SD, SEM, %CV, CI, min–max), medians (quartiles/percentiles), or geometric means; computes proportions with Wilson or Clopper–Pearson CIs. |
| Transpose & select-and-transform | Swaps rows and columns, filters rows by a condition, adds derived columns, or keeps a column subset. |
| Extract & Rearrange | Reshapes a Multiple Variables table into XY, Column, Grouped, or Contingency using explicit variable roles. |
| Curve calculus & AUC | Computes derivatives, cumulative integrals, smoothing (moving average, Savitzky–Golay, LOWESS), or trapezoidal area under the curve. |
| Archetype conversion | Converts non-destructively between Column, Grouped, XY, Multiple Variables, and Contingency with a lossiness preview. |
| Microplate mapping | Maps 96-well or 384-well grids, sheets, or analyzable results into typed tables that retain source well IDs. |
| Tidy long-to-wide pivot | Reshapes long-format rows into replicate subcolumns of an XY, Column, or Grouped table. |
| Randomization & row sampling | Seeded complete or permuted-block group allocation (with ARRIVE metadata) and uniform or stratified row sampling. |
| Simulation & Monte Carlo | Seeded random columns, noisy XY curves, or $2 \times 2$ contingency tables, optionally chained into bounded Monte Carlo studies. |
| 4-stage linked import pipeline | Processes linked sheets or text in four stages: filter → reshape/transpose → baseline → exclusions. |

Key options and safeguards:

- **Math transforms:** Built-in presets cover natural log, $\log_{10}$, $\log_2$, $10^x$, $e^x$, reciprocal, square root, square, logit, probit, $\arcsin\sqrt{p}$, linear scaling, and concentration to $-\log\text{M}$. For trigonometry or a custom formula (such as `2^-y` for qPCR), use a [calculated variable](#calculated-variables). Domain errors produce missing cells or typed errors rather than silent `NaN`s.
- **Normalize:** Set the 0% anchor to the column minimum, the first row, a fixed value, or the mean of a control column. Set the 100% anchor to the column maximum or sum, the last row, a fixed value, or the mean of a control column. Automation accepts any of these for either anchor, plus a value linked from another sheet. Equal anchors ($y_{100} = y_0$) return an error instead of dividing by zero.
- **Remove baseline:** Expresses results as a difference, ratio, percent change, or fractional change. Zero baseline divisors in ratio modes either omit undefined entries or return an error. Excluded cells stay skipped.
- **Transpose and selection:** Operations enforce cell limits (10,000,000 imported cells) and remap exclusion masks atomically.
- **Extract & Rearrange with explicit variable roles:** Bind each target role directly to a source variable (unbound columns are ignored, and custom categorical level ordering is preserved):
  - **XY:** **X Variable** and **Response (Y)**, with optional **Group / Data Sets** and **Replicate**.
  - **Column:** **Group / Factor** and **Response (Y)**, with optional **Subject / Pairing ID** for paired tables.
  - **Grouped:** **Row Factor**, **Column Factor**, and **Response (Y)**, with optional **Subcolumn Role** (**None**, **Replicate**, or **Subject**).
  - **Contingency:** **Row Factor** and **Column Factor**, with optional **Count Variable** (leave empty to count rows).
  - A live preview reports the output shape, dataset names, and non-fatal warnings (such as unbalanced replicates or duplicate cells), with options to prefix labels with variable names or keep complete rows only.
- **Curve calculus and AUC:** Smoothing offers moving average, Savitzky–Golay, and Cleveland (1979) LOWESS (bisquare weights at $6 \times \text{MAD}$). Use smoothing for visual exploration or calculus rather than as input to nonlinear regression, which should fit raw observations directly. Differentiation uses 3-point Lagrange quadratic formulas on sorted $X$ values and rejects duplicate $X$ values. Integration computes cumulative trapezoidal area above a baseline; AUC reports total, net, and baseline-corrected peak areas (Yeh & Kwan 1978).
- **Archetype conversion:** Previewing shows preserved cells, dropped cells, preserved exclusions, and warnings before applying. Lossy conversions (such as negative or fractional values targeting a Contingency table, or collapsed subcolumns) require explicit confirmation.
- **Randomization, sampling, and simulation:** Group randomization supports complete and permuted-block designs across $k \ge 2$ arms and writes ARRIVE metadata to an Info sheet. Row sampling uses partial Fisher–Yates sampling without replacement. Seeded simulations produce identical results across platforms for a given 64-bit seed.
- **Linked import pipelines:** CurveBook validates sheet links for cycles before modifying the project.

---

## Multi-block tabular import (`.xlsx` and `.csv` / `.tsv`) {#tabular-import-options}

When importing spreadsheets or delimited text via **File › Import › Import Data…** (`Cmd/Ctrl+Shift+D`) or the CLI, CurveBook lets you specify the exact region to import rather than guessing the layout:

- Slice an explicit cell or row/column range.
- Expand merged cells across their exact spreadsheet bounds.
- Filter rows by a matching column value, or split stacked/interleaved blocks into separate tables by a discriminator column.
- Extract `Key: Value` or `Key = Value` metadata from skipped preamble rows into a shared linked Info sheet.

### `.xlsx` workbook import options {#xlsx-import-options}

Advanced `.xlsx` options are opt-in and always run in a fixed order:

1. Expand merged cells across their exact spreadsheet bounds (empty unmerged cells stay empty).
2. Crop to an optional single-sheet A1 cell range (such as `B4:M11`).
3. Skip leading preamble rows (optionally extracting `Key: Value` / `Key = Value` constants and notes into a linked Info sheet).
4. Read header rows.
5. Filter rows by an exact column match, or split stacked/interleaved blocks into one table per distinct discriminator value.
6. Infer the table archetype for each resulting table.

When importing a bare 8×12 or 16×24 plate layout or concentration grid into an open project, import without headers so row A is not consumed as column titles, merge into the current project, and enable merged-cell expansion if labels span merged regions. For exact CLI flags and JSON parameter schemas, see [CLI automation](automation/cli.md) and the [CLI and MCP command registry](registry/commands.html).

### `.csv` / `.tsv` import windowing, splitting and preamble extraction {#csv-import-options}

Delimited text imports support the same core controls:

- **Row and column windowing:** Restrict import to a row range, column range, or every *k*-th row, and optionally parse asterisk-marked cells as exclusions.
- **Row filtering or block splitting:** Keep only rows matching a discriminator value, or split stacked/interleaved blocks into separate tables (skipping blank separator rows and warning on non-blank rows with an empty discriminator). Block splitting applies to new table imports; use row filtering when updating an existing linked sheet.
- **Preamble extraction:** When skipping leading rows, extract `Key: Value` and `Key = Value` constants (respecting the chosen decimal separator) and free-text notes into a shared linked Info sheet.

For full CLI flags and automation keys, see [CLI automation](automation/cli.md) and the [CLI and MCP command registry](registry/commands.html).

### Numeric-X requirement for kinetic imports {#numeric-x-contract}

> [!IMPORTANT]
> CurveBook's `.xlsx` and `.csv`/`.tsv` importers do **not** interpret spreadsheet time-format serials (fractions of a day) or text timestamps such as `hh:mm:ss`. For kinetic analyses ([Area Under the Curve](registry/tables.html#analysis-kind-area-under-curve)) and kinetic plate reducers, the $X$ column must contain **finite numeric values in the units you want to integrate over** (for example, elapsed seconds or minutes).

- **Numeric cells formatted as times:** Spreadsheets often store a time as a fraction of a 24-hour day (such as `0.00069444...` displayed as `00:01:00`). Because `.xlsx` import reads the stored number, integrating those cells gives an AUC in **days** unless you convert them to seconds or minutes first.
- **Text timestamps (`hh:mm:ss`):** Strings such as `"00:05:00"` import as text cells and are rejected by numeric $X$ extraction with a clear error message.

---

## Composable microplate mapping {#microplate-mapping}

Microplate mapping converts 8×12 (96-well) or 16×24 (384-well) plate readings into a typed **Column**, **XY**, **Grouped**, or **Multiple Variables** table while recording each cell's source well ID.

### Reading sources: direct values, analyzable sheets and kinetic reducers {#plate-sources}

Readings can come directly from a 96- or 384-well grid, from an existing data table, or from an analyzable results sheet (such as [Area Under the Curve](registry/tables.html#analysis-kind-area-under-curve)):

- **Tables with one row per well:** Pick a numeric value column by header (for example, `"Net Area"`, `"Positive Area"`, `"Negative Area"`, or `"Total Area"`).
- **Kinetic or column tables with one column per well:** Reduce each well's active (non-excluded) values using a single row index, the arithmetic mean across an inclusive numeric $X$ window $[a, b]$, or the column minimum or maximum.
- **Well matching:** Match wells either by well ID (`A01`, `A1`, or a prefix such as `A01 - Sample X1`) or positionally in row-major plate order (`A01`–`H12` or `A01`–`P24`). Duplicate or zero well-ID matches stop the import with an error; missing wells stay empty with a non-fatal warning.
- **Static snapshot and freshness check:** Plate mapping creates an independent data table so later edits to upstream kinetic sheets do not overwrite it. If the source is a results sheet, it must be up to date; stale results are rejected until recalculated. A floating note records the source sheet and reduction method.

### Plate layouts: grids, layout sheets, dilution grids and controls {#plate-layouts}

- **Interactive Plate Map Editor** (**File › Import › Plate Map Editor…**): Provides a color-coded 8×12 (96-well) or 16×24 (384-well) grid where you drag to select wells, assign roles, groups, or constant $X$ values, fill linear or multiplicative concentration ladders with **Fill Dilution Series**, paste a grid, or load one from a sheet.
- **Grid dimensions and literal labels:** Layout and concentration grids must be exactly 8×12 or 16×24 data cells (headers excluded). Labels are taken literally without parsing concentrations out of text; empty wells are excluded.
- **Concentration / dilution grids:** Supplying an optional numeric $X$ grid assigns a concentration or dose to every treatment well (missing or non-finite values in treatment wells are rejected with the well ID). When omitted, treatment wells default to $X = 0$ (standard for Column screening tables; produces a non-fatal warning on XY and Grouped tables).
- **Controls and reference arms:** You can optionally subtract the mean of active blank wells from all readings, pool positive controls on Column targets, or keep blank wells in a `"Blank"` column. To keep separate named reference arms for multiple comparisons (such as vehicle and agonist controls for Dunnett's test), assign them as regular treatment groups and run the comparison directly on the raw (or log-transformed) values—or with a randomized-block or paired design—so control variation stays in the model; reserve **Normalize** for display or cases where the analysis explicitly accounts for the reference.
- **Versioned `.cbplate` files:** Save and reload reusable plate layouts as single-extension `.cbplate` files (UTF-8 JSON, format version 1). Writes are atomic, and CurveBook refuses to overwrite a file created by a newer format version (see [Files, import and export](files.md)).

### Well origins {#plate-well-origins}

Every cell imported through microplate mapping remembers its source well ID. Hovering over or selecting a mapped cell in the desktop grid displays `Source well: <well>` (for example, `Source well: G12`):

- **Preserved:** Well origins stay intact across cell exclusions and exclusion-reason audits, and are saved inside `.curvebook` project archives.
- **Shifted and remapped:** Well origins shift automatically when rows are inserted, and remap one-to-one through table-type conversion, transpose, row/column filtering, random sampling, keeping every *N*-th row, math transforms, normalization, and baseline removal.
- **Cleared and dropped:** Editing, clearing, or deleting a cell clears its well origin (Undo restores it). Aggregated or formula-derived outputs (bin averages, calculated columns) and `.cbtemplate` templates do not retain well origins.

---

## Table and import defaults {#table-import-defaults}

| Setting | Default | Notes |
|---|---|---|
| Welcome screen starting table type | **Column** (unpaired) | Switch to XY, Grouped, Nested, Contingency, Survival, Multiple Variables, or **Additional table types** (**Parts of Whole**). |
| Default subcolumn mode | Single (`Y`) on XY / Column; raw replicates on Grouped & Nested | Up to 512 replicate subcolumns, or 8 pre-summarized modes. |
| CSV / TSV import target archetype | Auto-inferred in GUI; `xy` (`single` subcolumn) in headless MCP/CLI when omitted | Override via `target_kind` and `subcolumn_mode`. |
| CSV / TSV delimiter & decimal detection | Auto-detect from first 10 non-empty lines (`,` + `.` or `;` + `,`, tab for `.tsv`) | Locale sets default export delimiters; stored numbers remain IEEE-754 double precision. |
| Asterisk-marked cells (`*4.52`) on CSV/TSV import | Imported as excluded cells | Raw value preserved and excluded from calculations. |
| Missing-value tokens on CSV/TSV import | Empty cell, `NA`, `NaN`, `null`, or `.` | Stored as empty cells without failing import. |
| `.xlsx` worksheet import | All visible sheets, `has_header = true` (1 header row), `has_row_titles = false`, `skip_rows = 0` | Merged-cell expansion, A1 range slicing, row matching, splitting, and preamble extraction are opt-in. |
| Random group allocation & row sampling | Fresh unpredictable JS-safe seed (`1..=2^53−1`) recorded in metadata | Supply an explicit seed to reproduce an exact allocation or sample. |
| Microplate grid dimensions & blank handling | 8×12 (96-well) or 16×24 (384-well); literal labels, empty wells excluded | Optional blank subtraction; treatment wells without a dilution grid default to $X = 0$. |
| Size safety limits | 64 MiB CSV/TSV, 10,000,000 imported cells | Non-finite numeric inputs are rejected or stored as missing rather than silently coerced. |

For automation parameter schemas, see [CLI automation](automation/cli.md), the [Analysis Kinds Registry](registry/tables.html#analysis-kinds), and the [CLI and MCP command registry](registry/commands.html).
