#!/usr/bin/env Rscript
# Reference oracle generator for `crates/math/tests/oracles/math_src_legacy_r452.json` (R28.8).
#
# Uses bundled base R `stats` only (log-space Poisson-beta series with TOMS 708
# `stats::pbeta(..., log.p = TRUE)` and `stats::dpois(..., log = TRUE)`).
#
# Usage:
#   Rscript crates/math/tests/reference/math_src_noncentral_oracles.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/math/tests/oracles/math_src_legacy_r452.json"

source("crates/testkit/reference/oracle_io.R")

logsumexp <- function(v) {
  m <- max(v)
  if (!is.finite(m)) return(m)
  m + log(sum(exp(v - m)))
}

# Lenth (1989) AS 243 log-space Poisson-beta upper tail P(T_{df, delta} > t) for t > 0, delta >= 0.
# For t > 0: P(T > t) = 0.5 * sum_{j=0}^{Inf} [p_j * I_u(df/2, j + 1/2) + q_j * I_u(df/2, j + 1)]
# where u = df / (df + t^2), p_j = exp(-delta^2/2) * (delta^2/2)^j / j!,
# q_j = (delta / sqrt(2)) * exp(-delta^2/2) * (delta^2/2)^j / Gamma(j + 3/2).
nct_sf_r <- function(t_val, df, delta, max_k = 2000L) {
  u <- df / (df + t_val * t_val)
  lam <- 0.5 * delta * delta
  k <- 0:max_k
  log_p <- stats::dpois(k, lam, log = TRUE)
  log_ib_p <- stats::pbeta(u, 0.5 * df, k + 0.5, lower.tail = TRUE, log.p = TRUE)
  log_even <- log_p + log_ib_p
  if (delta == 0) {
    return(0.5 * exp(logsumexp(log_even)))
  }
  log_q <- -lam + (k + 0.5) * log(lam) - lgamma(k + 1.5)
  log_ib_q <- stats::pbeta(u, 0.5 * df, k + 1.0, lower.tail = TRUE, log.p = TRUE)
  log_odd <- log_q + log_ib_q
  if (delta > 0) {
    0.5 * exp(logsumexp(c(log_even, log_odd)))
  } else {
    0.5 * (exp(logsumexp(log_even)) - exp(logsumexp(log_odd)))
  }
}

# Johnson, Kotz & Balakrishnan (1995) ch. 30 log-space Poisson-beta upper tail P(F_{df1, df2, lambda} > f).
ncf_sf_r <- function(f_val, df1, df2, lambda, max_k = 2000L) {
  u <- df2 / (df2 + df1 * f_val)
  k <- 0:max_k
  log_w <- stats::dpois(k, 0.5 * lambda, log = TRUE)
  log_ib <- stats::pbeta(u, 0.5 * df2, 0.5 * df1 + k, lower.tail = TRUE, log.p = TRUE)
  exp(logsumexp(log_w + log_ib))
}

cf <- oracle_load_case_file(case_path)

for (cid in c(
  "nct_sf_t1000_df10_delta1_45",
  "nct_sf_t1e5_df10_delta1_45",
  "nct_sf_t1e11_df2_delta1_5",
  "nct_sf_t1000_df10_delta2_5"
)) {
  inp <- oracle_get_inputs(cf, cid)
  val <- nct_sf_r(as.numeric(inp$t), as.numeric(inp$df), as.numeric(inp$delta))
  cf <- oracle_set_expected(cf, cid, val)
}

for (cid in c("ncf_sf_f1e12_df2_4_lam3", "ncf_sf_f1e6_df2_4_lam3")) {
  inp <- oracle_get_inputs(cf, cid)
  val <- ncf_sf_r(as.numeric(inp$f), as.numeric(inp$df1), as.numeric(inp$df2), as.numeric(inp$lambda))
  cf <- oracle_set_expected(cf, cid, val)
}

cf$generator <- "crates/math/tests/reference/math_src_noncentral_oracles.R"
cf$notes <- "Noncentral t and F deep-tail survival oracles regenerated under pinned R 4.6.1 (R28.8)."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
