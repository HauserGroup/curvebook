# Reference oracle generator for mixed-effects REML, nested ANOVA, and repeated-measures ANOVA (R28.6).
#
# Uses only bundled base/recommended R packages (`stats`, `nlme`) and
# `crates/testkit/reference/oracle_io.R` (zero external CRAN dependencies).
#
# Usage:
#   rig run --rscript -f crates/stats/tests/reference/mixed_reml_and_anova.R
#   rig run --rscript -f crates/stats/tests/reference/mixed_reml_and_anova.R -- <target_json_path>

suppressPackageStartupMessages({
  library(stats)
  library(nlme)
})

source("crates/testkit/reference/oracle_io.R")

args <- commandArgs(trailingOnly = TRUE)
env_path <- Sys.getenv("ORACLE_TARGET_PATH", unset = "")
target_path <- if (nzchar(env_path)) {
  env_path
} else if (length(args) >= 1L && nzchar(args[[1L]])) {
  args[[1L]]
} else {
  "crates/stats/tests/oracles/mixed_reml_and_anova.json"
}

cf <- oracle_load_case_file(target_path)

# Helper: Kenward-Roger (1997) adjusted contrast variance & Satterthwaite df for a 1-RI REML fit
# given nlme::lme variance component estimates (sigma2_u, sigma2_e), design matrix X, cluster id vector,
# and contrast vector l (length ncol(X)).
kr_1ri_contrast <- function(X, cid, s2_u, s2_e, l_vec) {
  n <- nrow(X)
  p <- ncol(X)
  # Z Z^T block indicator matrix
  G <- outer(cid, cid, "==") * 1.0
  I_n <- diag(n)
  V <- s2_u * G + s2_e * I_n
  Vinv <- solve(V)
  XtVinvX <- crossprod(X, Vinv %*% X)
  Phi <- solve(XtVinvX)
  P <- Vinv - Vinv %*% X %*% Phi %*% crossprod(X, Vinv)

  # Exact REML expected information matrix I_E for theta = (s2_u, s2_e)
  PG <- P %*% G
  I_E <- matrix(0.0, 2L, 2L)
  I_E[1L, 1L] <- 0.5 * sum(PG * t(PG))
  I_E[1L, 2L] <- 0.5 * sum(PG * t(P))
  I_E[2L, 1L] <- I_E[1L, 2L]
  I_E[2L, 2L] <- 0.5 * sum(P * t(P))
  W <- solve(I_E)

  # Derivatives dV/dtheta: dV_1 = G, dV_2 = I_n
  dV <- list(G, I_n)
  P_list <- list(NULL, NULL)
  Q_list <- list(list(NULL, NULL), list(NULL, NULL))
  for (i in 1:2) {
    Vinv_dVi <- Vinv %*% dV[[i]]
    P_list[[i]] <- -crossprod(X, Vinv_dVi %*% Vinv %*% X)
    for (j in 1:2) {
      Vinv_dVj <- Vinv %*% dV[[j]]
      Q_list[[i]][[j]] <- crossprod(X, Vinv_dVi %*% Vinv %*% dV[[j]] %*% Vinv %*% X)
    }
  }
  Lambda <- matrix(0.0, p, p)
  for (i in 1:2) {
    for (j in 1:2) {
      Lambda <- Lambda + W[i, j] * (Q_list[[i]][[j]] - P_list[[i]] %*% Phi %*% P_list[[j]])
    }
  }
  Phi_A <- Phi + 2.0 * Phi %*% Lambda %*% Phi

  # Satterthwaite / KR df for single-df contrast l^T beta
  v_hat <- as.numeric(crossprod(l_vec, Phi %*% l_vec))
  v_kr <- as.numeric(crossprod(l_vec, Phi_A %*% l_vec))
  g_vec <- numeric(2L)
  for (i in 1:2) {
    dPhi_i <- -Phi %*% P_list[[i]] %*% Phi
    g_vec[i] <- as.numeric(crossprod(l_vec, dPhi_i %*% l_vec))
  }
  var_v <- as.numeric(crossprod(g_vec, W %*% g_vec))
  df_kr <- 2.0 * v_hat * v_hat / var_v
  list(se_kr = sqrt(v_kr), df_kr = df_kr)
}

# ============================================================================
# §1: Random-intercept REML large-tau nested F and p (nlme::lme + stats::pf)
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "reml_large_tau_nested_f_p")
  eps <- as.numeric(inp$eps)
  means <- list(c(1.0, 2.0, 3.0), c(1.5, 2.5, 3.5))
  y <- numeric(0)
  g <- integer(0)
  cid <- integer(0)
  for (gi in 1:2) {
    for (bi in 1:3) {
      for (off in c(-eps, 0.0, eps)) {
        y <- c(y, means[[gi]][bi] + off)
        g <- c(g, gi - 1L)
        cid <- c(cid, (gi - 1L) * 3L + (bi - 1L))
      }
    }
  }
  df1 <- data.frame(y = y, g = factor(g), cid = factor(cid))
  fit1 <- nlme::lme(y ~ g, random = ~1 | cid, data = df1, method = "REML",
                    control = nlme::lmeControl(opt = "optim", msTol = 1e-12))
  av1 <- anova(fit1, type = "marginal")
  f_val <- as.numeric(av1["g", "F-value"])
  p_val <- stats::pf(f_val, 1, 4, lower.tail = FALSE)

  cf <- oracle_set_expected(cf, "reml_large_tau_nested_f_p", f_val, "f_statistic")
  cf <- oracle_set_expected(cf, "reml_large_tau_nested_f_p", p_val, "p_value")
  cf <- oracle_set_expected(cf, "reml_large_tau_nested_f_p", f_val, "nested_f")
}

# ============================================================================
# §2: Unbalanced 2x2 Type III LS-means (stats::lm)
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "unbalanced_2x2_type3_ls_means")
  c00 <- oracle_as_num_vec(inp$cell_0_0)
  c01 <- oracle_as_num_vec(inp$cell_0_1)
  c10 <- oracle_as_num_vec(inp$cell_1_0)
  c11 <- oracle_as_num_vec(inp$cell_1_1)
  y <- c(c00, c01, c10, c11)
  a <- factor(c(rep(0, length(c00)), rep(0, length(c01)), rep(1, length(c10)), rep(1, length(c11))))
  b <- factor(c(rep(0, length(c00)), rep(1, length(c01)), rep(0, length(c10)), rep(1, length(c11))))
  fit2 <- stats::lm(y ~ a * b, contrasts = list(a = contr.sum, b = contr.sum))
  # Cell means from lm predictions: marginal A0 - A1 = 0.5*(mu00 + mu01) - 0.5*(mu10 + mu11)
  grid2 <- expand.grid(a = factor(c(0, 1)), b = factor(c(0, 1)))
  X2 <- model.matrix(~ a * b, data = grid2, contrasts.arg = list(a = contr.sum, b = contr.sum))
  L_diff <- 0.5 * (X2[1, ] + X2[3, ]) - 0.5 * (X2[2, ] + X2[4, ])
  diff_val <- as.numeric(crossprod(L_diff, coef(fit2)))
  se_val <- sqrt(as.numeric(crossprod(L_diff, vcov(fit2) %*% L_diff)))
  df_val <- as.numeric(fit2$df.residual)
  p_val <- 2.0 * stats::pt(abs(diff_val / se_val), df = df_val, lower.tail = FALSE)

  cf <- oracle_set_expected(cf, "unbalanced_2x2_type3_ls_means", diff_val, "diff")
  cf <- oracle_set_expected(cf, "unbalanced_2x2_type3_ls_means", se_val, "se")
  cf <- oracle_set_expected(cf, "unbalanced_2x2_type3_ls_means", df_val, "df")
  cf <- oracle_set_expected(cf, "unbalanced_2x2_type3_ls_means", p_val < 0.05, "significant")
}

# ============================================================================
# §3: Split-plot 2x4 stats::aov marginal A and simple A|B1
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "split_plot_2x4_aov_marginal_and_simple")
  subj_u <- oracle_as_num_vec(inp$subj_u)
  rows3 <- list()
  k <- 1L
  for (a in 0:1) {
    for (s in 0:4) {
      sid <- a * 5L + s
      for (b in 0:3) {
        yv <- 10.0 + a * 4.0 + b * 1.5 + subj_u[sid + 1L] + 0.3 * (((a + 1L) * (b + 1L) + (s + 1L)) %% 3L - 1.0)
        rows3[[k]] <- data.frame(A = factor(a), B = factor(b), S = factor(sid), y = yv)
        k <- k + 1L
      }
    }
  }
  df3 <- do.call(rbind, rows3)
  aov3 <- stats::aov(y ~ A * B + Error(S / B), data = df3)
  sum3 <- summary(aov3)
  ms_s <- sum3[["Error: S"]][[1L]]["Residuals", "Mean Sq"]
  df_s <- sum3[["Error: S"]][[1L]]["Residuals", "Df"]
  ms_e <- sum3[["Error: S:B"]][[1L]]["Residuals", "Mean Sq"]
  df_e <- sum3[["Error: S:B"]][[1L]]["Residuals", "Df"]

  # Marginal A (n_per_group = 5, b_levels = 4)
  mA0 <- mean(df3$y[df3$A == "0"])
  mA1 <- mean(df3$y[df3$A == "1"])
  diff_mA <- mA0 - mA1
  se_mA <- sqrt(2.0 * ms_s / (5.0 * 4.0))
  t_mA <- diff_mA / se_mA
  p_mA <- 2.0 * stats::pt(abs(t_mA), df = df_s, lower.tail = FALSE)

  # Simple effect A | B1 (b = 0): pooled MS = (ms_s + (4 - 1) * ms_e) / 4
  mA0B0 <- mean(df3$y[df3$A == "0" & df3$B == "0"])
  mA1B0 <- mean(df3$y[df3$A == "1" & df3$B == "0"])
  diff_sA <- mA0B0 - mA1B0
  ms_pool <- (ms_s + 3.0 * ms_e) / 4.0
  se_sA <- sqrt(2.0 * ms_pool / 5.0)
  df_sA <- (ms_s + 3.0 * ms_e)^2 / (ms_s^2 / df_s + (3.0 * ms_e)^2 / df_e)

  cf <- oracle_set_expected(cf, "split_plot_2x4_aov_marginal_and_simple", diff_mA, "marg_a_diff")
  cf <- oracle_set_expected(cf, "split_plot_2x4_aov_marginal_and_simple", se_mA, "marg_a_se")
  cf <- oracle_set_expected(cf, "split_plot_2x4_aov_marginal_and_simple", t_mA, "marg_a_t")
  cf <- oracle_set_expected(cf, "split_plot_2x4_aov_marginal_and_simple", as.numeric(df_s), "marg_a_df")
  cf <- oracle_set_expected(cf, "split_plot_2x4_aov_marginal_and_simple", p_mA, "marg_a_p")
  cf <- oracle_set_expected(cf, "split_plot_2x4_aov_marginal_and_simple", diff_sA, "simple_a_b1_diff")
  cf <- oracle_set_expected(cf, "split_plot_2x4_aov_marginal_and_simple", se_sA, "simple_a_b1_se")
  cf <- oracle_set_expected(cf, "split_plot_2x4_aov_marginal_and_simple", df_sA, "simple_a_b1_df")
}

# ============================================================================
# §4: Split-plot REML + KR simple effects (nlme::lme + KR97)
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "split_plot_reml_kr_marginal_and_simple")
  pts <- inp$points
  s_vec <- vapply(pts, function(r) as.integer(r[[1L]]), integer(1L))
  c_vec <- vapply(pts, function(r) as.integer(r[[2L]]), integer(1L))
  r_vec <- vapply(pts, function(r) as.integer(r[[3L]]), integer(1L))
  y_vec <- vapply(pts, function(r) as.numeric(r[[4L]]), numeric(1L))
  # ColumnFactorMatched: subjects nested in row factor A (r_vec)
  sid_vec <- r_vec * 4L + s_vec
  df4 <- data.frame(A = factor(r_vec), B = factor(c_vec), S = factor(sid_vec), y = y_vec)
  fit4 <- nlme::lme(y ~ A * B, random = ~1 | S, data = df4, method = "REML",
                    contrasts = list(A = contr.sum, B = contr.sum))
  s2_u <- as.numeric(nlme::VarCorr(fit4)[1L, "Variance"])
  s2_e <- fit4$sigma^2
  X4 <- model.matrix(~ A * B, data = df4, contrasts.arg = list(A = contr.sum, B = contr.sum))
  beta4 <- nlme::fixef(fit4)

  grid4 <- expand.grid(A = factor(0:1), B = factor(0:2))
  Xg4 <- model.matrix(~ A * B, data = grid4, contrasts.arg = list(A = contr.sum, B = contr.sum))
  # Marginal A0 - A1
  L_mA <- colMeans(Xg4[grid4$A == "0", ]) - colMeans(Xg4[grid4$A == "1", ])
  diff_mA <- as.numeric(crossprod(L_mA, beta4))
  kr_mA <- kr_1ri_contrast(X4, sid_vec, s2_u, s2_e, L_mA)
  # Simple A0 - A1 at B = 2 (T3)
  L_sA3 <- Xg4[grid4$A == "0" & grid4$B == "2", ] - Xg4[grid4$A == "1" & grid4$B == "2", ]
  diff_sA3 <- as.numeric(crossprod(L_sA3, beta4))
  kr_sA3 <- kr_1ri_contrast(X4, sid_vec, s2_u, s2_e, L_sA3)

  cf <- oracle_set_expected(cf, "split_plot_reml_kr_marginal_and_simple", diff_mA, "marg_a_diff")
  cf <- oracle_set_expected(cf, "split_plot_reml_kr_marginal_and_simple", kr_mA$se_kr, "marg_a_se")
  cf <- oracle_set_expected(cf, "split_plot_reml_kr_marginal_and_simple", kr_mA$df_kr, "marg_a_df")
  cf <- oracle_set_expected(cf, "split_plot_reml_kr_marginal_and_simple", diff_sA3, "simple_a_t3_diff")
  cf <- oracle_set_expected(cf, "split_plot_reml_kr_marginal_and_simple", kr_sA3$se_kr, "simple_a_t3_se")
  cf <- oracle_set_expected(cf, "split_plot_reml_kr_marginal_and_simple", kr_sA3$df_kr, "simple_a_t3_df")
}

# ============================================================================
# §5: Three-way RM post-hoc strata (stats::aov + stats::t.test)
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "three_way_rm_posthoc_strata_aov_and_ttest")
  y_vals <- oracle_as_num_vec(inp$y_vals)
  rows5 <- list()
  idx <- 1L
  for (a in 0:1) {
    for (s in 0:4) {
      sid <- a * 5L + s
      for (b in 0:1) {
        for (cc in 0:2) {
          rows5[[idx]] <- data.frame(A = factor(a), B = factor(b), C = factor(cc), S = factor(sid), y = y_vals[idx])
          idx <- idx + 1L
        }
      }
    }
  }
  df5 <- do.call(rbind, rows5)
  aov5 <- stats::aov(y ~ A * B * C + Error(S / (B * C)), data = df5)
  sum5 <- summary(aov5)
  ms_S   <- sum5[["Error: S"]][[1L]]["Residuals", "Mean Sq"]
  df_S   <- sum5[["Error: S"]][[1L]]["Residuals", "Df"]
  ms_SB  <- sum5[["Error: S:B"]][[1L]]["Residuals", "Mean Sq"]
  df_SB  <- sum5[["Error: S:B"]][[1L]]["Residuals", "Df"]
  ms_SC  <- sum5[["Error: S:C"]][[1L]]["Residuals", "Mean Sq"]
  df_SC  <- sum5[["Error: S:C"]][[1L]]["Residuals", "Df"]
  ms_SBC <- sum5[["Error: S:B:C"]][[1L]]["Residuals", "Mean Sq"]
  df_SBC <- sum5[["Error: S:B:C"]][[1L]]["Residuals", "Df"]

  # Marginal A (n_A = 5 * 2 * 3 = 30)
  dA <- mean(df5$y[df5$A == "0"]) - mean(df5$y[df5$A == "1"])
  seA <- sqrt(2.0 * ms_S / 30.0)
  pA <- 2.0 * stats::pt(abs(dA / seA), df = df_S, lower.tail = FALSE)

  # Marginal B (n_B = 10 * 3 = 30)
  dB <- mean(df5$y[df5$B == "0"]) - mean(df5$y[df5$B == "1"])
  seB <- sqrt(2.0 * ms_SB / 30.0)
  pB <- 2.0 * stats::pt(abs(dB / seB), df = df_SB, lower.tail = FALSE)

  # Marginal C1 vs C2 (n_C = 10 * 2 = 20)
  dC12 <- mean(df5$y[df5$C == "0"]) - mean(df5$y[df5$C == "1"])
  seC12 <- sqrt(2.0 * ms_SC / 20.0)
  pC12 <- 2.0 * stats::pt(abs(dC12 / seC12), df = df_SC, lower.tail = FALSE)

  # Cell A1B1C1 vs A2B1C1 (differ on between-subject factor A -> pools S, S:B, S:C, S:B:C)
  y000 <- df5$y[df5$A == "0" & df5$B == "0" & df5$C == "0"]
  y100 <- df5$y[df5$A == "1" & df5$B == "0" & df5$C == "0"]
  y001 <- df5$y[df5$A == "0" & df5$B == "0" & df5$C == "1"]
  d_cA <- mean(y000) - mean(y100)
  # Weights for 2x3 within-subject cells: (1*ms_S + 1*ms_SB + 2*ms_SC + 2*ms_SBC) / 6
  w_cA <- c(1, 1, 2, 2) / 6.0
  ms_vec_A <- c(ms_S, ms_SB, ms_SC, ms_SBC)
  df_vec_A <- c(df_S, df_SB, df_SC, df_SBC)
  ms_pool_A <- sum(w_cA * ms_vec_A)
  se_cA <- sqrt(2.0 * ms_pool_A / 5.0)
  df_cA <- ms_pool_A^2 / sum((w_cA * ms_vec_A)^2 / df_vec_A)

  # Cell A1B1C1 vs A1B1C2 (differ on within-subject factor C -> pools S:C and S:B:C)
  d_cC <- mean(y000) - mean(y001)
  w_cC <- c(1, 1) / 2.0
  ms_vec_C <- c(ms_SC, ms_SBC)
  df_vec_C <- c(df_SC, df_SBC)
  ms_pool_C <- sum(w_cC * ms_vec_C)
  se_cC <- sqrt(2.0 * ms_pool_C / 5.0)
  df_cC <- ms_pool_C^2 / sum((w_cC * ms_vec_C)^2 / df_vec_C)

  # Games-Howell Welch (unpaired cell A) & paired (cell C) via stats::t.test
  tt_welch <- stats::t.test(y000, y100, var.equal = FALSE)
  tt_paired <- stats::t.test(y000, y001, paired = TRUE)

  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", dA, "marg_a_diff")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", seA, "marg_a_se")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", as.numeric(df_S), "marg_a_df")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", pA, "marg_a_p")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", dB, "marg_b_diff")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", seB, "marg_b_se")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", as.numeric(df_SB), "marg_b_df")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", pB, "marg_b_p")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", dC12, "marg_c12_diff")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", seC12, "marg_c12_se")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", as.numeric(df_SC), "marg_c12_df")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", pC12, "marg_c12_p")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", d_cA, "cell_a1b1c1_a2b1c1_diff")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", se_cA, "cell_a1b1c1_a2b1c1_se")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", df_cA, "cell_a1b1c1_a2b1c1_df")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", d_cC, "cell_a1b1c1_a1b1c2_diff")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", se_cC, "cell_a1b1c1_a1b1c2_se")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", df_cC, "cell_a1b1c1_a1b1c2_df")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", as.numeric(tt_welch$stderr), "gh_welch_cell_a_se")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", as.numeric(tt_welch$parameter), "gh_welch_cell_a_df")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", as.numeric(tt_paired$stderr), "gh_paired_cell_c_se")
  cf <- oracle_set_expected(cf, "three_way_rm_posthoc_strata_aov_and_ttest", as.numeric(tt_paired$parameter), "gh_paired_cell_c_df")
}

# ============================================================================
# §6: Gap closure — nested_one_way_anova_with_df_method (nlme::lme)
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "gap_nested_one_way_anova_with_df_method_lme")
  groups <- inp$groups
  y <- numeric(0)
  grp <- integer(0)
  sub <- integer(0)
  sub_counter <- 0L
  for (g_idx in seq_along(groups)) {
    for (b_idx in seq_along(groups[[g_idx]])) {
      sub_counter <- sub_counter + 1L
      vals <- oracle_as_num_vec(groups[[g_idx]][[b_idx]])
      y <- c(y, vals)
      grp <- c(grp, rep(g_idx, length(vals)))
      sub <- c(sub, rep(sub_counter, length(vals)))
    }
  }
  df6 <- data.frame(y = y, grp = factor(grp), sub = factor(sub))
  fit6 <- nlme::lme(y ~ grp, random = ~1 | sub, data = df6, method = "REML")
  av6 <- anova(fit6, type = "marginal")
  s2_u <- as.numeric(nlme::getVarCov(fit6)[1L, 1L])
  s2_e <- fit6$sigma^2
  f_sat <- as.numeric(av6["grp", "F-value"])
  p_lme <- as.numeric(av6["grp", "p-value"])
  df_den <- as.numeric(av6["grp", "denDF"])

  cf <- oracle_set_expected(cf, "gap_nested_one_way_anova_with_df_method_lme", s2_u, "variance_subclusters")
  cf <- oracle_set_expected(cf, "gap_nested_one_way_anova_with_df_method_lme", s2_e, "variance_error")
  cf <- oracle_set_expected(cf, "gap_nested_one_way_anova_with_df_method_lme", f_sat, "f_among_groups_satterthwaite")
  cf <- oracle_set_expected(cf, "gap_nested_one_way_anova_with_df_method_lme", p_lme, "p_among_groups_lme")
  cf <- oracle_set_expected(cf, "gap_nested_one_way_anova_with_df_method_lme", df_den, "df2_lme")
}

# ============================================================================
# §7: Gap closure — fit_ar1_rm_reml balanced (nlme::gls + corAR1)
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "gap_fit_ar1_rm_reml_balanced_gls")
  mat7 <- oracle_as_num_matrix(inp$rows)
  ns <- nrow(mat7)
  nt <- ncol(mat7)
  df7 <- data.frame(
    subj = factor(rep(seq_len(ns), each = nt)),
    t_idx = rep(seq_len(nt), times = ns),
    time = factor(rep(seq_len(nt), times = ns)),
    y = as.numeric(t(mat7))
  )
  contrasts(df7$time) <- contr.sum(nt)
  fit7 <- nlme::gls(
    y ~ time,
    data = df7,
    correlation = nlme::corAR1(form = ~ t_idx | subj),
    method = "REML"
  )
  rho7 <- as.numeric(coef(fit7$modelStruct$corStruct, unconstrained = FALSE))
  s2_7 <- fit7$sigma^2
  ll7 <- as.numeric(logLik(fit7))
  aic7 <- as.numeric(AIC(fit7))
  bic7 <- as.numeric(BIC(fit7))
  f7 <- as.numeric(anova(fit7, type = "marginal")["time", "F-value"])
  corr7 <- rho7 ^ abs(outer(seq_len(nt), seq_len(nt), "-"))
  cov7 <- s2_7 * corr7

  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_balanced_gls", rho7, "rho")
  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_balanced_gls", s2_7, "sigma2")
  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_balanced_gls", ll7, "reml_log_lik_full")
  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_balanced_gls", aic7, "aic")
  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_balanced_gls", bic7, "bic")
  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_balanced_gls", f7, "f_satterthwaite")
  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_balanced_gls", cov7, "covariance_matrix")
  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_balanced_gls", corr7, "correlation_matrix")
}

# ============================================================================
# §8: Gap closure — fit_ar1_rm_reml missing cells (nlme::gls + corAR1)
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "gap_fit_ar1_rm_reml_missing_gls")
  grid8 <- inp$grid
  subj8 <- integer(0)
  tidx8 <- integer(0)
  y8 <- numeric(0)
  for (s in seq_along(grid8)) {
    for (t in seq_along(grid8[[s]])) {
      val <- grid8[[s]][[t]]
      if (!is.null(val)) {
        subj8 <- c(subj8, s)
        tidx8 <- c(tidx8, t)
        y8 <- c(y8, as.numeric(val))
      }
    }
  }
  df8 <- data.frame(subj = factor(subj8), t_idx = tidx8, time = factor(tidx8), y = y8)
  contrasts(df8$time) <- contr.sum(length(unique(tidx8)))
  fit8 <- nlme::gls(
    y ~ time,
    data = df8,
    correlation = nlme::corAR1(form = ~ t_idx | subj),
    method = "REML"
  )
  rho8 <- as.numeric(coef(fit8$modelStruct$corStruct, unconstrained = FALSE))
  s2_8 <- fit8$sigma^2
  ll8 <- as.numeric(logLik(fit8))
  aic8 <- as.numeric(AIC(fit8))
  bic8 <- as.numeric(BIC(fit8))
  f8 <- as.numeric(anova(fit8, type = "marginal")["time", "F-value"])

  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_missing_gls", rho8, "rho")
  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_missing_gls", s2_8, "sigma2")
  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_missing_gls", ll8, "reml_log_lik_full")
  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_missing_gls", aic8, "aic")
  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_missing_gls", bic8, "bic")
  cf <- oracle_set_expected(cf, "gap_fit_ar1_rm_reml_missing_gls", f8, "f_satterthwaite")
}

cf <- oracle_record_versions(cf, packages = c("nlme", "stats"))
oracle_save_case_file(target_path, cf)
cat(sprintf("Updated %s (R %s, nlme %s, stats %s)\n",
            target_path, cf$versions[["R"]], cf$versions[["nlme"]], cf$versions[["stats"]]))
