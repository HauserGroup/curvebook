# Independent R 4.6.1 D1 oracle generator for GLM (Linear Type III, Poisson) and
# Negative Binomial (diagnostics & profile CI) cases in
# `crates/stats/tests/oracles/glm_and_nb_oracles.json`.
#
# Uses only bundled base R `stats` and `MASS`.
#
# Run:
#   Rscript crates/stats/tests/reference/glm_and_nb_oracles.R [path/to/case_file.json]

source("crates/testkit/reference/oracle_io.R")
suppressPackageStartupMessages(library(MASS))

args <- commandArgs(trailingOnly = TRUE)
out_path <- if (length(args) >= 1L) args[[1L]] else "crates/stats/tests/oracles/glm_and_nb_oracles.json"

cf <- oracle_load_case_file(out_path)
cf <- oracle_record_versions(cf, packages = c("stats", "MASS"))

# ============================================================================
# §1. Linear GLM Type III SS/df/MS/F/P (`drop1(lm(y ~ dose + age), test = "F")`)
# ============================================================================
inp1 <- oracle_get_inputs(cf, "glm_linear_type_iii_dose_age")
set1 <- oracle_get_settings(cf, "glm_linear_type_iii_dose_age")
df1 <- data.frame(
  y = oracle_as_num_vec(inp1$y),
  dose = stats::relevel(factor(unlist(inp1$dose)), ref = set1$reference_level),
  age = oracle_as_num_vec(inp1$age)
)
d1 <- stats::drop1(stats::lm(y ~ dose + age, data = df1), test = "F")
cf <- oracle_set_expected(cf, "glm_linear_type_iii_dose_age", unname(d1["dose", "Sum of Sq"]), "dose_ss")
cf <- oracle_set_expected(cf, "glm_linear_type_iii_dose_age", unname(d1["dose", "Df"]), "dose_df")
cf <- oracle_set_expected(cf, "glm_linear_type_iii_dose_age", unname(d1["dose", "Sum of Sq"] / d1["dose", "Df"]), "dose_ms")
cf <- oracle_set_expected(cf, "glm_linear_type_iii_dose_age", unname(d1["dose", "F value"]), "dose_f")
cf <- oracle_set_expected(cf, "glm_linear_type_iii_dose_age", unname(d1["dose", "Pr(>F)"]), "dose_p")
cf <- oracle_set_expected(cf, "glm_linear_type_iii_dose_age", unname(d1["age", "Sum of Sq"]), "age_ss")
cf <- oracle_set_expected(cf, "glm_linear_type_iii_dose_age", unname(d1["age", "Df"]), "age_df")
cf <- oracle_set_expected(cf, "glm_linear_type_iii_dose_age", unname(d1["age", "F value"]), "age_f")
cf <- oracle_set_expected(cf, "glm_linear_type_iii_dose_age", unname(d1["age", "Pr(>F)"]), "age_p")

# ============================================================================
# §2. Poisson GLM Result Sheet (`stats::glm(..., family = poisson("log"))`)
# ============================================================================
inp2 <- oracle_get_inputs(cf, "glm_poisson_result_sheet_explicit_ref_zeros")
set2 <- oracle_get_settings(cf, "glm_poisson_result_sheet_explicit_ref_zeros")
progs <- unlist(inp2$programs)
other_levels <- setdiff(unique(progs), set2$reference_level)
pois_df <- data.frame(
  events = oracle_as_num_vec(inp2$events),
  program = factor(progs, levels = c(set2$reference_level, other_levels)),
  score = oracle_as_num_vec(inp2$scores)
)
pois_fit <- stats::glm(
  events ~ program + score,
  data = pois_df,
  family = stats::poisson(link = "log"),
  control = stats::glm.control(epsilon = 1e-14, maxit = 100)
)
pois_sum <- summary(pois_fit, dispersion = 1)
pois_coef <- pois_sum$coefficients
pois_rr_ci <- exp(stats::confint.default(pois_fit, level = set2$confidence_level))
cf <- oracle_set_expected(cf, "glm_poisson_result_sheet_explicit_ref_zeros", unname(pois_coef[, "Estimate"]), "beta")
cf <- oracle_set_expected(cf, "glm_poisson_result_sheet_explicit_ref_zeros", unname(pois_coef[, "Std. Error"]), "se")
cf <- oracle_set_expected(cf, "glm_poisson_result_sheet_explicit_ref_zeros", unname(pois_coef[, "z value"]), "wald_z")
cf <- oracle_set_expected(cf, "glm_poisson_result_sheet_explicit_ref_zeros", unname(pois_coef[, "Pr(>|z|)"]), "p_value")
cf <- oracle_set_expected(cf, "glm_poisson_result_sheet_explicit_ref_zeros", unname(exp(stats::coef(pois_fit))), "rate_ratio")
cf <- oracle_set_expected(cf, "glm_poisson_result_sheet_explicit_ref_zeros", unname(pois_rr_ci[, 1L]), "rr_ci_lo")
cf <- oracle_set_expected(cf, "glm_poisson_result_sheet_explicit_ref_zeros", unname(pois_rr_ci[, 2L]), "rr_ci_hi")
cf <- oracle_set_expected(cf, "glm_poisson_result_sheet_explicit_ref_zeros", unname(pois_fit$deviance), "residual_deviance")
cf <- oracle_set_expected(
  cf,
  "glm_poisson_result_sheet_explicit_ref_zeros",
  unname(sum(stats::residuals(pois_fit, type = "pearson")^2) / pois_fit$df.residual),
  "pearson_dispersion"
)
cf <- oracle_set_expected(cf, "glm_poisson_result_sheet_explicit_ref_zeros", unname(stats::AIC(pois_fit)), "aic")
cf <- oracle_set_expected(cf, "glm_poisson_result_sheet_explicit_ref_zeros", unname(stats::fitted(pois_fit)), "fitted_counts")
cf <- oracle_set_expected(cf, "glm_poisson_result_sheet_explicit_ref_zeros", unname(stats::residuals(pois_fit, type = "pearson")), "pearson_residuals")
cf <- oracle_set_expected(cf, "glm_poisson_result_sheet_explicit_ref_zeros", unname(stats::residuals(pois_fit, type = "deviance")), "deviance_residuals")

# ============================================================================
# §3. Negative Binomial Diagnostics & Profile CI (`MASS::glm.nb` + `confint`)
# ============================================================================
inp3 <- oracle_get_inputs(cf, "negbin_diagnostics_and_profile_ci_two_group")
set3 <- oracle_get_settings(cf, "negbin_diagnostics_and_profile_ci_two_group")
nb_df <- data.frame(
  y = oracle_as_num_vec(inp3$y),
  group = oracle_as_num_vec(inp3$group)
)
nb_fit <- MASS::glm.nb(y ~ group, data = nb_df)
nb_ci <- suppressMessages(stats::confint(nb_fit, level = set3$confidence_level))
cf <- oracle_set_expected(cf, "negbin_diagnostics_and_profile_ci_two_group", unname(stats::coef(nb_fit)), "beta")
cf <- oracle_set_expected(cf, "negbin_diagnostics_and_profile_ci_two_group", unname(nb_fit$theta), "theta")
cf <- oracle_set_expected(cf, "negbin_diagnostics_and_profile_ci_two_group", unname(nb_ci[, 1L]), "profile_ci_lo")
cf <- oracle_set_expected(cf, "negbin_diagnostics_and_profile_ci_two_group", unname(nb_ci[, 2L]), "profile_ci_hi")
cf <- oracle_set_expected(cf, "negbin_diagnostics_and_profile_ci_two_group", unname(stats::hatvalues(nb_fit)), "leverage")
cf <- oracle_set_expected(cf, "negbin_diagnostics_and_profile_ci_two_group", unname(stats::residuals(nb_fit, type = "pearson")), "pearson_residuals")
cf <- oracle_set_expected(cf, "negbin_diagnostics_and_profile_ci_two_group", unname(stats::residuals(nb_fit, type = "deviance")), "deviance_residuals")
cf <- oracle_set_expected(cf, "negbin_diagnostics_and_profile_ci_two_group", unname(stats::cooks.distance(nb_fit)), "cooks_distance")
cf <- oracle_set_expected(cf, "negbin_diagnostics_and_profile_ci_two_group", unname(stats::dfbetas(nb_fit)), "dfbetas")

oracle_save_case_file(out_path, cf)
cat(sprintf("Updated %s (%d cases)\n", out_path, length(cf$cases)))
