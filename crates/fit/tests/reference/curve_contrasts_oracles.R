# Independent base R 4.6.1 reference generator for `crates/fit/tests/oracles/curve_contrasts.json`.
# Uses only base R `stats` (nls, confint, vcov, anova, pt, p.adjust) — zero external R packages.
#
# Run from repository root:
#   Rscript crates/fit/tests/reference/curve_contrasts_oracles.R [case_file_path]

source("crates/testkit/reference/oracle_io.R")

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/fit/tests/oracles/curve_contrasts.json"

# ============================================================================
# Case 1: Two 4PL log-agonist curves with shared Bottom, Top, HillSlope
# ============================================================================
x_4pl <- c(-9.0, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5, -5.0, -4.5)
y_a_4pl <- c(5.2, 6.8, 11.4, 23.1, 46.5, 72.8, 88.2, 95.4, 98.1, 99.3)
y_b_4pl <- c(4.9, 5.4, 7.1, 12.6, 26.4, 51.8, 76.9, 90.3, 96.2, 98.7)

df_c1 <- data.frame(
  x = c(x_4pl, x_4pl),
  y = c(y_a_4pl, y_b_4pl),
  is_b = c(rep(0.0, length(x_4pl)), rep(1.0, length(x_4pl)))
)

fit_c1 <- stats::nls(
  y ~ bottom + (top - bottom) / (1.0 + 10.0^((logec50_a + is_b * delta - x) * h)),
  data = df_c1,
  start = list(bottom = 5.0, top = 100.0, logec50_a = -7.0, delta = 0.5, h = 1.0),
  control = stats::nls.control(tol = 1e-7, minFactor = 1e-8, maxiter = 500L)
)
fit_c1_null <- stats::nls(
  y ~ bottom + (top - bottom) / (1.0 + 10.0^((logec50_a - x) * h)),
  data = df_c1,
  start = list(bottom = 5.0, top = 100.0, logec50_a = -6.7, h = 1.0),
  control = stats::nls.control(tol = 1e-7, minFactor = 1e-8, maxiter = 500L)
)

c1_delta <- unname(stats::coef(fit_c1)["delta"])
c1_se <- sqrt(stats::vcov(fit_c1)["delta", "delta"])
c1_df <- stats::df.residual(fit_c1)
c1_tcrit <- stats::qt(0.975, df = c1_df)
c1_wald_lo <- c1_delta - c1_tcrit * c1_se
c1_wald_hi <- c1_delta + c1_tcrit * c1_se
c1_prof <- unname(stats::confint(fit_c1, parm = "delta", level = 0.95))
c1_prof_lo <- c1_prof[1L]
c1_prof_hi <- c1_prof[2L]
c1_ratio <- 10.0^c1_delta
c1_ratio_prof_lo <- 10.0^c1_prof_lo
c1_ratio_prof_hi <- 10.0^c1_prof_hi
c1_anova <- stats::anova(fit_c1_null, fit_c1)
c1_p_prof <- c1_anova[["Pr(>F)"]][2L]
c1_p_wald <- 2.0 * stats::pt(abs(c1_delta / c1_se), df = c1_df, lower.tail = FALSE)

# ============================================================================
# Case 2: Two Michaelis-Menten curves with unshared Vmax and Km (joint pooled variance)
# ============================================================================
x_mm <- c(0.5, 1.0, 2.0, 4.0, 8.0, 16.0, 32.0, 64.0)
y_a_mm <- c(18.2, 31.5, 49.0, 65.4, 79.1, 87.6, 93.2, 96.0)
y_b_mm <- c(11.1, 20.4, 34.8, 52.1, 69.5, 81.8, 89.4, 94.1)

df_c2 <- data.frame(
  x = c(x_mm, x_mm),
  y = c(y_a_mm, y_b_mm),
  is_b = c(rep(0.0, length(x_mm)), rep(1.0, length(x_mm)))
)

fit_c2 <- stats::nls(
  y ~ ((1.0 - is_b) * vmax_a + is_b * vmax_b) * x / (km_a + is_b * delta_km + x),
  data = df_c2,
  start = list(vmax_a = 100.0, vmax_b = 100.0, km_a = 2.0, delta_km = 2.0),
  control = stats::nls.control(tol = 1e-7, minFactor = 1e-8, maxiter = 500L)
)
fit_c2_null <- stats::nls(
  y ~ ((1.0 - is_b) * vmax_a + is_b * vmax_b) * x / (km_a + x),
  data = df_c2,
  start = list(vmax_a = 100.0, vmax_b = 100.0, km_a = 3.0),
  control = stats::nls.control(tol = 1e-7, minFactor = 1e-8, maxiter = 500L)
)

c2_delta <- unname(stats::coef(fit_c2)["delta_km"])
c2_se <- sqrt(stats::vcov(fit_c2)["delta_km", "delta_km"])
c2_df <- stats::df.residual(fit_c2)
c2_tcrit <- stats::qt(0.975, df = c2_df)
c2_wald_lo <- c2_delta - c2_tcrit * c2_se
c2_wald_hi <- c2_delta + c2_tcrit * c2_se
c2_prof <- unname(stats::confint(fit_c2, parm = "delta_km", level = 0.95))
c2_prof_lo <- c2_prof[1L]
c2_prof_hi <- c2_prof[2L]
c2_p_prof <- stats::anova(fit_c2_null, fit_c2)[["Pr(>F)"]][2L]

# ============================================================================
# Case 3: Three 4PL curves (Control A, Drug B, Drug C) with shared plateaus & slope
# ============================================================================
y_c_4pl <- c(5.1, 6.2, 9.5, 19.2, 41.0, 68.1, 85.4, 93.8, 97.6, 99.1)

df_c3 <- data.frame(
  x = c(x_4pl, x_4pl, x_4pl),
  y = c(y_a_4pl, y_b_4pl, y_c_4pl),
  is_b = c(rep(0.0, length(x_4pl)), rep(1.0, length(x_4pl)), rep(0.0, length(x_4pl))),
  is_c = c(rep(0.0, length(x_4pl)), rep(0.0, length(x_4pl)), rep(1.0, length(x_4pl)))
)

fit_c3 <- stats::nls(
  y ~ bottom + (top - bottom) / (1.0 + 10.0^((logec50_a + is_b * d_ba + is_c * d_ca - x) * h)),
  data = df_c3,
  start = list(bottom = 5.0, top = 100.0, logec50_a = -7.0, d_ba = 0.5, d_ca = 0.1, h = 1.0),
  control = stats::nls.control(tol = 1e-7, minFactor = 1e-8, maxiter = 500L)
)
V3 <- stats::vcov(fit_c3)
c3_df <- stats::df.residual(fit_c3)
d_ba <- unname(stats::coef(fit_c3)["d_ba"])
d_ca <- unname(stats::coef(fit_c3)["d_ca"])
d_cb <- d_ca - d_ba
se_ba <- sqrt(V3["d_ba", "d_ba"])
se_ca <- sqrt(V3["d_ca", "d_ca"])
se_cb <- sqrt(V3["d_ba", "d_ba"] + V3["d_ca", "d_ca"] - 2.0 * V3["d_ba", "d_ca"])

p_wald_all <- c(
  2.0 * stats::pt(abs(d_ba / se_ba), df = c3_df, lower.tail = FALSE),
  2.0 * stats::pt(abs(d_ca / se_ca), df = c3_df, lower.tail = FALSE),
  2.0 * stats::pt(abs(d_cb / se_cb), df = c3_df, lower.tail = FALSE)
)
p_holm_all <- stats::p.adjust(p_wald_all, method = "holm")
p_bh_all <- stats::p.adjust(p_wald_all, method = "BH")
p_holm_ctrl <- stats::p.adjust(p_wald_all[1:2], method = "holm")

empty_obj <- structure(list(), names = character(0))
approx_a <- function(name, val, abs_tol = 1e-5, rel_tol = 1e-4) {
  list(name = name, expected = val, comparator = list(kind = "approx", abs_tol = abs_tol, rel_tol = rel_tol))
}
rel_a <- function(name, val, tol = 1e-3) {
  list(name = name, expected = val, comparator = list(kind = "rel", tol = tol))
}

cf <- list(
  schema_version = 1L,
  generator = "crates/fit/tests/reference/curve_contrasts_oracles.R",
  versions = list(R = paste(R.version$major, R.version$minor, sep = ".")),
  notes = "Direct parameter contrast, reparameterized profile-likelihood CI, fold-change ratio, and Holm/BH multiplicity D1 oracles generated via base R 4.6.1 stats::{nls,confint,vcov,anova,p.adjust}.",
  cases = list(
    list(
      id = "two_curve_4pl_shared_nuisance_logec50_contrast",
      kind = "tool",
      source = "base R 4.6.1 stats::nls + stats::confint + stats::vcov + stats::anova",
      inputs = empty_obj,
      settings = empty_obj,
      assertions = list(
        approx_a("delta_hat", c1_delta, 1e-6, 1e-6),
        approx_a("se_joint", c1_se, 1e-6, 1e-5),
        approx_a("wald_ci_lo", c1_wald_lo, 1e-5, 1e-5),
        approx_a("wald_ci_hi", c1_wald_hi, 1e-5, 1e-5),
        approx_a("profile_ci_lo", c1_prof_lo, 2e-4, 5e-4),
        approx_a("profile_ci_hi", c1_prof_hi, 2e-4, 5e-4),
        approx_a("fold_change_ratio", c1_ratio, 1e-5, 1e-5),
        approx_a("fold_change_profile_lo", c1_ratio_prof_lo, 1e-3, 1e-3),
        approx_a("fold_change_profile_hi", c1_ratio_prof_hi, 1e-3, 1e-3),
        rel_a("p_value_profile", c1_p_prof, 1e-3),
        rel_a("p_value_wald", c1_p_wald, 1e-3)
      )
    ),
    list(
      id = "two_curve_mm_unshared_nuisance_km_contrast",
      kind = "tool",
      source = "base R 4.6.1 stats::nls + stats::confint + stats::vcov + stats::anova",
      inputs = empty_obj,
      settings = empty_obj,
      assertions = list(
        approx_a("delta_km", c2_delta, 1e-5, 1e-5),
        approx_a("se_joint_km", c2_se, 1e-5, 1e-4),
        approx_a("wald_ci_lo", c2_wald_lo, 1e-4, 1e-4),
        approx_a("wald_ci_hi", c2_wald_hi, 1e-4, 1e-4),
        approx_a("profile_ci_lo", c2_prof_lo, 5e-4, 1e-3),
        approx_a("profile_ci_hi", c2_prof_hi, 5e-4, 1e-3),
        rel_a("p_value_profile", c2_p_prof, 1e-3)
      )
    ),
    list(
      id = "three_curve_4pl_pairwise_multiplicity",
      kind = "tool",
      source = "base R 4.6.1 stats::nls + stats::vcov + stats::p.adjust(holm/BH)",
      inputs = empty_obj,
      settings = empty_obj,
      assertions = list(
        approx_a("d_ba", d_ba, 1e-6, 1e-6),
        approx_a("d_ca", d_ca, 1e-6, 1e-6),
        approx_a("d_cb", d_cb, 1e-6, 1e-6),
        approx_a("se_ba", se_ba, 1e-6, 1e-5),
        approx_a("se_ca", se_ca, 1e-6, 1e-5),
        approx_a("se_cb", se_cb, 1e-6, 1e-5),
        rel_a("p_holm_ba", p_holm_all[1L], 1e-3),
        rel_a("p_holm_ca", p_holm_all[2L], 1e-3),
        rel_a("p_holm_cb", p_holm_all[3L], 1e-3),
        rel_a("p_bh_ba", p_bh_all[1L], 1e-3),
        rel_a("p_bh_ca", p_bh_all[2L], 1e-3),
        rel_a("p_bh_cb", p_bh_all[3L], 1e-3),
        rel_a("p_holm_ctrl_ba", p_holm_ctrl[1L], 1e-3),
        rel_a("p_holm_ctrl_ca", p_holm_ctrl[2L], 1e-3)
      )
    )
  )
)

oracle_save_case_file(case_path, cf)
cat(sprintf(
  "Generated %s\n  C1: delta=%.6f se=%.6f prof=[%.6f, %.6f] ratio=%.6f\n  C2: delta_km=%.6f se=%.6f prof=[%.6f, %.6f]\n  C3: d_ba=%.6f d_ca=%.6f d_cb=%.6f holm_ca=%.6g bh_ca=%.6g\n",
  case_path, c1_delta, c1_se, c1_prof_lo, c1_prof_hi, c1_ratio,
  c2_delta, c2_se, c2_prof_lo, c2_prof_hi,
  d_ba, d_ca, d_cb, p_holm_all[2L], p_bh_all[2L]
))
