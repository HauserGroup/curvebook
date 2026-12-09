# Independent R reference oracle generator for CurveBook `crates/fit`:
#   1. `d1_edge_matrix.rs` (10-decade WLS, 10-decade exp decay, extra-SS F, small-n AICc)
#   2. `oracles.rs` (Lilliefors D_n, ROUT rsdr/p/q, Poisson exp2 vs one_phase_decay AICc/BIC/LRT)
#   3. `d1_r18_1_solver_weighting_rout.rs` (PredictedY Gaussian MLE AICc/LRT, multi-dataset
#      Poisson & Weighted GOF, AUD-03-35 shared RobustCauchy apportioned RSDR)
#   4. `d1_nist_and_pharma_oracles.rs` (AICc direct check + evidence ratio; noisy 4PL, MM,
#      and 1-phase decay `stats::nls` with non-zero RSS, SE, df)
#   5. `d1_r18_4_dsl_builtins_and_init_rules.rs` (noisy cumulative normal `stats::nls`)
#   6. `d1_r23_6_fit_oracles.rs` (disparate-scale Kd = Koff / Kon delta-method SE & CI)
#   7. `summary_mode_matrix_oracles.rs` (ObservedSd 1/SD^2 WLS)
#
# Run with: Rscript crates/fit/tests/reference/fit_edge_and_core_oracles.R

options(digits = 17)

aicc_gauss <- function(ss, k_free, n) {
  K <- k_free + 1
  n * log(ss / n) + 2 * K + (2 * K * (K + 1)) / (n - K - 1)
}

cat("=== 1. d1_edge_matrix.rs ===\n")
x_dec <- 10^(-12:-2)
rel_err <- c(-0.02, 0.03, -0.015, 0.025, -0.01, 0.02, -0.025, 0.015, -0.02, 0.01, -0.015)
sd_mult <- c(0.01, 0.01, 0.02, 0.02, 0.03, 0.05, 0.02, 0.25, 0.02, 0.40, 0.01)
y_true <- 5e-13 + 0.8 * x_dec
y_obs <- y_true * (1 + rel_err)
sd_obs <- abs(y_true) * sd_mult

f_y2 <- lm(y_obs ~ x_dec, weights = 1 / y_obs^2)
cat(sprintf("1/Y^2:  b0=%.15e slope=%.15e wSS=%.15e\n",
            coef(f_y2)[1], coef(f_y2)[2], sum((resid(f_y2)^2) / y_obs^2)))
f_sd2 <- lm(y_obs ~ x_dec, weights = 1 / sd_obs^2)
cat(sprintf("1/SD^2: b0=%.15e slope=%.15e wSS=%.15e\n",
            coef(f_sd2)[1], coef(f_sd2)[2], sum((resid(f_sd2)^2) / sd_obs^2)))

t_dec <- 0:10
y_exp <- 1e-2 * exp(-log(10) * t_dec) * (1 + rel_err)
# Optimize in (log(Y0), K) with exact gradient so convergence reaches full double precision
# (default `nls.control(tol = 1e-5)` stops early near LRE ~7.5 < 8.0).
exp_obj <- function(par) {
  y0 <- exp(par[1]); k <- par[2]
  sum(((y_exp - y0 * exp(-k * t_dec)) / y_exp)^2)
}
exp_grad <- function(par) {
  y0 <- exp(par[1]); k <- par[2]
  pred <- y0 * exp(-k * t_dec)
  r <- (y_exp - pred) / y_exp
  c(-2 * sum(r * pred / y_exp), 2 * sum(r * pred * t_dec / y_exp))
}
f_exp <- optim(c(log(1e-2), log(10)), exp_obj, exp_grad, method = "BFGS",
               control = list(reltol = 1e-15, abstol = 1e-15, maxit = 1000))
cat(sprintf("10-dec exp: Y0=%.15e K=%.15f wSS=%.15e\n",
            exp(f_exp$par[1]), f_exp$par[2], f_exp$value))

cat(sprintf("F(5.60, 1, 7) p=%.15f; F(5.58, 1, 7) p=%.15f\n",
            pf(5.60, 1, 7, lower.tail = FALSE), pf(5.58, 1, 7, lower.tail = FALSE)))
cat(sprintf("small-n AICc: A=%.15f B=%.15f\n", aicc_gauss(10.0, 2, 8), aicc_gauss(4.8, 4, 8)))

cat("\n=== 2. oracles.rs (Lilliefors D_n, ROUT & Poisson AICc/BIC/LRT) ===\n")
lillie_d <- function(x) {
  xs <- sort(x)
  n <- length(xs)
  p <- pnorm((xs - mean(xs)) / sd(xs))
  max(c((seq_len(n) / n) - p, p - ((seq_len(n) - 1) / n)))
}
cat(sprintf("Lilliefors D_n: n5_skew=%.15f normal_15=%.15f skewed_12=%.15f exp_100=%.15f\n",
            lillie_d(c(0.1, 0.2, 0.3, 0.4, 10.0)),
            lillie_d(c(-1.42, -1.05, -0.78, -0.45, -0.22, -0.08, 0.05, 0.19, 0.34, 0.51, 0.68, 0.92, 1.15, 1.38, 1.74)),
            lillie_d(c(0.1, 0.2, 0.25, 0.3, 0.4, 0.55, 0.8, 1.2, 2.1, 3.5, 6.0, 12.5)),
            lillie_d(-log(1 - (0:99 + 0.5) / 100))))
res20 <- ifelse((0:19) %% 2 == 0, 0.1, -0.1)
res20[c(3, 6, 10, 12, 15, 19)] <- c(0.14, -0.17, 0.20, -0.25, 4.0, -5.5)
p68 <- unname(quantile(abs(res20), probs = 0.6826894921370859, type = 7))
rsdr20 <- p68 * (20 / 18)
p18 <- 2 * pt(5.5 / rsdr20, df = 18, lower.tail = FALSE)
p14 <- 2 * pt(4.0 / rsdr20, df = 18, lower.tail = FALSE)
p11 <- 2 * pt(0.25 / rsdr20, df = 18, lower.tail = FALSE)
cat(sprintf("ROUT20: rsdr=%.15f p18=%.15e p14=%.15e p11=%.15f q14=%.15e q11=%.15f\n",
            rsdr20, p18, p14, p11, min(1, p14 * 20 / 2), min(1, p11 * 20 / 3)))

xs_p <- c(0, 1, 2, 3, 4, 5, 6, 8, 10, 12)
ys_p <- c(100, 74, 55, 41, 30, 22, 16, 9, 5, 3)
g_exp2 <- glm(ys_p ~ xs_p, family = poisson(link = "log"))
n_p <- length(xs_p); k2 <- 2
ll2 <- as.numeric(logLik(g_exp2))
aicc2 <- -2 * ll2 + 2 * k2 + (2 * k2 * (k2 + 1)) / (n_p - k2 - 1)
bic2 <- BIC(g_exp2)
# 3-param one_phase_decay Poisson MLE via optim
nll_decay3 <- function(par, x, y) {
  mu <- par[1] + (par[2] - par[1]) * exp(-par[3] * x)
  if (any(mu <= 0)) return(1e12)
  -sum(dpois(y, lambda = mu, log = TRUE))
}
opt3 <- optim(c(0.5, 100, 0.3), nll_decay3, x = xs_p, y = ys_p, method = "Nelder-Mead",
              control = list(reltol = 1e-14, maxit = 10000))
ll3 <- -opt3$value; k3 <- 3
aicc3 <- -2 * ll3 + 2 * k3 + (2 * k3 * (k3 + 1)) / (n_p - k3 - 1)
cat(sprintf("Poisson exp2: AICc=%.12f BIC=%.12f | decay3 AICc=%.12f dAICc=%.12f\n",
            aicc2, bic2, aicc3, aicc3 - aicc2))

ys_plat <- c(120, 94, 75, 61, 50, 42, 36, 29, 25, 23)
g_plat2 <- glm(ys_plat ~ xs_p, family = poisson(link = "log"))
opt_plat3 <- optim(c(20, 120, 0.3), nll_decay3, x = xs_p, y = ys_plat, method = "Nelder-Mead",
                   control = list(reltol = 1e-14, maxit = 10000))
lrt_plat <- 2 * ((-opt_plat3$value) - as.numeric(logLik(g_plat2)))
cat(sprintf("Poisson plateau LRT=%.12f p=%.12e\n", lrt_plat, pchisq(lrt_plat, 1, lower.tail = FALSE)))

cat("\n=== 3. d1_r18_1_solver_weighting_rout.rs ===\n")
# 3a. AUD-03-09 PredictedY RelativeSquare (w_i = 1 / y_hat_i^2)
xs10 <- 1:10
noise10 <- c(0.1, -0.2, 0.15, -0.1, 0.25, -0.3, 0.2, -0.4, 0.3, -0.2)
ys10 <- 5 + 2 * xs10 + 0.15 * xs10^2 + noise10 * (1 + 0.1 * xs10)
fit_py_lin <- nls(ys10 ~ b0 + b1 * xs10, start = list(b0 = 5, b1 = 3))
# IRLS fixed-point for 1/y_hat^2 (exact WLS stationary condition)
b_lin <- coef(fit_py_lin)
for (iter in 1:50) {
  yh <- b_lin[1] + b_lin[2] * xs10
  b_lin <- coef(lm(ys10 ~ xs10, weights = 1 / yh^2))
}
yh_lin <- b_lin[1] + b_lin[2] * xs10
wss_lin <- sum(((ys10 - yh_lin) / yh_lin)^2)
nlw_lin <- sum(2 * log(abs(yh_lin)))
aicc_py_lin <- 10 * log(wss_lin / 10) + nlw_lin + 2 * 3 + (2 * 3 * 4) / (10 - 3 - 1)

b_quad <- coef(lm(ys10 ~ xs10 + I(xs10^2)))
for (iter in 1:50) {
  yh <- b_quad[1] + b_quad[2] * xs10 + b_quad[3] * xs10^2
  b_quad <- coef(lm(ys10 ~ xs10 + I(xs10^2), weights = 1 / yh^2))
}
yh_quad <- b_quad[1] + b_quad[2] * xs10 + b_quad[3] * xs10^2
wss_quad <- sum(((ys10 - yh_quad) / yh_quad)^2)
nlw_quad <- sum(2 * log(abs(yh_quad)))
aicc_py_quad <- 10 * log(wss_quad / 10) + nlw_quad + 2 * 4 + (2 * 4 * 5) / (10 - 4 - 1)
lrt_py <- (10 * log(wss_lin / 10) + nlw_lin) - (10 * log(wss_quad / 10) + nlw_quad)
cat(sprintf("AUD-03-09 PredY: nlw_lin=%.12f aicc_lin=%.12f aicc_quad=%.12f lrt=%.12f\n",
            nlw_lin, aicc_py_lin, aicc_py_quad, lrt_py))

# 3b. FT-12 multi-dataset Poisson & Weighted exponential_growth GOF
xs_cnt <- 0:5
ys_c1 <- c(10, 14, 20, 28, 39, 54)
ys_c2 <- c(8, 11, 15, 21, 30, 41)
for (nm in c("ys_c1", "ys_c2")) {
  yv <- get(nm)
  gp <- glm(yv ~ xs_cnt, family = poisson(link = "log"))
  mu <- fitted(gp)
  nll <- -as.numeric(logLik(gp))
  null_dev <- gp$null.deviance
  dev <- gp$deviance
  pseudo_r2 <- 1 - dev / null_dev
  pchi2 <- sum((yv - mu)^2 / mu)
  disp <- pchi2 / gp$df.residual
  rmse <- sqrt(mean((yv - mu)^2))
  r2_unw <- 1 - sum((yv - mu)^2) / sum((yv - mean(yv))^2)
  adj_r2 <- 1 - (1 - r2_unw) * (length(yv) - 1) / gp$df.residual
  cat(sprintf("Poisson %s: nll=%.10f null_dev=%.10f pseudo_r2=%.10f pchi2=%.10f disp=%.10f rmse=%.10f adj_r2=%.10f\n",
              nm, nll, null_dev, pseudo_r2, pchi2, disp, rmse, adj_r2))
  fw <- nls(yv ~ Y0 * exp(K * xs_cnt), start = list(Y0 = yv[1], K = 0.3), weights = 1 / yv^2)
  w <- 1 / yv^2
  ybar_w <- sum(w * yv) / sum(w)
  wrss <- sum(w * resid(fw)^2)
  wtss <- sum(w * (yv - ybar_w)^2)
  wr2 <- 1 - wrss / wtss
  wadj_r2 <- 1 - (1 - wr2) * (length(yv) - 1) / df.residual(fw)
  wrmse <- sqrt(wrss / length(yv))
  wsyx <- sqrt(wrss / df.residual(fw))
  cat(sprintf("Weighted %s: wr2=%.10f wadj_r2=%.10f wrmse=%.10f wsyx=%.10f\n",
              nm, wr2, wadj_r2, wrmse, wsyx))
}

# 3c. AUD-03-35 shared global RobustCauchy apportioned per-dataset RSDR (5 / 4.5)
xs5 <- 1:5
ds_r35 <- lapply(0:3, function(d) 2 * xs5 + 5 + ifelse(0:4 == 2, 0.5, 0.1 * ((0:4 + d) - 2)))
x_all35 <- rep(xs5, 4); y_all35 <- unlist(ds_r35)
p35 <- coef(lm(y_all35 ~ x_all35))
for (it in 1:50) {
  r35 <- y_all35 - p35[1] - p35[2] * x_all35
  s35 <- unname(quantile(abs(r35), 0.6826894921370859, type = 7)) * (20 / 18)
  p35 <- coef(lm(y_all35 ~ x_all35, weights = 1 / (1 + (r35 / s35)^2)))
}
for (d in 1:4) {
  rd <- ds_r35[[d]] - (p35[1] + p35[2] * xs5)
  cat(sprintf("AUD-03-35 d=%d rsdr=%.15f\n", d - 1L, unname(quantile(abs(rd), 0.6826894921370859, type = 7)) * (5 / 4.5)))
}

cat("\n=== 4. d1_nist_and_pharma_oracles.rs (AICc & noisy stats::nls) ===\n")
aicc_a <- aicc_gauss(30, 3, 15); aicc_b <- aicc_gauss(26, 5, 15)
cat(sprintf("AICc direct: A=%.15f B=%.15f evidence_ratio=%.15f\n",
            aicc_a, aicc_b, exp(0.5 * (aicc_b - aicc_a))))
# Noisy 4PL
x4 <- c(-9, -8.5, -8, -7.5, -7, -6.5, -6, -5.5, -5, -4.5, -4)
e4 <- c(0.6, -0.8, 0.5, -0.4, 0.9, -0.7, 0.4, -0.6, 0.8, -0.5, 0.3)
y4 <- 12 + 88 / (1 + 10^((-6.5 - x4) * 1.4)) + e4
f4 <- nls(y4 ~ Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - x4) * HillSlope)),
          start = list(Bottom = 12, Top = 100, LogEC50 = -6.5, HillSlope = 1.4))
s4 <- summary(f4)$coefficients
cat(sprintf("Noisy 4PL (df=%d RSS=%.12f):\n", df.residual(f4), sum(resid(f4)^2)))
for (nm in rownames(s4)) cat(sprintf("  %-10s est=%.12f se=%.12f\n", nm, s4[nm, 1], s4[nm, 2]))

# Noisy Michaelis-Menten
xmm <- c(0.5, 1, 2, 4, 8, 16, 32, 64, 128)
emm <- c(-0.9, 1.2, -1.5, 1.8, -1.1, 1.6, -2.0, 1.3, -0.8)
ymm <- 120 * xmm / (6.5 + xmm) + emm
fmm <- nls(ymm ~ Vmax * xmm / (Km + xmm), start = list(Vmax = 120, Km = 6.5))
smm <- summary(fmm)$coefficients
cat(sprintf("Noisy MM (df=%d RSS=%.12f):\n", df.residual(fmm), sum(resid(fmm)^2)))
for (nm in rownames(smm)) cat(sprintf("  %-10s est=%.12f se=%.12f\n", nm, smm[nm, 1], smm[nm, 2]))

# Noisy 1-phase decay
xd <- c(0, 0.5, 1, 2, 3, 5, 8, 12, 16, 20)
ed <- c(0.8, -1.1, 0.7, -0.9, 1.2, -0.6, 0.9, -0.8, 0.5, -0.4)
yd <- 15 + 85 * exp(-0.35 * xd) + ed
fd <- nls(yd ~ Plateau + (Y0 - Plateau) * exp(-K * xd), start = list(Y0 = 100, Plateau = 15, K = 0.35))
sd_c <- summary(fd)$coefficients
cat(sprintf("Noisy 1P decay (df=%d RSS=%.12f):\n", df.residual(fd), sum(resid(fd)^2)))
for (nm in rownames(sd_c)) cat(sprintf("  %-10s est=%.12f se=%.12f\n", nm, sd_c[nm, 1], sd_c[nm, 2]))

cat("\n=== 5. d1_r18_4 noisy cumulative normal (stats::nls) ===\n")
xn <- seq(0, 12, by = 0.5)
en <- 0.7 * sin(seq_along(xn) * 1.7)
yn <- 10 + 80 * pnorm(xn, mean = 5.0, sd = 1.5) + en
fn <- nls(yn ~ Bottom + (Top - Bottom) * pnorm(xn, mean = Mu, sd = Sigma),
          start = list(Bottom = 10, Top = 90, Mu = 5.0, Sigma = 1.5))
sn <- summary(fn)$coefficients
cat(sprintf("Noisy CumNorm (df=%d RSS=%.12f):\n", df.residual(fn), sum(resid(fn)^2)))
for (nm in rownames(sn)) cat(sprintf("  %-10s est=%.12f se=%.12f\n", nm, sn[nm, 1], sn[nm, 2]))

cat("\n=== 6. d1_r23_6 disparate-scale Kd = Koff / Kon (stats::nls + vcov) ===\n")
xk <- (1:24) * 500
# Reparameterize Kon = Kon9 * 1e9, Koff = Koff4 * 1e-4 for R nls conditioning
yk_true <- 100 * (1e-4 / (1e-4 + 1e-4)) * (1 - exp(-(1e-4 + 1e-4) * xk)) +
           50 * (5e-4 / (5e-4 + 1e-4)) * (1 - exp(-(5e-4 + 1e-4) * xk))
yk <- yk_true + 0.35 * sin((0:23) * 2.1)
fk <- nls(
  yk ~ Bmax * (Kon9 * 1e-4 / (Kon9 * 1e-4 + Koff4 * 1e-4)) * (1 - exp(-(Kon9 * 1e-4 + Koff4 * 1e-4) * xk)) +
       Bmax * 0.5 * (Kon9 * 5e-4 / (Kon9 * 5e-4 + Koff4 * 1e-4)) * (1 - exp(-(Kon9 * 5e-4 + Koff4 * 1e-4) * xk)),
  start = list(Bmax = 98, Kon9 = 1.05, Koff4 = 0.95)
)
ck <- coef(fk)
vk <- vcov(fk)
kon_h <- ck["Kon9"] * 1e9
koff_h <- ck["Koff4"] * 1e-4
kd_h <- koff_h / kon_h
# Delta method in scaled variables: Kd = (Koff4 / Kon9) * 1e-13
g_kon9 <- -ck["Koff4"] / (ck["Kon9"]^2) * 1e-13
g_koff4 <- (1 / ck["Kon9"]) * 1e-13
g_vec <- c(0, g_kon9, g_koff4)
se_kd <- sqrt(as.numeric(t(g_vec) %*% vk %*% g_vec))
t21 <- qt(0.975, df = df.residual(fk))
cat(sprintf("Kd=%.15e se_kd=%.15e ci95=[%.15e, %.15e] df=%d t21=%.15f\n",
            kd_h, se_kd, kd_h - t21 * se_kd, kd_h + t21 * se_kd, df.residual(fk), t21))

cat("\n=== 7. summary_mode_matrix_oracles (ObservedSd 1/SD^2 WLS) ===\n")
wxs <- c(1, 2, 3, 4, 5)
wys <- c(3.1, 5.4, 6.8, 9.6, 10.5)
wsds <- c(0.2, 0.5, 0.25, 1.0, 0.4)
fwls <- lm(wys ~ wxs, weights = 1 / wsds^2)
swls <- summary(fwls)$coefficients
ci_wls <- confint(fwls, level = 0.95)
cat(sprintf("WLS Intercept=%.12f SE=%.12f CI=[%.12f, %.12f]\n",
            swls[1, 1], swls[1, 2], ci_wls[1, 1], ci_wls[1, 2]))
cat(sprintf("WLS Slope    =%.12f SE=%.12f CI=[%.12f, %.12f]\n",
            swls[2, 1], swls[2, 2], ci_wls[2, 1], ci_wls[2, 2]))
cat(sprintf("WLS wSS=%.12f wR2=%.12f qt(0.975,3)=%.15f\n",
            sum(resid(fwls)^2 / wsds^2), summary(fwls)$r.squared, qt(0.975, 3)))

source("crates/testkit/reference/oracle_io.R")

# 1. edge_matrix.json
edge_path <- "crates/fit/tests/oracles/edge_matrix.json"
cf_edge <- oracle_load_case_file(edge_path)
cf_edge <- oracle_set_expected(cf_edge, "edge_03a_wls_1_over_y2", unname(coef(f_y2)[1]), "y_intercept")
cf_edge <- oracle_set_expected(cf_edge, "edge_03a_wls_1_over_y2", unname(coef(f_y2)[2]), "slope")
cf_edge <- oracle_set_expected(cf_edge, "edge_03a_wls_1_over_y2", sum((resid(f_y2)^2) / y_obs^2), "weighted_ss")
cf_edge <- oracle_set_expected(cf_edge, "edge_03a_wls_1_over_sd2", unname(coef(f_sd2)[1]), "y_intercept")
cf_edge <- oracle_set_expected(cf_edge, "edge_03a_wls_1_over_sd2", unname(coef(f_sd2)[2]), "slope")
cf_edge <- oracle_set_expected(cf_edge, "edge_03a_wls_1_over_sd2", sum((resid(f_sd2)^2) / sd_obs^2), "weighted_ss")
cf_edge <- oracle_set_expected(cf_edge, "edge_03a_exp_10_decades_1_over_y2", exp(f_exp$par[1]), "y0")
cf_edge <- oracle_set_expected(cf_edge, "edge_03a_exp_10_decades_1_over_y2", f_exp$par[2], "k")
cf_edge <- oracle_set_expected(cf_edge, "edge_03a_exp_10_decades_1_over_y2", f_exp$value, "weighted_ss")
cf_edge <- oracle_set_expected(cf_edge, "edge_04a_extra_ss_f_sig", 5.6, "f_stat")
cf_edge <- oracle_set_expected(cf_edge, "edge_04a_extra_ss_f_sig", pf(5.60, 1, 7, lower.tail = FALSE), "p_value")
cf_edge <- oracle_set_expected(cf_edge, "edge_04a_extra_ss_f_ns", 5.58, "f_stat")
cf_edge <- oracle_set_expected(cf_edge, "edge_04a_extra_ss_f_ns", pf(5.58, 1, 7, lower.tail = FALSE), "p_value")
cf_edge <- oracle_set_expected(cf_edge, "edge_04a_small_sample_aicc", aicc_gauss(10.0, 2, 8), "aicc_a")
cf_edge <- oracle_set_expected(cf_edge, "edge_04a_small_sample_aicc", aicc_gauss(4.8, 4, 8), "aicc_b")
cf_edge <- oracle_record_versions(cf_edge)
oracle_save_case_file(edge_path, cf_edge)

# 2. fit_oracles_r461.json
r461_path <- "crates/fit/tests/oracles/fit_oracles_r461.json"
cf_r461 <- oracle_load_case_file(r461_path)
cf_r461 <- oracle_set_expected(cf_r461, "lilliefors_benchmarks", lillie_d(c(0.1, 0.2, 0.3, 0.4, 10.0)), "n5_skew_dn")
cf_r461 <- oracle_set_expected(cf_r461, "lilliefors_benchmarks", lillie_d(c(-1.42, -1.05, -0.78, -0.45, -0.22, -0.08, 0.05, 0.19, 0.34, 0.51, 0.68, 0.92, 1.15, 1.38, 1.74)), "normal_15_dn")
cf_r461 <- oracle_set_expected(cf_r461, "lilliefors_benchmarks", lillie_d(c(0.1, 0.2, 0.25, 0.3, 0.4, 0.55, 0.8, 1.2, 2.1, 3.5, 6.0, 12.5)), "skewed_12_dn")
cf_r461 <- oracle_set_expected(cf_r461, "lilliefors_benchmarks", lillie_d(-log(1 - (0:99 + 0.5) / 100)), "exp_100_dn")
cf_r461 <- oracle_set_expected(cf_r461, "rout20_rsdr_and_bh", rsdr20, "rsdr")
cf_r461 <- oracle_set_expected(cf_r461, "rout20_rsdr_and_bh", p18, "p_rank_1")
cf_r461 <- oracle_set_expected(cf_r461, "rout20_rsdr_and_bh", p14, "p_rank_2")
cf_r461 <- oracle_set_expected(cf_r461, "rout20_rsdr_and_bh", p11, "p_rank_3")
cf_r461 <- oracle_set_expected(cf_r461, "rout20_rsdr_and_bh", min(1, p14 * 20 / 2), "q_rank_2")
cf_r461 <- oracle_set_expected(cf_r461, "rout20_rsdr_and_bh", min(1, p11 * 20 / 3), "q_rank_3")
cf_r461 <- oracle_set_expected(cf_r461, "poisson_decay_ic_and_lrt", aicc2, "aicc_2")
cf_r461 <- oracle_set_expected(cf_r461, "poisson_decay_ic_and_lrt", bic2, "bic_2")
cf_r461 <- oracle_set_expected(cf_r461, "poisson_decay_ic_and_lrt", aicc3, "aicc_3")
cf_r461 <- oracle_set_expected(cf_r461, "poisson_decay_ic_and_lrt", aicc3 - aicc2, "delta_aicc")
cf_r461 <- oracle_set_expected(cf_r461, "poisson_decay_ic_and_lrt", lrt_plat, "lrt_stat")
cf_r461 <- oracle_set_expected(cf_r461, "poisson_decay_ic_and_lrt", pchisq(lrt_plat, 1, lower.tail = FALSE), "lrt_p")
cf_r461 <- oracle_record_versions(cf_r461)
oracle_save_case_file(r461_path, cf_r461)

# 3. summary_mode_wls.json
wls_path <- "crates/fit/tests/oracles/summary_mode_wls.json"
cf_wls <- oracle_load_case_file(wls_path)
cf_wls <- oracle_set_expected(cf_wls, "observed_sd_wls_straight_line", swls[2, 1], "slope")
cf_wls <- oracle_set_expected(cf_wls, "observed_sd_wls_straight_line", swls[1, 1], "intercept")
cf_wls <- oracle_set_expected(cf_wls, "observed_sd_wls_straight_line", summary(fwls)$r.squared, "weighted_r2")
cf_wls <- oracle_set_expected(cf_wls, "observed_sd_wls_straight_line", as.numeric(df.residual(fwls)), "df")
cf_wls <- oracle_set_expected(cf_wls, "observed_sd_wls_straight_line", sum(resid(fwls)^2 / wsds^2), "weighted_ss")
cf_wls <- oracle_set_expected(cf_wls, "observed_sd_wls_straight_line", swls[2, 2], "se_slope")
cf_wls <- oracle_set_expected(cf_wls, "observed_sd_wls_straight_line", swls[1, 2], "se_intercept")
cf_wls <- oracle_set_expected(cf_wls, "observed_sd_wls_straight_line", ci_wls[2, 1], "ci_slope_lo")
cf_wls <- oracle_set_expected(cf_wls, "observed_sd_wls_straight_line", ci_wls[2, 2], "ci_slope_hi")
cf_wls <- oracle_set_expected(cf_wls, "observed_sd_wls_straight_line", ci_wls[1, 1], "ci_intercept_lo")
cf_wls <- oracle_set_expected(cf_wls, "observed_sd_wls_straight_line", ci_wls[1, 2], "ci_intercept_hi")
cf_wls <- oracle_record_versions(cf_wls)
oracle_save_case_file(wls_path, cf_wls)
cat(sprintf("Wrote %s, %s, %s\n", edge_path, r461_path, wls_path))
