#!/usr/bin/env Rscript
# Reference oracle generator for `crates/math/tests/oracles/core_distributions_legacy_r452.json` (R28.8).
#
# Uses bundled base R (`base`, `stats`) + bundled `MASS::ginv` only (no external CRAN packages).
# Updates all 47 `tool` cases, leaving the 6 `exact` and 1 `published` cases untouched.
#
# Usage:
#   Rscript crates/math/tests/reference/core_distributions_legacy_oracles.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/math/tests/oracles/core_distributions_legacy_r452.json"

source("crates/testkit/reference/oracle_io.R")

# Exact 1D Dunnett (1955) integral via Gauss-Kronrod quadrature (stats::integrate)
dunnett_cdf_inf <- function(q, loadings, two_sided = FALSE) {
  integrand <- function(z) {
    vapply(z, function(zi) {
      s <- sqrt(1 - loadings^2)
      if (two_sided) {
        prod(stats::pnorm((q - loadings * zi) / s) - stats::pnorm((-q - loadings * zi) / s)) * stats::dnorm(zi)
      } else {
        prod(stats::pnorm((q - loadings * zi) / s)) * stats::dnorm(zi)
      }
    }, numeric(1L))
  }
  stats::integrate(integrand, -10, 10, rel.tol = 1e-12, abs.tol = 1e-14, subdivisions = 400L)$value
}

dunnett_cdf_df <- function(q, loadings, df, two_sided = FALSE) {
  half_df <- 0.5 * df
  ln_c <- log(2) + half_df * log(half_df) - lgamma(half_df)
  integrand <- function(u) {
    vapply(u, function(ui) {
      if (ui <= 0) return(0.0)
      dens <- exp(ln_c + (df - 1) * log(ui) - half_df * ui * ui)
      dens * dunnett_cdf_inf(q * ui, loadings, two_sided = two_sided)
    }, numeric(1L))
  }
  stats::integrate(integrand, 0, Inf, rel.tol = 1e-10, abs.tol = 1e-13, subdivisions = 400L)$value
}

cf <- oracle_load_case_file(case_path)

for (i in seq_along(cf$cases)) {
  c_obj <- cf$cases[[i]]
  if (!identical(c_obj$kind, "tool")) next
  cid <- c_obj$id
  inp <- c_obj$inputs

  if (startsWith(cid, "norm_z_")) {
    z <- as.numeric(inp$z)
    cf <- oracle_set_expected(cf, cid, stats::dnorm(z), "pdf")
    cf <- oracle_set_expected(cf, cid, stats::dnorm(z, log = TRUE), "ln_pdf")
    cf <- oracle_set_expected(cf, cid, log(2) + stats::pnorm(-abs(z), log.p = TRUE), "ln_two_sided_p")
  } else if (startsWith(cid, "norm_ppf_")) {
    cf <- oracle_set_expected(cf, cid, stats::qnorm(as.numeric(inp$p)))
  } else if (startsWith(cid, "student_t_")) {
    t_val <- as.numeric(inp$t); df <- as.numeric(inp$df)
    cf <- oracle_set_expected(cf, cid, stats::dt(t_val, df), "pdf")
    cf <- oracle_set_expected(cf, cid, stats::pt(t_val, df), "cdf")
  } else if (startsWith(cid, "chi2_")) {
    x <- as.numeric(inp$x); df <- as.numeric(inp$df)
    cf <- oracle_set_expected(cf, cid, stats::dchisq(x, df), "pdf")
    cf <- oracle_set_expected(cf, cid, stats::dchisq(x, df, log = TRUE), "ln_pdf")
  } else if (startsWith(cid, "qtukey_")) {
    cf <- oracle_set_expected(cf, cid, stats::qtukey(as.numeric(inp$p), as.numeric(inp$k), as.numeric(inp$df)))
  } else if (identical(cid, "ptukey_sf_batch_k4_df15")) {
    qs <- oracle_as_num_vec(inp$qs)
    k <- as.numeric(inp$k); df <- as.numeric(inp$df)
    sfs <- stats::ptukey(qs, k, df, lower.tail = FALSE)
    cf <- oracle_set_expected(cf, cid, sfs, "sf_batch")
    cf <- oracle_set_expected(cf, cid, sfs, "max_sf_batch")
  } else if (identical(cid, "max_isf_r1_c3_df12")) {
    cf <- oracle_set_expected(cf, cid, stats::qtukey(1 - as.numeric(inp$alpha), as.numeric(inp$c), as.numeric(inp$df)))
  } else if (identical(cid, "dunnett_loadings_df20_and_inf")) {
    ld <- oracle_as_num_vec(inp$loadings)
    df <- as.numeric(inp$df)
    alpha <- as.numeric(inp$alpha)
    p_df20 <- 1 - dunnett_cdf_df(as.numeric(inp$q_df20), ld, df, two_sided = FALSE)
    p_inf <- 1 - dunnett_cdf_inf(as.numeric(inp$q_inf), ld, two_sided = FALSE)
    c1 <- stats::uniroot(function(q) (1 - dunnett_cdf_df(q, ld, df, FALSE)) - alpha, c(0.5, 6), tol = 1e-12)$root
    c2 <- stats::uniroot(function(q) (1 - dunnett_cdf_df(q, ld, df, TRUE)) - alpha, c(0.5, 6), tol = 1e-12)$root
    cf <- oracle_set_expected(cf, cid, p_df20, "dunnett_1s_p_df20")
    cf <- oracle_set_expected(cf, cid, p_inf, "dunnett_1s_p_inf")
    cf <- oracle_set_expected(cf, cid, c1, "dunnett_1s_crit_df20")
    cf <- oracle_set_expected(cf, cid, c2, "dunnett_2s_crit_df20")
  } else if (startsWith(cid, "gamma_digamma_")) {
    x <- as.numeric(inp$x)
    cf <- oracle_set_expected(cf, cid, lgamma(x), "lgamma")
    cf <- oracle_set_expected(cf, cid, digamma(x), "digamma")
  } else if (startsWith(cid, "ibeta_")) {
    cf <- oracle_set_expected(cf, cid, stats::pbeta(as.numeric(inp$x), as.numeric(inp$a), as.numeric(inp$b)))
  } else if (startsWith(cid, "igamma_")) {
    a <- as.numeric(inp$a); x <- as.numeric(inp$x)
    cf <- oracle_set_expected(cf, cid, stats::pgamma(x, a, lower.tail = TRUE), "lower")
    cf <- oracle_set_expected(cf, cid, stats::pgamma(x, a, lower.tail = FALSE), "upper")
  } else if (identical(cid, "quantiles_type6_type7")) {
    x <- oracle_as_num_vec(inp$x); ps <- oracle_as_num_vec(inp$ps)
    cf <- oracle_set_expected(cf, cid, unname(stats::quantile(x, ps, type = 6)), "q6")
    cf <- oracle_set_expected(cf, cid, unname(stats::quantile(x, ps, type = 7)), "q7")
  } else if (identical(cid, "shapiro_wilk_near_normal")) {
    sw <- stats::shapiro.test(oracle_as_num_vec(inp$x))
    cf <- oracle_set_expected(cf, cid, unname(sw$statistic), "W")
    cf <- oracle_set_expected(cf, cid, unname(sw$p.value), "p_value")
  } else if (identical(cid, "average_ranks_ties")) {
    cf <- oracle_set_expected(cf, cid, rank(oracle_as_num_vec(inp$x), ties.method = "average"))
  } else if (identical(cid, "stiff_shifted_variance")) {
    x <- oracle_as_num_vec(inp$x)
    n <- length(x)
    v_s <- stats::var(x)
    cf <- oracle_set_expected(cf, cid, v_s, "sample_variance")
    cf <- oracle_set_expected(cf, cid, v_s * (n - 1) / n, "population_variance")
    cf <- oracle_set_expected(cf, cid, v_s * (n - 1), "centered_ss")
  } else if (identical(cid, "linalg_spd_3x3")) {
    a <- oracle_as_num_matrix(inp$a)
    cf <- oracle_set_expected(cf, cid, as.numeric(determinant(a, logarithm = TRUE)$modulus), "ln_det")
    cf <- oracle_set_expected(cf, cid, t(chol(a)), "chol_l")
    cf <- oracle_set_expected(cf, cid, solve(a), "inverse")
    cf <- oracle_set_expected(cf, cid, eigen(a, symmetric = TRUE, only.values = TRUE)$values, "eigenvalues_desc")
  } else if (identical(cid, "linalg_design_5x2")) {
    x <- oracle_as_num_matrix(inp$x)
    y <- oracle_as_num_vec(inp$y)
    xtx_inv <- solve(crossprod(x))
    beta <- as.numeric(xtx_inv %*% crossprod(x, y))
    sv <- svd(x)$d
    pinv_ata <- MASS::ginv(crossprod(x))
    cf <- oracle_set_expected(cf, cid, xtx_inv, "xtx_inverse")
    cf <- oracle_set_expected(cf, cid, beta, "solve_basic")
    cf <- oracle_set_expected(cf, cid, max(sv) / min(sv), "svd_condition_number")
    cf <- oracle_set_expected(cf, cid, pinv_ata, "svd_ata_pseudoinverse")
  } else {
    stop(sprintf("Unhandled tool case id: %s", cid), call. = FALSE)
  }
}

cf$generator <- "crates/math/tests/reference/core_distributions_legacy_oracles.R"
cf$notes <- "Core math distribution, special-function, quantile, and linear-algebra oracles regenerated under pinned R 4.6.1 (R28.8), preserving exact and published cases verbatim."
cf <- oracle_record_versions(cf, packages = c("MASS"))
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
