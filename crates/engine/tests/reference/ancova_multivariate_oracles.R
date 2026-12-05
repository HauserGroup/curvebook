#!/usr/bin/env Rscript
# Reference oracle generator for `crates/engine/tests/oracles/ancova_multivariate_legacy_r452.json` (R28.8).
#
# Uses bundled base R `stats` only (no external CRAN packages).
#
# Usage:
#   Rscript crates/engine/tests/reference/ancova_multivariate_oracles.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/engine/tests/oracles/ancova_multivariate_legacy_r452.json"

source("crates/testkit/reference/oracle_io.R")

cf <- oracle_load_case_file(case_path)

{
  inp <- oracle_get_inputs(cf, "ancova_two_covariate_type3_group_f")
  g <- factor(unlist(inp$groups, use.names = FALSE))
  x1 <- oracle_as_num_vec(inp$x1)
  x2 <- oracle_as_num_vec(inp$x2)
  y_base <- oracle_as_num_vec(inp$y_base)
  eps <- oracle_as_num_vec(inp$eps)
  y <- y_base + 0.7 * x2 + eps
  fit <- stats::lm(y ~ g + x1 + x2)
  d1 <- stats::drop1(fit, test = "F")
  f_group <- as.numeric(d1["g", "F value"])
  cf <- oracle_set_expected(cf, "ancova_two_covariate_type3_group_f", f_group)
}

cf$generator <- "crates/engine/tests/reference/ancova_multivariate_oracles.R"
cf$notes <- "ANCOVA E2E Type III Group F oracle regenerated under pinned R 4.6.1 (R28.8)."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
