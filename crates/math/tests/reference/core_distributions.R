#!/usr/bin/env Rscript
# Domain-named R 4.6.1 reference oracle generator for `crates/math`:
#   - `crates/math/tests/oracles/core_distributions.json`
#   - `crates/math/tests/oracles/math_gaps.json`
#
# Uses only base R (`stats`) and bundled `MASS` (pinned via `rproj.toml`/`rproj.lock`),
# plus `crates/testkit/reference/oracle_io.R`.
#
# Usage:
#   Rscript crates/math/tests/reference/core_distributions.R [core_path] [gaps_path]
#   (defaults to updating both canonical case files under `crates/math/tests/oracles/`).

args <- commandArgs(trailingOnly = TRUE)

script_file <- sub("^--file=", "", grep("^--file=", commandArgs(trailingOnly = FALSE), value = TRUE)[1L])
repo_root <- normalizePath(file.path(dirname(script_file), "..", "..", "..", ".."), mustWork = TRUE)
source(file.path(repo_root, "crates", "testkit", "reference", "oracle_io.R"))

core_path <- if (length(args) >= 1L && nzchar(args[[1L]])) args[[1L]] else file.path(repo_root, "crates", "math", "tests", "oracles", "core_distributions.json")
gaps_path <- if (length(args) >= 2L && nzchar(args[[2L]])) args[[2L]] else file.path(repo_root, "crates", "math", "tests", "oracles", "math_gaps.json")

update_core_distributions <- function(path) {
  cf <- oracle_load_case_file(path)

  # beta_and_gamma_quantiles
  inp <- oracle_get_inputs(cf, "qbeta_2_5_7_5_p0_1")
  cf <- oracle_set_expected(cf, "qbeta_2_5_7_5_p0_1", stats::qbeta(inp$p, inp$a, inp$b, lower.tail = TRUE), "lower")
  cf <- oracle_set_expected(cf, "qbeta_2_5_7_5_p0_1", stats::qbeta(inp$p, inp$a, inp$b, lower.tail = FALSE), "upper")

  inp <- oracle_get_inputs(cf, "qgamma_upper_0_375_1e_60")
  cf <- oracle_set_expected(cf, "qgamma_upper_0_375_1e_60", stats::qgamma(inp$q, shape = inp$shape, lower.tail = FALSE))

  # student_t_and_f_limits
  inp <- oracle_get_inputs(cf, "qnorm_0_975_student_t_inf_limit")
  cf <- oracle_set_expected(cf, "qnorm_0_975_student_t_inf_limit", stats::qnorm(inp$p))

  inp <- oracle_get_inputs(cf, "f_pdf_df1_inf_0_5_df2_10")
  cf <- oracle_set_expected(cf, "f_pdf_df1_inf_0_5_df2_10", inp$df2 * stats::dchisq(inp$df2 / inp$x, inp$df2) / (inp$x^2))

  # lbeta_f_and_lchoose
  inp <- oracle_get_inputs(cf, "lbeta_20_20")
  cf <- oracle_set_expected(cf, "lbeta_20_20", base::lbeta(inp$a, inp$b))

  inp <- oracle_get_inputs(cf, "f_density_1_5_df24_30")
  cf <- oracle_set_expected(cf, "f_density_1_5_df24_30", stats::df(inp$x, inp$df1, inp$df2, log = TRUE), "ln_pdf")
  cf <- oracle_set_expected(cf, "f_density_1_5_df24_30", stats::df(inp$x, inp$df1, inp$df2, log = FALSE), "pdf")

  inp <- oracle_get_inputs(cf, "f_ln_sf_1e200_df24_30")
  cf <- oracle_set_expected(cf, "f_ln_sf_1e200_df24_30", stats::pf(inp$x, inp$df1, inp$df2, lower.tail = FALSE, log.p = TRUE))

  for (cid in c("lchoose_1e12_40", "lchoose_1e17_40")) {
    inp <- oracle_get_inputs(cf, cid)
    cf <- oracle_set_expected(cf, cid, base::lchoose(as.numeric(inp$n), as.numeric(inp$k)))
  }

  cf <- oracle_record_versions(cf)
  oracle_save_case_file(path, cf)
  # R lacks 64-bit integer scalars (> 2^31 - 1), so oracle_io.R serializes 1e12/1e17
  # in scientific notation. Restore exact JSON integer tokens for u64 input fields.
  txt <- paste(readLines(path, warn = FALSE, encoding = "UTF-8"), collapse = "\n")
  txt <- gsub("\"n\": 1e+12", "\"n\": 1000000000000", txt, fixed = TRUE)
  txt <- gsub("\"n\": 1e+17", "\"n\": 100000000000000000", txt, fixed = TRUE)
  writeBin(charToRaw(paste0(txt, "\n")), path)
}

update_math_gaps <- function(path) {
  cf <- oracle_load_case_file(path)

  # studentized_range_cache_isf
  for (cid in c("studentized_range_cache_isf_k4_df15", "studentized_range_cache_isf_k5_df20")) {
    inp <- oracle_get_inputs(cf, cid)
    cf <- oracle_set_expected(cf, cid, stats::qtukey(1 - inp$alpha, nmeans = inp$k, df = inp$df))
  }

  # max_studentized_range_r2_c4_df15 (cdf, sf, batch)
  inp <- oracle_get_inputs(cf, "max_studentized_range_r2_c4_df15")
  qs <- oracle_as_num_vec(inp$qs)
  cf <- oracle_set_expected(cf, "max_studentized_range_r2_c4_df15", stats::ptukey(inp$q, nmeans = inp$c, df = inp$df, nranges = inp$r, lower.tail = TRUE), "cdf")
  cf <- oracle_set_expected(cf, "max_studentized_range_r2_c4_df15", stats::ptukey(inp$q, nmeans = inp$c, df = inp$df, nranges = inp$r, lower.tail = FALSE), "sf")
  cf <- oracle_set_expected(cf, "max_studentized_range_r2_c4_df15", stats::ptukey(qs, nmeans = inp$c, df = inp$df, nranges = inp$r, lower.tail = FALSE), "max_sf_batch")
  cf <- oracle_set_expected(cf, "max_studentized_range_r2_c4_df15", stats::ptukey(qs, nmeans = inp$c, df = inp$df, nranges = 1L, lower.tail = FALSE), "sf_batch")

  # svd_pseudoinverse via bundled MASS::ginv
  for (cid in c("svd_pseudoinverse_rect_3x2", "svd_pseudoinverse_rank_deficient_3x3")) {
    inp <- oracle_get_inputs(cf, cid)
    mat <- oracle_as_num_matrix(inp$a)
    cf <- oracle_set_expected(cf, cid, MASS::ginv(mat))
  }

  # norm_two_sided_isf_and_p
  inp <- oracle_get_inputs(cf, "norm_two_sided_isf_and_p")
  alphas <- oracle_as_num_vec(inp$alphas)
  zs <- oracle_as_num_vec(inp$zs)
  cf <- oracle_set_expected(cf, "norm_two_sided_isf_and_p", stats::qnorm(alphas / 2, lower.tail = FALSE), "isf")
  cf <- oracle_set_expected(cf, "norm_two_sided_isf_and_p", 2 * stats::pnorm(-abs(zs)), "two_sided_p")

  # student_t_log_densities_and_tails
  for (cid in c("student_t_log_1_5_df3", "student_t_log_neg4_df10", "student_t_log_8_df30")) {
    inp <- oracle_get_inputs(cf, cid)
    cf <- oracle_set_expected(cf, cid, stats::dt(inp$t, df = inp$df, log = TRUE), "ln_pdf")
    cf <- oracle_set_expected(cf, cid, stats::pt(inp$t, df = inp$df, lower.tail = FALSE, log.p = TRUE), "ln_sf")
    cf <- oracle_set_expected(cf, cid, log(2) + stats::pt(-abs(inp$t), df = inp$df, lower.tail = TRUE, log.p = TRUE), "ln_two_sided_p")
  }

  # gauss_kronrod_15_panel smooth integrands via stats::integrate
  inp <- oracle_get_inputs(cf, "gauss_kronrod_15_panel_smooth")
  val_exp <- stats::integrate(function(x) exp(-x * x), lower = inp$a, upper = inp$b, rel.tol = 1e-13, abs.tol = 1e-14)$value
  val_rat <- stats::integrate(function(x) 1 / (1 + x * x), lower = inp$a, upper = inp$b, rel.tol = 1e-13, abs.tol = 1e-14)$value
  cf <- oracle_set_expected(cf, "gauss_kronrod_15_panel_smooth", val_exp, "exp_neg_x2")
  cf <- oracle_set_expected(cf, "gauss_kronrod_15_panel_smooth", val_rat, "inv_1_plus_x2")

  # summary_moments_sem_and_population_sd
  inp <- oracle_get_inputs(cf, "summary_moments_sem_and_pop_sd")
  x <- oracle_as_num_vec(inp$x)
  n <- length(x)
  cf <- oracle_set_expected(cf, "summary_moments_sem_and_pop_sd", stats::t.test(x)$stderr, "sem")
  cf <- oracle_set_expected(cf, "summary_moments_sem_and_pop_sd", sqrt(stats::var(x) * (n - 1) / n), "population_sd")

  cf <- oracle_record_versions(cf, packages = c("MASS"))
  oracle_save_case_file(path, cf)
}

if (file.exists(core_path)) {
  update_core_distributions(core_path)
}
if (file.exists(gaps_path)) {
  update_math_gaps(gaps_path)
}
