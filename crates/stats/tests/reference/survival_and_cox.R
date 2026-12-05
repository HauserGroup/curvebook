# Domain oracle generator for Survival, Kaplan-Meier, RMST, Schoenfeld PH, and Cox PH.
#
# Uses bundled R 4.6.1 (`survival`, `stats`) and `crates/testkit/reference/oracle_io.R`
# with zero external CRAN dependencies.
#
# Usage (from repository root):
#   Rscript crates/stats/tests/reference/survival_and_cox.R [path/to/survival_and_cox.json]

source("crates/testkit/reference/oracle_io.R")
suppressPackageStartupMessages(library(survival))

args <- commandArgs(trailingOnly = TRUE)
target_path <- if (length(args) >= 1L) args[[1L]] else "crates/stats/tests/oracles/survival_and_cox.json"

cf <- oracle_load_case_file(target_path)

as_opt_num <- function(x) {
  vapply(x, function(el) if (is.null(el)) NA_real_ else as.numeric(el), numeric(1L))
}

as_bool_int <- function(x) {
  as.integer(as.logical(unlist(x, use.names = FALSE)))
}

# ============================================================================
# 1. cox_complete_case_droplevels_efron
# ============================================================================
{
  cid <- "cox_complete_case_droplevels_efron"
  inp <- oracle_get_inputs(cf, cid)
  df <- data.frame(
    time = oracle_as_num_vec(inp$time),
    event = as.integer(oracle_as_num_vec(inp$event)),
    arm = factor(unlist(inp$arm, use.names = FALSE), levels = c("A", "B", "C")),
    x = as_opt_num(inp$x)
  )
  cc <- df[stats::complete.cases(df), ]
  cc$arm <- droplevels(cc$arm)
  fit <- survival::coxph(survival::Surv(time, event) ~ arm + x, data = cc, ties = "efron")
  co <- summary(fit)$coefficients
  cf <- oracle_set_expected(cf, cid, unname(co["armB", "coef"]), "beta_arm")
  cf <- oracle_set_expected(cf, cid, unname(co["armB", "se(coef)"]), "se_arm")
  cf <- oracle_set_expected(cf, cid, unname(co["x", "coef"]), "beta_x")
  cf <- oracle_set_expected(cf, cid, unname(co["x", "se(coef)"]), "se_x")
  cf <- oracle_set_expected(cf, cid, -2 * fit$loglik[2L] + 2 * length(stats::coef(fit)), "aic")
}

# ============================================================================
# 2 & 3. Two-cohort O/E, Mantel-Haenszel (Greenland-Robins), and Peto HR
# ============================================================================
compute_two_cohort_hr <- function(cf, cid) {
  inp <- oracle_get_inputs(cf, cid)
  st <- oracle_get_settings(cf, cid)
  t_a <- oracle_as_num_vec(inp$time_a)
  e_a <- as_bool_int(inp$event_a)
  t_b <- oracle_as_num_vec(inp$time_b)
  e_b <- as_bool_int(inp$event_b)
  z <- stats::qnorm(1 - (1 - as.numeric(st$confidence_percent) / 100) / 2)

  grp <- factor(c(rep("A", length(t_a)), rep("B", length(t_b))), levels = c("A", "B"))
  sd <- survival::survdiff(survival::Surv(c(t_a, t_b), c(e_a, e_b)) ~ grp, rho = 0)
  o_a <- unname(sd$obs[1L]); o_b <- unname(sd$obs[2L])
  e_exp_a <- unname(sd$exp[1L]); e_exp_b <- unname(sd$exp[2L])
  v_lr <- unname(sd$var[1L, 1L])

  # Log-rank O/E HR and Berry, Kitchin & Mock (1991) CI
  oe_hr <- (o_a / e_exp_a) / (o_b / e_exp_b)
  oe_se <- sqrt(1 / e_exp_a + 1 / e_exp_b)
  oe_ci <- exp(log(oe_hr) + c(-1, 1) * z * oe_se)

  # Peto one-step HR and CI
  peto_log <- (o_a - e_exp_a) / v_lr
  peto_hr <- exp(peto_log)
  peto_ci <- exp(peto_log + c(-1, 1) * z / sqrt(v_lr))

  # Mantel-Haenszel stratified event-time rate ratio & Greenland-Robins (1985) variance
  ev_times <- sort(unique(c(t_a[e_a == 1L], t_b[e_b == 1L])))
  r_num <- 0; s_den <- 0; g_sum <- 0
  for (tt in ev_times) {
    n_a <- sum(t_a >= tt); n_b <- sum(t_b >= tt)
    d_a <- sum(t_a == tt & e_a == 1L); d_b <- sum(t_b == tt & e_b == 1L)
    n_tot <- n_a + n_b; d_tot <- d_a + d_b
    if (n_tot > 0 && d_tot > 0) {
      r_num <- r_num + d_a * n_b / n_tot
      s_den <- s_den + d_b * n_a / n_tot
      g_sum <- g_sum + d_tot * n_a * n_b / (n_tot^2)
    }
  }
  mh_hr <- r_num / s_den
  mh_se <- sqrt(g_sum / (r_num * s_den))
  mh_ci <- exp(log(mh_hr) + c(-1, 1) * z * mh_se)

  cf <- oracle_set_expected(cf, cid, oe_hr, "log_rank_hr")
  cf <- oracle_set_expected(cf, cid, oe_ci[1L], "log_rank_ci_lo")
  cf <- oracle_set_expected(cf, cid, oe_ci[2L], "log_rank_ci_hi")
  cf <- oracle_set_expected(cf, cid, mh_hr, "mantel_haenszel_hr")
  cf <- oracle_set_expected(cf, cid, mh_ci[1L], "mantel_haenszel_ci_lo")
  cf <- oracle_set_expected(cf, cid, mh_ci[2L], "mantel_haenszel_ci_hi")
  cf <- oracle_set_expected(cf, cid, peto_hr, "peto_one_step_hr")
  cf <- oracle_set_expected(cf, cid, peto_ci[1L], "peto_one_step_ci_lo")
  cf <- oracle_set_expected(cf, cid, peto_ci[2L], "peto_one_step_ci_hi")
  cf
}

cf <- compute_two_cohort_hr(cf, "two_cohort_hr_within_arm_ties_ci95")
cf <- compute_two_cohort_hr(cf, "two_cohort_hr_cross_arm_ties_ci90")

# ============================================================================
# 4 & 5. Schoenfeld proportional-hazards score tests (survival::cox.zph)
# ============================================================================
{
  cid <- "schoenfeld_ph_untied_efron"
  inp <- oracle_get_inputs(cf, cid)
  df <- data.frame(
    time = oracle_as_num_vec(inp$time),
    event = as_bool_int(inp$event),
    x1 = oracle_as_num_vec(inp$x1),
    x2 = oracle_as_num_vec(inp$x2)
  )
  fit <- survival::coxph(survival::Surv(time, event) ~ x1 + x2, data = df, ties = "efron")
  z_km <- survival::cox.zph(fit, transform = "km")$table
  z_rk <- survival::cox.zph(fit, transform = "rank")$table
  cf <- oracle_set_expected(cf, cid, unname(z_km["x1", "p"]), "km.x1_p")
  cf <- oracle_set_expected(cf, cid, unname(z_km["x2", "p"]), "km.x2_p")
  cf <- oracle_set_expected(cf, cid, unname(z_km["GLOBAL", "chisq"]), "km.global_chi2")
  cf <- oracle_set_expected(cf, cid, unname(z_km["GLOBAL", "p"]), "km.global_p")
  cf <- oracle_set_expected(cf, cid, unname(z_rk["x1", "p"]), "rank.x1_p")
  cf <- oracle_set_expected(cf, cid, unname(z_rk["x2", "p"]), "rank.x2_p")
  cf <- oracle_set_expected(cf, cid, unname(z_rk["GLOBAL", "chisq"]), "rank.global_chi2")
  cf <- oracle_set_expected(cf, cid, unname(z_rk["GLOBAL", "p"]), "rank.global_p")
}

{
  cid <- "schoenfeld_ph_tied_breslow_and_efron"
  inp <- oracle_get_inputs(cf, cid)
  df <- data.frame(
    time = oracle_as_num_vec(inp$time),
    event = as_bool_int(inp$event),
    x = oracle_as_num_vec(inp$x)
  )
  for (tie in c("breslow", "efron")) {
    fit <- survival::coxph(survival::Surv(time, event) ~ x, data = df, ties = tie)
    z_km <- survival::cox.zph(fit, transform = "km")$table
    z_rk <- survival::cox.zph(fit, transform = "rank")$table
    cf <- oracle_set_expected(cf, cid, unname(z_km["GLOBAL", "chisq"]), paste0(tie, ".km_global_chi2"))
    cf <- oracle_set_expected(cf, cid, unname(z_km["GLOBAL", "p"]), paste0(tie, ".km_global_p"))
    cf <- oracle_set_expected(cf, cid, unname(z_rk["GLOBAL", "chisq"]), paste0(tie, ".rank_global_chi2"))
    cf <- oracle_set_expected(cf, cid, unname(z_rk["GLOBAL", "p"]), paste0(tie, ".rank_global_p"))
  }
}

# ============================================================================
# 6. cox_result_sheet_ties_and_efron_baseline
# ============================================================================
{
  cid <- "cox_result_sheet_ties_and_efron_baseline"
  inp <- oracle_get_inputs(cf, cid)
  cox_df <- data.frame(
    time = oracle_as_num_vec(inp$time),
    status = as.integer(oracle_as_num_vec(inp$status)),
    regimen = factor(unlist(inp$regimen, use.names = FALSE), levels = c("ArmA", "Control", "ArmB")),
    biomarker = as_opt_num(inp$biomarker)
  )
  for (tie in c("efron", "breslow", "exact")) {
    fit <- survival::coxph(survival::Surv(time, status) ~ regimen + biomarker, data = cox_df, ties = tie)
    s <- summary(fit)
    cf <- oracle_set_expected(cf, cid, unname(s$logtest[["test"]]), paste0(tie, ".lr_chi2"))
    cf <- oracle_set_expected(cf, cid, unname(s$logtest[["pvalue"]]), paste0(tie, ".lr_p"))
    cf <- oracle_set_expected(cf, cid, unname(s$coefficients[, "coef"]), paste0(tie, ".beta"))
    cf <- oracle_set_expected(cf, cid, unname(s$coefficients[, "se(coef)"]), paste0(tie, ".se"))
    cf <- oracle_set_expected(cf, cid, unname(s$coefficients[, "z"]), paste0(tie, ".wald_z"))
    cf <- oracle_set_expected(cf, cid, unname(s$coefficients[, "Pr(>|z|)"]), paste0(tie, ".p"))
    cf <- oracle_set_expected(cf, cid, unname(s$coefficients[, "exp(coef)"]), paste0(tie, ".hr"))
    cf <- oracle_set_expected(cf, cid, unname(s$conf.int[, "lower .95"]), paste0(tie, ".hr_ci_lo"))
    cf <- oracle_set_expected(cf, cid, unname(s$conf.int[, "upper .95"]), paste0(tie, ".hr_ci_hi"))
  }
  fit_efron <- survival::coxph(survival::Surv(time, status) ~ regimen + biomarker, data = cox_df, ties = "efron")
  cc <- cox_df[stats::complete.cases(cox_df), ]
  mm <- stats::model.matrix(fit_efron)
  design_means <- colMeans(mm)
  cf <- oracle_set_expected(cf, cid, unname(design_means), "design_means")
  mm_df <- data.frame(time = cc$time, status = cc$status, x1 = mm[, 1L], x2 = mm[, 2L], x3 = mm[, 3L])
  fit_design <- survival::coxph(survival::Surv(time, status) ~ x1 + x2 + x3, data = mm_df, ties = "efron")
  means_df <- data.frame(x1 = unname(design_means[1L]), x2 = unname(design_means[2L]), x3 = unname(design_means[3L]))
  sf_efron <- survival::survfit(fit_design, newdata = means_df)
  ev_idx <- sf_efron$n.event > 0
  cf <- oracle_set_expected(cf, cid, sf_efron$time[ev_idx], "efron.baseline_times")
  cf <- oracle_set_expected(cf, cid, sf_efron$cumhaz[ev_idx], "efron.baseline_cumhaz")
  cf <- oracle_set_expected(cf, cid, sf_efron$surv[ev_idx], "efron.baseline_surv")
}

# ============================================================================
# 7-11. Cox formula (reduced/full, Efron/Breslow, profile CI, nested LRT,
#       covariate profiles, Cox-Snell) & KM median ratio / reverse KM
# ============================================================================
cox_profile_ci <- function(df, xmat, ties = "efron", level = 0.95) {
  p <- ncol(xmat)
  fit0 <- survival::coxph(survival::Surv(df$time, df$status) ~ xmat, ties = ties)
  ll_max <- fit0$loglik[2L]
  beta_hat <- unname(stats::coef(fit0))
  se_hat <- sqrt(diag(stats::vcov(fit0)))
  thresh <- ll_max - 0.5 * stats::qchisq(level, df = 1)
  lo <- numeric(p); hi <- numeric(p)
  for (j in seq_len(p)) {
    prof_diff <- function(b_j) {
      off <- b_j * xmat[, j]
      if (p == 1L) {
        f <- survival::coxph(survival::Surv(df$time, df$status) ~ offset(off), ties = ties)
        return(f$loglik[1L] - thresh)
      }
      x_rest <- xmat[, -j, drop = FALSE]
      f <- survival::coxph(survival::Surv(df$time, df$status) ~ x_rest + offset(off), ties = ties)
      f$loglik[2L] - thresh
    }
    step <- max(se_hat[j], 0.1)
    lb <- beta_hat[j] - 2 * step
    while (prof_diff(lb) > 0) lb <- lb - 2 * step
    ub <- beta_hat[j] + 2 * step
    while (prof_diff(ub) > 0) ub <- ub + 2 * step
    lo[j] <- stats::uniroot(prof_diff, c(lb, beta_hat[j]), tol = 1e-11)$root
    hi[j] <- stats::uniroot(prof_diff, c(beta_hat[j], ub), tol = 1e-11)$root
  }
  cbind(lo = lo, hi = hi)
}

set_cox_summary <- function(cf, cid, fit, prof_ci = NULL) {
  s <- summary(fit)
  co <- s$coefficients
  beta <- unname(co[, "coef"])
  se <- unname(co[, "se(coef)"])
  hr <- exp(beta)
  n_ev <- fit$nevent
  k <- length(beta)
  aic_cox <- -2 * fit$loglik[2L] + 2 * k
  aicc_events <- aic_cox + (2 * k * (k + 1)) / (n_ev - k - 1)
  cf <- oracle_set_expected(cf, cid, beta, "beta")
  cf <- oracle_set_expected(cf, cid, se, "se")
  cf <- oracle_set_expected(cf, cid, unname(co[, "z"]), "wald_z")
  cf <- oracle_set_expected(cf, cid, unname(co[, "Pr(>|z|)"]), "p")
  cf <- oracle_set_expected(cf, cid, hr, "hr")
  cf <- oracle_set_expected(cf, cid, hr * se, "se_hr_delta")
  cf <- oracle_set_expected(cf, cid, unname(s$conf.int[, "lower .95"]), "hr_wald_ci95_lo")
  cf <- oracle_set_expected(cf, cid, unname(s$conf.int[, "upper .95"]), "hr_wald_ci95_hi")
  cf <- oracle_set_expected(cf, cid, stats::cov2cor(stats::vcov(fit)), "param_corr_matrix")
  cf <- oracle_set_expected(cf, cid, unname(s$logtest[["test"]]), "lr_chi2")
  cf <- oracle_set_expected(cf, cid, unname(s$logtest[["pvalue"]]), "lr_p")
  cf <- oracle_set_expected(cf, cid, fit$loglik[1L], "loglik_null")
  cf <- oracle_set_expected(cf, cid, fit$loglik[2L], "loglik_model")
  cf <- oracle_set_expected(cf, cid, aic_cox, "aic")
  cf <- oracle_set_expected(cf, cid, aicc_events, "aicc_by_events")
  if (!is.null(prof_ci)) {
    cf <- oracle_set_expected(cf, cid, unname(prof_ci[, "lo"]), "beta_profile_ci95_lo")
    cf <- oracle_set_expected(cf, cid, unname(prof_ci[, "hi"]), "beta_profile_ci95_hi")
    cf <- oracle_set_expected(cf, cid, exp(unname(prof_ci[, "lo"])), "hr_profile_ci95_lo")
    cf <- oracle_set_expected(cf, cid, exp(unname(prof_ci[, "hi"])), "hr_profile_ci95_hi")
  }
  cf
}

{
  inp <- oracle_get_inputs(cf, "cox_formula_reduced_efron")
  cox_df <- data.frame(
    time = oracle_as_num_vec(inp$time),
    status = as.integer(oracle_as_num_vec(inp$status)),
    arm = factor(unlist(inp$arm, use.names = FALSE), levels = c("Ctrl", "Drug")),
    biomarker = oracle_as_num_vec(inp$biomarker),
    age = oracle_as_num_vec(inp$age)
  )
  cox_red_efron <- survival::coxph(survival::Surv(time, status) ~ arm + biomarker, data = cox_df, ties = "efron")
  cox_full_efron <- survival::coxph(survival::Surv(time, status) ~ arm + biomarker + I(sqrt(age)) + arm:biomarker, data = cox_df, ties = "efron")
  cox_full_breslow <- survival::coxph(survival::Surv(time, status) ~ arm + biomarker + I(sqrt(age)) + arm:biomarker, data = cox_df, ties = "breslow")
  prof_ci <- cox_profile_ci(cox_df, stats::model.matrix(cox_full_efron), ties = "efron", level = 0.95)

  cf <- set_cox_summary(cf, "cox_formula_reduced_efron", cox_red_efron, NULL)
  cf <- set_cox_summary(cf, "cox_formula_full_efron", cox_full_efron, prof_ci)
  cf <- set_cox_summary(cf, "cox_formula_full_breslow", cox_full_breslow, NULL)

  # Nested LRT, covariate profiles, and Cox-Snell residuals on cox_formula_full_efron
  nest_chi2 <- 2 * (cox_full_efron$loglik[2L] - cox_red_efron$loglik[2L])
  nest_df <- as.integer(length(stats::coef(cox_full_efron)) - length(stats::coef(cox_red_efron)))
  cf <- oracle_set_expected(cf, "cox_formula_full_efron", nest_chi2, "nested.chi2")
  cf <- oracle_set_expected(cf, "cox_formula_full_efron", nest_df, "nested.df")
  cf <- oracle_set_expected(cf, "cox_formula_full_efron", stats::pchisq(nest_chi2, df = nest_df, lower.tail = FALSE), "nested.p_value")

  cox_profiles <- data.frame(
    arm = factor(c("Ctrl", "Drug"), levels = c("Ctrl", "Drug")),
    biomarker = c(1.5, 3.0),
    age = c(49, 64)
  )
  sf_prof <- survival::survfit(cox_full_efron, newdata = cox_profiles)
  ev_mask <- sf_prof$n.event > 0
  cf <- oracle_set_expected(cf, "cox_formula_full_efron", sf_prof$time[ev_mask], "profile.event_times")
  cf <- oracle_set_expected(cf, "cox_formula_full_efron", unname(sf_prof$surv[ev_mask, 1L]), "profile.surv_profile0")
  cf <- oracle_set_expected(cf, "cox_formula_full_efron", unname(sf_prof$surv[ev_mask, 2L]), "profile.surv_profile1")
  cf <- oracle_set_expected(cf, "cox_formula_full_efron", unname(sf_prof$cumhaz[ev_mask, 1L]), "profile.cumhaz_profile0")
  cf <- oracle_set_expected(cf, "cox_formula_full_efron", unname(sf_prof$cumhaz[ev_mask, 2L]), "profile.cumhaz_profile1")

  r_mart <- unname(stats::residuals(cox_full_efron, type = "martingale"))
  r_cs <- cox_df$status - r_mart
  cf <- oracle_set_expected(cf, "cox_formula_full_efron", r_mart, "residuals.martingale")
  cf <- oracle_set_expected(cf, "cox_formula_full_efron", r_cs, "residuals.cox_snell")

  # KM median & ratio
  km_arms <- survival::survfit(survival::Surv(time, status) ~ arm, data = cox_df, conf.type = "log-log")
  km_tab <- summary(km_arms)$table
  med_ctrl <- unname(km_tab["arm=Ctrl", "median"])
  med_drug <- unname(km_tab["arm=Drug", "median"])
  cf <- oracle_set_expected(cf, "km_median_and_ratio", med_ctrl, "ctrl_median")
  cf <- oracle_set_expected(cf, "km_median_and_ratio", unname(c(km_tab["arm=Ctrl", "0.95LCL"], km_tab["arm=Ctrl", "0.95UCL"])), "ctrl_ci95")
  cf <- oracle_set_expected(cf, "km_median_and_ratio", med_drug, "drug_median")
  cf <- oracle_set_expected(cf, "km_median_and_ratio", unname(c(km_tab["arm=Drug", "0.95LCL"], km_tab["arm=Drug", "0.95UCL"])), "drug_ci95")
  cf <- oracle_set_expected(cf, "km_median_and_ratio", med_ctrl / med_drug, "ratio_ctrl_over_drug")
  cf <- oracle_set_expected(cf, "km_median_and_ratio", med_drug / med_ctrl, "ratio_drug_over_ctrl")

  # Reverse-KM median follow-up
  rev_all <- summary(survival::survfit(survival::Surv(time, 1L - status) ~ 1, data = cox_df, conf.type = "log-log"))$table
  rev_arms <- summary(survival::survfit(survival::Surv(time, 1L - status) ~ arm, data = cox_df, conf.type = "log-log"))$table
  cf <- oracle_set_expected(cf, "reverse_km_median_followup", unname(rev_all["median"]), "overall_median")
  cf <- oracle_set_expected(cf, "reverse_km_median_followup", unname(rev_arms["arm=Ctrl", "median"]), "ctrl_median")
  cf <- oracle_set_expected(cf, "reverse_km_median_followup", unname(rev_arms["arm=Drug", "median"]), "drug_median")
  cf <- oracle_set_expected(cf, "reverse_km_median_followup", unname(rev_all["0.95LCL"]), "overall_ci95_lo")
  cf <- oracle_set_expected(cf, "reverse_km_median_followup", unname(rev_arms["arm=Ctrl", "0.95LCL"]), "ctrl_ci95_lo")
  cf <- oracle_set_expected(cf, "reverse_km_median_followup", unname(rev_arms["arm=Drug", "0.95LCL"]), "drug_ci95_lo")
}

# ============================================================================
# 12 & 13. RMST per-group and two-cohort comparison (survival::survfit rmean)
# ============================================================================
compute_rmst_case <- function(cf, cid) {
  inp <- oracle_get_inputs(cf, cid)
  st <- oracle_get_settings(cf, cid)
  t_a <- oracle_as_num_vec(inp$time_a); e_a <- as_bool_int(inp$event_a)
  t_b <- oracle_as_num_vec(inp$time_b); e_b <- as_bool_int(inp$event_b)
  tau <- as.numeric(st$tau)
  z <- stats::qnorm(1 - (1 - as.numeric(st$confidence_percent) / 100) / 2)

  tb_a <- summary(survival::survfit(survival::Surv(t_a, e_a) ~ 1), rmean = tau)$table
  tb_b <- summary(survival::survfit(survival::Surv(t_b, e_b) ~ 1), rmean = tau)$table
  mu_a <- unname(tb_a["rmean"]); se_a <- unname(tb_a["se(rmean)"])
  mu_b <- unname(tb_b["rmean"]); se_b <- unname(tb_b["se(rmean)"])
  diff <- mu_a - mu_b
  diff_se <- sqrt(se_a^2 + se_b^2)
  diff_p <- 2 * stats::pnorm(-abs(diff / diff_se))
  ratio <- mu_a / mu_b
  log_se <- sqrt((se_a / mu_a)^2 + (se_b / mu_b)^2)
  ratio_ci <- exp(log(ratio) + c(-1, 1) * z * log_se)
  ratio_p <- 2 * stats::pnorm(-abs(log(ratio) / log_se))

  cf <- oracle_set_expected(cf, cid, mu_a, "rmst_a")
  cf <- oracle_set_expected(cf, cid, se_a, "se_a")
  cf <- oracle_set_expected(cf, cid, mu_a - z * se_a, "ci_a_lo")
  cf <- oracle_set_expected(cf, cid, mu_a + z * se_a, "ci_a_hi")
  cf <- oracle_set_expected(cf, cid, mu_b, "rmst_b")
  cf <- oracle_set_expected(cf, cid, se_b, "se_b")
  cf <- oracle_set_expected(cf, cid, mu_b - z * se_b, "ci_b_lo")
  cf <- oracle_set_expected(cf, cid, mu_b + z * se_b, "ci_b_hi")
  cf <- oracle_set_expected(cf, cid, diff, "diff")
  cf <- oracle_set_expected(cf, cid, diff_se, "diff_se")
  cf <- oracle_set_expected(cf, cid, diff - z * diff_se, "diff_ci_lo")
  cf <- oracle_set_expected(cf, cid, diff + z * diff_se, "diff_ci_hi")
  cf <- oracle_set_expected(cf, cid, diff_p, "diff_p")
  cf <- oracle_set_expected(cf, cid, ratio, "ratio")
  cf <- oracle_set_expected(cf, cid, ratio_ci[1L], "ratio_ci_lo")
  cf <- oracle_set_expected(cf, cid, ratio_ci[2L], "ratio_ci_hi")
  cf <- oracle_set_expected(cf, cid, ratio_p, "ratio_p")
  cf
}

cf <- compute_rmst_case(cf, "rmst_two_cohort_tau12_ci95")
cf <- compute_rmst_case(cf, "rmst_two_cohort_tau10_ci90")

cf <- oracle_record_versions(cf, packages = c("stats", "survival"))
oracle_save_case_file(target_path, cf)
cat(sprintf("Updated %s (%d cases)\n", target_path, length(cf$cases)))

# ============================================================================
# §8. Brookmeyer-Crowley CIs, Tied Separation Cox, Multi-Status Strata
#     (`survival_legacy_r452.json`)
# ============================================================================
leg_path <- "crates/stats/tests/oracles/survival_legacy_r452.json"
cf_leg <- oracle_load_case_file(leg_path)
cf_leg$generator <- "crates/stats/tests/reference/survival_and_cox.R"
cf_leg$notes <- "Brookmeyer-Crowley median CIs, tied-separation Cox PH, and multi-status stratified log-rank oracles regenerated under pinned R 4.6.1 via survival_and_cox.R."
cf_leg$versions <- NULL
cf_leg <- oracle_record_versions(cf_leg, packages = c("stats", "survival"))

bc_median_ci <- function(time, event, conf_type, conf_int) {
  fit <- survival::survfit(survival::Surv(time, as.integer(event)) ~ 1, conf.type = conf_type, conf.int = conf_int)
  q <- stats::quantile(fit, probs = 0.5)
  lo <- if (is.na(q$lower[1L])) NULL else unname(as.numeric(q$lower[1L]))
  hi <- if (is.na(q$upper[1L])) NULL else unname(as.numeric(q$upper[1L]))
  list(lo, hi)
}

inp_bc <- oracle_get_inputs(cf_leg, "brookmeyer_crowley_confidence_levels")
t_bc <- oracle_as_num_vec(inp_bc$time)
e_bc <- as.logical(unlist(inp_bc$event))
cf_leg <- oracle_set_expected(cf_leg, "brookmeyer_crowley_confidence_levels", bc_median_ci(t_bc, e_bc, "plain", 0.90), "plain_90_ci")
cf_leg <- oracle_set_expected(cf_leg, "brookmeyer_crowley_confidence_levels", bc_median_ci(t_bc, e_bc, "plain", 0.95), "plain_95_ci")
cf_leg <- oracle_set_expected(cf_leg, "brookmeyer_crowley_confidence_levels", bc_median_ci(t_bc, e_bc, "log-log", 0.80), "loglog_80_ci")
cf_leg <- oracle_set_expected(cf_leg, "brookmeyer_crowley_confidence_levels", bc_median_ci(t_bc, e_bc, "log-log", 0.90), "loglog_90_ci")

inp_s0 <- oracle_get_inputs(cf_leg, "brookmeyer_crowley_s_zero_edge_cases")
cf_leg <- oracle_set_expected(cf_leg, "brookmeyer_crowley_s_zero_edge_cases", bc_median_ci(oracle_as_num_vec(inp_s0$all4_time), as.logical(unlist(inp_s0$all4_event)), "plain", 0.95), "all4_plain_95_ci")
cf_leg <- oracle_set_expected(cf_leg, "brookmeyer_crowley_s_zero_edge_cases", bc_median_ci(oracle_as_num_vec(inp_s0$all6_time), as.logical(unlist(inp_s0$all6_event)), "plain", 0.95), "all6_plain_95_ci")
cf_leg <- oracle_set_expected(cf_leg, "brookmeyer_crowley_s_zero_edge_cases", bc_median_ci(oracle_as_num_vec(inp_s0$all6_time), as.logical(unlist(inp_s0$all6_event)), "log-log", 0.95), "all6_loglog_95_ci")
cf_leg <- oracle_set_expected(cf_leg, "brookmeyer_crowley_s_zero_edge_cases", bc_median_ci(oracle_as_num_vec(inp_s0$last_only_time), as.logical(unlist(inp_s0$last_only_event)), "plain", 0.95), "last_only_plain_95_ci")

inp_sep <- oracle_get_inputs(cf_leg, "cox_tied_separation_breslow_efron")
df_sep <- data.frame(time = oracle_as_num_vec(inp_sep$time), event = as.integer(as.logical(unlist(inp_sep$event))), x = oracle_as_num_vec(inp_sep$x))
fit_sep_b <- survival::coxph(survival::Surv(time, event) ~ x, data = df_sep, ties = "breslow")
fit_sep_e <- survival::coxph(survival::Surv(time, event) ~ x, data = df_sep, ties = "efron")
cf_leg <- oracle_set_expected(cf_leg, "cox_tied_separation_breslow_efron", unname(stats::coef(fit_sep_b)[1L]), "breslow_beta")
cf_leg <- oracle_set_expected(cf_leg, "cox_tied_separation_breslow_efron", unname(stats::coef(fit_sep_e)[1L]), "efron_beta")

inp_mv <- oracle_get_inputs(cf_leg, "mv_km_multi_status_strata")
t_mv <- oracle_as_num_vec(inp_mv$time)
os_ev <- as.integer(oracle_as_num_vec(inp_mv$os) == 1)
pfs_ev <- as.integer(oracle_as_num_vec(inp_mv$pfs) == 1)
arm_f <- factor(unlist(inp_mv$arm))
stg_f <- factor(unlist(inp_mv$stage))
four_f <- interaction(arm_f, stg_f, drop = TRUE)
sd_4_os <- survival::survdiff(survival::Surv(t_mv, os_ev) ~ four_f)
sd_4_pfs <- survival::survdiff(survival::Surv(t_mv, pfs_ev) ~ four_f)
sd_2_os <- survival::survdiff(survival::Surv(t_mv, os_ev) ~ arm_f)
sd_2_pfs <- survival::survdiff(survival::Surv(t_mv, pfs_ev) ~ arm_f)
cf_leg <- oracle_set_expected(cf_leg, "mv_km_multi_status_strata", unname(sd_4_os$chisq), "four_strata.os_logrank_chi2")
cf_leg <- oracle_set_expected(cf_leg, "mv_km_multi_status_strata", unname(sd_4_os$pvalue), "four_strata.os_logrank_p")
cf_leg <- oracle_set_expected(cf_leg, "mv_km_multi_status_strata", unname(sd_4_pfs$chisq), "four_strata.pfs_logrank_chi2")
cf_leg <- oracle_set_expected(cf_leg, "mv_km_multi_status_strata", unname(sd_4_pfs$pvalue), "four_strata.pfs_logrank_p")
cf_leg <- oracle_set_expected(cf_leg, "mv_km_multi_status_strata", unname(sd_2_os$chisq), "two_arm.os_logrank_chi2")
cf_leg <- oracle_set_expected(cf_leg, "mv_km_multi_status_strata", unname(sd_2_os$pvalue), "two_arm.os_logrank_p")
cf_leg <- oracle_set_expected(cf_leg, "mv_km_multi_status_strata", unname(sd_2_pfs$chisq), "two_arm.pfs_logrank_chi2")
cf_leg <- oracle_set_expected(cf_leg, "mv_km_multi_status_strata", unname(sd_2_pfs$pvalue), "two_arm.pfs_logrank_p")

oracle_save_case_file(leg_path, cf_leg)
cat(sprintf("Updated %s (%d cases)\n", leg_path, length(cf_leg$cases)))
