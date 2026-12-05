#!/usr/bin/env Rscript
# Independent R 4.6.1 black-box reference generator for:
#   - `crates/fit/tests/oracles/non_nist_fitting_r452.json`
#   - `crates/fit/tests/oracles/pharma_model_comparison_r452.json`
#
# Uses bundled base R `stats` only (no external CRAN packages).
#
# Usage:
#   Rscript crates/fit/tests/reference/d1_extended_fit_oracles.R

source("crates/testkit/reference/oracle_io.R")

ctl <- stats::nls.control(tol = 1e-8, maxiter = 1000L)

# ==============================================================================
# Part A: crates/fit/tests/oracles/non_nist_fitting_r452.json
# ==============================================================================
non_nist_path <- "crates/fit/tests/oracles/non_nist_fitting_r452.json"
cf_nn <- oracle_load_case_file(non_nist_path)

# 1. exponential_growth_noisy
{
  cid <- "exponential_growth_noisy"
  inp <- oracle_get_inputs(cf_nn, cid)
  x <- oracle_as_num_vec(inp$x)
  y <- 2.5 * exp(0.45 * x) + oracle_as_num_vec(inp$eps)
  fit <- stats::nls(y ~ Y0 * exp(k * x), start = list(Y0 = 2.5, k = 0.45), algorithm = "port", control = ctl)
  co <- summary(fit)$coefficients
  cf_nn <- oracle_set_expected(cf_nn, cid, co["Y0", 1L], "param.Y0.est")
  cf_nn <- oracle_set_expected(cf_nn, cid, co["Y0", 2L], "param.Y0.se")
  cf_nn <- oracle_set_expected(cf_nn, cid, co["k", 1L], "param.k.est")
  cf_nn <- oracle_set_expected(cf_nn, cid, co["k", 2L], "param.k.se")
  cf_nn <- oracle_set_expected(cf_nn, cid, as.numeric(stats::df.residual(fit)), "df")
  cf_nn <- oracle_set_expected(cf_nn, cid, sum(stats::residuals(fit)^2), "rss")
  cf_nn <- oracle_set_expected(cf_nn, cid, log(2) / co["k", 1L], "doubling_time")
}

# 2. one_site_specific_hill_noisy
{
  cid <- "one_site_specific_hill_noisy"
  inp <- oracle_get_inputs(cf_nn, cid)
  x <- oracle_as_num_vec(inp$x)
  y <- 140.0 * (x^1.65) / (4.2^1.65 + x^1.65) + oracle_as_num_vec(inp$eps)
  fit <- stats::nls(y ~ Bmax * (x^h) / (Kd^h + x^h), start = list(Bmax = 140, Kd = 4.2, h = 1.6), algorithm = "port", control = ctl)
  co <- summary(fit)$coefficients
  for (nm in c("Bmax", "Kd", "h")) {
    cf_nn <- oracle_set_expected(cf_nn, cid, co[nm, 1L], paste0("param.", nm, ".est"))
    cf_nn <- oracle_set_expected(cf_nn, cid, co[nm, 2L], paste0("param.", nm, ".se"))
  }
  cf_nn <- oracle_set_expected(cf_nn, cid, as.numeric(stats::df.residual(fit)), "df")
  cf_nn <- oracle_set_expected(cf_nn, cid, sum(stats::residuals(fit)^2), "rss")
}

# 3. mixed_model_inhibition_global
{
  cid <- "mixed_model_inhibition_global"
  inp <- oracle_get_inputs(cf_nn, cid)
  s_vec <- oracle_as_num_vec(inp$s)
  i_concs <- oracle_as_num_vec(inp$i_concs)
  base_err <- oracle_as_num_vec(inp$base_err)
  scales <- oracle_as_num_vec(inp$scales)
  mix_s <- rep(s_vec, times = length(i_concs))
  mix_i <- rep(i_concs, each = length(s_vec))
  mix_err <- rep(base_err, times = length(i_concs)) * rep(scales, each = length(s_vec))
  mix_y <- (115.0 * mix_s) / (5.5 * (1 + mix_i / 4.0) + mix_s * (1 + mix_i / (3.2 * 4.0))) + mix_err
  fit <- stats::nls(
    mix_y ~ (Vmax * mix_s) / (Km * (1 + mix_i / Ki) + mix_s * (1 + mix_i / (Alpha * Ki))),
    start = list(Vmax = 110, Km = 5.0, Ki = 4.0, Alpha = 3.0),
    algorithm = "port", control = ctl
  )
  co <- summary(fit)$coefficients
  for (nm in c("Vmax", "Km", "Ki", "Alpha")) {
    cf_nn <- oracle_set_expected(cf_nn, cid, co[nm, 1L], paste0("param.", nm, ".est"))
    cf_nn <- oracle_set_expected(cf_nn, cid, co[nm, 2L], paste0("param.", nm, ".se"))
  }
  cf_nn <- oracle_set_expected(cf_nn, cid, as.numeric(stats::df.residual(fit)), "df")
  cf_nn <- oracle_set_expected(cf_nn, cid, sum(stats::residuals(fit)^2), "rss")
}

# 4. linear_quadratic_survival_noisy
{
  cid <- "linear_quadratic_survival_noisy"
  inp <- oracle_get_inputs(cf_nn, cid)
  d <- oracle_as_num_vec(inp$d)
  y <- exp(-(0.28 * d + 0.035 * d^2)) + oracle_as_num_vec(inp$eps)
  fit <- stats::nls(y ~ exp(-(Alpha * d + Beta * d^2)), start = list(Alpha = 0.25, Beta = 0.03), algorithm = "port", control = ctl)
  co <- summary(fit)$coefficients
  cf_nn <- oracle_set_expected(cf_nn, cid, co["Alpha", 1L], "param.Alpha.est")
  cf_nn <- oracle_set_expected(cf_nn, cid, co["Alpha", 2L], "param.Alpha.se")
  cf_nn <- oracle_set_expected(cf_nn, cid, co["Beta", 1L], "param.Beta.est")
  cf_nn <- oracle_set_expected(cf_nn, cid, co["Beta", 2L], "param.Beta.se")
  cf_nn <- oracle_set_expected(cf_nn, cid, as.numeric(stats::df.residual(fit)), "df")
  cf_nn <- oracle_set_expected(cf_nn, cid, sum(stats::residuals(fit)^2), "rss")
  cf_nn <- oracle_set_expected(cf_nn, cid, co["Alpha", 1L] / co["Beta", 1L], "alpha_over_beta")
}

cf_nn$generator <- "crates/fit/tests/reference/d1_extended_fit_oracles.R"
cf_nn$notes <- "Noisy non-NIST stats::nls(..., algorithm='port') fitting oracles regenerated under pinned R 4.6.1 (R28.8)."
cf_nn <- oracle_record_versions(cf_nn)
oracle_save_case_file(non_nist_path, cf_nn)
cat(sprintf("Updated %s (R %s)\n", non_nist_path, cf_nn$versions[["R"]]))

# ==============================================================================
# Part B: crates/fit/tests/oracles/pharma_model_comparison_r452.json
# ==============================================================================
pharma_path <- "crates/fit/tests/oracles/pharma_model_comparison_r452.json"
cf_ph <- oracle_load_case_file(pharma_path)

# 1. competition_ki_1site_vs_2site
{
  cid <- "competition_ki_1site_vs_2site"
  inp <- oracle_get_inputs(cf_ph, cid)
  set <- oracle_get_settings(cf_ph, cid)
  sh <- log10(1 + as.numeric(set$hot_c) / as.numeric(set$hot_kd))
  log_comp <- seq(-12.0, -3.0, by = 0.5)
  err_ki <- oracle_as_num_vec(inp$err_ki)
  y_ki2 <- 150 + 1050 * (0.42 / (1 + 10^(log_comp - (log10(5e-10) + sh))) +
                         0.58 / (1 + 10^(log_comp - (log10(2e-7) + sh)))) + err_ki
  fit1 <- stats::nls(y_ki2 ~ Bottom + (Top - Bottom) / (1 + 10^(log_comp - (LogKi + sh))),
                     start = list(Bottom = 150, Top = 1200, LogKi = -8.0), algorithm = "port", control = ctl)
  fit2 <- stats::nls(y_ki2 ~ Bottom + (Top - Bottom) * (FractionHi / (1 + 10^(log_comp - (LogKiHi + sh))) +
                                                        (1 - FractionHi) / (1 + 10^(log_comp - (LogKiLo + sh)))),
                     start = list(Bottom = 150, Top = 1200, FractionHi = 0.4, LogKiHi = -9.3, LogKiLo = -6.7),
                     algorithm = "port", control = ctl)
  an <- stats::anova(fit1, fit2)
  c1 <- stats::coef(fit1); c2 <- stats::coef(fit2)
  cf_ph <- oracle_set_expected(cf_ph, cid, sum(stats::residuals(fit1)^2), "ki1.rss")
  cf_ph <- oracle_set_expected(cf_ph, cid, unname(c1["Bottom"]), "ki1.Bottom")
  cf_ph <- oracle_set_expected(cf_ph, cid, unname(c1["Top"]), "ki1.Top")
  cf_ph <- oracle_set_expected(cf_ph, cid, unname(c1["LogKi"]), "ki1.LogKi")
  cf_ph <- oracle_set_expected(cf_ph, cid, sum(stats::residuals(fit2)^2), "ki2.rss")
  cf_ph <- oracle_set_expected(cf_ph, cid, unname(c2["Bottom"]), "ki2.Bottom")
  cf_ph <- oracle_set_expected(cf_ph, cid, unname(c2["Top"]), "ki2.Top")
  cf_ph <- oracle_set_expected(cf_ph, cid, unname(c2["FractionHi"]), "ki2.FractionHi")
  cf_ph <- oracle_set_expected(cf_ph, cid, unname(c2["LogKiHi"]), "ki2.LogKiHi")
  cf_ph <- oracle_set_expected(cf_ph, cid, unname(c2["LogKiLo"]), "ki2.LogKiLo")
  cf_ph <- oracle_set_expected(cf_ph, cid, as.numeric(an$F[2L]), "f_stat")
  cf_ph <- oracle_set_expected(cf_ph, cid, as.numeric(an$`Pr(>F)`[2L]), "p_value")
}

# 2. rat43_4pl_vs_5pl_compare
{
  cid <- "rat43_4pl_vs_5pl_compare"
  inp <- oracle_get_inputs(cf_ph, cid)
  rat_y <- oracle_as_num_vec(inp$y)
  rat_x <- seq_along(rat_y)
  f4 <- stats::nls(rat_y ~ Top / (1 + 10^((LogEC50 - rat_x) * HillSlope)),
                   start = list(Top = 700, LogEC50 = 6.5, HillSlope = 0.3), algorithm = "port", control = ctl)
  f5 <- stats::nls(rat_y ~ Top / (1 + 10^(((LogEC50 + log10(2^(1 / S) - 1) / HillSlope) - rat_x) * HillSlope))^S,
                   start = list(Top = 700, LogEC50 = 6.5, HillSlope = 0.4, S = 0.5), algorithm = "port", control = ctl)
  an <- stats::anova(f4, f5)
  n_r <- length(rat_y)
  rss4 <- sum(stats::residuals(f4)^2); rss5 <- sum(stats::residuals(f5)^2)
  aicc4 <- n_r * log(rss4 / n_r) + 2 * 4 + 2 * 4 * 5 / (n_r - 4 - 1)
  aicc5 <- n_r * log(rss5 / n_r) + 2 * 5 + 2 * 5 * 6 / (n_r - 5 - 1)
  c5 <- stats::coef(f5)
  cf_ph <- oracle_set_expected(cf_ph, cid, rss4, "r4.rss")
  cf_ph <- oracle_set_expected(cf_ph, cid, rss5, "r5.rss")
  cf_ph <- oracle_set_expected(cf_ph, cid, unname(c5["Top"]), "r5.Top")
  cf_ph <- oracle_set_expected(cf_ph, cid, unname(c5["LogEC50"]), "r5.LogEC50")
  cf_ph <- oracle_set_expected(cf_ph, cid, unname(c5["HillSlope"]), "r5.HillSlope")
  cf_ph <- oracle_set_expected(cf_ph, cid, unname(c5["S"]), "r5.S")
  cf_ph <- oracle_set_expected(cf_ph, cid, as.numeric(an$F[2L]), "f_stat")
  cf_ph <- oracle_set_expected(cf_ph, cid, as.numeric(an$`Pr(>F)`[2L]), "p_value")
  cf_ph <- oracle_set_expected(cf_ph, cid, aicc4, "aicc_a")
  cf_ph <- oracle_set_expected(cf_ph, cid, aicc5, "aicc_b")
}

# 3. global_shared_3curve_decay
{
  cid <- "global_shared_3curve_decay"
  inp <- oracle_get_inputs(cf_ph, cid)
  t_gs <- seq(0, 15, by = 1.5)
  n_gs <- oracle_as_num_vec(inp$noise)
  gs_y <- c(
    7.5 + (130 - 7.5) * exp(-0.32 * t_gs) + n_gs,
    7.5 + (85  - 7.5) * exp(-0.32 * t_gs) - n_gs,
    7.5 + (48  - 7.5) * exp(-0.32 * t_gs) + n_gs
  )
  gs_t <- rep(t_gs, 3L)
  gs_g <- factor(rep(1:3, each = length(t_gs)))
  f_sh <- stats::nls(gs_y ~ Plateau + (Y0[gs_g] - Plateau) * exp(-K * gs_t),
                     start = list(Y0 = c(130, 85, 48), Plateau = 7.5, K = 0.32), algorithm = "port", control = ctl)
  f_in <- stats::nls(gs_y ~ Plateau[gs_g] + (Y0[gs_g] - Plateau[gs_g]) * exp(-K[gs_g] * gs_t),
                     start = list(Y0 = c(130, 85, 48), Plateau = c(7.5, 7.5, 7.5), K = c(0.32, 0.32, 0.32)),
                     algorithm = "port", control = ctl)
  an <- stats::anova(f_sh, f_in)
  co <- summary(f_sh)$coefficients
  cf_ph <- oracle_set_expected(cf_ph, cid, sum(stats::residuals(f_sh)^2), "shared.rss")
  cf_ph <- oracle_set_expected(cf_ph, cid, sum(stats::residuals(f_in)^2), "indep.rss")
  cf_ph <- oracle_set_expected(cf_ph, cid, co["Plateau", 1L], "Plateau.est")
  cf_ph <- oracle_set_expected(cf_ph, cid, co["Plateau", 2L], "Plateau.se")
  cf_ph <- oracle_set_expected(cf_ph, cid, co["K", 1L], "K.est")
  cf_ph <- oracle_set_expected(cf_ph, cid, co["K", 2L], "K.se")
  cf_ph <- oracle_set_expected(cf_ph, cid, as.numeric(an$F[2L]), "f_stat")
  cf_ph <- oracle_set_expected(cf_ph, cid, as.numeric(an$`Pr(>F)`[2L]), "p_value")
}

# 4. gaddum_schild_unity_vs_free
{
  cid <- "gaddum_schild_unity_vs_free"
  inp <- oracle_get_inputs(cf_ph, cid)
  log_ag <- seq(-10.0, -3.5, by = 0.5)
  ant_c <- c(0.0, 1e-8, 1e-7, 1e-6)
  sh_x <- rep(log_ag, times = 4L)
  sh_b <- rep(ant_c, each = length(log_ag))
  sh_err <- rep(oracle_as_num_vec(inp$base_err), times = 4L) * rep(c(1.0, -1.0, 0.9, -0.8), each = length(log_ag))
  dr_true <- ifelse(sh_b > 0, 1 + (sh_b * 10^8.2)^1.35, 1.0)
  sh_y <- 8.0 + (102.0 - 8.0) / (1 + 10^(((-7.8 + log10(dr_true)) - sh_x) * 1.15)) + sh_err
  f_u <- stats::nls(sh_y ~ Bottom + (Top - Bottom) / (1 + 10^((LogEC50 + ifelse(sh_b > 0, log10(1 + sh_b * 10^pA2), 0) - sh_x) * HillSlope)),
                    start = list(Bottom = 8, Top = 102, LogEC50 = -7.8, HillSlope = 1.15, pA2 = 8.2), algorithm = "port", control = ctl)
  f_f <- stats::nls(sh_y ~ Bottom + (Top - Bottom) / (1 + 10^((LogEC50 + ifelse(sh_b > 0, log10(1 + (sh_b * 10^pA2)^SchildSlope), 0) - sh_x) * HillSlope)),
                    start = list(Bottom = 8, Top = 102, LogEC50 = -7.8, HillSlope = 1.15, pA2 = 8.2, SchildSlope = 1.3), algorithm = "port", control = ctl)
  an <- stats::anova(f_u, f_f)
  cf_v <- stats::coef(f_f)
  cf_ph <- oracle_set_expected(cf_ph, cid, sum(stats::residuals(f_u)^2), "unity.rss")
  cf_ph <- oracle_set_expected(cf_ph, cid, sum(stats::residuals(f_f)^2), "free.rss")
  for (nm in c("Bottom", "Top", "LogEC50", "HillSlope", "pA2", "SchildSlope")) {
    cf_ph <- oracle_set_expected(cf_ph, cid, unname(cf_v[nm]), paste0("free.", nm))
  }
  cf_ph <- oracle_set_expected(cf_ph, cid, as.numeric(an$F[2L]), "f_stat")
  cf_ph <- oracle_set_expected(cf_ph, cid, as.numeric(an$`Pr(>F)`[2L]), "p_value")
}

# 5. noisy_4pl_nls
{
  cid <- "noisy_4pl_nls"
  inp <- oracle_get_inputs(cf_ph, cid)
  x <- oracle_as_num_vec(inp$x)
  y <- 12 + 88 / (1 + 10^((-6.5 - x) * 1.4)) + oracle_as_num_vec(inp$eps)
  fit <- stats::nls(y ~ Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - x) * HillSlope)),
                    start = list(Bottom = 12, Top = 100, LogEC50 = -6.5, HillSlope = 1.4))
  co <- summary(fit)$coefficients
  cf_ph <- oracle_set_expected(cf_ph, cid, sum(stats::residuals(fit)^2), "rss")
  for (nm in c("Bottom", "Top", "LogEC50", "HillSlope")) {
    cf_ph <- oracle_set_expected(cf_ph, cid, co[nm, 1L], paste0(nm, ".est"))
    cf_ph <- oracle_set_expected(cf_ph, cid, co[nm, 2L], paste0(nm, ".se"))
  }
}

# 6. noisy_michaelis_menten_nls
{
  cid <- "noisy_michaelis_menten_nls"
  inp <- oracle_get_inputs(cf_ph, cid)
  x <- oracle_as_num_vec(inp$x)
  y <- 120 * x / (6.5 + x) + oracle_as_num_vec(inp$eps)
  fit <- stats::nls(y ~ Vmax * x / (Km + x), start = list(Vmax = 120, Km = 6.5))
  co <- summary(fit)$coefficients
  cf_ph <- oracle_set_expected(cf_ph, cid, sum(stats::residuals(fit)^2), "rss")
  for (nm in c("Vmax", "Km")) {
    cf_ph <- oracle_set_expected(cf_ph, cid, co[nm, 1L], paste0(nm, ".est"))
    cf_ph <- oracle_set_expected(cf_ph, cid, co[nm, 2L], paste0(nm, ".se"))
  }
}

# 7. noisy_one_phase_decay_nls
{
  cid <- "noisy_one_phase_decay_nls"
  inp <- oracle_get_inputs(cf_ph, cid)
  x <- oracle_as_num_vec(inp$x)
  y <- 15 + 85 * exp(-0.35 * x) + oracle_as_num_vec(inp$eps)
  fit <- stats::nls(y ~ Plateau + (Y0 - Plateau) * exp(-K * x), start = list(Y0 = 100, Plateau = 15, K = 0.35))
  co <- summary(fit)$coefficients
  cf_ph <- oracle_set_expected(cf_ph, cid, sum(stats::residuals(fit)^2), "rss")
  for (nm in c("Y0", "Plateau", "K")) {
    cf_ph <- oracle_set_expected(cf_ph, cid, co[nm, 1L], paste0(nm, ".est"))
    cf_ph <- oracle_set_expected(cf_ph, cid, co[nm, 2L], paste0(nm, ".se"))
  }
}

cf_ph$generator <- "crates/fit/tests/reference/d1_extended_fit_oracles.R"
cf_ph$notes <- "Noisy pharma/kinetics stats::nls and model-comparison oracles regenerated under pinned R 4.6.1 (R28.8)."
cf_ph <- oracle_record_versions(cf_ph)
oracle_save_case_file(pharma_path, cf_ph)
cat(sprintf("Updated %s (R %s)\n", pharma_path, cf_ph$versions[["R"]]))
