#!/usr/bin/env Rscript
# Reference oracle generator for `crates/fit/tests/oracles/core_gap_oracles.json` (R28.8).
#
# Uses bundled base R `stats` only (no external CRAN packages).
# Updates the 4 `tool` cases, leaving the exact Swed & Eisenhart runs-test case untouched.
#
# Usage:
#   Rscript crates/fit/tests/reference/core_gap_oracles.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/fit/tests/oracles/core_gap_oracles.json"

source("crates/testkit/reference/oracle_io.R")

cf <- oracle_load_case_file(case_path)

# 1. gaussian_lrt_20_obs
{
  cid <- "gaussian_lrt_20_obs"
  inp <- oracle_get_inputs(cf, cid)
  ss_null <- as.numeric(inp$ss_null)
  ss_alt <- as.numeric(inp$ss_alt)
  df_diff <- as.integer(inp$df_null) - as.integer(inp$df_alt)
  n_obs <- as.numeric(inp$n_obs)
  alpha <- as.numeric(inp$alpha)
  g2 <- n_obs * log(ss_null / ss_alt)
  p_val <- stats::pchisq(g2, df = df_diff, lower.tail = FALSE)
  cf <- oracle_set_expected(cf, cid, df_diff, "df_diff")
  cf <- oracle_set_expected(cf, cid, p_val < alpha, "preferred_complex_model")
  cf <- oracle_set_expected(cf, cid, g2, "lr_statistic")
  cf <- oracle_set_expected(cf, cid, p_val, "p_value")
}

# 2. homoscedasticity_spearman_monotone
{
  cid <- "homoscedasticity_spearman_monotone"
  inp <- oracle_get_inputs(cf, cid)
  yh <- oracle_as_num_vec(inp$y_hat)
  res <- oracle_as_num_vec(inp$residuals)
  alpha <- as.numeric(inp$alpha)
  ct <- stats::cor.test(yh, abs(res), method = "spearman")
  cf <- oracle_set_expected(cf, cid, unname(ct$estimate), "spearman_rho")
  cf <- oracle_set_expected(cf, cid, unname(ct$p.value) >= alpha, "homoscedastic")
}

# 3. quadratic_profile_likelihood_cis
{
  cid <- "quadratic_profile_likelihood_cis"
  inp <- oracle_get_inputs(cf, cid)
  th <- as.numeric(inp$theta_hat[[1L]])
  df <- as.numeric(inp$df)
  # Exact quadratic profile: S(theta) = ss_min + 4 * (theta - th)^2 => SE = sqrt(ss_min / (df * 4)) = 0.5
  se <- sqrt(as.numeric(inp$ss_min) / (df * 4.0))
  t_crit <- stats::qt(0.975, df = df)
  z_crit <- stats::qnorm(0.975)
  cf <- oracle_set_expected(cf, cid, th - se * t_crit, "gauss_profile_lo")
  cf <- oracle_set_expected(cf, cid, th + se * t_crit, "gauss_profile_hi")
  cf <- oracle_set_expected(cf, cid, th - se * z_crit, "deviance_profile_lo")
  cf <- oracle_set_expected(cf, cid, th + se * z_crit, "deviance_profile_hi")
}

# 4. one_phase_decay_nls_and_horizontal_line
{
  cid <- "one_phase_decay_nls_and_horizontal_line"
  inp <- oracle_get_inputs(cf, cid)
  x <- oracle_as_num_vec(inp$x)
  y <- oracle_as_num_vec(inp$y)
  fit_nl <- stats::nls(y ~ a * exp(-k * x), start = list(a = 10, k = 0.5),
                       algorithm = "port", control = stats::nls.control(tol = 1e-10, maxiter = 1000))
  fit_h <- stats::lm(y ~ 1)
  rss_h <- sum(stats::residuals(fit_h)^2)
  rss_nl <- sum(stats::residuals(fit_nl)^2)
  df_h <- stats::df.residual(fit_h)
  df_nl <- stats::df.residual(fit_nl)
  f_stat <- ((rss_h - rss_nl) / (df_h - df_nl)) / (rss_nl / df_nl)
  p_val <- stats::pf(f_stat, df_h - df_nl, df_nl, lower.tail = FALSE)
  co <- stats::coef(fit_nl)
  cf <- oracle_set_expected(cf, cid, unname(co[["a"]]), "nls_y0")
  cf <- oracle_set_expected(cf, cid, unname(co[["k"]]), "nls_k")
  cf <- oracle_set_expected(cf, cid, f_stat, "horiz_f_stat")
  cf <- oracle_set_expected(cf, cid, p_val, "horiz_p_val")
}

cf$generator <- "crates/fit/tests/reference/core_gap_oracles.R"
cf$notes <- "Fit core-gap oracles regenerated under pinned R 4.6.1 (R28.8), preserving exact Swed & Eisenhart runs-test case verbatim."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
