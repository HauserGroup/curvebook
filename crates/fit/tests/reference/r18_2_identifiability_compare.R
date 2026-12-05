#!/usr/bin/env Rscript
# Independent R 4.6.1 oracle generator for `crates/fit/tests/oracles/identifiability_compare_r452.json` (R28.8).
#
# Uses bundled base R (`base`, `stats`) only. Preserves the `regression` case verbatim.
#
# Usage:
#   Rscript crates/fit/tests/reference/r18_2_identifiability_compare.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/fit/tests/oracles/identifiability_compare_r452.json"

source("crates/testkit/reference/oracle_io.R")

cf <- oracle_load_case_file(case_path)

# 1. greedy_hessian_identifiability
{
  cid <- "greedy_hessian_identifiability"
  kappa_thresh <- 10.0 / sqrt(.Machine$double.eps)
  xs <- as.numeric(0:11)
  noise <- c(0.02, -0.015, 0.01, -0.025, 0.015, -0.01, 0.02, -0.02, 0.005, -0.015, 0.025, -0.01)
  ys <- 1.5 + 2.5 * xs + noise
  J_scaled <- cbind(xs, rep(1.0, length(xs)), 1e-6 * xs^2)
  H_scaled <- 2.0 * crossprod(J_scaled)
  J_col <- cbind(xs, rep(1.0, length(xs)), xs + 1.0 + 1e-5 * xs^2)
  H_eq <- stats::cov2cor(2.0 * crossprod(J_col))
  fit_full <- stats::lm(ys ~ xs + I(xs + 1.0 + 1e-5 * xs^2))
  fit_ab <- stats::lm(ys ~ xs)
  s2_full <- sum(stats::resid(fit_full)^2) / stats::df.residual(fit_full)
  s2_ab <- sum(stats::resid(fit_ab)^2) / stats::df.residual(fit_ab)
  se_ab <- sqrt(diag(stats::vcov(fit_ab)) * (s2_full / s2_ab))
  cf <- oracle_set_expected(cf, cid, kappa_thresh, "kappa_threshold")
  cf <- oracle_set_expected(cf, cid, base::kappa(H_scaled, exact = TRUE), "kappa_full")
  cf <- oracle_set_expected(cf, cid, base::kappa(H_eq[-3, -3, drop = FALSE], exact = TRUE), "final_kappa")
  cf <- oracle_set_expected(cf, cid, unname(se_ab["xs"]), "se_a")
  cf <- oracle_set_expected(cf, cid, unname(se_ab["(Intercept)"]), "se_b")
}

# 2. Model Comparison Questions (Q1, Q4, Q2, Q3)
{
  x_dr <- c(-9, -8, -7.5, -7, -6.5, -6, -5.5, -5, -4)
  e_a <- c(0.4, -0.3, 0.2, -0.5, 0.3, -0.2, 0.4, -0.3, 0.1)
  e_b <- c(-0.3, 0.4, -0.2, 0.3, -0.4, 0.2, -0.1, 0.3, -0.2)
  y_a <- 10 + 90 / (1 + 10^((-6.5 - x_dr) * 1.8)) + e_a
  y_b <- 10 + 90 / (1 + 10^((-5.8 - x_dr) * 1.8)) + e_b

  f_4pl_a <- stats::nls(y_a ~ Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - x_dr) * HillSlope)),
                        start = list(Bottom = 10, Top = 100, LogEC50 = -6.5, HillSlope = 1.5))
  f_3pl_a <- stats::nls(y_a ~ Bottom + (Top - Bottom) / (1 + 10^(LogEC50 - x_dr)),
                        start = list(Bottom = 10, Top = 100, LogEC50 = -6.5))
  ss1 <- sum(stats::resid(f_3pl_a)^2); df1 <- as.integer(stats::df.residual(f_3pl_a))
  ss2 <- sum(stats::resid(f_4pl_a)^2); df2 <- as.integer(stats::df.residual(f_4pl_a))
  F_q1 <- ((ss1 - ss2) / (df1 - df2)) / (ss2 / df2)
  p_q1 <- stats::pf(F_q1, df1 - df2, df2, lower.tail = FALSE)
  for (cid in c("model_comparison_q1_extra_ss_f", "model_comparison_q4_hill_slope_1")) {
    cf <- oracle_set_expected(cf, cid, df1 - df2, "df_num")
    cf <- oracle_set_expected(cf, cid, df2, "df_den")
    cf <- oracle_set_expected(cf, cid, F_q1, "f_stat")
    cf <- oracle_set_expected(cf, cid, p_q1, "p_value")
    cf <- oracle_set_expected(cf, cid, p_q1 < 0.05, "preferred_complex_model")
  }

  df_ab <- data.frame(x = c(x_dr, x_dr), y = c(y_a, y_b), g = factor(c(rep("A", length(x_dr)), rep("B", length(x_dr)))))
  f_shared_h <- stats::nls(y ~ Bottom[g] + (Top[g] - Bottom[g]) / (1 + 10^((LogEC50[g] - x) * HillSlope)),
                           data = df_ab, start = list(Bottom = c(10, 10), Top = c(100, 100), LogEC50 = c(-6.5, -5.8), HillSlope = 1.8))
  f_sep_ab <- stats::nls(y ~ Bottom[g] + (Top[g] - Bottom[g]) / (1 + 10^((LogEC50[g] - x) * HillSlope[g])),
                         data = df_ab, start = list(Bottom = c(10, 10), Top = c(100, 100), LogEC50 = c(-6.5, -5.8), HillSlope = c(1.8, 1.8)))
  ss_sh <- sum(stats::resid(f_shared_h)^2); df_sh <- as.integer(stats::df.residual(f_shared_h))
  ss_sep <- sum(stats::resid(f_sep_ab)^2); df_sep <- as.integer(stats::df.residual(f_sep_ab))
  F_q2 <- ((ss_sh - ss_sep) / (df_sh - df_sep)) / (ss_sep / df_sep)
  p_q2 <- stats::pf(F_q2, df_sh - df_sep, df_sep, lower.tail = FALSE)
  cf <- oracle_set_expected(cf, "model_comparison_q2_shared_hill_slope", df_sh - df_sep, "df_num")
  cf <- oracle_set_expected(cf, "model_comparison_q2_shared_hill_slope", df_sep, "df_den")
  cf <- oracle_set_expected(cf, "model_comparison_q2_shared_hill_slope", F_q2, "f_stat")
  cf <- oracle_set_expected(cf, "model_comparison_q2_shared_hill_slope", p_q2, "p_value")
  cf <- oracle_set_expected(cf, "model_comparison_q2_shared_hill_slope", p_q2 < 0.05, "preferred_complex_model")

  f_global <- stats::nls(y ~ Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - x) * HillSlope)),
                         data = df_ab, start = list(Bottom = 10, Top = 100, LogEC50 = -6.1, HillSlope = 1.5))
  ss_gl <- sum(stats::resid(f_global)^2); df_gl <- as.integer(stats::df.residual(f_global))
  F_q3 <- ((ss_gl - ss_sep) / (df_gl - df_sep)) / (ss_sep / df_sep)
  p_q3 <- stats::pf(F_q3, df_gl - df_sep, df_sep, lower.tail = FALSE)
  cf <- oracle_set_expected(cf, "model_comparison_q3_global_vs_separate", df_gl - df_sep, "df_num")
  cf <- oracle_set_expected(cf, "model_comparison_q3_global_vs_separate", df_sep, "df_den")
  cf <- oracle_set_expected(cf, "model_comparison_q3_global_vs_separate", F_q3, "f_stat")
  cf <- oracle_set_expected(cf, "model_comparison_q3_global_vs_separate", p_q3, "p_value")
  cf <- oracle_set_expected(cf, "model_comparison_q3_global_vs_separate", p_q3 < 0.05, "preferred_complex_model")
}

# 3. parameter_summary_kinetics
{
  t_kin <- c(0, 1, 2, 4, 8, 12, 20)
  e_kin <- c(0.1, -0.15, 0.08, -0.12, 0.09, -0.05, 0.05)
  k_est <- vapply(c(1, 2, 4), function(conc) {
    k_true <- 0.10 + 0.08 * conc
    y_k <- 5 + (100 - 5) * (1 - exp(-k_true * t_kin)) + e_kin
    fk <- stats::nls(y_k ~ Y0 + (Plateau - Y0) * (1 - exp(-K * t_kin)), start = list(Y0 = 5, Plateau = 100, K = k_true))
    unname(stats::coef(fk)[["K"]])
  }, numeric(1L))
  cf <- oracle_set_expected(cf, "parameter_summary_kinetics", k_est, "k_estimates")
}

# 4. dual_interpolated_antilog
{
  x_std <- rep(0:4, each = 2L)
  y_std <- 3 + 2 * x_std + rep(c(-0.25, 0.25), times = 5L)
  fit_lin <- stats::lm(y_std ~ x_std)
  s2 <- sum(stats::resid(fit_lin)^2) / stats::df.residual(fit_lin)
  a_coef <- unname(stats::coef(fit_lin)[["(Intercept)"]])
  b <- unname(stats::coef(fit_lin)[["x_std"]])
  xbar <- mean(x_std); sxx <- sum((x_std - xbar)^2)
  tcrit <- stats::qt(0.975, df = stats::df.residual(fit_lin))
  y0s <- c(7.0, 6.0, 8.0)
  est_v <- numeric(3L); lo_v <- numeric(3L); hi_v <- numeric(3L)
  for (i in seq_along(y0s)) {
    xh <- (y0s[[i]] - a_coef) / b
    lo <- stats::uniroot(function(x) a_coef + b * x + tcrit * sqrt(s2 * (1 / length(x_std) + (x - xbar)^2 / sxx)) - y0s[[i]],
                         interval = c(xh - 2, xh), tol = 1e-13)$root
    hi <- stats::uniroot(function(x) a_coef + b * x - tcrit * sqrt(s2 * (1 / length(x_std) + (x - xbar)^2 / sxx)) - y0s[[i]],
                         interval = c(xh, xh + 2), tol = 1e-13)$root
    est_v[[i]] <- 10^xh; lo_v[[i]] <- 10^lo; hi_v[[i]] <- 10^hi
  }
  cf <- oracle_set_expected(cf, "dual_interpolated_antilog", est_v, "antilog_est")
  cf <- oracle_set_expected(cf, "dual_interpolated_antilog", lo_v, "antilog_lo")
  cf <- oracle_set_expected(cf, "dual_interpolated_antilog", hi_v, "antilog_hi")
}

cf$generator <- "crates/fit/tests/reference/r18_2_identifiability_compare.R"
cf$notes <- "Identifiability, model-comparison, parameter-summary, and dual-interpolated antilog oracles regenerated under pinned R 4.6.1 (R28.8), preserving regression cases verbatim."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
