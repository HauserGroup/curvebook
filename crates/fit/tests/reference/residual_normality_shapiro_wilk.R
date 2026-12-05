# Independent R 4.6.1 reference generator for residual Shapiro-Wilk normality oracles
# (`crates/fit/src/diagnostics.rs::shapiro_wilk_test`).
#
# Run with:
#   Rscript crates/fit/tests/reference/residual_normality_shapiro_wilk.R [case_file.json]

source("crates/testkit/reference/oracle_io.R")

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/fit/tests/oracles/residual_normality_shapiro_wilk.json"
cf <- oracle_load_case_file(case_path)

for (case_id in c("shapiro_wilk_near_normal_residuals", "shapiro_wilk_skewed_residuals")) {
  inp <- oracle_get_inputs(cf, case_id)
  x <- oracle_as_num_vec(inp$values)
  sw <- stats::shapiro.test(x)
  cf <- oracle_set_expected(cf, case_id, unname(sw$statistic), "statistic")
  cf <- oracle_set_expected(cf, case_id, sw$p.value, "p_value")
  cf <- oracle_set_expected(cf, case_id, sw$p.value >= 0.05, "passed")
}

cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
