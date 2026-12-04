# Independent R 4.6.1 (2026-06-24) D1 oracle script for General ANCOVA,
# Duncan multiple-range post-hoc, and Holm-Bonferroni integration tests
# (`crates/stats/tests/core_suite/d1_ancova_duncan_oracles.rs`).
#
# Run:
#   /usr/local/bin/Rscript crates/stats/tests/reference/d1_ancova_duncan_oracles.R

options(digits = 16)

# 1. General ANCOVA (3 groups x 2 covariates, unbalanced n = 18)
anc_df <- data.frame(
  grp = factor(c(rep("Ctrl", 6), rep("Low", 5), rep("High", 7)), levels = c("Ctrl", "Low", "High")),
  x1 = c(1.2, 2.0, 3.1, 4.0, 5.2, 6.1,  1.5, 2.8, 3.6, 4.9, 6.0,  1.0, 2.2, 3.0, 4.1, 5.0, 5.8, 6.7),
  x2 = c(10.0, 8.5, 11.2, 9.4, 12.1, 7.8,  9.2, 11.5, 8.0, 10.6, 12.8,  7.5, 10.2, 11.8, 8.9, 9.6, 12.4, 10.1),
  y =  c(24.1, 24.8, 30.2, 31.0, 37.5, 36.4,
         29.6, 35.8, 34.4, 42.1, 47.9,
         32.8, 39.2, 43.0, 44.1, 47.8, 53.5, 54.0)
)
anc_c <- anc_df
anc_c$x1c <- anc_c$x1 - mean(anc_c$x1)
anc_c$x2c <- anc_c$x2 - mean(anc_c$x2)
fit_add <- stats::lm(y ~ grp + x1c + x2c, data = anc_c)
s_add <- summary(fit_add)
cat(sprintf("ANCOVA Residual MS = %.15f, df = %d, R2 = %.15f\n", s_add$sigma^2, s_add$df[2], s_add$r.squared))
print(s_add$coefficients)
print(stats::anova(stats::lm(y ~ x1c + x2c + grp, data = anc_c)))
print(stats::drop1(fit_add, ~ ., test = "F"))
print(stats::anova(fit_add, stats::lm(y ~ grp * (x1c + x2c), data = anc_c)))
nd <- data.frame(grp = factor(c("Ctrl", "Low", "High"), levels = c("Ctrl", "Low", "High")), x1c = 0, x2c = 0)
pr_nd <- stats::predict(fit_add, newdata = nd, se.fit = TRUE)
print(pr_nd)
# Pairwise EMM differences, SEs via model.matrix & vcov(fit_add), and Holm-Bonferroni p-values
X_nd <- stats::model.matrix(~ grp + x1c + x2c, data = nd)
V_add <- stats::vcov(fit_add)
pair_idx <- list(c(1, 2), c(1, 3), c(2, 3))
emm_diffs <- emm_ses <- emm_raw_p <- numeric(3)
for (k in seq_along(pair_idx)) {
  i <- pair_idx[[k]][1]; j <- pair_idx[[k]][2]
  dvec <- X_nd[i, ] - X_nd[j, ]
  emm_diffs[k] <- sum(dvec * stats::coef(fit_add))
  emm_ses[k] <- sqrt(as.numeric(t(dvec) %*% V_add %*% dvec))
  emm_raw_p[k] <- 2 * stats::pt(-abs(emm_diffs[k]) / emm_ses[k], df = s_add$df[2])
}
emm_holm <- stats::p.adjust(emm_raw_p, method = "holm")
for (k in seq_along(pair_idx)) {
  cat(sprintf("ANCOVA pair %d: diff=%.12f se=%.12f holm_p=%.12e\n", k, emm_diffs[k], emm_ses[k], emm_holm[k]))
}

# 2. One-way ANOVA + Duncan & Holm-Bonferroni (moderate separation 4 groups x 5 obs)
d_grp <- list(
  A = c(9.2, 9.8, 10.1, 10.4, 10.5),
  B = c(9.8, 10.3, 10.7, 11.0, 11.2),
  C = c(10.6, 11.1, 11.5, 11.8, 12.0),
  D = c(11.3, 11.8, 12.1, 12.5, 12.8)
)
dy <- unlist(d_grp); dg <- factor(rep(names(d_grp), each = 5), levels = names(d_grp))
daov <- summary(aov(dy ~ dg))[[1]]
mse_d <- daov["Residuals", "Mean Sq"]; df_d <- daov["Residuals", "Df"]
ms_d <- sapply(d_grp, mean); ns_d <- lengths(d_grp)
raw_d <- numeric(6); k_i <- 1L
for (i in 1:3) for (j in (i + 1L):4L) {
  se_ij <- sqrt(mse_d * (1 / ns_d[i] + 1 / ns_d[j]))
  raw_d[k_i] <- 2 * pt(-abs(ms_d[i] - ms_d[j]) / se_ij, df = df_d)
  k_i <- k_i + 1L
}
cat("Holm:", p.adjust(raw_d, "holm"), "\n")
ord_d <- order(ms_d)
p_dunc <- matrix(1, 4, 4)
for (span in 4:2) {
  for (lo in 1:(5 - span)) {
    hi <- lo + span - 1L
    ii <- ord_d[lo]; jj <- ord_d[hi]
    q_s <- abs(ms_d[jj] - ms_d[ii]) / sqrt(0.5 * mse_d * (1 / ns_d[ii] + 1 / ns_d[jj]))
    rp <- 1 - (1 - ptukey(q_s, span, df_d, lower.tail = FALSE))^(1 / (span - 1))
    adj <- rp
    if (lo > 1) adj <- max(adj, p_dunc[lo - 1L, hi])
    if (hi < 4) adj <- max(adj, p_dunc[lo, hi + 1L])
    p_dunc[lo, hi] <- adj
  }
}
pos_d <- integer(4); pos_d[ord_d] <- 1:4
for (i in 1:3) for (j in (i + 1L):4L) {
  cat(sprintf("Duncan %s-%s: %.12e\n", names(d_grp)[i], names(d_grp)[j], p_dunc[min(pos_d[i], pos_d[j]), max(pos_d[i], pos_d[j])]))
}
