# Independent R 4.6.1 D1 oracle generator for MANOVA, Scheffe post-hoc,
# Aalen-Johansen CIF (`survival::survfit`), no-competing-risks Gray vs `survival::survdiff`,
# CMH (`stats::mantelhaen.test`), and 1-covariate ANCOVA scale-invariance cases in
# `crates/stats/tests/oracles/manova_cmh_cif_oracles.json`.
#
# Uses ONLY bundled R `stats` and `survival` (zero `cmprsk` dependency).
#
# Run:
#   Rscript crates/stats/tests/reference/manova_cmh_cif_oracles.R [path/to/case_file.json]

source("crates/testkit/reference/oracle_io.R")
suppressPackageStartupMessages(library(survival))

args <- commandArgs(trailingOnly = TRUE)
out_path <- if (length(args) >= 1L) args[[1L]] else "crates/stats/tests/oracles/manova_cmh_cif_oracles.json"

cf <- oracle_load_case_file(out_path)
cf <- oracle_record_versions(cf, packages = c("stats", "survival"))

# ============================================================================
# §1. One-Way MANOVA (`stats::summary.manova` & `stats::summary.aov`)
# ============================================================================
inp1 <- oracle_get_inputs(cf, "manova_3group_3response")
Y1 <- cbind(oracle_as_num_vec(inp1$y1), oracle_as_num_vec(inp1$y2), oracle_as_num_vec(inp1$y3))
g1 <- factor(unlist(inp1$groups))
fit1 <- stats::manova(Y1 ~ g1)

for (entry in list(
  list(test = "Pillai", prefix = "pillai"),
  list(test = "Wilks", prefix = "wilks"),
  list(test = "Hotelling-Lawley", prefix = "hl"),
  list(test = "Roy", prefix = "roy")
)) {
  st <- summary(fit1, test = entry$test)$stats
  cf <- oracle_set_expected(cf, "manova_3group_3response", unname(st[1L, 2L]), paste0(entry$prefix, "_stat"))
  cf <- oracle_set_expected(cf, "manova_3group_3response", unname(st[1L, 3L]), paste0(entry$prefix, "_f"))
  cf <- oracle_set_expected(cf, "manova_3group_3response", unname(st[1L, 4L]), paste0(entry$prefix, "_df1"))
  cf <- oracle_set_expected(cf, "manova_3group_3response", unname(st[1L, 5L]), paste0(entry$prefix, "_df2"))
  cf <- oracle_set_expected(cf, "manova_3group_3response", unname(st[1L, 6L]), paste0(entry$prefix, "_p"))
}

saov1 <- stats::summary.aov(fit1)
cf <- oracle_set_expected(cf, "manova_3group_3response", unname(saov1[[1L]][1L, "Sum Sq"]), "univar_y1_ss_between")
cf <- oracle_set_expected(cf, "manova_3group_3response", unname(saov1[[1L]][2L, "Sum Sq"]), "univar_y1_ss_within")
cf <- oracle_set_expected(cf, "manova_3group_3response", unname(saov1[[1L]][1L, "F value"]), "univar_y1_f")
cf <- oracle_set_expected(cf, "manova_3group_3response", unname(saov1[[1L]][1L, "Pr(>F)"]), "univar_y1_p")
cf <- oracle_set_expected(cf, "manova_3group_3response", unname(saov1[[2L]][1L, "F value"]), "univar_y2_f")
cf <- oracle_set_expected(cf, "manova_3group_3response", unname(saov1[[2L]][1L, "Pr(>F)"]), "univar_y2_p")
cf <- oracle_set_expected(cf, "manova_3group_3response", unname(saov1[[3L]][1L, "F value"]), "univar_y3_f")
cf <- oracle_set_expected(cf, "manova_3group_3response", unname(saov1[[3L]][1L, "Pr(>F)"]), "univar_y3_p")

inp2 <- oracle_get_inputs(cf, "manova_2group_2response_hotelling_t2")
Y2 <- cbind(oracle_as_num_vec(inp2$y1), oracle_as_num_vec(inp2$y2))
g2 <- factor(unlist(inp2$groups))
st2 <- summary(stats::manova(Y2 ~ g2), test = "Wilks")$stats
cf <- oracle_set_expected(cf, "manova_2group_2response_hotelling_t2", unname(st2[1L, 3L]), "approx_f")
cf <- oracle_set_expected(cf, "manova_2group_2response_hotelling_t2", unname(st2[1L, 6L]), "p_value")

# ============================================================================
# §2. Scheffe (1953) Post-Hoc Comparisons (One-Way, RM, Welch, Factorial)
# ============================================================================
inp3 <- oracle_get_inputs(cf, "scheffe_one_way_unbalanced_4group")
set3 <- oracle_get_settings(cf, "scheffe_one_way_unbalanced_4group")
grps3 <- list(
  G1 = oracle_as_num_vec(inp3$g1),
  G2 = oracle_as_num_vec(inp3$g2),
  G3 = oracle_as_num_vec(inp3$g3),
  G4 = oracle_as_num_vec(inp3$g4)
)
y3 <- unlist(grps3, use.names = FALSE)
f3 <- factor(rep(names(grps3), lengths(grps3)), levels = names(grps3))
aov3 <- summary(stats::aov(y3 ~ f3))[[1L]]
mse3 <- aov3["Residuals", "Mean Sq"]
df3 <- aov3["Residuals", "Df"]
k3 <- length(grps3)
scheffe_pair <- function(a, b) {
  d <- mean(a) - mean(b)
  se <- sqrt(mse3 * (1 / length(a) + 1 / length(b)))
  p <- stats::pf((d / se)^2 / (k3 - 1), k3 - 1, df3, lower.tail = FALSE)
  hw <- sqrt((k3 - 1) * stats::qf(set3$confidence_level, k3 - 1, df3)) * se
  list(diff = d, p = p, lo = d - hw, hi = d + hw)
}
p12 <- scheffe_pair(grps3$G1, grps3$G2)
p13 <- scheffe_pair(grps3$G1, grps3$G3)
p23 <- scheffe_pair(grps3$G2, grps3$G3)
p34 <- scheffe_pair(grps3$G3, grps3$G4)
cf <- oracle_set_expected(cf, "scheffe_one_way_unbalanced_4group", p12$diff, "g1_g2_diff")
cf <- oracle_set_expected(cf, "scheffe_one_way_unbalanced_4group", p12$p, "g1_g2_p")
cf <- oracle_set_expected(cf, "scheffe_one_way_unbalanced_4group", p12$lo, "g1_g2_ci_lo")
cf <- oracle_set_expected(cf, "scheffe_one_way_unbalanced_4group", p12$hi, "g1_g2_ci_hi")
cf <- oracle_set_expected(cf, "scheffe_one_way_unbalanced_4group", p13$p, "g1_g3_p")
cf <- oracle_set_expected(cf, "scheffe_one_way_unbalanced_4group", p23$p, "g2_g3_p")
cf <- oracle_set_expected(cf, "scheffe_one_way_unbalanced_4group", p34$p, "g3_g4_p")

inp4 <- oracle_get_inputs(cf, "scheffe_rm_welch_factorial")
set4 <- oracle_get_settings(cf, "scheffe_rm_welch_factorial")
rm_mat <- oracle_as_num_matrix(inp4$rm_data)
t0 <- rm_mat[1L, ]
t1 <- rm_mat[2L, ]
d01 <- t0 - t1
se_gg <- stats::sd(d01) / sqrt(length(d01))
df_gg <- length(d01) - 1
p_gg <- stats::pf((mean(d01) / se_gg)^2 / 3, 3, df_gg, lower.tail = FALSE)
hw_gg <- sqrt(3 * stats::qf(set4$confidence_level, 3, df_gg)) * se_gg
cf <- oracle_set_expected(cf, "scheffe_rm_welch_factorial", p_gg, "rm_gg_t0_t1_p")
cf <- oracle_set_expected(cf, "scheffe_rm_welch_factorial", mean(d01) - hw_gg, "rm_gg_t0_t1_ci_lo")
cf <- oracle_set_expected(cf, "scheffe_rm_welch_factorial", mean(d01) + hw_gg, "rm_gg_t0_t1_ci_hi")

rm_df <- data.frame(
  y = as.numeric(t(rm_mat)),
  cond = factor(rep(paste0("T", 0:3), each = ncol(rm_mat))),
  subj = factor(rep(seq_len(ncol(rm_mat)), times = nrow(rm_mat)))
)
rm_aov <- summary(stats::aov(y ~ cond + Error(subj / cond), data = rm_df))
rm_res <- rm_aov[["Error: subj:cond"]][[1L]]
mse_sph <- rm_res["Residuals", "Mean Sq"]
df_sph <- rm_res["Residuals", "Df"]
se_sph <- sqrt(2 * mse_sph / ncol(rm_mat))
p_sph <- stats::pf((mean(d01) / se_sph)^2 / 3, 3, df_sph, lower.tail = FALSE)
hw_sph <- sqrt(3 * stats::qf(set4$confidence_level, 3, df_sph)) * se_sph
cf <- oracle_set_expected(cf, "scheffe_rm_welch_factorial", p_sph, "rm_sph_t0_t1_p")
cf <- oracle_set_expected(cf, "scheffe_rm_welch_factorial", mean(d01) - hw_sph, "rm_sph_t0_t1_ci_lo")
cf <- oracle_set_expected(cf, "scheffe_rm_welch_factorial", mean(d01) + hw_sph, "rm_sph_t0_t1_ci_hi")

wt <- stats::t.test(t0, t1, var.equal = FALSE)
t_w <- unname(wt$statistic)
df_w <- unname(wt$parameter)
se_w <- unname(wt$stderr)
p_w <- stats::pf((t_w^2) / 3, 3, df_w, lower.tail = FALSE)
hw_w <- sqrt(3 * stats::qf(set4$confidence_level, 3, df_w)) * se_w
cf <- oracle_set_expected(cf, "scheffe_rm_welch_factorial", p_w, "welch_t0_t1_p")
cf <- oracle_set_expected(cf, "scheffe_rm_welch_factorial", mean(t0) - mean(t1) - hw_w, "welch_t0_t1_ci_lo")
cf <- oracle_set_expected(cf, "scheffe_rm_welch_factorial", mean(t0) - mean(t1) + hw_w, "welch_t0_t1_ci_hi")

fac_r1 <- oracle_as_num_matrix(inp4$fac_r1)
fac_r2 <- oracle_as_num_matrix(inp4$fac_r2)
fac_y <- c(as.numeric(t(fac_r1)), as.numeric(t(fac_r2)))
fac_row <- factor(rep(c("R1", "R2"), each = 12))
fac_col <- factor(rep(rep(c("C1", "C2", "C3"), each = 4), times = 2))
fac_aov <- summary(stats::aov(fac_y ~ fac_row * fac_col))[[1L]]
ms_fac <- fac_aov["Residuals", "Mean Sq"]
df_fac <- fac_aov["Residuals", "Df"]
t_fac <- (mean(fac_r1[1L, ]) - mean(fac_r1[2L, ])) / sqrt(ms_fac * (1 / 4 + 1 / 4))
p_fac <- stats::pf((t_fac^2) / 5, 5, df_fac, lower.tail = FALSE)
cf <- oracle_set_expected(cf, "scheffe_rm_welch_factorial", p_fac, "factorial_preselected_p")

# ============================================================================
# §3. Competing-Risks Aalen-Johansen CIF (`survival::survfit`) & `survdiff`
# ============================================================================
inp5 <- oracle_get_inputs(cf, "cif_aalen_johansen_two_arm")
fit_a <- survival::survfit(survival::Surv(oracle_as_num_vec(inp5$arm_a_time), factor(unlist(inp5$arm_a_status))) ~ 1)
fit_b <- survival::survfit(survival::Surv(oracle_as_num_vec(inp5$arm_b_time), factor(unlist(inp5$arm_b_status))) ~ 1)
la <- nrow(fit_a$pstate)
lb <- nrow(fit_b$pstate)
ca1 <- match("1", fit_a$states)
ca2 <- match("2", fit_a$states)
cb1 <- match("1", fit_b$states)
cb2 <- match("2", fit_b$states)
cf <- oracle_set_expected(cf, "cif_aalen_johansen_two_arm", unname(fit_a$pstate[la, ca1]), "arm_a_cif_primary")
cf <- oracle_set_expected(cf, "cif_aalen_johansen_two_arm", unname(fit_a$std.err[la, ca1]), "arm_a_se_primary")
cf <- oracle_set_expected(cf, "cif_aalen_johansen_two_arm", unname(fit_a$pstate[la, ca2]), "arm_a_cif_competing")
cf <- oracle_set_expected(cf, "cif_aalen_johansen_two_arm", unname(fit_a$std.err[la, ca2]), "arm_a_se_competing")
cf <- oracle_set_expected(cf, "cif_aalen_johansen_two_arm", unname(fit_b$pstate[lb, cb1]), "arm_b_cif_primary")
cf <- oracle_set_expected(cf, "cif_aalen_johansen_two_arm", unname(fit_b$std.err[lb, cb1]), "arm_b_se_primary")
cf <- oracle_set_expected(cf, "cif_aalen_johansen_two_arm", unname(fit_b$pstate[lb, cb2]), "arm_b_cif_competing")
cf <- oracle_set_expected(cf, "cif_aalen_johansen_two_arm", unname(fit_b$std.err[lb, cb2]), "arm_b_se_competing")

inp6 <- oracle_get_inputs(cf, "gray_no_competing_matches_survdiff")
t_km <- c(oracle_as_num_vec(inp6$g1_time), oracle_as_num_vec(inp6$g2_time), oracle_as_num_vec(inp6$g3_time))
s_km <- c(oracle_as_num_vec(inp6$g1_status), oracle_as_num_vec(inp6$g2_status), oracle_as_num_vec(inp6$g3_status))
g_km <- factor(c(rep("1", length(inp6$g1_time)), rep("2", length(inp6$g2_time)), rep("3", length(inp6$g3_time))))
sd0 <- survival::survdiff(survival::Surv(t_km, s_km) ~ g_km, rho = 0)
sd1 <- survival::survdiff(survival::Surv(t_km, s_km) ~ g_km, rho = 1)
# rho = -1 weights later differences more (Gray 1988, eq. 3.2); survdiff's S(t-)^rho weight accepts it.
sdm1 <- survival::survdiff(survival::Surv(t_km, s_km) ~ g_km, rho = -1)
df_km <- length(sd0$n) - 1
cf <- oracle_set_expected(cf, "gray_no_competing_matches_survdiff", unname(sd0$chisq), "rho0_chi2")
cf <- oracle_set_expected(cf, "gray_no_competing_matches_survdiff", stats::pchisq(sd0$chisq, df_km, lower.tail = FALSE), "rho0_p")
cf <- oracle_set_expected(cf, "gray_no_competing_matches_survdiff", as.numeric(df_km), "rho0_df")
cf <- oracle_set_expected(cf, "gray_no_competing_matches_survdiff", unname(sd1$chisq), "rho1_chi2")
cf <- oracle_set_expected(cf, "gray_no_competing_matches_survdiff", stats::pchisq(sd1$chisq, df_km, lower.tail = FALSE), "rho1_p")
cf <- oracle_set_expected(cf, "gray_no_competing_matches_survdiff", unname(sdm1$chisq), "rho_neg1_chi2")
cf <- oracle_set_expected(cf, "gray_no_competing_matches_survdiff", stats::pchisq(sdm1$chisq, df_km, lower.tail = FALSE), "rho_neg1_p")

# ============================================================================
# §4. Stratified 2x2xK CMH (`stats::mantelhaen.test`)
# ============================================================================
inp7 <- oracle_get_inputs(cf, "cmh_2x2x3_mantelhaen")
set7 <- oracle_get_settings(cf, "cmh_2x2x3_mantelhaen")
strata_mat <- oracle_as_num_matrix(inp7$strata)
k7 <- nrow(strata_mat)
arr <- array(0, dim = c(2, 2, k7))
for (k in seq_len(k7)) {
  arr[1, 1, k] <- strata_mat[k, 1]
  arr[1, 2, k] <- strata_mat[k, 2]
  arr[2, 1, k] <- strata_mat[k, 3]
  arr[2, 2, k] <- strata_mat[k, 4]
}
mh_cc <- stats::mantelhaen.test(arr, correct = TRUE, conf.level = set7$confidence_level)
mh_nc <- stats::mantelhaen.test(arr, correct = FALSE, conf.level = set7$confidence_level)
cf <- oracle_set_expected(cf, "cmh_2x2x3_mantelhaen", unname(mh_cc$statistic), "chi2_corrected")
cf <- oracle_set_expected(cf, "cmh_2x2x3_mantelhaen", unname(mh_cc$p.value), "p_corrected")
cf <- oracle_set_expected(cf, "cmh_2x2x3_mantelhaen", unname(mh_nc$statistic), "chi2_uncorrected")
cf <- oracle_set_expected(cf, "cmh_2x2x3_mantelhaen", unname(mh_nc$p.value), "p_uncorrected")
cf <- oracle_set_expected(cf, "cmh_2x2x3_mantelhaen", unname(mh_cc$estimate), "common_or")
cf <- oracle_set_expected(cf, "cmh_2x2x3_mantelhaen", unname(mh_cc$conf.int[1L]), "common_or_ci_lo")
cf <- oracle_set_expected(cf, "cmh_2x2x3_mantelhaen", unname(mh_cc$conf.int[2L]), "common_or_ci_hi")

# ============================================================================
# §5. 1-Covariate ANCOVA Scale Invariance (`drop1`, `predict`, `lm`, `anova`)
# ============================================================================
inp8 <- oracle_get_inputs(cf, "ancova_covariate_scale_invariance_1cov")
df8 <- data.frame(
  g = factor(unlist(inp8$group_idx)),
  x = oracle_as_num_vec(inp8$x),
  y = oracle_as_num_vec(inp8$y)
)
fit8 <- stats::lm(y ~ g + x, data = df8)
d8 <- stats::drop1(fit8, ~ ., test = "F")
s8 <- summary(fit8)
emm8 <- stats::predict(fit8, newdata = data.frame(g = factor(0, levels = levels(df8$g)), x = mean(df8$x)))
hom8 <- stats::anova(fit8, stats::lm(y ~ g * x, data = df8))
cf <- oracle_set_expected(cf, "ancova_covariate_scale_invariance_1cov", unname(d8["g", "F value"]), "group_f")
cf <- oracle_set_expected(cf, "ancova_covariate_scale_invariance_1cov", unname(emm8), "emm_ctrl")
cf <- oracle_set_expected(cf, "ancova_covariate_scale_invariance_1cov", unname(s8$coefficients["x", "Estimate"]), "slope")
cf <- oracle_set_expected(cf, "ancova_covariate_scale_invariance_1cov", unname(s8$coefficients["x", "Std. Error"]), "slope_se")
cf <- oracle_set_expected(cf, "ancova_covariate_scale_invariance_1cov", unname(hom8[2L, "F"]), "homogeneity_f")

oracle_save_case_file(out_path, cf)
cat(sprintf("Updated %s (%d cases)\n", out_path, length(cf$cases)))

# ============================================================================
# §6. Gray (1988) Eq. (2.5) Competing Risks & Breslow-Day/Tarone Homogeneity
#     (`manova_cmh_cif.json`) — pure Base R, zero `cmprsk`
# ============================================================================
leg_path <- "crates/stats/tests/oracles/manova_cmh_cif.json"
cf_leg <- oracle_load_case_file(leg_path)
cf_leg$generator <- "crates/stats/tests/reference/manova_cmh_cif_oracles.R"
cf_leg$notes <- "Gray (1988) eq. (2.5) competing-risks test and Breslow-Day/Tarone (1985) homogeneity oracles regenerated under pinned R 4.6.1 via manova_cmh_cif_oracles.R (zero cmprsk dependency)."
cf_leg$versions <- NULL
cf_leg <- oracle_record_versions(cf_leg, packages = c("stats", "survival"))

gray_test_r <- function(arms, cause = 1L, rho = 0) {
  k <- length(arms)
  ts <- sort(unique(unlist(lapply(arms, function(a) a$t[a$s != 0L]))))
  m <- length(ts)
  Y <- D1 <- D2 <- Sprev <- F1prev <- F1cur <- F2prev <- matrix(0, k, m)
  for (g in seq_len(k)) {
    a <- arms[[g]]
    s_km <- 1; f1 <- 0; f2 <- 0
    for (j in seq_len(m)) {
      tj <- ts[j]
      y <- sum(a$t >= tj)
      d1 <- sum(a$t == tj & a$s == cause)
      d2 <- sum(a$t == tj & a$s != 0L & a$s != cause)
      Y[g, j] <- y; D1[g, j] <- d1; D2[g, j] <- d2
      Sprev[g, j] <- s_km; F1prev[g, j] <- f1; F2prev[g, j] <- f2
      if (y > 0) {
        f1 <- f1 + s_km * d1 / y
        f2 <- f2 + s_km * d2 / y
        s_km <- s_km * (1 - (d1 + d2) / y)
      }
      F1cur[g, j] <- f1
    }
  }
  R <- matrix(0, k, m); Rpool <- D1pool <- F1pool_prev <- numeric(m)
  sp <- 1; fp <- 0
  for (j in seq_len(m)) {
    yp <- sum(Y[, j]); d1p <- sum(D1[, j]); d2p <- sum(D2[, j])
    for (g in seq_len(k)) if (Y[g, j] > 0 && Sprev[g, j] > 0) R[g, j] <- Y[g, j] * (1 - F1prev[g, j]) / Sprev[g, j]
    Rpool[j] <- sum(R[, j]); D1pool[j] <- d1p; F1pool_prev[j] <- fp
    if (yp > 0) { fp <- fp + sp * d1p / yp; sp <- sp * (1 - (d1p + d2p) / yp) }
  }
  w <- pmax(0, 1 - F1pool_prev)^rho
  dlam <- ifelse(Rpool > 0, D1pool / Rpool, 0)
  score <- sapply(seq_len(k), function(g) sum(w * (D1[g, ] - R[g, ] * dlam)))
  covm <- matrix(0, k, k)
  for (l in seq_len(k)) {
    dm <- matrix(0, k, m); run <- numeric(k)
    for (j in rev(seq_len(m))) {
      dm[, j] <- run
      if (Rpool[j] > 0 && D1pool[j] > 0 && (1 - F1pool_prev[j]) > 0) {
        fu <- w[j] * R[l, j] * dlam[j] / (1 - F1pool_prev[j])
        for (i in seq_len(k)) run[i] <- run[i] + fu * ((i == l) - R[i, j] / Rpool[j])
      }
    }
    for (j in seq_len(m)) {
      if (Y[l, j] <= 0) next
      a <- b <- numeric(k)
      for (i in seq_len(k)) {
        dir <- if (Rpool[j] > 0) w[j] * ((i == l) - R[i, j] / Rpool[j]) else 0
        a[i] <- dir - (F2prev[l, j] / Y[l, j]) * dm[i, j]
        b[i] <- -((1 - F1cur[l, j]) / Y[l, j]) * dm[i, j]
      }
      v1 <- if (Rpool[j] > 1 && D1pool[j] > 0) R[l, j] * dlam[j] * (Rpool[j] - D1pool[j]) / (Rpool[j] - 1) else if (Rpool[j] > 0 && D1pool[j] > 0) R[l, j] * dlam[j] else 0
      v2 <- if (Y[l, j] > 1 && D2[l, j] > 0) D2[l, j] * (Y[l, j] - D2[l, j]) / (Y[l, j] - 1) else D2[l, j]
      covm <- covm + v1 * tcrossprod(a) + v2 * tcrossprod(b)
    }
  }
  chi2 <- score[1L]^2 / covm[1L, 1L]
  c(chi2 = chi2, p = stats::pchisq(chi2, df = 1, lower.tail = FALSE))
}

inp_g <- oracle_get_inputs(cf_leg, "gray_k_sample_competing_risks_two_arm")
cr_arms <- list(
  data.frame(t = oracle_as_num_vec(inp_g$arm_a_time), s = as.integer(oracle_as_num_vec(inp_g$arm_a_status))),
  data.frame(t = oracle_as_num_vec(inp_g$arm_b_time), s = as.integer(oracle_as_num_vec(inp_g$arm_b_status)))
)
g_p0 <- gray_test_r(cr_arms, cause = 1L, rho = 0)
g_p1 <- gray_test_r(cr_arms, cause = 1L, rho = 1)
g_c0 <- gray_test_r(cr_arms, cause = 2L, rho = 0)
cf_leg <- oracle_set_expected(cf_leg, "gray_k_sample_competing_risks_two_arm", unname(g_p0["chi2"]), "primary_rho0_chi2")
cf_leg <- oracle_set_expected(cf_leg, "gray_k_sample_competing_risks_two_arm", 1.0, "primary_rho0_df")
cf_leg <- oracle_set_expected(cf_leg, "gray_k_sample_competing_risks_two_arm", unname(g_p0["p"]), "primary_rho0_p")
cf_leg <- oracle_set_expected(cf_leg, "gray_k_sample_competing_risks_two_arm", unname(g_c0["chi2"]), "competing_rho0_chi2")
cf_leg <- oracle_set_expected(cf_leg, "gray_k_sample_competing_risks_two_arm", unname(g_c0["p"]), "competing_rho0_p")
cf_leg <- oracle_set_expected(cf_leg, "gray_k_sample_competing_risks_two_arm", 1.0, "primary_rho1_df")
cf_leg <- oracle_set_expected(cf_leg, "gray_k_sample_competing_risks_two_arm", unname(g_p1["chi2"]), "primary_rho1_chi2")
cf_leg <- oracle_set_expected(cf_leg, "gray_k_sample_competing_risks_two_arm", unname(g_p1["p"]), "primary_rho1_p")

# Breslow-Day (1980) & Tarone (1985) homogeneity test
inp_bd <- oracle_get_inputs(cf_leg, "cmh_breslow_day_tarone_homogeneity")
strata_mat <- oracle_as_num_matrix(inp_bd$strata)
K <- nrow(strata_mat)
arr_cmh <- array(0, dim = c(2L, 2L, K))
for (k in seq_len(K)) {
  arr_cmh[, , k] <- matrix(strata_mat[k, ], nrow = 2L, ncol = 2L, byrow = TRUE)
}
or_mh <- unname(stats::mantelhaen.test(arr_cmh, correct = FALSE)$estimate)
a_vec <- strata_mat[, 1L]; b_vec <- strata_mat[, 2L]
c_vec <- strata_mat[, 3L]; d_vec <- strata_mat[, 4L]
n1_vec <- a_vec + b_vec; n2_vec <- c_vec + d_vec; m1_vec <- a_vec + c_vec; N_vec <- n1_vec + n2_vec
e_vec <- numeric(K); v_vec <- numeric(K)
for (k in seq_len(K)) {
  # Solve a*(N - n1 - m1 + a) / ((n1 - a)*(m1 - a)) = or_mh
  A_q <- or_mh - 1
  B_q <- -((n1_vec[k] + m1_vec[k]) * or_mh + (n2_vec[k] - m1_vec[k]))
  C_q <- or_mh * n1_vec[k] * m1_vec[k]
  e_k <- if (abs(A_q) < 1e-14) -C_q / B_q else (-B_q - sqrt(B_q^2 - 4 * A_q * C_q)) / (2 * A_q)
  e_vec[k] <- e_k
  v_vec[k] <- 1 / (1 / e_k + 1 / (n1_vec[k] - e_k) + 1 / (m1_vec[k] - e_k) + 1 / (n2_vec[k] - m1_vec[k] + e_k))
}
bd_chi2 <- sum((a_vec - e_vec)^2 / v_vec)
bd_tarone <- bd_chi2 - (sum(a_vec) - sum(e_vec))^2 / sum(v_vec)
cf_leg <- oracle_set_expected(cf_leg, "cmh_breslow_day_tarone_homogeneity", bd_chi2, "breslow_day_chi2")
cf_leg <- oracle_set_expected(cf_leg, "cmh_breslow_day_tarone_homogeneity", bd_tarone, "breslow_day_tarone_chi2")
cf_leg <- oracle_set_expected(cf_leg, "cmh_breslow_day_tarone_homogeneity", as.numeric(K - 1L), "breslow_day_df")
cf_leg <- oracle_set_expected(cf_leg, "cmh_breslow_day_tarone_homogeneity", stats::pchisq(bd_tarone, df = K - 1L, lower.tail = FALSE), "breslow_day_tarone_p")

oracle_save_case_file(leg_path, cf_leg)
cat(sprintf("Updated %s (%d cases)\n", leg_path, length(cf_leg$cases)))
