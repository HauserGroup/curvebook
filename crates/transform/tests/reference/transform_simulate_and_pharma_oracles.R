#!/usr/bin/env Rscript
# Independent Base R 4.6.1 reference generator for
# `crates/transform/tests/oracles/transform_simulate_and_pharma_oracles.json`.
#
# Uses ONLY Base R `stats` (`stats::SSfpl`, `stats::SSmicmen`, `stats::SSasymp`, `stats::lm`)
# with zero hand-typed curve equations and zero external CRAN packages.
#
# Usage:
#   Rscript crates/transform/tests/reference/transform_simulate_and_pharma_oracles.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) {
  args[[1L]]
} else {
  "crates/transform/tests/oracles/transform_simulate_and_pharma_oracles.json"
}

source("crates/testkit/reference/oracle_io.R")

rel_cmp <- function(tol) list(kind = "rel", tol = tol)
approx_cmp <- function(abs_tol, rel_tol) list(kind = "approx", abs_tol = abs_tol, rel_tol = rel_tol)

mk_assertion <- function(name, expected, comparator) {
  list(name = name, expected = oracle_encode_value(expected), comparator = comparator)
}

# ==============================================================================
# Case 1: simulate_xy_noiseless_curves_r_ss
# ==============================================================================
x_4pl <- seq(-9.0, -3.0, length.out = 7L)
y_4pl <- as.numeric(stats::SSfpl(x_4pl, 10.0, 90.0, -6.0, 1.0 / (1.5 * log(10.0))))

x_mm <- seq(0.0, 25.0, length.out = 6L)
y_mm <- as.numeric(stats::SSmicmen(x_mm, 120.0, 5.0))

x_decay <- seq(0.0, 10.0, length.out = 6L)
y_decay <- as.numeric(stats::SSasymp(x_decay, 15.0, 100.0, log(0.35)))

case_sim <- list(
  id = "simulate_xy_noiseless_curves_r_ss",
  kind = "tool",
  source = "crates/transform/tests/reference/transform_simulate_and_pharma_oracles.R (R 4.6.1 stats::SSfpl, stats::SSmicmen, stats::SSasymp)",
  inputs = list(
    x_4pl = as.list(x_4pl),
    x_mm = as.list(x_mm),
    x_decay = as.list(x_decay)
  ),
  settings = list(
    four_pl_bottom = 10.0,
    four_pl_top = 90.0,
    four_pl_log_ec50 = -6.0,
    four_pl_hill_slope = 1.5,
    mm_vmax = 120.0,
    mm_km = 5.0,
    decay_y0 = 100.0,
    decay_plateau = 15.0,
    decay_k = 0.35
  ),
  assertions = list(
    mk_assertion("log_agonist_4pl_y", y_4pl, rel_cmp(1e-12)),
    mk_assertion("michaelis_menten_y", y_mm, approx_cmp(1e-12, 1e-12)),
    mk_assertion("one_phase_decay_y", y_decay, rel_cmp(1e-12))
  )
)

# ==============================================================================
# Case 2: pharmacology_linearizing_recovery_r_ss_lm
# ==============================================================================
s_mm <- c(0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0)
eps_mm <- c(0.35, -0.42, 0.55, -0.60, 0.72, -0.65, 0.48)
v_mm <- as.numeric(stats::SSmicmen(s_mm, 120.0, 4.0)) + eps_mm

fit_eh <- stats::lm(v_mm ~ I(v_mm / s_mm))
fit_hw <- stats::lm(I(s_mm / v_mm) ~ s_mm)

l_sc <- c(0.4, 0.8, 1.5, 3.0, 6.0, 12.0, 25.0)
eps_sc <- c(-0.25, 0.38, -0.45, 0.52, -0.48, 0.41, -0.32)
b_sc <- as.numeric(stats::SSmicmen(l_sc, 85.0, 2.5)) + eps_sc

fit_sc <- stats::lm(I(b_sc / l_sc) ~ b_sc)

c_hill <- c(0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0)
eps_hill <- c(0.15, -0.25, 0.40, -0.50, 0.45, -0.30, 0.20)
hill_y_max <- 100.0
y_hill <- as.numeric(stats::SSfpl(log(c_hill), 0.0, hill_y_max, log(5.0), 1.0 / 1.8)) + eps_hill

fit_hill <- stats::lm(I(log10(y_hill / (hill_y_max - y_hill))) ~ I(log10(c_hill)))

case_pharma <- list(
  id = "pharmacology_linearizing_recovery_r_ss_lm",
  kind = "tool",
  source = "crates/transform/tests/reference/transform_simulate_and_pharma_oracles.R (R 4.6.1 stats::SSmicmen, stats::SSfpl, stats::lm)",
  inputs = list(
    s_mm = as.list(s_mm),
    v_mm = as.list(v_mm),
    l_sc = as.list(l_sc),
    b_sc = as.list(b_sc),
    c_hill = as.list(c_hill),
    y_hill = as.list(y_hill)
  ),
  settings = list(hill_y_max = hill_y_max),
  assertions = list(
    mk_assertion("eadie_hofstee.intercept", unname(stats::coef(fit_eh)[1L]), rel_cmp(1e-12)),
    mk_assertion("eadie_hofstee.slope", unname(stats::coef(fit_eh)[2L]), rel_cmp(1e-12)),
    mk_assertion("hanes_woolf.intercept", unname(stats::coef(fit_hw)[1L]), rel_cmp(1e-12)),
    mk_assertion("hanes_woolf.slope", unname(stats::coef(fit_hw)[2L]), rel_cmp(1e-12)),
    mk_assertion("scatchard.intercept", unname(stats::coef(fit_sc)[1L]), rel_cmp(1e-12)),
    mk_assertion("scatchard.slope", unname(stats::coef(fit_sc)[2L]), rel_cmp(1e-12)),
    mk_assertion("hill.intercept", unname(stats::coef(fit_hill)[1L]), rel_cmp(1e-12)),
    mk_assertion("hill.slope", unname(stats::coef(fit_hill)[2L]), rel_cmp(1e-12))
  )
)

cf <- list(
  schema_version = 1L,
  generator = "crates/transform/tests/reference/transform_simulate_and_pharma_oracles.R",
  versions = list(),
  notes = "Noiseless XY curve simulation and pharmacology linearizing OLS recovery D1 oracles generated via Base R 4.6.1 stats::SSfpl, stats::SSmicmen, stats::SSasymp, and stats::lm.",
  cases = list(case_sim, case_pharma)
)
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Wrote %s (%d cases, R %s)\n", case_path, length(cf$cases), cf$versions[["R"]]))
