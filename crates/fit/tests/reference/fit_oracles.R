#!/usr/bin/env Rscript
# Independent R 4.6.1 reference generator for `crates/fit/tests/oracles/fit_oracles_r452.json` (R28.8).
#
# Uses bundled base R (`base`, `stats`) only (no external CRAN packages).
# Updates all 21 `tool` cases (4PL ROUT + inverse interpolation + uniroot edge cases,
# sparse 4PL pooled recovery, domain-restricted OLS & Deming, WLS lack-of-fit,
# raw polynomial translation oracles, and 11 small-n Shapiro-Wilk cases).
#
# Usage:
#   Rscript crates/fit/tests/reference/fit_oracles.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/fit/tests/oracles/fit_oracles_r452.json"

source("crates/testkit/reference/oracle_io.R")

cf <- oracle_load_case_file(case_path)

# ==============================================================================
# 1. 4PL ROUT clean-23 fit, inverse interpolation (mean X & replicates), and agonist uniroot edge cases
# ==============================================================================
{
  xs_4pl <- c(-9.0, -8.0, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0)
  noise_mat <- matrix(c(
    -0.6,  0.2,  0.4,
     0.5, -0.4, -0.1,
    -0.3,  0.5, -0.2,
     0.4, 120.0, -0.3,
    -0.5,  0.3,  0.2,
     0.3, -0.5,  0.2,
    -0.2,  0.4, -0.2,
     0.4, -0.3, -0.1
  ), nrow = 8L, byrow = TRUE)
  x_clean <- numeric(0); y_clean <- numeric(0)
  for (r in 1:8) {
    y0 <- 10 + 90 / (1 + 10^((-6.2 - xs_4pl[r]) * 1.1))
    for (s in 1:3) {
      if (r == 4L && s == 2L) next
      x_clean <- c(x_clean, xs_4pl[r])
      y_clean <- c(y_clean, y0 + noise_mat[r, s])
    }
  }
  fit_4pl <- stats::nls(
    y_clean ~ Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - x_clean) * HillSlope)),
    start = list(Bottom = 10, Top = 100, LogEC50 = -6.2, HillSlope = 1.1),
    algorithm = "port",
    control = stats::nls.control(tol = 1e-10, maxiter = 1000L)
  )
  co <- summary(fit_4pl)$coefficients
  rss <- sum(stats::residuals(fit_4pl)^2)
  df <- stats::df.residual(fit_4pl)
  sig <- sqrt(rss / df)

  cid <- "4pl_rout_params_and_gof"
  for (nm in c("Bottom", "Top", "LogEC50", "HillSlope")) {
    cf <- oracle_set_expected(cf, cid, co[nm, 1L], paste0(nm, "_est"))
    cf <- oracle_set_expected(cf, cid, co[nm, 2L], paste0(nm, "_se"))
  }
  cf <- oracle_set_expected(cf, cid, as.numeric(df), "df")
  cf <- oracle_set_expected(cf, cid, rss, "rss")
  cf <- oracle_set_expected(cf, cid, sig, "sy_x")
  cf <- oracle_set_expected(cf, cid, 1.0, "rout_outliers_excluded")

  p_ag <- stats::coef(fit_4pl)
  V_ag <- stats::vcov(fit_4pl)
  tcrit <- stats::qt(0.975, df)
  f_ag <- function(x) p_ag["Bottom"] + (p_ag["Top"] - p_ag["Bottom"]) / (1 + 10^((p_ag["LogEC50"] - x) * p_ag["HillSlope"]))
  grad_ag <- function(x) {
    u <- (p_ag["LogEC50"] - x) * p_ag["HillSlope"]
    e <- 10^u
    s <- 1 / (1 + e)
    span <- p_ag["Top"] - p_ag["Bottom"]
    ds_du <- -s * (1 - s) * log(10)
    c(Bottom = 1 - s, Top = s, LogEC50 = span * ds_du * p_ag["HillSlope"], HillSlope = span * ds_du * (p_ag["LogEC50"] - x))
  }
  inv_ag <- function(yt, m = 1L, scan_lo = -11.5, scan_hi = -1.5) {
    xh <- stats::uniroot(function(x) f_ag(x) - yt, c(scan_lo, scan_hi), tol = 1e-13)$root
    band_lo <- min(scan_lo, xh - 5)
    band_hi <- max(scan_hi, xh + 5)
    se_m <- function(x) { g <- grad_ag(x); sqrt(as.numeric(t(g) %*% V_ag %*% g)) }
    se_p <- function(x) { g <- grad_ag(x); sqrt(sig^2 / m + as.numeric(t(g) %*% V_ag %*% g)) }
    fopt <- function(fn, lo, hi) {
      flo <- fn(lo); fhi <- fn(hi)
      if (!is.finite(flo) || !is.finite(fhi) || flo * fhi > 0) NA_real_ else stats::uniroot(fn, c(lo, hi), tol = 1e-13)$root
    }
    list(
      y = yt, xhat = xh,
      ci_lo = fopt(function(x) f_ag(x) + tcrit * se_m(x) - yt, band_lo, xh),
      ci_hi = fopt(function(x) f_ag(x) - tcrit * se_m(x) - yt, xh, band_hi),
      pi_lo = fopt(function(x) f_ag(x) + tcrit * se_p(x) - yt, band_lo, xh),
      pi_hi = fopt(function(x) f_ag(x) - tcrit * se_p(x) - yt, xh, band_hi)
    )
  }

  # 4pl_rout_interp_mean_x (row 8 mean=52 m=3, row 9 mean=38 m=2)
  mean_rows <- list(list(pfx = "r0_", yt = 52.0, m = 3L), list(pfx = "r1_", yt = 38.0, m = 2L))
  for (mr in mean_rows) {
    iv <- inv_ag(mr$yt, m = mr$m)
    for (fld in c("y", "xhat", "ci_lo", "ci_hi", "pi_lo", "pi_hi")) {
      cf <- oracle_set_expected(cf, "4pl_rout_interp_mean_x", iv[[fld]], paste0(mr$pfx, fld))
    }
  }

  # 4pl_rout_interp_replicates (48, 52, 56, 35, 41 with m=1)
  rep_ys <- c(48.0, 52.0, 56.0, 35.0, 41.0)
  for (i in seq_along(rep_ys)) {
    iv <- inv_ag(rep_ys[[i]], m = 1L)
    pfx <- sprintf("r%d_", i - 1L)
    for (fld in c("y", "xhat", "ci_lo", "ci_hi", "pi_lo", "pi_hi")) {
      cf <- oracle_set_expected(cf, "4pl_rout_interp_replicates", iv[[fld]], paste0(pfx, fld))
    }
  }

  # 4pl_uniroot_edge_agonist
  e_9920 <- inv_ag(99.2, 1L)
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_9920$xhat, "y99_20_xhat")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_9920$ci_lo, "y99_20_ci_lo")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_9920$ci_hi, "y99_20_ci_hi")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_9920$pi_lo, "y99_20_pi_lo")

  e_9965 <- inv_ag(99.65, 1L)
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_9965$xhat, "y99_65_xhat")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_9965$ci_lo, "y99_65_ci_lo")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_9965$pi_lo, "y99_65_pi_lo")

  e_9990 <- inv_ag(99.90, 1L)
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_9990$xhat, "y99_90_xhat")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_9990$ci_lo, "y99_90_ci_lo")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_9990$pi_lo, "y99_90_pi_lo")

  e_1030 <- inv_ag(10.30, 1L)
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_1030$xhat, "y10_30_xhat")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_1030$ci_hi, "y10_30_ci_hi")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_1030$pi_hi, "y10_30_pi_hi")

  e_1005 <- inv_ag(10.05, 1L)
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_1005$xhat, "y10_05_xhat")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_1005$ci_hi, "y10_05_ci_hi")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_agonist", e_1005$pi_hi, "y10_05_pi_hi")
}

# ==============================================================================
# 2. 4pl_uniroot_edge_inhibitor
# ==============================================================================
{
  x_inh <- c(-10.0, -9.5, -9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.0)
  e_inh <- c(0.4, -0.5, 0.3, -0.4, 0.5, -0.6, 0.4, -0.5, 0.6, -0.3, 0.4, -0.3)
  y_inh <- 12.0 + (98.0 - 12.0) / (1 + 10^((x_inh - (-7.1)) * 1.25)) + e_inh
  fit_inh <- stats::nls(
    y_inh ~ Bottom + (Top - Bottom) / (1 + 10^((x_inh - LogIC50) * HillSlope)),
    start = list(Bottom = 12, Top = 98, LogIC50 = -7.1, HillSlope = 1.25),
    algorithm = "port", control = stats::nls.control(tol = 1e-10, maxiter = 500L)
  )
  p_in <- stats::coef(fit_inh); V_in <- stats::vcov(fit_inh); sig_in <- summary(fit_inh)$sigma; tc_in <- stats::qt(0.975, stats::df.residual(fit_inh))
  f_in <- function(x) p_in["Bottom"] + (p_in["Top"] - p_in["Bottom"]) / (1 + 10^((x - p_in["LogIC50"]) * p_in["HillSlope"]))
  grad_in <- function(x) {
    u <- (x - p_in["LogIC50"]) * p_in["HillSlope"]
    e <- 10^u; s <- 1 / (1 + e); span <- p_in["Top"] - p_in["Bottom"]
    ds_du <- -s * (1 - s) * log(10)
    c(Bottom = 1 - s, Top = s, LogIC50 = -span * ds_du * p_in["HillSlope"], HillSlope = span * ds_du * (x - p_in["LogIC50"]))
  }
  inv_in <- function(yt) {
    xh <- stats::uniroot(function(x) f_in(x) - yt, c(-13, -1), tol = 1e-13)$root
    se_m <- function(x) { g <- grad_in(x); sqrt(as.numeric(t(g) %*% V_in %*% g)) }
    se_p <- function(x) { g <- grad_in(x); sqrt(sig_in^2 + as.numeric(t(g) %*% V_in %*% g)) }
    fopt <- function(fn, lo, hi) {
      flo <- fn(lo); fhi <- fn(hi)
      if (!is.finite(flo) || !is.finite(fhi) || flo * fhi > 0) NA_real_ else stats::uniroot(fn, c(lo, hi), tol = 1e-13)$root
    }
    list(
      xhat = xh,
      ci_lo = fopt(function(x) f_in(x) - tc_in * se_m(x) - yt, -16, xh),
      ci_hi = fopt(function(x) f_in(x) + tc_in * se_m(x) - yt, xh, 2),
      pi_lo = fopt(function(x) f_in(x) - tc_in * se_p(x) - yt, -16, xh),
      pi_hi = fopt(function(x) f_in(x) + tc_in * se_p(x) - yt, xh, 2)
    )
  }
  i55 <- inv_in(55.0)
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_inhibitor", i55$xhat, "y55_xhat")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_inhibitor", i55$ci_lo, "y55_ci_lo")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_inhibitor", i55$ci_hi, "y55_ci_hi")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_inhibitor", i55$pi_lo, "y55_pi_lo")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_inhibitor", i55$pi_hi, "y55_pi_hi")

  i975 <- inv_in(97.5)
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_inhibitor", i975$xhat, "y97_5_xhat")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_inhibitor", i975$ci_hi, "y97_5_ci_hi")
  cf <- oracle_set_expected(cf, "4pl_uniroot_edge_inhibitor", i975$pi_hi, "y97_5_pi_hi")
}

# ==============================================================================
# 3. sparse_4pl_pooled_recovery
# ==============================================================================
{
  cid <- "sparse_4pl_pooled_recovery"
  df_sp <- data.frame(
    x = c(-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -9.0, -8.0, -7.2),
    y = c(0.6, 2.8, 22.1, 74.5, 96.2, 99.7, 0.4, 1.3, 6.2),
    g = factor(c(rep("A", 6L), rep("B", 3L)))
  )
  fit_sp <- stats::nls(
    y ~ Top / (1 + 10^((LogEC50[g] - x) * HillSlope)),
    data = df_sp,
    start = list(Top = 100, HillSlope = 1.0, LogEC50 = c(-6.5, -6.0)),
    algorithm = "port", control = stats::nls.control(tol = 1e-10, maxiter = 1000L)
  )
  co <- summary(fit_sp)$coefficients
  cf <- oracle_set_expected(cf, cid, as.numeric(stats::df.residual(fit_sp)), "df")
  cf <- oracle_set_expected(cf, cid, sum(stats::residuals(fit_sp)^2), "rss")
  cf <- oracle_set_expected(cf, cid, co["Top", 1L], "Top_est")
  cf <- oracle_set_expected(cf, cid, co["Top", 2L], "Top_se")
  cf <- oracle_set_expected(cf, cid, co["HillSlope", 1L], "HillSlope_est")
  cf <- oracle_set_expected(cf, cid, co["HillSlope", 2L], "HillSlope_se")
  cf <- oracle_set_expected(cf, cid, co["LogEC501", 1L], "LogEC50_A_est")
  cf <- oracle_set_expected(cf, cid, co["LogEC501", 2L], "LogEC50_A_se")
  cf <- oracle_set_expected(cf, cid, co["LogEC502", 1L], "LogEC50_B_est")
  cf <- oracle_set_expected(cf, cid, co["LogEC502", 2L], "LogEC50_B_se")
}

# ==============================================================================
# 4. domain_restricted_ols_and_deming
# ==============================================================================
{
  cid <- "domain_restricted_ols_and_deming"
  x_in <- c(10.0, 11.5, 13.0, 14.5, 16.0)
  y_in <- c(23.2, 26.5, 29.1, 32.8, 35.4)
  fit_ols <- stats::lm(y_in ~ x_in)
  sm <- summary(fit_ols)
  ci <- stats::confint(fit_ols, level = 0.95)
  f_stat <- unname(sm$fstatistic["value"])
  p_val <- stats::pf(f_stat, 1, stats::df.residual(fit_ols), lower.tail = FALSE)

  dem_core <- function(x, y) {
    xm <- mean(x); ym <- mean(y)
    sv <- svd(cbind(x - xm, y - ym))
    v <- sv$v[, 2L]
    s <- -v[1L] / v[2L]
    c(slope = s, intercept = ym - s * xm)
  }
  full <- dem_core(x_in, y_in)
  n <- length(x_in)
  js <- numeric(n); ji <- numeric(n)
  for (i in seq_len(n)) {
    sub <- dem_core(x_in[-i], y_in[-i])
    js[i] <- sub["slope"]; ji[i] <- sub["intercept"]
  }
  se_s <- sqrt((n - 1) / n * sum((js - mean(js))^2))
  se_i <- sqrt((n - 1) / n * sum((ji - mean(ji))^2))

  cf <- oracle_set_expected(cf, cid, sm$coefficients[2L, 1L], "ols_slope")
  cf <- oracle_set_expected(cf, cid, sm$coefficients[2L, 2L], "ols_se_slope")
  cf <- oracle_set_expected(cf, cid, ci[2L, 1L], "ols_ci_slope_lo")
  cf <- oracle_set_expected(cf, cid, ci[2L, 2L], "ols_ci_slope_hi")
  cf <- oracle_set_expected(cf, cid, sm$coefficients[1L, 1L], "ols_intercept")
  cf <- oracle_set_expected(cf, cid, sm$coefficients[1L, 2L], "ols_se_intercept")
  cf <- oracle_set_expected(cf, cid, ci[1L, 1L], "ols_ci_intercept_lo")
  cf <- oracle_set_expected(cf, cid, ci[1L, 2L], "ols_ci_intercept_hi")
  cf <- oracle_set_expected(cf, cid, sm$r.squared, "ols_r2")
  cf <- oracle_set_expected(cf, cid, sm$sigma, "ols_sy_x")
  cf <- oracle_set_expected(cf, cid, f_stat, "ols_f_stat")
  cf <- oracle_set_expected(cf, cid, p_val, "ols_p_value")
  cf <- oracle_set_expected(cf, cid, unname(full["slope"]), "dem_slope")
  cf <- oracle_set_expected(cf, cid, se_s, "dem_se_slope")
  cf <- oracle_set_expected(cf, cid, unname(full["intercept"]), "dem_intercept")
  cf <- oracle_set_expected(cf, cid, se_i, "dem_se_intercept")
}

# ==============================================================================
# 5. wls_lack_of_fit_curved & wls_lack_of_fit_linear
# ==============================================================================
{
  rep_xs <- c(1, 1, 1, 2, 2, 2, 4, 4, 4, 8, 8, 8)
  wls_lof <- function(y) {
    w <- 1 / y^2
    m_lin <- stats::lm(y ~ rep_xs, weights = w)
    m_sat <- stats::lm(y ~ factor(rep_xs), weights = w)
    ss_pe <- sum(w * stats::residuals(m_sat)^2)
    ss_tot <- sum(w * stats::residuals(m_lin)^2)
    ss_lof <- ss_tot - ss_pe
    df_pe <- stats::df.residual(m_sat)
    df_lof <- stats::df.residual(m_lin) - df_pe
    list(ss_pe = ss_pe, ss_lof = ss_lof, f_stat = (ss_lof / df_lof) / (ss_pe / df_pe))
  }
  c_lof <- wls_lof(c(126.5, 127.0, 127.5, 203.0, 204.0, 205.0, 506.0, 508.0, 510.0, 1710.0, 1716.0, 1722.0))
  cf <- oracle_set_expected(cf, "wls_lack_of_fit_curved", c_lof$ss_pe, "ss_pure_error")
  cf <- oracle_set_expected(cf, "wls_lack_of_fit_curved", c_lof$ss_lof, "ss_lack_of_fit")
  cf <- oracle_set_expected(cf, "wls_lack_of_fit_curved", c_lof$f_stat, "f_stat")

  l_lof <- wls_lof(c(14.5, 15.0, 15.5, 24.0, 25.0, 26.0, 43.0, 45.0, 47.0, 81.0, 85.0, 89.0))
  cf <- oracle_set_expected(cf, "wls_lack_of_fit_linear", l_lof$ss_pe, "ss_pure_error")
  cf <- oracle_set_expected(cf, "wls_lack_of_fit_linear", l_lof$ss_lof, "ss_lack_of_fit")
}

# ==============================================================================
# 6. raw_poly_translation_oracles
# ==============================================================================
{
  cid <- "raw_poly_translation_oracles"
  t_v <- 0:9
  ys <- 2.0 + 0.5 * t_v - 0.03 * t_v^2 + c(0.05, -0.04, 0.02, -0.06, 0.08, -0.03, 0.04, -0.07, 0.02, -0.01)
  m2_0 <- stats::lm(ys ~ stats::poly(t_v, 2, raw = TRUE))
  m3_0 <- stats::lm(ys ~ stats::poly(t_v, 3, raw = TRUE))
  x_1990 <- t_v + 1990.0
  m2_1990 <- stats::lm(ys ~ stats::poly(x_1990, 2, raw = TRUE))
  ci2 <- stats::confint(m2_1990, level = 0.95)
  co2 <- stats::coef(m2_1990)
  ci3 <- stats::confint(m3_0, level = 0.95)
  co3 <- stats::coef(m3_0)

  cf <- oracle_set_expected(cf, cid, sum(stats::residuals(m2_0)^2), "deg2_rss")
  cf <- oracle_set_expected(cf, cid, summary(m2_0)$r.squared, "deg2_r2")
  cf <- oracle_set_expected(cf, cid, sum(stats::residuals(m3_0)^2), "deg3_rss")
  cf <- oracle_set_expected(cf, cid, summary(m3_0)$r.squared, "deg3_r2")
  for (j in 1:3) {
    nm <- paste0("deg2_1990_B", j - 1L)
    cf <- oracle_set_expected(cf, cid, unname(co2[j]), paste0(nm, "_est"))
    cf <- oracle_set_expected(cf, cid, unname(ci2[j, 1L]), paste0(nm, "_lo"))
    cf <- oracle_set_expected(cf, cid, unname(ci2[j, 2L]), paste0(nm, "_hi"))
  }
  cf <- oracle_set_expected(cf, cid, unname(co3[4L]), "deg3_0_B3_est")
  cf <- oracle_set_expected(cf, cid, unname(ci3[4L, 1L]), "deg3_0_B3_lo")
  cf <- oracle_set_expected(cf, cid, unname(ci3[4L, 2L]), "deg3_0_B3_hi")
}

# ==============================================================================
# 7. Small-n Shapiro-Wilk cases (11 cases)
# ==============================================================================
for (c_obj in cf$cases) {
  if (startsWith(c_obj$id, "sw_")) {
    sw <- stats::shapiro.test(oracle_as_num_vec(c_obj$inputs$sample))
    cf <- oracle_set_expected(cf, c_obj$id, unname(sw$statistic), "w")
    cf <- oracle_set_expected(cf, c_obj$id, unname(sw$p.value), "p_value")
  }
}

cf$generator <- "crates/fit/tests/reference/fit_oracles.R"
cf$notes <- "Core fit R oracles (4PL ROUT/inverse interpolation, sparse pooled 4PL, domain-restricted OLS/Deming, WLS lack-of-fit, raw polynomial translation, small-n Shapiro-Wilk) regenerated under pinned R 4.6.1 (R28.8)."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
