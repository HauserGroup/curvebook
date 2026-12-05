#!/usr/bin/env Rscript
# Reference oracle generator for `crates/transform/tests/oracles/curve_smoothing_legacy.json` (R28.8).
#
# Uses bundled base R `stats` only (`stats::lm.fit`, `stats::lowess`).
# Updates all 5 `tool` cases (Savitzky-Golay 5/7/9 and LOWESS iter 0/2), leaving the
# exact analytical AUC case untouched.
#
# Usage:
#   Rscript crates/transform/tests/reference/curve_smoothing.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/transform/tests/oracles/curve_smoothing_legacy.json"

source("crates/testkit/reference/oracle_io.R")

cf <- oracle_load_case_file(case_path)

sg_smooth <- function(x, y, width) {
  vapply(seq_along(x), function(i) {
    start <- min(max(1L, i - width %/% 2L), length(x) - width + 1L)
    rows <- seq.int(from = start, length.out = width)
    offsets <- x[rows] - x[i]
    stats::lm.fit(outer(offsets, 0:3, `^`), y[rows])$coefficients[[1L]]
  }, numeric(1L))
}

for (spec in list(
  list(id = "irregular_savitzky_golay_5", width = 5L),
  list(id = "irregular_savitzky_golay_7", width = 7L),
  list(id = "irregular_savitzky_golay_9", width = 9L)
)) {
  inp <- oracle_get_inputs(cf, spec$id)
  x <- oracle_as_num_vec(inp$x)
  y <- oracle_as_num_vec(inp$y)
  cf <- oracle_set_expected(cf, spec$id, sg_smooth(x, y, spec$width))
}

for (cid in c("lowess_outlier_iter_0", "lowess_outlier_iter_2")) {
  inp <- oracle_get_inputs(cf, cid)
  set <- oracle_get_settings(cf, cid)
  x <- oracle_as_num_vec(inp$x)
  y <- oracle_as_num_vec(inp$y)
  span <- as.numeric(set$span)
  iters <- as.integer(set$robustness_iters)
  cf <- oracle_set_expected(cf, cid, stats::lowess(x, y, f = span, iter = iters, delta = 0)$y)
}

cf$generator <- "crates/transform/tests/reference/curve_smoothing.R"
cf$notes <- "Curve smoothing (Savitzky-Golay 5/7/9 and LOWESS iter 0/2) oracles regenerated under pinned R 4.6.1 (R28.8), preserving exact analytical AUC case verbatim."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
