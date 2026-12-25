# Independent D1 oracle generator for `crates/stats/tests/oracles/edge_matrix.json` (R 4.6.1).
# Uses ONLY Base R (`base`, `stats`) + bundled `nlme`, `survival`.
# Zero external CRAN dependencies.
#
# Run: Rscript crates/stats/tests/reference/edge_matrix_oracles.R

options(digits = 15)
suppressPackageStartupMessages({
  library(nlme)
  library(survival)
})
source("crates/testkit/reference/oracle_io.R")

edge_path <- "crates/stats/tests/oracles/edge_matrix.json"
cf <- oracle_load_case_file(edge_path)
cf$generator <- "crates/stats/tests/reference/edge_matrix_oracles.R"
cf$notes <- "Edge-matrix tool oracles regenerated under pinned R 4.6.1 via edge_matrix_oracles.R; Baptista-Pike exact case preserved verbatim."

# Helper: Kenward-Roger (1997) / Fai & Cornelius (1996) F-stat, Satterthwaite df, KR df
# for a 1-RI REML model with design X, cluster ids cid, variance components (s2_u, s2_e),
# and fixed-effect term column slices (1-based).
kr_sat_1ri <- function(X, y, cid, s2_u, s2_e, term_cols) {
  n <- nrow(X); p <- ncol(X)
  G <- outer(cid, cid, "==") * 1.0
  I_n <- diag(n)
  V <- s2_u * G + s2_e * I_n
  Vinv <- solve(V)
  Phi <- solve(crossprod(X, Vinv %*% X))
  beta <- as.numeric(Phi %*% crossprod(X, Vinv %*% y))
  P <- Vinv - Vinv %*% X %*% Phi %*% crossprod(X, Vinv)
  PG <- P %*% G
  I_E <- matrix(c(0.5 * sum(PG * t(PG)), 0.5 * sum(PG * t(P)),
                  0.5 * sum(PG * t(P)),  0.5 * sum(P * t(P))), 2L, 2L)
  W <- solve(I_E)
  dV <- list(G, I_n)
  P_list <- vector("list", 2L)
  Q_list <- list(vector("list", 2L), vector("list", 2L))
  for (i in 1:2) {
    Vinv_dVi <- Vinv %*% dV[[i]]
    P_list[[i]] <- -crossprod(X, Vinv_dVi %*% Vinv %*% X)
    for (j in 1:2) {
      Q_list[[i]][[j]] <- crossprod(X, Vinv_dVi %*% Vinv %*% dV[[j]] %*% Vinv %*% X)
    }
  }
  Lambda <- matrix(0, p, p)
  for (i in 1:2) for (j in 1:2) Lambda <- Lambda + W[i, j] * (Q_list[[i]][[j]] - P_list[[i]] %*% Phi %*% P_list[[j]])
  Phi_A <- Phi + 2 * Phi %*% Lambda %*% Phi
  dPhi <- lapply(1:2, function(i) -Phi %*% P_list[[i]] %*% Phi)

  f_kr <- numeric(length(term_cols))
  nu_sat <- numeric(length(term_cols))
  nu_kr <- numeric(length(term_cols))
  for (ti in seq_along(term_cols)) {
    cols <- term_cols[[ti]]
    q <- length(cols)
    L <- matrix(0, q, p)
    for (r in seq_len(q)) L[r, cols[r]] <- 1.0
    Lb <- as.numeric(L %*% beta)
    # Fai & Cornelius (1996) Satterthwaite df via eigendecomposition of L Phi L^T
    C_phi <- L %*% Phi %*% t(L)
    eig <- eigen(C_phi, symmetric = TRUE)
    E_sum <- 0.0
    for (m_i in seq_len(q)) {
      ev <- eig$values[m_i]
      lm_vec <- as.numeric(crossprod(eig$vectors[, m_i], L))
      g_vec <- sapply(1:2, function(i) as.numeric(crossprod(lm_vec, dPhi[[i]] %*% lm_vec)))
      var_ev <- as.numeric(crossprod(g_vec, W %*% g_vec))
      nu_m <- max(1.0, 2 * ev^2 / var_ev)
      if (nu_m > 2.0) E_sum <- E_sum + nu_m / (nu_m - 2.0)
    }
    nu_sat[ti] <- if (E_sum > q) 2 * E_sum / (E_sum - q) else 2.0

    # Kenward & Roger (1997) scaled F and denominator df
    C_A <- L %*% Phi_A %*% t(L)
    F_naive <- as.numeric(crossprod(Lb, solve(C_A, Lb))) / q
    Theta <- t(L) %*% solve(C_phi, L)
    # A1 and A2 traces
    A1 <- 0.0; A2 <- 0.0
    for (i in 1:2) for (j in 1:2) {
      Pi <- Phi %*% P_list[[i]]; Pj <- Phi %*% P_list[[j]]
      T_i <- Theta %*% Phi %*% P_list[[i]] %*% Phi
      T_j <- Theta %*% Phi %*% P_list[[j]] %*% Phi
      A1 <- A1 + W[i, j] * sum(diag(T_i)) * sum(diag(T_j))
      A2 <- A2 + W[i, j] * sum(T_i * t(T_j))
    }
    B_kr <- (A1 + 6 * A2) / (2 * q)
    g_kr <- ((q + 1) * A1 - (q + 4) * A2) / ((q + 2) * A2)
    c1 <- g_kr / (3 * q + 2 * (1 - g_kr))
    c2 <- (q - g_kr) / (3 * q + 2 * (1 - g_kr))
    c3 <- (q + 2 - g_kr) / (3 * q + 2 * (1 - g_kr))
    E_star <- 1 / (1 - A2 / q)
    V_star <- (2 / q) * (1 + c1 * B_kr) / ((1 - c2 * B_kr)^2 * (1 - c3 * B_kr))
    rho_kr <- V_star / (2 * E_star^2)
    nu_kr[ti] <- 4 + (q + 2) / (q * rho_kr - 1)
    lam_kr <- (nu_kr[ti] / (E_star * (nu_kr[ti] - 2)))
    f_kr[ti] <- lam_kr * F_naive
  }
  list(f_kr = f_kr, nu_sat = nu_sat, nu_kr = nu_kr)
}

# ============================================================================
# 1a & 1b. Unbalanced 3-way Type III vs Type I & additive/skewed
# ============================================================================
u3_cells <- list(
  list(1, 1, 1, c(12.1, 13.4)),
  list(1, 2, 1, c(18.2, 17.5, 19.1, 16.8)),
  list(1, 3, 1, c(24.0)),
  list(2, 1, 1, c(9.2, 10.1, 8.7, 9.8)),
  list(2, 2, 1, c(14.2)),
  list(2, 3, 1, c(19.5, 20.2, 18.8, 21.0, 19.9, 20.4)),
  list(1, 1, 2, c(14.8, 15.2, 13.9)),
  list(1, 2, 2, c(22.1, 21.4, 23.0, 20.8, 22.7)),
  list(1, 3, 2, c(28.5, 29.1)),
  list(2, 1, 2, c(11.4, 12.0)),
  list(2, 2, 2, c(17.6)),
  list(2, 3, 2, c(25.2, 24.8, 26.1))
)
u3_df <- do.call(rbind, lapply(u3_cells, function(x) data.frame(A = factor(x[[1]]), B = factor(x[[2]]), C = factor(x[[3]]), y = x[[4]])))
old_c <- options(contrasts = c("contr.sum", "contr.poly"))
fit_u3 <- stats::lm(y ~ A * B * C, data = u3_df)
a1_u3 <- stats::anova(fit_u3)
# Type III SS via explicit contrast drop for each of the 7 terms under contr.sum
X_u3 <- stats::model.matrix(fit_u3)
asgn_u3 <- attr(X_u3, "assign")
sse_u3 <- sum(stats::residuals(fit_u3)^2); dfe_u3 <- fit_u3$df.residual; mse_u3 <- sse_u3 / dfe_u3
t3_df <- numeric(7); t3_ss <- numeric(7); t3_f <- numeric(7); t3_p <- numeric(7)
for (ti in 1:7) {
  cols_drop <- which(asgn_u3 == ti)
  f_red <- stats::lm.fit(X_u3[, -cols_drop, drop = FALSE], u3_df$y)
  ss_ti <- sum(f_red$residuals^2) - sse_u3
  df_ti <- length(cols_drop)
  t3_df[ti] <- df_ti; t3_ss[ti] <- ss_ti
  t3_f[ti] <- (ss_ti / df_ti) / mse_u3
  t3_p[ti] <- stats::pf(t3_f[ti], df_ti, dfe_u3, lower.tail = FALSE)
}
cf <- oracle_set_expected(cf, "edge_01a_unbalanced_3way_type3_and_type1", sse_u3, "ss_residual")
cf <- oracle_set_expected(cf, "edge_01a_unbalanced_3way_type3_and_type1", as.numeric(dfe_u3), "df_residual")
cf <- oracle_set_expected(cf, "edge_01a_unbalanced_3way_type3_and_type1", mse_u3, "ms_residual")
cf <- oracle_set_expected(cf, "edge_01a_unbalanced_3way_type3_and_type1", t3_df, "t3_df")
cf <- oracle_set_expected(cf, "edge_01a_unbalanced_3way_type3_and_type1", t3_ss, "t3_ss")
cf <- oracle_set_expected(cf, "edge_01a_unbalanced_3way_type3_and_type1", t3_f, "t3_f")
cf <- oracle_set_expected(cf, "edge_01a_unbalanced_3way_type3_and_type1", t3_p, "t3_p")
cf <- oracle_set_expected(cf, "edge_01a_unbalanced_3way_type3_and_type1", unname(a1_u3[1:7, "Sum Sq"]), "t1_ss")
cf <- oracle_set_expected(cf, "edge_01a_unbalanced_3way_type3_and_type1", unname(a1_u3[1:7, "F value"]), "t1_f")

fit_add <- stats::lm(y ~ A + B + C, data = u3_df)
d_add <- stats::drop1(fit_add, ~ ., test = "F")
sk_cells <- list(
  list(1, 1, 1, c(10.0, 10.2)), list(1, 2, 1, c(12.0, 12.2)),
  list(1, 1, 2, c(14.0, 14.2)), list(1, 2, 2, c(16.0, 16.2)),
  list(2, 1, 1, c(11.0, 11.2)), list(2, 2, 1, c(25.0, 25.2, 25.1, 24.9)),
  list(2, 1, 2, c(15.0, 15.2)), list(2, 2, 2, c(29.0, 29.2, 29.1, 28.9, 29.0, 29.3))
)
sk_df <- do.call(rbind, lapply(sk_cells, function(x) data.frame(A = factor(x[[1]]), B = factor(x[[2]]), C = factor(x[[3]]), y = x[[4]])))
fit_sk <- stats::lm(y ~ A * B * C, data = sk_df)
X_sk <- stats::model.matrix(fit_sk)
sk_t1_a <- stats::anova(fit_sk)["A", "Sum Sq"]
sk_t3_a <- sum(stats::lm.fit(X_sk[, -which(attr(X_sk, "assign") == 1L), drop = FALSE], sk_df$y)$residuals^2) - sum(stats::residuals(fit_sk)^2)
cf <- oracle_set_expected(cf, "edge_01b_three_way_additive_and_skewed", sum(stats::residuals(fit_add)^2), "add_sse")
cf <- oracle_set_expected(cf, "edge_01b_three_way_additive_and_skewed", as.numeric(fit_add$df.residual), "add_df")
cf <- oracle_set_expected(cf, "edge_01b_three_way_additive_and_skewed", unname(d_add["A", "Sum of Sq"]), "add_a_ss")
cf <- oracle_set_expected(cf, "edge_01b_three_way_additive_and_skewed", unname(d_add["B", "Sum of Sq"]), "add_b_ss")
cf <- oracle_set_expected(cf, "edge_01b_three_way_additive_and_skewed", unname(d_add["C", "Sum of Sq"]), "add_c_ss")
cf <- oracle_set_expected(cf, "edge_01b_three_way_additive_and_skewed", unname(sk_t1_a), "skewed_t1_a_ss")
cf <- oracle_set_expected(cf, "edge_01b_three_way_additive_and_skewed", unname(sk_t3_a), "skewed_t3_a_ss")
options(old_c)

# ============================================================================
# 2a & 2b. RM REML missing cells (1-RI + 4-stratum + sparse cluster)
# ============================================================================
rm_mat <- matrix(c(
  0,0,0,12.4, 1,0,0,8.1, 2,0,0,11.0, 3,0,0,13.5, 4,0,0,7.7, 5,0,0,11.5, 6,0,0,9.1, 7,0,0,7.5,
  0,0,1,14.2, 1,0,1,10.0, 2,0,1,13.4, 4,0,1,10.2, 5,0,1,12.8, 6,0,1,11.5, 7,0,1,9.5,
  0,0,2,17.1, 1,0,2,14.2, 2,0,2,15.9, 3,0,2,18.5, 4,0,2,12.6, 5,0,2,16.5, 6,0,2,14.1, 7,0,2,13.1,
  0,1,0,16.8, 1,1,0,12.7, 2,1,0,15.7, 4,1,0,12.6, 5,1,0,15.4, 6,1,0,14.0, 7,1,0,11.4,
  0,1,1,20.2, 1,1,1,16.0, 2,1,1,18.6, 3,1,1,20.3, 4,1,1,15.8, 5,1,1,18.5, 7,1,1,14.8,
  1,1,2,21.3, 2,1,2,23.1, 3,1,2,26.0, 4,1,2,20.2, 5,1,2,23.8, 6,1,2,21.6, 7,1,2,20.2
), ncol = 4, byrow = TRUE)
rm_df <- data.frame(subj = factor(rm_mat[, 1]), A = factor(rm_mat[, 2]), B = factor(rm_mat[, 3]), y = rm_mat[, 4])
old_c <- options(contrasts = c("contr.sum", "contr.poly"))
fit_rm <- nlme::lme(y ~ A * B, random = ~ 1 | subj, data = rm_df, method = "REML",
                    control = nlme::lmeControl(opt = "optim", msTol = 1e-13))
vc_rm <- as.numeric(nlme::VarCorr(fit_rm)[, "Variance"])
s2_u_rm <- vc_rm[1L]; s2_e_rm <- vc_rm[2L]
X_rm <- stats::model.matrix(~ A * B, data = rm_df)
kr_rm <- kr_sat_1ri(X_rm, rm_df$y, as.integer(rm_df$subj), s2_u_rm, s2_e_rm, list(2L, 3:4, 5:6))
cf <- oracle_set_expected(cf, "edge_02a_rm_reml_missing_cells", s2_u_rm, "sigma2_random")
cf <- oracle_set_expected(cf, "edge_02a_rm_reml_missing_cells", s2_e_rm, "sigma2_error")
cf <- oracle_set_expected(cf, "edge_02a_rm_reml_missing_cells", s2_u_rm / (s2_u_rm + s2_e_rm), "icc")
reml_const_rm <- 0.5 * (nrow(X_rm) - ncol(X_rm)) * log(2 * pi)
cf <- oracle_set_expected(cf, "edge_02a_rm_reml_missing_cells", as.numeric(stats::logLik(fit_rm)) + reml_const_rm, "reml_log_lik")
cf <- oracle_set_expected(cf, "edge_02a_rm_reml_missing_cells", kr_rm$f_kr, "f_kr")
cf <- oracle_set_expected(cf, "edge_02a_rm_reml_missing_cells", kr_rm$nu_sat, "nu_sat")
cf <- oracle_set_expected(cf, "edge_02a_rm_reml_missing_cells", kr_rm$nu_kr, "nu_kr")

# 4-stratum REML (BothFactorsMatched: subject, subject:row(B), subject:col(A), residual) via direct REML logLik optimization
G_s <- outer(rm_mat[, 1], rm_mat[, 1], "==") * 1.0
G_sr <- outer(paste(rm_mat[, 1], rm_mat[, 3]), paste(rm_mat[, 1], rm_mat[, 3]), "==") * 1.0
G_sc <- outer(paste(rm_mat[, 1], rm_mat[, 2]), paste(rm_mat[, 1], rm_mat[, 2]), "==") * 1.0
I_rm <- diag(nrow(rm_mat))
reml_ll_4s <- function(th) {
  V <- th[1] * G_s + th[2] * G_sr + th[3] * G_sc + th[4] * I_rm
  L <- tryCatch(chol(V), error = function(e) NULL)
  if (is.null(L)) return(-1e12)
  logdetV <- 2 * sum(log(diag(L)))
  VinvX <- chol2inv(L) %*% X_rm
  XtVinvX <- crossprod(X_rm, VinvX)
  Lx <- chol(XtVinvX)
  logdetX <- 2 * sum(log(diag(Lx)))
  Vinvy <- chol2inv(L) %*% rm_df$y
  beta <- chol2inv(Lx) %*% crossprod(X_rm, Vinvy)
  r <- rm_df$y - X_rm %*% beta
  quad <- as.numeric(crossprod(r, chol2inv(L) %*% r))
  n_eff <- nrow(X_rm) - ncol(X_rm)
  -0.5 * (n_eff * log(2 * pi) + logdetV + logdetX + quad)
}
opt_4s <- stats::optim(c(4.0, 0.2, 0.2, 0.3), function(p) -reml_ll_4s(p), method = "L-BFGS-B", lower = c(0, 0, 0, 1e-8), control = list(factr = 1e-15, pgtol = 1e-12, maxit = 2000))
th4 <- opt_4s$par
ll4 <- -opt_4s$value + reml_const_rm
cf <- oracle_set_expected(cf, "edge_02b_grouped_rm_4stratum_and_sparse_reml", th4[1], "s2_s")
cf <- oracle_set_expected(cf, "edge_02b_grouped_rm_4stratum_and_sparse_reml", th4[2], "s2_sr")
cf <- oracle_set_expected(cf, "edge_02b_grouped_rm_4stratum_and_sparse_reml", th4[3], "s2_sc")
cf <- oracle_set_expected(cf, "edge_02b_grouped_rm_4stratum_and_sparse_reml", th4[4], "s2_e")
cf <- oracle_set_expected(cf, "edge_02b_grouped_rm_4stratum_and_sparse_reml", th4[1] / sum(th4), "icc")
cf <- oracle_set_expected(cf, "edge_02b_grouped_rm_4stratum_and_sparse_reml", ll4, "log_lik")

# Sparse cluster 1-RI REML
sp_c <- c(0,0, 1,1,1, 2,2,2,2, 3,3,3,3,3,3, 4,4,4)
sp_off <- c(3.1, -2.4, 0.8, 1.5, -3.0)
sp_idx <- seq_along(sp_c) - 1L
sp_x1 <- ifelse(sp_idx %% 2L == 0L, 1.0, -1.0)
sp_y <- 10.0 + sp_off[sp_c + 1L] + ifelse(sp_idx %% 2L == 0L, 2.5, -2.5) + 0.1 * ((sp_idx %% 3L) - 1.0)
sp_df <- data.frame(y = sp_y, x1 = sp_x1, cid = factor(sp_c))
fit_sp <- nlme::lme(y ~ x1, random = ~ 1 | cid, data = sp_df, method = "REML", control = nlme::lmeControl(opt = "optim", msTol = 1e-13))
vc_sp <- as.numeric(nlme::VarCorr(fit_sp)[, "Variance"])
kr_sp <- kr_sat_1ri(cbind(1, sp_x1), sp_y, sp_c, vc_sp[1L], vc_sp[2L], list(2L))
cf <- oracle_set_expected(cf, "edge_02b_grouped_rm_4stratum_and_sparse_reml", vc_sp[1L], "sparse_s2_u")
cf <- oracle_set_expected(cf, "edge_02b_grouped_rm_4stratum_and_sparse_reml", vc_sp[2L], "sparse_s2_e")
cf <- oracle_set_expected(cf, "edge_02b_grouped_rm_4stratum_and_sparse_reml", kr_sp$f_kr[1L], "sparse_f_kr")
cf <- oracle_set_expected(cf, "edge_02b_grouped_rm_4stratum_and_sparse_reml", kr_sp$nu_sat[1L], "sparse_nu_sat")
cf <- oracle_set_expected(cf, "edge_02b_grouped_rm_4stratum_and_sparse_reml", kr_sp$nu_kr[1L], "sparse_nu_kr")
options(old_c)

# ============================================================================
# 3. Heavily tied Cox PH (Breslow, Efron, Exact + high-tie Exact + span-120)
# ============================================================================
t_ht <- c(2,2,2,2,2, 5,5,5,5,5,5, 8,8,8,8, 12,12,12,12,12, 15,15,15, 20,20,20,20,20)
e_ht <- c(1,1,1,1,0, 1,1,1,1,1,0, 1,1,1,1, 1,1,1,0,0, 1,1,0, 0,0,0,0,0)
x1_ht <- c(1,1,0,1,0, 1,1,1,0,0,0, 0,1,0,1, 0,0,1,0,0, 0,1,0, 0,0,0,0,0)
x2_ht <- c(3.2,2.8,1.9,2.5,1.1, 2.9,2.4,3.1,1.7,2.0,0.9, 1.8,2.6,1.2,2.1, 1.4,1.5,2.3,0.8,1.0, 1.3,2.0,0.7, 0.5,0.6,0.4,0.9,1.1)
for (pair_tm in list(c("breslow", "bres"), c("efron", "efrn"), c("exact", "exct"))) {
  tm <- pair_tm[1L]; pfx <- pair_tm[2L]
  fc <- survival::coxph(survival::Surv(t_ht, e_ht) ~ x1_ht + x2_ht, ties = tm)
  sc <- summary(fc)
  cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(stats::coef(fc)[1L]), paste0(pfx, "_beta0"))
  cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(sc$coefficients[1L, 3L]), paste0(pfx, "_se0"))
  cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", exp(unname(stats::coef(fc)[1L])), paste0(pfx, "_hr0"))
  cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(stats::coef(fc)[2L]), paste0(pfx, "_beta1"))
  cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(sc$coefficients[2L, 3L]), paste0(pfx, "_se1"))
  cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", exp(unname(stats::coef(fc)[2L])), paste0(pfx, "_hr1"))
  cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(fc$loglik[1L]), paste0(pfx, "_ll0"))
  cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(fc$loglik[2L]), paste0(pfx, "_ll"))
  cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(sc$logtest["test"]), paste0(pfx, "_lr"))
  cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(fc$wald.test), paste0(pfx, "_wald"))
  cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(fc$score), paste0(pfx, "_score"))
  cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(sc$concordance["C"]), paste0(pfx, "_cindex"))
}
t_hi <- c(2,2,2,2, 5,5, 10,10,10,10,10,10,10,10, 15,15)
e_hi <- c(1,0,1,0, 1,0, 1,1,1,1,1,1,1,1, 0,0)
x_hi <- c(0.4,3.1,2.5,-1.2,-0.5,1.8, 1.1,0.9,1.4,0.2,-0.3,0.7,1.6,0.5, 0.8,1.0)
fc_hi <- survival::coxph(survival::Surv(t_hi, e_hi) ~ x_hi, ties = "exact")
sc_hi <- summary(fc_hi)
cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(fc_hi$loglik[1L]), "comp_ll0")
cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(fc_hi$loglik[2L]), "comp_ll")
cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(stats::coef(fc_hi)[1L]), "comp_beta")
cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(sc_hi$coefficients[1L, 3L]), "comp_se")
cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(fc_hi$wald.test), "comp_wald")
cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(fc_hi$score), "comp_score")

t_sp <- 1:12; e_sp <- c(1,1,1,0,1,1,0,1,1,0,1,0)
x_sp120 <- c(500,480,0.5,2.0,0.2,0.8,1.2,-0.5,-1.0,0.1,-1.5,-0.2)
fc_120 <- survival::coxph(survival::Surv(t_sp, e_sp) ~ x_sp120, ties = "breslow")
cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(stats::coef(fc_120)[1L]), "span120_beta")
cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(summary(fc_120)$coefficients[1L, 3L]), "span120_se")
cf <- oracle_set_expected(cf, "edge_03_heavily_tied_cox_ph", unname(fc_120$loglik[2L]), "span120_ll")

# ============================================================================
# 4a & 4b. Logistic + VIF, Poisson exposure + overdispersion
# ============================================================================
x1_g <- c(0.5,1.0,1.2,1.8,2.1,2.5,2.9,3.2,3.5,3.9,4.2,4.8)
x2_g <- c(2.0,1.8,2.2,1.5,1.9,1.1,1.4,0.8,1.2,0.5,0.9,0.4)
yb_g <- c(0,0,1,0,0,1,0,1,1,1,1,1)
fl_g <- stats::glm(yb_g ~ x1_g + x2_g, family = stats::binomial(), control = stats::glm.control(epsilon = 1e-14, maxit = 100))
vif_l <- 1 / (1 - summary(stats::lm(x1_g ~ x2_g))$r.squared)
z1 <- 1:10; z2 <- c(2.1,1.5,3.2,2.8,4.1,3.9,5.2,4.8,6.1,5.9)
nz <- c(0.01,-0.02,0.015,-0.01,0.02,-0.015,0.01,-0.02,0.01,-0.005)
ey <- c(0.1,-0.2,0.15,-0.1,0.05,0.2,-0.15,0.1,-0.05,0.0)
z3 <- 2 * z1 - z2 + nz; y_v <- 3 + 1.5 * z1 - 0.8 * z2 + 0.5 * z3 + ey
fm_v <- stats::lm(y_v ~ z1 + z2 + z3)
cf <- oracle_set_expected(cf, "edge_04a_logistic_and_near_collinear_vif", unname(stats::coef(fl_g)[1L]), "logit_b0")
cf <- oracle_set_expected(cf, "edge_04a_logistic_and_near_collinear_vif", unname(stats::coef(fl_g)[2L]), "logit_b1")
cf <- oracle_set_expected(cf, "edge_04a_logistic_and_near_collinear_vif", unname(stats::coef(fl_g)[3L]), "logit_b2")
cf <- oracle_set_expected(cf, "edge_04a_logistic_and_near_collinear_vif", unname(fl_g$null.deviance), "logit_dev_null")
cf <- oracle_set_expected(cf, "edge_04a_logistic_and_near_collinear_vif", unname(fl_g$deviance), "logit_dev_res")
cf <- oracle_set_expected(cf, "edge_04a_logistic_and_near_collinear_vif", unname(fl_g$aic), "logit_aic")
cf <- oracle_set_expected(cf, "edge_04a_logistic_and_near_collinear_vif", vif_l, "logit_vif")
cf <- oracle_set_expected(cf, "edge_04a_logistic_and_near_collinear_vif", unname(stats::coef(fm_v)["z1"]), "near_collinear_bz1")
cf <- oracle_set_expected(cf, "edge_04a_logistic_and_near_collinear_vif", 1 / (1 - summary(stats::lm(z1 ~ z2 + z3))$r.squared), "vif_z1")
cf <- oracle_set_expected(cf, "edge_04a_logistic_and_near_collinear_vif", 1 / (1 - summary(stats::lm(z2 ~ z1 + z3))$r.squared), "vif_z2")
cf <- oracle_set_expected(cf, "edge_04a_logistic_and_near_collinear_vif", 1 / (1 - summary(stats::lm(z3 ~ z1 + z2))$r.squared), "vif_z3")

dose <- seq(0, 4.5, by = 0.5); grp <- c(0,0,1,1,0,0,1,1,0,1); cnt <- c(2,4,8,11,9,14,24,31,22,45)
exp_v <- c(1.0,2.0,1.5,3.0,1.2,2.5,2.0,4.0,1.8,3.5); lexp <- log(exp_v)
cnt_od <- c(0,1,18,2,0,27,4,62,1,95)
fp0 <- stats::glm(cnt ~ dose + grp, family = stats::poisson(), control = stats::glm.control(epsilon = 1e-14, maxit = 100))
fp_e <- stats::glm(cnt ~ dose + grp + lexp, family = stats::poisson(), control = stats::glm.control(epsilon = 1e-14, maxit = 100))
fp_od <- stats::glm(cnt_od ~ dose + grp, family = stats::poisson(), control = stats::glm.control(epsilon = 1e-14, maxit = 100))
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", unname(stats::coef(fp0)[1L]), "b0")
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", unname(stats::coef(fp0)[2L]), "b_dose")
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", unname(stats::coef(fp0)[3L]), "b_grp")
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", unname(fp0$null.deviance), "dev_null")
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", unname(fp0$deviance), "dev_res")
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", unname(fp0$aic), "aic")
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", sum(stats::residuals(fp0, type = "pearson")^2) / fp0$df.residual, "dispersion")
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", unname(stats::coef(fp_e)[2L]), "exp_b_dose")
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", unname(stats::coef(fp_e)[4L]), "exp_b_logexp")
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", unname(fp_e$aic), "exp_aic")
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", unname(fp_od$deviance), "od_dev_res")
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", sum(stats::residuals(fp_od, type = "pearson")^2) / fp_od$df.residual, "od_dispersion")
cf <- oracle_set_expected(cf, "edge_04b_poisson_exposure_and_overdispersion", unname(stats::coef(fp_e)[2L]), "sheet_exp_b_dose")

# ============================================================================
# 5. PCA, Horn eigenvalues, and Ward.D2 clustering
# ============================================================================
m15 <- matrix(c(
  2.5,2.4,1.0,1.1, 0.5,0.7,3.0,2.9, 2.2,2.9,1.2,1.0, 1.9,2.2,0.9,1.3,
  3.1,3.0,0.5,0.4, 2.3,2.7,1.4,1.5, 2.0,1.6,1.1,0.8, 1.0,1.1,2.8,3.1,
  1.5,1.6,2.2,2.0, 1.1,0.9,2.5,2.6, 0.4,0.6,3.4,3.2, 2.8,2.6,0.7,0.9,
  0.7,0.8,3.1,2.8, 2.4,2.5,1.3,1.2, 1.2,1.0,2.7,2.9
), nrow = 15, byrow = TRUE)
p_cor <- stats::prcomp(m15, center = TRUE, scale. = TRUE)
p_cov <- stats::prcomp(m15, center = TRUE, scale. = FALSE)
m30 <- matrix(c(
  -2.725808,-2.708910,-3.273447, 0.078423,-0.098725,-0.108140,
  -2.864054,-2.507918,-2.921270, 0.348392, 0.479964, 0.268410,
  -2.437365,-2.282989,-2.604148, 1.100899, 1.264381, 1.366686,
  -2.156383,-2.438830,-2.209806, 1.564926, 1.308263, 1.407641,
  -1.992877,-2.025278,-2.413358, 1.113254, 1.526020, 1.412940,
  -1.903973,-2.260653,-1.794659, 0.938340, 1.204147, 1.011135,
  -1.404761,-1.849826,-1.782915, 0.429742, 0.716282, 0.764713,
  -1.559844,-1.629269,-1.442065,-0.233113,-0.150121,-0.038790,
  -0.973073,-1.706084,-1.266302,-0.552611,-0.602317,-0.662409,
  -1.219244,-0.986074,-1.104002,-0.976770,-0.851014,-0.880715,
  -0.762958,-0.734868,-1.248176,-1.215341,-1.124974,-1.552502,
  -0.366662,-0.648220,-0.840378,-1.337126,-1.448246,-1.836148,
  -0.883365,-0.242775,-0.471196,-1.560393,-1.202422,-1.398219,
  -0.426620,-0.374479,-0.551998,-0.558755,-0.601976,-1.051171,
  -0.151610,-0.348711,-0.229659,-0.462707,-0.006091,-0.229398,
   0.252135, 0.161618, 0.237293, 0.350455, 0.074639, 0.633885,
   0.314012, 0.066859, 0.514929, 0.844000, 0.803090, 0.780085,
   0.074301, 0.683228, 0.688653, 1.335281, 1.442734, 1.521791,
   0.335898, 0.489719, 0.645185, 1.583715, 1.255725, 1.638771,
   1.287955, 0.907197, 0.819596, 1.479366, 1.228005, 1.696510,
   1.145373, 1.057684, 1.550719, 1.102393, 0.869696, 1.092295,
   1.020496, 1.066474, 1.502032, 0.590222, 0.179831, 0.723034,
   1.506529, 1.774233, 1.667455,-0.155817,-0.343752,-0.470277,
   1.950000, 1.821515, 1.825905,-0.756933,-0.844906,-0.428374,
   2.261787, 1.935204, 1.816301,-1.442719,-1.372573,-1.085830,
   1.987637, 2.181579, 2.390299,-1.411879,-1.303708,-1.536664,
   2.231501, 2.452902, 2.446326,-1.389234,-1.603789,-1.752171,
   2.157358, 2.507976, 2.683961,-0.430451,-1.326074,-1.004651,
   2.843134, 2.050267, 3.144985,-0.716050,-0.634679,-0.482080,
   2.872001, 2.856977, 3.364355, 0.227451,-0.411274, 0.098729
), nrow = 30, byrow = TRUE)
p30 <- stats::prcomp(m30, center = TRUE, scale. = TRUE)
pts9 <- matrix(c(0,0, 0.2,0.1, -0.1,0.2, 10,0, 10.2,-0.1, 9.9,0.2, 0,10, 0.1,10.2, -0.2,9.8), ncol = 2, byrow = TRUE)
hc_w <- stats::hclust(stats::dist(pts9), method = "ward.D2")
cf <- oracle_set_expected(cf, "edge_05_pca_horn_and_ward_d2", unname(p_cor$sdev^2), "pca_cor_eig")
cf <- oracle_set_expected(cf, "edge_05_pca_horn_and_ward_d2", unname(abs(p_cor$rotation[, 1L])), "pca_cor_pc1_abs")
cf <- oracle_set_expected(cf, "edge_05_pca_horn_and_ward_d2", unname(p_cov$sdev^2), "pca_cov_eig")
cf <- oracle_set_expected(cf, "edge_05_pca_horn_and_ward_d2", unname(p30$sdev[1L]^2), "horn_eig0")
cf <- oracle_set_expected(cf, "edge_05_pca_horn_and_ward_d2", unname(p30$sdev[2L]^2), "horn_eig1")
cf <- oracle_set_expected(cf, "edge_05_pca_horn_and_ward_d2", unname(hc_w$height), "ward_d2_heights")

# ============================================================================
# 6a. Unequal-n Welch, Brown-Forsythe F*, Games-Howell, Dunnett T3, Tamhane T2
# ============================================================================
g_un <- list(c(10.2, 11.8, 9.5), 14.0 + 0.1 * (0:44), c(22.1, 18.4, 25.6, 20.0, 24.3, 19.2, 23.0), 30.0 + 0.1 * (0:59))
df_un <- data.frame(y = unlist(g_un), g = factor(rep(1:4, lengths(g_un))))
ow_u <- stats::oneway.test(y ~ g, data = df_un, var.equal = FALSE)
ns_u <- lengths(g_un); ms_u <- sapply(g_un, mean); vs_u <- sapply(g_un, stats::var)
N_u <- sum(ns_u); gm_u <- sum(ns_u * ms_u) / N_u
ssb_u <- sum(ns_u * (ms_u - gm_u)^2); den_u <- sum((1 - ns_u / N_u) * vs_u)
f_bf <- ssb_u / den_u; c_u <- ((1 - ns_u / N_u) * vs_u) / den_u
df2_bf <- 1 / sum(c_u^2 / (ns_u - 1))
smm_sf <- function(t_abs, m_pairs, df) {
  log_norm <- (0.5 * df) * log(0.5 * df) - lgamma(0.5 * df) + log(2)
  integrand <- function(s) {
    out <- numeric(length(s)); pos <- s > 0
    if (any(pos)) {
      sp <- s[pos]; p <- 2 * stats::pnorm(-t_abs * sp)
      tail_p <- -expm1(m_pairs * log1p(-p))
      out[pos] <- exp(log_norm + (df - 1) * log(sp) - 0.5 * df * sp^2) * tail_p
    }
    out
  }
  s_peak <- max(1e-6, 1.0 / sqrt(1.0 + (t_abs^2) / df))
  s_hi <- max(5.0 * s_peak, 1.0 + 10.0 / sqrt(2.0 * df))
  i1 <- stats::integrate(integrand, 0, s_peak, rel.tol = 1e-12, abs.tol = 0)$value
  i2 <- stats::integrate(integrand, s_peak, s_hi, rel.tol = 1e-12, abs.tol = 0)$value
  i3 <- stats::integrate(integrand, s_hi, Inf, rel.tol = 1e-12, abs.tol = 0)$value
  i1 + i2 + i3
}
q_sf_exact <- function(q_val, k_g, df) {
  if (q_val <= 0) return(1.0)
  range_sf_scalar <- function(r) {
    if (r <= 0) return(1.0)
    if (r > 12) {
      # Pairwise tail overlap is O(exp(-r^2/2)) < 1e-31 for r > 12, so the exact Bonferroni
      # first-order term k*(k-1)*Phi(-r/sqrt(2)) matches the true range SF to < 1e-15 relative.
      return(k_g * (k_g - 1) * stats::pnorm(-r / sqrt(2)))
    }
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
      s <- sqrt(uu / df)
      stats::dchisq(uu, df = df) * range_sf_scalar(q_val * s)
    }, numeric(1L))
  }
  i1 <- stats::integrate(integrand, 0, u_peak, rel.tol = 1e-12, abs.tol = 0)$value
  i2 <- stats::integrate(integrand, u_peak, u_hi, rel.tol = 1e-12, abs.tol = 0)$value
  i3 <- stats::integrate(integrand, u_hi, Inf, rel.tol = 1e-12, abs.tol = 0)$value
  i1 + i2 + i3
}
gh_d <- numeric(6); gh_se <- numeric(6); gh_df <- numeric(6); gh_q <- numeric(6); gh_p <- numeric(6)
t3_p <- numeric(6); t2_p <- numeric(6)
kk <- 1L
for (i in 1:3) for (j in (i + 1):4) {
  wt <- stats::t.test(g_un[[i]], g_un[[j]], var.equal = FALSE)
  d_ij <- ms_u[i] - ms_u[j]; se_ij <- sqrt(vs_u[i] / ns_u[i] + vs_u[j] / ns_u[j]); df_ij <- unname(wt$parameter)
  q_ij <- abs(d_ij) / (se_ij / sqrt(2))
  gh_d[kk] <- d_ij; gh_se[kk] <- se_ij; gh_df[kk] <- df_ij; gh_q[kk] <- q_ij
  gh_p[kk] <- q_sf_exact(q_ij, 4, df_ij)
  t3_p[kk] <- smm_sf(abs(unname(wt$statistic)), 6, df_ij)
  t2_p[kk] <- -expm1(6 * log1p(-unname(wt$p.value)))
  kk <- kk + 1L
}
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", unname(ow_u$statistic), "welch_w")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", unname(ow_u$parameter[1L]), "welch_df1")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", unname(ow_u$parameter[2L]), "welch_df2")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", unname(ow_u$p.value), "welch_p")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", f_bf, "bf_f_star")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", df2_bf, "bf_df2")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", stats::pf(f_bf, 3, df2_bf, lower.tail = FALSE), "bf_p")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", gh_d, "gh_diff")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", gh_se, "gh_se")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", gh_df, "gh_df")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", gh_q, "gh_q")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", gh_p, "gh_p")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", t3_p, "t3_p")
cf <- oracle_set_expected(cf, "edge_06a_unequal_n_welch_bf_gh_t3_t2", t2_p, "t2_p")

# ============================================================================
# 6b. Tied Kruskal-Wallis (asymptotic + exact permutation) & Friedman
# ============================================================================
kw_vals <- c(1,1,1,2,2, 1,2,2,2,3, 2,2,3,3,3, 3,3,3,3,2)
kw_grp <- factor(rep(1:4, each = 5))
kw_res <- stats::kruskal.test(kw_vals ~ kw_grp)
# Exact permutation p-value for 4 groups of 5 with 3 distinct values (count 4, 8, 8):
# Enumerate all contingency tables of (c1, c2, c3) counts across 4 groups with fixed margins (5,5,5,5) and (4,8,8).
ranks_kw <- rank(kw_vals)
u_r <- sort(unique(ranks_kw)) # 3 unique mid-ranks with counts 4, 8, 8
obs_ss <- sum(tapply(ranks_kw, kw_grp, sum)^2)
# Total ways = 20! / (5!)^4; multinomial weights for each 4x3 table
tot_ways <- exp(lgamma(21) - 4 * lgamma(6))
ge_ways <- 0.0
# Enumerate (a1,b1) for g1, (a2,b2) for g2, (a3,b3) for g3 (g4 determined)
for (a1 in 0:4) for (b1 in 0:min(5 - a1, 8)) {
  c1 <- 5 - a1 - b1; if (c1 > 8) next
  r1 <- a1 * u_r[1] + b1 * u_r[2] + c1 * u_r[3]
  w1 <- lchoose(4, a1) + lchoose(8, b1) + lchoose(8, c1)
  for (a2 in 0:(4 - a1)) for (b2 in 0:min(5 - a2, 8 - b1)) {
    c2 <- 5 - a2 - b2; if (c2 > 8 - c1) next
    r2 <- a2 * u_r[1] + b2 * u_r[2] + c2 * u_r[3]
    w2 <- w1 + lchoose(4 - a1, a2) + lchoose(8 - b1, b2) + lchoose(8 - c1, c2)
    for (a3 in 0:(4 - a1 - a2)) for (b3 in 0:min(5 - a3, 8 - b1 - b2)) {
      c3 <- 5 - a3 - b3; if (c3 > 8 - c1 - c2) next
      a4 <- 4 - a1 - a2 - a3; b4 <- 8 - b1 - b2 - b3; c4 <- 8 - c1 - c2 - c3
      if (a4 < 0 || b4 < 0 || c4 < 0 || a4 + b4 + c4 != 5) next
      r3 <- a3 * u_r[1] + b3 * u_r[2] + c3 * u_r[3]
      r4 <- a4 * u_r[1] + b4 * u_r[2] + c4 * u_r[3]
      if (r1^2 + r2^2 + r3^2 + r4^2 >= obs_ss - 1e-9) {
        w3 <- w2 + lchoose(4 - a1 - a2, a3) + lchoose(8 - b1 - b2, b3) + lchoose(8 - c1 - c2, c3)
        ge_ways <- ge_ways + exp(w3)
      }
    }
  }
}
kw_exact_p <- ge_ways / tot_ways

fr_mat <- matrix(c(1,1,2,3, 2,2,2,4, 1,3,3,3, 2,2,4,4, 1,1,1,3, 2,3,3,5), nrow = 6, byrow = TRUE)
fr_res <- stats::friedman.test(fr_mat)
fr_q <- unname(fr_res$statistic)
cf <- oracle_set_expected(cf, "edge_06b_tied_kw_and_friedman", unname(kw_res$statistic), "kw_h")
cf <- oracle_set_expected(cf, "edge_06b_tied_kw_and_friedman", unname(kw_res$p.value), "kw_asymp_p")
cf <- oracle_set_expected(cf, "edge_06b_tied_kw_and_friedman", kw_exact_p, "kw_exact_p")
cf <- oracle_set_expected(cf, "edge_06b_tied_kw_and_friedman", fr_q, "fr_q")
cf <- oracle_set_expected(cf, "edge_06b_tied_kw_and_friedman", unname(fr_res$p.value), "fr_p")
cf <- oracle_set_expected(cf, "edge_06b_tied_kw_and_friedman", fr_q / (nrow(fr_mat) * (ncol(fr_mat) - 1)), "fr_w")

cf$versions <- NULL
cf <- oracle_record_versions(cf, packages = c("nlme", "stats", "survival"))
oracle_save_case_file(edge_path, cf)
cat(sprintf("Updated %s (%d cases)\n", edge_path, length(cf$cases)))
