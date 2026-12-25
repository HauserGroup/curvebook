# Independent R 4.6.1 D1 oracle generator for `crates/stats/tests/oracles/formula_interaction_coding.json`:
# model rank and maximized log-likelihood for formulas whose interactions lack a main effect.
#
# Both quantities are invariant to contrast coding. R builds an over-complete design and drops aliased
# columns by pivoted QR (`glm`) or Cholesky (`coxph`), which is unrelated to CurveBook's coding rule.
#
# Run:
#   Rscript crates/stats/tests/reference/formula_interaction_coding.R [path/to/case_file.json]

source("crates/testkit/reference/oracle_io.R")
suppressPackageStartupMessages(library(survival))

args <- commandArgs(trailingOnly = TRUE)
out_path <- if (length(args) >= 1L) args[[1L]] else "crates/stats/tests/oracles/formula_interaction_coding.json"
cf <- oracle_load_case_file(out_path)
cf <- oracle_record_versions(cf, packages = c("stats", "survival"))

shared <- oracle_get_inputs(cf, "logistic_g_x__h_x")
d <- data.frame(
  g = factor(unlist(shared$g)), h = factor(unlist(shared$h)), k = factor(unlist(shared$k)),
  x = oracle_as_num_vec(shared$x),
  y_binary = oracle_as_num_vec(shared$y_binary), y_count = oracle_as_num_vec(shared$y_count),
  time = oracle_as_num_vec(shared$time), status = oracle_as_num_vec(shared$status)
)
ctrl <- stats::glm.control(epsilon = 1e-12, maxit = 100)

for (case in cf$cases) {
  rhs <- oracle_get_inputs(cf, case$id)$formula
  family <- oracle_get_settings(cf, case$id)$family
  if (family == "cox") {
    fit <- suppressWarnings(coxph(
      as.formula(paste("Surv(time, status) ~", rhs)), data = d, ties = "efron",
      control = coxph.control(eps = 1e-12, iter.max = 100)
    ))
    rank <- sum(!is.na(coef(fit)))
    ll <- fit$loglik[[2L]]
  } else {
    y <- if (family == "logistic") "y_binary" else "y_count"
    fam <- if (family == "logistic") stats::binomial() else stats::poisson()
    fit <- stats::glm(as.formula(paste(y, "~", rhs)), data = d, family = fam, control = ctrl)
    rank <- fit$rank
    ll <- as.numeric(stats::logLik(fit))
  }
  cf <- oracle_set_expected(cf, case$id, rank, "rank")
  cf <- oracle_set_expected(cf, case$id, ll, "log_likelihood")
}
oracle_save_case_file(out_path, cf)
