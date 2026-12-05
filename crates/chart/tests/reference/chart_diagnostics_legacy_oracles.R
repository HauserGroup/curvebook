#!/usr/bin/env Rscript
# Reference oracle generator for `crates/chart/tests/oracles/chart_diagnostics_legacy_r452.json` (R28.8).
#
# Uses bundled base R `stats` only (no external CRAN packages). Updates the 3 `tool`
# cases (Blom Q-Q plotting positions, MLR covariate forest CI labels, and 4x4 Pearson
# correlation heatmap annotations), leaving the 3 `regression` cases untouched.
#
# Usage:
#   Rscript crates/chart/tests/reference/chart_diagnostics_legacy_oracles.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/chart/tests/oracles/chart_diagnostics_legacy_r452.json"

source("crates/testkit/reference/oracle_io.R")

cf <- oracle_load_case_file(case_path)

# 1. qq_points_use_blom_positions
{
  inp <- oracle_get_inputs(cf, "qq_points_use_blom_positions")
  set <- oracle_get_settings(cf, "qq_points_use_blom_positions")
  vals <- oracle_as_num_vec(inp$values)
  n <- length(vals)
  alpha <- as.numeric(set$blom_alpha)
  p <- (seq_len(n) - alpha) / (n + 1 - 2 * alpha)
  cf <- oracle_set_expected(cf, "qq_points_use_blom_positions", stats::qnorm(p), "blom_quantiles")
  cf <- oracle_set_expected(cf, "qq_points_use_blom_positions", sort(vals), "sorted_values")
}

# 2. forest_mlr_covariate_ci_labels
{
  inp <- oracle_get_inputs(cf, "forest_mlr_covariate_ci_labels")
  set <- oracle_get_settings(cf, "forest_mlr_covariate_ci_labels")
  r <- oracle_as_num_vec(inp$r)
  age <- 20.0 + r * 5.0
  dose <- (r %% 3) * 10.0 + 1.0
  y <- 5.0 + 0.4 * age + 1.8 * dose + ifelse(r %% 2 == 0, 0.5, -0.5)
  conf <- if (is.null(set$confidence_level)) 0.95 else as.numeric(set$confidence_level)
  dec <- if (is.null(set$display_decimals)) 2L else as.integer(set$display_decimals)
  m <- stats::lm(y ~ age + dose)
  co <- stats::coef(m)
  ci <- stats::confint(m, level = conf)
  fmt_ci <- function(est, lo, hi) {
    sprintf("%.*f [%.*f, %.*f]", dec, est, dec, lo, dec, hi)
  }
  cf <- oracle_set_expected(
    cf, "forest_mlr_covariate_ci_labels",
    fmt_ci(co[["age"]], ci["age", 1L], ci["age", 2L]),
    "age_ci_label"
  )
  cf <- oracle_set_expected(
    cf, "forest_mlr_covariate_ci_labels",
    fmt_ci(co[["dose"]], ci["dose", 1L], ci["dose", 2L]),
    "dose_ci_label"
  )
}

# 3. correlation_heatmap_4x4_annotations
{
  inp <- oracle_get_inputs(cf, "correlation_heatmap_4x4_annotations")
  set <- oracle_get_settings(cf, "correlation_heatmap_4x4_annotations")
  mat <- do.call(cbind, lapply(inp$columns, oracle_as_num_vec))
  dec <- if (is.null(set$decimals)) 4L else as.integer(set$decimals)
  cm <- round(stats::cor(mat, method = "pearson"), dec)
  fmt_cell <- function(v) {
    if (abs(v - round(v)) < 1e-12) sprintf("%d", as.integer(round(v))) else sprintf("%.*f", dec, v)
  }
  for (i in seq_len(nrow(cm))) {
    row_strs <- vapply(cm[i, ], fmt_cell, character(1L))
    cf <- oracle_set_expected(cf, "correlation_heatmap_4x4_annotations", row_strs, sprintf("row_%d", i - 1L))
  }
}

cf$generator <- "crates/chart/tests/reference/chart_diagnostics_legacy_oracles.R"
cf$notes <- "Chart diagnostic oracle values regenerated under pinned R 4.6.1 (R28.8), preserving regression cases verbatim."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
