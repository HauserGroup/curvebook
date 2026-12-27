#!/usr/bin/env Rscript
# Independent R 4.6.1 oracle generator for `crates/fit/tests/oracles/linear_and_deming.json` (R28.8).
#
# Uses bundled base R `stats` only.
#
# Usage:
#   Rscript crates/fit/tests/reference/linear_deming.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/fit/tests/oracles/linear_and_deming.json"

source("crates/testkit/reference/oracle_io.R")

cf <- oracle_load_case_file(case_path)

# 1. fixed_point_linear_2_5
{
  cid <- "fixed_point_linear_2_5"
  x_fp <- c(1.0, 2.0, 3.0, 4.0, 5.0, 6.0)
  y_fp <- c(2.4, 4.9, 6.8, 9.3, 11.2, 13.7)
  x0 <- 2.0; y0 <- 5.0
  u <- x_fp - x0; v <- y_fp - y0
  fit_fp <- stats::lm(v ~ 0 + u)
  s_fp <- summary(fit_fp)
  slope_fp <- unname(stats::coef(fit_fp)[1L])
  se_slope_fp <- s_fp$coefficients[1L, 2L]
  ci_slope_fp <- unname(stats::confint(fit_fp, level = 0.95)[1L, ])
  df_fp <- stats::df.residual(fit_fp)
  t_fp <- stats::qt(0.975, df_fp)
  intercept_fp <- y0 - slope_fp * x0
  se_int_fp <- abs(x0) * se_slope_fp
  ci_int_fp <- intercept_fp + c(-1, 1) * t_fp * se_int_fp
  rss_fp <- sum(stats::resid(fit_fp)^2)
  syx_fp <- s_fp$sigma
  r2_fp <- s_fp$r.squared
  f_fp <- unname(s_fp$fstatistic["value"])
  p_fp <- stats::pf(f_fp, 1, df_fp, lower.tail = FALSE)
  x_int_fp <- x0 - y0 / slope_fp
  x_int_fp_ci <- sort(c(x0 - y0 / ci_slope_fp[1L], x0 - y0 / ci_slope_fp[2L]))
  pred_ci_fp <- stats::predict(fit_fp, newdata = data.frame(u = 4.5 - x0), interval = "confidence", level = 0.95) + y0
  pred_pi_fp <- stats::predict(fit_fp, newdata = data.frame(u = 4.5 - x0), interval = "prediction", level = 0.95) + y0

  cf <- oracle_set_expected(cf, cid, slope_fp, "slope")
  cf <- oracle_set_expected(cf, cid, intercept_fp, "intercept")
  cf <- oracle_set_expected(cf, cid, se_slope_fp, "se_slope")
  cf <- oracle_set_expected(cf, cid, se_int_fp, "se_intercept")
  cf <- oracle_set_expected(cf, cid, ci_slope_fp[1L], "ci_slope_lo")
  cf <- oracle_set_expected(cf, cid, ci_slope_fp[2L], "ci_slope_hi")
  cf <- oracle_set_expected(cf, cid, ci_int_fp[1L], "ci_intercept_lo")
  cf <- oracle_set_expected(cf, cid, ci_int_fp[2L], "ci_intercept_hi")
  cf <- oracle_set_expected(cf, cid, rss_fp, "rss")
  cf <- oracle_set_expected(cf, cid, syx_fp, "sy_x")
  cf <- oracle_set_expected(cf, cid, r2_fp, "r_squared")
  cf <- oracle_set_expected(cf, cid, f_fp, "f_stat")
  cf <- oracle_set_expected(cf, cid, p_fp, "p_value")
  cf <- oracle_set_expected(cf, cid, x_int_fp, "x_intercept")
  cf <- oracle_set_expected(cf, cid, x_int_fp_ci[1L], "x_int_ci_lo")
  cf <- oracle_set_expected(cf, cid, x_int_fp_ci[2L], "x_int_ci_hi")
  cf <- oracle_set_expected(cf, cid, 4.5, "band45_x")
  cf <- oracle_set_expected(cf, cid, unname(pred_ci_fp[1L]), "band45_y")
  cf <- oracle_set_expected(cf, cid, unname(pred_ci_fp[2L]), "band45_ci_lo")
  cf <- oracle_set_expected(cf, cid, unname(pred_ci_fp[3L]), "band45_ci_hi")
  cf <- oracle_set_expected(cf, cid, unname(pred_pi_fp[2L]), "band45_pi_lo")
  cf <- oracle_set_expected(cf, cid, unname(pred_pi_fp[3L]), "band45_pi_hi")
}

# 2. standard_addition_fieller
{
  cid <- "standard_addition_fieller"
  x_sa <- c(0.0, 5.0, 10.0, 15.0, 20.0, 25.0)
  y_sa <- c(0.182, 0.348, 0.505, 0.678, 0.835, 1.008)
  fit_sa <- stats::lm(y_sa ~ x_sa)
  s_sa <- summary(fit_sa)
  a_sa <- unname(stats::coef(fit_sa)[1L])
  b_sa <- unname(stats::coef(fit_sa)[2L])
  syx_sa <- s_sa$sigma
  df_sa <- stats::df.residual(fit_sa)
  t_sa <- stats::qt(0.975, df_sa)
  n_sa <- length(x_sa)
  xbar_sa <- mean(x_sa); ybar_sa <- mean(y_sa)
  sxx_sa <- sum((x_sa - xbar_sa)^2)
  x_int_sa <- -a_sa / b_sa
  g_sa <- (t_sa * syx_sa)^2 / (b_sa^2 * sxx_sa)
  d_sa <- -ybar_sa / b_sa
  x_mid_sa <- xbar_sa + d_sa / (1 - g_sa)
  half_sa <- (t_sa * syx_sa / (abs(b_sa) * (1 - g_sa))) * sqrt((1 - g_sa) / n_sa + d_sa^2 / sxx_sa)
  x_int_sa_ci <- c(x_mid_sa - half_sa, x_mid_sa + half_sa)
  conc_sa <- -x_int_sa
  conc_sa_ci <- c(-x_int_sa_ci[2L], -x_int_sa_ci[1L])

  cf <- oracle_set_expected(cf, cid, b_sa, "slope")
  cf <- oracle_set_expected(cf, cid, a_sa, "intercept")
  cf <- oracle_set_expected(cf, cid, syx_sa, "sy_x")
  cf <- oracle_set_expected(cf, cid, x_int_sa, "x_intercept")
  cf <- oracle_set_expected(cf, cid, x_int_sa_ci[1L], "x_int_ci_lo")
  cf <- oracle_set_expected(cf, cid, x_int_sa_ci[2L], "x_int_ci_hi")
  cf <- oracle_set_expected(cf, cid, conc_sa, "unknown_conc")
  cf <- oracle_set_expected(cf, cid, conc_sa_ci[1L], "conc_ci_lo")
  cf <- oracle_set_expected(cf, cid, conc_sa_ci[2L], "conc_ci_hi")
}

# 3. ANCOVA compare_linear_lines (diff slopes, parallel, origin)
{
  x1 <- c(1, 2, 3, 4, 5, 6); x2 <- c(1, 2, 3, 4, 5, 6, 7); x3 <- c(2, 3, 4, 5, 6)
  g <- factor(rep(1:3, c(length(x1), length(x2), length(x3))))
  x_all <- c(x1, x2, x3)

  df_a <- data.frame(x = x_all, y = c(3.1, 4.9, 7.2, 9.0, 11.3, 12.9, 5.2, 8.1, 10.8, 14.1, 17.0, 19.8, 23.2, 4.5, 5.9, 7.4, 8.8, 10.4), g = g)
  an_a <- stats::anova(stats::lm(y ~ x + g, df_a), stats::lm(y ~ x * g, df_a))
  cf <- oracle_set_expected(cf, "ancova_compare_lines_diff_slopes", as.numeric(an_a$F[2L]), "f_slopes")
  cf <- oracle_set_expected(cf, "ancova_compare_lines_diff_slopes", as.numeric(an_a$`Pr(>F)`[2L]), "p_slopes")

  df_b <- data.frame(x = x_all, y = c(2.2, 4.0, 6.1, 7.9, 10.2, 11.9, 5.1, 7.2, 9.0, 11.3, 13.0, 15.1, 17.2, 8.8, 10.9, 12.7, 14.9, 16.8), g = g)
  m_b0 <- stats::lm(y ~ x, df_b); m_b1 <- stats::lm(y ~ x + g, df_b); m_b2 <- stats::lm(y ~ x * g, df_b)
  an_bs <- stats::anova(m_b1, m_b2); an_bi <- stats::anova(m_b0, m_b1)
  cf <- oracle_set_expected(cf, "ancova_compare_lines_parallel", as.numeric(an_bs$F[2L]), "f_slopes")
  cf <- oracle_set_expected(cf, "ancova_compare_lines_parallel", as.numeric(an_bs$`Pr(>F)`[2L]), "p_slopes")
  cf <- oracle_set_expected(cf, "ancova_compare_lines_parallel", as.numeric(an_bi$F[2L]), "f_intercepts")
  cf <- oracle_set_expected(cf, "ancova_compare_lines_parallel", as.numeric(an_bi$`Pr(>F)`[2L]), "p_intercepts")
  cf <- oracle_set_expected(cf, "ancova_compare_lines_parallel", unname(stats::coef(m_b1)["x"]), "pooled_slope")

  df_c <- data.frame(x = x_all, y = c(2.1, 3.9, 6.2, 8.0, 10.1, 11.8, 2.8, 5.7, 8.4, 11.3, 14.1, 16.8, 19.7, 3.0, 4.6, 6.1, 7.4, 9.1), g = g)
  m_c0 <- stats::lm(y ~ 0 + x, df_c); m_c1 <- stats::lm(y ~ 0 + x:g, df_c)
  an_c <- stats::anova(m_c0, m_c1)
  cf <- oracle_set_expected(cf, "ancova_compare_lines_origin", as.numeric(an_c$F[2L]), "f_slopes")
  cf <- oracle_set_expected(cf, "ancova_compare_lines_origin", as.numeric(an_c$`Pr(>F)`[2L]), "p_slopes")
  cf <- oracle_set_expected(cf, "ancova_compare_lines_origin", unname(stats::coef(m_c0)["x"]), "pooled_slope")
}

# 4. dahlberg_duplicate_pair_repeatability_sd (one-way ANOVA within-subject SD = sqrt(MS_within))
{
  cid <- "dahlberg_duplicate_pair_repeatability_sd"
  inp <- oracle_get_inputs(cf, cid)
  x_d <- oracle_as_num_vec(inp$x)
  y_d <- oracle_as_num_vec(inp$y)
  n_d <- length(x_d)
  df_d <- data.frame(val = c(x_d, y_d), subj = factor(rep(seq_len(n_d), 2L)))
  fit_d <- stats::aov(val ~ subj, data = df_d)
  ms_within <- summary(fit_d)[[1L]][["Mean Sq"]][2L]
  cf <- oracle_set_expected(cf, cid, sqrt(ms_within))
}

# 5. linear_replicate_mode_individual & linear_replicate_mode_row_means (R34.15)
{
  record_lm <- function(cf, cid, fit) {
    s <- summary(fit)
    co <- s$coefficients
    ci <- unname(stats::confint(fit, level = 0.95)[2L, ])
    f_val <- unname(s$fstatistic["value"])
    df_res <- stats::df.residual(fit)
    p_val <- stats::pf(f_val, 1, df_res, lower.tail = FALSE)
    cf <- oracle_set_expected(cf, cid, unname(co[2L, 1L]), "slope")
    cf <- oracle_set_expected(cf, cid, unname(co[1L, 1L]), "intercept")
    cf <- oracle_set_expected(cf, cid, unname(co[2L, 2L]), "se_slope")
    cf <- oracle_set_expected(cf, cid, unname(co[1L, 2L]), "se_intercept")
    cf <- oracle_set_expected(cf, cid, ci[1L], "ci_slope_lo")
    cf <- oracle_set_expected(cf, cid, ci[2L], "ci_slope_hi")
    cf <- oracle_set_expected(cf, cid, s$sigma, "sy_x")
    cf <- oracle_set_expected(cf, cid, s$r.squared, "r_squared")
    cf <- oracle_set_expected(cf, cid, f_val, "f_stat")
    cf <- oracle_set_expected(cf, cid, p_val, "p_value")
    cf
  }

  inp <- oracle_get_inputs(cf, "linear_replicate_mode_individual")
  row_id <- oracle_as_num_vec(inp$row)
  x_rep <- oracle_as_num_vec(inp$x)
  y_rep <- oracle_as_num_vec(inp$y)

  cf <- record_lm(cf, "linear_replicate_mode_individual", stats::lm(y_rep ~ x_rep))

  agg <- stats::aggregate(cbind(x = x_rep, y = y_rep) ~ row_id, FUN = mean)
  cf <- record_lm(cf, "linear_replicate_mode_row_means", stats::lm(y ~ x, data = agg))
}

cf$generator <- "crates/fit/tests/reference/linear_deming.R"
cf$notes <- "Fixed-point linear, Standard Addition Fieller, Dahlberg repeatability (stats::aov within-subject MS), and ANCOVA line-comparison oracles regenerated under pinned R 4.6.1."
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
