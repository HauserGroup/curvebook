# Independent base R 4.6.1 reference generator for `crates/fit/tests/oracles/relative_potency.json`.
# Uses only base R `stats` (nls, confint, vcov, anova, qt, pt, pf) — zero external R packages.
#
# References:
# - Fieller, E. C. (1954). Some problems in interval estimation. JRSS Series B 16(2), 175-185.
# - Finney, D. J. (1978). Statistical Method in Biological Assay (3rd ed.). Charles Griffin.
# - Bates, D. M. & Watts, D. G. (1988). Nonlinear Regression Analysis and Its Applications. Wiley.
# - Venzon, D. J. & Moolgavkar, S. H. (1988). Applied Statistics 37(1), 87-94.
# - Ritz, C., Baty, F., Streibig, J. C., & Gerhard, D. (2015). Dose-Response Analysis Using R.
#   PLoS ONE 10(12), e0146021.
#
# Run from repository root:
#   Rscript crates/fit/tests/reference/relative_potency_oracles.R [case_file_path]

source("crates/testkit/reference/oracle_io.R")

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/fit/tests/oracles/relative_potency.json"

nls_ctrl <- stats::nls.control(tol = 1e-6, minFactor = 1e-12, maxiter = 500L)

# Fieller (1954) exact ratio confidence set for R = num / den by direct
# numerical inversion of Fieller's defining pivotal t-test via base R
# `stats::uniroot` on `stats::vcov(nls_fit)` and `stats::qt(...)`:
#   T(R) = (num - R * den) / sqrt(v_nn - 2 * R * v_nd + R^2 * v_dd) = +/- t_{alpha/2, df}
# Never mirrors CurveBook's closed-form quadratic solver.
fieller_ratio <- function(num, den, v_nn, v_dd, v_nd, df, level = 0.95) {
  tcrit <- stats::qt(0.5 + level / 2.0, df = df)
  se_den <- sqrt(v_dd)
  t_den <- abs(den) / se_den
  g <- (tcrit / t_den)^2
  est <- num / den
  # Bounded iff 0 lies strictly outside the (1 - alpha) CI of the denominator (|den|/se_den > tcrit).
  if (t_den <= tcrit) {
    return(list(est = est, g = g, bounded = FALSE, lo = NA_real_, hi = NA_real_))
  }
  pivot <- function(r) {
    v <- v_nn - 2.0 * r * v_nd + r * r * v_dd
    (num - r * den) / sqrt(v)
  }
  # Bracket lower root (T(r) = +tcrit, r < est) and upper root (T(r) = -tcrit, r > est)
  step <- max(abs(est), 1.0) * 0.5
  lo_left <- est - step
  while (pivot(lo_left) < tcrit) {
    step <- step * 2.0
    lo_left <- est - step
  }
  lo <- stats::uniroot(function(r) pivot(r) - tcrit, c(lo_left, est), tol = 1e-13)$root

  step <- max(abs(est), 1.0) * 0.5
  hi_right <- est + step
  while (pivot(hi_right) > -tcrit) {
    step <- step * 2.0
    hi_right <- est + step
  }
  hi <- stats::uniroot(function(r) pivot(r) + tcrit, c(est, hi_right), tol = 1e-13)$root

  # Verify the defining Fieller pivotal t-test criterion directly at both roots
  stopifnot(abs(pivot(lo) - tcrit) < 1e-10, abs(pivot(hi) + tcrit) < 1e-10)
  list(est = est, g = g, bounded = TRUE, lo = lo, hi = hi)
}

# ============================================================================
# Case 1: Two 4PL curves with shared Bottom, Top, HillSlope — scale invariance
#         between linear concentration (agonist_vs_response_4pl) and log10
#         concentration (log_agonist_vs_response_4pl).
# Curve A (Reference): EC50 ~ 10 nM (LogEC50 ~ 1.0)
# Curve B (Test, more potent): EC50 ~ 2.5 nM (LogEC50 ~ 0.4) -> RP = EC50_A / EC50_B ~ 4.0
# ============================================================================
c1_x_conc <- c(0.01, 0.03, 0.1, 0.3, 1.0, 3.0, 10.0, 30.0, 100.0, 300.0)
c1_x_log <- log10(c1_x_conc)
c1_y_a <- c(4.7, 5.5, 6.2, 7.6, 13.4, 26.8, 52.1, 77.9, 91.8, 97.6)
c1_y_b <- c(5.3, 6.0, 8.9, 15.1, 31.8, 56.9, 80.7, 93.4, 97.5, 99.6)

df_c1_lin <- data.frame(
  x = c(c1_x_conc, c1_x_conc),
  y = c(c1_y_a, c1_y_b),
  is_b = c(rep(0.0, length(c1_x_conc)), rep(1.0, length(c1_x_conc)))
)
df_c1_log <- data.frame(
  x = c(c1_x_log, c1_x_log),
  y = c(c1_y_a, c1_y_b),
  is_b = c(rep(0.0, length(c1_x_log)), rep(1.0, length(c1_x_log)))
)

fit_c1_lin <- stats::nls(
  y ~ bottom + (top - bottom) * x^h / (((1.0 - is_b) * ec50_a + is_b * ec50_b)^h + x^h),
  data = df_c1_lin,
  start = list(bottom = 5.0, top = 100.0, ec50_a = 10.0, ec50_b = 2.5, h = 1.0),
  control = nls_ctrl
)
fit_c1_rp <- stats::nls(
  y ~ bottom + (top - bottom) * x^h / (((1.0 - is_b) * (rp * ec50_b) + is_b * ec50_b)^h + x^h),
  data = df_c1_lin,
  start = list(bottom = 5.0, top = 100.0, rp = 4.0, ec50_b = 2.5, h = 1.0),
  control = nls_ctrl
)
fit_c1_fc <- stats::nls(
  y ~ bottom + (top - bottom) * x^h / (((1.0 - is_b) * ec50_a + is_b * (fc * ec50_a))^h + x^h),
  data = df_c1_lin,
  start = list(bottom = 5.0, top = 100.0, ec50_a = 10.0, fc = 0.25, h = 1.0),
  control = nls_ctrl
)
fit_c1_log <- stats::nls(
  y ~ bottom + (top - bottom) / (1.0 + 10.0^((logec50_a + is_b * delta - x) * h)),
  data = df_c1_log,
  start = list(bottom = 5.0, top = 100.0, logec50_a = 1.0, delta = -0.6, h = 1.0),
  control = nls_ctrl
)

c1_ec50_a <- unname(stats::coef(fit_c1_lin)["ec50_a"])
c1_ec50_b <- unname(stats::coef(fit_c1_lin)["ec50_b"])
c1_df <- stats::df.residual(fit_c1_lin)
V_c1 <- stats::vcov(fit_c1_lin)

c1_rp_est <- unname(stats::coef(fit_c1_rp)["rp"])
c1_fc_est <- unname(stats::coef(fit_c1_fc)["fc"])
c1_rp_prof <- unname(stats::confint(fit_c1_rp, parm = "rp", level = 0.95))
c1_fc_prof <- unname(stats::confint(fit_c1_fc, parm = "fc", level = 0.95))
c1_log_delta <- unname(stats::coef(fit_c1_log)["delta"])
c1_log_prof <- unname(stats::confint(fit_c1_log, parm = "delta", level = 0.95))

# Verify parameterization invariance between linear and log10 R nls fits
stopifnot(abs(c1_rp_est - 10.0^(-c1_log_delta)) / c1_rp_est < 1e-7)
stopifnot(abs(c1_fc_est - 10.0^(c1_log_delta)) / c1_fc_est < 1e-7)
stopifnot(abs(c1_rp_prof[1L] - 10.0^(-c1_log_prof[2L])) / c1_rp_prof[1L] < 1e-4)
stopifnot(abs(c1_rp_prof[2L] - 10.0^(-c1_log_prof[1L])) / c1_rp_prof[2L] < 1e-4)
stopifnot(abs(c1_fc_prof[1L] - 1.0 / c1_rp_prof[2L]) / c1_fc_prof[1L] < 1e-4)
stopifnot(abs(c1_fc_prof[2L] - 1.0 / c1_rp_prof[1L]) / c1_fc_prof[2L] < 1e-4)

c1_fieller_rp <- fieller_ratio(
  num = c1_ec50_a, den = c1_ec50_b,
  v_nn = V_c1["ec50_a", "ec50_a"], v_dd = V_c1["ec50_b", "ec50_b"], v_nd = V_c1["ec50_a", "ec50_b"],
  df = c1_df
)
c1_fieller_fc <- fieller_ratio(
  num = c1_ec50_b, den = c1_ec50_a,
  v_nn = V_c1["ec50_b", "ec50_b"], v_dd = V_c1["ec50_a", "ec50_a"], v_nd = V_c1["ec50_a", "ec50_b"],
  df = c1_df
)
stopifnot(c1_fieller_rp$bounded, c1_fieller_fc$bounded)
stopifnot(abs(c1_fieller_fc$lo - 1.0 / c1_fieller_rp$hi) < 1e-12)
stopifnot(abs(c1_fieller_fc$hi - 1.0 / c1_fieller_rp$lo) < 1e-12)

# ============================================================================
# Case 2: Noisier linear-scale 4PL pair (shared nuisance) where Fieller g is
#         non-trivial (~0.06-0.20), producing pronounced ratio CI asymmetry
#         and measurable separation between profile-likelihood and Fieller CIs.
# ============================================================================
c2_x_conc <- c(0.1, 0.3, 1.0, 3.0, 10.0, 30.0, 100.0, 300.0)
c2_y_a <- c(9.4, 2.4, 17.7, 16.8, 54.5, 67.5, 93.9, 93.2)
c2_y_b <- c(4.2, 17.5, 17.2, 50.7, 67.0, 93.3, 92.7, 101.4)

df_c2 <- data.frame(
  x = c(c2_x_conc, c2_x_conc),
  y = c(c2_y_a, c2_y_b),
  is_b = c(rep(0.0, length(c2_x_conc)), rep(1.0, length(c2_x_conc)))
)

fit_c2_lin <- stats::nls(
  y ~ bottom + (top - bottom) * x^h / (((1.0 - is_b) * ec50_a + is_b * ec50_b)^h + x^h),
  data = df_c2,
  start = list(bottom = 5.0, top = 100.0, ec50_a = 12.0, ec50_b = 4.0, h = 1.0),
  control = nls_ctrl
)
fit_c2_rp <- stats::nls(
  y ~ bottom + (top - bottom) * x^h / (((1.0 - is_b) * (rp * ec50_b) + is_b * ec50_b)^h + x^h),
  data = df_c2,
  start = list(bottom = 5.0, top = 100.0, rp = 3.0, ec50_b = 4.0, h = 1.0),
  control = nls_ctrl
)
fit_c2_fc <- stats::nls(
  y ~ bottom + (top - bottom) * x^h / (((1.0 - is_b) * ec50_a + is_b * (fc * ec50_a))^h + x^h),
  data = df_c2,
  start = list(bottom = 5.0, top = 100.0, ec50_a = 12.0, fc = 0.33, h = 1.0),
  control = nls_ctrl
)

c2_ec50_a <- unname(stats::coef(fit_c2_lin)["ec50_a"])
c2_ec50_b <- unname(stats::coef(fit_c2_lin)["ec50_b"])
c2_df <- stats::df.residual(fit_c2_lin)
V_c2 <- stats::vcov(fit_c2_lin)

c2_rp_est <- unname(stats::coef(fit_c2_rp)["rp"])
c2_fc_est <- unname(stats::coef(fit_c2_fc)["fc"])
c2_rp_prof <- unname(stats::confint(fit_c2_rp, parm = "rp", level = 0.95))
c2_fc_prof <- unname(stats::confint(fit_c2_fc, parm = "fc", level = 0.95))
c2_fieller_rp <- fieller_ratio(
  num = c2_ec50_a, den = c2_ec50_b,
  v_nn = V_c2["ec50_a", "ec50_a"], v_dd = V_c2["ec50_b", "ec50_b"], v_nd = V_c2["ec50_a", "ec50_b"],
  df = c2_df
)
c2_fieller_fc <- fieller_ratio(
  num = c2_ec50_b, den = c2_ec50_a,
  v_nn = V_c2["ec50_b", "ec50_b"], v_dd = V_c2["ec50_a", "ec50_a"], v_nd = V_c2["ec50_a", "ec50_b"],
  df = c2_df
)
stopifnot(c2_fieller_rp$bounded, c2_fieller_fc$bounded)
stopifnot(c2_fieller_rp$g > 0.05, c2_fieller_rp$g < 0.8)
stopifnot(c2_fieller_fc$g > 0.05, c2_fieller_fc$g < 0.8)
stopifnot(abs(c2_fieller_fc$lo - 1.0 / c2_fieller_rp$hi) < 1e-12)
stopifnot(abs(c2_fieller_fc$hi - 1.0 / c2_fieller_rp$lo) < 1e-12)

# ============================================================================
# Case 3: Unbounded Fieller regime (g >= 1) on linear-scale 4PL with positive
#         EC50 point estimates (EC50_A ~ 12.3, EC50_B ~ 4.3, h ~ 1.02) and
#         large SEs relative to EC50 so both g_rp >= 1 and g_fc >= 1.
# ============================================================================
c3_x_conc <- c(0.1, 0.3, 1.0, 3.0, 10.0, 30.0, 100.0, 300.0)
c3_y_a <- c(13.8, -3.7, 24.3, 8.0, 62.2, 60.9, 98.8, 89.3)
c3_y_b <- c(0.3, 24.6, 9.0, 56.7, 59.9, 98.8, 88.3, 104.8)

df_c3 <- data.frame(
  x = c(c3_x_conc, c3_x_conc),
  y = c(c3_y_a, c3_y_b),
  is_b = c(rep(0.0, length(c3_x_conc)), rep(1.0, length(c3_x_conc)))
)
fit_c3 <- stats::nls(
  y ~ bottom + (top - bottom) * x^h / (((1.0 - is_b) * ec50_a + is_b * ec50_b)^h + x^h),
  data = df_c3,
  start = list(bottom = 5.0, top = 100.0, ec50_a = 12.0, ec50_b = 4.0, h = 1.0),
  control = nls_ctrl
)
c3_ec50_a <- unname(stats::coef(fit_c3)["ec50_a"])
c3_ec50_b <- unname(stats::coef(fit_c3)["ec50_b"])
c3_df <- stats::df.residual(fit_c3)
V_c3 <- stats::vcov(fit_c3)
c3_fieller_rp <- fieller_ratio(
  num = c3_ec50_a, den = c3_ec50_b,
  v_nn = V_c3["ec50_a", "ec50_a"], v_dd = V_c3["ec50_b", "ec50_b"], v_nd = V_c3["ec50_a", "ec50_b"],
  df = c3_df
)
c3_fieller_fc <- fieller_ratio(
  num = c3_ec50_b, den = c3_ec50_a,
  v_nn = V_c3["ec50_b", "ec50_b"], v_dd = V_c3["ec50_a", "ec50_a"], v_nd = V_c3["ec50_a", "ec50_b"],
  df = c3_df
)
stopifnot(c3_ec50_a > 0.0, c3_ec50_b > 0.0)
stopifnot(!c3_fieller_rp$bounded, !c3_fieller_fc$bounded)
stopifnot(c3_fieller_rp$g >= 1.0, c3_fieller_fc$g >= 1.0)

# ============================================================================
# Case 4: pEC50 sign convention — Curve A pEC50 ~ 7.0, Curve B pEC50 ~ 8.0.
#         Curve B is 10x MORE potent: RP = EC50_A / EC50_B = 10^(pEC50_B - pEC50_A) ~ 10.0,
#         FC = EC50_B / EC50_A = 10^(-(pEC50_B - pEC50_A)) ~ 0.1.
# ============================================================================
c4_x_log <- c(-10.0, -9.5, -9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0)
# True model: Bottom=5, Top=100, HillSlope=1.0, pEC50_A=7.0 (LogEC50=-7.0), pEC50_B=8.0 (LogEC50=-8.0)
c4_y_a <- c(4.8, 5.6, 5.8, 8.2, 13.1, 28.4, 53.2, 76.5, 91.9, 96.6, 99.4)
c4_y_b <- c(6.1, 7.4, 14.2, 27.6, 51.8, 77.9, 90.8, 97.4, 98.7, 100.2, 99.8)

df_c4 <- data.frame(
  x = c(c4_x_log, c4_x_log),
  y = c(c4_y_a, c4_y_b),
  is_b = c(rep(0.0, length(c4_x_log)), rep(1.0, length(c4_x_log)))
)
fit_c4 <- stats::nls(
  y ~ bottom + (top - bottom) / (1.0 + 10.0^((-(pec50_a + is_b * delta_p) - x) * h)),
  data = df_c4,
  start = list(bottom = 5.0, top = 100.0, pec50_a = 7.0, delta_p = 1.0, h = 1.0),
  control = nls_ctrl
)
c4_pec50_a <- unname(stats::coef(fit_c4)["pec50_a"])
c4_delta_p <- unname(stats::coef(fit_c4)["delta_p"])
c4_pec50_b <- c4_pec50_a + c4_delta_p
c4_df <- stats::df.residual(fit_c4)
c4_se <- sqrt(stats::vcov(fit_c4)["delta_p", "delta_p"])
c4_tcrit <- stats::qt(0.975, df = c4_df)
c4_wald_lo <- c4_delta_p - c4_tcrit * c4_se
c4_wald_hi <- c4_delta_p + c4_tcrit * c4_se
c4_prof <- unname(stats::confint(fit_c4, parm = "delta_p", level = 0.95))

c4_rp_est <- 10.0^c4_delta_p
c4_rp_prof_lo <- 10.0^c4_prof[1L]
c4_rp_prof_hi <- 10.0^c4_prof[2L]
c4_rp_wald_lo <- 10.0^c4_wald_lo
c4_rp_wald_hi <- 10.0^c4_wald_hi

c4_fc_est <- 10.0^(-c4_delta_p)
c4_fc_prof_lo <- 10.0^(-c4_prof[2L])
c4_fc_prof_hi <- 10.0^(-c4_prof[1L])
c4_fc_wald_lo <- 10.0^(-c4_wald_hi)
c4_fc_wald_hi <- 10.0^(-c4_wald_lo)

# ============================================================================
# Case 5: Joint extra-SS parallelism F-test (anova(fit_shared_slope, fit_free_slope))
#         for non-parallel unshared 4PL curves (HillSlope_A ~ 0.75, HillSlope_B ~ 2.0).
# ============================================================================
c5_x_log <- c(-9.5, -9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5)
c5_y_a <- c(6.8, 7.2, 12.6, 19.1, 32.5, 51.4, 71.8, 84.3, 93.7, 96.4, 98.9)
c5_y_b <- c(4.6, 5.5, 5.1, 6.9, 13.8, 49.2, 87.9, 97.6, 98.9, 100.3, 99.6)

df_c5 <- data.frame(
  x = c(c5_x_log, c5_x_log),
  y = c(c5_y_a, c5_y_b),
  is_b = c(rep(0.0, length(c5_x_log)), rep(1.0, length(c5_x_log)))
)
fit_c5_free <- stats::nls(
  y ~ ((1.0 - is_b) * b_a + is_b * b_b) +
      (((1.0 - is_b) * t_a + is_b * t_b) - ((1.0 - is_b) * b_a + is_b * b_b)) /
      (1.0 + 10.0^((((1.0 - is_b) * ec_a + is_b * ec_b) - x) * ((1.0 - is_b) * h_a + is_b * h_b))),
  data = df_c5,
  start = list(b_a = 5.0, b_b = 5.0, t_a = 100.0, t_b = 100.0, ec_a = -7.0, ec_b = -7.0, h_a = 0.8, h_b = 2.0),
  control = nls_ctrl
)
fit_c5_shared <- stats::nls(
  y ~ ((1.0 - is_b) * b_a + is_b * b_b) +
      (((1.0 - is_b) * t_a + is_b * t_b) - ((1.0 - is_b) * b_a + is_b * b_b)) /
      (1.0 + 10.0^((((1.0 - is_b) * ec_a + is_b * ec_b) - x) * h)),
  data = df_c5,
  start = list(b_a = 5.0, b_b = 5.0, t_a = 100.0, t_b = 100.0, ec_a = -7.0, ec_b = -7.0, h = 1.2),
  control = nls_ctrl
)
c5_anova <- stats::anova(fit_c5_shared, fit_c5_free)
c5_f_stat <- unname(c5_anova[["F value"]][2L])
c5_df_num <- as.integer(c5_anova[["Df"]][2L])
c5_df_den <- as.integer(c5_anova[["Res.Df"]][2L])
c5_p_parallel <- unname(c5_anova[["Pr(>F)"]][2L])
c5_hill_a <- unname(stats::coef(fit_c5_free)["h_a"])
c5_hill_b <- unname(stats::coef(fit_c5_free)["h_b"])
stopifnot(c5_p_parallel < 1e-4)

# ============================================================================
# Case 6: Parallel slopes (HillSlope ~ 1.2) + mismatched asymptotes (partial
#         agonist Top ~ 55 vs full agonist Top ~ 100) on unshared 4PL curves.
# ============================================================================
c6_x_log <- c(-9.5, -9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5)
c6_y_a <- c(4.9, 5.7, 6.9, 10.2, 24.4, 52.1, 80.5, 94.1, 98.2, 99.6, 100.4)
c6_y_b <- c(5.3, 5.1, 5.8, 7.3, 12.1, 24.2, 41.3, 50.8, 53.9, 55.2, 54.7)

df_c6 <- data.frame(
  x = c(c6_x_log, c6_x_log),
  y = c(c6_y_a, c6_y_b),
  is_b = c(rep(0.0, length(c6_x_log)), rep(1.0, length(c6_x_log)))
)
fit_c6_free <- stats::nls(
  y ~ ((1.0 - is_b) * b_a + is_b * b_b) +
      (((1.0 - is_b) * t_a + is_b * t_b) - ((1.0 - is_b) * b_a + is_b * b_b)) /
      (1.0 + 10.0^((((1.0 - is_b) * ec_a + is_b * ec_b) - x) * ((1.0 - is_b) * h_a + is_b * h_b))),
  data = df_c6,
  start = list(b_a = 5.0, b_b = 5.0, t_a = 100.0, t_b = 55.0, ec_a = -7.0, ec_b = -6.8, h_a = 1.2, h_b = 1.2),
  control = nls_ctrl
)
fit_c6_shared <- stats::nls(
  y ~ ((1.0 - is_b) * b_a + is_b * b_b) +
      (((1.0 - is_b) * t_a + is_b * t_b) - ((1.0 - is_b) * b_a + is_b * b_b)) /
      (1.0 + 10.0^((((1.0 - is_b) * ec_a + is_b * ec_b) - x) * h)),
  data = df_c6,
  start = list(b_a = 5.0, b_b = 5.0, t_a = 100.0, t_b = 55.0, ec_a = -7.0, ec_b = -6.8, h = 1.2),
  control = nls_ctrl
)
c6_anova <- stats::anova(fit_c6_shared, fit_c6_free)
c6_f_stat <- unname(c6_anova[["F value"]][2L])
c6_df_num <- as.integer(c6_anova[["Df"]][2L])
c6_df_den <- as.integer(c6_anova[["Res.Df"]][2L])
c6_p_parallel <- unname(c6_anova[["Pr(>F)"]][2L])
c6_top_a <- unname(stats::coef(fit_c6_free)["t_a"])
c6_top_b <- unname(stats::coef(fit_c6_free)["t_b"])
V_c6 <- stats::vcov(fit_c6_free)
c6_se_top_diff <- sqrt(V_c6["t_a", "t_a"] + V_c6["t_b", "t_b"] - 2.0 * V_c6["t_a", "t_b"])
c6_p_top_wald <- 2.0 * stats::pt(abs((c6_top_b - c6_top_a) / c6_se_top_diff), df = c6_df_den, lower.tail = FALSE)
stopifnot(c6_p_parallel > 0.05, c6_p_top_wald < 1e-10)

empty_obj <- structure(list(), names = character(0))
approx_a <- function(name, val, abs_tol = 1e-5, rel_tol = 1e-4) {
  list(name = name, expected = val, comparator = list(kind = "approx", abs_tol = abs_tol, rel_tol = rel_tol))
}
rel_a <- function(name, val, tol = 1e-3) {
  list(name = name, expected = val, comparator = list(kind = "rel", tol = tol))
}
exact_a <- function(name, val) {
  list(name = name, expected = val, comparator = list(kind = "exact"))
}

cf <- list(
  schema_version = 1L,
  generator = "crates/fit/tests/reference/relative_potency_oracles.R",
  versions = list(R = paste(R.version$major, R.version$minor, sep = ".")),
  notes = "Independent base R 4.6.1 D1 oracles for 4PL relative potency ratios, scale invariance (LogEC50 vs EC50), Fieller (1954) exact ratio CIs, reparameterized profile-likelihood ratio CIs, pEC50 sign convention, and joint extra-SS parallelism F-tests.",
  cases = list(
    list(
      id = "fourpl_shared_nuisance_potency_ratio_scale_invariant",
      kind = "tool",
      source = "base R 4.6.1 stats::nls + stats::confint + stats::vcov + Fieller (1954)",
      inputs = list(x_conc = c1_x_conc, y_a = c1_y_a, y_b = c1_y_b),
      settings = list(shared = list("Bottom", "Top", "HillSlope"), confidence = 0.95),
      assertions = list(
        approx_a("ec50_a", c1_ec50_a, 1e-4, 1e-5),
        approx_a("ec50_b", c1_ec50_b, 1e-4, 1e-5),
        approx_a("rp_est", c1_rp_est, 1e-4, 1e-5),
        approx_a("fc_est", c1_fc_est, 1e-5, 1e-5),
        approx_a("rp_profile_lo", c1_rp_prof[1L], 2e-3, 5e-4),
        approx_a("rp_profile_hi", c1_rp_prof[2L], 2e-3, 5e-4),
        approx_a("fc_profile_lo", c1_fc_prof[1L], 5e-4, 5e-4),
        approx_a("fc_profile_hi", c1_fc_prof[2L], 5e-4, 5e-4),
        approx_a("rp_fieller_lo", c1_fieller_rp$lo, 5e-4, 2e-4),
        approx_a("rp_fieller_hi", c1_fieller_rp$hi, 5e-4, 2e-4),
        approx_a("fc_fieller_lo", c1_fieller_fc$lo, 2e-4, 2e-4),
        approx_a("fc_fieller_hi", c1_fieller_fc$hi, 2e-4, 2e-4),
        approx_a("fieller_g_rp", c1_fieller_rp$g, 1e-4, 5e-4),
        approx_a("fieller_g_fc", c1_fieller_fc$g, 1e-4, 5e-4),
        exact_a("joint_df", c1_df)
      )
    ),
    list(
      id = "fourpl_linear_high_uncertainty_fieller_asymmetry",
      kind = "tool",
      source = "base R 4.6.1 stats::nls + stats::confint + stats::vcov + Fieller (1954)",
      inputs = list(x_conc = c2_x_conc, y_a = c2_y_a, y_b = c2_y_b),
      settings = list(shared = list("Bottom", "Top", "HillSlope"), confidence = 0.95),
      assertions = list(
        approx_a("ec50_a", c2_ec50_a, 1e-3, 1e-4),
        approx_a("ec50_b", c2_ec50_b, 1e-3, 1e-4),
        approx_a("rp_est", c2_rp_est, 1e-3, 1e-4),
        approx_a("fc_est", c2_fc_est, 1e-4, 1e-4),
        approx_a("rp_profile_lo", c2_rp_prof[1L], 5e-3, 2e-3),
        approx_a("rp_profile_hi", c2_rp_prof[2L], 1e-2, 2e-3),
        approx_a("fc_profile_lo", c2_fc_prof[1L], 1e-3, 2e-3),
        approx_a("fc_profile_hi", c2_fc_prof[2L], 2e-3, 2e-3),
        approx_a("rp_fieller_lo", c2_fieller_rp$lo, 2e-3, 5e-4),
        approx_a("rp_fieller_hi", c2_fieller_rp$hi, 5e-3, 5e-4),
        approx_a("fc_fieller_lo", c2_fieller_fc$lo, 5e-4, 5e-4),
        approx_a("fc_fieller_hi", c2_fieller_fc$hi, 1e-3, 5e-4),
        approx_a("fieller_g_rp", c2_fieller_rp$g, 5e-4, 1e-3),
        approx_a("fieller_g_fc", c2_fieller_fc$g, 5e-4, 1e-3),
        exact_a("joint_df", c2_df)
      )
    ),
    list(
      id = "fourpl_linear_unbounded_fieller_g_ge_1",
      kind = "tool",
      source = "base R 4.6.1 stats::nls + stats::vcov + Fieller (1954) g >= 1 regime",
      inputs = list(x_conc = c3_x_conc, y_a = c3_y_a, y_b = c3_y_b),
      settings = list(shared = list("Bottom", "Top", "HillSlope"), confidence = 0.95),
      assertions = list(
        approx_a("ec50_a", c3_ec50_a, 1e-2, 1e-3),
        approx_a("ec50_b", c3_ec50_b, 1e-2, 1e-3),
        approx_a("rp_est", c3_ec50_a / c3_ec50_b, 1e-2, 1e-3),
        approx_a("fc_est", c3_ec50_b / c3_ec50_a, 1e-3, 1e-3),
        approx_a("fieller_g_rp", c3_fieller_rp$g, 5e-3, 2e-3),
        approx_a("fieller_g_fc", c3_fieller_fc$g, 5e-3, 2e-3),
        exact_a("fieller_rp_bounded", c3_fieller_rp$bounded),
        exact_a("fieller_fc_bounded", c3_fieller_fc$bounded)
      )
    ),
    list(
      id = "fourpl_pec50_sign_and_asymmetric_ci",
      kind = "tool",
      source = "base R 4.6.1 stats::nls + stats::confint + stats::vcov (pEC50 = -LogEC50)",
      inputs = list(x_log = c4_x_log, y_a = c4_y_a, y_b = c4_y_b),
      settings = list(shared = list("Bottom", "Top", "HillSlope"), confidence = 0.95),
      assertions = list(
        approx_a("pec50_a", c4_pec50_a, 1e-5, 1e-5),
        approx_a("pec50_b", c4_pec50_b, 1e-5, 1e-5),
        approx_a("delta_pec50", c4_delta_p, 1e-5, 1e-5),
        approx_a("rp_est", c4_rp_est, 1e-3, 1e-4),
        approx_a("rp_profile_lo", c4_rp_prof_lo, 5e-3, 1e-3),
        approx_a("rp_profile_hi", c4_rp_prof_hi, 5e-3, 1e-3),
        approx_a("rp_wald_lo", c4_rp_wald_lo, 2e-3, 5e-4),
        approx_a("rp_wald_hi", c4_rp_wald_hi, 2e-3, 5e-4),
        approx_a("fc_est", c4_fc_est, 1e-5, 1e-4),
        approx_a("fc_profile_lo", c4_fc_prof_lo, 1e-4, 1e-3),
        approx_a("fc_profile_hi", c4_fc_prof_hi, 1e-4, 1e-3),
        approx_a("fc_wald_lo", c4_fc_wald_lo, 5e-5, 5e-4),
        approx_a("fc_wald_hi", c4_fc_wald_hi, 5e-5, 5e-4)
      )
    ),
    list(
      id = "fourpl_unshared_parallelism_f_test_non_parallel",
      kind = "tool",
      source = "base R 4.6.1 stats::nls + stats::anova(fit_shared_slope, fit_free_slope)",
      inputs = list(x_log = c5_x_log, y_a = c5_y_a, y_b = c5_y_b),
      settings = list(shared = list(), confidence = 0.95),
      assertions = list(
        approx_a("f_stat", c5_f_stat, 1e-2, 1e-3),
        exact_a("df_num", c5_df_num),
        exact_a("df_den", c5_df_den),
        rel_a("p_parallel", c5_p_parallel, 1e-2),
        approx_a("hill_a", c5_hill_a, 1e-4, 1e-4),
        approx_a("hill_b", c5_hill_b, 1e-4, 1e-4)
      )
    ),
    list(
      id = "fourpl_unshared_parallelism_f_test_parallel_and_partial_agonist",
      kind = "tool",
      source = "base R 4.6.1 stats::nls + stats::anova(fit_shared_slope, fit_free_slope)",
      inputs = list(x_log = c6_x_log, y_a = c6_y_a, y_b = c6_y_b),
      settings = list(shared = list(), confidence = 0.95),
      assertions = list(
        approx_a("f_stat", c6_f_stat, 1e-3, 1e-3),
        exact_a("df_num", c6_df_num),
        exact_a("df_den", c6_df_den),
        approx_a("p_parallel", c6_p_parallel, 1e-3, 1e-3),
        approx_a("top_a", c6_top_a, 1e-3, 1e-4),
        approx_a("top_b", c6_top_b, 1e-3, 1e-4),
        rel_a("p_top_wald", c6_p_top_wald, 1e-2)
      )
    )
  )
)

oracle_save_case_file(case_path, cf)
cat(sprintf(
  "Generated %s\n  C1: EC50_A=%.4f EC50_B=%.4f RP=%.4f prof=[%.4f, %.4f] fieller=[%.4f, %.4f] g_rp=%.4f\n  C2: EC50_A=%.4f EC50_B=%.4f RP=%.4f prof=[%.4f, %.4f] fieller=[%.4f, %.4f] g_rp=%.4f g_fc=%.4f\n  C3: EC50_A=%.4f EC50_B=%.4f g_rp=%.4f g_fc=%.4f\n  C4: pEC50_A=%.4f pEC50_B=%.4f RP=%.4f prof=[%.4f, %.4f] FC=%.4f\n  C5: F=%.4f df=(%d,%d) p=%.6g hill=(%.3f, %.3f)\n  C6: F=%.4f df=(%d,%d) p=%.4f top=(%.2f, %.2f) p_top=%.6g\n",
  case_path,
  c1_ec50_a, c1_ec50_b, c1_rp_est, c1_rp_prof[1L], c1_rp_prof[2L], c1_fieller_rp$lo, c1_fieller_rp$hi, c1_fieller_rp$g,
  c2_ec50_a, c2_ec50_b, c2_rp_est, c2_rp_prof[1L], c2_rp_prof[2L], c2_fieller_rp$lo, c2_fieller_rp$hi, c2_fieller_rp$g, c2_fieller_fc$g,
  c3_ec50_a, c3_ec50_b, c3_fieller_rp$g, c3_fieller_fc$g,
  c4_pec50_a, c4_pec50_b, c4_rp_est, c4_rp_prof_lo, c4_rp_prof_hi, c4_fc_est,
  c5_f_stat, c5_df_num, c5_df_den, c5_p_parallel, c5_hill_a, c5_hill_b,
  c6_f_stat, c6_df_num, c6_df_den, c6_p_parallel, c6_top_a, c6_top_b, c6_p_top_wald
))
