# Independent R reference oracle generator for CurveBook `crates/stats`:
#   1. `summary_mode_matrix_oracles.rs` (Welch t, OneSampleT, Zar ANOVA)
#   2. `power_oracle.rs` (regression F-power identity)
#   3. `manova_cif_cmh_scheffe_oracles.rs` (Scheffé 2x3 PreselectedPairs, Gray rho=1)
#   4. `d1_reference_oracles.rs` (`issue_78_*`, `issue_76_*`, 1-sample Wilcoxon)
#   5. `lognormal_anova_kmeans_oracles.rs` (RM 2-way diagonal Satterthwaite SE/df)
#   6. `d1_edge_matrix.rs` (Cox `survival::cox.zph` Schoenfeld, Brown-Forsythe F*)
#   7. `d1_reference_oracles.rs` (NB2 `MASS::glm.nb` DFBETAs)
#
# Run with: Rscript crates/stats/tests/reference/stats_core_and_edge_oracles.R

options(digits = 16)
suppressPackageStartupMessages(library(survival))

cat("=== 1. summary_mode_matrix_oracles.rs ===\n")
t_w <- -4.0 / sqrt(2.8)
df_w <- (2.8^2) / (0.16 / 9 + 5.76 / 14)
cat(sprintf("Welch: t=%.15f df=%.15f p=%.15e\n", t_w, df_w, 2 * pt(-abs(t_w), df_w)))
cat(sprintf("OneSampleT(3.2, df=15): p=%.15e\n", 2 * pt(-3.2, 15)))
cat(sprintf("Zar ANOVA F(31.25, 2, 12): p=%.15e\n", pf(31.25, 2, 12, lower.tail = FALSE)))

cat("\n=== 2. power_oracle.rs ===\n")
cat(sprintf("Reg F-power(f2=0.15, n=55): %.15f\n", pf(qf(0.95, 1, 53), 1, 53, ncp = 55 * 0.15, lower.tail = FALSE)))

cat("\n=== 3. manova_cif_cmh_scheffe_oracles.rs ===\n")
# 2x3 cell means in Scheffé PreselectedPairs (df1 = 5, df2 = 18)
v2x3 <- list(
  c(10.0, 10.6, 9.8, 10.4), c(12.0, 12.8, 11.7, 12.3), c(15.1, 15.9, 14.8, 15.4),
  c(11.0, 11.5, 10.7, 11.2), c(13.4, 14.0, 13.1, 13.7), c(17.2, 18.0, 16.9, 17.5)
)
df_sch <- data.frame(
  y = unlist(v2x3),
  cell = factor(rep(1:6, each = 4))
)
aov_sch <- summary(aov(y ~ cell, data = df_sch))[[1]]
ms_sch <- aov_sch["Residuals", "Mean Sq"]
t_sch <- (mean(v2x3[[1]]) - mean(v2x3[[2]])) / sqrt(2 * ms_sch / 4)
cat(sprintf("Scheffe 2x3 (0 vs 1): ms_res=%.15f t=%.15f p_df5=%.15e\n",
            ms_sch, t_sch, pf(t_sch^2 / 5, 5, 18, lower.tail = FALSE)))
# No-competing-risks 3-arm survdiff(rho=0) and survdiff(rho=1)
t_cr <- c(1, 2, 3, 4, 5, 6,  2, 4, 5, 7, 8, 9,  1, 3, 6, 8, 10, 12)
e_cr <- c(1, 1, 0, 1, 1, 0,  1, 0, 1, 1, 0, 1,  1, 1, 1, 0, 1, 0)
g_cr <- factor(rep(1:3, each = 6))
sd0 <- survdiff(Surv(t_cr, e_cr) ~ g_cr, rho = 0)
sd1 <- survdiff(Surv(t_cr, e_cr) ~ g_cr, rho = 1)
cat(sprintf("survdiff no-CR rho=0: chi2=%.12f p=%.15e\n", sd0$chisq, pchisq(sd0$chisq, 2, lower.tail = FALSE)))
cat(sprintf("survdiff no-CR rho=1: chi2=%.12f p=%.15e\n", sd1$chisq, pchisq(sd1$chisq, 2, lower.tail = FALSE)))

# Gray (1988) §2 K-sample test on 2-arm competing-risks fixture (rho=0 and rho=1).
# Note: `gray_test_r` evaluates Gray (1988) directly when the optional CRAN package
# `cmprsk` is not installed; if `cmprsk` is installed, cross-checks `cmprsk::cuminc`.
gray_test_r <- function(arms, cause = 1, rho = 0) {
  k <- length(arms)
  ev_times <- sort(unique(unlist(lapply(arms, function(df) df$t[df$s != 0]))))
  m <- length(ev_times)
  Y <- D1 <- D2 <- Sprev <- F1prev <- F1cur <- F2prev <- matrix(0, k, m)
  for (g in seq_len(k)) {
    tt <- arms[[g]]$t; ss <- arms[[g]]$s
    s_v <- 1; f1_v <- 0; f2_v <- 0
    for (j in seq_len(m)) {
      tj <- ev_times[j]
      at_r <- sum(tt >= tj)
      d1 <- sum(tt == tj & ss == cause)
      d2 <- sum(tt == tj & ss != 0 & ss != cause)
      Y[g, j] <- at_r; D1[g, j] <- d1; D2[g, j] <- d2
      Sprev[g, j] <- s_v; F1prev[g, j] <- f1_v; F2prev[g, j] <- f2_v
      if (at_r > 0) {
        f1_v <- min(1, max(0, f1_v + s_v * d1 / at_r))
        f2_v <- min(1, max(0, f2_v + s_v * d2 / at_r))
        s_v <- min(1, max(0, s_v * (1 - (d1 + d2) / at_r)))
      }
      F1cur[g, j] <- f1_v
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
  chi2 <- score[1]^2 / covm[1, 1]
  c(chi2 = chi2, p = pchisq(chi2, df = 1, lower.tail = FALSE))
}
cr_arms <- list(
  data.frame(t = c(1, 2, 2, 3, 4, 5, 6, 8), s = c(1, 1, 2, 0, 1, 2, 1, 0)),
  data.frame(t = c(2, 3, 4, 5, 5, 7, 9, 10), s = c(2, 2, 1, 0, 2, 1, 2, 0))
)
g_p0 <- gray_test_r(cr_arms, cause = 1, rho = 0)
g_p1 <- gray_test_r(cr_arms, cause = 1, rho = 1)
g_c0 <- gray_test_r(cr_arms, cause = 2, rho = 0)
cat(sprintf("Gray primary rho=0:   chi2=%.12f p=%.15e\n", g_p0["chi2"], g_p0["p"]))
cat(sprintf("Gray primary rho=1:   chi2=%.12f p=%.15e\n", g_p1["chi2"], g_p1["p"]))
cat(sprintf("Gray competing rho=0: chi2=%.12f p=%.15e\n", g_c0["chi2"], g_c0["p"]))
if (requireNamespace("cmprsk", quietly = TRUE)) {
  cr_t <- c(cr_arms[[1]]$t, cr_arms[[2]]$t)
  cr_s <- c(cr_arms[[1]]$s, cr_arms[[2]]$s)
  cr_g <- c(rep(1L, nrow(cr_arms[[1]])), rep(2L, nrow(cr_arms[[2]])))
  for (rho_v in c(0, 1)) {
    ci_cm <- cmprsk::cuminc(cr_t, cr_s, cr_g, rho = rho_v)
    cat(sprintf("cmprsk::cuminc(rho=%d) cause1 chi2=%.12f p=%.15e\n",
                rho_v, ci_cm$Tests[1, "stat"], ci_cm$Tests[1, "pv"]))
  }
}

cat("\n=== 4. d1_reference_oracles.rs (issue_78, issue_76, 1-sample Wilcoxon) ===\n")
x_norm <- c(10.2, 9.8, 10.5, 11.1, 9.4, 10.0, 10.7, 9.9, 10.3, 10.1, 9.6, 10.8)
w1_exact <- wilcox.test(x_norm, mu = 9.75, exact = TRUE)
w1_asymp <- wilcox.test(x_norm, mu = 9.75, exact = FALSE, correct = TRUE)
cat(sprintf("1-sample Wilcoxon: V=%.1f exact_p=%.15f asymp_cc_p=%.15f\n",
            w1_exact$statistic, w1_exact$p.value, w1_asymp$p.value))

# issue_78_one_way
g78 <- list(
  TrtA = c(14.2, 15.1, 13.8, 14.9, 15.5),
  Ctrl = c(10.1, 10.8, 9.7, 10.4, 11.0),
  TrtB = c(11.9, 12.6, 11.4, 12.2, 12.9),
  TrtC = c(10.6, 11.1, 10.2, 10.9, 11.3)
)
fit78 <- aov(unlist(g78) ~ factor(rep(names(g78), each = 5)))
mse78 <- summary(fit78)[[1]]["Residuals", "Mean Sq"]
se78 <- sqrt(mse78 * 2 / 5)
m78 <- sapply(g78, mean)
raw78 <- sapply(c("TrtA", "TrtB", "TrtC"), function(k) 2 * pt(-abs(m78[k] - m78["Ctrl"]) / se78, 16))
sidak_p <- function(p, m) -expm1(m * log1p(-p))

cat(sprintf("issue_78 ow: se=%.15f raw_p=%s\n", se78, paste(sprintf("%.15e", raw78), collapse = ", ")))
cat(sprintf("issue_78 bonf_p=%s\n", paste(sprintf("%.15e", p.adjust(raw78, "bonferroni")), collapse = ", ")))
cat(sprintf("issue_78 sidak_p=%s\n", paste(sprintf("%.15e", sidak_p(raw78, 3)), collapse = ", ")))
cat(sprintf("issue_78 holm_sidak_p=%s\n", paste(sprintf("%.15e", c(sidak_p(raw78[1], 3), sidak_p(raw78[2], 2), raw78[3])), collapse = ", ")))
cat(sprintf("issue_78 qt(bonf/sidak/lsd,16)=%.15f, %.15f, %.15f\n",
            qt(1 - 0.05 / 6, 16), qt(1 - (1 - 0.95^(1/3)) / 2, 16), qt(0.975, 16)))

# issue_78 nonparametric KW Dunn & Friedman Dunn
kw78 <- list(
  G0 = c(5, 7, 7, 9, 11),
  G1 = c(1, 2, 3, 4, 5),
  Ctrl = c(10, 12, 12, 14, 15),
  G3 = c(18, 20, 22, 24, 26)
)
r78 <- rank(unlist(kw78))
mr78 <- tapply(r78, rep(1:4, each = 5), mean)
tie_f78 <- 20 * 21 / 12 - sum(table(unlist(kw78))^3 - table(unlist(kw78))) / (12 * 19)
se_kw78 <- sqrt(tie_f78 * 0.4)
p_kw78 <- sapply(c(1, 2, 4), function(i) 2 * pnorm(-abs(mr78[i] - mr78[3]) / se_kw78))
cat("issue_78 KW Dunn raw_p:", sprintf("%.15e", p_kw78), "\n")
cat("issue_78 KW Dunn bonf3:", sprintf("%.15e", pmin(1, 3 * p_kw78)), "\n")
se_fr78 <- sqrt(4 * 5 / (6 * 5))
p_fr78 <- sapply(c(1, 1, 2), function(d) min(1, 3 * 2 * pnorm(-d / se_fr78)))
cat("issue_78 Friedman Dunn bonf3:", sprintf("%.15e", p_fr78), "\n")

# issue_78 Welch Tamhane T2 m=3
w78 <- list(
  Ctrl = c(10.0, 10.5, 9.8, 10.2, 10.0),
  Trt1 = c(12.0, 14.5, 11.2, 13.8, 15.0),
  Trt2 = c(16.0, 19.5, 14.0, 18.2, 17.3),
  Trt3 = c(10.4, 11.1, 10.2, 10.9, 10.6)
)
p_w78 <- sapply(2:4, function(i) t.test(w78[[i]], w78[[1]], var.equal = FALSE)$p.value)
cat("issue_78 Welch T2 (m=3 Sidak):", sprintf("%.15e", sidak_p(p_w78, 3)), "\n")

# issue_76_one_way selected pairs (G1,G2), (G2,G4), (G1,G4)
g76 <- list(
  G1 = c(10.0, 11.0, 9.5, 10.5),
  G2 = c(14.0, 13.5, 14.5, 14.0),
  G3 = c(12.0, 12.2, 11.8, 12.0),
  G4 = c(18.0, 19.0, 17.5, 18.5)
)
fit76 <- aov(unlist(g76) ~ factor(rep(names(g76), each = 4)))
mse76 <- summary(fit76)[[1]]["Residuals", "Mean Sq"]
se76 <- sqrt(mse76 * 0.5)
m76 <- sapply(g76, mean)
raw76 <- c(
  2 * pt(-abs(m76["G1"] - m76["G2"]) / se76, 12),
  2 * pt(-abs(m76["G2"] - m76["G4"]) / se76, 12),
  2 * pt(-abs(m76["G1"] - m76["G4"]) / se76, 12)
)
cat(sprintf("issue_76 ow: se=%.15f raw_p=%s\n", se76, paste(sprintf("%.15e", raw76), collapse = ", ")))
cat(sprintf("issue_76 sidak_p=%s\n", paste(sprintf("%.15e", sidak_p(raw76, 3)), collapse = ", ")))
cat(sprintf("issue_76 holm_sidak_p=%s\n", paste(sprintf("%.15e", c(raw76[1], sidak_p(raw76[2], 2), sidak_p(raw76[3], 3))), collapse = ", ")))
cat(sprintf("issue_76 qt(bonf/sidak/lsd,12)=%.15f, %.15f, %.15f\n",
            qt(1 - 0.05 / 6, 12), qt(1 - (1 - 0.95^(1/3)) / 2, 12), qt(0.975, 12)))
# RM GG paired t.test(G1, G2, paired=TRUE)
p_rm_gg76 <- t.test(g76$G1, g76$G2, paired = TRUE)$p.value
cat(sprintf("issue_76 RM GG Sidak2(G1,G2)=%.15e\n", sidak_p(p_rm_gg76, 2)))
# Welch Tamhane T2 m=2 (G1, G2)
p_w76 <- t.test(g76$G1, g76$G2, var.equal = FALSE)$p.value
cat(sprintf("issue_76 Welch T2 m=2(G1,G2)=%.15e\n", sidak_p(p_w76, 2)))
# issue_78 2-way factorial control-vs-all
c78 <- list(
  list(c(10.0, 10.6, 9.4), c(12.1, 12.8, 11.7), c(15.4, 16.0, 14.8), c(11.0, 11.4, 10.6)),
  list(c(20.0, 20.5, 19.5), c(20.8, 21.3, 20.3), c(26.2, 27.0, 25.4), c(23.1, 23.8, 22.4))
)
df78_2 <- expand.grid(rep = 1:3, col = factor(0:3), row = factor(0:1))
df78_2$y <- unlist(c78)
aov78_2 <- summary(aov(y ~ row * col, data = df78_2))[[1]]
mse78_2 <- aov78_2["Residuals", "Mean Sq"]
se78_cell <- sqrt(mse78_2 * 2 / 3)
se78_marg <- sqrt(mse78_2 * 2 / 6)
cm78 <- matrix(sapply(unlist(c78, recursive = FALSE), mean), nrow = 2, byrow = TRUE)
p78_sidak6 <- c()
for (r in 1:2) for (tr in 2:4) {
  rp <- 2 * pt(-abs(cm78[r, tr] - cm78[r, 1]) / se78_cell, 16)
  p78_sidak6 <- c(p78_sidak6, sidak_p(rp, 6))
}
p78_row_lsd <- sapply(1:4, function(cc) 2 * pt(-abs(cm78[2, cc] - cm78[1, cc]) / se78_cell, 16))
cat(sprintf("issue_78 2way mse=%.15f se_cell=%.15f se_marg=%.15f\n", mse78_2, se78_cell, se78_marg))
cat("issue_78 2way Sidak m=6:", sprintf("%.15e", p78_sidak6), "\n")
cat("issue_78 2way row LSD:  ", sprintf("%.15e", p78_row_lsd), "\n")

# issue_76 2-way marginal Sidak m=2 & PerSlice/TwoFactor Bonferroni
se_m76 <- sqrt(2 / 6)
p_m76 <- c(2 * pt(-5 / se_m76, 16), 2 * pt(-7 / se_m76, 16))
cat("issue_76 2way marginal Sidak2:", sprintf("%.15e", sidak_p(p_m76, 2)), "\n")
se_c76 <- sqrt(2 / 3)
p_c76 <- sapply(c(-4, -6, -6, -8), function(d) 2 * pt(-abs(d) / se_c76, 16))
cat("issue_76 2way PerSlice Bonf2: ", sprintf("%.15e", pmin(1, 2 * p_c76)), "\n")
cat("issue_76 2way TwoFactor Bonf4:", sprintf("%.15e", pmin(1, 4 * p_c76)), "\n")

cat("\n=== 5. lognormal_anova_kmeans_oracles.rs (RM 2-way Satterthwaite diagonal) ===\n")
rm_rows <- list()
idx <- 1L
for (s in 0:5) {
  for (r in 0:2) {
    for (c in 0:2) {
      v <- 10.0 + 2.5 * r + 1.8 * c + 0.7 * r * c + 1.3 * (s - 2.5) +
           (if (r == 1) 0.9 else -0.45) * (s - 2.5) +
           (if (c == 2) 1.1 else -0.55) * (s - 2.5) +
           ((s * 7 + r * 3 + c * 5) %% 5) * 0.17
      rm_rows[[idx]] <- data.frame(S = factor(s), R = factor(r), C = factor(c), y = v)
      idx <- idx + 1L
    }
  }
}
df_rm <- do.call(rbind, rm_rows)
# RowFactorMatched: R within, C between (subjects nested in C -> S_in_C = interaction(S, C))
df_rm$SC <- interaction(df_rm$S, df_rm$C)
a_row <- summary(aov(y ~ R * C + Error(SC / R), data = df_rm))
ms_sb <- a_row[["Error: SC"]][[1]]["Residuals", "Mean Sq"]
df_sb <- a_row[["Error: SC"]][[1]]["Residuals", "Df"]
ms_asb <- a_row[["Error: SC:R"]][[1]]["Residuals", "Mean Sq"]
df_asb <- a_row[["Error: SC:R"]][[1]]["Residuals", "Df"]
se_row_diag <- sqrt(2 * ((ms_sb + 2 * ms_asb) / 3) / 6)
df_row_diag <- (ms_sb + 2 * ms_asb)^2 / (ms_sb^2 / df_sb + (2 * ms_asb)^2 / df_asb)
cat(sprintf("RowFactorMatched diag: SE=%.15f df=%.15f\n", se_row_diag, df_row_diag))

a_both <- summary(aov(y ~ R * C + Error(S / (R * C)), data = df_rm))
ms_sa <- a_both[["Error: S:R"]][[1]]["Residuals", "Mean Sq"]; df_sa <- a_both[["Error: S:R"]][[1]]["Residuals", "Df"]
ms_sb2 <- a_both[["Error: S:C"]][[1]]["Residuals", "Mean Sq"]; df_sb2 <- a_both[["Error: S:C"]][[1]]["Residuals", "Df"]
ms_sab <- a_both[["Error: S:R:C"]][[1]]["Residuals", "Mean Sq"]; df_sab <- a_both[["Error: S:R:C"]][[1]]["Residuals", "Df"]
wa <- ms_sa / 3; wb <- ms_sb2 / 3; wab <- (1 - 2 / 3) * ms_sab
se_both_diag <- sqrt(2 * (wa + wb + wab) / 6)
df_both_diag <- (wa + wb + wab)^2 / (wa^2 / df_sa + wb^2 / df_sb2 + wab^2 / df_sab)
cat(sprintf("BothFactorsMatched diag: SE=%.15f df=%.15f\n", se_both_diag, df_both_diag))

cat("\n=== 6. d1_edge_matrix.rs (Cox heavy ties & Brown-Forsythe F*) ===\n")
times <- c(2, 2, 2, 2, 2, 5, 5, 5, 5, 5, 5, 8, 8, 8, 8, 12, 12, 12, 12, 12, 15, 15, 15, 20, 20, 20, 20, 20)
events <- c(1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 0, 1, 1, 1, 1, 1, 1, 1, 0, 0, 1, 1, 0, 0, 0, 0, 0, 0)
x1 <- c(1, 1, 0, 1, 0, 1, 1, 1, 0, 0, 0, 0, 1, 0, 1, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0)
x2 <- c(3.2, 2.8, 1.9, 2.5, 1.1, 2.9, 2.4, 3.1, 1.7, 2.0, 0.9, 1.8, 2.6, 1.2, 2.1, 1.4, 1.5, 2.3, 0.8, 1.0, 1.3, 2.0, 0.7, 0.5, 0.6, 0.4, 0.9, 1.1)
for (tm in c("breslow", "efron", "exact")) {
  cf <- coxph(Surv(times, events) ~ x1 + x2, ties = tm)
  sc <- summary(cf)
  cat(sprintf("Cox(%s): b=(%.12f, %.12f) se=(%.12f, %.12f) ll0=%.12f ll=%.12f lr=%.12f wald=%.12f score=%.12f c=%.12f\n",
              tm, coef(cf)[1], coef(cf)[2], sc$coefficients[1, 3], sc$coefficients[2, 3],
              cf$loglik[1], cf$loglik[2], sc$logtest["test"], sc$waldtest["test"], sc$sctest["test"], sc$concordance["C"]))
}

g_un <- list(c(10.2, 11.8, 9.5), 14.0 + 0.1 * (0:44), c(22.1, 18.4, 25.6, 20.0, 24.3, 19.2, 23.0), 30.0 + 0.1 * (0:59))
ns <- lengths(g_un); ms <- sapply(g_un, mean); vs <- sapply(g_un, var)
N <- sum(ns); gm <- sum(ns * ms) / N
ssb <- sum(ns * (ms - gm)^2)
den <- sum((1 - ns / N) * vs)
f_bf <- ssb / den
c_i <- ((1 - ns / N) * vs) / den
df2_bf <- 1 / sum(c_i^2 / (ns - 1))
cat(sprintf("Brown-Forsythe unequal_n: F*=%.12f df2=%.12f p=%.12e\n", f_bf, df2_bf, pf(f_bf, 3, df2_bf, lower.tail = FALSE)))

cat("\n=== 7. d1_reference_oracles.rs (NB2 GLM DFBETAs, R >= 4.6.0 Pearson one-step form) ===\n")
nb_df <- data.frame(
  x1 = c(0.0, 0.2, 0.4, 0.6, 0.8, 1.0, 1.2, 1.4, 1.6, 1.8, 0.1, 0.3, 0.5, 0.7, 0.9, 1.1, 1.3, 1.5, 1.7, 1.9),
  x2 = c(0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0),
  y = c(1, 7, 2, 14, 3, 5, 19, 8, 4, 38, 4, 1, 11, 2, 22, 6, 35, 9, 52, 16)
)
nb_fit <- MASS::glm.nb(y ~ x1 + x2, data = nb_df, control = glm.control(epsilon = 1e-14, maxit = 100))
dfb_nb <- stats::dfbetas(nb_fit)
cat(sprintf("NB2 theta=%.12f\n", nb_fit$theta))
cat(sprintf("NB2 dfbetas row0=%.15e, %.15e, %.15e\n", dfb_nb[1, 1], dfb_nb[1, 2], dfb_nb[1, 3]))
cat(sprintf("NB2 dfbetas last=%.15e, %.15e, %.15e\n", dfb_nb[20, 1], dfb_nb[20, 2], dfb_nb[20, 3]))
