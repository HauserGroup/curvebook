# Independent R 4.6.1 reference generator for `crates/fit/tests/oracles/comparison_and_ci.json`.
#
# Run from repository root:
#   Rscript crates/fit/tests/reference/comparison_and_ci_oracles.R [case_file_path]

source("crates/testkit/reference/oracle_io.R")

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/fit/tests/oracles/comparison_and_ci.json"

xs <- rep(c(-13.0, -12.0, -11.0, -10.0, -9.5, -9.0, -8.5, -8.0, -7.5, -7.0, -6.0, -5.0), each = 3L)
ys <- c(
  0.158073, 0.142182, 0.125239,
  0.142630, 0.128691, 0.127492,
  0.148439, 0.143951, 0.124994,
  0.153396, 0.130963, 0.131028,
  0.166767, 0.123700, 0.147693,
  0.162657, 0.130172, 0.137912,
  0.159241, 0.140491, 0.132920,
  0.155937, 0.138415, 0.148216,
  0.168419, 0.148875, 0.143729,
  0.154269, 0.149198, 0.138910,
  0.163195, 0.149607, 0.134643,
  0.162081, 0.162229, 0.153057
)

rss_3pl <- function(p) {
  bottom <- p[1L]
  top <- p[2L]
  logec50 <- p[3L]
  yhat <- bottom + (top - bottom) / (1.0 + 10.0^(logec50 - xs))
  sum((ys - yhat)^2)
}

fit <- stats::optim(c(0.14, 0.20, -5.0), rss_3pl, method = "BFGS", control = list(reltol = 1e-14, maxit = 10000L))
rss_val <- fit$value

cf <- oracle_load_case_file(case_path)
cf <- oracle_set_expected(cf, "nearly_flat_3pl_dataset_a_rss", rss_val, "rss")
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s: rss=%.12f\n", case_path, rss_val))
