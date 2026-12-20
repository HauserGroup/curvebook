#!/usr/bin/env Rscript
# Independent R 4.6.1 `survival` oracle for Choudhury (2002) complementary log-log
# pointwise CIF confidence intervals on `1 - I(t)` (matching `survival::survfit(..., conf.type="log-log")`
# on survival `S = 1 - I`).
#
# Regenerate:
#   Rscript crates/stats-survival/tests/reference/cif_loglog_ci_oracle.R

library(survival)

# Case 1: direct pointwise CIF = 0.4, SE = 0.06, z = 1.96 via survival:::survfit_confint on S = 1 - I.
ci_04 <- survival:::survfit_confint(
  p = 1.0 - 0.4,
  se = 0.06,
  logse = FALSE,
  conf.type = "log-log",
  conf.int = 2.0 * pnorm(1.96) - 1.0
)

# Case 2: full public survival::survfit(..., conf.type = "log-log") on 10-subject single-cause survival
# (4 events at t = 1..4, 6 censored at t = 5..10 -> S(4) = 0.6, I(4) = 0.4, SE = sqrt(0.4*0.6/10)).
sf <- survfit(Surv(1:10, c(1, 1, 1, 1, 0, 0, 0, 0, 0, 0)) ~ 1, conf.type = "log-log")
i4 <- 4L

fmt <- function(x) sprintf("%.17g", x)

json <- paste0(
  '{\n',
  '  "schema_version": 1,\n',
  '  "generator": "crates/stats-survival/tests/reference/cif_loglog_ci_oracle.R",\n',
  '  "notes": "Independent R 4.6.1 survival::survfit(conf.type=\\"log-log\\") complementary log-log CI oracles on 1 - I(t) (Choudhury 2002).",\n',
  '  "cases": [\n',
  '    {\n',
  '      "id": "cif_loglog_pointwise_04_006",\n',
  '      "kind": "tool",\n',
  '      "source": "crates/stats-survival/tests/reference/cif_loglog_ci_oracle.R (R 4.6.1 survival:::survfit_confint on S = 1 - I, conf.type = log-log)",\n',
  '      "inputs": {\n',
  '        "cif": 0.4,\n',
  '        "se": 0.06,\n',
  '        "z": 1.96\n',
  '      },\n',
  '      "settings": {\n',
  '        "conf_type": "log-log"\n',
  '      },\n',
  '      "assertions": [\n',
  '        { "name": "ci_lower", "expected": ', fmt(1.0 - ci_04$upper), ', "comparator": { "kind": "abs", "tol": 1e-13 } },\n',
  '        { "name": "ci_upper", "expected": ', fmt(1.0 - ci_04$lower), ', "comparator": { "kind": "abs", "tol": 1e-13 } }\n',
  '      ]\n',
  '    },\n',
  '    {\n',
  '      "id": "cif_loglog_survfit_n10",\n',
  '      "kind": "tool",\n',
  '      "source": "crates/stats-survival/tests/reference/cif_loglog_ci_oracle.R (R 4.6.1 survival::survfit(Surv(1:10, ...), conf.type = log-log))",\n',
  '      "inputs": {\n',
  '        "cif": ', fmt(1.0 - sf$surv[i4]), ',\n',
  '        "se": ', fmt(sf$surv[i4] * sf$std.err[i4]), ',\n',
  '        "z": ', fmt(qnorm(0.975)), '\n',
  '      },\n',
  '      "settings": {\n',
  '        "conf_type": "log-log",\n',
  '        "conf_level": 0.95\n',
  '      },\n',
  '      "assertions": [\n',
  '        { "name": "ci_lower", "expected": ', fmt(1.0 - sf$upper[i4]), ', "comparator": { "kind": "abs", "tol": 1e-13 } },\n',
  '        { "name": "ci_upper", "expected": ', fmt(1.0 - sf$lower[i4]), ', "comparator": { "kind": "abs", "tol": 1e-13 } }\n',
  '      ]\n',
  '    }\n',
  '  ]\n',
  '}\n'
)

out_path <- "crates/stats-survival/tests/oracles/cif_loglog_ci.json"
dir.create(dirname(out_path), recursive = TRUE, showWarnings = FALSE)
writeLines(json, out_path, sep = "")
cat("Wrote", out_path, "\n")
