#!/usr/bin/env Rscript
# Independent Base R 4.6.1 reference generator for
# `crates/fit/tests/oracles/builtin_models_and_weighting_oracles.json`.
#
# Uses ONLY Base R `stats` (`stats::lm`, `stats::glm`, `stats::nls(..., algorithm = "port")`,
# `stats::SSasymp`, `stats::SSasympOrig`, `stats::SSlogis`, `stats::SSfpl`, `stats::SSmicmen`,
# `stats::pnorm`, `stats::dnorm`, `stats::pbeta`, `stats::plogis`) and bundled recommended
# `MASS::fitdistr`, with zero external CRAN packages and zero hand-transcribed curve equations.
#
# Usage:
#   Rscript crates/fit/tests/reference/builtin_models_and_weighting_oracles.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) {
  args[[1L]]
} else {
  "crates/fit/tests/oracles/builtin_models_and_weighting_oracles.json"
}

source("crates/testkit/reference/oracle_io.R")

rel_cmp <- function(tol) list(kind = "rel", tol = tol)
exact_cmp <- function() list(kind = "exact")

mk_assertion <- function(name, expected, comparator) {
  list(name = name, expected = oracle_encode_value(expected), comparator = comparator)
}

ctl <- stats::nls.control(tol = 1e-10, maxiter = 1000L, minFactor = 1e-12)

build_lm_case <- function(id, model, x, y, fit, coef_map, extra_settings = list(),
                          est_tol = 1e-6, se_tol = 1e-5, rss_tol = 1e-6, source_note = "stats::lm") {
  sm <- summary(fit)$coefficients
  rss <- sum(stats::residuals(fit)^2)
  df_res <- as.integer(stats::df.residual(fit))

  assertions <- list()
  pnames <- names(coef_map)
  for (pname in pnames) {
    rname <- coef_map[[pname]]
    assertions[[length(assertions) + 1L]] <- mk_assertion(
      paste0("param.", pname, ".est"), unname(sm[rname, "Estimate"]), rel_cmp(est_tol)
    )
    assertions[[length(assertions) + 1L]] <- mk_assertion(
      paste0("param.", pname, ".se"), unname(sm[rname, "Std. Error"]), rel_cmp(se_tol)
    )
  }
  assertions[[length(assertions) + 1L]] <- mk_assertion("df", df_res, exact_cmp())
  assertions[[length(assertions) + 1L]] <- mk_assertion("rss", rss, rel_cmp(rss_tol))

  settings <- c(list(model = model, param_names = as.list(pnames)), extra_settings)
  list(
    id = id,
    kind = "tool",
    source = sprintf("crates/fit/tests/reference/builtin_models_and_weighting_oracles.R (R 4.6.1 %s)", source_note),
    inputs = list(x = as.list(as.numeric(x)), y = as.list(as.numeric(y))),
    settings = settings,
    assertions = assertions
  )
}

build_nls_case <- function(id, model, x, y, fit, param_names, extra_settings = list(),
                           extra_inputs = list(), weights = NULL,
                           est_tol = 1e-5, se_tol = 1e-4, rss_tol = 1e-5,
                           source_note = "stats::nls") {
  sm <- summary(fit)$coefficients
  raw_resid <- y - stats::fitted(fit)
  rss <- sum(raw_resid^2)
  df_res <- as.integer(stats::df.residual(fit))

  assertions <- list()
  for (pname in param_names) {
    assertions[[length(assertions) + 1L]] <- mk_assertion(
      paste0("param.", pname, ".est"), unname(sm[pname, "Estimate"]), rel_cmp(est_tol)
    )
    assertions[[length(assertions) + 1L]] <- mk_assertion(
      paste0("param.", pname, ".se"), unname(sm[pname, "Std. Error"]), rel_cmp(se_tol)
    )
  }
  assertions[[length(assertions) + 1L]] <- mk_assertion("df", df_res, exact_cmp())
  assertions[[length(assertions) + 1L]] <- mk_assertion("rss", rss, rel_cmp(rss_tol))
  if (!is.null(weights)) {
    wss <- sum(weights * raw_resid^2)
    stopifnot(abs(wss - stats::deviance(fit)) <= 1e-12 * max(1.0, abs(wss)))
    assertions[[length(assertions) + 1L]] <- mk_assertion("weighted_ss", wss, rel_cmp(rss_tol))
  }

  inputs <- c(list(x = as.list(as.numeric(x)), y = as.list(as.numeric(y))), extra_inputs)
  settings <- c(list(model = model, param_names = as.list(param_names)), extra_settings)
  list(
    id = id,
    kind = "tool",
    source = sprintf("crates/fit/tests/reference/builtin_models_and_weighting_oracles.R (R 4.6.1 %s)", source_note),
    inputs = inputs,
    settings = settings,
    assertions = assertions
  )
}

cases <- list()
add_case <- function(c_obj) {
  cases[[length(cases) + 1L]] <<- c_obj
}

# ==============================================================================
# Part 1: 10 linear / polynomial / log-linear models via Base R stats::lm
# ==============================================================================

# 1. line_through_origin: Y = Slope * X
{
  x <- c(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0)
  y <- c(3.32, 6.24, 9.61, 12.48, 16.05, 18.88, 22.34, 25.19, 28.44, 31.35)
  fit <- stats::lm(y ~ 0 + x)
  add_case(build_lm_case(
    "line_through_origin_lm", "line_through_origin", x, y, fit,
    list(Slope = "x"), source_note = "stats::lm(y ~ 0 + x)"
  ))
}

# 2. polynomial_3: Y = B0 + B1*X + B2*X^2 + B3*X^3
{
  x <- c(-3.0, -2.5, -2.0, -1.5, -1.0, -0.5, 0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0)
  y <- c(
    -7.42, -3.11, 0.14, 2.51, 4.03, 4.92, 5.38,
    5.64, 6.01, 6.62, 7.81, 9.89, 13.18
  )
  fit <- stats::lm(y ~ stats::poly(x, 3L, raw = TRUE))
  rn <- rownames(summary(fit)$coefficients)
  add_case(build_lm_case(
    "polynomial_3_lm", "polynomial_3", x, y, fit,
    list(B0 = rn[1L], B1 = rn[2L], B2 = rn[3L], B3 = rn[4L]),
    source_note = "stats::lm(y ~ poly(x, 3, raw = TRUE))"
  ))
}

# 3. polynomial_4: Y = B0 + B1*X + B2*X^2 + B3*X^3 + B4*X^4
{
  x <- seq(-2.5, 2.5, by = 0.4)
  y <- c(
    -11.21, -2.68, 2.15, 4.52, 5.41, 5.56, 5.49,
    5.52, 5.79, 6.23, 6.51, 5.98, 3.84
  )
  fit <- stats::lm(y ~ stats::poly(x, 4L, raw = TRUE))
  rn <- rownames(summary(fit)$coefficients)
  add_case(build_lm_case(
    "polynomial_4_lm", "polynomial_4", x, y, fit,
    list(B0 = rn[1L], B1 = rn[2L], B2 = rn[3L], B3 = rn[4L], B4 = rn[5L]),
    source_note = "stats::lm(y ~ poly(x, 4, raw = TRUE))"
  ))
}

# 4-8. centered_poly_{1,3,4,5,6} with fixed XCenter = 5.0
x_cp <- seq(3.0, 7.0, by = 0.25)
u_cp <- x_cp - 5.0

# 4. centered_poly_1
{
  y <- c(
    18.35, 17.52, 16.91, 16.08, 15.44, 14.79, 14.11, 13.48, 12.74,
    12.02, 11.46, 10.69, 10.12, 9.38, 8.75, 8.04, 7.41
  )
  fit <- stats::lm(y ~ u_cp)
  rn <- rownames(summary(fit)$coefficients)
  add_case(build_lm_case(
    "centered_poly_1_lm", "centered_poly_1", x_cp, y, fit,
    list(B0 = rn[1L], B1 = rn[2L]),
    extra_settings = list(x_center = 5.0),
    source_note = "stats::lm(y ~ I(x - 5))"
  ))
}

# 5. centered_poly_3
{
  y <- c(
    13.21, 13.52, 13.58, 13.44, 13.15, 12.76, 12.31, 11.88, 11.51,
    11.24, 11.12, 11.21, 11.56, 12.24, 13.29, 14.81, 16.84
  )
  fit <- stats::lm(y ~ stats::poly(u_cp, 3L, raw = TRUE))
  rn <- rownames(summary(fit)$coefficients)
  add_case(build_lm_case(
    "centered_poly_3_lm", "centered_poly_3", x_cp, y, fit,
    list(B0 = rn[1L], B1 = rn[2L], B2 = rn[3L], B3 = rn[4L]),
    extra_settings = list(x_center = 5.0),
    source_note = "stats::lm(y ~ poly(x - 5, 3, raw = TRUE))"
  ))
}

# 6. centered_poly_4
{
  y <- c(
    7.82, 11.48, 13.71, 14.85, 15.19, 15.01, 14.48, 13.79, 13.04,
    12.36, 11.82, 11.49, 11.35, 11.28, 11.02, 10.21, 8.39
  )
  fit <- stats::lm(y ~ stats::poly(u_cp, 4L, raw = TRUE))
  rn <- rownames(summary(fit)$coefficients)
  add_case(build_lm_case(
    "centered_poly_4_lm", "centered_poly_4", x_cp, y, fit,
    list(B0 = rn[1L], B1 = rn[2L], B2 = rn[3L], B3 = rn[4L], B4 = rn[5L]),
    extra_settings = list(x_center = 5.0),
    source_note = "stats::lm(y ~ poly(x - 5, 4, raw = TRUE))"
  ))
}

# 7. centered_poly_5
{
  y <- c(
    18.92, 14.11, 12.64, 12.92, 13.85, 14.68, 15.09, 14.95, 14.21,
    13.04, 11.68, 10.42, 9.51, 9.18, 9.52, 10.38, 11.15
  )
  fit <- stats::lm(y ~ stats::poly(u_cp, 5L, raw = TRUE))
  rn <- rownames(summary(fit)$coefficients)
  add_case(build_lm_case(
    "centered_poly_5_lm", "centered_poly_5", x_cp, y, fit,
    list(B0 = rn[1L], B1 = rn[2L], B2 = rn[3L], B3 = rn[4L], B4 = rn[5L], B5 = rn[6L]),
    extra_settings = list(x_center = 5.0),
    source_note = "stats::lm(y ~ poly(x - 5, 5, raw = TRUE))"
  ))
}

# 8. centered_poly_6
{
  y <- c(
    26.41, 19.62, 16.58, 15.61, 15.49, 15.38, 14.89, 13.92, 12.54,
    10.95, 9.48, 8.46, 8.15, 8.71, 10.22, 12.68, 16.12
  )
  fit <- stats::lm(y ~ stats::poly(u_cp, 6L, raw = TRUE))
  rn <- rownames(summary(fit)$coefficients)
  add_case(build_lm_case(
    "centered_poly_6_lm", "centered_poly_6", x_cp, y, fit,
    list(B0 = rn[1L], B1 = rn[2L], B2 = rn[3L], B3 = rn[4L], B4 = rn[5L], B5 = rn[6L], B6 = rn[7L]),
    extra_settings = list(x_center = 5.0),
    source_note = "stats::lm(y ~ poly(x - 5, 6, raw = TRUE))"
  ))
}

# 9. logarithmic_curve: Y = a * ln(X) + b
{
  x <- c(0.5, 1.0, 2.0, 3.5, 5.0, 8.0, 12.0, 20.0, 35.0, 60.0)
  y <- c(2.61, 5.14, 7.62, 9.75, 11.02, 12.78, 14.21, 16.08, 18.14, 20.11)
  fit <- stats::lm(y ~ log(x))
  rn <- rownames(summary(fit)$coefficients)
  add_case(build_lm_case(
    "logarithmic_curve_lm", "logarithmic_curve", x, y, fit,
    list(a = rn[2L], b = rn[1L]),
    source_note = "stats::lm(y ~ log(x))"
  ))
}

# 10. semi_log_line: Y = Slope * log10(X) + YIntercept
{
  x <- c(0.1, 0.3, 1.0, 3.0, 10.0, 30.0, 100.0, 300.0, 1000.0)
  y <- c(10.82, 18.15, 25.41, 32.08, 39.65, 46.29, 53.72, 60.41, 67.85)
  fit <- stats::lm(y ~ log10(x))
  rn <- rownames(summary(fit)$coefficients)
  add_case(build_lm_case(
    "semi_log_line_lm", "semi_log_line", x, y, fit,
    list(Slope = rn[2L], YIntercept = rn[1L]),
    source_note = "stats::lm(y ~ log10(x))"
  ))
}

# ==============================================================================
# Part 2: 9 nonlinear models via Base R stats::SS* / stats::pnorm + stats::nls
# ==============================================================================

# 11. dissociation_one_phase: Y = (Y0 - NS) * exp(-Koff * X) + NS = SSasymp(X, NS, Y0, log(Koff))
{
  x <- c(0.0, 1.0, 2.0, 4.0, 6.0, 10.0, 15.0, 25.0, 40.0)
  eps <- c(0.6, -0.8, 0.5, -0.4, 0.7, -0.5, 0.4, -0.3, 0.2)
  y <- as.numeric(stats::SSasymp(x, 15.0, 120.0, log(0.18))) + eps
  fit <- stats::nls(
    y ~ as.numeric(stats::SSasymp(x, NS, Y0, log(Koff))),
    start = list(Y0 = 115.0, NS = 14.0, Koff = 0.2),
    algorithm = "port",
    lower = c(-Inf, -Inf, 1e-8),
    control = ctl
  )
  add_case(build_nls_case(
    "dissociation_one_phase_ssasymp", "dissociation_one_phase", x, y, fit,
    c("Y0", "NS", "Koff"),
    est_tol = 1e-6, se_tol = 1e-5, rss_tol = 1e-6,
    source_note = "stats::nls(y ~ stats::SSasymp(x, NS, Y0, log(Koff)), algorithm = \"port\")"
  ))
}

# 12. log_agonist_vs_response_normalized: Y = 100 / (1 + 10^(LogEC50 - X)) = SSlogis(X, 100, LogEC50, 1/ln(10))
{
  x <- seq(-9.0, -4.0, by = 0.5)
  eps <- c(0.4, -0.5, 0.6, -0.7, 0.8, -0.6, 0.5, -0.8, 0.6, -0.4, 0.3)
  y <- as.numeric(stats::SSlogis(x, 100.0, -6.4, 1.0 / log(10.0))) + eps
  fit <- stats::nls(
    y ~ as.numeric(stats::SSlogis(x, 100.0, LogEC50, 1.0 / log(10.0))),
    start = list(LogEC50 = -6.5),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "log_agonist_vs_response_normalized_sslogis", "log_agonist_vs_response_normalized", x, y, fit,
    c("LogEC50"),
    est_tol = 1e-6, se_tol = 1e-5, rss_tol = 1e-6,
    source_note = "stats::nls(y ~ stats::SSlogis(x, 100, LogEC50, 1 / log(10)), algorithm = \"port\")"
  ))
}

# 13. log_agonist_vs_response_normalized_var: Y = 100 / (1 + 10^((LogEC50 - X) * HillSlope))
{
  x <- seq(-9.0, -4.0, by = 0.5)
  eps <- c(-0.3, 0.5, -0.6, 0.8, -0.7, 0.6, -0.5, 0.7, -0.4, 0.3, -0.2)
  y <- as.numeric(stats::SSlogis(x, 100.0, -6.2, 1.0 / (1.65 * log(10.0)))) + eps
  fit <- stats::nls(
    y ~ as.numeric(stats::SSlogis(x, 100.0, LogEC50, 1.0 / (HillSlope * log(10.0)))),
    start = list(LogEC50 = -6.0, HillSlope = 1.5),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "log_agonist_vs_response_normalized_var_sslogis", "log_agonist_vs_response_normalized_var", x, y, fit,
    c("LogEC50", "HillSlope"),
    est_tol = 1e-6, se_tol = 1e-5, rss_tol = 1e-6,
    source_note = "stats::nls(y ~ stats::SSlogis(x, 100, LogEC50, 1 / (HillSlope * log(10))), algorithm = \"port\")"
  ))
}

# 14. log_inhibitor_vs_response_3pl: Y = Bottom + (Top - Bottom) / (1 + 10^(X - LogIC50))
{
  x <- seq(-9.0, -4.0, by = 0.5)
  eps <- c(0.7, -0.5, 0.4, -0.8, 0.6, -0.5, 0.7, -0.4, 0.5, -0.6, 0.3)
  y <- as.numeric(stats::SSfpl(x, 12.0, 94.0, -6.3, -1.0 / log(10.0))) + eps
  fit <- stats::nls(
    y ~ as.numeric(stats::SSfpl(x, Bottom, Top, LogIC50, -1.0 / log(10.0))),
    start = list(Bottom = 10.0, Top = 95.0, LogIC50 = -6.5),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "log_inhibitor_vs_response_3pl_ssfpl", "log_inhibitor_vs_response_3pl", x, y, fit,
    c("Bottom", "Top", "LogIC50"),
    est_tol = 1e-6, se_tol = 1e-5, rss_tol = 1e-6,
    source_note = "stats::nls(y ~ stats::SSfpl(x, Bottom, Top, LogIC50, -1 / log(10)), algorithm = \"port\")"
  ))
}

# 15. log_inhibitor_vs_response_normalized: Y = 100 / (1 + 10^(X - LogIC50))
{
  x <- seq(-9.0, -4.0, by = 0.5)
  eps <- c(-0.4, 0.6, -0.5, 0.7, -0.8, 0.6, -0.4, 0.5, -0.6, 0.4, -0.3)
  y <- as.numeric(stats::SSlogis(x, 100.0, -6.6, -1.0 / log(10.0))) + eps
  fit <- stats::nls(
    y ~ as.numeric(stats::SSlogis(x, 100.0, LogIC50, -1.0 / log(10.0))),
    start = list(LogIC50 = -6.5),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "log_inhibitor_vs_response_normalized_sslogis", "log_inhibitor_vs_response_normalized", x, y, fit,
    c("LogIC50"),
    est_tol = 1e-6, se_tol = 1e-5, rss_tol = 1e-6,
    source_note = "stats::nls(y ~ stats::SSlogis(x, 100, LogIC50, -1 / log(10)), algorithm = \"port\")"
  ))
}

# 16. log_inhibitor_vs_response_normalized_var: Y = 100 / (1 + 10^((X - LogIC50) * HillSlope))
{
  x <- seq(-9.0, -4.0, by = 0.5)
  eps <- c(0.5, -0.4, 0.6, -0.7, 0.9, -0.5, 0.4, -0.6, 0.5, -0.3, 0.2)
  y <- as.numeric(stats::SSlogis(x, 100.0, -6.5, -1.0 / (1.45 * log(10.0)))) + eps
  fit <- stats::nls(
    y ~ as.numeric(stats::SSlogis(x, 100.0, LogIC50, -1.0 / (HillSlope * log(10.0)))),
    start = list(LogIC50 = -6.5, HillSlope = 1.3),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "log_inhibitor_vs_response_normalized_var_sslogis", "log_inhibitor_vs_response_normalized_var", x, y, fit,
    c("LogIC50", "HillSlope"),
    est_tol = 1e-6, se_tol = 1e-5, rss_tol = 1e-6,
    source_note = "stats::nls(y ~ stats::SSlogis(x, 100, LogIC50, -1 / (HillSlope * log(10))), algorithm = \"port\")"
  ))
}

# 17. one_site_fit_logic50: Y = Bottom + (Top - Bottom) / (1 + 10^(X - LogIC50))
{
  x <- c(-10.0, -9.5, -9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5)
  eps <- c(8.0, -11.0, 9.0, -14.0, 12.0, -15.0, 11.0, -10.0, 13.0, -9.0, 7.0, -6.0)
  y <- as.numeric(stats::SSfpl(x, 240.0, 2850.0, -7.45, -1.0 / log(10.0))) + eps
  fit <- stats::nls(
    y ~ as.numeric(stats::SSfpl(x, Bottom, Top, LogIC50, -1.0 / log(10.0))),
    start = list(Bottom = 250.0, Top = 2800.0, LogIC50 = -7.5),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "one_site_fit_logic50_ssfpl", "one_site_fit_logic50", x, y, fit,
    c("Bottom", "Top", "LogIC50"),
    est_tol = 1e-6, se_tol = 1e-5, rss_tol = 1e-6,
    source_note = "stats::nls(y ~ stats::SSfpl(x, Bottom, Top, LogIC50, -1 / log(10)), algorithm = \"port\")"
  ))
}

# 18. probit_line: Y = 100 * pnorm(Slope * X + Intercept)
{
  x <- seq(-2.5, 3.5, by = 0.5)
  eps <- c(0.3, -0.4, 0.5, -0.6, 0.7, -0.5, 0.6, -0.7, 0.5, -0.4, 0.3, -0.3, 0.2)
  y <- 100.0 * stats::pnorm(0.85 * x - 0.65) + eps
  fit <- stats::nls(
    y ~ 100.0 * stats::pnorm(Slope * x + Intercept),
    start = list(Slope = 0.8, Intercept = -0.5),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "probit_line_pnorm", "probit_line", x, y, fit,
    c("Slope", "Intercept"),
    est_tol = 1e-6, se_tol = 1e-5, rss_tol = 1e-6,
    source_note = "stats::nls(y ~ 100 * stats::pnorm(Slope * x + Intercept), algorithm = \"port\")"
  ))
}

# 19. cumulative_gaussian: Y = Bottom + (Top - Bottom) * pnorm((X - Mean) / SD)
{
  x <- seq(0.0, 12.0, by = 1.0)
  eps <- c(0.4, -0.5, 0.6, -0.7, 0.5, -0.8, 0.9, -0.6, 0.5, -0.4, 0.6, -0.3, 0.2)
  y <- 8.0 + (92.0 - 8.0) * stats::pnorm((x - 5.8) / 1.9) + eps
  fit <- stats::nls(
    y ~ Bottom + (Top - Bottom) * stats::pnorm((x - Mean) / SD),
    start = list(Bottom = 10.0, Top = 90.0, Mean = 6.0, SD = 2.0),
    lower = c(-Inf, -Inf, -Inf, 1e-8),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "cumulative_gaussian_pnorm", "cumulative_gaussian", x, y, fit,
    c("Bottom", "Top", "Mean", "SD"),
    est_tol = 1e-6, se_tol = 1e-5, rss_tol = 1e-6,
    source_note = "stats::nls(y ~ Bottom + (Top - Bottom) * stats::pnorm((x - Mean) / SD), algorithm = \"port\")"
  ))
}

# ==============================================================================
# Part 3: WeightingScheme::InverseX (1 / |X|) via SSmicmen
# ==============================================================================

# 20. michaelis_menten with InverseX weighting (w = 1 / |X|)
{
  x <- c(0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0)
  eps <- c(0.4, -0.5, 0.8, -0.9, 1.2, -1.5, 1.8, -2.0)
  y <- as.numeric(stats::SSmicmen(x, 110.0, 5.5)) + eps
  w <- 1.0 / abs(x)
  fit <- stats::nls(
    y ~ as.numeric(stats::SSmicmen(x, Vmax, Km)),
    weights = w,
    start = list(Vmax = 100.0, Km = 5.0),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "michaelis_menten_inverse_x_ssmicmen", "michaelis_menten", x, y, fit,
    c("Vmax", "Km"),
    extra_settings = list(weighting = "inverse_x"),
    weights = w,
    est_tol = 1e-6, se_tol = 1e-5, rss_tol = 1e-6,
    source_note = "stats::nls(y ~ stats::SSmicmen(x, Vmax, Km), weights = 1 / abs(x), algorithm = \"port\")"
  ))
}

# ==============================================================================
# Part 4: Rescued Base R built-in models (stats::glm, pbeta, SSasympOrig,
#         SSmicmen, SSasymp, dnorm, plogis, SSfpl, MASS::fitdistr)
# ==============================================================================

# 21. malthusian_growth via Gaussian log-link GLM: Y = exp(b0 + b1*x) = Y0 * exp(k*x)
{
  x <- seq(0.0, 5.0, by = 0.5)
  y <- c(2.65, 2.91, 4.10, 4.77, 6.45, 7.45, 10.06, 11.72, 15.62, 18.49, 24.09)
  fit <- stats::glm(y ~ x, family = stats::gaussian(link = "log"))
  sm <- summary(fit)$coefficients
  y0_est <- exp(unname(sm[1L, "Estimate"]))
  y0_se <- y0_est * unname(sm[1L, "Std. Error"])
  k_est <- unname(sm[2L, "Estimate"])
  k_se <- unname(sm[2L, "Std. Error"])
  rss <- sum((y - stats::fitted(fit))^2)
  df_res <- as.integer(stats::df.residual(fit))
  add_case(list(
    id = "malthusian_growth_glm_log",
    kind = "tool",
    source = "crates/fit/tests/reference/builtin_models_and_weighting_oracles.R (R 4.6.1 stats::glm(y ~ x, family = gaussian(link = \"log\")))",
    inputs = list(x = as.list(x), y = as.list(y)),
    settings = list(model = "malthusian_growth", param_names = list("Y0", "k")),
    assertions = list(
      mk_assertion("param.Y0.est", y0_est, rel_cmp(1e-6)),
      mk_assertion("param.Y0.se", y0_se, rel_cmp(1e-5)),
      mk_assertion("param.k.est", k_est, rel_cmp(1e-6)),
      mk_assertion("param.k.se", k_se, rel_cmp(1e-5)),
      mk_assertion("df", df_res, exact_cmp()),
      mk_assertion("rss", rss, rel_cmp(1e-6))
    )
  ))
}

# 22. log_log_line via Gaussian log-link GLM on log(x):
#     Y = exp(b0 + b1*log(x)) = 10^(Slope * log10(x) + LogYIntercept)
{
  x <- c(1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0, 128.0)
  y <- c(3.2, 5.4, 8.9, 14.8, 24.5, 41.2, 68.0, 113.5)
  fit <- stats::glm(y ~ log(x), family = stats::gaussian(link = "log"))
  sm <- summary(fit)$coefficients
  slope_est <- unname(sm[2L, "Estimate"])
  slope_se <- unname(sm[2L, "Std. Error"])
  int_est <- unname(sm[1L, "Estimate"]) / log(10.0)
  int_se <- unname(sm[1L, "Std. Error"]) / log(10.0)
  rss <- sum((y - stats::fitted(fit))^2)
  df_res <- as.integer(stats::df.residual(fit))
  add_case(list(
    id = "log_log_line_glm_log",
    kind = "tool",
    source = "crates/fit/tests/reference/builtin_models_and_weighting_oracles.R (R 4.6.1 stats::glm(y ~ log(x), family = gaussian(link = \"log\")))",
    inputs = list(x = as.list(x), y = as.list(y)),
    settings = list(model = "log_log_line", param_names = list("Slope", "LogYIntercept")),
    assertions = list(
      mk_assertion("param.Slope.est", slope_est, rel_cmp(1e-6)),
      mk_assertion("param.Slope.se", slope_se, rel_cmp(1e-5)),
      mk_assertion("param.LogYIntercept.est", int_est, rel_cmp(1e-6)),
      mk_assertion("param.LogYIntercept.se", int_se, rel_cmp(1e-5)),
      mk_assertion("df", df_res, exact_cmp()),
      mk_assertion("rss", rss, rel_cmp(1e-6))
    )
  ))
}

# 23. beta_growth_then_decay via Beta CDF identity:
#     Ym * stats::pbeta(x / te, shape1 = te / (te - tm), shape2 = 2)
{
  x <- c(0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 12.0)
  eps <- c(0.0, 0.3, -0.5, 0.6, -0.7, 0.8, -0.6, 0.5, -0.4, 0.6, -0.3, 0.4)
  y <- 100.0 * stats::pbeta(x / 10.0, shape1 = 10.0 / (10.0 - 6.0), shape2 = 2.0) + eps
  fit <- stats::nls(
    y ~ Ym * stats::pbeta(x / te, shape1 = te / (te - tm), shape2 = 2.0),
    start = list(Ym = 98.0, te = 10.2, tm = 5.8),
    lower = c(1.0, 6.5, 0.5),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "beta_growth_then_decay_pbeta", "beta_growth_then_decay", x, y, fit,
    c("Ym", "te", "tm"),
    extra_settings = list(init_override = list(Ym = 98.0, te = 10.2, tm = 5.8)),
    source_note = "stats::nls(y ~ Ym * stats::pbeta(x / te, shape1 = te / (te - tm), shape2 = 2), algorithm = \"port\")"
  ))
}

# 24. association_kinetics_two_conc globally across 2 radioligand concentrations via SSasympOrig
{
  t_grid <- c(0.0, 1.0, 2.0, 4.0, 8.0, 12.0, 20.0, 30.0)
  l_concs <- c(1.0, 3.0)
  t_all <- c(t_grid, t_grid)
  l_all <- c(rep(l_concs[1L], length(t_grid)), rep(l_concs[2L], length(t_grid)))
  eps <- c(0.0, 0.5, -0.6, 0.7, -0.5, 0.4, -0.3, 0.2, 0.0, -0.4, 0.6, -0.8, 0.5, -0.6, 0.4, -0.3)
  y_all <- as.numeric(stats::SSasympOrig(t_all, 120.0 * (0.06 * l_all) / (0.06 * l_all + 0.08), log(0.06 * l_all + 0.08))) + eps
  fit <- stats::nls(
    y_all ~ as.numeric(stats::SSasympOrig(t_all, Bmax * (Kon * l_all) / (Kon * l_all + Koff), log(Kon * l_all + Koff))),
    start = list(Bmax = 115.0, Kon = 0.05, Koff = 0.09),
    lower = c(1.0, 1e-6, 1e-6),
    algorithm = "port",
    control = ctl
  )
  n_t <- length(t_grid)
  add_case(build_nls_case(
    "association_kinetics_two_conc_ssasymporig", "association_kinetics_two_conc",
    t_grid, y_all, fit, c("Bmax", "Kon", "Koff"),
    extra_inputs = list(
      y_ds0 = as.list(y_all[seq_len(n_t)]),
      y_ds1 = as.list(y_all[(n_t + 1L):(2L * n_t)]),
      ligand_concs = as.list(l_concs)
    ),
    extra_settings = list(global_two_conc = TRUE, init_override = list(Bmax = 115.0, Kon = 0.05, Koff = 0.09)),
    source_note = "stats::nls(y ~ stats::SSasympOrig(t, Bmax*(Kon*L)/(Kon*L+Koff), log(Kon*L+Koff)), algorithm = \"port\")"
  ))
}

# 25. one_site_total_and_ns via SSmicmen
{
  x <- c(0.0, 0.5, 1.0, 2.0, 4.0, 6.0, 10.0, 16.0, 25.0, 40.0, 60.0, 80.0)
  eps <- c(0.3, -0.5, 0.6, -0.4, 0.7, -0.5, 0.6, -0.6, 0.5, -0.7, 0.4, -0.3)
  y <- as.numeric(stats::SSmicmen(x, 150.0, 5.0)) + 0.8 * x + 12.0 + eps
  fit <- stats::nls(
    y ~ as.numeric(stats::SSmicmen(x, Bmax, Kd)) + NS * x + Background,
    start = list(Bmax = 140.0, Kd = 4.5, NS = 0.75, Background = 11.0),
    lower = c(0.0, 1e-6, 0.0, -Inf),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "one_site_total_and_ns_ssmicmen", "one_site_total_and_ns", x, y, fit,
    c("Bmax", "Kd", "NS", "Background"),
    source_note = "stats::nls(y ~ stats::SSmicmen(x, Bmax, Kd) + NS * x + Background, algorithm = \"port\")"
  ))
}

# 26. homologous_one_site_competition via SSmicmen with fixed HotConc = 2.0
{
  x <- seq(-1.0, 3.0, by = 0.5)
  hot <- 2.0
  l_tot <- hot + 10.0^x
  eps <- c(4.0, -6.0, 5.0, -7.0, 6.0, -5.0, 4.0, -3.0, 2.0)
  y <- (hot / l_tot) * as.numeric(stats::SSmicmen(l_tot, 2000.0, 5.0)) + 80.0 + eps
  fit <- stats::nls(
    y ~ (hot / l_tot) * as.numeric(stats::SSmicmen(l_tot, Bmax, Kd)) + NS,
    start = list(Bmax = 1900.0, Kd = 4.5, NS = 75.0),
    lower = c(0.0, 1e-6, -Inf),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "homologous_one_site_competition_ssmicmen", "homologous_one_site_competition", x, y, fit,
    c("Bmax", "Kd", "NS"),
    extra_settings = list(constants = list(HotConc = hot), init_override = list(Bmax = 1900.0, Kd = 4.5, NS = 75.0)),
    source_note = "stats::nls(y ~ (Hot / L_tot) * stats::SSmicmen(L_tot, Bmax, Kd) + NS, algorithm = \"port\")"
  ))
}

# 27. plateau_followed_by_one_phase_decay via SSasymp(pmax(0, x - X0), ...)
{
  x <- c(0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 10.0, 12.0, 16.0, 20.0)
  eps <- c(0.4, -0.5, 0.3, -0.4, 0.5, -0.6, 0.5, -0.4, 0.6, -0.5, 0.4, -0.3, 0.2)
  y <- as.numeric(stats::SSasymp(pmax(0.0, x - 4.5), 15.0, 110.0, log(0.35))) + eps
  fit <- stats::nls(
    y ~ as.numeric(stats::SSasymp(pmax(0.0, x - X0), Plateau, Y0, log(K))),
    start = list(Y0 = 108.0, X0 = 4.3, Plateau = 16.0, K = 0.3),
    lower = c(-Inf, 0.0, -Inf, 1e-6),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "plateau_followed_by_one_phase_decay_ssasymp", "plateau_followed_by_one_phase_decay", x, y, fit,
    c("Y0", "X0", "Plateau", "K"),
    extra_settings = list(init_override = list(Y0 = 108.0, X0 = 4.3, Plateau = 16.0, K = 0.3)),
    source_note = "stats::nls(y ~ stats::SSasymp(pmax(0, x - X0), Plateau, Y0, log(K)), algorithm = \"port\")"
  ))
}

# 28. plateau_followed_by_one_phase_association via SSasymp(pmax(0, x - X0), ...)
{
  x <- c(0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 10.0, 12.0, 16.0, 20.0)
  eps <- c(-0.4, 0.5, -0.3, 0.4, -0.5, 0.6, -0.5, 0.4, -0.6, 0.5, -0.4, 0.3, -0.2)
  y <- as.numeric(stats::SSasymp(pmax(0.0, x - 4.5), 110.0, 15.0, log(0.35))) + eps
  fit <- stats::nls(
    y ~ as.numeric(stats::SSasymp(pmax(0.0, x - X0), Plateau, Y0, log(K))),
    start = list(Y0 = 16.0, X0 = 4.3, Plateau = 108.0, K = 0.3),
    lower = c(-Inf, 0.0, -Inf, 1e-6),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "plateau_followed_by_one_phase_association_ssasymp", "plateau_followed_by_one_phase_association", x, y, fit,
    c("Y0", "X0", "Plateau", "K"),
    extra_settings = list(init_override = list(Y0 = 16.0, X0 = 4.3, Plateau = 108.0, K = 0.3)),
    source_note = "stats::nls(y ~ stats::SSasymp(pmax(0, x - X0), Plateau, Y0, log(K)), algorithm = \"port\")"
  ))
}

# 29. sum_of_two_gaussians via stats::dnorm
{
  x <- seq(0.0, 20.0, by = 1.0)
  eps <- rep(c(0.4, -0.5, 0.3), 7L)
  y <- 80.0 * sqrt(2.0 * pi) * 1.6 * stats::dnorm(x, 6.2, 1.6) +
    55.0 * sqrt(2.0 * pi) * 2.1 * stats::dnorm(x, 13.8, 2.1) + eps
  fit <- stats::nls(
    y ~ Amp1 * sqrt(2.0 * pi) * SD1 * stats::dnorm(x, Mean1, SD1) +
      Amp2 * sqrt(2.0 * pi) * SD2 * stats::dnorm(x, Mean2, SD2),
    start = list(Amp1 = 78.0, Mean1 = 6.0, SD1 = 1.5, Amp2 = 52.0, Mean2 = 14.0, SD2 = 2.0),
    lower = c(0.0, -Inf, 1e-4, 0.0, -Inf, 1e-4),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "sum_of_two_gaussians_dnorm", "sum_of_two_gaussians", x, y, fit,
    c("Amp1", "Mean1", "SD1", "Amp2", "Mean2", "SD2"),
    extra_settings = list(init_override = list(Amp1 = 78.0, Mean1 = 6.0, SD1 = 1.5, Amp2 = 52.0, Mean2 = 14.0, SD2 = 2.0)),
    source_note = "stats::nls(y ~ Amp1*sqrt(2*pi)*SD1*stats::dnorm(...) + Amp2*sqrt(2*pi)*SD2*stats::dnorm(...), algorithm = \"port\")"
  ))
}

# 30. bell_shaped_dose_response (full 7-param via stats::plogis)
{
  x <- seq(-10.0, -2.0, by = 0.5)
  eps <- rep(c(0.4, -0.5, 0.3, -0.4), length.out = length(x))
  y <- 95.0 + (10.0 - 95.0) * stats::plogis((-7.5 - x) * 1.4 * log(10.0)) +
    (20.0 - 95.0) * stats::plogis((x - (-4.5)) * 1.2 * log(10.0)) + eps
  fit <- stats::nls(
    y ~ Dip + (Plateau1 - Dip) * stats::plogis((LogEC50_1 - x) * nH1 * log(10.0)) +
      (Plateau2 - Dip) * stats::plogis((x - LogEC50_2) * nH2 * log(10.0)),
    start = list(Plateau1 = 12.0, Plateau2 = 22.0, Dip = 92.0, LogEC50_1 = -7.4, LogEC50_2 = -4.6, nH1 = 1.3, nH2 = 1.1),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "bell_shaped_dose_response_plogis", "bell_shaped_dose_response", x, y, fit,
    c("Plateau1", "Plateau2", "Dip", "LogEC50_1", "LogEC50_2", "nH1", "nH2"),
    extra_settings = list(init_override = list(
      Plateau1 = 12.0, Plateau2 = 22.0, Dip = 92.0, LogEC50_1 = -7.4, LogEC50_2 = -4.6, nH1 = 1.3, nH2 = 1.1
    )),
    source_note = "stats::nls(y ~ Dip + (Plateau1 - Dip)*stats::plogis(...) + (Plateau2 - Dip)*stats::plogis(...), algorithm = \"port\")"
  ))
}

# 31. bell_shaped_dose_response single-phase boundary via stats::SSfpl
{
  x <- seq(-10.0, -2.0, by = 0.5)
  eps <- rep(c(0.3, -0.4, 0.5, -0.3), length.out = length(x))
  y <- as.numeric(stats::SSfpl(x, 12.0, 92.0, -6.2, 1.0 / (1.3 * log(10.0)))) + eps
  fit <- stats::nls(
    y ~ as.numeric(stats::SSfpl(x, Plateau1, Dip, LogEC50_1, 1.0 / (nH1 * log(10.0)))),
    start = list(Plateau1 = 10.0, Dip = 90.0, LogEC50_1 = -6.0, nH1 = 1.2),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "bell_shaped_single_phase_ssfpl", "bell_shaped_dose_response", x, y, fit,
    c("Plateau1", "Dip", "LogEC50_1", "nH1"),
    extra_settings = list(
      constants = list(Plateau2 = 0.0, LogEC50_2 = 100.0, nH2 = 1.0),
      init_override = list(Plateau1 = 10.0, Dip = 90.0, LogEC50_1 = -6.0, nH1 = 1.2)
    ),
    source_note = "stats::nls(y ~ stats::SSfpl(x, Plateau1, Dip, LogEC50_1, 1 / (nH1 * log(10))), algorithm = \"port\")"
  ))
}

# 32. biphasic_dose_response (full 7-param via stats::plogis)
{
  x <- seq(-11.0, -3.0, by = 0.5)
  eps <- rep(c(0.3, -0.4, 0.5, -0.3), length.out = length(x))
  y <- 5.0 + (105.0 - 5.0) * (
    0.45 * stats::plogis((x - (-8.5)) * 1.3 * log(10.0)) +
      0.55 * stats::plogis((x - (-5.2)) * 1.1 * log(10.0))
  ) + eps
  fit <- stats::nls(
    y ~ Bottom + (Top - Bottom) * (
      Frac * stats::plogis((x - LogEC50_1) * nH1 * log(10.0)) +
        (1.0 - Frac) * stats::plogis((x - LogEC50_2) * nH2 * log(10.0))
    ),
    start = list(Bottom = 6.0, Top = 104.0, Frac = 0.45, LogEC50_1 = -8.4, LogEC50_2 = -5.3, nH1 = 1.2, nH2 = 1.0),
    lower = c(-Inf, -Inf, 0.0, -Inf, -Inf, -Inf, -Inf),
    upper = c(Inf, Inf, 1.0, Inf, Inf, Inf, Inf),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "biphasic_dose_response_plogis", "biphasic_dose_response", x, y, fit,
    c("Bottom", "Top", "Frac", "LogEC50_1", "LogEC50_2", "nH1", "nH2"),
    extra_settings = list(init_override = list(
      Bottom = 6.0, Top = 104.0, Frac = 0.45, LogEC50_1 = -8.4, LogEC50_2 = -5.3, nH1 = 1.2, nH2 = 1.0
    )),
    source_note = "stats::nls(y ~ Bottom + (Top - Bottom)*(Frac*stats::plogis(...) + (1 - Frac)*stats::plogis(...)), algorithm = \"port\")"
  ))
}

# 33. biphasic_dose_response single-phase boundary (Frac = 1) via stats::SSfpl
{
  x <- seq(-11.0, -3.0, by = 0.5)
  eps <- rep(c(-0.3, 0.4, -0.5, 0.3), length.out = length(x))
  y <- as.numeric(stats::SSfpl(x, 8.0, 98.0, -6.8, 1.0 / (1.5 * log(10.0)))) + eps
  fit <- stats::nls(
    y ~ as.numeric(stats::SSfpl(x, Bottom, Top, LogEC50_1, 1.0 / (nH1 * log(10.0)))),
    start = list(Bottom = 10.0, Top = 95.0, LogEC50_1 = -7.0, nH1 = 1.3),
    algorithm = "port",
    control = ctl
  )
  add_case(build_nls_case(
    "biphasic_single_phase_ssfpl", "biphasic_dose_response", x, y, fit,
    c("Bottom", "Top", "LogEC50_1", "nH1"),
    extra_settings = list(
      constants = list(Frac = 1.0, LogEC50_2 = 0.0, nH2 = 1.0),
      init_override = list(Bottom = 10.0, Top = 95.0, LogEC50_1 = -7.0, nH1 = 1.3)
    ),
    source_note = "stats::nls(y ~ stats::SSfpl(x, Bottom, Top, LogEC50_1, 1 / (nH1 * log(10))), algorithm = \"port\")"
  ))
}

# 34. 1-parameter Cauchy location oracle via MASS::fitdistr(y, "cauchy") vs horizontal_line RobustCauchy
#     Symmetric heavy-tailed data around 25.0: Cauchy score symmetry implies identical location
#     for any positive scale parameter (both MASS joint MLE scale and CurveBook RSDR).
{
  x <- seq_len(12L) * 1.0
  y <- 25.0 + c(-40.0, -3.5, -2.0, -1.2, -0.6, -0.2, 0.2, 0.6, 1.2, 2.0, 3.5, 40.0)
  fc <- MASS::fitdistr(y, "cauchy")
  add_case(list(
    id = "horizontal_line_cauchy_location_mass",
    kind = "tool",
    source = "crates/fit/tests/reference/builtin_models_and_weighting_oracles.R (R 4.6.1 MASS::fitdistr(y, \"cauchy\"))",
    inputs = list(x = as.list(x), y = as.list(y)),
    settings = list(model = "horizontal_line", fit_method = "robust_cauchy", param_names = list("Mean")),
    assertions = list(
      mk_assertion("param.Mean.est", unname(fc$estimate[["location"]]), rel_cmp(1e-6))
    )
  ))
}

# 35. Asymmetric single-outlier Cauchy location oracle via MASS::fitdistr(y, "cauchy")
#     OLS mean = 32.10, while both MASS Cauchy MLE and CurveBook RSDR-Cauchy resist the 95.0 outlier
#     and locate near 25.15 (honest 2% relative tol accounts for joint MLE scale vs Motulsky-Brown RSDR).
{
  x <- seq_len(10L) * 1.0
  y <- c(23.8, 24.4, 24.7, 25.0, 25.1, 25.4, 25.8, 26.2, 26.6, 95.0)
  fc <- MASS::fitdistr(y, "cauchy")
  add_case(list(
    id = "horizontal_line_cauchy_outlier_mass",
    kind = "tool",
    source = "crates/fit/tests/reference/builtin_models_and_weighting_oracles.R (R 4.6.1 MASS::fitdistr(y, \"cauchy\"))",
    inputs = list(x = as.list(x), y = as.list(y)),
    settings = list(model = "horizontal_line", fit_method = "robust_cauchy", param_names = list("Mean")),
    assertions = list(
      mk_assertion("param.Mean.est", unname(fc$estimate[["location"]]), rel_cmp(2e-2))
    )
  ))
}

cf <- list(
  schema_version = 1L,
  generator = "crates/fit/tests/reference/builtin_models_and_weighting_oracles.R",
  versions = list(),
  notes = "Built-in model, InverseX weighting, and MASS Cauchy location D1 oracles generated via Base R 4.6.1 stats::lm, stats::glm, stats::pnorm, stats::dnorm, stats::pbeta, stats::plogis, stats::SS* self-starting models, and bundled MASS::fitdistr.",
  cases = cases
)
cf <- oracle_record_versions(cf, packages = c("MASS"))
oracle_save_case_file(case_path, cf)
cat(sprintf("Wrote %s (%d cases, R %s, MASS %s)\n", case_path, length(cases), cf$versions[["R"]], cf$versions[["MASS"]]))
