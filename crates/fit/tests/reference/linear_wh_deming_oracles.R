#!/usr/bin/env Rscript
# Independent pinned R 4.6.1 oracle generator for Working-Hotelling simultaneous
# confidence bands and duplicate-pair Deming repeatability regression (`R34.7`).
#
# Uses bundled base R `stats` and `base::svd` only.
#
# Usage:
#   rig run --rscript -f crates/fit/tests/reference/linear_wh_deming_oracles.R

source("crates/testkit/reference/oracle_io.R")

case_path <- "crates/fit/tests/oracles/linear_wh_deming.json"

mk_approx <- function(abs_tol, rel_tol) {
  list(kind = "approx", abs_tol = abs_tol, rel_tol = rel_tol)
}

mk_assert <- function(name, value, abs_tol = 1e-11, rel_tol = 1e-11) {
  list(
    name = name,
    expected = oracle_encode_value(value),
    comparator = mk_approx(abs_tol, rel_tol)
  )
}

# Helper: independent Deming via centered weighted LAPACK SVD
fit_deming_svd <- function(x, y, lam) {
  xm <- mean(x)
  ym <- mean(y)
  mat <- cbind((x - xm) / sqrt(lam), y - ym)
  v <- base::svd(mat)$v[, 2L]
  slope <- -(v[1L] / sqrt(lam)) / v[2L]
  intercept <- ym - slope * xm
  c(slope = slope, intercept = intercept)
}

build_wh_case <- function(cid, x, y, level, x_eval, fixed_point = NULL) {
  if (is.null(fixed_point)) {
    fit <- stats::lm(y ~ x)
    df <- stats::df.residual(fit)
    w_mult <- sqrt(2.0 * stats::qf(level, 2.0, df))
    pred_se <- stats::predict(fit, newdata = data.frame(x = x_eval), se.fit = TRUE)
    pred_ci <- stats::predict(fit, newdata = data.frame(x = x_eval), interval = "confidence", level = level)
    pred_pi <- stats::predict(fit, newdata = data.frame(x = x_eval), interval = "prediction", level = level)
    y_hat <- as.numeric(pred_se$fit)
    se_fit <- as.numeric(pred_se$se.fit)
    wh_lo <- y_hat - w_mult * se_fit
    wh_hi <- y_hat + w_mult * se_fit
    pt_lo <- as.numeric(pred_ci[, "lwr"])
    pt_hi <- as.numeric(pred_ci[, "upr"])
    pi_lo <- as.numeric(pred_pi[, "lwr"])
    pi_hi <- as.numeric(pred_pi[, "upr"])
    inputs <- list(x = x, y = y, x_eval = x_eval, confidence_percent = level * 100.0)
    src <- sprintf(
      "R 4.6.1 stats::lm(y ~ x) + stats::predict(..., se.fit = TRUE) + sqrt(2 * stats::qf(%.2f, 2, df)) (Working & Hotelling 1929)",
      level
    )
  } else {
    x0 <- fixed_point[1L]
    y0 <- fixed_point[2L]
    u <- x - x0
    v <- y - y0
    fit <- stats::lm(v ~ 0 + u)
    df <- stats::df.residual(fit)
    w_mult <- sqrt(1.0 * stats::qf(level, 1.0, df))
    pred_se <- stats::predict(fit, newdata = data.frame(u = x_eval - x0), se.fit = TRUE)
    pred_ci <- stats::predict(fit, newdata = data.frame(u = x_eval - x0), interval = "confidence", level = level) + y0
    pred_pi <- stats::predict(fit, newdata = data.frame(u = x_eval - x0), interval = "prediction", level = level) + y0
    y_hat <- as.numeric(pred_se$fit) + y0
    se_fit <- as.numeric(pred_se$se.fit)
    wh_lo <- y_hat - w_mult * se_fit
    wh_hi <- y_hat + w_mult * se_fit
    pt_lo <- as.numeric(pred_ci[, "lwr"])
    pt_hi <- as.numeric(pred_ci[, "upr"])
    pi_lo <- as.numeric(pred_pi[, "lwr"])
    pi_hi <- as.numeric(pred_pi[, "upr"])
    inputs <- list(x = x, y = y, x_eval = x_eval, fixed_x0 = x0, fixed_y0 = y0, confidence_percent = level * 100.0)
    src <- sprintf(
      "R 4.6.1 fixed-point stats::lm(I(y-y0) ~ 0 + I(x-x0)) + sqrt(stats::qf(%.2f, 1, df)) (Working & Hotelling 1929)",
      level
    )
  }

  list(
    id = cid,
    kind = "tool",
    source = src,
    inputs = inputs,
    settings = .oracle_empty_object(),
    assertions = list(
      mk_assert("w_mult", w_mult),
      mk_assert("y_hat", y_hat),
      mk_assert("wh_lo", wh_lo),
      mk_assert("wh_hi", wh_hi),
      mk_assert("pt_lo", pt_lo),
      mk_assert("pt_hi", pt_hi),
      mk_assert("pi_lo", pi_lo),
      mk_assert("pi_hi", pi_hi)
    )
  )
}

build_deming_dup_case <- function(cid, x1, x2, y1, y2, level) {
  m <- length(x1)
  spec_fac <- factor(rep(seq_len(m), each = 2L))
  x_long <- as.numeric(rbind(x1, x2))
  y_long <- as.numeric(rbind(y1, y2))
  # Independent repeatability SD via one-way ANOVA within-subject MS (Bland & Altman 1996)
  sd_x <- sqrt(summary(stats::aov(x_long ~ spec_fac))[[1L]][["Mean Sq"]][2L])
  sd_y <- sqrt(summary(stats::aov(y_long ~ spec_fac))[[1L]][["Mean Sq"]][2L])
  lam <- (sd_x / sd_y)^2

  xm <- 0.5 * (x1 + x2)
  ym <- 0.5 * (y1 + y2)
  est <- fit_deming_svd(xm, ym, lam)
  slope <- unname(est["slope"])
  intercept <- unname(est["intercept"])
  sy_x <- sqrt(sum((ym - (intercept + slope * xm))^2) / ((1.0 + lam * slope^2) * (m - 2L)))

  j_slopes <- numeric(m)
  j_ints <- numeric(m)
  for (i in seq_len(m)) {
    je <- fit_deming_svd(xm[-i], ym[-i], lam)
    j_slopes[i] <- je["slope"]
    j_ints[i] <- je["intercept"]
  }
  se_slope <- sqrt(((m - 1.0) / m) * sum((j_slopes - mean(j_slopes))^2))
  se_int <- sqrt(((m - 1.0) / m) * sum((j_ints - mean(j_ints))^2))
  t_crit <- stats::qt(1.0 - (1.0 - level) / 2.0, df = m - 2L)
  ci_slope <- slope + c(-1.0, 1.0) * t_crit * se_slope
  ci_int <- intercept + c(-1.0, 1.0) * t_crit * se_int

  list(
    id = cid,
    kind = "tool",
    source = sprintf(
      "R 4.6.1 stats::aov within-subject MS repeatability SD + base::svd Deming + LOO jackknife at %.0f%% (Dahlberg 1940; Deming 1943; Linnet 1990)",
      level * 100.0
    ),
    inputs = list(x1 = x1, x2 = x2, y1 = y1, y2 = y2, confidence_percent = level * 100.0),
    settings = .oracle_empty_object(),
    assertions = list(
      mk_assert("sd_x", sd_x),
      mk_assert("sd_y", sd_y),
      mk_assert("lambda", lam),
      mk_assert("slope", slope, 1e-10, 1e-10),
      mk_assert("intercept", intercept, 1e-10, 1e-10),
      mk_assert("se_slope", se_slope, 1e-9, 1e-9),
      mk_assert("se_intercept", se_int, 1e-9, 1e-9),
      mk_assert("ci_slope_lo", ci_slope[1L], 1e-9, 1e-9),
      mk_assert("ci_slope_hi", ci_slope[2L], 1e-9, 1e-9),
      mk_assert("ci_intercept_lo", ci_int[1L], 1e-9, 1e-9),
      mk_assert("ci_intercept_hi", ci_int[2L], 1e-9, 1e-9),
      mk_assert("sy_x", sy_x, 1e-10, 1e-10)
    )
  )
}

x_lin <- c(1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0)
y_lin <- c(2.7, 4.3, 6.9, 8.1, 10.6, 12.2, 14.8, 16.3)
x_eval <- c(1.0, 4.5, 8.0)

cases <- list(
  build_wh_case("working_hotelling_95", x_lin, y_lin, 0.95, x_eval),
  build_wh_case("working_hotelling_99", x_lin, y_lin, 0.99, x_eval),
  build_wh_case("working_hotelling_fixed_point_95", x_lin, y_lin, 0.95, x_eval, fixed_point = c(2.0, 5.0)),
  build_deming_dup_case(
    "deming_duplicate_pairs_95",
    x1 = c(10.2, 19.4, 30.8, 41.1, 49.5, 60.9, 71.3, 79.4),
    x2 = c(9.6, 20.5, 29.7, 39.8, 50.8, 59.4, 70.1, 80.7),
    y1 = c(13.1, 24.8, 37.2, 48.9, 61.4, 73.1, 85.2, 97.6),
    y2 = c(13.5, 25.1, 36.8, 49.2, 60.9, 73.6, 84.8, 97.1),
    level = 0.95
  ),
  build_deming_dup_case(
    "deming_duplicate_pairs_99",
    x1 = c(5.0, 12.1, 18.9, 26.2, 34.0, 41.8),
    x2 = c(5.2, 11.9, 19.2, 25.9, 34.3, 41.5),
    y1 = c(7.8, 15.6, 24.4, 32.1, 40.9, 51.2),
    y2 = c(9.1, 17.2, 22.9, 34.0, 42.6, 49.5),
    level = 0.99
  )
)

cf <- list(
  schema_version = 1L,
  generator = "crates/fit/tests/reference/linear_wh_deming_oracles.R",
  versions = .oracle_empty_object(),
  notes = "Independent pinned R 4.6.1 oracles for Working-Hotelling simultaneous confidence bands and duplicate-pair Deming repeatability regression.",
  cases = cases
)
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat("Wrote", case_path, "\n")
