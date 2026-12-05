#!/usr/bin/env Rscript
# Reference oracle generator for `crates/transform/tests/oracles/core_gap_oracles.json` (R28.8).
#
# Uses bundled base R `stats` only (no external CRAN packages).
# Updates the 3 `tool` cases, leaving the 2 `exact` cases untouched.
#
# Usage:
#   Rscript crates/transform/tests/reference/core_gap_oracles.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/transform/tests/oracles/core_gap_oracles.json"

source("crates/testkit/reference/oracle_io.R")

cf <- oracle_load_case_file(case_path)

# 1. row_statistics_arithmetic_and_geometric
{
  inp <- oracle_get_inputs(cf, "row_statistics_arithmetic_and_geometric")
  x <- oracle_as_num_vec(inp$row_vals)
  n <- length(x)
  t_crit <- stats::qt(0.975, df = n - 1L)
  m <- mean(x)
  s <- stats::sd(x)
  sem <- s / sqrt(n)
  lx <- log(x)
  lm_v <- mean(lx)
  ls_v <- stats::sd(lx)
  lsem <- ls_v / sqrt(n)
  cf <- oracle_set_expected(cf, "row_statistics_arithmetic_and_geometric", m, "row_mean")
  cf <- oracle_set_expected(cf, "row_statistics_arithmetic_and_geometric", s, "row_sd")
  cf <- oracle_set_expected(cf, "row_statistics_arithmetic_and_geometric", sem, "row_sem")
  cf <- oracle_set_expected(cf, "row_statistics_arithmetic_and_geometric", m - t_crit * sem, "row_ci_lo")
  cf <- oracle_set_expected(cf, "row_statistics_arithmetic_and_geometric", m + t_crit * sem, "row_ci_hi")
  cf <- oracle_set_expected(cf, "row_statistics_arithmetic_and_geometric", exp(lm_v), "row_gmean")
  cf <- oracle_set_expected(cf, "row_statistics_arithmetic_and_geometric", exp(ls_v), "row_gsd")
  cf <- oracle_set_expected(cf, "row_statistics_arithmetic_and_geometric", exp(lm_v - t_crit * lsem), "row_gci_lo")
  cf <- oracle_set_expected(cf, "row_statistics_arithmetic_and_geometric", exp(lm_v + t_crit * lsem), "row_gci_hi")
}

# 2. fraction_of_total_clopper_pearson_and_wilson
{
  inp <- oracle_get_inputs(cf, "fraction_of_total_clopper_pearson_and_wilson")
  counts <- oracle_as_num_vec(inp$counts)
  k <- counts[[1L]]
  n <- sum(counts)
  cp <- stats::binom.test(k, n)$conf.int
  w <- stats::prop.test(k, n, correct = FALSE)$conf.int
  cf <- oracle_set_expected(cf, "fraction_of_total_clopper_pearson_and_wilson", k / n, "fot_cp_frac")
  cf <- oracle_set_expected(cf, "fraction_of_total_clopper_pearson_and_wilson", as.numeric(cp[[1L]]), "fot_cp_lo")
  cf <- oracle_set_expected(cf, "fraction_of_total_clopper_pearson_and_wilson", as.numeric(cp[[2L]]), "fot_cp_hi")
  cf <- oracle_set_expected(cf, "fraction_of_total_clopper_pearson_and_wilson", as.numeric(w[[1L]]), "fot_w_lo")
  cf <- oracle_set_expected(cf, "fraction_of_total_clopper_pearson_and_wilson", as.numeric(w[[2L]]), "fot_w_hi")
}

# 3. natural_cubic_spline_solve_inverse
{
  inp <- oracle_get_inputs(cf, "natural_cubic_spline_solve_inverse")
  xs <- oracle_as_num_vec(inp$x)
  ys <- oracle_as_num_vec(inp$y)
  sf <- stats::splinefun(xs, ys, method = "natural")
  r2 <- stats::uniroot(function(x) sf(x) - 2.0, c(min(xs), max(xs)), tol = 1e-14)$root
  r4 <- stats::uniroot(function(x) sf(x) - 4.0, c(min(xs), max(xs)), tol = 1e-14)$root
  cf <- oracle_set_expected(cf, "natural_cubic_spline_solve_inverse", r2, "spline_inv_2")
  cf <- oracle_set_expected(cf, "natural_cubic_spline_solve_inverse", r4, "spline_inv_4")
}

cf$generator <- "crates/transform/tests/reference/core_gap_oracles.R"
cf$notes <- "Transform core-gap oracles regenerated under pinned R 4.6.1 (R28.8), preserving exact analytical cases verbatim."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
