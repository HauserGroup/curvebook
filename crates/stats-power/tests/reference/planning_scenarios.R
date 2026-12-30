#!/usr/bin/env Rscript
# Independent R 4.6.1 oracle for complete study plans (log-rank, paired t, two proportions,
# and fixed-x conditional slope-t correlation).
#
# Log-rank: power is evaluated with `pnorm` on the Schoenfeld (1983) drift and inverted with
# `uniroot`; the arm 2 event probability comes from an exponential survival model through
# `qexp`/`pexp`, so no closed-form sample-size or `S2 = S1^HR` expression is transcribed.
# The required N follows Schoenfeld's event count, which by definition ignores the chance of rejecting
# in the wrong direction (below 1e-5 of the target here); power and the detectable ratio include it.
# Paired t and two proportions call `stats::power.t.test` and `stats::power.prop.test` with
# `strict = TRUE`, R's exact two-sided power.
# Conditional slope-t correlation (`CorrelationPowerMethod::ConditionalSlopeT`) uses the exact
# equivalence between a balanced binary-predictor fixed-x regression slope t-test (df = N - 2) and
# an equal-arm two-sample Student t-test with n_per_arm = N / 2 and Cohen's d = 2*r/sqrt(1 - r^2),
# evaluated directly via `stats::power.t.test(..., type = "two.sample", strict = TRUE)`.
#
# Regenerate from the repository root:
#   Rscript crates/stats-power/tests/reference/planning_scenarios.R

alpha <- 0.05
target <- 0.80
root <- function(f, lo, hi) uniroot(f, c(lo, hi), tol = 1e-13, maxiter = 10000)$root

arm2_prob <- function(hr, p1) pexp(qexp(p1), rate = hr)
events_at <- function(n, hr, p1) n * (p1 + arm2_prob(hr, p1))
logrank_power <- function(d, hr) {
  drift <- abs(log(hr)) * sqrt(d) / 2
  crit <- qnorm(1 - alpha / 2)
  pnorm(drift - crit) + pnorm(-drift - crit)
}
schoenfeld_power <- function(d, hr) pnorm(abs(log(hr)) * sqrt(d) / 2 - qnorm(1 - alpha / 2))
logrank_n <- function(hr, p1) root(function(n) schoenfeld_power(events_at(n, hr, p1), hr) - target, 1, 1e6)
logrank_hr <- function(n, p1) root(function(hr) logrank_power(events_at(n, hr, p1), hr) - target, 0.01, 0.999)

paired_n <- power.t.test(delta = 1, sd = sqrt(2^2 + 2^2), sig.level = alpha, power = target, type = "paired", strict = TRUE, tol = 1e-12)$n
prop_p2 <- power.prop.test(n = 50, p1 = 0.5, sig.level = alpha, power = target, strict = TRUE, tol = 1e-12)$p2

cond_slope_d <- function(r) 2 * r / sqrt(1 - r^2)
cond_slope_n_two <- 2 * stats::power.t.test(
  delta = cond_slope_d(0.3), sd = 1, sig.level = alpha, power = target,
  type = "two.sample", alternative = "two.sided", strict = TRUE, tol = 1e-12
)$n
cond_slope_power_two_n82 <- stats::power.t.test(
  n = 82 / 2, delta = cond_slope_d(0.3), sd = 1, sig.level = alpha,
  type = "two.sample", alternative = "two.sided", strict = TRUE
)$power
cond_slope_n_one <- 2 * stats::power.t.test(
  delta = cond_slope_d(0.35), sd = 1, sig.level = alpha, power = 0.85,
  type = "two.sample", alternative = "one.sided", strict = TRUE, tol = 1e-12
)$n

fmt <- function(x) sprintf("%.17g", x)
case <- function(id, source, inputs, name, value, tol) {
  sprintf(
    '    {\n      "id": "%s",\n      "kind": "tool",\n      "source": "%s",\n      "inputs": { %s },\n      "assertions": [\n        { "name": "%s", "expected": %s, "comparator": { "kind": "abs", "tol": %s } }\n      ]\n    }',
    id, source, inputs, name, fmt(value), tol
  )
}
lr <- "R 4.6.1 pnorm/qnorm power with qexp/pexp event probabilities, inverted by uniroot"
lr_n <- "R 4.6.1 pnorm power of Schoenfeld (1983), one rejection tail, with qexp/pexp event probabilities, inverted by uniroot"
cases <- c(
  case("logrank_n_hr05_p04", lr_n, '"hr": 0.5, "p1": 0.4', "continuous_n", logrank_n(0.5, 0.4), "1e-6"),
  case("logrank_n_hr08_p04", lr_n, '"hr": 0.8, "p1": 0.4', "continuous_n", logrank_n(0.8, 0.4), "1e-6"),
  case("logrank_n_hr05_p002", lr_n, '"hr": 0.5, "p1": 0.02', "continuous_n", logrank_n(0.5, 0.02), "1e-6"),
  case("logrank_detectable_n100_p04", lr, '"n_per_group": 100, "p1": 0.4', "hazard_ratio", logrank_hr(100, 0.4), "1e-9"),
  case("logrank_power_66_events_hr05", lr, '"events": 66, "hr": 0.5', "power", logrank_power(66, 0.5), "1e-12"),
  case(
    "paired_n_uncorrelated", "R 4.6.1 stats::power.t.test(type = paired, strict = TRUE, sd = sqrt(2^2 + 2^2))",
    '"mean_diff": 1, "sd": 2, "correlation": 0', "continuous_n", paired_n, "1e-6"
  ),
  case(
    "two_proportions_detectable_n50_p05", "R 4.6.1 stats::power.prop.test(n = 50, p1 = 0.5, power = 0.8, strict = TRUE)",
    '"n_per_group": 50, "p1": 0.5', "p2", prop_p2, "1e-7"
  ),
  case(
    "correlation_conditional_slope_t_n_two_sided",
    "R 4.6.1 2 * stats::power.t.test(delta = 2*r/sqrt(1 - r^2), sd = 1, sig.level = 0.05, power = 0.80, type = two.sample, alternative = two.sided, strict = TRUE, tol = 1e-12)$n",
    '"r": 0.3, "alpha": 0.05, "target_power": 0.8, "tail": "two_sided"', "continuous_n", cond_slope_n_two, "1e-8"
  ),
  case(
    "correlation_conditional_slope_t_power_two_sided_n82",
    "R 4.6.1 stats::power.t.test(n = 82/2, delta = 2*r/sqrt(1 - r^2), sd = 1, sig.level = 0.05, type = two.sample, alternative = two.sided, strict = TRUE)$power",
    '"n": 82, "r": 0.3, "alpha": 0.05, "tail": "two_sided"', "power", cond_slope_power_two_n82, "1e-10"
  ),
  case(
    "correlation_conditional_slope_t_n_one_sided",
    "R 4.6.1 2 * stats::power.t.test(delta = 2*r/sqrt(1 - r^2), sd = 1, sig.level = 0.05, power = 0.85, type = two.sample, alternative = one.sided, strict = TRUE, tol = 1e-12)$n",
    '"r": 0.35, "alpha": 0.05, "target_power": 0.85, "tail": "one_sided"', "continuous_n", cond_slope_n_one, "1e-8"
  )
)
json <- paste0(
  '{\n  "schema_version": 1,\n',
  '  "generator": "crates/stats-power/tests/reference/planning_scenarios.R",\n',
  '  "notes": "Two-sided alpha 0.05 and power 0.80 unless specified in inputs or solved for.",\n',
  '  "versions": { "R": "', as.character(getRversion()), '" },\n',
  '  "cases": [\n', paste(cases, collapse = ",\n"), "\n  ]\n}\n"
)
writeLines(json, "crates/stats-power/tests/oracles/planning_scenarios.json", sep = "")
