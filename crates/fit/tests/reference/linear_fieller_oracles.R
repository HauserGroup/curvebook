# Independent R 4.6.1 reference generator for `crates/fit/tests/oracles/linear_and_fieller.json`.
#
# Run from repository root:
#   Rscript crates/fit/tests/reference/linear_fieller_oracles.R [case_file_path]

source("crates/testkit/reference/oracle_io.R")

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/fit/tests/oracles/linear_and_fieller.json"

cf <- oracle_load_case_file(case_path)

# 1. 99% OLS slope CI
x53 <- 1:8
y53 <- c(2.3, 4.1, 6.4, 7.7, 10.6, 11.8, 14.5, 15.6)
ci99 <- stats::confint(stats::lm(y53 ~ x53), "x53", level = 0.99)
cf <- oracle_set_expected(cf, "ols_slope_ci_99", ci99[1L], "ci_lo")
cf <- oracle_set_expected(cf, "ols_slope_ci_99", ci99[2L], "ci_hi")

# 2. Deming (1943) / Linnet (1990) LOO jackknife across lambda = Var(error_x) / Var(error_y)
deming_fit <- function(x, y, lam) {
  n <- length(x)
  mx <- mean(x); my <- mean(y)
  sxx <- sum((x - mx)^2); syy <- sum((y - my)^2); sxy <- sum((x - mx) * (y - my))
  b1 <- ((lam * syy - sxx) + sqrt((lam * syy - sxx)^2 + 4 * lam * sxy^2)) / (2 * lam * sxy)
  b0 <- my - b1 * mx
  d <- (y - (b0 + b1 * x)) / sqrt(1 + lam * b1^2)
  sy_x <- sqrt(sum(d^2) / (n - 2))
  c(slope = b1, intercept = b0, sy_x = sy_x)
}

dx <- c(1.2, 2.1, 2.9, 4.3, 5.0, 6.2, 7.1, 8.4, 9.1, 10.5)
dy <- c(2.9, 5.4, 6.1, 9.8, 10.3, 13.7, 14.2, 18.1, 18.4, 22.3)
t95_8 <- stats::qt(0.975, length(dx) - 2L)

for (spec in list(
  list(id = "deming_50_digit_lam_0_25", lam = 0.25),
  list(id = "deming_50_digit_lam_0_5", lam = 0.5),
  list(id = "deming_50_digit_lam_1_0", lam = 1.0),
  list(id = "deming_50_digit_lam_2_0", lam = 2.0),
  list(id = "deming_50_digit_lam_4_0", lam = 4.0)
)) {
  full <- deming_fit(dx, dy, spec$lam)
  n <- length(dx)
  jk_s <- numeric(n); jk_i <- numeric(n)
  for (i in seq_len(n)) {
    sub <- deming_fit(dx[-i], dy[-i], spec$lam)
    jk_s[i] <- n * full[["slope"]] - (n - 1) * sub[["slope"]]
    jk_i[i] <- n * full[["intercept"]] - (n - 1) * sub[["intercept"]]
  }
  se_s <- sqrt(stats::var(jk_s) / n)
  se_i <- sqrt(stats::var(jk_i) / n)
  cf <- oracle_set_expected(cf, spec$id, full[["slope"]], "slope")
  cf <- oracle_set_expected(cf, spec$id, full[["intercept"]], "intercept")
  cf <- oracle_set_expected(cf, spec$id, full[["sy_x"]], "sy_x")
  cf <- oracle_set_expected(cf, spec$id, se_s, "se_slope")
  cf <- oracle_set_expected(cf, spec$id, se_i, "se_intercept")
  cf <- oracle_set_expected(cf, spec$id, full[["slope"]] - t95_8 * se_s, "ci_slope_lo")
  cf <- oracle_set_expected(cf, spec$id, full[["slope"]] + t95_8 * se_s, "ci_slope_hi")
  cf <- oracle_set_expected(cf, spec$id, full[["intercept"]] - t95_8 * se_i, "ci_intercept_lo")
  cf <- oracle_set_expected(cf, spec$id, full[["intercept"]] + t95_8 * se_i, "ci_intercept_hi")
}
# High-lambda Deming limit (lambda = 1e12, x-error dominated)
dem_high <- deming_fit(dx, dy, 1e12)
cf <- oracle_set_expected(cf, "deming_50_digit_high_lambda_sy_x", dem_high[["sy_x"]], "sy_x")

# 3. Fieller (1940) inverse calibration & mean-response intervals
fieller_bounds <- function(x, y, y0, level = 0.95, m = 1L, origin = FALSE) {
  n <- length(x)
  fit <- if (origin) stats::lm(y ~ 0 + x) else stats::lm(y ~ x)
  df <- stats::df.residual(fit)
  syx <- summary(fit)$sigma
  tval <- stats::qt(0.5 + level / 2, df)
  if (origin) {
    b1 <- unname(stats::coef(fit)[1L])
    sxx <- sum(x^2)
    xhat <- y0 / b1
    g <- (tval * syx / b1)^2 / sxx
    a_c <- b1^2 * (1 - g)
    disc_mean <- (tval * syx)^2 * (y0^2 / sxx)
    disc_cal <- (tval * syx)^2 * (y0^2 / sxx + (1 - g) * b1^2 / m)
    c(
      est = xhat,
      ci_lo = (b1 * y0 - sqrt(disc_mean)) / a_c,
      ci_hi = (b1 * y0 + sqrt(disc_mean)) / a_c,
      pi_lo = (b1 * y0 - sqrt(disc_cal)) / a_c,
      pi_hi = (b1 * y0 + sqrt(disc_cal)) / a_c
    )
  } else {
    b0 <- unname(stats::coef(fit)[1L])
    b1 <- unname(stats::coef(fit)[2L])
    mx <- mean(x); my <- mean(y)
    sxx <- sum((x - mx)^2)
    xhat <- (y0 - b0) / b1
    g <- (tval * syx / b1)^2 / sxx
    dy0 <- y0 - my
    center <- mx + dy0 / (b1 * (1 - g))
    rad_m <- (tval * syx / (abs(b1) * (1 - g))) * sqrt((1 - g) / n + dy0^2 / (b1^2 * sxx))
    rad_c <- (tval * syx / (abs(b1) * (1 - g))) * sqrt((1 - g) * (1 / m + 1 / n) + dy0^2 / (b1^2 * sxx))
    c(est = xhat, ci_lo = center - abs(rad_m), ci_hi = center + abs(rad_m), pi_lo = center - abs(rad_c), pi_hi = center + abs(rad_c))
  }
}

cal_x <- 1:8
cal_y <- c(3.1, 4.8, 7.3, 8.7, 11.4, 12.6, 15.2, 16.9)
f10 <- fieller_bounds(cal_x, cal_y, 10.0, 0.95, 1L)
for (nm in c("est", "ci_lo", "ci_hi", "pi_lo", "pi_hi")) {
  cf <- oracle_set_expected(cf, "fieller_cal_y10_m1", f10[[nm]], nm)
}
for (nm in c("ci_lo", "ci_hi", "pi_lo", "pi_hi")) {
  cf <- oracle_set_expected(cf, "fieller_cal_y10_m1_result_sheet", f10[[nm]], nm)
}
f15 <- fieller_bounds(cal_x, cal_y, 15.0, 0.95, 1L)
for (nm in c("est", "ci_lo", "ci_hi", "pi_lo", "pi_hi")) {
  cf <- oracle_set_expected(cf, "fieller_cal_y15_m1", f15[[nm]], nm)
}
f10_m4 <- fieller_bounds(cal_x, cal_y, 10.0, 0.95, 4L)
cf <- oracle_set_expected(cf, "fieller_cal_y10_m4", f10_m4[["pi_lo"]], "pi_lo")
cf <- oracle_set_expected(cf, "fieller_cal_y10_m4", f10_m4[["pi_hi"]], "pi_hi")
f15_m4 <- fieller_bounds(cal_x, cal_y, 15.0, 0.95, 4L)
cf <- oracle_set_expected(cf, "fieller_cal_y15_m4", f15_m4[["pi_lo"]], "pi_lo")
cf <- oracle_set_expected(cf, "fieller_cal_y15_m4", f15_m4[["pi_hi"]], "pi_hi")
f10_99 <- fieller_bounds(cal_x, cal_y, 10.0, 0.99, 4L)
for (nm in c("ci_lo", "ci_hi", "pi_lo", "pi_hi")) {
  cf <- oracle_set_expected(cf, "fieller_cal_y10_m4_99pct", f10_99[[nm]], nm)
}
fneg <- fieller_bounds(1:6, c(17.8, 15.1, 12.4, 8.9, 6.2, 3.0), 10.0, 0.95, 3L)
for (nm in c("est", "ci_lo", "ci_hi", "pi_lo", "pi_hi")) {
  cf <- oracle_set_expected(cf, "fieller_cal_neg_slope_m3", fneg[[nm]], nm)
}
forig <- fieller_bounds(cal_x, cal_y, 10.0, 0.95, 4L, origin = TRUE)
for (nm in c("ci_lo", "ci_hi", "pi_lo", "pi_hi")) {
  cf <- oracle_set_expected(cf, "fieller_cal_origin_y10_m4", forig[[nm]], nm)
}

# 4. Fieller (1940) g > 1 exclusive TwoRays regime on weak-slope dataset
fieller_two_rays <- function(x, y, y0, level = 0.95, m = 1L) {
  n <- length(x)
  fit <- stats::lm(y ~ x)
  df <- stats::df.residual(fit)
  syx <- summary(fit)$sigma
  tval <- stats::qt(0.5 + level / 2, df)
  b1 <- unname(stats::coef(fit)[2L])
  mx <- mean(x); my <- mean(y)
  sxx <- sum((x - mx)^2)
  g <- (tval * syx / b1)^2 / sxx
  stopifnot(g > 1)
  dy0 <- y0 - my
  center <- mx + dy0 / (b1 * (1 - g))
  scale <- tval * syx / (abs(b1) * abs(1 - g))
  rad_m <- scale * sqrt((1 - g) / n + dy0^2 / (b1^2 * sxx))
  rad_c_arg <- (1 - g) * (1 / m + 1 / n) + dy0^2 / (b1^2 * sxx)
  rad_c <- if (rad_c_arg > 0) scale * sqrt(rad_c_arg) else NA_real_
  c(
    mean_left_upper = center - rad_m,
    mean_right_lower = center + rad_m,
    cal_left_upper = center - rad_c,
    cal_right_lower = center + rad_c
  )
}

weak_x <- c(1, 2, 3, 4, 5)
weak_y <- c(2.0, 0.0, 4.0, 1.0, 3.5)
fw8 <- fieller_two_rays(weak_x, weak_y, 8.0, 0.95, 1L)
cf <- oracle_set_expected(cf, "fieller_weak_y8_two_rays", fw8[["mean_left_upper"]], "left_upper")
cf <- oracle_set_expected(cf, "fieller_weak_y8_two_rays", fw8[["mean_right_lower"]], "right_lower")
for (spec in list(
  list(id = "fieller_weak_y15_two_rays", y0 = 15.0),
  list(id = "fieller_weak_y_neg10_two_rays", y0 = -10.0)
)) {
  fw <- fieller_two_rays(weak_x, weak_y, spec$y0, 0.95, 1L)
  for (nm in c("mean_left_upper", "mean_right_lower", "cal_left_upper", "cal_right_lower")) {
    cf <- oracle_set_expected(cf, spec$id, fw[[nm]], nm)
  }
}

cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s\n", case_path))
