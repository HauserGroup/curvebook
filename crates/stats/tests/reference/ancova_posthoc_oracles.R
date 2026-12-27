# Independent R 4.6.1 D1 oracle generator for General ANCOVA, One-Way ANOVA
# Duncan & Holm-Bonferroni, and `stats::p.adjust` multiplicity cases in
# `crates/stats/tests/oracles/ancova_posthoc_oracles.json`.
#
# Uses only bundled base R `stats`.
#
# Run:
#   Rscript crates/stats/tests/reference/ancova_posthoc_oracles.R [path/to/case_file.json]

source("crates/testkit/reference/oracle_io.R")

args <- commandArgs(trailingOnly = TRUE)
out_path <- if (length(args) >= 1L) args[[1L]] else "crates/stats/tests/oracles/ancova_posthoc_oracles.json"

cf <- oracle_load_case_file(out_path)
cf <- oracle_record_versions(cf, packages = c("stats"))

# ============================================================================
# §1. General ANCOVA (3 groups x 2 covariates, unbalanced n = 18)
# ============================================================================
inp1 <- oracle_get_inputs(cf, "ancova_general_3group_2cov")
set1 <- oracle_get_settings(cf, "ancova_general_3group_2cov")
lvls <- unlist(set1$levels)
anc_c <- data.frame(
  grp = factor(unlist(inp1$group), levels = lvls),
  x1 = oracle_as_num_vec(inp1$x1),
  x2 = oracle_as_num_vec(inp1$x2),
  y = oracle_as_num_vec(inp1$y)
)
anc_c$x1c <- anc_c$x1 - mean(anc_c$x1)
anc_c$x2c <- anc_c$x2 - mean(anc_c$x2)

fit_add <- stats::lm(y ~ grp + x1c + x2c, data = anc_c)
s_add <- summary(fit_add)
d_add <- stats::drop1(fit_add, ~ ., test = "F")
hom_add <- stats::anova(fit_add, stats::lm(y ~ grp * (x1c + x2c), data = anc_c))
t1_add <- stats::anova(stats::lm(y ~ x1c + x2c + grp, data = anc_c))

nd <- data.frame(grp = factor(lvls, levels = lvls), x1c = 0, x2c = 0)
pr_nd <- stats::predict(fit_add, newdata = nd, se.fit = TRUE)
X_nd <- stats::model.matrix(~ grp + x1c + x2c, data = nd)
V_add <- stats::vcov(fit_add)
pair_idx <- list(c(1L, 2L), c(1L, 3L), c(2L, 3L))
emm_diffs <- emm_ses <- emm_raw_p <- numeric(3)
for (k in seq_along(pair_idx)) {
  i <- pair_idx[[k]][1L]; j <- pair_idx[[k]][2L]
  dvec <- X_nd[i, ] - X_nd[j, ]
  emm_diffs[k] <- sum(dvec * stats::coef(fit_add))
  emm_ses[k] <- sqrt(as.numeric(t(dvec) %*% V_add %*% dvec))
  emm_raw_p[k] <- 2 * stats::pt(-abs(emm_diffs[k]) / emm_ses[k], df = s_add$df[2L])
}
emm_holm <- stats::p.adjust(emm_raw_p, method = "holm")

cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(s_add$sigma^2), "residual_ms")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", as.numeric(s_add$df[2L]), "residual_df")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(s_add$r.squared), "r_squared")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(d_add["grp", "F value"]), "type3_group_f")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(d_add["grp", "Pr(>F)"]), "type3_group_p")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(s_add$coefficients["x1c", "Estimate"]), "x1_slope")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(s_add$coefficients["x1c", "Std. Error"]), "x1_slope_se")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(s_add$coefficients["x2c", "Estimate"]), "x2_slope")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(s_add$coefficients["x2c", "Std. Error"]), "x2_slope_se")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(pr_nd$fit), "emm")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(pr_nd$se.fit), "emm_se")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(hom_add[2L, "F"]), "homogeneity_f")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(hom_add[2L, "Pr(>F)"]), "homogeneity_p")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(emm_diffs), "pair_diff")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(emm_ses), "pair_se")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(emm_holm), "pair_holm_p")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(t1_add["grp", "F value"]), "type1_group_f")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(t1_add["x1c", "Sum Sq"]), "type1_x1_ss")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(t1_add["x2c", "Sum Sq"]), "type1_x2_ss")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(t1_add["grp", "Sum Sq"]), "type1_group_ss")
cf <- oracle_set_expected(cf, "ancova_general_3group_2cov", unname(t1_add["Residuals", "Sum Sq"]), "type1_resid_ss")

# ============================================================================
# §2. One-Way ANOVA + Duncan & Holm-Bonferroni (4 groups x 5 obs)
# ============================================================================
inp2 <- oracle_get_inputs(cf, "one_way_anova_duncan_and_holm_4group")
d_grp <- list(
  A = oracle_as_num_vec(inp2$a),
  B = oracle_as_num_vec(inp2$b),
  C = oracle_as_num_vec(inp2$c),
  D = oracle_as_num_vec(inp2$d)
)
dy <- unlist(d_grp, use.names = FALSE)
dg <- factor(rep(names(d_grp), lengths(d_grp)), levels = names(d_grp))
daov <- summary(stats::aov(dy ~ dg))[[1L]]
mse_d <- daov["Residuals", "Mean Sq"]
df_d <- daov["Residuals", "Df"]
ms_d <- sapply(d_grp, mean)
ns_d <- lengths(d_grp)

raw_d <- numeric(6)
k_i <- 1L
for (i in 1:3) for (j in (i + 1L):4L) {
  se_ij <- sqrt(mse_d * (1 / ns_d[i] + 1 / ns_d[j]))
  raw_d[k_i] <- 2 * stats::pt(-abs(ms_d[i] - ms_d[j]) / se_ij, df = df_d)
  k_i <- k_i + 1L
}
cf <- oracle_set_expected(cf, "one_way_anova_duncan_and_holm_4group", unname(stats::p.adjust(raw_d, "holm")), "holm_p")

ord_d <- order(ms_d)
p_dunc <- matrix(1, 4, 4)
for (span in 4:2) {
  for (lo in 1:(5 - span)) {
    hi <- lo + span - 1L
    ii <- ord_d[lo]; jj <- ord_d[hi]
    q_s <- abs(ms_d[jj] - ms_d[ii]) / sqrt(0.5 * mse_d * (1 / ns_d[ii] + 1 / ns_d[jj]))
    rp <- 1 - (1 - stats::ptukey(q_s, span, df_d, lower.tail = FALSE))^(1 / (span - 1))
    adj <- rp
    if (lo > 1) adj <- max(adj, p_dunc[lo - 1L, hi])
    if (hi < 4) adj <- max(adj, p_dunc[lo, hi + 1L])
    p_dunc[lo, hi] <- adj
  }
}
pos_d <- integer(4)
pos_d[ord_d] <- 1:4
dunc_vec <- numeric(6)
k_i <- 1L
for (i in 1:3) for (j in (i + 1L):4L) {
  dunc_vec[k_i] <- p_dunc[min(pos_d[i], pos_d[j]), max(pos_d[i], pos_d[j])]
  k_i <- k_i + 1L
}
cf <- oracle_set_expected(cf, "one_way_anova_duncan_and_holm_4group", unname(dunc_vec), "duncan_p")

# ============================================================================
# §3. `stats::p.adjust` Multiplicity Oracles (unsorted ties & Neuhaus 1992)
# ============================================================================
for (cid in c("p_adjust_unsorted_with_ties", "p_adjust_neuhaus_1992_scrambled")) {
  raw_p <- oracle_as_num_vec(oracle_get_inputs(cf, cid)$raw)
  cf <- oracle_set_expected(cf, cid, unname(stats::p.adjust(raw_p, method = "bonferroni")), "bonferroni")
  cf <- oracle_set_expected(cf, cid, unname(stats::p.adjust(raw_p, method = "holm")), "holm")
  cf <- oracle_set_expected(cf, cid, unname(stats::p.adjust(raw_p, method = "BH")), "bh")
  cf <- oracle_set_expected(cf, cid, unname(stats::p.adjust(raw_p, method = "BY")), "by")
}

oracle_save_case_file(out_path, cf)
cat(sprintf("Updated %s (%d cases)\n", out_path, length(cf$cases)))

# ============================================================================
# §4. Unit-Test ANCOVA, Duncan/Holm Multiplicity & Kendall tau-b
#     (`unit_oracles.json`)
# ============================================================================
u_path <- "crates/stats/tests/oracles/unit_oracles.json"
cf_u <- oracle_load_case_file(u_path)
cf_u$generator <- "crates/stats/tests/reference/ancova_posthoc_oracles.R"
cf_u$notes <- "Unit-test ANCOVA, Duncan/Holm multiplicity, and Kendall tau-b oracles regenerated under pinned R 4.6.1 via ancova_posthoc_oracles.R."
cf_u$versions <- NULL
cf_u <- oracle_record_versions(cf_u, packages = c("stats"))

# 4.1 Single-covariate unbalanced ANCOVA
inp_u1 <- oracle_get_inputs(cf_u, "ancova_single_covariate_unbalanced")
lv1 <- unlist(inp_u1$group_levels)
df_u1 <- data.frame(
  g = factor(lv1[as.integer(unlist(inp_u1$group_indices)) + 1L], levels = lv1),
  x = oracle_as_num_vec(inp_u1$x),
  y = oracle_as_num_vec(inp_u1$y)
)
m1_add <- stats::lm(y ~ g + x, data = df_u1)
s1_add <- summary(m1_add)
d1_add <- stats::drop1(m1_add, ~ ., test = "F")
t1_u1 <- stats::anova(stats::lm(y ~ x + g, data = df_u1))
hom1 <- stats::anova(m1_add, stats::lm(y ~ g * x, data = df_u1))
nd1 <- data.frame(g = factor(lv1, levels = lv1), x = rep(mean(df_u1$x), length(lv1)))
pr1 <- stats::predict(m1_add, newdata = nd1, se.fit = TRUE)
tcrit1 <- stats::qt(0.975, df = s1_add$df[2L])
X_nd1 <- stats::model.matrix(~ g + x, data = nd1)
V1 <- stats::vcov(m1_add)
p1_diffs <- numeric(3); p1_ses <- numeric(3); p1_raw <- numeric(3)
kk <- 1L
for (i in 1:2) for (j in (i + 1L):3L) {
  dv <- X_nd1[i, ] - X_nd1[j, ]
  p1_diffs[kk] <- sum(dv * stats::coef(m1_add))
  p1_ses[kk] <- sqrt(as.numeric(t(dv) %*% V1 %*% dv))
  p1_raw[kk] <- 2 * stats::pt(-abs(p1_diffs[kk]) / p1_ses[kk], df = s1_add$df[2L])
  kk <- kk + 1L
}
p1_holm <- stats::p.adjust(p1_raw, "holm")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(s1_add$r.squared), "r_squared")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(s1_add$adj.r.squared), "adjusted_r_squared")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", sum(stats::residuals(m1_add)^2), "ss_error")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", as.numeric(s1_add$df[2L]), "df_error")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", s1_add$sigma^2, "ms_error")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(d1_add["g", "Sum of Sq"]), "group_type3_ss")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(d1_add["g", "F value"]), "group_type3_f")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(d1_add["g", "Pr(>F)"]), "group_type3_p")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(d1_add["x", "Sum of Sq"]), "x_type3_ss")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(d1_add["x", "F value"]), "x_type3_f")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(d1_add["x", "Pr(>F)"]), "x_type3_p")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(s1_add$coefficients["x", "Estimate"]), "x_slope")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(s1_add$coefficients["x", "Std. Error"]), "x_se")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(hom1[2L, "Sum of Sq"]), "homogeneity_ss")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(hom1[2L, "Df"]), "homogeneity_df1")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(hom1[2L, "Res.Df"]), "homogeneity_df2")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(hom1[2L, "F"]), "homogeneity_f")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(hom1[2L, "Pr(>F)"]), "homogeneity_p")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(pr1$fit[1L]), "emm_ctrl")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(pr1$se.fit[1L]), "emm_ctrl_se")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(pr1$fit[1L] - tcrit1 * pr1$se.fit[1L]), "emm_ctrl_ci_lo")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(pr1$fit[1L] + tcrit1 * pr1$se.fit[1L]), "emm_ctrl_ci_hi")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(pr1$fit[2L]), "emm_low")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(pr1$se.fit[2L]), "emm_low_se")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(pr1$fit[3L]), "emm_high")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(pr1$se.fit[3L]), "emm_high_se")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", p1_diffs[1L], "pair_01_diff")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", p1_ses[1L], "pair_01_se")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", p1_holm[1L], "pair_01_holm_p")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", p1_diffs[2L], "pair_02_diff")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", p1_holm[2L], "pair_02_holm_p")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(t1_u1["x", "Sum Sq"]), "x_type1_ss")
cf_u <- oracle_set_expected(cf_u, "ancova_single_covariate_unbalanced", unname(t1_u1["g", "Sum Sq"]), "group_type1_ss")

# 4.2 Two-covariate unbalanced ANCOVA
inp_u2 <- oracle_get_inputs(cf_u, "ancova_two_covariates_unbalanced")
lv2 <- unlist(inp_u2$group_levels)
x1_u2 <- oracle_as_num_vec(inp_u2$x1)
x2_u2 <- oracle_as_num_vec(inp_u2$x2)
y2_u2 <- oracle_as_num_vec(inp_u2$y_base) + 0.7 * x2_u2 + oracle_as_num_vec(inp_u2$eps)
df_u2 <- data.frame(
  g = factor(lv2[as.integer(unlist(inp_u2$group_indices)) + 1L], levels = lv2),
  x1 = x1_u2, x2 = x2_u2, y = y2_u2
)
m2_add <- stats::lm(y ~ g + x1 + x2, data = df_u2)
d2_add <- stats::drop1(m2_add, ~ ., test = "F")
hom2 <- stats::anova(m2_add, stats::lm(y ~ g * (x1 + x2), data = df_u2))
nd2 <- data.frame(g = factor(lv2, levels = lv2), x1 = rep(mean(x1_u2), 3), x2 = rep(mean(x2_u2), 3))
pr2 <- stats::predict(m2_add, newdata = nd2)
cf_u <- oracle_set_expected(cf_u, "ancova_two_covariates_unbalanced", sum(stats::residuals(m2_add)^2), "ss_error")
cf_u <- oracle_set_expected(cf_u, "ancova_two_covariates_unbalanced", unname(d2_add["g", "Sum of Sq"]), "group_ss")
cf_u <- oracle_set_expected(cf_u, "ancova_two_covariates_unbalanced", unname(d2_add["g", "F value"]), "group_f")
cf_u <- oracle_set_expected(cf_u, "ancova_two_covariates_unbalanced", unname(d2_add["x1", "Sum of Sq"]), "x1_ss")
cf_u <- oracle_set_expected(cf_u, "ancova_two_covariates_unbalanced", unname(d2_add["x2", "Sum of Sq"]), "x2_ss")
cf_u <- oracle_set_expected(cf_u, "ancova_two_covariates_unbalanced", unname(pr2[1L]), "emm_ctrl")
cf_u <- oracle_set_expected(cf_u, "ancova_two_covariates_unbalanced", unname(pr2[2L]), "emm_low")
cf_u <- oracle_set_expected(cf_u, "ancova_two_covariates_unbalanced", unname(pr2[3L]), "emm_high")
cf_u <- oracle_set_expected(cf_u, "ancova_two_covariates_unbalanced", unname(hom2[2L, "Sum of Sq"]), "homogeneity_ss")
cf_u <- oracle_set_expected(cf_u, "ancova_two_covariates_unbalanced", unname(hom2[2L, "F"]), "homogeneity_f")
cf_u <- oracle_set_expected(cf_u, "ancova_two_covariates_unbalanced", unname(hom2[2L, "Pr(>F)"]), "homogeneity_p")

# 4.3 Duncan 4-mean df=12 (SE=1 -> t = diff, q = diff * sqrt(2))
inp_d4 <- oracle_get_inputs(cf_u, "posthoc_duncan_4mean_df12")
df_d4 <- inp_d4$df
lm_d4 <- oracle_as_num_vec(inp_d4$level_means)
p_span4 <- 1 - stats::ptukey((lm_d4[4L] - lm_d4[1L]) * sqrt(2), nmeans = 4, df = df_d4)^(1 / 3)
p_span3 <- 1 - stats::ptukey((lm_d4[3L] - lm_d4[1L]) * sqrt(2), nmeans = 3, df = df_d4)^(1 / 2)
cf_u <- oracle_set_expected(cf_u, "posthoc_duncan_4mean_df12", p_span4, "span4_adjusted_p")
cf_u <- oracle_set_expected(cf_u, "posthoc_duncan_4mean_df12", p_span3, "span3_adjusted_p")

# High-accuracy Studentized range upper-tail probability matching `lognormal_anova_kmeans_oracles.R`
# (avoids R `stats::ptukey` AS-190 quadrature drift below ~1e-5).
ptukey_sf_exact <- function(q_val, k_g, df) {
  p0 <- stats::ptukey(q_val, nmeans = k_g, df = df, lower.tail = FALSE)
  if (!is.finite(p0) || p0 >= 1e-5) return(p0)
  range_sf_scalar <- function(r) {
    if (r <= 0) return(1.0)
    if (r > 12) return(k_g * (k_g - 1) * stats::pnorm(-r / sqrt(2)))
    f_int <- function(z) {
      sz <- stats::pnorm(z, lower.tail = FALSE)
      szr <- stats::pnorm(z + r, lower.tail = FALSE)
      ratio <- ifelse(sz > 0, pmin(1.0, szr / sz), 0.0)
      tail_f <- ifelse(ratio >= 1.0, 1.0, -expm1((k_g - 1) * log1p(-ratio)))
      stats::dnorm(z) * (sz^(k_g - 1)) * tail_f
    }
    k_g * stats::integrate(f_int, -12, 12, rel.tol = 1e-12, abs.tol = 0)$value
  }
  u_peak <- max(1e-6, df / (1.0 + q_val^2 / (2.0 * df)))
  u_hi <- max(10 * u_peak, df + 10 * sqrt(2 * df))
  integrand <- function(u) {
    vapply(u, function(uu) {
      if (uu <= 0) return(0.0)
      stats::dchisq(uu, df = df) * range_sf_scalar(q_val * sqrt(uu / df))
    }, numeric(1L))
  }
  stats::integrate(integrand, 0, u_peak, rel.tol = 1e-12, abs.tol = 0)$value +
    stats::integrate(integrand, u_peak, u_hi, rel.tol = 1e-12, abs.tol = 0)$value +
    stats::integrate(integrand, u_hi, Inf, rel.tol = 1e-12, abs.tol = 0)$value
}

# 4.4 & 4.5 Multiplicity Holm & Duncan (wide & moderate sep)
compute_holm_duncan <- function(cf_obj, cid) {
  inp <- oracle_get_inputs(cf_obj, cid)
  ns <- oracle_as_num_vec(inp$n)
  ms <- oracle_as_num_vec(inp$mean)
  mse <- inp$mse
  df <- inp$df
  k <- length(ms)
  raw_p <- numeric(k * (k - 1L) / 2L)
  kk <- 1L
  for (i in 1:(k - 1L)) for (j in (i + 1L):k) {
    se <- sqrt(mse * (1 / ns[i] + 1 / ns[j]))
    raw_p[kk] <- 2 * stats::pt(-abs(ms[i] - ms[j]) / se, df = df)
    kk <- kk + 1L
  }
  ord <- order(ms)
  ms_s <- ms[ord]; ns_s <- ns[ord]
  p_d <- matrix(0, k, k)
  for (span in k:2) {
    for (s in 1:(k - span + 1L)) {
      e <- s + span - 1L
      se <- sqrt(mse * (1 / ns_s[s] + 1 / ns_s[e]))
      q_s <- abs(ms_s[e] - ms_s[s]) / se * sqrt(2)
      p_r <- ptukey_sf_exact(q_s, span, df)
      rp <- if (span <= 2L) p_r else -expm1(log1p(-p_r) / (span - 1))
      p_d[s, e] <- rp
      if (s > 1L) p_d[s, e] <- max(p_d[s, e], p_d[s - 1L, e])
      if (e < k) p_d[s, e] <- max(p_d[s, e], p_d[s, e + 1L])
    }
  }
  pos <- integer(k); pos[ord] <- seq_len(k)
  dvec <- numeric(k * (k - 1L) / 2L)
  kk <- 1L
  for (i in 1:(k - 1L)) for (j in (i + 1L):k) {
    dvec[kk] <- p_d[min(pos[i], pos[j]), max(pos[i], pos[j])]
    kk <- kk + 1L
  }
  cf_obj <- oracle_set_expected(cf_obj, cid, unname(stats::p.adjust(raw_p, "holm")), "holm_p")
  cf_obj <- oracle_set_expected(cf_obj, cid, unname(dvec), "duncan_p")
  cf_obj
}
cf_u <- compute_holm_duncan(cf_u, "multiplicity_holm_duncan_wide_sep")
cf_u <- compute_holm_duncan(cf_u, "multiplicity_holm_duncan_moderate_sep")

# 4.6 & 4.7 Kendall tau-b (tied & untied)
for (cid in c("kendall_tau_b_tied", "kendall_tau_b_untied")) {
  inp_k <- oracle_get_inputs(cf_u, cid)
  kt <- suppressWarnings(stats::cor.test(oracle_as_num_vec(inp_k$x), oracle_as_num_vec(inp_k$y), method = "kendall", exact = FALSE))
  cf_u <- oracle_set_expected(cf_u, cid, unname(kt$estimate), "tau_b")
  cf_u <- oracle_set_expected(cf_u, cid, unname(kt$statistic), "z")
  cf_u <- oracle_set_expected(cf_u, cid, unname(kt$p.value), "p_value")
}

oracle_save_case_file(u_path, cf_u)
cat(sprintf("Updated %s (%d cases)\n", u_path, length(cf_u$cases)))
