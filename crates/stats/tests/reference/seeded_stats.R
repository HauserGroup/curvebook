#!/usr/bin/env Rscript
# Deterministic seeded R 4.6.1 reference oracle generator for `crates/stats` (R28.9):
#   - `crates/stats/tests/oracles/seeded_stats.json`
#
# Uses ONLY bundled R 4.6.1 (`base`, `stats`, `survival`) plus
# `crates/testkit/reference/oracle_io.R` (zero external CRAN dependencies).
#
# Usage:
#   Rscript crates/stats/tests/reference/seeded_stats.R [output_path]

suppressPackageStartupMessages(library(survival))

args <- commandArgs(trailingOnly = TRUE)

script_file <- sub("^--file=", "", grep("^--file=", commandArgs(trailingOnly = FALSE), value = TRUE)[1L])
repo_root <- normalizePath(file.path(dirname(script_file), "..", "..", "..", ".."), mustWork = TRUE)
source(file.path(repo_root, "crates", "testkit", "reference", "oracle_io.R"))

out_path <- if (length(args) >= 1L && nzchar(args[[1L]])) {
  args[[1L]]
} else {
  file.path(repo_root, "crates", "stats", "tests", "oracles", "seeded_stats.json")
}

# Pin RNG stream for deterministic cross-run reproducibility.
suppressWarnings(RNGversion("4.6.1"))
set.seed(280902L, kind = "Mersenne-Twister", normal.kind = "Inversion", sample.kind = "Rejection")

r4 <- function(x) round(x, 4L)

mk_assertion <- function(name, expected, abs_tol, rel_tol, notes = NULL) {
  a <- list(
    name = name,
    expected = oracle_encode_value(expected),
    comparator = list(kind = "approx", abs_tol = abs_tol, rel_tol = rel_tol)
  )
  if (!is.null(notes)) a$notes <- notes
  a
}

mk_case <- function(id, section, inputs, assertions, settings = .oracle_empty_object(), notes = NULL) {
  c_obj <- list(
    id = id,
    kind = "tool",
    source = sprintf("crates/stats/tests/reference/seeded_stats.R#%s (R 4.6.1 seed=280902)", section),
    inputs = lapply(inputs, oracle_encode_value),
    settings = lapply(settings, oracle_encode_value)
  )
  if (!is.null(notes)) c_obj$notes <- notes
  c_obj$assertions <- assertions
  c_obj
}

cases <- list()

# ============================================================================
# 1. Two-group parametric: Student & Welch t-test (unbalanced, ties, near-degenerate)
# ============================================================================
add_two_group_t_case <- function(id, a, b, notes) {
  st <- stats::t.test(a, b, var.equal = TRUE, conf.level = 0.95)
  we <- stats::t.test(a, b, var.equal = FALSE, conf.level = 0.95)
  cases[[length(cases) + 1L]] <<- mk_case(
    id, "two_group_t",
    list(a = a, b = b),
    list(
      mk_assertion("student_t", unname(st$statistic), 1e-11, 1e-10),
      mk_assertion("student_df", unname(st$parameter), 1e-12, 1e-12),
      mk_assertion("student_p", unname(st$p.value), 1e-12, 1e-10),
      mk_assertion("student_ci_lo", unname(st$conf.int[1L]), 1e-10, 1e-10),
      mk_assertion("student_ci_hi", unname(st$conf.int[2L]), 1e-10, 1e-10),
      mk_assertion("welch_t", unname(we$statistic), 1e-11, 1e-10),
      mk_assertion("welch_df", unname(we$parameter), 1e-11, 1e-10),
      mk_assertion("welch_p", unname(we$p.value), 1e-12, 1e-10),
      mk_assertion("welch_ci_lo", unname(we$conf.int[1L]), 1e-10, 1e-10),
      mk_assertion("welch_ci_hi", unname(we$conf.int[2L]), 1e-10, 1e-10)
    ),
    notes = notes
  )
}

add_two_group_t_case(
  "two_group_unbalanced_random_1",
  r4(stats::rnorm(7L, mean = 12.5, sd = 3.2)),
  r4(stats::rnorm(23L, mean = 9.8, sd = 1.4)),
  "Unbalanced random sizes (7 vs 23) with unequal variances."
)
add_two_group_t_case(
  "two_group_unbalanced_random_2",
  r4(stats::rnorm(19L, mean = -4.0, sd = 0.8)),
  r4(stats::rnorm(5L, mean = -1.2, sd = 5.5)),
  "Unbalanced (19 vs 5) with high variance in smaller group (low Welch df)."
)
add_two_group_t_case(
  "two_group_heavily_tied",
  as.numeric(sample(1L:5L, 14L, replace = TRUE)),
  as.numeric(sample(2L:6L, 11L, replace = TRUE)),
  "Discrete integer-valued samples with heavy ties."
)
add_two_group_t_case(
  "two_group_near_degenerate_tiny_var",
  round(10.0 + stats::rnorm(3L, 0, 1e-4), 6L),
  r4(stats::rnorm(9L, mean = 11.5, sd = 2.0)),
  "Near-degenerate tiny variance in n=3 group vs normal variance in n=9 group."
)
add_two_group_t_case(
  "two_group_large_offset",
  1e6 + r4(stats::rnorm(11L, mean = 0.5, sd = 1.2)),
  1e6 + r4(stats::rnorm(17L, mean = -0.3, sd = 1.8)),
  "Large constant offset (+1e6) testing catastrophic cancellation resilience."
)

# ============================================================================
# 2. Two-group nonparametric: Mann-Whitney U & Wilcoxon signed-rank
# ============================================================================
{
  # Untied small exact Mann-Whitney
  a <- r4(stats::rnorm(6L, 5.0, 1.5))
  b <- r4(stats::rnorm(9L, 3.8, 1.8))
  mw <- stats::wilcox.test(a, b, exact = TRUE, correct = FALSE)
  cases[[length(cases) + 1L]] <- mk_case(
    "mann_whitney_untied_small", "mann_whitney",
    list(a = a, b = b),
    list(
      mk_assertion("u_a", unname(mw$statistic), 1e-12, 1e-12),
      mk_assertion("p_value", unname(mw$p.value), 1e-12, 1e-11)
    ),
    settings = list(exact = TRUE),
    notes = "Untied unbalanced small samples (6 vs 9) verified against exact wilcox.test."
  )

  # Tied unbalanced Mann-Whitney (asymptotic tie + continuity correction)
  a2 <- as.numeric(sample(1L:8L, 12L, replace = TRUE))
  b2 <- as.numeric(sample(3L:10L, 21L, replace = TRUE))
  mw2 <- suppressWarnings(stats::wilcox.test(a2, b2, exact = FALSE, correct = TRUE))
  cases[[length(cases) + 1L]] <- mk_case(
    "mann_whitney_tied_unbalanced", "mann_whitney",
    list(a = a2, b = b2),
    list(
      mk_assertion("u_a", unname(mw2$statistic), 1e-12, 1e-12),
      mk_assertion("p_value", unname(mw2$p.value), 1e-11, 1e-10)
    ),
    settings = list(exact = FALSE),
    notes = "Tied unbalanced samples (12 vs 21) with asymptotic tie & continuity correction."
  )

  # Near-degenerate binary ties in Mann-Whitney
  a3 <- as.numeric(sample(c(0L, 1L, 2L), 9L, replace = TRUE, prob = c(0.5, 0.4, 0.1)))
  b3 <- as.numeric(sample(c(0L, 1L, 2L), 15L, replace = TRUE, prob = c(0.2, 0.4, 0.4)))
  mw3 <- suppressWarnings(stats::wilcox.test(a3, b3, exact = FALSE, correct = TRUE))
  cases[[length(cases) + 1L]] <- mk_case(
    "mann_whitney_near_degenerate_ties", "mann_whitney",
    list(a = a3, b = b3),
    list(
      mk_assertion("u_a", unname(mw3$statistic), 1e-12, 1e-12),
      mk_assertion("p_value", unname(mw3$p.value), 1e-11, 1e-10)
    ),
    settings = list(exact = FALSE),
    notes = "Near-degenerate 3-level discrete data with extreme tie clusters."
  )

  # Wilcoxon signed-rank: untied small exact
  pa <- r4(stats::rnorm(11L, 10.0, 2.0))
  pb <- r4(pa - stats::rnorm(11L, 1.1, 1.3))
  wx <- stats::wilcox.test(pa, pb, paired = TRUE, exact = TRUE, correct = FALSE)
  cases[[length(cases) + 1L]] <- mk_case(
    "wilcoxon_paired_untied_small", "wilcoxon_paired",
    list(a = pa, b = pb),
    list(
      mk_assertion("w_plus", unname(wx$statistic), 1e-12, 1e-12),
      mk_assertion("p_value", unname(wx$p.value), 1e-12, 1e-11)
    ),
    notes = "Untied small paired sample (n=11) exact Wilcoxon signed-rank."
  )

  # Wilcoxon signed-rank: ties and zeros (classic zero exclusion, asymptotic)
  pa2 <- as.numeric(sample(1L:12L, 24L, replace = TRUE))
  diffs2 <- as.numeric(sample(c(-3L, -2L, -1L, 0L, 0L, 1L, 2L, 3L, 4L), 24L, replace = TRUE))
  pb2 <- pa2 - diffs2
  wx2 <- suppressWarnings(stats::wilcox.test(pa2, pb2, paired = TRUE, exact = FALSE, correct = TRUE))
  cases[[length(cases) + 1L]] <- mk_case(
    "wilcoxon_paired_ties_and_zeros_1", "wilcoxon_paired",
    list(a = pa2, b = pb2),
    list(
      mk_assertion("w_plus", unname(wx2$statistic), 1e-12, 1e-12),
      mk_assertion("p_value", unname(wx2$p.value), 1e-11, 1e-10)
    ),
    notes = "Paired sample (n=24) with zero differences and tied nonzero |d|."
  )

  # Wilcoxon signed-rank: heavy zeros and ties
  pa3 <- as.numeric(sample(5L:15L, 30L, replace = TRUE))
  diffs3 <- as.numeric(sample(c(-2L, -1L, 0L, 0L, 0L, 1L, 2L), 30L, replace = TRUE))
  pb3 <- pa3 - diffs3
  wx3 <- suppressWarnings(stats::wilcox.test(pa3, pb3, paired = TRUE, exact = FALSE, correct = TRUE))
  cases[[length(cases) + 1L]] <- mk_case(
    "wilcoxon_paired_ties_and_zeros_2", "wilcoxon_paired",
    list(a = pa3, b = pb3),
    list(
      mk_assertion("w_plus", unname(wx3$statistic), 1e-12, 1e-12),
      mk_assertion("p_value", unname(wx3$p.value), 1e-11, 1e-10)
    ),
    notes = "Paired sample (n=30) with ~40% zero differences and heavy ties."
  )
}

# ============================================================================
# 3. One-way ANOVA (Ordinary, Welch, and Kruskal-Wallis)
# ============================================================================
add_one_way_case <- function(id, groups, include_welch, notes) {
  y <- unlist(groups, use.names = FALSE)
  g <- factor(rep(seq_along(groups), lengths(groups)))
  fit_aov <- summary(stats::aov(y ~ g))[[1L]]
  kw <- stats::kruskal.test(y ~ g)
  assertions <- list(
    mk_assertion("ss_between", fit_aov[["Sum Sq"]][1L], 1e-9, 1e-9),
    mk_assertion("ss_within", fit_aov[["Sum Sq"]][2L], 1e-9, 1e-9),
    mk_assertion("f_stat", fit_aov[["F value"]][1L], 1e-10, 1e-9),
    mk_assertion("f_p", fit_aov[["Pr(>F)"]][1L], 1e-11, 1e-9),
    mk_assertion("kw_h", unname(kw$statistic), 1e-11, 1e-10),
    mk_assertion("kw_p", unname(kw$p.value), 1e-11, 1e-10)
  )
  if (include_welch) {
    w <- stats::oneway.test(y ~ g, var.equal = FALSE)
    assertions <- c(assertions, list(
      mk_assertion("welch_w", unname(w$statistic), 1e-10, 1e-9),
      mk_assertion("welch_df2", unname(w$parameter[2L]), 1e-10, 1e-9),
      mk_assertion("welch_p", unname(w$p.value), 1e-11, 1e-9)
    ))
  }
  cases[[length(cases) + 1L]] <<- mk_case(
    id, "one_way_anova",
    list(groups = groups),
    assertions,
    settings = list(include_welch = include_welch),
    notes = notes
  )
}

add_one_way_case(
  "anova_unbalanced_3grp",
  list(
    r4(stats::rnorm(4L, 10.0, 1.2)),
    r4(stats::rnorm(15L, 13.5, 3.5)),
    r4(stats::rnorm(9L, 11.2, 2.1))
  ),
  TRUE,
  "Unbalanced 3-group heteroscedastic design (4, 15, 9)."
)
add_one_way_case(
  "anova_unbalanced_5grp_ties",
  list(
    as.numeric(sample(1L:6L, 3L, replace = TRUE)),
    as.numeric(sample(2L:7L, 12L, replace = TRUE)),
    as.numeric(sample(3L:8L, 7L, replace = TRUE)),
    as.numeric(sample(1L:5L, 19L, replace = TRUE)),
    as.numeric(sample(4L:9L, 6L, replace = TRUE))
  ),
  TRUE,
  "Unbalanced 5-group discrete integer design with heavy ties."
)
add_one_way_case(
  "anova_near_degenerate_small_n",
  list(
    r4(stats::rnorm(2L, 5.0, 0.2)),
    r4(stats::rnorm(3L, 8.0, 4.0)),
    r4(stats::rnorm(2L, 6.5, 0.5)),
    r4(stats::rnorm(8L, 7.2, 1.8))
  ),
  TRUE,
  "Near-degenerate tiny group sizes (2, 3, 2, 8) with 20x SD ratio."
)
add_one_way_case(
  "anova_large_offset",
  list(
    1e5 + r4(stats::rnorm(6L, 1.0, 0.9)),
    1e5 + r4(stats::rnorm(11L, 2.2, 1.3)),
    1e5 + r4(stats::rnorm(8L, 0.4, 1.1)),
    1e5 + r4(stats::rnorm(5L, 3.0, 1.5))
  ),
  TRUE,
  "Large constant offset (+1e5) across 4 unbalanced groups."
)
add_one_way_case(
  "anova_kruskal_heavy_ties",
  list(
    as.numeric(sample(c(1L, 2L, 3L), 10L, replace = TRUE, prob = c(0.6, 0.3, 0.1))),
    as.numeric(sample(c(1L, 2L, 3L), 14L, replace = TRUE, prob = c(0.2, 0.5, 0.3))),
    as.numeric(sample(c(1L, 2L, 3L), 8L, replace = TRUE, prob = c(0.1, 0.3, 0.6))),
    as.numeric(sample(c(1L, 2L, 3L), 12L, replace = TRUE, prob = c(0.3, 0.4, 0.3)))
  ),
  TRUE,
  "Extreme 3-level ordinal ties across 4 unbalanced groups."
)

# ============================================================================
# 4. Generalized Linear Models (Poisson & Logistic GLM)
# ============================================================================
add_poisson_case <- function(id, x_mat, y, notes) {
  df <- as.data.frame(x_mat)
  colnames(df) <- paste0("x", seq_len(ncol(x_mat)))
  df$y <- y
  fit <- stats::glm(y ~ ., data = df, family = stats::poisson(link = "log"), control = stats::glm.control(epsilon = 1e-14, maxit = 100L))
  sm <- summary(fit)
  cases[[length(cases) + 1L]] <<- mk_case(
    id, "poisson_glm",
    list(x = unname(x_mat), y = y),
    list(
      mk_assertion("beta", unname(stats::coef(fit)), 1e-8, 1e-7),
      mk_assertion("se", unname(sm$coefficients[, "Std. Error"]), 1e-8, 1e-7),
      mk_assertion("deviance_residual", unname(fit$deviance), 1e-8, 1e-8),
      mk_assertion("deviance_null", unname(fit$null.deviance), 1e-8, 1e-8),
      mk_assertion("aic", unname(stats::AIC(fit)), 1e-8, 1e-8)
    ),
    notes = notes
  )
}

{
  # Poisson 1: moderate counts, 2 predictors
  n1 <- 35L
  x1 <- cbind(r4(stats::rnorm(n1, 0, 1)), r4(stats::runif(n1, -1.5, 1.5)))
  y1 <- as.numeric(stats::rpois(n1, exp(0.8 + 0.45 * x1[, 1L] - 0.35 * x1[, 2L])))
  add_poisson_case("poisson_glm_seeded_1", x1, y1, "Seeded Poisson GLM (n=35, p=2, moderate counts).")

  # Poisson 2: sparse low counts with many zeros, 3 predictors
  n2 <- 42L
  x2 <- cbind(r4(stats::rnorm(n2)), r4(stats::rnorm(n2)), as.numeric(stats::rbinom(n2, 1L, 0.3)))
  y2 <- as.numeric(stats::rpois(n2, exp(-0.4 + 0.5 * x2[, 1L] - 0.4 * x2[, 2L] + 0.6 * x2[, 3L])))
  add_poisson_case("poisson_glm_seeded_2_sparse", x2, y2, "Seeded sparse Poisson GLM (n=42, p=3, high zero fraction).")

  # Poisson 3: unbalanced binary covariate (15%/85%) + continuous
  n3 <- 38L
  x3 <- cbind(as.numeric(stats::rbinom(n3, 1L, 0.18)), r4(stats::rnorm(n3, 0, 0.8)))
  y3 <- as.numeric(stats::rpois(n3, exp(1.2 - 0.6 * x3[, 1L] + 0.4 * x3[, 2L])))
  add_poisson_case("poisson_glm_seeded_3_unbalanced_cov", x3, y3, "Seeded Poisson GLM with unbalanced binary covariate.")
}

add_logistic_case <- function(id, x_mat, y, notes) {
  df <- as.data.frame(x_mat)
  colnames(df) <- paste0("x", seq_len(ncol(x_mat)))
  df$y <- y
  fit <- stats::glm(y ~ ., data = df, family = stats::binomial(link = "logit"), control = stats::glm.control(epsilon = 1e-14, maxit = 100L))
  sm <- summary(fit)
  cases[[length(cases) + 1L]] <<- mk_case(
    id, "logistic_glm",
    list(x = unname(x_mat), y = y),
    list(
      mk_assertion("beta", unname(stats::coef(fit)), 1e-7, 1e-6),
      mk_assertion("se", unname(sm$coefficients[, "Std. Error"]), 1e-7, 1e-6),
      mk_assertion("deviance_residual", unname(fit$deviance), 1e-8, 1e-7),
      mk_assertion("deviance_null", unname(fit$null.deviance), 1e-8, 1e-8),
      mk_assertion("aic", unname(stats::AIC(fit)), 1e-8, 1e-7)
    ),
    notes = notes
  )
}

{
  # Logistic 1: balanced binary outcome
  n1 <- 48L
  x1 <- cbind(r4(stats::rnorm(n1)), r4(stats::rnorm(n1)))
  p1 <- stats::plogis(0.2 + 0.9 * x1[, 1L] - 0.7 * x1[, 2L])
  y1 <- as.numeric(stats::rbinom(n1, 1L, p1))
  add_logistic_case("logistic_glm_seeded_1", x1, y1, "Seeded Logistic GLM (n=48, p=2, balanced outcome).")

  # Logistic 2: imbalanced rare events (~20%)
  n2 <- 55L
  x2 <- cbind(r4(stats::rnorm(n2)), as.numeric(stats::rbinom(n2, 1L, 0.35)))
  p2 <- stats::plogis(-1.3 + 0.8 * x2[, 1L] + 0.7 * x2[, 2L])
  y2 <- as.numeric(stats::rbinom(n2, 1L, p2))
  add_logistic_case("logistic_glm_seeded_2_rare_events", x2, y2, "Seeded Logistic GLM (n=55, imbalanced ~20% events).")

  # Logistic 3: 3 correlated predictors
  n3 <- 50L
  z <- stats::rnorm(n3)
  x3 <- cbind(r4(z), r4(0.75 * z + 0.66 * stats::rnorm(n3)), r4(stats::runif(n3, -1, 1)))
  p3 <- stats::plogis(-0.1 + 0.6 * x3[, 1L] - 0.5 * x3[, 2L] + 0.8 * x3[, 3L])
  y3 <- as.numeric(stats::rbinom(n3, 1L, p3))
  add_logistic_case("logistic_glm_seeded_3_correlated_preds", x3, y3, "Seeded Logistic GLM (n=50, 3 correlated predictors).")
}

# ============================================================================
# 5. Survival analysis: Kaplan-Meier, Log-Rank, and Cox PH (Efron & Breslow)
# ============================================================================
{
  # KM + Log-rank 1: 2 unbalanced arms with tied times and ~35% censoring
  ta <- as.numeric(sample(1L:15L, 14L, replace = TRUE))
  ea <- as.integer(stats::rbinom(14L, 1L, 0.65))
  tb <- as.numeric(sample(1L:15L, 26L, replace = TRUE))
  eb <- as.integer(stats::rbinom(26L, 1L, 0.65))
  km_a <- survival::survfit(survival::Surv(ta, ea) ~ 1)
  km_b <- survival::survfit(survival::Surv(tb, eb) ~ 1)
  df2 <- data.frame(
    time = c(ta, tb),
    event = c(ea, eb),
    grp = factor(c(rep("A", length(ta)), rep("B", length(tb))))
  )
  sd2 <- survival::survdiff(survival::Surv(time, event) ~ grp, data = df2)
  lr_p <- stats::pchisq(unname(sd2$chisq), df = 1, lower.tail = FALSE)
  cases[[length(cases) + 1L]] <- mk_case(
    "km_logrank_unbalanced_ties_1", "survival_km",
    list(time_a = ta, event_a = ea, time_b = tb, event_b = eb),
    list(
      mk_assertion("km_a_times", km_a$time, 1e-12, 1e-12),
      mk_assertion("km_a_surv", km_a$surv, 1e-12, 1e-11),
      mk_assertion("km_b_times", km_b$time, 1e-12, 1e-12),
      mk_assertion("km_b_surv", km_b$surv, 1e-12, 1e-11),
      mk_assertion("logrank_chi2", unname(sd2$chisq), 1e-10, 1e-9),
      mk_assertion("logrank_p", lr_p, 1e-11, 1e-9)
    ),
    notes = "Unbalanced 2-arm KM & log-rank with tied event/censoring times."
  )

  # KM + Log-rank 2: 3 unbalanced arms with heavy censoring (~60%)
  t1 <- as.numeric(sample(1L:12L, 12L, replace = TRUE)); e1 <- as.integer(stats::rbinom(12L, 1L, 0.45))
  t2 <- as.numeric(sample(1L:12L, 18L, replace = TRUE)); e2 <- as.integer(stats::rbinom(18L, 1L, 0.40))
  t3 <- as.numeric(sample(1L:12L, 9L, replace = TRUE));  e3 <- as.integer(stats::rbinom(9L, 1L, 0.50))
  km_1 <- survival::survfit(survival::Surv(t1, e1) ~ 1)
  df3 <- data.frame(
    time = c(t1, t2, t3),
    event = c(e1, e2, e3),
    grp = factor(c(rep("A", 12L), rep("B", 18L), rep("C", 9L)))
  )
  sd3 <- survival::survdiff(survival::Surv(time, event) ~ grp, data = df3)
  lr_p3 <- stats::pchisq(unname(sd3$chisq), df = 2, lower.tail = FALSE)
  cases[[length(cases) + 1L]] <- mk_case(
    "km_logrank_3arm_heavy_censoring", "survival_km",
    list(time_a = t1, event_a = e1, time_b = t2, event_b = e2, time_c = t3, event_c = e3),
    list(
      mk_assertion("km_a_times", km_1$time, 1e-12, 1e-12),
      mk_assertion("km_a_surv", km_1$surv, 1e-12, 1e-11),
      mk_assertion("logrank_chi2", unname(sd3$chisq), 1e-10, 1e-9),
      mk_assertion("logrank_p", lr_p3, 1e-11, 1e-9)
    ),
    notes = "Unbalanced 3-arm log-rank & KM with ~55-60% right-censoring and ties."
  )
}

add_cox_case <- function(id, time, event, x_mat, ties, notes) {
  df <- as.data.frame(x_mat)
  p_names <- paste0("x", seq_len(ncol(x_mat)))
  colnames(df) <- p_names
  df$time <- time
  df$event <- event
  fml <- stats::as.formula(paste("survival::Surv(time, event) ~", paste(p_names, collapse = " + ")))
  fit <- survival::coxph(fml, data = df, ties = ties, control = survival::coxph.control(eps = 1e-12, toler.chol = 1e-13, iter.max = 100L))
  sm <- summary(fit)
  cases[[length(cases) + 1L]] <<- mk_case(
    id, "cox_ph",
    list(time = time, event = as.integer(event), x = unname(x_mat)),
    list(
      mk_assertion("beta", unname(stats::coef(fit)), 1e-7, 1e-6),
      mk_assertion("se", unname(sm$coefficients[, "se(coef)"]), 1e-7, 1e-6),
      mk_assertion("loglik_null", unname(fit$loglik[1L]), 1e-8, 1e-8),
      mk_assertion("loglik_model", unname(fit$loglik[2L]), 1e-8, 1e-8),
      mk_assertion("lr_chi2", unname(2 * (fit$loglik[2L] - fit$loglik[1L])), 1e-7, 1e-6)
    ),
    settings = list(ties = ties),
    notes = notes
  )
}

{
  # Cox 1: untied continuous times, Efron
  n1 <- 40L
  x1 <- cbind(r4(stats::rnorm(n1)), as.numeric(stats::rbinom(n1, 1L, 0.45)))
  t1 <- r4(stats::rexp(n1, rate = exp(0.5 * x1[, 1L] - 0.6 * x1[, 2L])) + 0.05)
  e1 <- as.integer(stats::rbinom(n1, 1L, 0.7))
  add_cox_case("cox_ph_seeded_efron_untied", t1, e1, x1, "efron", "Seeded Cox PH (n=40, p=2, untied times, Efron).")

  # Cox 2: heavy discrete ties, Efron
  n2 <- 45L
  x2 <- cbind(r4(stats::rnorm(n2)), r4(stats::runif(n2, -1, 1)))
  t2 <- as.numeric(pmax(1L, pmin(10L, ceiling(stats::rexp(n2, rate = 0.25 * exp(0.4 * x2[, 1L] + 0.5 * x2[, 2L]))))))
  e2 <- as.integer(stats::rbinom(n2, 1L, 0.65))
  add_cox_case("cox_ph_seeded_efron_heavy_ties", t2, e2, x2, "efron", "Seeded Cox PH (n=45, p=2, heavy discrete ties, Efron).")

  # Cox 3: heavy discrete ties, 3 covariates, Breslow
  n3 <- 38L
  x3 <- cbind(r4(stats::rnorm(n3)), r4(stats::rnorm(n3)), as.numeric(stats::rbinom(n3, 1L, 0.5)))
  t3 <- as.numeric(pmax(1L, pmin(8L, ceiling(stats::rexp(n3, rate = 0.3 * exp(0.3 * x3[, 1L] - 0.4 * x3[, 2L] + 0.5 * x3[, 3L]))))))
  e3 <- as.integer(stats::rbinom(n3, 1L, 0.7))
  add_cox_case("cox_ph_seeded_breslow_heavy_ties", t3, e3, x3, "breslow", "Seeded Cox PH (n=38, p=3, heavy discrete ties, Breslow).")

  # Cox 4: heavy censoring (~65%) and unbalanced binary covariate, Efron
  n4 <- 50L
  x4 <- cbind(as.numeric(stats::rbinom(n4, 1L, 0.22)), r4(stats::rnorm(n4)))
  t4 <- as.numeric(pmax(1L, pmin(15L, ceiling(stats::rexp(n4, rate = 0.2 * exp(0.7 * x4[, 1L] - 0.4 * x4[, 2L]))))))
  e4 <- as.integer(stats::rbinom(n4, 1L, 0.38))
  add_cox_case("cox_ph_seeded_unbalanced_heavy_censor", t4, e4, x4, "efron", "Seeded Cox PH (n=50, unbalanced binary covariate, ~62% censoring, Efron).")
}

cf <- list(
  schema_version = 1L,
  generator = "crates/stats/tests/reference/seeded_stats.R",
  versions = .oracle_empty_object(),
  notes = "Deterministic seeded R 4.6.1 two-group, ANOVA, nonparametric, GLM, and survival sweeps (R28.9, seed=280902).",
  cases = cases
)
cf <- oracle_record_versions(cf, packages = c("survival"))
oracle_save_case_file(out_path, cf)
cat(sprintf("Wrote %d cases to %s\n", length(cases), out_path))
