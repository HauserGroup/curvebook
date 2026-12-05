#!/usr/bin/env Rscript
# Reference oracle generator for `crates/transform/tests/oracles/spline_lowess_legacy.json` (R28.8).
#
# Uses bundled base R `stats` only (`stats::splinefun`, `stats::smooth.spline`,
# `stats::predict`, `stats::lowess`, `stats::uniroot`).
# Updates all 4 `tool` cases, leaving the 2 `exact` cases untouched.
#
# Usage:
#   Rscript crates/transform/tests/reference/r18_7_spline_lowess.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/transform/tests/oracles/spline_lowess_legacy.json"

source("crates/testkit/reference/oracle_io.R")

# Exact Reinsch (1967) natural cubic smoothing spline penalty matrix K = Q R^{-1} Q^T.
reinsch_penalty <- function(x) {
  n <- length(x)
  h <- diff(x)
  m <- n - 2L
  Q <- matrix(0.0, nrow = n, ncol = m)
  R <- matrix(0.0, nrow = m, ncol = m)
  for (j in seq_len(m)) {
    Q[j, j] <- 1.0 / h[j]
    Q[j + 1L, j] <- -(1.0 / h[j] + 1.0 / h[j + 1L])
    Q[j + 2L, j] <- 1.0 / h[j + 1L]
    R[j, j] <- (h[j] + h[j + 1L]) / 3.0
    if (j < m) {
      R[j, j + 1L] <- h[j + 1L] / 6.0
      R[j + 1L, j] <- h[j + 1L] / 6.0
    }
  }
  Q %*% solve(R, t(Q))
}

cf <- oracle_load_case_file(case_path)

# 1. Natural Cubic Spline
{
  cid <- "natural_cubic_spline_r452"
  inp <- oracle_get_inputs(cf, cid)
  sf <- stats::splinefun(oracle_as_num_vec(inp$x), oracle_as_num_vec(inp$y), method = "natural")
  cf <- oracle_set_expected(cf, cid, sf(oracle_as_num_vec(inp$xq)))
}

# 2. Smoothing Spline df = 5 (exact Reinsch lambda/g0 + stats::smooth.spline)
{
  cid <- "smoothing_spline_df5_reinsch_exact_and_r452"
  inp <- oracle_get_inputs(cf, cid)
  set <- oracle_get_settings(cf, cid)
  x <- oracle_as_num_vec(inp$x)
  y <- oracle_as_num_vec(inp$y)
  xq <- oracle_as_num_vec(inp$xq)
  target_df <- as.numeric(set$df)
  K <- reinsch_penalty(x)
  n <- length(x)
  I_n <- diag(n)
  lam_exact <- stats::uniroot(
    function(lam) sum(diag(solve(I_n + lam * K))) - target_df,
    c(1e-6, 1e4),
    tol = 1e-14
  )$root
  g_exact <- as.numeric(solve(I_n + lam_exact * K, y))
  ss <- stats::smooth.spline(x, y, df = target_df, all.knots = TRUE)
  yq <- stats::predict(ss, xq)$y
  cf <- oracle_set_expected(cf, cid, target_df, "effective_df")
  cf <- oracle_set_expected(cf, cid, lam_exact, "reinsch_lambda")
  cf <- oracle_set_expected(cf, cid, g_exact[[1L]], "reinsch_g0")
  cf <- oracle_set_expected(cf, cid, yq, "smooth_spline_yq")
}

# 3. Smoothing Spline df = 8
{
  cid <- "smoothing_spline_df8_r452"
  inp <- oracle_get_inputs(cf, cid)
  set <- oracle_get_settings(cf, cid)
  x <- oracle_as_num_vec(inp$x)
  y <- oracle_as_num_vec(inp$y)
  xq <- oracle_as_num_vec(inp$xq)
  target_df <- as.numeric(set$df)
  ss <- stats::smooth.spline(x, y, df = target_df, all.knots = TRUE)
  yq <- stats::predict(ss, xq)$y
  cf <- oracle_set_expected(cf, cid, target_df, "effective_df")
  cf <- oracle_set_expected(cf, cid, yq, "smooth_spline_yq")
}

# 4. LOWESS bisquare outlier
{
  cid <- "lowess_bisquare_outlier_r452"
  inp <- oracle_get_inputs(cf, cid)
  set <- oracle_get_settings(cf, cid)
  lo <- stats::lowess(
    oracle_as_num_vec(inp$x),
    oracle_as_num_vec(inp$y),
    f = as.numeric(set$span),
    iter = as.integer(set$robustness_iters),
    delta = 0.0
  )
  cf <- oracle_set_expected(cf, cid, lo$y)
}

cf$generator <- "crates/transform/tests/reference/r18_7_spline_lowess.R"
cf$notes <- "Natural cubic spline, Reinsch smoothing spline, and LOWESS oracles regenerated under pinned R 4.6.1 (R28.8), preserving exact analytical cases verbatim."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
