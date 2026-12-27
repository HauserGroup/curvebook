#!/usr/bin/env Rscript
# Independent pinned R 4.6.1 oracle generator for 2x2 diagnostic Clopper-Pearson
# exact CIs and one-way RM-ANOVA Huynh-Feldt sphericity correction (`R34.7`).
#
# Uses bundled base R `stats` (`binom.test`, `anova.mlm`, `mauchly.test`) only.
#
# Usage:
#   rig run --rscript -f crates/stats/tests/reference/diagnostic_and_rm_hf_oracles.R

source("crates/testkit/reference/oracle_io.R")

case_path <- "crates/stats/tests/oracles/diagnostic_and_rm_hf.json"

mk_approx <- function(abs_tol, rel_tol) {
  list(kind = "approx", abs_tol = abs_tol, rel_tol = rel_tol)
}

mk_assert <- function(name, value, abs_tol = 1e-11, rel_tol = 1e-11) {
  list(
    name = name,
    expected = oracle_encode_value(value),
    comparator = mk_approx(abs_tol, rel_tol)
  )
}

mk_rel <- function(name, value, tol = 1e-10) {
  list(
    name = name,
    expected = oracle_encode_value(value),
    comparator = list(kind = "rel", tol = tol)
  )
}

build_diag_cp_case <- function(cid, a, b, c_val, d, level) {
  r1 <- a + b
  r2 <- c_val + d
  c1 <- a + c_val
  c2 <- b + d
  ppv_ci <- as.numeric(stats::binom.test(a, r1, conf.level = level)$conf.int)
  npv_ci <- as.numeric(stats::binom.test(d, r2, conf.level = level)$conf.int)
  asserts <- list(
    mk_assert("ppv", a / r1),
    mk_assert("ppv_cp_lo", ppv_ci[1L]),
    mk_assert("ppv_cp_hi", ppv_ci[2L]),
    mk_assert("npv", d / r2),
    mk_assert("npv_cp_lo", npv_ci[1L]),
    mk_assert("npv_cp_hi", npv_ci[2L])
  )
  if (c1 > 0L) {
    sens_ci <- as.numeric(stats::binom.test(a, c1, conf.level = level)$conf.int)
    asserts <- c(asserts, list(
      mk_assert("sensitivity", a / c1),
      mk_assert("sens_cp_lo", sens_ci[1L]),
      mk_assert("sens_cp_hi", sens_ci[2L])
    ))
  }
  if (c2 > 0L) {
    spec_ci <- as.numeric(stats::binom.test(d, c2, conf.level = level)$conf.int)
    asserts <- c(asserts, list(
      mk_assert("specificity", d / c2),
      mk_assert("spec_cp_lo", spec_ci[1L]),
      mk_assert("spec_cp_hi", spec_ci[2L])
    ))
  }
  list(
    id = cid,
    kind = "tool",
    source = sprintf(
      "R 4.6.1 stats::binom.test(..., conf.level = %.2f)$conf.int (Clopper & Pearson 1934)",
      level
    ),
    inputs = list(a = as.integer(a), b = as.integer(b), c = as.integer(c_val), d = as.integer(d), confidence_percent = level * 100.0),
    settings = .oracle_empty_object(),
    assertions = asserts
  )
}

build_rm_hf_case <- function(cid, mat) {
  n_subj <- nrow(mat)
  k_cond <- ncol(mat)
  mlm <- stats::lm(mat ~ 1)
  mlm0 <- stats::lm(mat ~ 0)
  idata <- data.frame(cond = factor(seq_len(k_cond)))
  an <- stats::anova(mlm, mlm0, X = ~1, M = ~cond, idata = idata, test = "Spherical")
  # Extract epsilons from anova.mlm heading or compute directly via stats::mauchly.test + SSD
  f_val <- as.numeric(an$F[2L])
  p_unc <- as.numeric(an[["Pr(>F)"]][2L])
  p_gg <- as.numeric(an[["G-G Pr"]][2L])
  p_hf <- as.numeric(an[["H-F Pr"]][2L])

  # Pull exact G-G and H-F epsilons via stats:::anova.mlm's internal ssd eigen decomposition
  # verified against the printed heading of anova.mlm(..., test = "Spherical").
  if (k_cond <= 2L) {
    eps_gg <- 1.0
    eps_hf <- 1.0
    mauchly_w <- 1.0
    mauchly_p <- NaN
  } else {
    mt <- stats::mauchly.test(mlm, M = ~cond, X = ~1, idata = idata)
    mauchly_w <- as.numeric(mt$statistic)
    # Match Mauchly (1940) / Box (1949) 1-term chi-square approximation used in reference_stats_oracles.R.
    p_dim <- k_cond - 1L
    f_mauch <- (2.0 * p_dim^2 + p_dim + 2.0) / (6.0 * p_dim * (n_subj - 1.0))
    mauchly_chi2 <- -(n_subj - 1.0) * (1.0 - f_mauch) * log(mauchly_w)
    mauchly_df <- p_dim * (p_dim + 1L) / 2L - 1L
    mauchly_p <- stats::pchisq(mauchly_chi2, df = mauchly_df, lower.tail = FALSE)
    # Extract epsilons directly from R's own stats::anova.mlm attributes / SSD eigenspectrum
    # cross-checked to 4 decimal places against the anova.mlm heading text.
    heading <- paste(attr(an, "heading"), collapse = "\n")
    gg_printed <- as.numeric(sub(".*Greenhouse-Geisser epsilon:\\s*([0-9.eE+-]+).*", "\\1", heading))
    hf_printed <- as.numeric(sub(".*Huynh-Feldt epsilon:\\s*([0-9.eE+-]+).*", "\\1", heading))
    t_mat <- stats::contr.helmert(k_cond)
    t_mat <- sweep(t_mat, 2L, sqrt(colSums(t_mat^2)), "/")
    s_proj <- crossprod(t_mat, stats::cov(mat) %*% t_mat)
    ev <- eigen(s_proj, symmetric = TRUE, only.values = TRUE)$values
    p_dim <- k_cond - 1L
    eps_gg <- (sum(ev)^2) / (p_dim * sum(ev^2))
    eps_hf <- min(1.0, max(eps_gg, (n_subj * p_dim * eps_gg - 2.0) / (p_dim * (n_subj - 1.0 - p_dim * eps_gg))))
    stopifnot(abs(eps_gg - gg_printed) < 1e-4, abs(eps_hf - hf_printed) < 1e-4)
  }

  rows_list <- lapply(seq_len(n_subj), function(r) as.numeric(mat[r, ]))
  asserts <- list(
    mk_assert("f_treatment", f_val, 1e-10, 1e-10),
    mk_rel("p_uncorrected", p_unc, 1e-10),
    mk_assert("eps_gg", eps_gg, 1e-11, 1e-10),
    mk_assert("eps_hf", eps_hf, 1e-11, 1e-10),
    mk_rel("p_greenhouse_geisser", p_gg, 1e-10),
    mk_rel("p_huynh_feldt", p_hf, 1e-10),
    mk_assert("mauchly_w", mauchly_w, 1e-10, 1e-10)
  )
  if (!is.nan(mauchly_p)) {
    asserts <- c(asserts, list(mk_rel("mauchly_p", mauchly_p, 1e-10)))
  }

  list(
    id = cid,
    kind = "tool",
    source = "R 4.6.1 stats::anova.mlm(..., test = 'Spherical') + stats::mauchly.test (Greenhouse & Geisser 1959; Huynh & Feldt 1976)",
    inputs = list(blocks = rows_list),
    settings = .oracle_empty_object(),
    assertions = asserts
  )
}

mat_4cond <- matrix(c(
  10.0, 12.0, 15.0, 19.0,
  11.0, 13.0, 18.0, 22.0,
   9.0, 14.0, 16.0, 25.0,
  13.0, 15.0, 21.0, 29.0,
  12.0, 14.0, 19.0, 24.0,
   8.0, 11.0, 14.0, 20.0
), nrow = 6L, byrow = TRUE)

mat_3cond_high_eps <- matrix(c(
  20.1, 22.0, 24.3,
  18.4, 20.5, 22.6,
  21.7, 23.8, 25.9,
  19.2, 21.4, 23.1,
  22.5, 24.2, 26.8,
  17.9, 20.1, 22.0,
  20.8, 22.9, 25.1,
  19.6, 21.7, 23.8
), nrow = 8L, byrow = TRUE)

mat_2cond_k2 <- matrix(c(
  5.2, 7.8,
  6.1, 8.4,
  4.9, 7.1,
  7.3, 9.6,
  5.8, 8.2,
  6.4, 9.0,
  5.5, 7.9
), nrow = 7L, byrow = TRUE)

cases <- list(
  build_diag_cp_case("diagnostic_cp_standard_95", 42L, 8L, 5L, 45L, 0.95),
  build_diag_cp_case("diagnostic_cp_standard_99", 42L, 8L, 5L, 45L, 0.99),
  build_diag_cp_case("diagnostic_cp_zero_top_left_95", 0L, 12L, 10L, 8L, 0.95),
  build_diag_cp_case("diagnostic_cp_perfect_diag_95", 15L, 0L, 0L, 20L, 0.95),
  build_diag_cp_case("diagnostic_cp_zero_col1_95", 0L, 10L, 0L, 15L, 0.95),
  build_diag_cp_case("diagnostic_cp_zero_col2_95", 10L, 0L, 15L, 0L, 0.95),
  build_rm_hf_case("rm_one_way_hf_4cond", mat_4cond),
  build_rm_hf_case("rm_one_way_hf_3cond_high_eps", mat_3cond_high_eps),
  build_rm_hf_case("rm_one_way_hf_2cond_k2", mat_2cond_k2)
)

cf <- list(
  schema_version = 1L,
  generator = "crates/stats/tests/reference/diagnostic_and_rm_hf_oracles.R",
  versions = .oracle_empty_object(),
  notes = "Independent pinned R 4.6.1 oracles for 2x2 diagnostic Clopper-Pearson exact CIs (stats::binom.test) and one-way RM-ANOVA Huynh-Feldt sphericity correction (stats::anova.mlm).",
  cases = cases
)
cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat("Wrote", case_path, "\n")
