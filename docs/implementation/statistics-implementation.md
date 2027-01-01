# Biostatistics & Numerical Foundations — Implementation Guidelines

Governing specification for `crates/math` (`L0`) and `crates/stats` (`L2`). Verified status: [`STATUS.md`](../STATUS.md) and [`evidence/overview.md`](../evidence/overview.md).

Primary literature & numerical references (exact equations, polynomial approximations & test vectors):
- **Oracle benchmarks & R cross-validation:** NIST Statistical Reference Datasets (StRD), Statistical Methods (`crates/stats/tests/nist_strd.rs`), and R `4.6.1` independent reference oracles (`crates/stats/tests/core_suite/d1_edge_matrix.rs`).
- **Special functions & Studentized range:** Abramowitz & Stegun; NIST DLMF; Copenhaver & Holland (1988) *J. Stat. Comput. Simul.* 30:1–15 (`10.1080/00949658808811082`).
- **Normality & outliers:** Dallal & Wilkinson (1986) *Am. Stat.* 40:294–296 (`10.1080/00031305.1986.10475419`); D'Agostino, Belanger & D'Agostino (1990) *Am. Stat.* 44:316–321 (`10.1080/00031305.1990.10475751`); Royston (1992) *Stat. Comput.* 2:117–119 (`10.1007/BF01891203`) & Royston (1995) *Appl. Stat.* 44:547–551 (`10.2307/2986146`); Motulsky & Brown (2006) *BMC Bioinformatics* 7:123 (`10.1186/1471-2105-7-123`).
- **Multiplicity, REML mixed models & ROC:** Duncan (1955) *Biometrics* 11:1–42 (`10.2307/3001478`) & Kramer (1956) *Biometrics* 12:307–310 (`10.2307/3001469`); Scheffé (1953) *Biometrika* 40:87–104 (`10.1093/biomet/40.1-2.87`); Holm (1979) *Scand. J. Stat.* 6:65–70; Hochberg (1988) *Biometrika* 75:800–803 (`10.2307/2336325`), Hommel (1988) *Biometrika* 75:383–386 (`10.2307/2336190`), Wright (1992) *Biometrics* 48:1005–1013 (`10.2307/2532694`), Sarkar & Chang (1997) *JASA* 92:1601–1608 (`10.2307/2965431`), & Sarkar (1998) *Ann. Stat.* 26:494–504 (`10.1214/aos/1028144846`); Benjamini, Krieger & Yekutieli (2006) *Biometrika* 93:491–507 (`10.1093/biomet/93.3.491`); Kenward & Roger (1997) *Biometrics* 53:983–997 (`10.2307/2533558`); DeLong, DeLong & Clarke-Pearson (1988) *Biometrics* 44:837–845 (`10.2307/2531595`).
- **Contingency CIs, stratified tables & survival:** Baptista & Pike (1977) *Appl. Stat.* 26:214–220 (`10.2307/2347041`); Koopman (1984) *Biometrics* 40:513–517 (`10.2307/2531405`); Newcombe (1998) *Stat. Med.* 17:873–890 (`10.1002/(SICI)1097-0258(19980430)17:8<873::AID-SIM779>3.0.CO;2-I`); Mantel & Haenszel (1959) *J. Natl. Cancer Inst.* 22:719–748, Robins, Breslow & Greenland (1986) *Biometrics* 42:311–323 (`10.2307/2531052`), Breslow & Day (1980), & Tarone (1985) *Biometrika* 72:91–95 (`10.1093/biomet/72.1.91`); Aalen & Johansen (1978) *Scand. J. Stat.* 5:141–150, Marubini & Valsecchi (1995), Choudhury (2002) *Stat. Med.* 21:1129–1144 (`10.1002/sim.1070`), Gray (1988) *Ann. Stat.* 16:1141–1154 (`10.1214/aos/1176350951`), & Klein & Moeschberger, *Survival Analysis*.
- **Further sources cited in `crates/math` / `crates/stats` doc comments:** Sturges (1926), Scott (1979), & Freedman & Diaconis (1981) histogram binning; Pillai (1955), Wilks (1932), Rao (1951), Lawley (1938), Hotelling (1951), & Roy (1953) MANOVA; Kendall (1938, 1945) $\tau_b$ rank correlation; Wilson (1927) and Clopper & Pearson (1934) binomial intervals; Boschloo (1970) and Suissa & Shuster (1985) unconditional `2x2` tests; Brookmeyer & Crowley (1982) median-survival CI; Grambsch & Therneau (1994) scaled Schoenfeld test; Passing & Bablok (1983); Rubin (1987) and Barnard & Rubin (1999) imputation pooling; Lenth (1989, AS 243) and Benton & Krishnamoorthy (2003) noncentral distributions; Dunnett (1955, 1964).

---

## 1. Numerical Foundations (`crates/math`)

### 1.1 Tail-Safe Distribution Primitives

Never compute small upper-tail probabilities via `1.0 - cdf(x)` (which loses all significant bits below $10^{-16}$ and collapses to `0.0`). Every continuous distribution in `curvebook-math` exposes direct lower-tail `cdf`, upper-tail `sf`, and log-survival `ln_sf` evaluators backed by continued fractions and asymptotic expansions:

- **Two-sided Student $t$ probability** ($\nu > 0$ real, supporting Welch–Satterthwaite fractional degrees of freedom):
  $$p_{2}(t, \nu) = I_{\frac{\nu}{\nu + t^2}}\!\left(\frac{\nu}{2}, \frac{1}{2}\right)$$
  where $I_x(a,b)$ is the regularized incomplete beta function evaluated via Lentz's modified continued fraction with symmetry reflection when $x > \frac{a+1}{a+b+2}$.
- **Upper-tail Snedecor $F$ probability** ($\nu_1 > 0, \nu_2 > 0$):
  $$p(F, \nu_1, \nu_2) = I_{\frac{\nu_2}{\nu_2 + \nu_1 F}}\!\left(\frac{\nu_2}{2}, \frac{\nu_1}{2}\right)$$
- **Upper-tail $\chi^2$ probability** ($\nu > 0$):
  $$p(\chi^2, \nu) = Q\!\left(\frac{\nu}{2}, \frac{\chi^2}{2}\right)$$
  where $Q(a, x) = \Gamma(a, x)/\Gamma(a)$ is the upper regularized incomplete gamma function (series expansion for $x < a + 1$, Legendre continued fraction for $x \ge a + 1$, Temme uniform asymptotic expansion for large $a$).
- **Standard normal two-sided probability:** $p_2(z) = \operatorname{erfc}\!\left(|z| / \sqrt{2}\right)$.
- **Studentized range distribution $q(k, \nu)$** (for Tukey HSD, Newman–Keuls, and Duncan): Gauss–Legendre quadrature over the inner normal integral + outer $\chi$ density (Copenhaver & Holland 1988), accurate to $\ge 10$ digits for $2 \le k \le 200$.
- **Multivariate Student $t$ integral** (for Dunnett's many-to-one test with unequal group sizes): 1D Gauss–Legendre quadrature (`curvebook_math::quad::gauss_legendre_32`, `crates/math/src/dist/dunnett.rs`) conditioning over the shared control group normal variate + common $\chi_\nu$ scale factor, yielding exact Dunnett *p*-values and critical values without table-interpolation caps.

### 1.2 Arbitrary Confidence Levels & P-Value Formatting

- **Confidence levels:** All confidence-interval routines accept any `ConfidenceLevel` built via `ConfidenceLevel::from_percent` in `[0.01, 99.99]` (`alpha = (100 - percent) / 100`, `crates/math/src/pvalue.rs`), supporting $\alpha = 0.001$ ($99.9\%$ CI) and arbitrary decimal levels.
- **P-value display presets (`PValueFormat`):**
  - `FourDecimal` (default): leading zero, 4 decimal places (`0.1234`), floor `< 0.0001`, up to 4 stars (`ns` $> 0.05$, `*` $\le 0.05$, `**` $\le 0.01$, `***` $\le 0.001$, `****` $\le 0.0001$).
  - `Apa`: no leading zero, 3 decimal places (`.123`), floor `< .001`, ceiling of 3 stars (`***` for all $p \le 0.001$).
  - `Nejm`: leading zero, 3 decimal places (`0.123`), floor `< 0.001`, ceiling of 3 stars (`***` for all $p \le 0.001$).
  - `Custom { decimals: 1..=15, scientific_below: Option<f64> }`: full precision or scientific notation (`2.41e-9`) with 4-star thresholds.
- Raw `f64` *p*-values are always stored unrounded in `ResultSheet` so downstream FDR procedures and live graph brackets never suffer rounding quantization.

### 1.3 Compensated Summation & Rank-Revealing Linear Algebra

- Sample variance, covariance, and ANOVA sums of squares use two-pass mean-centered Neumaier compensated summation (`curvebook_math::sum`) so NIST StRD stiffness benchmarks (`NumAcc1`–`NumAcc4`) match an exact-arithmetic `f64` oracle to LRE $\ge 14.5$ even when $\bar{x} / s > 10^8$; against the certified decimal values the SD LRE floor is relaxed to $\ge 9.2$ (`NumAcc3`) and $\ge 8.0$ (`NumAcc4`) because those inputs are not exactly representable in `f64` (tolerances documented in `crates/stats/tests/nist_strd.rs`).
- Design matrices $X \in \mathbb{R}^{n \times p}$ use column-pivoted Householder QR (`qr_col_pivoted`) with explicit rank-deficiency detection (`|R_{kk}| \le \epsilon \cdot \max(n, p) \cdot |R_{00}|`), falling back cleanly to SVD pseudoinverse or reporting aliased/collinear predictors rather than dividing by zero.

### 1.4 Special Functions Library (`crates/math/src/special/`)

Pure-Rust, OS-free implementations of NIST Digital Library of Mathematical Functions (DLMF, <https://dlmf.nist.gov/>) special functions validated against independent high-precision `mpmath` oracles and cross-function mathematical identities (`crates/math/tests/math_suite/d1_dlmf_identities.rs`):

- **Extended-precision arithmetic (`dd`):** Internal double-double (`Dd`) primitives shared across cancellation-sensitive special-function kernels.
- **Gamma, beta, and polygamma (`gamma`, `inc_gamma`, `inc_beta`):** `ln_gamma`, `ln_gamma_sign`, `gamma`, `factorial`, `pochhammer`, `ln_factorial`, `ln_choose`, `ln_beta`, `beta`, `digamma`, `trigamma`, `polygamma`, and regularized incomplete gamma/beta functions and inverses (DLMF Ch. 5 & Ch. 8).
- **Lambert *W* (`lambert_w`):** Real branches `lambert_w0` and `lambert_wm1` plus singularity-safe branch-offset evaluators `lambert_w0_branch_offset` and `lambert_wm1_branch_offset` near $-1/e$ (DLMF §4.13).
- **Error, Faddeeva, Voigt, and Dawson functions (`erf`, `faddeeva`):** `erf`, `erfc`, `erfcx`, `erf_inv`, `erfc_inv`, complex Faddeeva `faddeeva_w`, normalized `voigt_profile`, Dawson's integral `dawson`, and imaginary error function `erfi` (DLMF Ch. 7).
- **Exponential, sine, and cosine integrals (`expint`):** `expint_e1`, `expint_e1_scaled`, `expint_ei`, `expint_en`, `expint_en_scaled`, `sine_integral`, and `cosine_integral` (DLMF Ch. 6 & §8.19).
- **Bessel functions (`bessel/`):** Integer-order (`integer`), exponentially scaled (`bessel_i_scaled`, `bessel_k_scaled`), arbitrary real-order (`real_order`: `bessel_j_nu`, `bessel_y_nu`, `bessel_i_nu`, `bessel_k_nu`, and scaled variants), and spherical Bessel functions (`spherical`: `spherical_bessel_j`, `spherical_bessel_y`, `spherical_bessel_i`, `spherical_bessel_k`) (DLMF Ch. 10).
- **Classical orthogonal polynomials (`orthogonal`):** Legendre (`legendre_p`, `legendre_p_and_deriv`), Chebyshev (`chebyshev_t`, `chebyshev_u`, and Clenshaw evaluator `clenshaw_chebyshev`), generalized Laguerre (`laguerre_l`), and physicist/probabilist Hermite (`hermite_h`, `hermite_he`) (DLMF Ch. 18 & §3.11).
- **Hypergeometric functions (`hypergeom`):** Confluent `hyp1f1` / `confluent_u` and Gauss `hyp2f1` (DLMF Ch. 13 & Ch. 15).
- **Scoped work metering (`work_budget`):** Thread-local `with_math_work_budget` iteration metering across iterative kernels so untrusted DSL/formula inputs abort cleanly with `MathError::NotConverged` under tight budgets while leaving normal evaluations bit-identical.

---

## 2. Descriptive Statistics, Normality & Outlier Detection

### 2.1 Column Descriptive Suite & Subcolumn Aggregation Modes
- **Summary metrics:** Computes $n$ (non-excluded), missing/excluded counts, arithmetic mean, sample SD ($n-1$), SEM, $(1-\alpha)$ CI of mean, minimum, 25th percentile ($Q_1$), median, 75th percentile ($Q_3$), maximum, **symmetric custom percentile pairs** (selecting custom $P \in [50, 100)$ emits both $(100 - P)\%$ and $P\%$ Hyndman–Fan Type-6 tails matching standard quartiles), interquartile range (Hyndman–Fan Type-6 definition matching standard biostatistics conventions), range, coefficient of variation ($\%\text{CV}$), geometric mean & geometric SD factor + CI (when all $x_i > 0$), harmonic mean + CI, **quadratic mean (root-mean-square, $\text{RMS} = \sqrt{\frac{1}{n}\sum_{i=1}^n x_i^2}$) + CI**, sum, skewness $G_1$, excess kurtosis $G_2$, and one-sample *t*-test / Wilcoxon signed-rank test against a user-specified hypothetical value $\mu_0$.
- **Exact nonparametric binomial Median CI:** Selects order-statistic endpoints $[x_{(L)}, x_{(U)}]$ using exact $\operatorname{Binomial}(n, 0.5)$ cumulative tail probabilities without normal approximation, reporting the discrete **`Actual confidence level`** achieved alongside the requested target level (returning `StatsError::InsufficientSampleSize` cleanly when $n < 3$).
- **Three replicate-subcolumn aggregation modes** when invoked on `XY` or `Grouped` sheets with $N > 1$ subcolumns:
  1. *Row-means summary:* average the non-excluded replicates within each row first, then compute column descriptive statistics across those row means;
  2. *Per-subcolumn summary:* compute an independent descriptive column for each subcolumn $1 \dots N$;
  3. *Pooled grand summary:* flatten all non-excluded cells across rows and subcolumns of a data set into a single pooled sample.
- **Frequency Distribution (`AnalysisKind::FrequencyDistribution`, `crates/stats/src/frequency.rs`):** Computes binned frequency tables using Sturges (1926), Scott (1979), Freedman–Diaconis (1981), or explicit bin-width rules with ULP-safe edge bounds, emitting counts, relative frequencies, percentages, densities, cumulative/ECDF outputs, and optional Gaussian overlays paired with `GraphKind::Histogram`.

### 2.2 Normality & Lognormality Battery
Evaluated on raw values $x_i$ (normality) and $\ln(x_i)$ when $x_i > 0$ (lognormality), emitting all four normality and lognormality tests plus the **Normal vs. Lognormal log-likelihood ratio & Relative Likelihood** (Burnham & Anderson 2002, $\exp(\Delta \ell)$), optional standalone normality-only mode (`normality_only`), and dual **Normal Q–Q** (`normal-qq`) and **Lognormal Q–Q** (`lognormal-qq`) tabs:
1. **D'Agostino–Pearson omnibus $K^2$** ($n \ge 8$): D'Agostino skewness $Z(\sqrt{b_1})$ + Anscombe–Glynn kurtosis $Z(b_2)$ (D'Agostino, Belanger & D'Agostino 1990), $K^2 = Z(\sqrt{b_1})^2 + Z(b_2)^2 \sim \chi^2_2$.
2. **Shapiro–Wilk $W$** ($3 \le n \le 5000$): Royston (1992, 1995, AS R94) polynomial approximations for $a_i$ weights and normalizing transformation of $W$, verified against R 4.5.2 skewed $n = 25$ ($W = 0.81195$) and small-$n$ ($n = 3\text{–}5$) benchmarks.
3. **Anderson–Darling $A^2$** ($n \ge 8$): Stephens small-sample modified statistic $A^{*2} = A^2 (1 + 0.75/n + 2.25/n^2)$.
4. **Kolmogorov–Smirnov with Lilliefors $p$-value** ($n \ge 5$): Stephens $\sqrt{n}$ modification + `22.62M`-trial seeded Monte Carlo PCHIP table (`R0.17`) validated against Dallal & Wilkinson (1986) Table 1.
5. **Dual Normal & Lognormal Q–Q expected quantiles** (`qq_expected_quantiles`, `ResultTabKind::NormalQq` / `LognormalQq`, and `DiagnosticPlotKind::{NormalQqPlot, LognormalQqPlot}`): Blom plotting positions $p_i = (i - 0.375)/(n + 0.25)$ mapped through $\Phi^{-1}(p_i)$ against observed order statistics (and $\ln x_{(i)}$ for lognormal Q–Q, guarding non-positive samples cleanly).

### 2.3 Outlier Detection (`Grubbs` & `ROUT`)
- **Grubbs' ESD test** ($n \ge 3$, $\alpha$): $G = \max_i |x_i - \bar{x}| / s$, compared against critical value $G_{\text{crit}}(\alpha, n) = \frac{n-1}{\sqrt{n}} \sqrt{\frac{t^2_{\alpha/(2n), n-2}}{n - 2 + t^2_{\alpha/(2n), n-2}}}$. Single-outlier or iterative mode.
- **ROUT method** (Motulsky & Brown 2006, $n \ge 3$, maximum desired FDR $Q \in (0, 1]$, default $Q = 1\%$):
  1. Fit constant location (for a column stack, $Y = M$) or nonlinear curve via Lorentzian/Cauchy robust regression.
  2. Compute the 68.27th percentile $P_{68.27}$ of absolute residuals $|r_i|$ and convert to the Robust Standard Deviation of Residuals:
     $$\text{RSDR} = P_{68.27} \cdot \frac{N}{N - K}$$
     where $K$ is the number of fitted parameters ($K = 1$ for a column stack).
  3. Rank absolute residuals $|r_{(1)}| \le \dots \le |r_{(N)}|$. Scanning from $i = \lfloor 0.70 N \rfloor + 1$ up to $N$ (allowing up to $30\%$ outliers), compute two-tailed Student $t$ probabilities $p_{(i)}$ from $t_i = |r_{(i)}| / \text{RSDR}$ with $\nu = N - K$, and compare against Benjamini–Hochberg step-up thresholds $\alpha_i = Q \cdot \frac{N - (i - 1)}{N}$. Once the smallest $i^*$ with $p_{(i^*)} \le \alpha_{i^*}$ is found, flag observations $(i^* \dots N)$ as outliers.

---

## 3. Two-Group, One-Way, Factorial & Mixed-Effects Comparisons

### 3.1 Two-Group Comparisons & Standardized Effect Sizes
- **Unpaired *t*-test** (pooled SD + *F*-test of variances), **Welch's *t*-test** (Welch–Satterthwaite $\nu$), **Paired *t*-test**, **Ratio paired *t*-test** (paired *t* on $\ln x_i$, reporting geometric mean of ratios), **One-sample ratio *t*-test** (`OneSampleRatioT`, testing $\ln(x_i / \mu_0)$ against $0$ and back-transforming geometric mean ratio and CI), **Unpaired lognormal *t*-test** (`LognormalUnpairedT`), and **Unpaired lognormal Welch *t*-test** (`LognormalWelchT`, unequal log-scale variances with Welch–Satterthwaite $\nu$ and geometric mean ratio CI).
- **Standardized effect sizes:**
  - Unpaired: **Cohen's $d$** $= (\bar{x}_1 - \bar{x}_2)/s_{\text{pooled}}$, **Hedges' $g$** $= J(\nu)\,d$ with exact gamma bias factor $J(\nu) = \frac{\Gamma(\nu/2)}{\sqrt{\nu/2}\,\Gamma((\nu-1)/2)}$, and **Glass's $\Delta$** $= (\bar{x}_1 - \bar{x}_2)/s_{\text{control}}$, with noncentral-$t$ exact confidence intervals (`curvebook_math::noncentral_t_ci`).
  - Paired: $d_z = \bar{d} / s_d$ and Hedges' corrected $g_z$ with noncentral-$t$ CIs.
- **Nonparametric two-group:**
  - **Mann–Whitney $U$:** Exact dynamic-programming distribution for small/medium samples (including exact tie permutation up to bounded state-space limit), normal approximation with tie variance correction beyond threshold, plus exact Hodges–Lehmann median difference and CI.
  - **Wilcoxon matched-pairs signed-rank:** Exact signed-rank distribution with Pratt (1959) zero-difference handling + Hodges–Lehmann pseudomedian, alongside the nonparametric **Paired Sign test** (`TwoGroupMethod::PairedSignTest`, `R9.12`).
  - **Kolmogorov–Smirnov two-sample:** Exact Smirnov lattice path count for small $n_1, n_2$ and Kolmogorov asymptotic series for large samples.
- **Multiple Row *t*-tests (`MultipleRowTTests`):** Row-by-row unpaired, Welch, paired, **lognormal unpaired/Welch**, **ratio paired**, or Mann–Whitney / Wilcoxon comparisons across `Grouped`, `Xy`, `Column`, or `MultipleVariables` tables with FWER adjustment (Bonferroni, Šídák, Holm–Bonferroni, Hochberg, Hommel, or Holm–Šídák), FDR $q$-values (BH, BY, or two-stage BKY), or unadjusted / Fisher's LSD *p*-values (`validate_raw_p_multiplicity_procedure`), emitting $(-\log_{10} p, -\log_{10} q, \Delta)$ Volcano plot coordinates.

### 3.2 One-Way, Two-Way, Three-Way & Multifactor ($N$-Way) ANOVA
- **One-way designs:** Ordinary ANOVA (with Bartlett and Brown–Forsythe variance homogeneity tests), standalone Levene / Brown–Forsythe variance homogeneity test (`AnalysisKind::LeveneTest`, `crates/stats/src/variance_homogeneity.rs`, mean- or median-centered), Brown–Forsythe & Welch unequal-variance one-way ANOVA, RM one-way ANOVA with Geisser–Greenhouse $\hat{\varepsilon}$ and Huynh–Feldt $\tilde{\varepsilon}$ sphericity adjustments, **Lognormal One-Way ANOVA** (`LognormalOrdinary`, `LognormalWelchBf`, and `LognormalRepeatedMeasures` / REML with back-transformed geometric mean ratio post-hoc CIs), Kruskal–Wallis, and Friedman test. Pairwise post-hoc comparisons also emit **Compact Letter Display (CLD)** groupings (`crates/stats/src/cld.rs`, Piepho 2004 insert-and-absorb; `R10.11`).
- **Covariate-adjusted & multivariate one-way designs:**
  - **General $k$-group One-Way ANCOVA (`AnalysisKind::Ancova`, `crates/stats/src/anova/ancova.rs`):** Fits covariate-adjusted group models from `MultipleVariables` tables (explicit response, categorical group, and one or more continuous covariates) or `Xy` tables (*X* as covariate and raw-replicate *Y* datasets as groups) with Type I/III sums of squares, homogeneity-of-slopes *F*-test, grand-mean-centered adjusted marginal means (EMMs), pairwise contrasts, Shapiro–Wilk residual normality diagnostic ($3 \le n \le 5000$), and an `ancova-residuals` tab for diagnostic plotting.
  - **One-Way MANOVA (`AnalysisKind::Manova`, `crates/stats/src/manova.rs`):** Evaluates multivariate group differences across multiple continuous responses via Pillai's trace (Pillai 1955), Wilks' $\Lambda$ (Wilks 1932) with Rao's $F$ (Rao 1951), Hotelling–Lawley trace (Lawley 1938; Hotelling 1951), and Roy's largest root (Roy 1953) (following Rencher 2002), alongside hypothesis/error SSCP matrices ($H$, $E$) and follow-up univariate ANOVAs.
- **Factorial & Multifactor designs:**
  - Classic `Grouped` Two-Way and Three-Way ANOVA supporting Type I (sequential) and Type III (marginal orthogonal-contrast) sums of squares for unbalanced cells, repeated measures on one, two, or all three factors (canonical `three_way_rm_factors = [factor1_rm, factor2_rm, row_rm]` order) with Greenhouse–Geisser $\hat{\varepsilon}$ and Huynh–Feldt $\tilde{\varepsilon}$ sphericity adjustments, **2-way "cells differing by 1 factor" post-hoc comparisons**, optional **Spearman heteroscedasticity test** (`heteroscedasticity_test`, emitting `heteroscedasticity` tab for `HomoscedasticityPlot`), and consolidated analyzable output tabs (`emit_consolidated_data_tab`).
  - **Multifactor ($N$-way) GLM (`MultipleVariables`):** Accepts arbitrary numbers of categorical grouping factors from a `MultipleVariables` table with configurable main effects, two-way through $k$-way interactions, reference/sum contrasts, residual diagnostics, and post-hoc main/simple/cell comparisons.
  - **ANOVA effect sizes:** $\eta^2 = \text{SS}_{\text{effect}} / \text{SS}_{\text{total}}$, partial $\eta_p^2 = \text{SS}_{\text{effect}} / (\text{SS}_{\text{effect}} + \text{SS}_{\text{error}})$, omega-squared $\omega^2$, and Cohen's $f = \sqrt{\eta_p^2 / (1 - \eta_p^2)}$, with noncentral-$F$ confidence intervals.
  - When a post-hoc comparison family contains only $m = 1$ comparison, emit an explicit informational note on the `ResultSheet` clarifying why multiplicity adjustment leaves the unadjusted *p*-value unchanged.

### 3.3 Linear Mixed-Effects Models (REML) & Nested Designs
- When repeated-measures `Grouped` tables have missing values (or for `Nested` tables with unequal subcolumn sizes), fit the random-intercept linear mixed model $y = X\beta + Z u + \varepsilon$, $u \sim N(0, \sigma_u^2 I)$ (`fit_random_intercept_reml` in `crates/stats/src/anova/reml.rs`) by **Restricted Maximum Likelihood (REML)**, profiling the exact log-REML over the variance ratio $\tau = \sigma_u^2 / \sigma_e^2$ (grid + golden-section search, Cholesky solves), controlled on factorial REML models by the 4-mode **`RemlZeroVariancePolicy`** (`BoundAtZero` default constraining $\sigma_u^2 \ge 0$, `DropZeroRandomTerm` dropping zero-boundary random terms and refitting, `Unbounded` allowing negative variance estimates, and `LegacyFallback` falling back to ordinary ANOVA / moment-based EMS at the zero boundary):
  - Compound-symmetry covariance across repeated timepoints (random subject intercept in `reml.rs`) and unstructured residual covariance across repeated occasions via Cholesky-factorized profiling (`reml_unstructured.rs`; `R3.4`, `R3.6`, done),
  - Fixed-effect Wald *F*-tests with **Kenward–Roger** or **Satterthwaite** denominator degrees of freedom,
  - Variance-component estimates, intraclass correlation (ICC), and likelihood-ratio $\chi^2$ test for random subject effects.

---

## 4. Multiple Comparisons & False Discovery Rate

All multiplicity engines operate cleanly on contrast vectors $c_j^\top \hat{\beta}$ with covariance $V_{\hat{\beta}}$:
- **Familywise Error Rate (FWER, $\alpha$):**
  - **Tukey HSD** (all $\binom{k}{2}$ pairs, equal variance; Tukey–Kramer for unequal $n_i$) and **Scheffé's all-contrasts method (`Scheffe`)** (Scheffé 1953, simultaneous critical factor $\sqrt{(k - 1) F_{\alpha,\, k-1,\, \nu_{\text{err}}}}$),
  - **Dunnett** (each treatment vs. designated control, exact multivariate-$t$),
  - **Šídák** ($p_{\text{adj}} = 1 - (1 - p)^m$, simultaneous CIs at $1 - (1-\alpha)^{1/m}$) and **Bonferroni** ($p_{\text{adj}} = \min(1, m p)$),
  - **Holm–Bonferroni** (`MultiplicityMethod::HolmBonferroni`, serde aliases `holm_bonferroni`, `holm`; Holm 1979) and **Holm–Šídák** (`HolmSidak`) step-down multiplicity-adjusted *p*-values (sequentially monotonic; do not produce fixed-width simultaneous CIs), plus **Hochberg** step-up (`Hochberg`, Hochberg 1988) and **Hommel** closed-testing (`Hommel`, Hommel 1988; Wright 1992) adjusted *p*-values (`R26.8`, noting their independence / positive-dependence assumption per Sarkar & Chang 1997 / Sarkar 1998),
  - **Dunnett's T3** ($n < 50$ per group), **Games–Howell** ($n \ge 50$), and **Tamhane's T2** following Welch/Brown–Forsythe unequal-variance ANOVA,
  - **Dunn's rank-sum test** following Kruskal–Wallis or Friedman,
  - **Linear trend test** across ordered columns.
- **Stepwise range & unprotected pairwise procedures (without strong FWER control):**
  - **Duncan's multiple range test (`Duncan`)** (Duncan 1955; Kramer 1956 for unequal $n_i$): step-down Studentized range comparisons using span-dependent protection levels $\alpha_p = 1 - (1 - \alpha)^{p - 1}$ for span $p$ (for $3$ groups at nominal $\alpha = 0.05$, the largest range alone is tested at $\alpha_3 = 0.0975$); omits simultaneous CIs and does **not** provide strong FWER control for $k > 2$ groups.
  - **Student–Newman–Keuls (`NewmanKeuls`)** (Newman 1939; Keuls 1952): step-down Studentized range comparisons at nominal $\alpha$ per span; omits simultaneous CIs and does **not** strongly control FWER for $k > 3$ groups.
  - **Unprotected Fisher's LSD (`FisherLsd`)** (Fisher 1935): unadjusted pairwise *t* comparisons using pooled ANOVA $\text{MS}_{\text{error}}$ and $\nu_{\text{err}}$ (no FWER control across multiple comparisons).
- **False Discovery Rate (FDR, $Q$):**
  - **Benjamini–Hochberg (BH)** one-stage step-up,
  - **Benjamini–Yekutieli (BY)** under arbitrary dependency,
  - **Two-stage linear step-up Benjamini–Krieger–Yekutieli (BKY)** estimating $\hat{\pi}_0$ in stage 1 with $Q' = Q/(1+Q)$. Discoveries are always flagged strictly from adjusted $q$-values ($q_i \le Q$), never raw $p_i$.
- **Standalone P-value stack (`R10.10`, `R26.8`, done):** `crates/stats/src/pvalue_stack.rs` runs these multiplicity and FDR engines (Bonferroni, Holm, Hochberg, Hommel, Šídák, Holm–Šídák, BH, BKY, BY — accepting standard short aliases `holm`, `hochberg`, `hommel`, `bonferroni`, `BH`/`fdr`, `BY`) directly on a user-supplied column of *P* values (`AnalysisKind::PValueStack`).

---

## 5. Contingency, Survival, ROC & Multivariate Analysis

### 5.1 Contingency Tables (`crates/stats/src/categorical/`)
- $2 \times 2$ and $R \times C$ Pearson $\chi^2$ (with optional Yates continuity correction on $2 \times 2$), likelihood-ratio $G^2$, Fisher's exact test ($2 \times 2$ hypergeometric tail sum via log-factorials; Freeman–Halton extension for $R \times C$ by 10,000 seeded Monte Carlo draws), **Barnard's unconditional exact test** (`BarnardExact`: $2 \times 2$ nuisance-parameter grid supremum over $p \in [0, 1]$), Cochran–Armitage linear trend test on $2 \times C$, McNemar's paired test (with discordant-pair OR exact CIs), **Stratified $2 \times 2 \times K$ Cochran–Mantel–Haenszel test** (`AnalysisKind::CochranMantelHaenszel`, `crates/stats/src/categorical/cmh.rs`: Mantel & Haenszel 1959 $\chi^2$ reporting both $0.5$ continuity-corrected — default primary via `continuity_correction: true` — and uncorrected statistics, common Mantel–Haenszel OR with Robins–Breslow–Greenland 1986 CI, and both classical Breslow–Day 1980 and Tarone-corrected 1985 homogeneity tests), **Cohen's weighted $\kappa$** (`Unweighted`, `Linear`, `Quadratic`) & **Fleiss' $\kappa$** inter-rater agreement, and **Exact One-Sample Binomial** (`ExactBinomial`, `R9.12`).
- **Exact & score confidence intervals:**
  - **Odds Ratio:** **Baptista–Pike** mid-*p* / exact hypergeometric interval (preferable to Woolf logit when cells are small or zero; no $+0.5$ zero-cell correction is applied).
  - **Relative Risk:** **Koopman (1984)** asymptotic score interval via constrained maximum likelihood root-finding.
  - **Difference of proportions & NNT:** Newcombe hybrid Wilson score interval, inverted into **Altman (1998) `NNTB`/`NNTH` confidence intervals** (preserving continuous union through $\infty$ when $\text{RD}$ spans $0$, `R9.12`).
  - **Sensitivity, Specificity, PPV, NPV:** Wilson score (default) and Clopper–Pearson exact binomial intervals.
  - **Standardized effect sizes:** $\phi$ coefficient ($2 \times 2$) and Cramér's $V = \sqrt{\chi^2 / (N \cdot \min(R-1, C-1))}$ with noncentral-$\chi^2$ confidence intervals (detecting perfect separation / zero-margin edge cases explicitly).

### 5.2 Survival Analysis (`crates/stats/src/survival.rs`)
Supports both classic `Survival` sheets and `MultipleVariables` variable assignment (time, event/censoring indicator, grouping factor(s), plus custom event/censored codes and `treat_other_as` policy):
- **Kaplan–Meier** product-limit estimator $\hat{S}(t) = \prod_{t_i \le t} (1 - d_i / n_i)$ with **asymmetrical $\log(-\log \hat{S}(t))$ Greenwood confidence intervals** (guaranteed inside $[0, 1]$), median survival time + Brookmeyer–Crowley CI, **ratio of median survival times** (with CI), **reverse-KM median follow-up time** (Schemper & Smith 1996), and number-at-risk table at axis tick marks.
- **Curve comparisons:** Log-rank (Mantel–Cox) $\chi^2$, Gehan–Breslow–Wilcoxon (early-event weighted), log-rank test for linear trend across $\ge 3$ ordered groups, pairwise post-hoc curve comparisons with multiplicity-adjusted *p*-values, and both Mantel–Haenszel and log-rank hazard ratios with $95\%$ CIs.
- **Cox proportional hazards regression:** Partial likelihood maximization (Newton–Raphson) with **Breslow**, **Efron**, and **Exact** (`R3.7`) tie handling, **formula interactions and predictor transforms** (`X^2`, `sqrt(X)`, 2-/3-way terms), delta-method SE of hazard ratios, **Wald and profile-likelihood CIs** (`ci_method`), parameter correlation matrix, **nested Cox likelihood-ratio model comparison**, **user-defined covariate-profile survival curves** (`covariate_profiles` emitting `cox-profile-survival` and `cox_profile:{idx}` overlays), omnibus likelihood-ratio / Wald / score tests, Schoenfeld proportional-hazards diagnostics, Martingale/deviance/covariate/**Cox–Snell residuals** (`emit_cox_snell_residuals`), and baseline survival curves.
- **Competing Risks (`AnalysisKind::CompetingRisks`, `crates/stats/src/competing_risks.rs`):** Two-cause competing-risks model (`CompetingRiskStatus`: right-censored, primary event, vs. pooled competing events) computing Aalen–Johansen (1978) cumulative incidence functions $\hat{I}_1(t), \hat{I}_2(t)$ with Marubini–Valsecchi (1995) / Greenwood standard errors, Choudhury (2002) complementary log-log confidence intervals on $\log(-\log(1 - \hat{I}(t)))$ (`log_log_ci: true` default, or clamped symmetric linear CIs when `false`), and Gray's (1988) $K$-sample weighted subdistribution test (`gray_rho`, default `0.0`).

### 5.3 ROC Curves, Method Comparison, Multiple Regression, Power, AUC, Imputation, PCA & Clustering
- **Correlation (`CorrelationMethod`, `crates/stats/src/multivariate/correlation.rs`):** Pairwise and matrix correlations across Pearson product-moment $r$ (`Pearson`, Pearson 1896; Fisher 1921 $z$ CI), Spearman rank $\rho$ (`Spearman`, Spearman 1904), and Kendall's $\tau_b$ (`KendallTauB`, Kendall 1938, 1945 tie-adjusted asymptotic normal *p*-value), with Benjamini–Hochberg FDR adjustment across matrix pairs.
- **ROC:** Empirical step curve across all distinct cutoffs, trapezoidal AUC, **Hanley–McNeil** and **DeLong** non-parametric SE & CIs, sensitivity/specificity/likelihood-ratio table with Youden's $J = \text{Sens} + \text{Spec} - 1$.
- **Method Comparison (`BlandAltman` & `PassingBablok`):** Bland–Altman difference / percent-difference bias and $95\%$ limits of agreement ($\bar{d} \pm z_{1-\alpha/2} s_d$) with exact CIs; Passing–Bablok nonparametric median shifted slope and intercept regression with rank-order CIs and CUSUM linearity test.
- **Multiple Linear, Logistic & Poisson GLMs:** IRLS solver with configurable categorical **Reference-level contrast coding** (selecting reference level $r$ for a $K$-level predictor emits $K - 1$ named indicator columns `Var[Level vs. Ref]` in parameter and VIF tables), full Type I / Type III omnibus ANOVA / Deviance tables, **2-/3-way interaction and polynomial/transform formula terms**, optional **`include_intercept: bool`**, **nested GLM comparison** (Extra-SS *F* / deviance LRT / $\Delta\text{AIC}_c$), **WLS observation weights** and **quasi-Poisson dispersion scaling**, **Wald and profile-likelihood CIs** (with delta-method SEs of OR/IRR), **parameter correlation matrix** (`glm-*-correlation`), **row-level influence diagnostics** (leverage, raw/standardized/studentized/Pearson/deviance residuals, Cook's distance, DFBETAs), **out-of-sample row prediction** for blank-$Y$ rows, VIF multicollinearity diagnostics, AICc, pseudo-$R^2$ (Tjur, McFadden, Nagelkerke), Hosmer–Lemeshow goodness-of-fit and calibration bins (`glm-logistic-calibration`), configurable classification cutoffs, and ROC curves (`glm-logistic-roc`). *(Standalone XY `SimpleLogisticRegression` is documented in [`curve-fitting-implementation.md`](curve-fitting-implementation.md#53-standalone-xy-simple-logistic-regression-implemented-in-r186--hosmer-lemeshow--sturdivant-2013-tjur-2009) §5.3, and the complete multivariable `GlmSpec` suite in §5.4.)*
- **Prospective Power & Sample Size (`crates/stats/src/power.rs`):** Nine study-design families (`TwoSampleUnpairedT` including exact unconditional Welch *t*-test power via Jan & Shieh 2011 / Moser, Stevens & Watts 1989 Beta quadrature, `TwoSamplePairedT`, `OneSampleT`, `OneWayAnova`, `TwoProportions`, `Correlation`, `ChiSquare`, `SimpleLinearRegression`, and **`LogRankSurvival`** via Schoenfeld 1983 and Freedman 1982 accrual/follow-up/hazard-ratio equations) solving for sample size, achieved power, or minimum detectable effect via tail-safe noncentral distributions and Brent–Dekker root-finding, emitting sensitivity grids and power-vs-$N$ curves.
- **Standalone Area Under the Curve (`AreaUnderCurveSpec`, `R17.7`):** Linear trapezoidal AUC (`Yeh & Kwan 1978`) on XY tables with partial-window `[x_min, x_max]` interpolation, baseline modes (`Fixed`, `FirstPoint`), clipped peak detection, and design-gated Bailer (1988) standard errors for signed net area.
- **Multiple Imputation (`MultipleImputation`):** Multivariate Imputation by Chained Equations (MICE) using Type-1 Predictive Mean Matching (PMM) seeded via `DeterministicRng`, pooled across $M$ completed datasets with Rubin's rules and Barnard–Rubin small-sample degrees of freedom.
- **PCA & Clustering:** Mean-centered / standardized correlation or covariance SVD with selectable **PCA component retention rules** (Kaiser $\lambda > 1$, Horn 1965 parallel analysis, cumulative variance percentage, fixed count), scree/loading/biplot coordinates; **K-means** supporting Lloyd, **Hartigan–Wong**, and **MacQueen** algorithms, **17-index NbClust-style consensus optimal-$k$ voting** (including Frey, Rubin, Calinski–Harabasz, Silhouette, Davies–Bouldin, Dunn, and Tibshirani–Walther–Hastie **Gap statistic** emitting `gap-statistic` for `GapStatisticPlot`), optional cluster ANOVA tab, row/column clustering direction, and agglomerative hierarchical clustering with cut-height support (alphabetical cluster label normalization for deterministic palette mapping).

---

## 6. Plain-Language Analysis Checklists & Verification Standard

A non-rejecting assumption test on a newly calculated statistical result is informational (`Info`). Its explanation says what the test could detect, while `Pass` is used for explicit criteria such as minimum counts and solver convergence. A variance test suggesting unequal spread can warn about the assumptions of a pooled comparison and leaves the selected method in place.

Every `ResultSheet` produced by `curvebook-stats` includes a structured `checklist: Vec<ChecklistItem>` (`crates/doc/src/result/mod.rs`: `assumption`, `status: ChecklistStatus` = `Pass | Warn | Violated | Info`, `diagnostic_metric`, `explanation`, optional `remediation`) written in original clean-room scientific prose following the strictly **diagnostics-only** policy (`QOL-7` / `R9.7`: reports objective assumption metrics and methodological limits without recommending replacement tests, data exclusions, or transformations — checking independence, normality/lognormality test results, SD ratio / variance homogeneity, sample size adequacy, sphericity $\hat{\varepsilon}$, expected contingency counts $< 5$, proportional hazards).

**Mandatory test gate:** Every statistical module in `crates/stats` must carry:
1. Analytical / textbook exact-value unit tests,
2. NIST StRD accuracy tests (`Pontius`, `Norris`, `AtmWtAg`, `SiRstv`, `SmLs01`–`SmLs09`) in `crates/stats/tests/`,
3. Property tests (`proptest`) verifying invariance under row permutation, scale invariance of dimensionless statistics (*t*, *F*, *r*, *p*), and zero panics on degenerate inputs (`n = 0`, `n = 1`, all identical values, `NaN`, `±Inf`).
