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

# ============================================================================
# §4. Simple Logistic & NB2 Omnibus LRT (`glm_and_nb_legacy_r452.json`)
# ============================================================================
leg_path <- "crates/stats/tests/oracles/glm_and_nb_legacy_r452.json"
cf_leg <- oracle_load_case_file(leg_path)
cf_leg$generator <- "crates/stats/tests/reference/glm_and_nb_oracles.R"
cf_leg$notes <- "Simple logistic regression and Negative Binomial omnibus LRT oracles regenerated under pinned R 4.6.1 via glm_and_nb_oracles.R."
cf_leg$versions <- NULL
cf_leg <- oracle_record_versions(cf_leg, packages = c("MASS", "stats"))

profile_x50_ci <- function(x, y, fit, level = 0.95) {
  b <- stats::coef(fit)
  b0 <- unname(b[1L]); b1 <- unname(b[2L])
  x50_hat <- -b0 / b1
  ll_hat <- as.numeric(stats::logLik(fit))
  ll_null <- as.numeric(stats::logLik(stats::glm(y ~ 1, family = stats::binomial())))
  crit <- ll_hat - 0.5 * stats::qchisq(level, df = 1)
  if (ll_null >= crit) return(c(lower = NA_real_, upper = NA_real_))
  prof_ll <- function(x0) {
    obj <- function(slope) {
      eta <- slope * (x - x0)
      sum(ifelse(eta >= 0, (y - 1) * eta - log1p(exp(-eta)), y * eta - log1p(exp(eta))))
    }
    opt <- stats::optimize(obj, interval = c(b1 - 50 * abs(b1) - 10, b1 + 50 * abs(b1) + 10), maximum = TRUE, tol = 1e-13)
    opt$objective - crit
  }
  step <- max(abs(x50_hat) * 0.25, stats::sd(x) * 0.5, 0.5)
  lo_b <- x50_hat - step
  while (prof_ll(lo_b) > 0) { step <- step * 2; lo_b <- x50_hat - step }
  lower <- stats::uniroot(prof_ll, c(lo_b, x50_hat), tol = 1e-12)$root
  step <- max(abs(x50_hat) * 0.25, stats::sd(x) * 0.5, 0.5)
  hi_b <- x50_hat + step
  while (prof_ll(hi_b) > 0) { step <- step * 2; hi_b <- x50_hat + step }
  upper <- stats::uniroot(prof_ll, c(x50_hat, hi_b), tol = 1e-12)$root
  c(lower = lower, upper = upper)
}

run_simple_logit <- function(cf_obj, cid) {
  inp <- oracle_get_inputs(cf_obj, cid)
  set <- oracle_get_settings(cf_obj, cid)
  x <- oracle_as_num_vec(inp$x)
  y <- oracle_as_num_vec(inp$y)
  lvl <- set$confidence_level
  fit <- stats::glm(y ~ x, family = stats::binomial(link = "logit"), control = stats::glm.control(epsilon = 1e-14, maxit = 100))
  s <- summary(fit)
  ci <- suppressMessages(stats::confint(fit, level = lvl))
  b0 <- unname(stats::coef(fit)[1L]); b1 <- unname(stats::coef(fit)[2L])
  d0 <- fit$null.deviance; d1 <- fit$deviance; g2 <- d0 - d1
  n <- length(y); k <- 2
  aic <- fit$aic; aicc <- aic + (2 * k * (k + 1)) / (n - k - 1)
  p_hat <- stats::fitted(fit)
  tjur <- mean(p_hat[y == 1]) - mean(p_hat[y == 0])
  cox_snell <- 1 - exp(-g2 / n)
  x50 <- as.numeric(MASS::dose.p(fit, p = 0.5))
  x50_ci <- profile_x50_ci(x, y, fit, lvl)
  p1v <- p_hat[y == 1]; p0v <- p_hat[y == 0]
  auc <- mean(outer(p1v, p0v, function(a, b) ifelse(a > b, 1, ifelse(a == b, 0.5, 0))))
  vals <- list(
    beta0 = b0, se_beta0 = unname(s$coefficients[1L, 2L]),
    wald_z_beta0 = unname(s$coefficients[1L, 3L]), wald_p_beta0 = unname(s$coefficients[1L, 4L]),
    beta1 = b1, se_beta1 = unname(s$coefficients[2L, 2L]),
    wald_z_beta1 = unname(s$coefficients[2L, 3L]), wald_p_beta1 = unname(s$coefficients[2L, 4L]),
    ci_beta0_lower = unname(ci[1L, 1L]), ci_beta0_upper = unname(ci[1L, 2L]),
    ci_beta1_lower = unname(ci[2L, 1L]), ci_beta1_upper = unname(ci[2L, 2L]),
    or_beta0 = exp(b0), or_beta1 = exp(b1),
    ci_or_beta0_lower = exp(unname(ci[1L, 1L])), ci_or_beta0_upper = exp(unname(ci[1L, 2L])),
    ci_or_beta1_lower = exp(unname(ci[2L, 1L])), ci_or_beta1_upper = exp(unname(ci[2L, 2L])),
    x50 = x50,
    ci_x50_lower = if (is.na(x50_ci["lower"])) NULL else unname(x50_ci["lower"]),
    ci_x50_upper = if (is.na(x50_ci["upper"])) NULL else unname(x50_ci["upper"]),
    deviance_null = d0, deviance_model = d1, lr_chi2 = g2,
    lr_p = stats::pchisq(g2, df = 1, lower.tail = FALSE),
    aic = aic, aicc = aicc, tjur_r2 = tjur, cox_snell_r2 = cox_snell, auc = auc
  )
  if (!is.null(inp$x_new) && length(inp$x_new) > 0L) {
    xn <- oracle_as_num_vec(inp$x_new)
    pr <- stats::predict(fit, newdata = data.frame(x = xn), type = "link", se.fit = TRUE)
    zc <- stats::qnorm(0.5 + lvl / 2)
    vals$pred_prob <- as.list(unname(stats::plogis(pr$fit)))
    vals$pred_ci_lower <- as.list(unname(stats::plogis(pr$fit - zc * pr$se.fit)))
    vals$pred_ci_upper <- as.list(unname(stats::plogis(pr$fit + zc * pr$se.fit)))
  }
  c_obj <- oracle_get_case(cf_obj, cid)
  for (a in c_obj$assertions) {
    if (a$name %in% names(vals) && !is.null(vals[[a$name]])) {
      cf_obj <- oracle_set_expected(cf_obj, cid, vals[[a$name]], a$name)
    }
  }
  cf_obj
}

for (cid in c("simple_logistic_dose_response_pos", "simple_logistic_biomarker_neg", "simple_logistic_weak_nonsig")) {
  cf_leg <- run_simple_logit(cf_leg, cid)
}

# Shift-scale profile CI (exact Venzon & Moolgavkar profile likelihood on base & year-shifted x)
inp_ss <- oracle_get_inputs(cf_leg, "simple_logistic_shift_scale_profile_ci")
x_base <- oracle_as_num_vec(inp_ss$x_base)
x_year <- oracle_as_num_vec(inp_ss$x_year)
y_ss <- oracle_as_num_vec(inp_ss$y)
fit_base <- stats::glm(y_ss ~ x_base, family = stats::binomial(), control = stats::glm.control(epsilon = 1e-14, maxit = 100))
ll_hat_ss <- as.numeric(stats::logLik(fit_base))
crit_ss <- ll_hat_ss - 0.5 * stats::qchisq(0.95, df = 1)
prof_b1 <- function(b1_val) {
  f0 <- stats::glm(y_ss ~ 1 + offset(b1_val * x_base), family = stats::binomial(), control = stats::glm.control(epsilon = 1e-14, maxit = 100))
  as.numeric(stats::logLik(f0)) - crit_ss
}
b1_hat <- unname(stats::coef(fit_base)[2L])
b1_lo <- stats::uniroot(prof_b1, c(b1_hat - 2, b1_hat), tol = 1e-12)$root
b1_hi <- stats::uniroot(prof_b1, c(b1_hat, b1_hat + 4), tol = 1e-12)$root
# For year-shifted x_year = x_base + 2010: eta = b0_y + b1*x_year, profile over b0_y
fit_year <- stats::glm(y_ss ~ x_year, family = stats::binomial(), control = stats::glm.control(epsilon = 1e-14, maxit = 100))
b0_y_hat <- unname(stats::coef(fit_year)[1L])
prof_b0_y <- function(b0_val) {
  f1 <- stats::glm(y_ss ~ 0 + x_year + offset(rep(b0_val, length(y_ss))), family = stats::binomial(), control = stats::glm.control(epsilon = 1e-14, maxit = 100))
  as.numeric(stats::logLik(f1)) - crit_ss
}
b0_y_lo <- stats::uniroot(prof_b0_y, c(b0_y_hat - 3000, b0_y_hat), tol = 1e-10)$root
b0_y_hi <- stats::uniroot(prof_b0_y, c(b0_y_hat, b0_y_hat + 2000), tol = 1e-10)$root
cf_leg <- oracle_set_expected(cf_leg, "simple_logistic_shift_scale_profile_ci", b1_lo, "base_ci_beta1_lower")
cf_leg <- oracle_set_expected(cf_leg, "simple_logistic_shift_scale_profile_ci", b1_hi, "base_ci_beta1_upper")
cf_leg <- oracle_set_expected(cf_leg, "simple_logistic_shift_scale_profile_ci", b0_y_lo, "year_ci_beta0_lower")
cf_leg <- oracle_set_expected(cf_leg, "simple_logistic_shift_scale_profile_ci", b0_y_hi, "year_ci_beta0_upper")

# NB2 omnibus LRT
inp_nb <- oracle_get_inputs(cf_leg, "negbin_omnibus_lrt_two_group")
g0_nb <- oracle_as_num_vec(inp_nb$g0); g1_nb <- oracle_as_num_vec(inp_nb$g1)
df_nb <- data.frame(y = c(g0_nb, g1_nb), g = factor(c(rep("A", length(g0_nb)), rep("B", length(g1_nb)))))
m_null_nb <- MASS::glm.nb(y ~ 1, data = df_nb)
m_full_nb <- MASS::glm.nb(y ~ g, data = df_nb)
lrt_nb <- 2 * (as.numeric(stats::logLik(m_full_nb)) - as.numeric(stats::logLik(m_null_nb)))
cf_leg <- oracle_set_expected(cf_leg, "negbin_omnibus_lrt_two_group", unname(m_null_nb$theta), "theta_null")
cf_leg <- oracle_set_expected(cf_leg, "negbin_omnibus_lrt_two_group", lrt_nb, "lr_chi2")
cf_leg <- oracle_set_expected(cf_leg, "negbin_omnibus_lrt_two_group", stats::pchisq(lrt_nb, df = 1, lower.tail = FALSE), "lr_p")

oracle_save_case_file(leg_path, cf_leg)
cat(sprintf("Updated %s (%d cases)\n", leg_path, length(cf_leg$cases)))
