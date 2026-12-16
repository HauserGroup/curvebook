# Independent D1 oracle generator for core stats suites (R 4.6.1).
# Uses ONLY Base R (`base`, `stats`) + bundled `MASS`, `cluster`, `survival`.
# Zero external CRAN dependencies (no `cmprsk`, no `boot`, no `car`).
#
# Updates:
#   - crates/stats/tests/oracles/reference_nb2_dfbetas_r461.json
#   - crates/stats/tests/oracles/descriptive_and_outliers.json (tool cases only; published/exact preserved)
#   - crates/stats/tests/oracles/frequency_distribution.json
#   - crates/stats/tests/oracles/summary_mode_matrix.json
#   - crates/stats/tests/oracles/two_group.json (tool cases only; exact preserved)
#   - crates/stats/tests/oracles/power.json
#   - crates/stats/tests/oracles/core_gaps.json (tool cases only; regression/published/exact preserved)
#   - crates/stats/tests/oracles/contingency.json (tool cases only; exact/published preserved)
#
# Run: Rscript crates/stats/tests/reference/stats_core_and_edge_oracles.R

options(digits = 15)
suppressPackageStartupMessages({
  library(MASS)
  library(cluster)
  library(survival)
})
source("crates/testkit/reference/oracle_io.R")

GEN_REL <- "crates/stats/tests/reference/stats_core_and_edge_oracles.R"

# ============================================================================
# 1. reference_nb2_dfbetas_r461.json
# ============================================================================
p_nb <- "crates/stats/tests/oracles/reference_nb2_dfbetas_r461.json"
cf_nb <- oracle_load_case_file(p_nb)
cf_nb$generator <- GEN_REL
nb_df <- data.frame(
  x1 = c(0.0, 0.2, 0.4, 0.6, 0.8, 1.0, 1.2, 1.4, 1.6, 1.8, 0.1, 0.3, 0.5, 0.7, 0.9, 1.1, 1.3, 1.5, 1.7, 1.9),
  x2 = c(0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0),
  y = c(1, 7, 2, 14, 3, 5, 19, 8, 4, 38, 4, 1, 11, 2, 22, 6, 35, 9, 52, 16)
)
nb_fit <- MASS::glm.nb(y ~ x1 + x2, data = nb_df, control = stats::glm.control(epsilon = 1e-14, maxit = 100))
dfb_nb <- stats::dfbetas(nb_fit)
cf_nb <- oracle_set_expected(cf_nb, "nb2_dfbetas_r461", unname(dfb_nb[1L, ]), "row0")
cf_nb <- oracle_set_expected(cf_nb, "nb2_dfbetas_r461", unname(dfb_nb[20L, ]), "row_last")
cf_nb$versions <- NULL
cf_nb <- oracle_record_versions(cf_nb, packages = c("MASS", "stats"))
oracle_save_case_file(p_nb, cf_nb)
cat(sprintf("Updated %s (%d cases)\n", p_nb, length(cf_nb$cases)))

# ============================================================================
# 2. descriptive_and_outliers.json
# ============================================================================
p_desc <- "crates/stats/tests/oracles/descriptive_and_outliers.json"
cf_desc <- oracle_load_case_file(p_desc)
cf_desc$generator <- GEN_REL
cf_desc$notes <- "Published Lilliefors (1967) / Dallal & Wilkinson (1986) tables and Efron (1987) BCa acceleration preserved verbatim; column SD CI regenerated under pinned R 4.6.1 via stats_core_and_edge_oracles.R."
v_sd <- oracle_as_num_vec(oracle_get_inputs(cf_desc, "column_sd_ci_qchisq_df4")$values)
n_sd <- length(v_sd); df_sd <- n_sd - 1; s2_sd <- stats::var(v_sd)
cf_desc <- oracle_set_expected(cf_desc, "column_sd_ci_qchisq_df4", sqrt(df_sd * s2_sd / stats::qchisq(0.975, df = df_sd)), "sd_ci_lo")
cf_desc <- oracle_set_expected(cf_desc, "column_sd_ci_qchisq_df4", sqrt(df_sd * s2_sd / stats::qchisq(0.025, df = df_sd)), "sd_ci_hi")
cf_desc$versions <- NULL
cf_desc <- oracle_record_versions(cf_desc, packages = c("stats"))
oracle_save_case_file(p_desc, cf_desc)
cat(sprintf("Updated %s (%d cases)\n", p_desc, length(cf_desc$cases)))

# ============================================================================
# 3. frequency_distribution.json
# ============================================================================
p_freq <- "crates/stats/tests/oracles/frequency_distribution.json"
cf_freq <- oracle_load_case_file(p_freq)
cf_freq$generator <- GEN_REL
cf_freq$notes <- "Frequency distribution, histogram binning, ECDF, and Gaussian overlay oracles regenerated under pinned R 4.6.1 via stats_core_and_edge_oracles.R."

x1 <- oracle_as_num_vec(oracle_get_inputs(cf_freq, "x1_freedman_diaconis_and_explicit")$x1)
h_fd <- graphics::hist(x1, breaks = seq(min(x1), max(x1), length.out = grDevices::nclass.FD(x1) + 1L), plot = FALSE)
h_exp <- graphics::hist(x1, breaks = c(0, 5, 10, 15, 20), plot = FALSE)
ec1 <- stats::ecdf(x1)
cf_freq <- oracle_set_expected(cf_freq, "x1_freedman_diaconis_and_explicit", mean(x1), "mean")
cf_freq <- oracle_set_expected(cf_freq, "x1_freedman_diaconis_and_explicit", stats::sd(x1), "sd")
cf_freq <- oracle_set_expected(cf_freq, "x1_freedman_diaconis_and_explicit", stats::IQR(x1), "iqr")
cf_freq <- oracle_set_expected(cf_freq, "x1_freedman_diaconis_and_explicit", h_fd$breaks, "fd_edges")
cf_freq <- oracle_set_expected(cf_freq, "x1_freedman_diaconis_and_explicit", as.integer(h_fd$counts), "fd_counts")
cf_freq <- oracle_set_expected(cf_freq, "x1_freedman_diaconis_and_explicit", h_fd$density, "fd_density")
cf_freq <- oracle_set_expected(cf_freq, "x1_freedman_diaconis_and_explicit", ec1(h_fd$breaks[-1L]), "fd_ecdf")
cf_freq <- oracle_set_expected(cf_freq, "x1_freedman_diaconis_and_explicit", as.integer(h_exp$counts), "exp_counts")
cf_freq <- oracle_set_expected(cf_freq, "x1_freedman_diaconis_and_explicit", h_exp$density, "exp_density")
cf_freq <- oracle_set_expected(cf_freq, "x1_freedman_diaconis_and_explicit", ec1(h_exp$breaks[-1L]), "exp_ecdf")

x2 <- oracle_as_num_vec(oracle_get_inputs(cf_freq, "x2_scott_sturges_and_gaussian_overlay")$x2)
h_sc <- graphics::hist(x2, breaks = seq(min(x2), max(x2), length.out = grDevices::nclass.scott(x2) + 1L), plot = FALSE)
h_st <- graphics::hist(x2, breaks = seq(min(x2), max(x2), length.out = grDevices::nclass.Sturges(x2) + 1L), plot = FALSE)
ec2 <- stats::ecdf(x2)
cf_freq <- oracle_set_expected(cf_freq, "x2_scott_sturges_and_gaussian_overlay", as.integer(h_sc$counts), "scott_counts")
cf_freq <- oracle_set_expected(cf_freq, "x2_scott_sturges_and_gaussian_overlay", h_sc$density, "scott_density")
cf_freq <- oracle_set_expected(cf_freq, "x2_scott_sturges_and_gaussian_overlay", ec2(h_sc$breaks[-1L]), "scott_ecdf")
cf_freq <- oracle_set_expected(cf_freq, "x2_scott_sturges_and_gaussian_overlay", stats::dnorm(0, mean(x2), stats::sd(x2)), "dnorm_zero")
cf_freq <- oracle_set_expected(cf_freq, "x2_scott_sturges_and_gaussian_overlay", stats::pnorm(0, mean(x2), stats::sd(x2)), "pnorm_zero")
cf_freq <- oracle_set_expected(cf_freq, "x2_scott_sturges_and_gaussian_overlay", as.integer(h_st$counts), "sturges_counts")
cf_freq <- oracle_set_expected(cf_freq, "x2_scott_sturges_and_gaussian_overlay", h_st$density, "sturges_density")

x3 <- oracle_as_num_vec(oracle_get_inputs(cf_freq, "x3_right_closed_boundary_ties")$x3)
h3 <- graphics::hist(x3, breaks = c(0, 2, 4, 6, 8, 10), right = TRUE, plot = FALSE)
ec3 <- stats::ecdf(x3)
cf_freq <- oracle_set_expected(cf_freq, "x3_right_closed_boundary_ties", as.integer(h3$counts), "counts")
cf_freq <- oracle_set_expected(cf_freq, "x3_right_closed_boundary_ties", ec3(h3$breaks[-1L]), "ecdf")

cf_freq$versions <- NULL
cf_freq <- oracle_record_versions(cf_freq, packages = c("stats"))
oracle_save_case_file(p_freq, cf_freq)
cat(sprintf("Updated %s (%d cases)\n", p_freq, length(cf_freq$cases)))

# ============================================================================
# 4. summary_mode_matrix.json
# ============================================================================
p_sm <- "crates/stats/tests/oracles/summary_mode_matrix.json"
cf_sm <- oracle_load_case_file(p_sm)
cf_sm$generator <- GEN_REL
cf_sm$notes <- "Summary-mode Student t, Welch t, one-sample t, and balanced one-way ANOVA oracles regenerated under pinned R 4.6.1 via stats_core_and_edge_oracles.R."

inp_z <- oracle_get_inputs(cf_sm, "zar_ex8_1_student_t")
ra <- oracle_as_num_vec(inp_z$raw_a); rb <- oracle_as_num_vec(inp_z$raw_b)
tz <- stats::t.test(ra, rb, var.equal = TRUE)
cf_sm <- oracle_set_expected(cf_sm, "zar_ex8_1_student_t", unname(tz$parameter), "df")
cf_sm <- oracle_set_expected(cf_sm, "zar_ex8_1_student_t", unname(tz$statistic), "t")
cf_sm <- oracle_set_expected(cf_sm, "zar_ex8_1_student_t", unname(tz$p.value), "p_value")
cf_sm <- oracle_set_expected(cf_sm, "zar_ex8_1_student_t", mean(ra) - mean(rb), "diff")
cf_sm <- oracle_set_expected(cf_sm, "zar_ex8_1_student_t", unname(tz$stderr), "se_diff")

# Closed-form Welch: (10, 2, 10) vs (14, 6, 15); One-sample: (12, 2.5, 16, mu0=10)
v1 <- 2^2 / 10; v2 <- 6^2 / 15; se_w <- sqrt(v1 + v2)
t_w <- (10 - 14) / se_w
df_w <- (v1 + v2)^2 / (v1^2 / 9 + v2^2 / 14)
p_w <- 2 * stats::pt(-abs(t_w), df = df_w)
t_o <- (12 - 10) / (2.5 / sqrt(16))
df_o <- 15.0
p_o <- 2 * stats::pt(-abs(t_o), df = df_o)
cf_sm <- oracle_set_expected(cf_sm, "welch_and_one_sample_t_closed_form", t_w, "welch_t")
cf_sm <- oracle_set_expected(cf_sm, "welch_and_one_sample_t_closed_form", df_w, "welch_df")
cf_sm <- oracle_set_expected(cf_sm, "welch_and_one_sample_t_closed_form", p_w, "welch_p")
cf_sm <- oracle_set_expected(cf_sm, "welch_and_one_sample_t_closed_form", t_o, "one_sample_t")
cf_sm <- oracle_set_expected(cf_sm, "welch_and_one_sample_t_closed_form", df_o, "one_sample_df")
cf_sm <- oracle_set_expected(cf_sm, "welch_and_one_sample_t_closed_form", p_o, "one_sample_p")

# Balanced 3-group ANOVA: means (10, 15, 20), sd=2, n=5 -> SSb=250, SSw=48, df1=2, df2=12, F=31.25
ssb_an <- 5 * ((10 - 15)^2 + (15 - 15)^2 + (20 - 15)^2)
ssw_an <- 3 * 4 * 4
f_an <- (ssb_an / 2) / (ssw_an / 12)
msw_an <- ssw_an / 12
cf_sm <- oracle_set_expected(cf_sm, "one_way_anova_balanced_closed_form", f_an, "f")
cf_sm <- oracle_set_expected(cf_sm, "one_way_anova_balanced_closed_form", stats::pf(f_an, 2, 12, lower.tail = FALSE), "p_value")
cf_sm <- oracle_set_expected(cf_sm, "one_way_anova_balanced_closed_form", ssb_an / (ssb_an + ssw_an), "eta2")
cf_sm <- oracle_set_expected(cf_sm, "one_way_anova_balanced_closed_form", (ssb_an - 2 * msw_an) / (ssb_an + ssw_an + msw_an), "omega2")

cf_sm$versions <- NULL
cf_sm <- oracle_record_versions(cf_sm, packages = c("stats"))
oracle_save_case_file(p_sm, cf_sm)
cat(sprintf("Updated %s (%d cases)\n", p_sm, length(cf_sm$cases)))

# ============================================================================
# 5. two_group.json
# ============================================================================
p_tg <- "crates/stats/tests/oracles/two_group.json"
cf_tg <- oracle_load_case_file(p_tg)
cf_tg$generator <- GEN_REL
cf_tg$notes <- "Two-group Welch noncentral-t CI, Hodges-Lehmann 210x210, pairing correlation, and TOST nct probe regenerated under pinned R 4.6.1 via stats_core_and_edge_oracles.R; Pratt Wilcoxon exact case preserved verbatim."

inp_w <- oracle_get_inputs(cf_tg, "welch_noncentral_t_ci_pooled_df")
wa <- oracle_as_num_vec(inp_w$a); wb <- oracle_as_num_vec(inp_w$b)
wt <- stats::t.test(wa, wb, var.equal = FALSE)
na <- length(wa); nb <- length(wb); df_pool <- na + nb - 2
sp <- sqrt(((na - 1) * stats::var(wa) + (nb - 1) * stats::var(wb)) / df_pool)
d_w <- (mean(wa) - mean(wb)) / sp
j_w <- exp(lgamma(df_pool / 2) - 0.5 * log(df_pool / 2) - lgamma((df_pool - 1) / 2))
g_w <- d_w * j_w
scale_w <- sqrt(1 / na + 1 / nb)
t_pool <- d_w / scale_w
ncp_lo <- stats::uniroot(function(ncp) suppressWarnings(stats::pt(t_pool, df = df_pool, ncp = ncp)) - 0.975, c(t_pool - 20, t_pool + 20), tol = 1e-13)$root
ncp_hi <- stats::uniroot(function(ncp) suppressWarnings(stats::pt(t_pool, df = df_pool, ncp = ncp)) - 0.025, c(t_pool - 20, t_pool + 20), tol = 1e-13)$root
r2_w <- unname(wt$statistic)^2 / (unname(wt$statistic)^2 + unname(wt$parameter))
cf_tg <- oracle_set_expected(cf_tg, "welch_noncentral_t_ci_pooled_df", unname(wt$parameter), "df")
cf_tg <- oracle_set_expected(cf_tg, "welch_noncentral_t_ci_pooled_df", d_w, "cohens_d")
cf_tg <- oracle_set_expected(cf_tg, "welch_noncentral_t_ci_pooled_df", g_w, "hedges_g")
cf_tg <- oracle_set_expected(cf_tg, "welch_noncentral_t_ci_pooled_df", ncp_lo * scale_w, "d_ci_lo")
cf_tg <- oracle_set_expected(cf_tg, "welch_noncentral_t_ci_pooled_df", ncp_hi * scale_w, "d_ci_hi")
cf_tg <- oracle_set_expected(cf_tg, "welch_noncentral_t_ci_pooled_df", ncp_lo * scale_w * j_w, "g_ci_lo")
cf_tg <- oracle_set_expected(cf_tg, "welch_noncentral_t_ci_pooled_df", ncp_hi * scale_w * j_w, "g_ci_hi")
cf_tg <- oracle_set_expected(cf_tg, "welch_noncentral_t_ci_pooled_df", r2_w, "r_squared")

# Hodges-Lehmann 210x210
la <- 10.0 + ((0:209 * 37L) %% 101L) * 0.13 + (0:209) * 0.01
lb <- 7.0 + ((0:209 * 53L) %% 97L) * 0.11 + (0:209) * 0.012
diffs_hl <- sort(as.vector(outer(la, lb, "-")))
hl_exact <- stats::median(diffs_hl)
wt_hl <- stats::wilcox.test(la, lb, conf.int = TRUE)
m_hl <- length(la); n_hl <- length(lb)
mu_u <- m_hl * n_hl / 2; sd_u <- sqrt(m_hl * n_hl * (m_hl + n_hl + 1) / 12)
k_moses <- floor(mu_u - stats::qnorm(0.975) * sd_u + 0.5)
cf_tg <- oracle_set_expected(cf_tg, "hodges_lehmann_large_n_210x210", hl_exact, "hl_exact")
cf_tg <- oracle_set_expected(cf_tg, "hodges_lehmann_large_n_210x210", unname(wt_hl$estimate), "hl_r_wilcox")
cf_tg <- oracle_set_expected(cf_tg, "hodges_lehmann_large_n_210x210", diffs_hl[k_moses], "moses_ci_lo")
cf_tg <- oracle_set_expected(cf_tg, "hodges_lehmann_large_n_210x210", diffs_hl[length(diffs_hl) - k_moses + 1L], "moses_ci_hi")

# Pairing correlation
inp_pc <- oracle_get_inputs(cf_tg, "pairing_correlation_two_sided")
px <- oracle_as_num_vec(inp_pc$x)
ct_neg <- stats::cor.test(px, oracle_as_num_vec(inp_pc$y_neg), alternative = "two.sided")
ct_pos <- stats::cor.test(px, oracle_as_num_vec(inp_pc$y_pos), alternative = "two.sided")
cf_tg <- oracle_set_expected(cf_tg, "pairing_correlation_two_sided", unname(ct_neg$estimate), "neg_r")
cf_tg <- oracle_set_expected(cf_tg, "pairing_correlation_two_sided", unname(ct_neg$p.value), "neg_p")
cf_tg <- oracle_set_expected(cf_tg, "pairing_correlation_two_sided", unname(ct_pos$estimate), "pos_r")
cf_tg <- oracle_set_expected(cf_tg, "pairing_correlation_two_sided", unname(ct_pos$p.value), "pos_p")

# TOST nct probe
inp_tp <- oracle_get_inputs(cf_tg, "tost_standardized_nct_probe")
cf_tg <- oracle_set_expected(cf_tg, "tost_standardized_nct_probe", suppressWarnings(stats::pt(inp_tp$t, df = inp_tp$df, ncp = sqrt(inp_tp$n))))

# Paired Cohen's d_z and Hedges' g_z noncentral-t CI (R33.2)
inp_dz <- oracle_get_inputs(cf_tg, "paired_cohens_dz_noncentral_t_ci")
pa <- oracle_as_num_vec(inp_dz$a); pb <- oracle_as_num_vec(inp_dz$b)
pt_dz <- stats::t.test(pa, pb, paired = TRUE)
d_pair <- pa - pb; n_pair <- length(d_pair); df_pair <- n_pair - 1
dz_obs <- mean(d_pair) / stats::sd(d_pair)
t_dz <- unname(pt_dz$statistic)
ncp_dz_lo <- stats::uniroot(function(ncp) suppressWarnings(stats::pt(t_dz, df = df_pair, ncp = ncp)) - 0.975, c(t_dz - 30, t_dz + 30), tol = 1e-13)$root
ncp_dz_hi <- stats::uniroot(function(ncp) suppressWarnings(stats::pt(t_dz, df = df_pair, ncp = ncp)) - 0.025, c(t_dz - 30, t_dz + 30), tol = 1e-13)$root
dz_ci_lo <- ncp_dz_lo / sqrt(n_pair); dz_ci_hi <- ncp_dz_hi / sqrt(n_pair)
j_pair <- exp(lgamma(df_pair / 2) - 0.5 * log(df_pair / 2) - lgamma((df_pair - 1) / 2))
cf_tg <- oracle_set_expected(cf_tg, "paired_cohens_dz_noncentral_t_ci", dz_obs, "cohens_dz")
cf_tg <- oracle_set_expected(cf_tg, "paired_cohens_dz_noncentral_t_ci", dz_ci_lo, "dz_ci_lo")
cf_tg <- oracle_set_expected(cf_tg, "paired_cohens_dz_noncentral_t_ci", dz_ci_hi, "dz_ci_hi")
cf_tg <- oracle_set_expected(cf_tg, "paired_cohens_dz_noncentral_t_ci", j_pair * dz_obs, "hedges_gz")
cf_tg <- oracle_set_expected(cf_tg, "paired_cohens_dz_noncentral_t_ci", j_pair * dz_ci_lo, "gz_ci_lo")
cf_tg <- oracle_set_expected(cf_tg, "paired_cohens_dz_noncentral_t_ci", j_pair * dz_ci_hi, "gz_ci_hi")

# One-way ANOVA omega^2 and Cohen's f noncentral-F CI (Steiger 2004, eq. 16)
inp_om <- oracle_get_inputs(cf_tg, "one_way_omega_squared_noncentral_f_ci")
og1 <- oracle_as_num_vec(inp_om$g1); og2 <- oracle_as_num_vec(inp_om$g2); og3 <- oracle_as_num_vec(inp_om$g3)
oy <- c(og1, og2, og3)
ogrp <- factor(rep(c("g1", "g2", "g3"), c(length(og1), length(og2), length(og3))))
ofit <- summary(stats::aov(oy ~ ogrp))[[1]]
f_om <- ofit[1L, "F value"]; df1_om <- ofit[1L, "Df"]; df2_om <- ofit[2L, "Df"]
ssb_om <- ofit[1L, "Sum Sq"]; ssw_om <- ofit[2L, "Sum Sq"]; msw_om <- ofit[2L, "Mean Sq"]
n_om <- length(oy)
omega2_obs <- (ssb_om - df1_om * msw_om) / (ssb_om + ssw_om + msw_om)
ncp_f_lo <- stats::uniroot(function(ncp) suppressWarnings(stats::pf(f_om, df1_om, df2_om, ncp = ncp)) - 0.975, c(0, f_om * df1_om * 10 + 50), tol = 1e-13)$root
ncp_f_hi <- stats::uniroot(function(ncp) suppressWarnings(stats::pf(f_om, df1_om, df2_om, ncp = ncp)) - 0.025, c(0, f_om * df1_om * 10 + 50), tol = 1e-13)$root
om_ci_lo <- ncp_f_lo / (ncp_f_lo + n_om); om_ci_hi <- ncp_f_hi / (ncp_f_hi + n_om)
cf_tg <- oracle_set_expected(cf_tg, "one_way_omega_squared_noncentral_f_ci", omega2_obs, "omega_squared")
cf_tg <- oracle_set_expected(cf_tg, "one_way_omega_squared_noncentral_f_ci", om_ci_lo, "omega_sq_ci_lo")
cf_tg <- oracle_set_expected(cf_tg, "one_way_omega_squared_noncentral_f_ci", om_ci_hi, "omega_sq_ci_hi")
cf_tg <- oracle_set_expected(cf_tg, "one_way_omega_squared_noncentral_f_ci", sqrt(om_ci_lo / (1 - om_ci_lo)), "cohens_f_ci_lo")
cf_tg <- oracle_set_expected(cf_tg, "one_way_omega_squared_noncentral_f_ci", sqrt(om_ci_hi / (1 - om_ci_hi)), "cohens_f_ci_hi")

# Factorial 2x2 ANOVA partial eta^2 noncentral-F CI (Steiger 2004, eq. 16)
inp_fa <- oracle_get_inputs(cf_tg, "factorial_partial_eta_squared_noncentral_f_ci")
fa_y <- c(oracle_as_num_vec(inp_fa$a1_b1), oracle_as_num_vec(inp_fa$a1_b2), oracle_as_num_vec(inp_fa$a2_b1), oracle_as_num_vec(inp_fa$a2_b2))
fa_a <- factor(rep(c("A1", "A2"), each = 6L))
fa_b <- factor(rep(rep(c("B1", "B2"), each = 3L), 2L))
fa_tab <- summary(stats::aov(fa_y ~ fa_a * fa_b))[[1]]
f_fa <- fa_tab[1L, "F value"]; df1_fa <- fa_tab[1L, "Df"]; df2_fa <- fa_tab[4L, "Df"]
ssa_fa <- fa_tab[1L, "Sum Sq"]; sse_fa <- fa_tab[4L, "Sum Sq"]
n_fa <- length(fa_y)
peta2_a <- ssa_fa / (ssa_fa + sse_fa)
ncp_fa_lo <- stats::uniroot(function(ncp) suppressWarnings(stats::pf(f_fa, df1_fa, df2_fa, ncp = ncp)) - 0.975, c(0, f_fa * df1_fa * 10 + 100), tol = 1e-13)$root
ncp_fa_hi <- stats::uniroot(function(ncp) suppressWarnings(stats::pf(f_fa, df1_fa, df2_fa, ncp = ncp)) - 0.025, c(0, f_fa * df1_fa * 10 + 100), tol = 1e-13)$root
cf_tg <- oracle_set_expected(cf_tg, "factorial_partial_eta_squared_noncentral_f_ci", peta2_a, "peta2_a")
cf_tg <- oracle_set_expected(cf_tg, "factorial_partial_eta_squared_noncentral_f_ci", ncp_fa_lo / (ncp_fa_lo + n_fa), "peta2_a_ci_lo")
cf_tg <- oracle_set_expected(cf_tg, "factorial_partial_eta_squared_noncentral_f_ci", ncp_fa_hi / (ncp_fa_hi + n_fa), "peta2_a_ci_hi")

# Cliff's delta asymmetric CI with ties (Cliff 1996, eq. 5.5-5.7)
inp_cd <- oracle_get_inputs(cf_tg, "cliffs_delta_asymmetric_ci_with_ties")
ca <- oracle_as_num_vec(inp_cd$a); cb <- oracle_as_num_vec(inp_cd$b)
dom_m <- outer(ca, cb, function(x, y) sign(x - y))
cd_obs <- mean(dom_m)
di_cd <- rowMeans(dom_m); dj_cd <- colMeans(dom_m)
na_cd <- length(ca); nb_cd <- length(cb)
var_cd <- (nb_cd^2 * sum((di_cd - cd_obs)^2) + na_cd^2 * sum((dj_cd - cd_obs)^2) - sum((dom_m - cd_obs)^2)) / (na_cd * nb_cd * (na_cd - 1) * (nb_cd - 1))
z_cd <- stats::qnorm(0.975)
cd_den <- 1 - cd_obs^2 + z_cd^2 * var_cd
cd_half <- z_cd * sqrt(var_cd) * sqrt((1 - cd_obs^2)^2 + z_cd^2 * var_cd)
cf_tg <- oracle_set_expected(cf_tg, "cliffs_delta_asymmetric_ci_with_ties", cd_obs, "cliffs_delta")
cf_tg <- oracle_set_expected(cf_tg, "cliffs_delta_asymmetric_ci_with_ties", (cd_obs - cd_obs^3 - cd_half) / cd_den, "ci_lo")
cf_tg <- oracle_set_expected(cf_tg, "cliffs_delta_asymmetric_ci_with_ties", (cd_obs - cd_obs^3 + cd_half) / cd_den, "ci_hi")

# Run-blocked randomized block ANOVA & within-run contrasts (R33.18; Lew 2007)
inp_rb <- oracle_get_inputs(cf_tg, "run_blocked_lew2007_6days_3conds")
rb_c <- oracle_as_num_vec(inp_rb$ctrl); rb_d1 <- oracle_as_num_vec(inp_rb$drug1); rb_d2 <- oracle_as_num_vec(inp_rb$drug2)
rb_n <- length(rb_c)
rb_y <- c(rb_c, rb_d1, rb_d2)
rb_cond <- factor(rep(c("Ctrl", "Drug1", "Drug2"), each = rb_n))
rb_run <- factor(rep(seq_len(rb_n), times = 3L))
rb_tab <- summary(stats::aov(rb_y ~ rb_cond + rb_run))[[1]]
ms_res_rb <- rb_tab[3L, "Mean Sq"]; df_res_rb <- rb_tab[3L, "Df"]
se_rb <- sqrt(2 * ms_res_rb / rb_n)
t_rb <- stats::qt(0.975, df = df_res_rb)
diff_d1 <- mean(rb_d1 - rb_c); diff_d2 <- mean(rb_d2 - rb_c)
cf_tg <- oracle_set_expected(cf_tg, "run_blocked_lew2007_6days_3conds", rb_tab[1L, "F value"], "f_treatment")
cf_tg <- oracle_set_expected(cf_tg, "run_blocked_lew2007_6days_3conds", rb_tab[1L, "Pr(>F)"], "p_treatment")
cf_tg <- oracle_set_expected(cf_tg, "run_blocked_lew2007_6days_3conds", diff_d1, "diff_drug1")
cf_tg <- oracle_set_expected(cf_tg, "run_blocked_lew2007_6days_3conds", se_rb, "se_block")
cf_tg <- oracle_set_expected(cf_tg, "run_blocked_lew2007_6days_3conds", diff_d1 - t_rb * se_rb, "ci_drug1_lo")
cf_tg <- oracle_set_expected(cf_tg, "run_blocked_lew2007_6days_3conds", diff_d1 + t_rb * se_rb, "ci_drug1_hi")
cf_tg <- oracle_set_expected(cf_tg, "run_blocked_lew2007_6days_3conds", diff_d2, "diff_drug2")

cf_tg$versions <- NULL
cf_tg <- oracle_record_versions(cf_tg, packages = c("stats"))
oracle_save_case_file(p_tg, cf_tg)
cat(sprintf("Updated %s (%d cases)\n", p_tg, length(cf_tg$cases)))

# ============================================================================
# 6. power.json
# ============================================================================
p_pw <- "crates/stats/tests/oracles/power.json"
cf_pw <- oracle_load_case_file(p_pw)
cf_pw$generator <- GEN_REL
cf_pw$notes <- "Power analysis and sample-size oracles regenerated under pinned R 4.6.1 via stats_core_and_edge_oracles.R."

inp_pt <- oracle_get_inputs(cf_pw, "unpaired_t_equal_unequal_and_onesided")
pt_eq <- stats::power.t.test(delta = inp_pt$d, sd = 1, sig.level = inp_pt$alpha, power = inp_pt$power, type = "two.sample", alternative = "two.sided", strict = TRUE, tol = 1e-12)
pt_eq_ach <- stats::power.t.test(n = ceiling(pt_eq$n), delta = inp_pt$d, sd = 1, sig.level = inp_pt$alpha, type = "two.sample", alternative = "two.sided", strict = TRUE)
pt_1s <- stats::power.t.test(delta = inp_pt$d, sd = 1, sig.level = inp_pt$alpha, power = inp_pt$power, type = "two.sample", alternative = "one.sided", strict = TRUE, tol = 1e-12)
k_rat <- inp_pt$ratio_k
pow_k2 <- function(n1) {
  n2 <- k_rat * n1; df_k <- n1 + n2 - 2
  ncp_k <- inp_pt$d * sqrt(n1 * n2 / (n1 + n2))
  tc <- stats::qt(1 - inp_pt$alpha / 2, df = df_k)
  suppressWarnings(stats::pt(-tc, df = df_k, ncp = ncp_k) + stats::pt(tc, df = df_k, ncp = ncp_k, lower.tail = FALSE))
}
n1_k2 <- stats::uniroot(function(n1) pow_k2(n1) - inp_pt$power, c(2, 500), tol = 1e-12)$root
cf_pw <- oracle_set_expected(cf_pw, "unpaired_t_equal_unequal_and_onesided", pt_eq$n, "equal_continuous_n")
cf_pw <- oracle_set_expected(cf_pw, "unpaired_t_equal_unequal_and_onesided", pt_eq_ach$power, "equal_achieved_power")
cf_pw <- oracle_set_expected(cf_pw, "unpaired_t_equal_unequal_and_onesided", n1_k2, "k2_continuous_n")
cf_pw <- oracle_set_expected(cf_pw, "unpaired_t_equal_unequal_and_onesided", pow_k2(ceiling(n1_k2)), "k2_achieved_power")
cf_pw <- oracle_set_expected(cf_pw, "unpaired_t_equal_unequal_and_onesided", pt_1s$n, "onesided_continuous_n")

inp_p2 <- oracle_get_inputs(cf_pw, "paired_t_and_one_sample_t")
cf_pw <- oracle_set_expected(cf_pw, "paired_t_and_one_sample_t", stats::power.t.test(delta = inp_p2$d, sd = 1, sig.level = inp_p2$alpha, power = inp_p2$power, type = "paired", alternative = "two.sided", strict = TRUE, tol = 1e-12)$n, "paired_continuous_n")
cf_pw <- oracle_set_expected(cf_pw, "paired_t_and_one_sample_t", stats::power.t.test(delta = inp_p2$d, sd = 1, sig.level = inp_p2$alpha, power = inp_p2$power, type = "one.sample", alternative = "two.sided", strict = TRUE, tol = 1e-12)$n, "one_sample_continuous_n")
cf_pw <- oracle_set_expected(cf_pw, "paired_t_and_one_sample_t", stats::power.t.test(delta = inp_p2$d, sd = 1, sig.level = inp_p2$alpha, power = inp_p2$power, type = "one.sample", alternative = "one.sided", strict = TRUE, tol = 1e-12)$n, "one_sample_onesided_continuous_n")

inp_pa <- oracle_get_inputs(cf_pw, "one_way_anova_4groups")
pa_res <- stats::power.anova.test(groups = inp_pa$groups, between.var = stats::var(c(10, 10, 12, 12)), within.var = 16, sig.level = inp_pa$alpha, power = inp_pa$power)
pa_ach <- stats::power.anova.test(groups = inp_pa$groups, n = ceiling(pa_res$n), between.var = stats::var(c(10, 10, 12, 12)), within.var = 16, sig.level = inp_pa$alpha)
cf_pw <- oracle_set_expected(cf_pw, "one_way_anova_4groups", pa_res$n, "continuous_n")
cf_pw <- oracle_set_expected(cf_pw, "one_way_anova_4groups", pa_ach$power, "achieved_power")

inp_pp <- oracle_get_inputs(cf_pw, "two_proportions_pooled_cc_and_cohens_h")
pp_res <- stats::power.prop.test(p1 = inp_pp$p1, p2 = inp_pp$p2, sig.level = inp_pp$alpha, power = inp_pp$power, strict = TRUE, tol = 1e-12)
pp_ach <- stats::power.prop.test(n = ceiling(pp_res$n), p1 = inp_pp$p1, p2 = inp_pp$p2, sig.level = inp_pp$alpha, strict = TRUE)
# Fleiss (1981) continuity-corrected sample size
n0_fl <- pp_res$n
n_cc <- (n0_fl / 4) * (1 + sqrt(1 + 4 / (n0_fl * abs(inp_pp$p1 - inp_pp$p2))))^2
# Cohen's h
h_coh <- 2 * (asin(sqrt(inp_pp$p1)) - asin(sqrt(inp_pp$p2)))
n_h <- 2 * ((stats::qnorm(1 - inp_pp$alpha / 2) + stats::qnorm(inp_pp$power)) / h_coh)^2
cf_pw <- oracle_set_expected(cf_pw, "two_proportions_pooled_cc_and_cohens_h", pp_res$n, "pooled_continuous_n")
cf_pw <- oracle_set_expected(cf_pw, "two_proportions_pooled_cc_and_cohens_h", pp_ach$power, "pooled_achieved_power")
cf_pw <- oracle_set_expected(cf_pw, "two_proportions_pooled_cc_and_cohens_h", n_cc, "cc_continuous_n")
cf_pw <- oracle_set_expected(cf_pw, "two_proportions_pooled_cc_and_cohens_h", n_h, "cohens_h_continuous_n")

inp_cor <- oracle_get_inputs(cf_pw, "correlation_power_methods")
zr <- atanh(inp_cor$r); za <- stats::qnorm(1 - inp_cor$alpha / 2)
pow_fz <- function(n) stats::pnorm(zr * sqrt(n - 3) - za) + stats::pnorm(-zr * sqrt(n - 3) - za)
n_fz <- stats::uniroot(function(n) pow_fz(n) - inp_cor$power, c(4, 1000), tol = 1e-12)$root
pow_fzt <- function(n) {
  tc <- stats::qt(1 - inp_cor$alpha / 2, df = n - 2)
  rc <- tc / sqrt(tc^2 + n - 2)
  zc <- atanh(rc)
  zm <- zr + inp_cor$r / (2 * (n - 1))
  stats::pnorm((zm - zc) * sqrt(n - 3)) + stats::pnorm((-zm - zc) * sqrt(n - 3))
}
n_fzt <- stats::uniroot(function(n) pow_fzt(n) - inp_cor$power, c(4, 1000), tol = 1e-12)$root
# Hotelling (1953) exact bivariate-normal density of sample r integrated over (-rc, rc)
hotelling_r_pdf <- function(r_vec, n, rho) {
  vapply(r_vec, function(rv) {
    z <- (1 + rho * rv) / 2
    # 2F1(1/2, 1/2; n - 1/2; z) converging series
    term <- 1.0; s <- 1.0
    for (k in 0:80) {
      term <- term * (0.5 + k) * (0.5 + k) / ((n - 0.5 + k) * (k + 1)) * z
      s <- s + term
      if (abs(term) < 1e-16 * abs(s)) break
    }
    log_c <- log(n - 2) + lgamma(n - 1) - 0.5 * log(2 * pi) - lgamma(n - 0.5)
    log_v <- log_c + ((n - 1) / 2) * log(1 - rho^2) + ((n - 4) / 2) * log(1 - rv^2) - (n - 1.5) * log(1 - rho * rv)
    exp(log_v) * s
  }, numeric(1L))
}
n_ex <- 84
tc_ex <- stats::qt(1 - inp_cor$alpha / 2, df = n_ex - 2)
rc_ex <- tc_ex / sqrt(tc_ex^2 + n_ex - 2)
pow_ex <- 1.0 - stats::integrate(hotelling_r_pdf, -rc_ex, rc_ex, n = n_ex, rho = inp_cor$r, rel.tol = 1e-13, abs.tol = 1e-14)$value
cf_pw <- oracle_set_expected(cf_pw, "correlation_power_methods", n_fz, "fisher_z_continuous_n")
cf_pw <- oracle_set_expected(cf_pw, "correlation_power_methods", pow_fz(ceiling(n_fz)), "fisher_z_achieved_power")
cf_pw <- oracle_set_expected(cf_pw, "correlation_power_methods", n_fzt, "fisher_z_tcrit_continuous_n")
cf_pw <- oracle_set_expected(cf_pw, "correlation_power_methods", pow_ex, "exact_t_achieved_power")

inp_cs <- oracle_get_inputs(cf_pw, "chi_square_and_simple_linear_regression")
xcrit <- stats::qchisq(1 - inp_cs$alpha, df = inp_cs$df)
n_chi2 <- stats::uniroot(function(n) stats::pchisq(xcrit, df = inp_cs$df, ncp = n * inp_cs$w^2, lower.tail = FALSE) - inp_cs$power, c(1, 1000), tol = 1e-12)$root
pow_chi2 <- stats::pchisq(xcrit, df = inp_cs$df, ncp = ceiling(n_chi2) * inp_cs$w^2, lower.tail = FALSE)
pow_reg <- function(n) stats::pf(stats::qf(1 - inp_cs$alpha, 1, n - 2), 1, n - 2, ncp = n * inp_cs$f2, lower.tail = FALSE)
n_reg <- stats::uniroot(function(n) pow_reg(n) - inp_cs$power, c(4, 1000), tol = 1e-12)$root
cf_pw <- oracle_set_expected(cf_pw, "chi_square_and_simple_linear_regression", n_chi2, "chi2_continuous_n")
cf_pw <- oracle_set_expected(cf_pw, "chi_square_and_simple_linear_regression", pow_chi2, "chi2_achieved_power")
cf_pw <- oracle_set_expected(cf_pw, "chi_square_and_simple_linear_regression", n_reg, "reg_continuous_n")
cf_pw <- oracle_set_expected(cf_pw, "chi_square_and_simple_linear_regression", pow_reg(ceiling(n_reg)), "reg_achieved_power")

cf_pw$versions <- NULL
cf_pw <- oracle_record_versions(cf_pw, packages = c("stats"))
oracle_save_case_file(p_pw, cf_pw)
cat(sprintf("Updated %s (%d cases)\n", p_pw, length(cf_pw$cases)))

# ============================================================================
# 7. core_gaps.json
# ============================================================================
p_cg <- "crates/stats/tests/oracles/core_gaps.json"
cf_cg <- oracle_load_case_file(p_cg)
cf_cg$generator <- GEN_REL
cf_cg$notes <- "Core gap tool oracles (cov2cor, Cox AIC/profile, silhouette/hclust/PCA, TukeyHSD 90%/99%) regenerated under pinned R 4.6.1 via stats_core_and_edge_oracles.R; regression/published/exact cases preserved verbatim."

cov_m <- oracle_as_num_matrix(oracle_get_inputs(cf_cg, "glm_cov2cor")$cov)
cf_cg <- oracle_set_expected(cf_cg, "glm_cov2cor", stats::cov2cor(cov_m))

inp_cx <- oracle_get_inputs(cf_cg, "cox_aic_aicc_and_profile_survival")
ll_cx <- inp_cx$loglik; k_cx <- inp_cx$k; ne_cx <- inp_cx$n_events
aic_cx <- -2 * ll_cx + 2 * k_cx
aicc_cx <- aic_cx + (2 * k_cx * (k_cx + 1)) / (ne_cx - k_cx - 1)
bs_cx <- oracle_as_num_vec(inp_cx$baseline_surv)
beta_cx <- oracle_as_num_vec(inp_cx$beta)
mx_cx <- oracle_as_num_vec(inp_cx$mean_x)
nx_cx <- oracle_as_num_vec(inp_cx$new_x)
prof_surv <- bs_cx^exp(sum(beta_cx * (nx_cx - mx_cx)))
cf_cg <- oracle_set_expected(cf_cg, "cox_aic_aicc_and_profile_survival", aic_cx, "cox_aic")
cf_cg <- oracle_set_expected(cf_cg, "cox_aic_aicc_and_profile_survival", aicc_cx, "cox_aicc")
cf_cg <- oracle_set_expected(cf_cg, "cox_aic_aicc_and_profile_survival", prof_surv, "profile_surv_x2")

inp_cl <- oracle_get_inputs(cf_cg, "clustering_silhouette_hclust_and_pca")
pts_cl <- oracle_as_num_matrix(inp_cl$pts)
d_cl <- stats::dist(pts_cl)
sil_cl <- cluster::silhouette(c(1L, 1L, 1L, 2L, 2L, 2L), d_cl)
hc_cl <- stats::hclust(d_cl, method = "complete")
pca_cl <- stats::prcomp(oracle_as_num_matrix(inp_cl$pca_rows), center = TRUE, scale. = TRUE)
cf_cg <- oracle_set_expected(cf_cg, "clustering_silhouette_hclust_and_pca", mean(sil_cl[, "sil_width"]), "mean_silhouette")
cf_cg <- oracle_set_expected(cf_cg, "clustering_silhouette_hclust_and_pca", unname(hc_cl$height), "hclust_complete_heights")
cf_cg <- oracle_set_expected(cf_cg, "clustering_silhouette_hclust_and_pca", unname(pca_cl$sdev^2), "pca_eigenvalues")

# TukeyHSD 90% and 99% CI: A=(10,11,12,13), B=(15,16,17,18), C=(20,21,22,23) -> mean=(11.5,16.5,21.5), var=5/3
yg_tk <- c(10, 11, 12, 13, 15, 16, 17, 18, 20, 21, 22, 23)
g_tk <- factor(rep(c("A", "B", "C"), each = 4))
aov_tk <- stats::aov(yg_tk ~ g_tk)
tk90 <- stats::TukeyHSD(aov_tk, conf.level = 0.90)$g_tk["B-A", ]
tk99 <- stats::TukeyHSD(aov_tk, conf.level = 0.99)$g_tk["B-A", ]
cf_cg <- oracle_set_expected(cf_cg, "tukey_hsd_90_99_ci", unname(tk90["lwr"]), "tukey90_lo")
cf_cg <- oracle_set_expected(cf_cg, "tukey_hsd_90_99_ci", unname(tk90["upr"]), "tukey90_hi")
cf_cg <- oracle_set_expected(cf_cg, "tukey_hsd_90_99_ci", unname(tk99["lwr"]), "tukey99_lo")
cf_cg <- oracle_set_expected(cf_cg, "tukey_hsd_90_99_ci", unname(tk99["upr"]), "tukey99_hi")
cf_cg <- oracle_set_expected(cf_cg, "tukey_hsd_90_99_ci", unname(tk90["p adj"]), "tukey_padj")

cf_cg$versions <- NULL
cf_cg <- oracle_record_versions(cf_cg, packages = c("cluster", "stats", "survival"))
oracle_save_case_file(p_cg, cf_cg)
cat(sprintf("Updated %s (%d cases)\n", p_cg, length(cf_cg$cases)))

# ============================================================================
# 8. contingency.json
# ============================================================================
p_ct <- "crates/stats/tests/oracles/contingency.json"
cf_ct <- oracle_load_case_file(p_ct)
cf_ct$generator <- GEN_REL
cf_ct$notes <- "Contingency chi-square, Cochran-Armitage, GOF/exact binomial, and Barnard CSM boundary oracles regenerated under pinned R 4.6.1 via stats_core_and_edge_oracles.R; exact/published cases preserved verbatim."

ct_pr <- stats::chisq.test(matrix(c(10, 2, 3, 9), nrow = 2, byrow = TRUE), correct = FALSE)
ct_pc <- stats::chisq.test(matrix(c(10, 2, 3, 9, 4, 4), nrow = 3, byrow = TRUE), correct = FALSE)
cf_ct <- oracle_set_expected(cf_ct, "empty_margin_chisq_2x2_and_3x2", unname(ct_pr$statistic), "padded_row_chi2")
cf_ct <- oracle_set_expected(cf_ct, "empty_margin_chisq_2x2_and_3x2", unname(ct_pr$p.value), "padded_row_p")
cf_ct <- oracle_set_expected(cf_ct, "empty_margin_chisq_2x2_and_3x2", unname(ct_pc$statistic), "padded_col_chi2")
cf_ct <- oracle_set_expected(cf_ct, "empty_margin_chisq_2x2_and_3x2", unname(ct_pc$p.value), "padded_col_p")
cf_ct <- oracle_set_expected(cf_ct, "empty_margin_chisq_2x2_and_3x2", sqrt(unname(ct_pc$statistic) / 32), "padded_col_v")

ca4 <- stats::prop.trend.test(c(15, 10, 8, 3), rep(20, 4))
cf_ct <- oracle_set_expected(cf_ct, "cochran_armitage_4dose", sqrt(unname(ca4$statistic)), "abs_z")
cf_ct <- oracle_set_expected(cf_ct, "cochran_armitage_4dose", unname(ca4$p.value), "p_value")

cf_ct <- oracle_set_expected(cf_ct, "parts_of_whole_gof_and_binomial", unname(stats::chisq.test(c(50, 30, 20))$p.value), "gof_s0_p")
cf_ct <- oracle_set_expected(cf_ct, "parts_of_whole_gof_and_binomial", unname(stats::chisq.test(c(34, 33, 33))$p.value), "gof_s1_p")
cf_ct <- oracle_set_expected(cf_ct, "parts_of_whole_gof_and_binomial", unname(stats::binom.test(9, 10, 0.5)$p.value), "bin_9_10_p")

# Cochran-Armitage with gap (scores 0, 2, 3) vs contiguous (scores 0, 1, 2)
ca_gap <- stats::prop.trend.test(c(20, 5, 5), rep(20, 3), score = c(0, 2, 3))
ca_cnt <- stats::prop.trend.test(c(20, 5, 5), rep(20, 3), score = c(0, 1, 2))
cf_ct <- oracle_set_expected(cf_ct, "cochran_armitage_gap_and_csm_boundary", -sqrt(unname(ca_gap$statistic)), "ca_gap_z")
cf_ct <- oracle_set_expected(cf_ct, "cochran_armitage_gap_and_csm_boundary", -sqrt(unname(ca_cnt$statistic)), "ca_contig_z")
# Barnard (1947) CSM exact sup_pi for (a=2, b=0; c=19, d=481) -> n1=2, n2=500;
# Under CSM ordering with n1=2, n2=500, extreme two-sided critical set for (2, 19) is:
# (i=2, j<=19) U (i=0, j>=481) (symmetric corners).
csm_prob <- function(pi) {
  stats::dbinom(2, 2, pi) * stats::pbinom(19, 500, pi) + stats::dbinom(0, 2, pi) * stats::pbinom(480, 500, pi, lower.tail = FALSE)
}
csm_opt <- stats::optimize(csm_prob, interval = c(1e-6, 0.5), maximum = TRUE, tol = 1e-12)
cf_ct <- oracle_set_expected(cf_ct, "cochran_armitage_gap_and_csm_boundary", csm_opt$objective, "csm_2_0_19_481_p")

obs_m <- c(315, 101, 108, 32)
exp_m <- sum(obs_m) * c(9, 3, 3, 1) / 16
cf_ct <- oracle_set_expected(cf_ct, "mendel_gof_and_binomial_sterne", unname(stats::chisq.test(obs_m, p = c(9, 3, 3, 1) / 16)$statistic), "mendel_chi2")
cf_ct <- oracle_set_expected(cf_ct, "mendel_gof_and_binomial_sterne", 2 * sum(obs_m * log(obs_m / exp_m)), "mendel_g2")
cf_ct <- oracle_set_expected(cf_ct, "mendel_gof_and_binomial_sterne", unname(stats::binom.test(0, 10, 0.2)$p.value), "binom_0_10_02_sterne")

m_r34 <- matrix(c(14, 6, 5, 15), nrow = 2, byrow = TRUE)
cf_ct <- oracle_set_expected(cf_ct, "reciprocal_or_percentages_and_large_n_fallback", (m_r34[1, 2] * m_r34[2, 1]) / (m_r34[1, 1] * m_r34[2, 2]), "reciprocal_or")
cf_ct <- oracle_set_expected(cf_ct, "reciprocal_or_percentages_and_large_n_fallback", (prop.table(m_r34, 1) * 100)[1, 1], "row_pct_00")
cf_ct <- oracle_set_expected(cf_ct, "reciprocal_or_percentages_and_large_n_fallback", (prop.table(m_r34, 2) * 100)[1, 1], "col_pct_00")
cf_ct <- oracle_set_expected(cf_ct, "reciprocal_or_percentages_and_large_n_fallback", (prop.table(m_r34) * 100)[2, 2], "total_pct_11")
ct_big <- stats::chisq.test(matrix(c(300000, 200000, 299000, 201001), nrow = 2, byrow = TRUE), correct = FALSE)
cf_ct <- oracle_set_expected(cf_ct, "reciprocal_or_percentages_and_large_n_fallback", unname(ct_big$statistic), "large_n_chi2")
cf_ct <- oracle_set_expected(cf_ct, "reciprocal_or_percentages_and_large_n_fallback", unname(ct_big$p.value), "large_n_p")

cf_ct$versions <- NULL
cf_ct <- oracle_record_versions(cf_ct, packages = c("stats"))
oracle_save_case_file(p_ct, cf_ct)
cat(sprintf("Updated %s (%d cases)\n", p_ct, length(cf_ct$cases)))
