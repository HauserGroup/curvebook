#!/usr/bin/env Rscript
# Reference oracle generator for `crates/fit/tests/oracles/dsl_builtins_r452.json` (R28.8).
#
# Uses bundled base R `stats` only (no external CRAN packages).
#
# Usage:
#   Rscript crates/fit/tests/reference/r18_4_dsl_builtins.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/fit/tests/oracles/dsl_builtins_r452.json"

source("crates/testkit/reference/oracle_io.R")

# Log-space Laplace integral for confluent hypergeometric U(a, b, x), a > 0, x > 0:
#   U(a, b, x) = (1 / Gamma(a)) * int_0^Inf exp(-x*t) * t^(a-1) * (1+t)^(b-a-1) dt
confluent_u_r <- function(a, b, x) {
  # Peak of log integrand occurs near t0 where (a-1)/t + (b-a-1)/(1+t) = x
  log_f <- function(t) {
    -x * t + (a - 1) * log(t) + (b - a - 1) * log1p(t) - lgamma(a)
  }
  # Change of variable u = log(t), t = exp(u), dt = exp(u) du => peak is smooth bell curve
  log_g <- function(u) {
    t <- exp(u)
    -x * t + a * u + (b - a - 1) * log1p(t) - lgamma(a)
  }
  u_grid <- seq(-10, 10, length.out = 2001L)
  m_u <- max(log_g(u_grid))
  val <- stats::integrate(
    function(u) exp(log_g(u) - m_u),
    lower = -30, upper = 15,
    rel.tol = 1e-13, abs.tol = 0, subdivisions = 1000L
  )$value
  exp(m_u + log(val))
}

cf <- oracle_load_case_file(case_path)

# 1. incomplete_beta_and_gamma
{
  cid <- "incomplete_beta_and_gamma"
  vals <- list(
    "Y = ibeta(2.5, 3.5, 0.4)" = stats::pbeta(0.4, 2.5, 3.5),
    "Y = ibeta(0.5, 0.5, 0.25)" = stats::pbeta(0.25, 0.5, 0.5),
    "Y = ibeta(12.0, 8.0, 0.72)" = stats::pbeta(0.72, 12.0, 8.0),
    "Y = igamma(2.5, 1.8)" = stats::pgamma(1.8, shape = 2.5, rate = 1.0),
    "Y = igammac(2.5, 1.8)" = stats::pgamma(1.8, shape = 2.5, rate = 1.0, lower.tail = FALSE),
    "Y = igamma(10.0, 15.0)" = stats::pgamma(15.0, shape = 10.0, rate = 1.0),
    "Y = igammac(10.0, 15.0)" = stats::pgamma(15.0, shape = 10.0, rate = 1.0, lower.tail = FALSE)
  )
  for (nm in names(vals)) cf <- oracle_set_expected(cf, cid, vals[[nm]], nm)
}

# 2. normal_t_f_chi2_binomial
{
  cid <- "normal_t_f_chi2_binomial"
  vals <- list(
    "Y = zdist(-1.96)" = stats::pnorm(-1.96),
    "Y = zdist(2.5)" = stats::pnorm(2.5),
    "Y = normcdf(2.5)" = stats::pnorm(2.5),
    "Y = zinv(0.975)" = stats::qnorm(0.975),
    "Y = norminv(0.975)" = stats::qnorm(0.975),
    "Y = zinv(1e-6)" = stats::qnorm(1e-6),
    "Y = zpdf(1.5)" = stats::dnorm(1.5),
    "Y = normdist(115, 100, 15)" = stats::pnorm(115, mean = 100, sd = 15),
    "Y = norminv(0.9, 100, 15)" = stats::qnorm(0.9, mean = 100, sd = 15),
    "Y = normpdf(115, 100, 15)" = stats::dnorm(115, mean = 100, sd = 15),
    "Y = tdist(2.22813885, 10)" = stats::pt(2.22813885, df = 10, lower.tail = FALSE),
    "Y = tdist(-1.5, 7.5)" = stats::pt(-1.5, df = 7.5, lower.tail = FALSE),
    "Y = tinv(0.05, 10)" = stats::qt(1 - 0.05 / 2, df = 10),
    "Y = tinv(0.01, 25)" = stats::qt(1 - 0.01 / 2, df = 25),
    "Y = tpdf(1.25, 8)" = stats::dt(1.25, df = 8),
    "Y = fdist(3.5, 4, 20)" = stats::pf(3.5, df1 = 4, df2 = 20, lower.tail = FALSE),
    "Y = finv(0.05, 4, 20)" = stats::qf(0.05, df1 = 4, df2 = 20, lower.tail = FALSE),
    "Y = finv(0.01, 2, 15)" = stats::qf(0.01, df1 = 2, df2 = 15, lower.tail = FALSE),
    "Y = fpdf(2.4, 5, 12)" = stats::df(2.4, df1 = 5, df2 = 12),
    "Y = chidist(9.487729, 4)" = stats::pchisq(9.487729, df = 4, lower.tail = FALSE),
    "Y = chisqc(9.487729, 4)" = stats::pchisq(9.487729, df = 4, lower.tail = TRUE),
    "Y = chiinv(0.05, 4)" = stats::qchisq(0.05, df = 4, lower.tail = FALSE),
    "Y = chiinv(0.01, 12)" = stats::qchisq(0.01, df = 12, lower.tail = FALSE),
    "Y = binomial(3, 10, 0.25)" = stats::pbinom(2, size = 10, prob = 0.25, lower.tail = FALSE),
    "Y = binomial(2.3, 10, 0.25)" = stats::pbinom(2, size = 10, prob = 0.25, lower.tail = FALSE),
    "Y = binomial(15, 25, 0.4)" = stats::pbinom(14, size = 25, prob = 0.4, lower.tail = FALSE),
    "Y = binomial(0, 10, 0.3)" = 1.0,
    "Y = binomial(11, 10, 0.3)" = 0.0
  )
  for (nm in names(vals)) cf <- oracle_set_expected(cf, cid, vals[[nm]], nm)
}

# 3. helpers_bessel_and_aliases
{
  cid <- "helpers_bessel_and_aliases"
  vals <- list(
    "Y = fact(0)" = factorial(0),
    "Y = fact(12)" = factorial(12),
    "Y = fact(100)" = factorial(100),
    "Y = logit(0.2)" = stats::qlogis(0.2),
    "Y = logit(0.999)" = stats::qlogis(0.999),
    "Y = probit(0.5)" = 5.0 + stats::qnorm(0.5),
    "Y = probit(0.975)" = 5.0 + stats::qnorm(0.975),
    "Y = probit(0.1)" = 5.0 + stats::qnorm(0.1),
    "Y = perc(37.5)" = 0.375,
    "Y = deg(PI / 2)" = 90.0,
    "Y = rad(180)" = pi,
    "Y = sqr(-3.5)" = (-3.5)^2,
    "Y = int(-3.9)" = trunc(-3.9),
    "Y = int(3.9)" = trunc(3.9),
    "Y = sgn(-4.2)" = sign(-4.2),
    "Y = mod(17.5, 5)" = 17.5 %% 5,
    "Y = besseli(0, 2.5)" = besselI(2.5, 0),
    "Y = besseli(1, 2.5)" = besselI(2.5, 1),
    "Y = besseli(3, 2.5)" = besselI(2.5, 3),
    "Y = besseli(-3, 2.5)" = besselI(2.5, 3),
    "Y = besseli(3, -2.5)" = -besselI(2.5, 3),
    "Y = besseli(4, -2.5)" = besselI(2.5, 4),
    "Y = besseli(5, 30.0)" = besselI(30.0, 5),
    "Y = besseli(10, 40.0)" = besselI(40.0, 10),
    "Y = besseli(0, 0)" = 1.0,
    "Y = besseli(3, 0)" = 0.0,
    "Y = besselk(0, 1.5)" = besselK(1.5, 0),
    "Y = besselk(1, 1.5)" = besselK(1.5, 1),
    "Y = besselk(3, 1.5)" = besselK(1.5, 3),
    "Y = besselk(-3, 1.5)" = besselK(1.5, 3),
    "Y = besselk(5, 4.0)" = besselK(4.0, 5)
  )
  for (nm in names(vals)) cf <- oracle_set_expected(cf, cid, vals[[nm]], nm)
}

# 4. noisy_cumulative_normal_fit
{
  cid <- "noisy_cumulative_normal_fit"
  xn <- seq(0, 12, by = 0.5)
  en <- 0.7 * sin(seq_along(xn) * 1.7)
  yn <- 10 + 80 * stats::pnorm(xn, mean = 5.0, sd = 1.5) + en
  fn <- stats::nls(yn ~ Bottom + (Top - Bottom) * stats::pnorm(xn, mean = Mu, sd = Sigma),
                   start = list(Bottom = 10, Top = 90, Mu = 5.0, Sigma = 1.5))
  sn <- summary(fn)$coefficients
  cf <- oracle_set_expected(cf, cid, sum(stats::residuals(fn)^2), "rss")
  for (nm in c("Bottom", "Top", "Mu", "Sigma")) {
    cf <- oracle_set_expected(cf, cid, sn[nm, 1L], paste0("param.", nm, ".est"))
    cf <- oracle_set_expected(cf, cid, sn[nm, 2L], paste0("param.", nm, ".se"))
  }
}

# 5. besselk_high_order_and_large_x
{
  cid <- "besselk_high_order_and_large_x"
  vals <- list(
    "Y = besselk(21, 1.5)" = besselK(1.5, 21),
    "Y = besselk(21, 30)" = besselK(30, 21),
    "Y = besselk(60, 30)" = besselK(30, 60),
    "Y = besselk(25, 10)" = besselK(10, 25),
    "Y = besselk(50, 700)" = besselK(700, 50),
    "Y = besselk0(700)" = besselK(700, 0),
    "Y = besselk1(700)" = besselK(700, 1),
    "Y = besselk(0, 705)" = besselK(705, 0),
    "Y = besselk(1, 705)" = besselK(705, 1)
  )
  for (nm in names(vals)) cf <- oracle_set_expected(cf, cid, vals[[nm]], nm)
}

# 6. confluent_u_laplace_quadrature
{
  cid <- "confluent_u_laplace_quadrature"
  vals <- list(
    "Y = confluent_u(40, 1, 3)" = confluent_u_r(40, 1, 3),
    "Y = confluent_u(40, 2, 3)" = confluent_u_r(40, 2, 3),
    "Y = confluent_u(40, 0, 3)" = confluent_u_r(40, 0, 3),
    "Y = confluent_u(30, 1, 4)" = confluent_u_r(30, 1, 4),
    "Y = confluent_u(30, 1, 3)" = confluent_u_r(30, 1, 3),
    "Y = confluent_u(50, 5, 2)" = confluent_u_r(50, 5, 2),
    "Y = confluent_u(25, 1, 3)" = confluent_u_r(25, 1, 3),
    "Y = confluent_u(30, 2, 2)" = confluent_u_r(30, 2, 2),
    "Y = confluent_u(40, 1, 1)" = confluent_u_r(40, 1, 1),
    "Y = confluent_u(20, 1, 2)" = confluent_u_r(20, 1, 2),
    "Y = confluent_u(20, 3, 1.5)" = confluent_u_r(20, 3, 1.5),
    "Y = confluent_u(25, -1, 2)" = confluent_u_r(25, -1, 2)
  )
  for (nm in names(vals)) cf <- oracle_set_expected(cf, cid, vals[[nm]], nm)
}

cf$generator <- "crates/fit/tests/reference/r18_4_dsl_builtins.R"
cf$notes <- "DSL built-in special-function, distribution, Bessel, confluent-U, and noisy cumulative-normal fit oracles regenerated under pinned R 4.6.1 (R28.8)."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
