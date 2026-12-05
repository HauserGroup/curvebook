#!/usr/bin/env Rscript
# Reference oracle generator for `crates/chart/tests/oracles/chart_diagnostics_oracles.json` (R28.7).
#
# Uses bundled base R `stats` only (no external CRAN packages). Updates the `tool`
# cases for estimation-plot ratio-t and nonparametric Hodges-Lehmann / median
# order-statistic intervals, leaving `exact` and `regression` cases untouched.
#
# Usage:
#   Rscript crates/chart/tests/reference/chart_diagnostics_oracles.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/chart/tests/oracles/chart_diagnostics_oracles.json"

source("crates/testkit/reference/oracle_io.R")

cf <- oracle_load_case_file(case_path)

# 1. Ratio-t estimation plot cases (exp of mean log-difference & 95% CI, Treated / Control)
for (case_id in c("estimation_lognormal_unpaired_t", "estimation_lognormal_welch_t", "estimation_ratio_paired_t")) {
  inp <- oracle_get_inputs(cf, case_id)
  set <- oracle_get_settings(cf, case_id)
  a <- oracle_as_num_vec(inp$a)
  b <- oracle_as_num_vec(inp$b)
  paired <- isTRUE(set$paired)
  conf <- if (is.null(set$confidence_level)) 0.95 else as.numeric(set$confidence_level)
  if (paired) {
    tt <- stats::t.test(log(b), log(a), paired = TRUE, conf.level = conf)
    est <- exp(unname(tt$estimate[[1L]]))
  } else {
    ve <- isTRUE(set$var_equal)
    tt <- stats::t.test(log(b), log(a), var.equal = ve, conf.level = conf)
    est <- exp(unname(tt$estimate[[1L]] - tt$estimate[[2L]]))
  }
  ci <- exp(as.numeric(tt$conf.int))
  cf <- oracle_set_expected(cf, case_id, est, "estimate")
  cf <- oracle_set_expected(cf, case_id, ci[[1L]], "ci_lower")
  cf <- oracle_set_expected(cf, case_id, ci[[2L]], "ci_upper")
}

# 2. Mann-Whitney Hodges-Lehmann estimate & exact order-statistic 95% CI
{
  case_id <- "estimation_mann_whitney_hl"
  inp <- oracle_get_inputs(cf, case_id)
  set <- oracle_get_settings(cf, case_id)
  a <- oracle_as_num_vec(inp$a)
  b <- oracle_as_num_vec(inp$b)
  alpha <- 1 - (if (is.null(set$confidence_level)) 0.95 else as.numeric(set$confidence_level))
  diffs <- sort(as.vector(outer(b, a, "-")))
  n1 <- length(b)
  n2 <- length(a)
  # Largest 0-based U_crit such that P(U <= U_crit) <= alpha / 2 (conservative exact two-sided CI)
  k <- max(which(stats::pwilcox(0:(n1 * n2 - 1L), n1, n2) <= alpha / 2)) - 1L
  cf <- oracle_set_expected(cf, case_id, stats::median(diffs), "estimate")
  cf <- oracle_set_expected(cf, case_id, diffs[[k]], "ci_lower")
  cf <- oracle_set_expected(cf, case_id, diffs[[length(diffs) - k + 1L]], "ci_upper")
}

# 3. Wilcoxon signed-rank Walsh-average Hodges-Lehmann estimate & exact order-statistic 95% CI
{
  case_id <- "estimation_wilcoxon_paired_hl"
  inp <- oracle_get_inputs(cf, case_id)
  set <- oracle_get_settings(cf, case_id)
  a <- oracle_as_num_vec(inp$a)
  b <- oracle_as_num_vec(inp$b)
  alpha <- 1 - (if (is.null(set$confidence_level)) 0.95 else as.numeric(set$confidence_level))
  d <- b - a
  mat <- outer(d, d, "+")
  walsh <- sort(mat[upper.tri(mat, diag = TRUE)] / 2)
  k <- as.integer(stats::qsignrank(alpha / 2, length(d)))
  cf <- oracle_set_expected(cf, case_id, stats::median(walsh), "estimate")
  cf <- oracle_set_expected(cf, case_id, walsh[[k]], "ci_lower")
  cf <- oracle_set_expected(cf, case_id, walsh[[length(walsh) - k + 1L]], "ci_upper")
}

# 4. Paired sign test median difference & exact binomial order-statistic 95% CI
{
  case_id <- "estimation_paired_sign_median"
  inp <- oracle_get_inputs(cf, case_id)
  set <- oracle_get_settings(cf, case_id)
  a <- oracle_as_num_vec(inp$a)
  b <- oracle_as_num_vec(inp$b)
  alpha <- 1 - (if (is.null(set$confidence_level)) 0.95 else as.numeric(set$confidence_level))
  d <- sort(b - a)
  k <- as.integer(stats::qbinom(alpha / 2, length(d), 0.5))
  cf <- oracle_set_expected(cf, case_id, stats::median(d), "estimate")
  cf <- oracle_set_expected(cf, case_id, d[[k]], "ci_lower")
  cf <- oracle_set_expected(cf, case_id, d[[length(d) - k + 1L]], "ci_upper")
}

cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
