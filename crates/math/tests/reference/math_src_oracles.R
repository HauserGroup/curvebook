#!/usr/bin/env Rscript
# Independent R 4.6.1 reference generator for `crates/math/tests/oracles/math_src_oracles.json`
# (R28.7 Slice 1b: `crates/math/src/` tool oracles).
#
# Usage:
#   Rscript crates/math/tests/reference/math_src_oracles.R [path/to/math_src_oracles.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/math/tests/oracles/math_src_oracles.json"

source("crates/testkit/reference/oracle_io.R")
cf <- oracle_load_case_file(case_path)

# Gaussian range survival function 1 - H_k(w) for k i.i.d. N(0, 1) variates.
gaussian_range_sf <- function(w, k) {
  if (w <= 0) return(1.0)
  # H_k(w) = k * int_{-Inf}^{Inf} phi(z) * (Phi(z + w) - Phi(z))^(k - 1) dz
  integrand <- function(z) {
    p_hi <- pnorm(z + w)
    p_lo <- pnorm(z)
    span <- pmax(p_hi - p_lo, 0.0)
    k * dnorm(z) * (span^(k - 1L))
  }
  cdf <- integrate(integrand, lower = -10.0 - w, upper = 10.0, rel.tol = 1e-12, abs.tol = 1e-14, subdivisions = 400L)$value
  max(0.0, 1.0 - cdf)
}

# §studentized_range_ln_sf: direct 2D chi-scale quadrature for finite-df ln SF(q, k, df)
{
  inp <- oracle_get_inputs(cf, "studentized_range_ln_sf_q60_k50_df5")
  q <- as.numeric(inp$q)
  k <- as.integer(inp$k)
  df <- as.numeric(inp$df)
  half_df <- 0.5 * df
  ln_c <- log(2.0) + half_df * log(half_df) - lgamma(half_df)
  sf_val <- integrate(
    function(u) {
      vapply(u, function(ui) {
        if (ui <= 0) return(0.0)
        dens <- exp(ln_c + (df - 1.0) * log(ui) - half_df * ui * ui)
        dens * gaussian_range_sf(q * ui, k)
      }, numeric(1L))
    },
    lower = 0.0,
    upper = 2.0,
    rel.tol = 1e-10,
    abs.tol = 1e-14,
    subdivisions = 400L
  )$value
  cf <- oracle_set_expected(cf, "studentized_range_ln_sf_q60_k50_df5", log(sf_val))
}

# §studentized_range_ln_sf: finite-df deep-tail asymptotic moment integral for ln SF(1e80, 50, 5)
{
  inp <- oracle_get_inputs(cf, "studentized_range_ln_sf_q1e80_k50_df5")
  q <- as.numeric(inp$q)
  k <- as.integer(inp$k)
  df <- as.numeric(inp$df)
  half_df <- 0.5 * df
  ln_c <- log(2.0) + half_df * log(half_df) - lgamma(half_df)
  moment <- integrate(
    function(w) {
      vapply(w, function(wi) {
        if (wi <= 0) return(0.0)
        (wi^(df - 1.0)) * gaussian_range_sf(wi, k)
      }, numeric(1L))
    },
    lower = 0.0,
    upper = 16.0,
    rel.tol = 1e-10,
    abs.tol = 1e-14,
    subdivisions = 400L
  )$value
  ln_sf_asymp <- -df * log(q) + ln_c + log(moment)
  cf <- oracle_set_expected(cf, "studentized_range_ln_sf_q1e80_k50_df5", ln_sf_asymp)
}

# §studentized_range_ln_sf: Gaussian range extreme-tail asymptote (df = Inf)
{
  inp <- oracle_get_inputs(cf, "studentized_range_ln_sf_q60_k50_dfinf")
  q <- as.numeric(inp$q)
  k <- as.numeric(inp$k)
  ln_sf_inf <- log(k * (k - 1.0)) + pnorm(q / sqrt(2.0), lower.tail = FALSE, log.p = TRUE)
  cf <- oracle_set_expected(cf, "studentized_range_ln_sf_q60_k50_dfinf", ln_sf_inf)
}

# §norm_ppf: stats::qnorm(0.975)
{
  inp <- oracle_get_inputs(cf, "norm_ppf_0_975")
  cf <- oracle_set_expected(cf, "norm_ppf_0_975", stats::qnorm(as.numeric(inp$p)))
}

# §rng_poisson_and_normal: stats::dpois(5:15, lambda = 10) and stats::pnorm(c(-2, -1, 0, 1, 2))
{
  inp <- oracle_get_inputs(cf, "rng_poisson_and_normal_r")
  ks <- oracle_as_num_vec(inp$poisson_ks)
  lambda <- as.numeric(inp$lambda)
  zs <- oracle_as_num_vec(inp$normal_zs)
  cf <- oracle_set_expected(cf, "rng_poisson_and_normal_r", stats::dpois(ks, lambda = lambda), "poisson_pmf")
  cf <- oracle_set_expected(cf, "rng_poisson_and_normal_r", stats::pnorm(zs), "normal_cdf")
}

cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated R tool cases in %s (R %s)\n", case_path, cf$versions[["R"]]))
