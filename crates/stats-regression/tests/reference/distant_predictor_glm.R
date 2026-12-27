# Independent R 4.6.1 D1 oracle generator for
# `crates/stats-regression/tests/oracles/distant_predictor_glm.json`: coefficients, standard errors,
# and maximized log-likelihoods of GLMs in which one X value lies far from the rest.
#
# Run from the repository root:
#   Rscript crates/stats-regression/tests/reference/distant_predictor_glm.R [path/to/case_file.json]

source("crates/testkit/reference/oracle_io.R")
suppressPackageStartupMessages(library(MASS))

args <- commandArgs(trailingOnly = TRUE)
out_path <- if (length(args) >= 1L) args[[1L]] else "crates/stats-regression/tests/oracles/distant_predictor_glm.json"
cf <- oracle_load_case_file(out_path)
cf <- oracle_record_versions(cf, packages = c("stats", "MASS"))
ctrl <- stats::glm.control(epsilon = 1e-14, maxit = 200)

for (case in cf$cases) {
  inputs <- oracle_get_inputs(cf, case$id)
  d <- data.frame(x = oracle_as_num_vec(inputs$x), y = oracle_as_num_vec(inputs$y))
  family <- oracle_get_settings(cf, case$id)$family
  fit <- suppressWarnings(switch(family,
    logistic = stats::glm(y ~ x, data = d, family = stats::binomial(), control = ctrl),
    poisson = stats::glm(y ~ x, data = d, family = stats::poisson(), control = ctrl),
    negbin = MASS::glm.nb(y ~ x, data = d, control = ctrl)
  ))
  stopifnot(fit$converged)
  est <- coef(summary(fit))
  cf <- oracle_set_expected(cf, case$id, unname(est[, "Estimate"]), "beta")
  cf <- oracle_set_expected(cf, case$id, unname(est[, "Std. Error"]), "se")
  cf <- oracle_set_expected(cf, case$id, as.numeric(stats::logLik(fit)), "log_likelihood")
  if (family == "negbin") cf <- oracle_set_expected(cf, case$id, fit$theta, "theta")
}
oracle_save_case_file(out_path, cf)
