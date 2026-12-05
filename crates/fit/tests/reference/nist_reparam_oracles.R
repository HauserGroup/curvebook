#!/usr/bin/env Rscript
# Reference generator for `crates/fit/tests/oracles/nist_reparam_builtins.json` (R28.8).
#
# Uses bundled base R `stats` only (no external CRAN packages).
# Reads certified NIST StRD NLS datasets from `corpus/nist-strd` and updates
# covariance-coupled SE oracles in `nist_reparam_builtins.json`.
#
# Usage:
#   Rscript crates/fit/tests/reference/nist_reparam_oracles.R [corpus_root] [case_file_path]

args <- commandArgs(trailingOnly = TRUE)
root <- if (length(args) >= 1L) args[[1L]] else "corpus/nist-strd"
case_path <- if (length(args) >= 2L) args[[2L]] else "crates/fit/tests/oracles/nist_reparam_builtins.json"

source("crates/testkit/reference/oracle_io.R")

read_nls <- function(name) {
  path <- file.path(root, "nls", paste0(name, ".dat"))
  lines <- readLines(path)
  i <- tail(grep("^Data: +y", lines), 1L)
  d <- utils::read.table(text = lines[(i + 1L):length(lines)], col.names = c("y", "x"))
  cl <- grep("^ +b[0-9]+ += ", lines, value = TRUE)
  cert <- t(sapply(strsplit(trimws(sub("^ +b[0-9]+ += ", "", cl)), " +"), function(v) as.numeric(tail(v, 2L))))
  rss <- as.numeric(sub(".*: *", "", grep("Residual Sum of Squares", lines, value = TRUE)))
  list(d = d, est = cert[, 1L], se = cert[, 2L], rss = rss)
}

run_nls <- function(...) {
  r <- try(stats::nls(...), silent = TRUE)
  if (inherits(r, "try-error")) stats::nls(..., algorithm = "port") else r
}

ctl <- stats::nls.control(maxiter = 2000L, tol = 1e-8, minFactor = 1e-12, scaleOffset = 1)
cf <- oracle_load_case_file(case_path)

# 1. Eckerle4 -> gaussian Amplitude SE
{
  m <- read_nls("Eckerle4")
  f <- run_nls(y ~ Amplitude * exp(-0.5 * ((x - Mean) / SD)^2), m$d,
               start = list(Amplitude = 0.3, Mean = 451, SD = 5), control = ctl)
  co <- summary(f)$coefficients
  cf <- oracle_set_expected(cf, "eckerle4_gaussian_amplitude_se", co["Amplitude", "Std. Error"])
}

# 2. Rat42 -> logistic_growth Y0 SE, 4PL LogEC50 SE, boltzmann_sigmoid V50 SE
{
  m <- read_nls("Rat42"); b <- m$est
  f_lg <- run_nls(y ~ YM * Y0 / ((YM - Y0) * exp(-K * x) + Y0), m$d,
                  start = as.list(1.05 * c(YM = b[1], Y0 = b[1] / (1 + exp(b[2])), K = b[3])), control = ctl)
  cf <- oracle_set_expected(cf, "rat42_logistic_growth_y0_se", summary(f_lg)$coefficients["Y0", "Std. Error"])

  f_4pl <- run_nls(y ~ Top / (1 + 10^((LogEC50 - x) * HillSlope)), m$d,
                   start = as.list(1.05 * c(Top = b[1], LogEC50 = b[2] / b[3], HillSlope = b[3] / log(10))), control = ctl)
  cf <- oracle_set_expected(cf, "rat42_4pl_log_ec50_se", summary(f_4pl)$coefficients["LogEC50", "Std. Error"])

  f_boltz <- run_nls(y ~ Top / (1 + exp((V50 - x) / Slope)), m$d,
                     start = as.list(1.05 * c(Top = b[1], V50 = b[2] / b[3], Slope = 1 / b[3])), control = ctl)
  cf <- oracle_set_expected(cf, "rat42_boltzmann_v50_se", summary(f_boltz)$coefficients["V50", "Std. Error"])
}

# 3. Rat43 -> 5PL LogEC50 SE
{
  m <- read_nls("Rat43"); b <- m$est
  f_5pl <- run_nls(
    y ~ Top / (1 + 10^((LogEC50 + log10(2^(1 / S) - 1) / HillSlope - x) * HillSlope))^S,
    m$d,
    start = as.list(1.05 * c(
      Top = b[1],
      LogEC50 = b[2] / b[3] - log(2^b[4] - 1) / b[3],
      HillSlope = b[3] / log(10),
      S = 1 / b[4]
    )),
    control = ctl
  )
  cf <- oracle_set_expected(cf, "rat43_5pl_log_ec50_se", summary(f_5pl)$coefficients["LogEC50", "Std. Error"])
}

# 4. Lanczos3 -> three_phase_decay delta-method SEs from exact analytic Jacobian
{
  m <- read_nls("Lanczos3"); b <- m$est; x <- m$d$x
  s2 <- m$rss / (length(x) - length(b))
  J3 <- cbind(exp(-b[2]*x), -b[1]*x*exp(-b[2]*x), exp(-b[4]*x), -b[3]*x*exp(-b[4]*x), exp(-b[6]*x), -b[5]*x*exp(-b[6]*x))
  V3 <- s2 * solve(crossprod(J3))
  y0 <- b[1] + b[3] + b[5]
  g_y0 <- c(1, 0, 1, 0, 1, 0)
  g_pf <- 100 * c(-b[5]/y0^2, 0, -b[5]/y0^2, 0, (y0 - b[5])/y0^2, 0)
  g_ps <- 100 * c(-b[3]/y0^2, 0, (y0 - b[3])/y0^2, 0, -b[3]/y0^2, 0)
  cf <- oracle_set_expected(cf, "lanczos3_three_phase_decay_ses", sqrt(as.numeric(t(g_y0) %*% V3 %*% g_y0)), "Y0.se")
  cf <- oracle_set_expected(cf, "lanczos3_three_phase_decay_ses", sqrt(as.numeric(t(g_pf) %*% V3 %*% g_pf)), "PercentFast.se")
  cf <- oracle_set_expected(cf, "lanczos3_three_phase_decay_ses", sqrt(as.numeric(t(g_ps) %*% V3 %*% g_ps)), "PercentSlow.se")
}

cf$generator <- "crates/fit/tests/reference/nist_reparam_oracles.R"
cf$notes <- "Covariance-coupled SE oracles for NIST StRD reparameterized built-ins regenerated under pinned R 4.6.1 (R28.8)."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
