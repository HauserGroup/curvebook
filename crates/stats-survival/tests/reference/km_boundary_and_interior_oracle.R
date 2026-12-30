#!/usr/bin/env Rscript
# Independent R 4.6.1 `survival::survfit` oracle for Kaplan-Meier interior
# survival probabilities, Greenwood SE (`surv * std.err`), and pointwise 95%
# confidence intervals (`conf.type = "log-log"` and `conf.type = "plain"`).
#
# Note on boundaries (CurveBook SC-A6.1 / R39.28):
#   R returns [1, 1] at S(t) = 1 and NA/NaN at S(t) = 0.
#   CurveBook deliberately omits pointwise CIs (`None`) at BOTH S(t) = 1 and S(t) = 0,
#   so this oracle pins all interior steps (0 < S(t) < 1) strictly while the Rust test
#   explicitly asserts `None` at S(t) in {0, 1}.
#
# Regenerate:
#   Rscript crates/stats-survival/tests/reference/km_boundary_and_interior_oracle.R

library(survival)

times <- c(1, 2, 4, 6, 6, 8, 10, 12, 15, 18, 20)
events <- c(0, 1, 1, 1, 0, 1, 0, 1, 1, 0, 1)

sf_ll <- survfit(Surv(times, events) ~ 1, conf.type = "log-log", conf.int = 0.95)
sf_pl <- survfit(Surv(times, events) ~ 1, conf.type = "plain", conf.int = 0.95)

fmt <- function(x) sprintf("%.17g", x)
fmt_arr <- function(xs, fn = fmt) paste0("[", paste(vapply(xs, fn, character(1)), collapse = ", "), "]")

# Interior steps satisfy 0 < S(t) < 1 (here indices 2..8: t = 2, 4, 6, 8, 10, 12, 15, 18).
int_idx <- which(sf_ll$surv > 0 & sf_ll$surv < 1)
se_s <- sf_ll$surv * sf_ll$std.err

json <- paste0(
  '{\n',
  '  "schema_version": 1,\n',
  '  "generator": "crates/stats-survival/tests/reference/km_boundary_and_interior_oracle.R",\n',
  '  "notes": "Independent R ', getRversion(), ' survival ', as.character(packageVersion("survival")),
  ' survfit oracle for KM interior steps (0 < S < 1); CurveBook deliberately omits CIs at S in {0, 1}.",\n',
  '  "cases": [\n',
  '    {\n',
  '      "id": "km_leading_censor_ties_and_final_zero_ci95",\n',
  '      "kind": "tool",\n',
  '      "source": "crates/stats-survival/tests/reference/km_boundary_and_interior_oracle.R (R ', getRversion(), ' survival::survfit)",\n',
  '      "inputs": {\n',
  '        "times": ', fmt_arr(times), ',\n',
  '        "events": ', fmt_arr(events, function(v) if (v == 1) "true" else "false"), '\n',
  '      },\n',
  '      "settings": {\n',
  '        "confidence_percent": 95,\n',
  '        "interior_step_indices": ', fmt_arr(int_idx - 1L, function(v) sprintf("%d", v)), '\n',
  '      },\n',
  '      "assertions": [\n',
  '        { "name": "interior_times", "expected": ', fmt_arr(sf_ll$time[int_idx]), ', "comparator": { "kind": "abs", "tol": 1e-13 } },\n',
  '        { "name": "interior_survival", "expected": ', fmt_arr(sf_ll$surv[int_idx]), ', "comparator": { "kind": "abs", "tol": 1e-13 } },\n',
  '        { "name": "interior_greenwood_se", "expected": ', fmt_arr(se_s[int_idx]), ', "comparator": { "kind": "abs", "tol": 1e-13 } },\n',
  '        { "name": "interior_loglog_lower", "expected": ', fmt_arr(sf_ll$lower[int_idx]), ', "comparator": { "kind": "abs", "tol": 1e-13 } },\n',
  '        { "name": "interior_loglog_upper", "expected": ', fmt_arr(sf_ll$upper[int_idx]), ', "comparator": { "kind": "abs", "tol": 1e-13 } },\n',
  '        { "name": "interior_plain_lower", "expected": ', fmt_arr(sf_pl$lower[int_idx]), ', "comparator": { "kind": "abs", "tol": 1e-13 } },\n',
  '        { "name": "interior_plain_upper", "expected": ', fmt_arr(sf_pl$upper[int_idx]), ', "comparator": { "kind": "abs", "tol": 1e-13 } }\n',
  '      ]\n',
  '    }\n',
  '  ]\n',
  '}\n'
)

out_path <- "crates/stats-survival/tests/oracles/km_boundary_and_interior.json"
dir.create(dirname(out_path), recursive = TRUE, showWarnings = FALSE)
writeLines(json, out_path, sep = "")
cat("Wrote", out_path, "\n")
