#!/usr/bin/env Rscript
# Deterministic seeded R 4.6.1 reference oracle generator for `crates/math` (R28.9):
#   - `crates/math/tests/oracles/seeded_distributions.json`
#
# Uses ONLY bundled R 4.6.1 (`base`, `stats`) plus `crates/testkit/reference/oracle_io.R`
# (zero external CRAN dependencies).
#
# Usage:
#   Rscript crates/math/tests/reference/seeded_distributions.R [output_path]

args <- commandArgs(trailingOnly = TRUE)

script_file <- sub("^--file=", "", grep("^--file=", commandArgs(trailingOnly = FALSE), value = TRUE)[1L])
repo_root <- normalizePath(file.path(dirname(script_file), "..", "..", "..", ".."), mustWork = TRUE)
source(file.path(repo_root, "crates", "testkit", "reference", "oracle_io.R"))

out_path <- if (length(args) >= 1L && nzchar(args[[1L]])) {
  args[[1L]]
} else {
  file.path(repo_root, "crates", "math", "tests", "oracles", "seeded_distributions.json")
}

# Pin RNG stream for deterministic cross-run reproducibility.
suppressWarnings(RNGversion("4.6.1"))
set.seed(280901L, kind = "Mersenne-Twister", normal.kind = "Inversion", sample.kind = "Rejection")

round_sig <- function(x, digits = 6L) signif(x, digits)
log_unif <- function(n, lo, hi) round_sig(exp(stats::runif(n, log(lo), log(hi))))

mk_assertion <- function(name, expected, abs_tol, rel_tol, notes = NULL, allow_zero_compatible_tol = FALSE) {
  a <- list(
    name = name,
    expected = oracle_encode_value(expected),
    comparator = list(kind = "approx", abs_tol = abs_tol, rel_tol = rel_tol)
  )
  if (isTRUE(allow_zero_compatible_tol)) a$allow_zero_compatible_tol <- TRUE
  if (!is.null(notes)) a$notes <- notes
  a
}

mk_case <- function(id, section, inputs, assertions, notes = NULL) {
  c_obj <- list(
    id = id,
    kind = "tool",
    source = sprintf("crates/math/tests/reference/seeded_distributions.R#%s (R 4.6.1 seed=280901)", section),
    inputs = lapply(inputs, oracle_encode_value),
    settings = .oracle_empty_object()
  )
  if (!is.null(notes)) c_obj$notes <- notes
  c_obj$assertions <- assertions
  c_obj
}

cases <- list()

# ----------------------------------------------------------------------------
# 1. Standard Normal: body, moderate tails, extreme tails
# ----------------------------------------------------------------------------
{
  z <- c(
    round_sig(stats::runif(8L, -4, 4)),
    round_sig(stats::runif(6L, 5, 12)),
    -round_sig(stats::runif(4L, 5, 12)),
    round_sig(stats::runif(4L, 15, 32)),
    -round_sig(stats::runif(2L, 15, 32))
  )
  cases[[length(cases) + 1L]] <- mk_case(
    "normal_seeded_sweep", "normal_seeded_sweep",
    list(z = z),
    list(
      mk_assertion("pdf", stats::dnorm(z), 0.0, 1e-12),
      mk_assertion("ln_pdf", stats::dnorm(z, log = TRUE), 1e-13, 1e-12),
      mk_assertion("cdf", stats::pnorm(z, lower.tail = TRUE), 0.0, 1e-11),
      mk_assertion("sf", stats::pnorm(z, lower.tail = FALSE), 0.0, 1e-11),
      mk_assertion("ln_sf", stats::pnorm(z, lower.tail = FALSE, log.p = TRUE), 0.0, 1e-11),
      mk_assertion("two_sided_p", 2 * stats::pnorm(-abs(z)), 0.0, 1e-11),
      mk_assertion("ln_two_sided_p", log(2) + stats::pnorm(-abs(z), log.p = TRUE), 1e-12, 1e-11)
    ),
    notes = "Seeded normal body and extreme tail sweep (|z| up to 32)."
  )
}

# ----------------------------------------------------------------------------
# 2. Standard Normal quantiles
# ----------------------------------------------------------------------------
{
  p <- c(
    log_unif(6L, 1e-180, 1e-20),
    log_unif(6L, 1e-15, 0.05),
    round_sig(stats::runif(6L, 0.05, 0.95)),
    1 - log_unif(2L, 1e-12, 1e-3)
  )
  alpha <- c(log_unif(10L, 1e-150, 1e-6), round_sig(stats::runif(10L, 1e-5, 0.99)))
  cases[[length(cases) + 1L]] <- mk_case(
    "normal_quantiles_seeded", "normal_quantiles_seeded",
    list(p = p, alpha = alpha),
    list(
      mk_assertion("ppf", stats::qnorm(p, lower.tail = TRUE), 1e-12, 1e-11),
      mk_assertion("isf", stats::qnorm(p, lower.tail = FALSE), 1e-12, 1e-11),
      mk_assertion("two_sided_isf", stats::qnorm(alpha / 2, lower.tail = FALSE), 1e-12, 1e-11)
    )
  )
}

# ----------------------------------------------------------------------------
# 3. Student's t: near-degenerate fractional df, moderate df, large df, tails
# ----------------------------------------------------------------------------
{
  df <- c(
    log_unif(6L, 0.25, 1.5),
    log_unif(8L, 2.0, 30.0),
    log_unif(6L, 40.0, 5000.0),
    log_unif(4L, 1e4, 1e6)
  )
  t_val <- c(
    round_sig(stats::runif(6L, -10, 10)),
    round_sig(stats::runif(8L, -15, 15)),
    round_sig(stats::runif(6L, -8, 8)),
    round_sig(stats::runif(4L, -6, 6))
  )
  cases[[length(cases) + 1L]] <- mk_case(
    "student_t_seeded_sweep", "student_t_seeded_sweep",
    list(t = t_val, df = df),
    list(
      mk_assertion("pdf", stats::dt(t_val, df), 1e-14, 1e-10),
      mk_assertion("ln_pdf", stats::dt(t_val, df, log = TRUE), 1e-11, 1e-10),
      mk_assertion("cdf", stats::pt(t_val, df, lower.tail = TRUE), 1e-14, 1e-10),
      mk_assertion("sf", stats::pt(t_val, df, lower.tail = FALSE), 1e-14, 1e-10),
      mk_assertion("ln_sf", stats::pt(t_val, df, lower.tail = FALSE, log.p = TRUE), 1e-11, 1e-10),
      mk_assertion("two_sided_p", 2 * stats::pt(-abs(t_val), df), 1e-14, 1e-10)
    ),
    notes = "Seeded Student-t sweep across fractional df (0.25..1.5), moderate df, and large df (up to 1e6)."
  )
}

# ----------------------------------------------------------------------------
# 4. Student's t quantiles
# ----------------------------------------------------------------------------
{
  df <- c(log_unif(5L, 0.5, 2.0), log_unif(8L, 2.5, 40.0), log_unif(7L, 50.0, 1e5))
  p <- c(log_unif(6L, 1e-10, 0.05), round_sig(stats::runif(8L, 0.05, 0.95)), 1 - log_unif(6L, 1e-10, 0.05))
  alpha <- c(log_unif(10L, 1e-10, 0.01), round_sig(stats::runif(10L, 0.01, 0.95)))
  cases[[length(cases) + 1L]] <- mk_case(
    "student_t_quantiles_seeded", "student_t_quantiles_seeded",
    list(p = p, alpha = alpha, df = df),
    list(
      mk_assertion("ppf", stats::qt(p, df, lower.tail = TRUE), 1e-10, 1e-6, notes = "R stats::qt asymptotic precision is ~1e-7 at fractional df < 1 in extreme tails (|t| > 1e13)."),
      mk_assertion("isf", stats::qt(p, df, lower.tail = FALSE), 1e-10, 1e-6, notes = "R stats::qt asymptotic precision is ~1e-7 at fractional df < 1 in extreme tails (|t| > 1e13)."),
      mk_assertion("two_sided_isf", stats::qt(alpha / 2, df, lower.tail = FALSE), 1e-10, 1e-6, notes = "R stats::qt asymptotic precision is ~1e-7 at fractional df < 1 in extreme tails (|t| > 1e13).")
    )
  )
}

# ----------------------------------------------------------------------------
# 5. Chi-square: tiny near-degenerate df, moderate df, large df, tails
# ----------------------------------------------------------------------------
{
  df <- c(log_unif(6L, 0.05, 0.8), log_unif(10L, 1.0, 60.0), log_unif(8L, 80.0, 3000.0))
  scale_fac <- c(log_unif(6L, 0.05, 8.0), log_unif(10L, 0.1, 4.0), round_sig(stats::runif(8L, 0.6, 1.6)))
  x <- round_sig(df * scale_fac)
  cases[[length(cases) + 1L]] <- mk_case(
    "chi2_seeded_sweep", "chi2_seeded_sweep",
    list(x = x, df = df),
    list(
      mk_assertion("pdf", stats::dchisq(x, df), 0.0, 1e-10),
      mk_assertion("ln_pdf", stats::dchisq(x, df, log = TRUE), 1e-11, 1e-10),
      mk_assertion("cdf", stats::pchisq(x, df, lower.tail = TRUE), 0.0, 1e-10),
      mk_assertion("sf", stats::pchisq(x, df, lower.tail = FALSE), 0.0, 1e-10),
      mk_assertion("ln_sf", stats::pchisq(x, df, lower.tail = FALSE, log.p = TRUE), 0.0, 1e-10)
    )
  )
}

# ----------------------------------------------------------------------------
# 6. Chi-square quantiles
# ----------------------------------------------------------------------------
{
  df <- c(log_unif(6L, 0.1, 1.5), log_unif(8L, 2.0, 80.0), log_unif(6L, 100.0, 2000.0))
  p <- c(log_unif(6L, 1e-10, 0.05), round_sig(stats::runif(8L, 0.05, 0.95)), 1 - log_unif(6L, 1e-10, 0.05))
  cases[[length(cases) + 1L]] <- mk_case(
    "chi2_quantiles_seeded", "chi2_quantiles_seeded",
    list(p = p, df = df),
    list(
      mk_assertion("ppf", stats::qchisq(p, df, lower.tail = TRUE), 0.0, 1e-8),
      mk_assertion("isf", stats::qchisq(p, df, lower.tail = FALSE), 0.0, 1e-8)
    )
  )
}

# ----------------------------------------------------------------------------
# 7. F distribution: fractional, unbalanced, and large (df1, df2)
# ----------------------------------------------------------------------------
{
  df1 <- c(log_unif(6L, 0.4, 2.5), log_unif(6L, 1.0, 10.0), log_unif(6L, 50.0, 2000.0), log_unif(6L, 5.0, 300.0))
  df2 <- c(log_unif(6L, 0.4, 2.5), log_unif(6L, 50.0, 2000.0), log_unif(6L, 1.0, 10.0), log_unif(6L, 5.0, 300.0))
  x <- c(log_unif(6L, 0.05, 20.0), log_unif(6L, 0.1, 8.0), log_unif(6L, 0.1, 8.0), log_unif(6L, 0.2, 5.0))
  cases[[length(cases) + 1L]] <- mk_case(
    "f_seeded_sweep", "f_seeded_sweep",
    list(x = x, df1 = df1, df2 = df2),
    list(
      mk_assertion("pdf", stats::df(x, df1, df2), 1e-14, 1e-10),
      mk_assertion("ln_pdf", stats::df(x, df1, df2, log = TRUE), 1e-11, 1e-10),
      mk_assertion("cdf", stats::pf(x, df1, df2, lower.tail = TRUE), 1e-14, 1e-10),
      mk_assertion("sf", stats::pf(x, df1, df2, lower.tail = FALSE), 1e-14, 1e-10),
      mk_assertion("ln_sf", stats::pf(x, df1, df2, lower.tail = FALSE, log.p = TRUE), 1e-11, 1e-10)
    ),
    notes = "Seeded F sweep including fractional df, strongly unbalanced df1 << df2 and df1 >> df2, and large df."
  )
}

# ----------------------------------------------------------------------------
# 8. F distribution quantiles
# ----------------------------------------------------------------------------
{
  df1 <- c(log_unif(5L, 0.5, 3.0), log_unif(5L, 1.0, 15.0), log_unif(5L, 40.0, 1000.0), log_unif(5L, 5.0, 200.0))
  df2 <- c(log_unif(5L, 0.5, 3.0), log_unif(5L, 40.0, 1000.0), log_unif(5L, 1.0, 15.0), log_unif(5L, 5.0, 200.0))
  p <- c(log_unif(6L, 1e-9, 0.05), round_sig(stats::runif(8L, 0.05, 0.95)), 1 - log_unif(6L, 1e-9, 0.05))
  cases[[length(cases) + 1L]] <- mk_case(
    "f_quantiles_seeded", "f_quantiles_seeded",
    list(p = p, df1 = df1, df2 = df2),
    list(
      mk_assertion("ppf", stats::qf(p, df1, df2, lower.tail = TRUE), 1e-12, 1e-8),
      mk_assertion("isf", stats::qf(p, df1, df2, lower.tail = FALSE), 0.0, 1e-8)
    )
  )
}

# ----------------------------------------------------------------------------
# 9. Regularized incomplete beta (Beta CDF / SF / log-tails)
# ----------------------------------------------------------------------------
{
  a <- c(log_unif(6L, 0.05, 0.8), log_unif(6L, 0.5, 5.0), log_unif(6L, 30.0, 500.0), log_unif(6L, 2.0, 80.0))
  b <- c(log_unif(6L, 0.05, 0.8), log_unif(6L, 30.0, 500.0), log_unif(6L, 0.5, 5.0), log_unif(6L, 2.0, 80.0))
  # Pick x around the mean a/(a+b) and in both tails while avoiding 0/1 underflow of x or 1-x.
  mu <- a / (a + b)
  u_shift <- stats::runif(length(a), 0.15, 0.85)
  x <- round_sig(pmin(pmax(mu * stats::runif(length(a), 0.2, 2.5) * 0.5 + u_shift * 0.5, 1e-6), 1 - 1e-6))
  cases[[length(cases) + 1L]] <- mk_case(
    "beta_seeded_sweep", "beta_seeded_sweep",
    list(x = x, a = a, b = b),
    list(
      mk_assertion("cdf", stats::pbeta(x, a, b, lower.tail = TRUE), 0.0, 1e-10),
      mk_assertion("sf", stats::pbeta(x, a, b, lower.tail = FALSE), 0.0, 1e-10),
      mk_assertion("ln_cdf", stats::pbeta(x, a, b, lower.tail = TRUE, log.p = TRUE), 0.0, 1e-10),
      mk_assertion("ln_sf", stats::pbeta(x, a, b, lower.tail = FALSE, log.p = TRUE), 0.0, 1e-10)
    )
  )
}

# ----------------------------------------------------------------------------
# 10. Beta quantiles
# ----------------------------------------------------------------------------
{
  a <- c(log_unif(5L, 0.1, 1.0), log_unif(5L, 1.0, 10.0), log_unif(5L, 20.0, 300.0), log_unif(5L, 2.0, 60.0))
  b <- c(log_unif(5L, 0.1, 1.0), log_unif(5L, 20.0, 300.0), log_unif(5L, 1.0, 10.0), log_unif(5L, 2.0, 60.0))
  p <- c(log_unif(6L, 1e-9, 0.05), round_sig(stats::runif(8L, 0.05, 0.95)), 1 - log_unif(6L, 1e-9, 0.05))
  cases[[length(cases) + 1L]] <- mk_case(
    "beta_quantiles_seeded", "beta_quantiles_seeded",
    list(p = p, a = a, b = b),
    list(
      mk_assertion("ppf", stats::qbeta(p, a, b, lower.tail = TRUE), 0.0, 1e-8),
      mk_assertion("isf", stats::qbeta(p, a, b, lower.tail = FALSE), 0.0, 1e-8)
    )
  )
}

# ----------------------------------------------------------------------------
# 11. Regularized incomplete gamma (Gamma CDF / SF / log-tails)
# ----------------------------------------------------------------------------
{
  a <- c(log_unif(6L, 0.05, 0.8), log_unif(10L, 1.0, 80.0), log_unif(8L, 100.0, 4000.0))
  x <- round_sig(a * c(log_unif(6L, 0.05, 6.0), log_unif(10L, 0.15, 3.5), round_sig(stats::runif(8L, 0.7, 1.4))))
  cases[[length(cases) + 1L]] <- mk_case(
    "gamma_seeded_sweep", "gamma_seeded_sweep",
    list(x = x, a = a),
    list(
      mk_assertion("cdf", stats::pgamma(x, shape = a, lower.tail = TRUE), 0.0, 1e-10),
      mk_assertion("sf", stats::pgamma(x, shape = a, lower.tail = FALSE), 0.0, 1e-10),
      mk_assertion("ln_cdf", stats::pgamma(x, shape = a, lower.tail = TRUE, log.p = TRUE), 0.0, 1e-10),
      mk_assertion("ln_sf", stats::pgamma(x, shape = a, lower.tail = FALSE, log.p = TRUE), 0.0, 1e-10)
    )
  )
}

# ----------------------------------------------------------------------------
# 12. Gamma quantiles
# ----------------------------------------------------------------------------
{
  a <- c(log_unif(6L, 0.1, 1.5), log_unif(8L, 2.0, 80.0), log_unif(6L, 100.0, 3000.0))
  p <- c(log_unif(6L, 1e-10, 0.05), round_sig(stats::runif(8L, 0.05, 0.95)), 1 - log_unif(6L, 1e-10, 0.05))
  cases[[length(cases) + 1L]] <- mk_case(
    "gamma_quantiles_seeded", "gamma_quantiles_seeded",
    list(p = p, a = a),
    list(
      mk_assertion("ppf", stats::qgamma(p, shape = a, lower.tail = TRUE), 0.0, 1e-8),
      mk_assertion("isf", stats::qgamma(p, shape = a, lower.tail = FALSE), 0.0, 1e-8)
    )
  )
}

# ----------------------------------------------------------------------------
# 13. Binomial (via reg_beta_xy and ln_choose)
# ----------------------------------------------------------------------------
{
  n <- as.integer(c(
    sample(5L:30L, 8L, replace = TRUE),
    sample(50L:400L, 8L, replace = TRUE),
    sample(500L:5000L, 8L, replace = TRUE)
  ))
  p <- c(
    log_unif(4L, 1e-3, 0.05),
    round_sig(stats::runif(16L, 0.05, 0.95)),
    1 - log_unif(4L, 1e-3, 0.05)
  )
  # Ensure 0 <= k < n so both lower (n-k >= 1) and upper (k+1 <= n) beta identities are well-defined.
  k <- as.integer(pmin(pmax(round(n * p + stats::rnorm(length(n), 0, sqrt(n * p * (1 - p)))), 0L), n - 1L))
  cases[[length(cases) + 1L]] <- mk_case(
    "binomial_seeded_sweep", "binomial_seeded_sweep",
    list(k = k, n = n, p = p),
    list(
      mk_assertion("cdf", stats::pbinom(k, n, p, lower.tail = TRUE), 1e-14, 1e-10),
      mk_assertion("sf", stats::pbinom(k, n, p, lower.tail = FALSE), 1e-14, 1e-10),
      mk_assertion("ln_pmf", stats::dbinom(k, n, p, log = TRUE), 1e-11, 1e-10)
    ),
    notes = "Binomial CDF/SF via regularized incomplete beta identity and log-PMF via ln_choose."
  )
}

# ----------------------------------------------------------------------------
# 14. Poisson (via reg_gamma_q / reg_gamma_p and ln_factorial)
# ----------------------------------------------------------------------------
{
  lambda <- c(log_unif(6L, 1e-3, 0.5), log_unif(10L, 0.8, 60.0), log_unif(8L, 80.0, 2000.0))
  k <- as.integer(pmax(round(lambda + stats::rnorm(length(lambda), 0, sqrt(pmax(lambda, 0.25)))), 0L))
  cases[[length(cases) + 1L]] <- mk_case(
    "poisson_seeded_sweep", "poisson_seeded_sweep",
    list(k = k, lambda = lambda),
    list(
      mk_assertion("cdf", stats::ppois(k, lambda, lower.tail = TRUE), 1e-14, 1e-10),
      mk_assertion("sf", stats::ppois(k, lambda, lower.tail = FALSE), 1e-14, 1e-10),
      mk_assertion("ln_pmf", stats::dpois(k, lambda, log = TRUE), 1e-11, 1e-10)
    ),
    notes = "Poisson CDF/SF via regularized incomplete gamma identity and log-PMF via ln_factorial."
  )
}

# ----------------------------------------------------------------------------
# 15. Special functions: gamma, ln_gamma, digamma, ln_beta, erf/erfc/erfcx/erfc_inv
# ----------------------------------------------------------------------------
{
  x_pos <- c(log_unif(6L, 1e-4, 0.5), round_sig(stats::runif(8L, 0.5, 25.0)), log_unif(6L, 30.0, 150.0))
  b_a <- log_unif(16L, 0.05, 300.0)
  b_b <- log_unif(16L, 0.05, 300.0)
  x_erf <- c(round_sig(stats::runif(10L, -3.5, 3.5)), round_sig(stats::runif(6L, 4.0, 18.0)))
  q_erfc <- c(log_unif(8L, 1e-100, 1e-6), round_sig(stats::runif(8L, 1e-5, 1.99)))
  # R base identities for erf / erfc / erfcx / erfc_inv via pnorm / qnorm
  r_erf <- function(v) 2 * stats::pnorm(v * sqrt(2)) - 1
  r_erfc <- function(v) 2 * stats::pnorm(-v * sqrt(2))
  r_erfcx <- function(v) exp(v * v + log(2) + stats::pnorm(-v * sqrt(2), log.p = TRUE))
  r_erfc_inv <- function(q) -stats::qnorm(q / 2) / sqrt(2)

  cases[[length(cases) + 1L]] <- mk_case(
    "special_gamma_beta_erf_seeded", "special_gamma_beta_erf_seeded",
    list(x_pos = x_pos, b_a = b_a, b_b = b_b, x_erf = x_erf, q_erfc = q_erfc),
    list(
      mk_assertion("ln_gamma", base::lgamma(x_pos), 1e-12, 1e-11),
      mk_assertion("gamma", base::gamma(x_pos), 0.0, 1e-11),
      mk_assertion("digamma", base::digamma(x_pos), 1e-11, 1e-11),
      mk_assertion("ln_beta", base::lbeta(b_a, b_b), 1e-11, 1e-11),
      mk_assertion("erf", r_erf(x_erf), 1e-13, 1e-12),
      mk_assertion("erfc", r_erfc(x_erf), 0.0, 1e-11),
      mk_assertion("erfcx", r_erfcx(x_erf[x_erf >= 0]), 0.0, 1e-11),
      mk_assertion("erfc_inv", r_erfc_inv(q_erfc), 1e-12, 1e-11)
    )
  )
}

# ----------------------------------------------------------------------------
# 16. Special functions: integer-order Bessel J, Y, I, K
# ----------------------------------------------------------------------------
{
  ord <- as.integer(c(0L, 1L, 2L, 3L, 4L, 5L, sample(0L:5L, 10L, replace = TRUE)))
  x_bes <- c(log_unif(6L, 0.1, 2.0), round_sig(stats::runif(10L, 2.0, 20.0)))
  cases[[length(cases) + 1L]] <- mk_case(
    "special_bessel_seeded", "special_bessel_seeded",
    list(n = ord, x = x_bes),
    list(
      mk_assertion("bessel_j", mapply(base::besselJ, x_bes, ord), 1e-12, 1e-10),
      mk_assertion("bessel_y", mapply(base::besselY, x_bes, ord), 1e-11, 1e-10),
      mk_assertion("bessel_i", mapply(base::besselI, x_bes, ord), 1e-12, 1e-10),
      mk_assertion("bessel_k", mapply(base::besselK, x_bes, ord), 1e-12, 1e-10)
    )
  )
}

# ----------------------------------------------------------------------------
# 17. Noncentral t, chi2, F, and Studentized Range (Tukey)
# ----------------------------------------------------------------------------
{
  nct_df <- log_unif(12L, 2.0, 120.0)
  nct_ncp <- round_sig(stats::runif(12L, -6.0, 6.0))
  nct_t <- round_sig(nct_ncp + stats::runif(12L, -4.0, 4.0))

  nc2_df <- log_unif(12L, 1.0, 60.0)
  nc2_ncp <- log_unif(12L, 0.2, 40.0)
  nc2_x <- round_sig((nc2_df + nc2_ncp) * stats::runif(12L, 0.3, 2.2))

  ncf_df1 <- log_unif(12L, 1.0, 30.0)
  ncf_df2 <- log_unif(12L, 4.0, 120.0)
  ncf_ncp <- log_unif(12L, 0.2, 30.0)
  ncf_x <- round_sig(((ncf_df1 + ncf_ncp) / ncf_df1) * stats::runif(12L, 0.3, 2.5))

  tuk_k <- as.integer(sample(2L:12L, 12L, replace = TRUE))
  tuk_df <- c(log_unif(6L, 5.0, 30.0), log_unif(6L, 35.0, 200.0))
  tuk_q <- round_sig(stats::runif(12L, 1.5, 6.5))
  tuk_alpha <- round_sig(c(0.01, 0.05, 0.1, stats::runif(9L, 0.005, 0.25)))

  cases[[length(cases) + 1L]] <- mk_case(
    "noncentral_and_tukey_seeded", "noncentral_and_tukey_seeded",
    list(
      nct_t = nct_t, nct_df = nct_df, nct_ncp = nct_ncp,
      nc2_x = nc2_x, nc2_df = nc2_df, nc2_ncp = nc2_ncp,
      ncf_x = ncf_x, ncf_df1 = ncf_df1, ncf_df2 = ncf_df2, ncf_ncp = ncf_ncp,
      tuk_q = tuk_q, tuk_k = tuk_k, tuk_df = tuk_df, tuk_alpha = tuk_alpha
    ),
    list(
      mk_assertion("nct_cdf", mapply(function(t, d, n) stats::pt(t, df = d, ncp = n, lower.tail = TRUE), nct_t, nct_df, nct_ncp), 1e-10, 1e-8),
      mk_assertion("nct_sf", mapply(function(t, d, n) stats::pt(t, df = d, ncp = n, lower.tail = FALSE), nct_t, nct_df, nct_ncp), 1e-10, 1e-8),
      mk_assertion("ncchi2_cdf", mapply(function(x, d, n) stats::pchisq(x, df = d, ncp = n, lower.tail = TRUE), nc2_x, nc2_df, nc2_ncp), 1e-10, 1e-8),
      mk_assertion("ncchi2_sf", mapply(function(x, d, n) stats::pchisq(x, df = d, ncp = n, lower.tail = FALSE), nc2_x, nc2_df, nc2_ncp), 1e-10, 1e-8),
      mk_assertion("ncf_cdf", mapply(function(x, d1, d2, n) stats::pf(x, df1 = d1, df2 = d2, ncp = n, lower.tail = TRUE), ncf_x, ncf_df1, ncf_df2, ncf_ncp), 1e-9, 1e-7, notes = "R stats::pf(..., ncp=...) noncentral F series precision ~1e-8."),
      mk_assertion("ncf_sf", mapply(function(x, d1, d2, n) stats::pf(x, df1 = d1, df2 = d2, ncp = n, lower.tail = FALSE), ncf_x, ncf_df1, ncf_df2, ncf_ncp), 1e-9, 1e-7, notes = "R stats::pf(..., ncp=...) noncentral F series precision ~1e-8."),
      mk_assertion("tukey_cdf", mapply(function(q, k, d) stats::ptukey(q, nmeans = k, df = d, lower.tail = TRUE), tuk_q, tuk_k, tuk_df), 1e-6, 1e-5),
      mk_assertion("tukey_sf", mapply(function(q, k, d) stats::ptukey(q, nmeans = k, df = d, lower.tail = FALSE), tuk_q, tuk_k, tuk_df), 1e-6, 1e-5),
      mk_assertion("tukey_isf", mapply(function(a, k, d) stats::qtukey(1 - a, nmeans = k, df = d), tuk_alpha, tuk_k, tuk_df), 1e-5, 1e-5)
    ),
    notes = "Seeded noncentral t/chi2/F and Tukey studentized range sweeps; Tukey tolerance reflects AS 190 quadrature precision in R ptukey/qtukey."
  )
}

cf <- list(
  schema_version = 1L,
  generator = "crates/math/tests/reference/seeded_distributions.R",
  versions = .oracle_empty_object(),
  notes = "Deterministic seeded R 4.6.1 distribution and special-function sweeps (R28.9, seed=280901).",
  cases = cases
)
cf <- oracle_record_versions(cf)
oracle_save_case_file(out_path, cf)
cat(sprintf("Wrote %d cases to %s\n", length(cases), out_path))
