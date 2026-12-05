#!/usr/bin/env Rscript
# Independent R 4.6.1 oracle generator for `crates/fit/tests/oracles/solver_weighting_rout_r452.json` (R28.8).
#
# Uses bundled base R `stats` only. Updates all 5 `tool` cases, leaving the 5
# `regression` cases untouched.
#
# Usage:
#   Rscript crates/fit/tests/reference/r18_1_solver_weighting_rout.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/fit/tests/oracles/solver_weighting_rout_r452.json"

source("crates/testkit/reference/oracle_io.R")

cf <- oracle_load_case_file(case_path)

# 1. rout_identify_count_only_and_cleaned
{
  cid <- "rout_identify_count_only_and_cleaned"
  x_out <- 1:14
  y_out <- 2.0 * x_out + 5.0 + c(0.1, -0.1, 0.05, -0.08, 0.12, -0.05, 0.07, -0.09, 0.06, -0.04, 0.08, -0.07, 0.03, 40.0)
  f_all <- stats::lm(y_out ~ x_out)
  f_cln <- stats::lm(y_out[-14] ~ x_out[-14])
  cf <- oracle_set_expected(cf, cid, unname(stats::coef(f_all)[1L]), "count_intercept")
  cf <- oracle_set_expected(cf, cid, unname(stats::coef(f_all)[2L]), "count_slope")
  cf <- oracle_set_expected(cf, cid, sum(stats::residuals(f_all)^2), "count_rss")
  cf <- oracle_set_expected(cf, cid, unname(stats::coef(f_cln)[1L]), "clean_intercept")
  cf <- oracle_set_expected(cf, cid, unname(stats::coef(f_cln)[2L]), "clean_slope")
  cf <- oracle_set_expected(cf, cid, sum(stats::residuals(f_cln)^2), "clean_rss")
}

# 2. rout_union_of_outliers_comparison
{
  cid <- "rout_union_of_outliers_comparison"
  x_cmp <- seq(0, 10, length.out = 21L)
  y_cmp <- 2.0 + 1.5 * x_cmp + 0.18 * x_cmp^2 +
    c(0.05, -0.04, 0.03, -0.06, 0.02, -0.03, 0.04, -0.05, 0.06, -0.02,
      0.03, -0.04, 0.05, -0.03, 0.02, -0.05, 0.04, -0.02, 0.03, -0.04, 0.05)
  y_cmp[4L] <- y_cmp[4L] + 25.0
  y_cmp[19L] <- y_cmp[19L] - 3.2
  keep <- setdiff(seq_along(x_cmp), c(4L, 19L))
  m1 <- stats::lm(y_cmp[keep] ~ x_cmp[keep])
  m2 <- stats::lm(y_cmp[keep] ~ x_cmp[keep] + I(x_cmp[keep]^2))
  ss1 <- sum(stats::residuals(m1)^2); ss2 <- sum(stats::residuals(m2)^2)
  df1 <- stats::df.residual(m1); df2 <- stats::df.residual(m2)
  f_stat <- ((ss1 - ss2) / (df1 - df2)) / (ss2 / df2)
  n_keep <- length(keep)
  aicc <- function(ss, k_free, n) {
    k <- k_free + 1
    n * log(ss / n) + 2 * k + 2 * k * (k + 1) / (n - k - 1)
  }
  cf <- oracle_set_expected(cf, cid, f_stat, "f_stat")
  cf <- oracle_set_expected(cf, cid, aicc(ss2, 3, n_keep) - aicc(ss1, 2, n_keep), "delta_aicc")
}

# 3. replicate_fit_mode_individual_and_row_means
{
  cid <- "replicate_fit_mode_individual_and_row_means"
  x_mm_rows <- c(1, 2, 4, 8, 16, 32)
  y_mm_mat <- rbind(
    c(19.2, 21.1, 19.7), c(32.5, 34.0, 33.4), c(51.2, 49.0, 50.1),
    c(66.1, 68.2, 65.8), c(79.5, 81.2, 79.9), c(88.0, 89.6, 88.8)
  )
  ctl <- stats::nls.control(tol = 1e-10, maxiter = 500L)
  f_ind <- stats::nls(y ~ Vmax * x / (Km + x), data = data.frame(x = rep(x_mm_rows, each = 3L), y = as.vector(t(y_mm_mat))),
                      start = list(Vmax = 100, Km = 4), algorithm = "port", control = ctl)
  f_mns <- stats::nls(y ~ Vmax * x / (Km + x), data = data.frame(x = x_mm_rows, y = rowMeans(y_mm_mat)),
                      start = list(Vmax = 100, Km = 4), algorithm = "port", control = ctl)
  cf <- oracle_set_expected(cf, cid, unname(stats::coef(f_ind)["Vmax"]), "indiv.Vmax")
  cf <- oracle_set_expected(cf, cid, unname(stats::coef(f_ind)["Km"]), "indiv.Km")
  cf <- oracle_set_expected(cf, cid, sum(stats::residuals(f_ind)^2), "indiv.rss")
  cf <- oracle_set_expected(cf, cid, unname(stats::coef(f_mns)["Vmax"]), "means.Vmax")
  cf <- oracle_set_expected(cf, cid, unname(stats::coef(f_mns)["Km"]), "means.Km")
  cf <- oracle_set_expected(cf, cid, sum(stats::residuals(f_mns)^2), "means.rss")
}

# 4. multivar_multi_response_mv_y_columns
{
  cid <- "multivar_multi_response_mv_y_columns"
  x_mv <- c(1, 2, 3, 4, 5, 6)
  ys <- list(
    1.0 + 2.0 * x_mv + c(0.1, -0.1, 0.05, -0.05, 0.08, -0.08),
    2.5 + 3.5 * x_mv + c(-0.1, 0.1, -0.05, 0.05, -0.08, 0.08),
    10.0 + 0.5 * x_mv + c(0.05, -0.05, 0.02, -0.02, 0.04, -0.04),
    15.0 - 1.2 * x_mv + c(-0.05, 0.05, -0.02, 0.02, -0.04, 0.04)
  )
  ints <- vapply(ys, function(yv) unname(stats::coef(stats::lm(yv ~ x_mv))[1L]), numeric(1L))
  slps <- vapply(ys, function(yv) unname(stats::coef(stats::lm(yv ~ x_mv))[2L]), numeric(1L))
  cf <- oracle_set_expected(cf, cid, ints, "intercepts")
  cf <- oracle_set_expected(cf, cid, slps, "slopes")
}

# 5. poisson_and_weighted_extra_gof
{
  cid <- "poisson_and_weighted_extra_gof"
  inp <- oracle_get_inputs(cf, cid)
  xs_cnt <- oracle_as_num_vec(inp$x)
  ys_list <- list(oracle_as_num_vec(inp$y_c1), oracle_as_num_vec(inp$y_c2))
  p_adj <- p_rmse <- p_nll <- p_ndev <- p_pr2 <- p_chi2 <- p_disp <- numeric(2L)
  w_r2 <- w_adj <- w_rmse <- w_syx <- numeric(2L)
  for (i in 1:2) {
    yv <- ys_list[[i]]
    gp <- stats::glm(yv ~ xs_cnt, family = stats::poisson(link = "log"))
    mu <- stats::fitted(gp)
    p_nll[i] <- -as.numeric(stats::logLik(gp))
    p_ndev[i] <- gp$null.deviance
    p_pr2[i] <- 1 - gp$deviance / gp$null.deviance
    p_chi2[i] <- sum((yv - mu)^2 / mu)
    p_disp[i] <- p_chi2[i] / gp$df.residual
    p_rmse[i] <- sqrt(mean((yv - mu)^2))
    r2_unw <- 1 - sum((yv - mu)^2) / sum((yv - mean(yv))^2)
    p_adj[i] <- 1 - (1 - r2_unw) * (length(yv) - 1) / gp$df.residual

    fw <- stats::nls(yv ~ Y0 * exp(K * xs_cnt), start = list(Y0 = yv[1L], K = 0.3), weights = 1 / yv^2)
    w <- 1 / yv^2
    ybar_w <- sum(w * yv) / sum(w)
    wrss <- sum(w * stats::resid(fw)^2)
    wtss <- sum(w * (yv - ybar_w)^2)
    w_r2[i] <- 1 - wrss / wtss
    w_adj[i] <- 1 - (1 - w_r2[i]) * (length(yv) - 1) / stats::df.residual(fw)
    w_rmse[i] <- sqrt(wrss / length(yv))
    w_syx[i] <- sqrt(wrss / stats::df.residual(fw))
  }
  cf <- oracle_set_expected(cf, cid, p_adj, "pois.Adjusted R squared")
  cf <- oracle_set_expected(cf, cid, p_rmse, "pois.RMSE")
  cf <- oracle_set_expected(cf, cid, p_nll, "pois.Poisson NLL")
  cf <- oracle_set_expected(cf, cid, p_ndev, "pois.Poisson Null Deviance")
  cf <- oracle_set_expected(cf, cid, p_pr2, "pois.Poisson Deviance Pseudo-R squared")
  cf <- oracle_set_expected(cf, cid, p_chi2, "pois.Poisson Pearson Chi-square")
  cf <- oracle_set_expected(cf, cid, p_disp, "pois.Poisson Dispersion (phi)")
  cf <- oracle_set_expected(cf, cid, w_r2, "wls.Weighted R squared")
  cf <- oracle_set_expected(cf, cid, w_adj, "wls.Weighted Adjusted R squared")
  cf <- oracle_set_expected(cf, cid, w_rmse, "wls.Weighted RMSE")
  cf <- oracle_set_expected(cf, cid, w_syx, "wls.Weighted Sy.x")
}

cf$generator <- "crates/fit/tests/reference/r18_1_solver_weighting_rout.R"
cf$notes <- "Solver weighting, ROUT, replicate fit mode, multi-response, and Poisson/WLS GOF oracles regenerated under pinned R 4.6.1 (R28.8), preserving regression cases verbatim."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
