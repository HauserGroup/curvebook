# Independent D1 oracle generator for CurveBook core stats reference suites (R 4.6.1).
# Uses ONLY Base R (`base`, `stats`) + bundled `MASS`, `nlme`, `survival`.
# Zero external CRAN dependencies (no `boot`, no `cmprsk`, no `car`, no `emmeans`, no `lme4`).
#
# Updates:
#   - crates/stats/tests/oracles/reference_descriptive_two_group_legacy_r452.json
#   - crates/stats/tests/oracles/reference_tost_bootstrap_legacy_r452.json
#   - crates/stats/tests/oracles/reference_anova_posthoc_legacy_r452.json
#   - crates/stats/tests/oracles/reference_categorical_survival_glm_legacy_r452.json
#
# Run: Rscript crates/stats/tests/reference/reference_stats_oracles.R

options(digits = 15)
suppressPackageStartupMessages({
  library(MASS)
  library(nlme)
  library(survival)
})
source("crates/testkit/reference/oracle_io.R")

GEN_REL <- "crates/stats/tests/reference/reference_stats_oracles.R"

# ============================================================================
# Shared pure-Base-R numerical helpers
# ============================================================================

# Streitberg & Rohmel (1986) exact shift-algorithm DP for two-sample rank-sum
# (handles arbitrary ties). Returns list(u_a, p_two, p_less, p_greater).
mw_exact_dp <- function(a, b) {
  n_a <- length(a)
  n_b <- length(b)
  N <- n_a + n_b
  r2 <- as.integer(round(2.0 * rank(c(a, b), ties.method = "average")))
  s_obs <- sum(r2[seq_len(n_a)])
  u_a <- 0.5 * s_obs - 0.5 * n_a * (n_a + 1.0)

  # DP over (k in 0..n_a, sum_of_r2) using integer-scaled midranks (min sum = 2*n_a).
  # To stay compact and fast in R, represent distribution for each k as a numeric
  # vector indexed by (s + 1L) where s is the sum of shifted scores (r2 - min_r2).
  r_min <- min(r2)
  sc <- r2 - r_min
  sc_sorted <- sort(sc)
  max_s <- sum(tail(sc_sorted, n_a))

  # dp[[k + 1L]] holds counts of ways to pick k items with shifted sum s (0..max_s)
  dp <- vector("list", n_a + 1L)
  dp[[1L]] <- c(1.0, numeric(max_s))
  for (k in seq_len(n_a)) dp[[k + 1L]] <- numeric(max_s + 1L)

  cur_max_k <- 0L
  for (w in sc) {
    hi_k <- min(cur_max_k + 1L, n_a)
    for (k in seq.int(hi_k, 1L, by = -1L)) {
      prev <- dp[[k]]
      if (w == 0L) {
        dp[[k + 1L]] <- dp[[k + 1L]] + prev
      } else {
        dp[[k + 1L]][(w + 1L):(max_s + 1L)] <- dp[[k + 1L]][(w + 1L):(max_s + 1L)] +
          prev[1L:(max_s + 1L - w)]
      }
    }
    cur_max_k <- hi_k
  }

  dist <- dp[[n_a + 1L]]
  total <- sum(dist)
  obs_shift <- s_obs - n_a * r_min
  mean_shift <- 0.5 * n_a * (2L * (N + 1L) - 2L * r_min) # = n_a * (N + 1 - r_min)

  s_vals <- 0:max_s
  p_less <- sum(dist[s_vals <= obs_shift]) / total
  p_greater <- sum(dist[s_vals >= obs_shift]) / total
  dev_obs <- abs(obs_shift - mean_shift)
  p_two <- sum(dist[abs(s_vals - mean_shift) >= dev_obs - 1e-9]) / total
  list(u_a = u_a, p_two = min(1.0, p_two), p_less = min(1.0, p_less), p_greater = min(1.0, p_greater))
}

# Exact 1-D Dunnett multivariate-t two-sided p-value (equal-correlation or
# general-correlation product-form: rho_i = sqrt(n_i / (n_i + n_0))).
# Integrates the complement tail directly via -expm1(sum(log1p(-q_i))) to avoid
# catastrophic cancellation for small p-values (down to ~1e-16).
dunnett_two_sided_p <- function(t_abs, df, n_ctrl, n_treats) {
  rhos <- sqrt(n_treats / (n_treats + n_ctrl))
  sr <- sqrt(1.0 - rhos^2)

  inner_tail <- function(s_val) {
    f_z <- function(z) {
      # For each z and i: q_i = P(|Z_i| > t_abs*s_val | Z = z)
      hi <- (t_abs * s_val - outer(z, rhos)) / rep(sr, each = length(z))
      lo <- (-t_abs * s_val - outer(z, rhos)) / rep(sr, each = length(z))
      q <- stats::pnorm(hi, lower.tail = FALSE) + stats::pnorm(lo, lower.tail = TRUE)
      q[] <- pmin(1.0, pmax(0.0, q))
      # 1 - prod_i (1 - q_i) = -expm1(sum_i log1p(-q_i))
      tail_prob <- ifelse(apply(q >= 1.0, 1L, any), 1.0, -expm1(rowSums(log1p(-q))))
      tail_prob * stats::dnorm(z)
    }
    stats::integrate(f_z, lower = -10, upper = 10, rel.tol = 1e-11, abs.tol = 0, subdivisions = 400L)$value
  }
  # S = sqrt(X / df) where X ~ chi2(df). Integrate directly over x in (0, Inf)
  # using log-density dchisq(x, df) for full tail accuracy.
  f_x <- function(x) {
    s_vals <- sqrt(x / df)
    vapply(s_vals, inner_tail, numeric(1L)) * stats::dchisq(x, df = df)
  }
  val <- stats::integrate(f_x, lower = 0, upper = Inf, rel.tol = 1e-10, abs.tol = 0, subdivisions = 400L)$value
  max(0.0, min(1.0, val))
}

dunnett_crit <- function(alpha, df, n_ctrl, n_treats) {
  stats::uniroot(
    function(q) dunnett_two_sided_p(q, df, n_ctrl, n_treats) - alpha,
    lower = 0.5, upper = 20.0, tol = 1e-12
  )$root
}

# Studentized Maximum Modulus (SMM) two-sided p-value for m independent comparisons
# with common df (used by Dunnett T3).
smm_two_sided_p <- function(t_abs, df, m) {
  # P(max_{j=1..m} |T_j| <= t_abs) = E_S[ (2*Phi(t_abs * S) - 1)^m ]
  f_u <- function(u) {
    s_vals <- sqrt(stats::qchisq(u, df = df) / df)
    (2.0 * stats::pnorm(t_abs * s_vals) - 1.0)^m
  }
  cdf <- stats::integrate(f_u, lower = 1e-12, upper = 1 - 1e-12, rel.tol = 1e-11, abs.tol = 1e-13, subdivisions = 400L)$value
  max(0.0, min(1.0, 1.0 - cdf))
}

# Exact Kruskal-Wallis permutation p-value (handles arbitrary ties).
# Uses vectorized 2D DP for k=3 and pruned tie-aware branch-and-bound for k>=4.
kw_exact_p <- function(groups) {
  k <- length(groups)
  ns <- lengths(groups)
  N <- sum(ns)
  all_y <- unlist(groups, use.names = FALSE)
  r2 <- as.integer(round(2.0 * rank(all_y, ties.method = "average")))
  # Observed scaled statistic: S_obs = sum_g (sum(r2_g))^2 / n_g
  obs_sums <- integer(k)
  off <- 0L
  for (g in seq_len(k)) {
    obs_sums[g] <- sum(r2[(off + 1L):(off + ns[g])])
    off <- off + ns[g]
  }
  S_obs <- sum((as.numeric(obs_sums)^2) / ns)
  tol <- 1e-9

  if (k == 2L) {
    return(mw_exact_dp(groups[[1L]], groups[[2L]])$p_two)
  }

  if (k == 3L) {
    # Order groups so n1 <= n2 <= n3
    ord <- order(ns)
    n1 <- ns[ord[1L]]; n2 <- ns[ord[2L]]; n3 <- ns[ord[3L]]
    r_min <- min(r2)
    sc <- r2 - r_min
    sc_tot <- sum(sc)
    sc_sorted <- sort(sc)
    max_s1 <- sum(tail(sc_sorted, n1))
    max_s2 <- sum(tail(sc_sorted, n2))
    # 3D DP over (i1 in 0..n1, i2 in 0..n2, s1 in 0..max_s1, s2 in 0..max_s2)
    # Represented as a list of matrices indexed by (i1, i2) -> matrix(max_s1+1, max_s2+1)
    # Keep only reachable (i1, i2) pairs!
    key <- function(a, b) a * (n2 + 1L) + b + 1L
    dp <- vector("list", (n1 + 1L) * (n2 + 1L))
    m0 <- matrix(0.0, nrow = max_s1 + 1L, ncol = max_s2 + 1L)
    m0[1L, 1L] <- 1.0
    dp[[key(0L, 0L)]] <- m0
    cur_n <- 0L
    for (w in sc) {
      cur_n <- cur_n + 1L
      for (i1 in seq.int(min(n1, cur_n), 0L, by = -1L)) {
        for (i2 in seq.int(min(n2, cur_n - i1), 0L, by = -1L)) {
          # Group 3 gets w: state (i1, i2) stays as-is (already in dp[[key(i1, i2)]])
          cur_mat <- dp[[key(i1, i2)]]
          # Group 1 gets w: from (i1-1, i2) shifted by +w in rows
          if (i1 > 0L) {
            prev1 <- dp[[key(i1 - 1L, i2)]]
            if (!is.null(prev1)) {
              if (is.null(cur_mat)) cur_mat <- matrix(0.0, nrow = max_s1 + 1L, ncol = max_s2 + 1L)
              if (w == 0L) {
                cur_mat <- cur_mat + prev1
              } else {
                cur_mat[(w + 1L):(max_s1 + 1L), ] <- cur_mat[(w + 1L):(max_s1 + 1L), ] +
                  prev1[1L:(max_s1 + 1L - w), , drop = FALSE]
              }
            }
          }
          # Group 2 gets w: from (i1, i2-1) shifted by +w in cols
          if (i2 > 0L) {
            prev2 <- dp[[key(i1, i2 - 1L)]]
            if (!is.null(prev2)) {
              if (is.null(cur_mat)) cur_mat <- matrix(0.0, nrow = max_s1 + 1L, ncol = max_s2 + 1L)
              if (w == 0L) {
                cur_mat <- cur_mat + prev2
              } else {
                cur_mat[, (w + 1L):(max_s2 + 1L)] <- cur_mat[, (w + 1L):(max_s2 + 1L)] +
                  prev2[, 1L:(max_s2 + 1L - w), drop = FALSE]
              }
            }
          }
          dp[[key(i1, i2)]] <- cur_mat
        }
      }
    }
    mat <- dp[[key(n1, n2)]]
    s1_vec <- (0:max_s1) + n1 * r_min
    s2_vec <- (0:max_s2) + n2 * r_min
    s3_mat <- outer(0:max_s1, 0:max_s2, function(a, b) (sc_tot - a - b) + n3 * r_min)
    S_mat <- outer((s1_vec^2) / n1, (s2_vec^2) / n2, "+") + (s3_mat^2) / n3
    return(sum(mat[S_mat >= S_obs - tol]) / sum(mat))
  }

  # k >= 4: exact tie-aware branch-and-bound over group compositions of distinct rank values.
  # Group items by distinct rank value (sorted ascending).
  tab <- table(r2)
  u_vals <- as.numeric(names(tab))
  u_cnts <- as.integer(tab)
  m_u <- length(u_vals)
  ns_sorted <- sort(ns) # ascending group sizes
  total_perms <- exp(lfactorial(N) - sum(lfactorial(ns_sorted)))

  # Upper bound on remaining sum_{g=idx..k} R_g^2 / n_g given sorted remaining ranks `rem`:
  # By Hardy-Littlewood-Polya / convexity of x^2, maximizing sum R_g^2 / n_g assigns
  # contiguous extreme blocks. Specifically, sorting group sizes and taking extreme
  # blocks bounds it tightly.
  max_rem_stat <- function(rem_cnts, rem_ns) {
    # Expand remaining ranks sorted ascending
    rem <- rep(u_vals, times = rem_cnts)
    m <- length(rem_ns)
    if (m == 1L) return((sum(rem)^2) / rem_ns[1L])
    # Assign smallest/largest contiguous blocks greedily to maximize sum(R^2 / n):
    # Convexity: extreme means maximize sum n_g * (bar_r_g)^2.
    # Contiguous blocks in sorted order is guaranteed optimal for equal n_g, and
    # taking max over all orderings of rem_ns? Here rem_ns has at most 5 elements,
    # and in our cases either all equal or (3,4,4,4).
    # Safe upper bound: for each distinct permutation of rem_ns? Even simpler:
    # sum_{g} n_g * (mean of block g)^2 <= sum_{j in rem} j^2 (Cauchy-Schwarz) is too loose,
    # whereas contiguous blocks of sizes rem_ns (sorted) vs reversed:
    # Actually by Karamata's inequality, for equal sizes contiguous blocks IS exact max;
    # for unequal sizes, sorting sizes so largest/smallest get extremes is exact max.
    lo <- 1L; hi <- length(rem)
    # Try placing smallest/largest blocks at ends: exact for equal sizes, and for (3,4,4,4)
    # only 2 distinct positions for 3 (at an end or in middle): max is at an end!
    best <- 0.0
    # Placement 1: rem_ns in order
    pos <- 1L; s1 <- 0.0
    for (sz in rem_ns) {
      s1 <- s1 + (sum(rem[pos:(pos + sz - 1L)])^2) / sz
      pos <- pos + sz
    }
    best <- s1
    if (rem_ns[1L] != rem_ns[m]) {
      pos <- 1L; s2 <- 0.0
      for (sz in rev(rem_ns)) {
        s2 <- s2 + (sum(rem[pos:(pos + sz - 1L)])^2) / sz
        pos <- pos + sz
      }
      if (s2 > best) best <- s2
    }
    best
  }

  # Enumerate multisets of size sz drawn from rem_cnts, returning list of (pick_cnts, ways, r_sum)
  gen_picks <- function(rem_cnts, sz) {
    res <- list()
    cur <- integer(m_u)
    rec_pick <- function(idx, left, ways, rsum) {
      if (left == 0L) {
        res[[length(res) + 1L]] <<- list(pick = cur, ways = ways, rsum = rsum)
        return()
      }
      if (idx > m_u) return()
      rem_after <- if (idx < m_u) sum(rem_cnts[(idx + 1L):m_u]) else 0L
      lo <- max(0L, left - rem_after)
      hi <- min(rem_cnts[idx], left)
      if (lo > hi) return()
      for (c_i in lo:hi) {
        cur[idx] <<- c_i
        rec_pick(idx + 1L, left - c_i, ways * choose(rem_cnts[idx], c_i), rsum + c_i * u_vals[idx])
      }
      cur[idx] <<- 0L
    }
    rec_pick(1L, sz, 1.0, 0.0)
    res
  }

  ge_ways <- 0.0
  rec_grp <- function(g_idx, rem_cnts, cur_stat, cur_ways) {
    if (g_idx == k) {
      r_last <- sum(rem_cnts * u_vals)
      final_stat <- cur_stat + (r_last^2) / ns_sorted[k]
      if (final_stat >= S_obs - tol) ge_ways <<- ge_ways + cur_ways
      return()
    }
    sz <- ns_sorted[g_idx]
    rem_ns <- ns_sorted[(g_idx + 1L):k]
    picks <- gen_picks(rem_cnts, sz)
    for (pk in picks) {
      next_stat <- cur_stat + (pk$rsum^2) / sz
      next_rem <- rem_cnts - pk$pick
      if (next_stat + max_rem_stat(next_rem, rem_ns) >= S_obs - tol) {
        rec_grp(g_idx + 1L, next_rem, next_stat, cur_ways * pk$ways)
      }
    }
  }
  rec_grp(1L, u_cnts, 0.0, 1.0)
  ge_ways / total_perms
}

# ============================================================================
# 1. reference_descriptive_two_group_legacy_r452.json
# ============================================================================
p_desc <- "crates/stats/tests/oracles/reference_descriptive_two_group_legacy_r452.json"
cf_desc <- oracle_load_case_file(p_desc)
cf_desc$generator <- GEN_REL
cf_desc$notes <- "Descriptive statistics, normality/ROUT, one-sample/two-group parametric, and nonparametric (Mann-Whitney, Wilcoxon, KS) reference oracles regenerated under pinned R 4.6.1 via reference_stats_oracles.R."

# Case 1.1: descriptive_quantiles_ratios_median_ci
vals <- c(2, 4, 4, 8, 16, 32)
vals10 <- seq(2, 20, by = 2)
seq10 <- 1:10
x7 <- c(1.5, 2.2, 3.7, 5.1, 8.9, 13.4, 21.0)
q1 <- unname(stats::quantile(vals, 0.25, type = 6))
q3 <- unname(stats::quantile(vals, 0.75, type = 6))
# Exact binomial median CI at 95% (n = 10)
n_mci <- length(seq10)
k_mci <- max(which(2.0 * stats::pbinom(0:(n_mci %/% 2L), n_mci, 0.5) <= 0.05)) # 1-based lower rank = k_mci + 1?
# Wait: pbinom(k-1, n, 0.5) is P(X <= k-1). For k=2: 2*pbinom(1, 10, 0.5) = 2*(1+10)/1024 = 22/1024 = 0.021484375 <= 0.05
# So 1 - 2*pbinom(1, 10, 0.5) = 0.978515625 -> 97.8515625%
k_rank <- max(which(2.0 * stats::pbinom(0:(n_mci - 1L), n_mci, 0.5) <= 0.05))
mci_lo <- seq10[k_rank]
mci_hi <- seq10[n_mci - k_rank + 1L]
mci_conf <- 100.0 * (1.0 - 2.0 * stats::pbinom(k_rank - 1L, n_mci, 0.5))

# Pooled summary: (mean=10, sd=2, n=5, ss_w=16) and (mean=14, sd=3, n=5, ss_w=36)
pn <- c(5, 5); pm <- c(10, 14); pss <- c(16, 36)
pooled_n <- sum(pn)
pooled_mean <- sum(pn * pm) / pooled_n
pooled_ss <- sum(pss) + sum(pn * (pm - pooled_mean)^2)
pooled_sd <- sqrt(pooled_ss / (pooled_n - 1.0))

t6_lo <- c(
  unname(stats::quantile(x7, 0.20, type = 6)),
  unname(stats::quantile(vals10, 0.25, type = 6)),
  unname(stats::quantile(vals10, 0.05, type = 6))
)
t6_hi <- c(
  unname(stats::quantile(x7, 0.80, type = 6)),
  unname(stats::quantile(vals10, 0.75, type = 6)),
  unname(stats::quantile(vals10, 0.95, type = 6))
)

cid <- "descriptive_quantiles_ratios_median_ci"
cf_desc <- oracle_set_expected(cf_desc, cid, min(vals), "min")
cf_desc <- oracle_set_expected(cf_desc, cid, max(vals), "max")
cf_desc <- oracle_set_expected(cf_desc, cid, sum(vals), "sum")
cf_desc <- oracle_set_expected(cf_desc, cid, mean(vals), "mean")
cf_desc <- oracle_set_expected(cf_desc, cid, stats::median(vals), "median")
cf_desc <- oracle_set_expected(cf_desc, cid, q1, "q1")
cf_desc <- oracle_set_expected(cf_desc, cid, q3, "q3")
cf_desc <- oracle_set_expected(cf_desc, cid, q3 - q1, "iqr")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(stats::quantile(vals, 0.90, type = 6)), "p90_n6")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(stats::quantile(vals, 0.10, type = 6)), "p10_n6")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(stats::quantile(vals10, 0.10, type = 6)), "p10_n10")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(stats::quantile(vals10, 0.90, type = 6)), "p90_n10")
cf_desc <- oracle_set_expected(cf_desc, cid, exp(mean(log(vals))), "geom_mean")
cf_desc <- oracle_set_expected(cf_desc, cid, length(vals) / sum(1.0 / vals), "harm_mean")
cf_desc <- oracle_set_expected(cf_desc, cid, sqrt(mean(vals^2)), "rms")
cf_desc <- oracle_set_expected(cf_desc, cid, mci_lo, "mci_lo")
cf_desc <- oracle_set_expected(cf_desc, cid, mci_hi, "mci_hi")
cf_desc <- oracle_set_expected(cf_desc, cid, mci_conf, "mci_conf")
cf_desc <- oracle_set_expected(cf_desc, cid, pooled_n, "pooled_n")
cf_desc <- oracle_set_expected(cf_desc, cid, pooled_mean, "pooled_mean")
cf_desc <- oracle_set_expected(cf_desc, cid, pooled_sd, "pooled_sd")
cf_desc <- oracle_set_expected(cf_desc, cid, t6_lo, "type6_lo")
cf_desc <- oracle_set_expected(cf_desc, cid, t6_hi, "type6_hi")

# Case 1.2: normality_shapiro_wilk_and_rout
skewed_25 <- c(0.1, 0.1, 0.1, 0.2, 0.2, 0.2, 0.3, 0.4, 0.5, 0.5, 0.6, 0.7, 0.8, 1.0, 1.1, 1.3, 1.5, 1.8, 2.1, 2.5, 3.0, 3.5, 4.0, 5.0, 6.0)
x_norm <- c(10.2, 9.8, 10.5, 11.1, 9.4, 10.0, 10.7, 9.9, 10.3, 10.1, 9.6, 10.8)
small_samples <- list(c(1, 2, 3), c(1, 1, 2), c(1, 1.5, 10), c(1, 2, 3, 10), c(1, 2, 3, 4, 20))
sw_skew <- stats::shapiro.test(skewed_25)
sw_norm <- stats::shapiro.test(x_norm)
sw_small <- lapply(small_samples, stats::shapiro.test)

# ROUT (Motulsky & Brown 2006) Lorentzian/Cauchy robust location + RSDR
y_rout <- c(x_norm, 35.0, 42.0)
n_rout <- length(y_rout)
mu_rout <- stats::median(y_rout)
rsdr <- stats::mad(y_rout, constant = 1.482602218505602)
for (iter in seq_len(200L)) {
  r <- y_rout - mu_rout
  rsdr <- unname(stats::quantile(sort(abs(r)), probs = 0.6826894921370859, type = 7)) * n_rout / (n_rout - 1.0)
  w <- 1.0 / (1.0 + (r / rsdr)^2)
  mu_new <- sum(w * y_rout) / sum(w)
  if (abs(mu_new - mu_rout) < 1e-14) { mu_rout <- mu_new; break }
  mu_rout <- mu_new
}
rsdr <- unname(stats::quantile(sort(abs(y_rout - mu_rout)), probs = 0.6826894921370859, type = 7)) * n_rout / (n_rout - 1.0)
rout_t0 <- abs(35.0 - mu_rout) / rsdr
rout_p0 <- 2.0 * stats::pt(-rout_t0, df = n_rout - 1L)
rout_t1 <- abs(42.0 - mu_rout) / rsdr
rout_p1 <- 2.0 * stats::pt(-rout_t1, df = n_rout - 1L)

cid <- "normality_shapiro_wilk_and_rout"
cf_desc <- oracle_set_expected(cf_desc, cid, unname(sw_skew$statistic), "skew25_w")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(sw_skew$p.value), "skew25_p")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(sw_norm$statistic), "norm12_w")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(sw_norm$p.value), "norm12_p")
cf_desc <- oracle_set_expected(cf_desc, cid, vapply(sw_small, function(z) unname(z$statistic), numeric(1L)), "small_w")
cf_desc <- oracle_set_expected(cf_desc, cid, vapply(sw_small, function(z) unname(z$p.value), numeric(1L)), "small_p")
cf_desc <- oracle_set_expected(cf_desc, cid, mu_rout, "rout_center")
cf_desc <- oracle_set_expected(cf_desc, cid, rsdr, "rout_rsdr")
cf_desc <- oracle_set_expected(cf_desc, cid, rout_t0, "rout_t0")
cf_desc <- oracle_set_expected(cf_desc, cid, rout_p0, "rout_p0")
cf_desc <- oracle_set_expected(cf_desc, cid, rout_t1, "rout_t1")
cf_desc <- oracle_set_expected(cf_desc, cid, rout_p1, "rout_p1")

# Case 1.3: one_sample_and_two_group_parametric
t1 <- stats::t.test(x_norm, mu = 9.75)
w1 <- suppressWarnings(stats::wilcox.test(x_norm, mu = 9.75, exact = FALSE, correct = TRUE))
g_a <- c(23.1, 25.4, 21.8, 24.0, 26.2, 22.7)
g_b <- c(18.5, 20.1, 17.9, 21.3, 19.2, 18.8, 20.6)
ut <- stats::t.test(g_a, g_b, var.equal = TRUE)
na <- length(g_a); nb <- length(g_b); df_ut <- na + nb - 2
s_pool <- sqrt(((na - 1) * stats::var(g_a) + (nb - 1) * stats::var(g_b)) / df_ut)
ut_d <- (mean(g_a) - mean(g_b)) / s_pool
ut_g <- ut_d * exp(lgamma(df_ut / 2.0) - 0.5 * log(df_ut / 2.0) - lgamma((df_ut - 1.0) / 2.0))
# Noncentral-t CI for Cohen's d
se_factor <- sqrt(1.0 / na + 1.0 / nb)
ncp_lo <- suppressWarnings(stats::uniroot(function(ncp) stats::pt(unname(ut$statistic), df = df_ut, ncp = ncp) - 0.975, lower = -20, upper = 30, tol = 1e-12)$root)
ncp_hi <- suppressWarnings(stats::uniroot(function(ncp) stats::pt(unname(ut$statistic), df = df_ut, ncp = ncp) - 0.025, lower = -20, upper = 30, tol = 1e-12)$root)
ut_d_ci_lo <- ncp_lo * se_factor
ut_d_ci_hi <- ncp_hi * se_factor

wt <- stats::t.test(g_a, g_b, var.equal = FALSE)
ft <- stats::var.test(g_a, g_b)
# Brown-Forsythe Levene test
z_lev <- c(abs(g_a - stats::median(g_a)), abs(g_b - stats::median(g_b)))
grp_lev <- factor(c(rep("A", na), rep("B", nb)))
lev_aov <- summary(stats::aov(z_lev ~ grp_lev))[[1L]]

pre <- c(120, 132, 118, 140, 125, 135, 128, 144)
post <- c(112, 124, 115, 129, 121, 126, 120, 133)
pt <- stats::t.test(pre, post, paired = TRUE)
rp <- stats::t.test(log(pre), log(post), paired = TRUE)

cid <- "one_sample_and_two_group_parametric"
cf_desc <- oracle_set_expected(cf_desc, cid, unname(t1$statistic), "t1_t")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(t1$parameter), "t1_df")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(t1$p.value), "t1_p")
cf_desc <- oracle_set_expected(cf_desc, cid, mean(x_norm) - 9.75, "t1_disc")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(t1$conf.int[1L]) - 9.75, "t1_ci_lo")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(t1$conf.int[2L]) - 9.75, "t1_ci_hi")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(w1$statistic), "w1_v")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(w1$p.value), "w1_p")
cf_desc <- oracle_set_expected(cf_desc, cid, mean(g_a) - mean(g_b), "ut_diff")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(ut$statistic), "ut_t")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(ut$parameter), "ut_df")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(ut$p.value), "ut_p")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(ut$conf.int[1L]), "ut_ci_lo")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(ut$conf.int[2L]), "ut_ci_hi")
cf_desc <- oracle_set_expected(cf_desc, cid, ut_d, "ut_d")
cf_desc <- oracle_set_expected(cf_desc, cid, ut_g, "ut_g")
cf_desc <- oracle_set_expected(cf_desc, cid, ut_d_ci_lo, "ut_d_ci_lo")
cf_desc <- oracle_set_expected(cf_desc, cid, ut_d_ci_hi, "ut_d_ci_hi")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(wt$statistic), "wt_t")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(wt$parameter), "wt_df")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(wt$p.value), "wt_p")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(wt$conf.int[1L]), "wt_ci_lo")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(wt$conf.int[2L]), "wt_ci_hi")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(ft$statistic), "ft_f")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(ft$p.value), "ft_p")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(lev_aov[["F value"]][1L]), "lev_f")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(lev_aov[["Pr(>F)"]][1L]), "lev_p")
cf_desc <- oracle_set_expected(cf_desc, cid, mean(pre - post), "pt_diff")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(pt$statistic), "pt_t")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(pt$p.value), "pt_p")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(pt$conf.int[1L]), "pt_ci_lo")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(pt$conf.int[2L]), "pt_ci_hi")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(rp$statistic), "rp_t")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(rp$p.value), "rp_p")
cf_desc <- oracle_set_expected(cf_desc, cid, exp(unname(rp$estimate)), "rp_geom")
cf_desc <- oracle_set_expected(cf_desc, cid, exp(unname(rp$conf.int[1L])), "rp_ci_lo")
cf_desc <- oracle_set_expected(cf_desc, cid, exp(unname(rp$conf.int[2L])), "rp_ci_hi")

# Case 1.4: nonparametric_mann_whitney_wilcoxon_ks
mw_ex <- stats::wilcox.test(g_a, g_b, exact = TRUE, conf.int = TRUE)
mw_ex_u_a <- unname(mw_ex$statistic)
mw_ex_u_min <- min(mw_ex_u_a, length(g_a) * length(g_b) - mw_ex_u_a)
mw_ex_cliff <- (2.0 * mw_ex_u_a) / (length(g_a) * length(g_b)) - 1.0

t_a <- c(4, 5, 5, 7, 8, 9, 10, 10, 12, 14)
t_b <- c(2, 3, 5, 5, 6, 7, 7, 8, 11)
mw_tie_asymp <- suppressWarnings(stats::wilcox.test(t_a, t_b, exact = FALSE, correct = TRUE, conf.int = TRUE))
mw_tie_exact <- mw_exact_dp(t_a, t_b)

xa <- c(10.1, 11.3, 12.5, 14.2, 15.8, 17.1, 18.9, 20.6)
xb <- c(9.0, 10.1, 11.1, 12.6, 14.0, 15.1, 16.7, 18.2)
wm_ex <- stats::wilcox.test(xa, xb, paired = TRUE, exact = TRUE)
wm_ex_wplus <- unname(wm_ex$statistic)
wm_ex_wminus <- length(xa) * (length(xa) + 1.0) / 2.0 - wm_ex_wplus

p1 <- c(10, 12, 15, 14, 18, 20, 22, 19, 16, 15, 25, 28)
p2 <- c(8, 12, 11, 12, 14, 16, 22, 15, 13, 12, 19, 21)
wm_tie <- suppressWarnings(stats::wilcox.test(p1, p2, paired = TRUE, exact = FALSE, correct = TRUE))
# Pratt signed-rank W+
d_pratt <- p1 - p2
r_pratt <- rank(abs(d_pratt), ties.method = "average")
wm_pratt_wplus <- sum(r_pratt[d_pratt > 0])

ks_res <- stats::ks.test(g_a, g_b, exact = TRUE)

cid <- "nonparametric_mann_whitney_wilcoxon_ks"
cf_desc <- oracle_set_expected(cf_desc, cid, mw_ex_u_min, "mw_ex_u_min")
cf_desc <- oracle_set_expected(cf_desc, cid, mw_ex_u_a, "mw_ex_u_a")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(mw_ex$p.value), "mw_ex_p")
cf_desc <- oracle_set_expected(cf_desc, cid, stats::median(outer(g_a, g_b, "-")), "mw_ex_hl")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(mw_ex$conf.int[1L]), "mw_ex_hl_lo")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(mw_ex$conf.int[2L]), "mw_ex_hl_hi")
cf_desc <- oracle_set_expected(cf_desc, cid, mw_ex_cliff, "mw_ex_cliff")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(mw_tie_asymp$statistic), "mw_tie_u_a")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(mw_tie_asymp$p.value), "mw_tie_asymp_p")
cf_desc <- oracle_set_expected(cf_desc, cid, stats::median(outer(t_a, t_b, "-")), "mw_tie_hl")
cf_desc <- oracle_set_expected(cf_desc, cid, mw_tie_exact$p_two, "mw_tie_exact_p")
cf_desc <- oracle_set_expected(cf_desc, cid, wm_ex_wplus, "wm_ex_wplus")
cf_desc <- oracle_set_expected(cf_desc, cid, wm_ex_wminus, "wm_ex_wminus")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(wm_ex$p.value), "wm_ex_p")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(wm_tie$statistic), "wm_tie_wplus")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(wm_tie$p.value), "wm_tie_p")
cf_desc <- oracle_set_expected(cf_desc, cid, wm_pratt_wplus, "wm_pratt_wplus")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(ks_res$statistic), "ks_d")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(ks_res$p.value), "ks_p")

# Case 1.5: issue_71_mann_whitney_exact_dp_and_asymptotic
cid <- "issue_71_mann_whitney_exact_dp_and_asymptotic"
n45_a <- 2 * (0:22) + 1
n45_b <- c(2 * (1:8), 2 * (23:36))
r_n45 <- stats::wilcox.test(n45_a, n45_b, exact = TRUE)
r_n45_1 <- stats::wilcox.test(n45_a, n45_b, exact = TRUE, alternative = "less")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(r_n45$statistic), "n45_u_a")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(r_n45$p.value), "n45_p2")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(r_n45_1$p.value), "n45_p1")

n108_a <- 2 * (0:45) + 1
n108_b <- c(2 * (1:25), 2 * (46:82))
r_n108 <- stats::wilcox.test(n108_a, n108_b, exact = TRUE)
cf_desc <- oracle_set_expected(cf_desc, cid, unname(r_n108$statistic), "n108_u_a")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(r_n108$p.value), "n108_p2")

r_n19 <- mw_exact_dp(t_a, t_b)
cf_desc <- oracle_set_expected(cf_desc, cid, r_n19$p_two, "n19_p2")
cf_desc <- oracle_set_expected(cf_desc, cid, r_n19$p_greater, "n19_p1")

r_n20_heavy <- mw_exact_dp(c(rep(0, 9), 5), c(rep(0, 8), 2, 3))
cf_desc <- oracle_set_expected(cf_desc, cid, r_n20_heavy$p_two, "n20_heavy_p2")
cf_desc <- oracle_set_expected(cf_desc, cid, r_n20_heavy$p_less, "n20_heavy_p1")

r_n20_skew <- mw_exact_dp(c(0, 0, 10, 20, 30), rep(0, 15))
cf_desc <- oracle_set_expected(cf_desc, cid, r_n20_skew$p_two, "n20_skew_p2")
cf_desc <- oracle_set_expected(cf_desc, cid, r_n20_skew$p_greater, "n20_skew_p1")

r_n24_skew <- mw_exact_dp(c(rep(0, 9), 1, 2, 3, 4), c(rep(0, 10), 0.5))
cf_desc <- oracle_set_expected(cf_desc, cid, r_n24_skew$p_two, "n24_skew_p2")
cf_desc <- oracle_set_expected(cf_desc, cid, r_n24_skew$p_greater, "n24_skew_p1")

r_n24_asym <- mw_exact_dp(c(1, 1, 1, 2, 2, 3, 4, 5, 6, 7, 8, 9, 10), c(1, 1, 1, 1, 1, 2, 2, 2, 3, 4, 5))
cf_desc <- oracle_set_expected(cf_desc, cid, r_n24_asym$p_two, "n24_asym_p2")
cf_desc <- oracle_set_expected(cf_desc, cid, r_n24_asym$p_greater, "n24_asym_p1")

n60_a <- (0:24) %% 6
n60_b <- ((0:34) %% 6) + as.integer(((0:34) %% 3) == 0)
r_n60 <- mw_exact_dp(n60_a, n60_b)
cf_desc <- oracle_set_expected(cf_desc, cid, r_n60$p_two, "n60_p2")
cf_desc <- oracle_set_expected(cf_desc, cid, r_n60$p_less, "n60_p1")

n200_a <- 2 * (0:94) + 1
n200_b <- c(2 * (1:40), 2 * (95:159))
r_n200 <- stats::wilcox.test(n200_a, n200_b, exact = TRUE)
r_n200_1 <- stats::wilcox.test(n200_a, n200_b, exact = TRUE, alternative = "less")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(r_n200$statistic), "n200_u_a")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(r_n200$p.value), "n200_p2")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(r_n200_1$p.value), "n200_p1")

n120_a <- (0:49) %% 8
n120_b <- ((0:69) %% 8) + as.integer(((0:69) %% 4) == 0)
r_n120 <- mw_exact_dp(n120_a, n120_b)
cf_desc <- oracle_set_expected(cf_desc, cid, r_n120$p_two, "n120_p2")
cf_desc <- oracle_set_expected(cf_desc, cid, r_n120$p_less, "n120_p1")

n260_a <- as.numeric(0:129)
n260_b <- as.numeric(0:129) + 15.0
r_n260 <- suppressWarnings(stats::wilcox.test(n260_a, n260_b, exact = FALSE, correct = TRUE))
cf_desc <- oracle_set_expected(cf_desc, cid, unname(r_n260$statistic), "n260_u_a")
cf_desc <- oracle_set_expected(cf_desc, cid, unname(r_n260$p.value), "n260_p2")

cf_desc$versions <- NULL
cf_desc <- oracle_record_versions(cf_desc, packages = c("stats"))
oracle_save_case_file(p_desc, cf_desc)
cat(sprintf("Updated %s (%d cases)\n", p_desc, length(cf_desc$cases)))

# ============================================================================
# 2. reference_tost_bootstrap_legacy_r452.json
# ============================================================================
p_tost <- "crates/stats/tests/oracles/reference_tost_bootstrap_legacy_r452.json"
cf_tost <- oracle_load_case_file(p_tost)
cf_tost$generator <- GEN_REL
cf_tost$notes <- "TOST equivalence (Welch, Student, standardized, paired, one-sample) and pure-Base-R B=9999 percentile/BCa bootstrap reference oracles regenerated under pinned R 4.6.1 via reference_stats_oracles.R."

# Case 2.1: tost_equivalence_welch_student_paired_onesample
ta <- c(10.1, 10.4, 9.9, 10.2, 10.0, 10.3, 9.8, 10.1)
tb <- c(9.2, 11.1, 10.4, 9.5, 10.8, 10.0, 11.4, 9.6, 10.2, 10.7)
tp2 <- c(10.3, 10.2, 10.1, 10.0, 10.2, 10.1, 9.9, 10.3)

tw_lo <- stats::t.test(ta, tb, mu = -0.8, alternative = "greater", var.equal = FALSE)
tw_hi <- stats::t.test(ta, tb, mu = 0.8, alternative = "less", var.equal = FALSE)
tw_ci <- stats::t.test(ta, tb, conf.level = 0.90, var.equal = FALSE)

ts_lo <- stats::t.test(ta, tb, mu = -0.8, alternative = "greater", var.equal = TRUE)
ts_hi <- stats::t.test(ta, tb, mu = 0.8, alternative = "less", var.equal = TRUE)
ts_ci <- stats::t.test(ta, tb, conf.level = 0.90, var.equal = TRUE)

na_t <- length(ta); nb_t <- length(tb); df_ts <- na_t + nb_t - 2
s_pool_t <- sqrt(((na_t - 1) * stats::var(ta) + (nb_t - 1) * stats::var(tb)) / df_ts)
std_raw_lo <- -0.5 * s_pool_t
std_raw_hi <- 0.5 * s_pool_t
se_ts <- s_pool_t * sqrt(1.0 / na_t + 1.0 / nb_t)
t_obs_ts <- (mean(ta) - mean(tb)) / se_ts
std_t_lo <- ((mean(ta) - mean(tb)) - std_raw_lo) / se_ts
std_t_hi <- ((mean(ta) - mean(tb)) - std_raw_hi) / se_ts
# Noncentral-t standardized TOST p-values: H01: delta <= -0.5 => ncp1 = -0.5 / sqrt(1/n1 + 1/n2)
ncp_lo_std <- -0.5 / sqrt(1.0 / na_t + 1.0 / nb_t)
ncp_hi_std <- 0.5 / sqrt(1.0 / na_t + 1.0 / nb_t)
std_p_lo <- stats::pt(t_obs_ts, df = df_ts, ncp = ncp_lo_std, lower.tail = FALSE)
std_p_hi <- stats::pt(t_obs_ts, df = df_ts, ncp = ncp_hi_std, lower.tail = TRUE)

tp_lo <- stats::t.test(ta, tp2, paired = TRUE, mu = -0.4, alternative = "greater")
tp_hi <- stats::t.test(ta, tp2, paired = TRUE, mu = 0.4, alternative = "less")
tp_ci <- stats::t.test(ta, tp2, paired = TRUE, conf.level = 0.90)

to_lo <- stats::t.test(ta, mu = 10.0 - 0.5, alternative = "greater")
to_hi <- stats::t.test(ta, mu = 10.0 + 0.5, alternative = "less")
to_ci <- stats::t.test(ta, mu = 10.0, conf.level = 0.90)

cid <- "tost_equivalence_welch_student_paired_onesample"
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tw_lo$statistic), "welch_t_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tw_lo$p.value), "welch_p_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tw_hi$statistic), "welch_t_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tw_hi$p.value), "welch_p_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tw_lo$parameter), "welch_df")
cf_tost <- oracle_set_expected(cf_tost, cid, max(tw_lo$p.value, tw_hi$p.value), "welch_p_tost")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tw_ci$conf.int[1L]), "welch_ci_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tw_ci$conf.int[2L]), "welch_ci_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(ts_lo$statistic), "stu_t_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(ts_lo$p.value), "stu_p_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(ts_hi$statistic), "stu_t_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(ts_hi$p.value), "stu_p_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(ts_lo$parameter), "stu_df")
cf_tost <- oracle_set_expected(cf_tost, cid, max(ts_lo$p.value, ts_hi$p.value), "stu_p_tost")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(ts_ci$conf.int[1L]), "stu_ci_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(ts_ci$conf.int[2L]), "stu_ci_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, s_pool_t, "std_sd")
cf_tost <- oracle_set_expected(cf_tost, cid, std_raw_lo, "std_raw_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, std_raw_hi, "std_raw_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, std_t_lo, "std_t_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, std_p_lo, "std_p_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, std_t_hi, "std_t_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, std_p_hi, "std_p_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, max(std_p_lo, std_p_hi), "std_p_tost")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tp_lo$statistic), "paired_t_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tp_lo$p.value), "paired_p_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tp_hi$statistic), "paired_t_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tp_hi$p.value), "paired_p_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tp_lo$parameter), "paired_df")
cf_tost <- oracle_set_expected(cf_tost, cid, max(tp_lo$p.value, tp_hi$p.value), "paired_p_tost")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tp_ci$conf.int[1L]), "paired_ci_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(tp_ci$conf.int[2L]), "paired_ci_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(to_lo$statistic), "one_t_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(to_lo$p.value), "one_p_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(to_hi$statistic), "one_t_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(to_hi$p.value), "one_p_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(to_lo$parameter), "one_df")
cf_tost <- oracle_set_expected(cf_tost, cid, max(to_lo$p.value, to_hi$p.value), "one_p_tost")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(to_ci$conf.int[1L]), "one_ci_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, unname(to_ci$conf.int[2L]), "one_ci_hi")

# Case 2.2: bootstrap_one_sample_r_boot_ci (pure Base R B=9999 percentile & BCa)
x_boot <- c(1.2, 1.5, 2.1, 2.8, 3.4, 5.0, 7.2, 12.5, 18.0, 31.4)
set.seed(2026L)
B_boot <- 9999L
n_boot <- length(x_boot)
theta_hat <- mean(x_boot)
t_star <- replicate(B_boot, mean(sample(x_boot, n_boot, replace = TRUE)))
perc_ci <- unname(stats::quantile(t_star, probs = c(0.025, 0.975), type = 6))
# Jackknife acceleration (Efron 1987)
jack <- vapply(seq_len(n_boot), function(i) mean(x_boot[-i]), numeric(1L))
jack_bar <- mean(jack)
d_jack <- jack_bar - jack
accel <- sum(d_jack^3) / (6.0 * (sum(d_jack^2))^1.5)
z0 <- stats::qnorm(mean(t_star < theta_hat))
z_a <- stats::qnorm(c(0.025, 0.975))
adj_p <- stats::pnorm(z0 + (z0 + z_a) / (1.0 - accel * (z0 + z_a)))
bca_ci <- unname(stats::quantile(t_star, probs = adj_p, type = 6))

cid <- "bootstrap_one_sample_r_boot_ci"
cf_tost <- oracle_set_expected(cf_tost, cid, perc_ci[1L], "perc_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, perc_ci[2L], "perc_hi")
cf_tost <- oracle_set_expected(cf_tost, cid, bca_ci[1L], "bca_lo")
cf_tost <- oracle_set_expected(cf_tost, cid, bca_ci[2L], "bca_hi")

cf_tost$versions <- NULL
cf_tost <- oracle_record_versions(cf_tost, packages = c("stats"))
oracle_save_case_file(p_tost, cf_tost)
cat(sprintf("Updated %s (%d cases)\n", p_tost, length(cf_tost$cases)))

# ============================================================================
# 3. reference_anova_posthoc_legacy_r452.json
# ============================================================================
p_anova <- "crates/stats/tests/oracles/reference_anova_posthoc_legacy_r452.json"
cf_anova <- oracle_load_case_file(p_anova)
cf_anova$generator <- GEN_REL
cf_anova$notes <- "One-way/Welch/Brown-Forsythe/RM ANOVA, Kruskal-Wallis/Friedman/Dunn, two-way/three-way Type I & III, RM two-way/REML/nested, Tukey/Dunnett/p.adjust, and control-vs-all/selected-pairs reference oracles regenerated under pinned R 4.6.1 via reference_stats_oracles.R."

# Helper: Holm-Sidak step-down adjusted p-values (cancellation-free via expm1/log1p)
adjust_holm_sidak <- function(p) {
  m <- length(p)
  ord <- order(p)
  p_ord <- p[ord]
  adj_ord <- numeric(m)
  run_max <- 0.0
  for (i in seq_len(m)) {
    v <- if (p_ord[i] >= 1.0) 1.0 else -expm1((m - i + 1L) * log1p(-p_ord[i]))
    if (v > run_max) run_max <- v
    adj_ord[i] <- min(1.0, run_max)
  }
  out <- numeric(m)
  out[ord] <- adj_ord
  out
}

adjust_sidak <- function(p, m = length(p)) {
  pmin(1.0, ifelse(p >= 1.0, 1.0, -expm1(m * log1p(-p))))
}

# Case 3.1: unbalanced_one_way_welch_bf_rm_sphericity
ctrl <- c(6.2, 6.5, 6.8, 7.1, 6.4)
low <- c(7.9, 8.3, 8.0, 8.6, 8.2, 8.5)
high <- c(9.4, 9.8, 9.1, 9.6)
mid <- c(7.0, 7.3, 6.9, 7.4, 7.2)
ow_y <- c(ctrl, low, high, mid)
ow_g <- factor(c(rep("Ctrl", 5), rep("Low", 6), rep("High", 4), rep("Mid", 5)), levels = c("Ctrl", "Low", "High", "Mid"))
ow_aov <- summary(stats::aov(ow_y ~ ow_g))[[1L]]
ss_b <- ow_aov[["Sum Sq"]][1L]
ss_w <- ow_aov[["Sum Sq"]][2L]
ss_tot <- ss_b + ss_w
df1 <- ow_aov[["Df"]][1L]
df2 <- ow_aov[["Df"]][2L]
ms_w <- ow_aov[["Mean Sq"]][2L]
f_stat <- ow_aov[["F value"]][1L]
p_val <- ow_aov[["Pr(>F)"]][1L]

bart <- stats::bartlett.test(ow_y ~ ow_g)
welch <- stats::oneway.test(ow_y ~ ow_g, var.equal = FALSE)

# Brown-Forsythe (1974) one-way F*
g_list <- list(ctrl, low, high, mid)
g_n <- lengths(g_list)
g_m <- vapply(g_list, mean, numeric(1L))
g_v <- vapply(g_list, stats::var, numeric(1L))
N_ow <- sum(g_n)
grand_m <- sum(g_n * g_m) / N_ow
bf_num <- sum(g_n * (g_m - grand_m)^2)
bf_c <- (1.0 - g_n / N_ow) * g_v
bf_den <- sum(bf_c)
bf_f_star <- bf_num / bf_den
bf_w <- bf_c / bf_den
bf_df2 <- 1.0 / sum((bf_w^2) / (g_n - 1.0))
bf_p <- stats::pf(bf_f_star, df1 = df1, df2 = bf_df2, lower.tail = FALSE)

# Effect sizes & Steiger (2004) noncentral-F 95% CI
eta_sq <- ss_b / ss_tot
omega_sq <- (ss_b - df1 * ms_w) / (ss_tot + ms_w)
cohens_f <- sqrt(eta_sq / (1.0 - eta_sq))
ncp_f_lo <- suppressWarnings(stats::uniroot(function(l) stats::pf(f_stat, df1, df2, ncp = l) - 0.975, lower = 0, upper = 1000, tol = 1e-12)$root)
ncp_f_hi <- suppressWarnings(stats::uniroot(function(l) stats::pf(f_stat, df1, df2, ncp = l) - 0.025, lower = 0, upper = 2000, tol = 1e-12)$root)
eta_ci_lo <- ncp_f_lo / (ncp_f_lo + N_ow)
eta_ci_hi <- ncp_f_hi / (ncp_f_hi + N_ow)
f_ci_lo <- sqrt(eta_ci_lo / (1.0 - eta_ci_lo))
f_ci_hi <- sqrt(eta_ci_hi / (1.0 - eta_ci_hi))

# RM One-Way + Sphericity
rm_mat <- rbind(
  c(10.2, 12.1, 14.5, 13.8),
  c(11.0, 12.8, 15.1, 14.2),
  c(9.5, 11.4, 13.9, 12.7),
  c(12.1, 13.5, 16.0, 15.4),
  c(10.8, 12.0, 14.2, 13.6),
  c(11.4, 13.1, 15.6, 14.9)
)
n_rm <- nrow(rm_mat); k_rm <- ncol(rm_mat)
rm_df <- data.frame(
  y = as.vector(t(rm_mat)),
  subj = factor(rep(seq_len(n_rm), each = k_rm)),
  trt = factor(rep(seq_len(k_rm), times = n_rm))
)
rm_fit <- summary(stats::aov(y ~ trt + Error(subj / trt), data = rm_df))
rm_ss_subj <- rm_fit[["Error: subj"]][[1L]][["Sum Sq"]][1L]
rm_tab <- rm_fit[["Error: subj:trt"]][[1L]]
rm_ss_trt <- rm_tab[["Sum Sq"]][1L]
rm_ss_res <- rm_tab[["Sum Sq"]][2L]
rm_f <- rm_tab[["F value"]][1L]
rm_p <- rm_tab[["Pr(>F)"]][1L]

# Mauchly's W, GG & HF epsilon via orthonormal contrast matrix C (k-1 x k)
mlm_rm <- stats::lm(rm_mat ~ 1)
idata_rm <- data.frame(trt = factor(seq_len(k_rm)))
mauch <- stats::mauchly.test(mlm_rm, idata = idata_rm, idesign = ~trt, X = ~1)
C_orth <- t(stats::contr.poly(k_rm)) # (k-1) x k orthonormal rows
S_rm <- stats::cov(rm_mat)
M_rm <- C_orth %*% S_rm %*% t(C_orth)
p_c <- k_rm - 1L
tr_M <- sum(diag(M_rm))
tr_M2 <- sum(M_rm^2)
gg_eps <- (tr_M^2) / (p_c * tr_M2)
hf_eps <- min(1.0, (n_rm * p_c * gg_eps - 2.0) / (p_c * (n_rm - 1.0 - p_c * gg_eps)))
mauch_w <- unname(mauch$statistic)
f_mauch <- (2.0 * p_c^2 + p_c + 2.0) / (6.0 * p_c * (n_rm - 1.0))
mauch_chi2 <- -(n_rm - 1.0) * (1.0 - f_mauch) * log(mauch_w)
mauch_df <- p_c * (p_c + 1L) / 2L - 1L
mauch_p <- stats::pchisq(mauch_chi2, df = mauch_df, lower.tail = FALSE)

cid <- "unbalanced_one_way_welch_bf_rm_sphericity"
cf_anova <- oracle_set_expected(cf_anova, cid, ss_b, "ss_between")
cf_anova <- oracle_set_expected(cf_anova, cid, ss_w, "ss_within")
cf_anova <- oracle_set_expected(cf_anova, cid, f_stat, "f_stat")
cf_anova <- oracle_set_expected(cf_anova, cid, p_val, "p_val")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(bart$statistic), "bartlett_chi2")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(bart$p.value), "bartlett_p")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(welch$statistic), "welch_w")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(welch$parameter[2L]), "welch_df2")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(welch$p.value), "welch_p")
cf_anova <- oracle_set_expected(cf_anova, cid, bf_f_star, "bf_f_star")
cf_anova <- oracle_set_expected(cf_anova, cid, bf_df2, "bf_df2")
cf_anova <- oracle_set_expected(cf_anova, cid, bf_p, "bf_p")
cf_anova <- oracle_set_expected(cf_anova, cid, omega_sq, "omega_sq")
cf_anova <- oracle_set_expected(cf_anova, cid, eta_sq, "eta_sq")
cf_anova <- oracle_set_expected(cf_anova, cid, cohens_f, "cohens_f")
cf_anova <- oracle_set_expected(cf_anova, cid, eta_ci_lo, "eta_ci_lo")
cf_anova <- oracle_set_expected(cf_anova, cid, eta_ci_hi, "eta_ci_hi")
cf_anova <- oracle_set_expected(cf_anova, cid, f_ci_lo, "f_ci_lo")
cf_anova <- oracle_set_expected(cf_anova, cid, f_ci_hi, "f_ci_hi")
cf_anova <- oracle_set_expected(cf_anova, cid, rm_ss_trt, "rm_ss_trt")
cf_anova <- oracle_set_expected(cf_anova, cid, rm_ss_subj, "rm_ss_subj")
cf_anova <- oracle_set_expected(cf_anova, cid, rm_ss_res, "rm_ss_res")
cf_anova <- oracle_set_expected(cf_anova, cid, rm_f, "rm_f")
cf_anova <- oracle_set_expected(cf_anova, cid, rm_p, "rm_p")
cf_anova <- oracle_set_expected(cf_anova, cid, mauch_w, "mauchly_w")
cf_anova <- oracle_set_expected(cf_anova, cid, mauch_chi2, "mauchly_chi2")
cf_anova <- oracle_set_expected(cf_anova, cid, mauch_p, "mauchly_p")
cf_anova <- oracle_set_expected(cf_anova, cid, gg_eps, "gg_eps")
cf_anova <- oracle_set_expected(cf_anova, cid, hf_eps, "hf_eps")

# Case 3.2: kruskal_wallis_dunn_friedman_with_ties
kw_g1 <- c(12.1, 14.3, 14.3, 15.0, 16.2)
kw_g2 <- c(18.5, 19.0, 19.0, 21.4, 22.0)
kw_g3 <- c(15.0, 16.8, 17.2, 18.5, 20.1)
kw_all <- c(kw_g1, kw_g2, kw_g3)
kw_grp <- factor(rep(1:3, each = 5))
kw_res <- stats::kruskal.test(kw_all ~ kw_grp)
kw_ex <- kw_exact_p(list(kw_g1, kw_g2, kw_g3))

# Dunn's rank-sum post-hoc with tie correction
kw_ranks <- rank(kw_all, ties.method = "average")
kw_mrank <- tapply(kw_ranks, kw_grp, mean)
N_kw <- length(kw_all)
tie_counts <- table(kw_all)
tie_sum <- sum(tie_counts^3 - tie_counts)
dunn_base_var <- N_kw * (N_kw + 1.0) / 12.0 - tie_sum / (12.0 * (N_kw - 1.0))
dunn_se <- sqrt(dunn_base_var * (1.0 / 5.0 + 1.0 / 5.0))
pairs_kw <- list(c(1L, 2L), c(1L, 3L), c(2L, 3L))
dunn_z <- vapply(pairs_kw, function(pr) (kw_mrank[pr[1L]] - kw_mrank[pr[2L]]) / dunn_se, numeric(1L))
dunn_raw_p <- 2.0 * stats::pnorm(-abs(dunn_z))
dunn_bonf_p <- pmin(1.0, dunn_raw_p * 3.0)
dunn_sidak_p <- adjust_sidak(dunn_raw_p, 3L)

fr_mat <- rbind(
  c(5.1, 6.2, 7.4, 8.0),
  c(4.8, 5.5, 6.9, 7.1),
  c(6.0, 6.0, 7.8, 8.5),
  c(5.3, 6.1, 6.1, 7.9),
  c(4.5, 5.8, 7.0, 7.6),
  c(5.9, 6.4, 7.2, 8.1)
)
fr_res <- stats::friedman.test(fr_mat)

cid <- "kruskal_wallis_dunn_friedman_with_ties"
cf_anova <- oracle_set_expected(cf_anova, cid, unname(kw_res$statistic), "kw_h")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(kw_res$parameter), "kw_df")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(kw_res$p.value), "kw_asymp_p")
cf_anova <- oracle_set_expected(cf_anova, cid, kw_ex, "kw_exact_p")
cf_anova <- oracle_set_expected(cf_anova, cid, dunn_se, "dunn_se0")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(dunn_z), "dunn_z")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(dunn_raw_p), "dunn_raw_p")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(dunn_bonf_p), "dunn_bonf_p")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(dunn_sidak_p[1L]), "dunn_sidak_0")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(dunn_sidak_p[2L]), "dunn_sidak_1")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(fr_res$statistic), "friedman_q")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(fr_res$parameter), "friedman_df")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(fr_res$p.value), "friedman_p")

# Case 3.3: issue_72_kruskal_wallis_exact_and_dunn
cid <- "issue_72_kruskal_wallis_exact_and_dunn"
kw_case_helper <- function(grps) {
  y <- unlist(grps, use.names = FALSE)
  g <- factor(rep(seq_along(grps), times = lengths(grps)))
  list(h = unname(stats::kruskal.test(y ~ g)$statistic), p_asymp = unname(stats::kruskal.test(y ~ g)$p.value))
}
cf_anova <- oracle_set_expected(cf_anova, cid, kw_exact_p(list(c(1,3,5,7,9,11), c(2,4,6,8,10,12,14,16))), "k2_n14_p")

g_333a <- list(c(1,2,3), c(4,5,6), c(7,8,9))
cf_anova <- oracle_set_expected(cf_anova, cid, kw_case_helper(g_333a)$h, "kw333a_h")
cf_anova <- oracle_set_expected(cf_anova, cid, kw_exact_p(g_333a), "kw333a_p")

g_333b <- list(c(1,2,5), c(3,4,6), c(7,8,9))
cf_anova <- oracle_set_expected(cf_anova, cid, kw_case_helper(g_333b)$h, "kw333b_h")
cf_anova <- oracle_set_expected(cf_anova, cid, kw_exact_p(g_333b), "kw333b_p")

g_555t <- list(c(0,0,0,1,2), c(0,0,1,2,3), c(0,1,2,3,4))
cf_anova <- oracle_set_expected(cf_anova, cid, kw_exact_p(g_555t), "kw555_tie_p")

g_399 <- list(c(1,2,5), c(3,4,6,8,10,12,14,16,18), c(7,9,11,13,15,17,19,20,21))
cf_anova <- oracle_set_expected(cf_anova, cid, kw_exact_p(g_399), "kw399_p")

g_3444 <- list(c(1,2,4), c(3,5,7,8), c(6,9,10,12), c(11,13,14,15))
cf_anova <- oracle_set_expected(cf_anova, cid, kw_exact_p(g_3444), "kw3444_p")

g_4444t <- list(c(1,2,2,4), c(2,3,5,6), c(5,7,8,8), c(8,9,10,11))
cf_anova <- oracle_set_expected(cf_anova, cid, kw_exact_p(g_4444t), "kw4444_tie_p")

g_5x3m <- list(c(1,2,3), c(4,5,6), c(7,8,9), c(10,11,12), c(13,14,15))
cf_anova <- oracle_set_expected(cf_anova, cid, kw_case_helper(g_5x3m)$h, "kw5x3_max_h")
cf_anova <- oracle_set_expected(cf_anova, cid, kw_exact_p(g_5x3m), "kw5x3_max_p")

g_5x3_115 <- list(c(1,2,5), c(3,4,8), c(6,7,11), c(9,10,13), c(12,14,15))
cf_anova <- oracle_set_expected(cf_anova, cid, kw_case_helper(g_5x3_115)$h, "kw5x3_115_h")
cf_anova <- oracle_set_expected(cf_anova, cid, kw_exact_p(g_5x3_115), "kw5x3_115_p")

g_30 <- list(as.numeric(1:10), 3 + 2 * (0:9), 6 + 2 * (0:9))
r_30 <- kw_case_helper(g_30)
cf_anova <- oracle_set_expected(cf_anova, cid, r_30$h, "kw30_h")
cf_anova <- oracle_set_expected(cf_anova, cid, r_30$p_asymp, "kw30_p")

d_02_all <- c(1, 2, 2, 2, 4, 5, 6, 7, 7, 8, 9, 10)
d_02_grp <- factor(c(rep("A", 3), rep("B", 5), rep("C", 4)), levels = c("A", "B", "C"))
d_02_rk <- rank(d_02_all, ties.method = "average")
d_02_mr <- tapply(d_02_rk, d_02_grp, mean)
tc_02 <- table(d_02_all)
ts_02 <- sum(tc_02^3 - tc_02)
N_02 <- length(d_02_all)
d_02_se <- sqrt((N_02 * (N_02 + 1.0) / 12.0 - ts_02 / (12.0 * (N_02 - 1.0))) * (1.0 / 3.0 + 1.0 / 4.0))
d_02_z <- unname((d_02_mr["A"] - d_02_mr["C"]) / d_02_se)
d_02_raw <- 2.0 * stats::pnorm(-abs(d_02_z))
cf_anova <- oracle_set_expected(cf_anova, cid, d_02_se, "dunn_se_02")
cf_anova <- oracle_set_expected(cf_anova, cid, d_02_z, "dunn_z_02")
cf_anova <- oracle_set_expected(cf_anova, cid, d_02_raw, "dunn_raw_p_02")
cf_anova <- oracle_set_expected(cf_anova, cid, min(1.0, 3.0 * d_02_raw), "dunn_bonf_p_02")

# Case 3.4: two_way_and_three_way_anova_type_i_iii
tw_df <- data.frame(
  A = factor(c(rep("A1", 9), rep("A2", 12))),
  B = factor(c(rep("B1", 4), rep("B2", 3), rep("B3", 2), rep("B1", 5), rep("B2", 3), rep("B3", 4))),
  y = c(12.1, 13.0, 11.8, 12.5, 15.2, 16.0, 14.9, 10.4, 11.1,
        18.5, 19.2, 18.8, 19.7, 18.1, 14.1, 13.8, 14.5, 17.2, 16.9, 17.5, 17.0)
)
# Type III SS via contr.sum model matrix column dropping (pure Base R)
type3_ss <- function(fit) {
  X <- stats::model.matrix(fit)
  y <- stats::model.response(stats::model.frame(fit))
  assign_v <- attr(X, "assign")
  term_lbls <- attr(stats::terms(fit), "term.labels")
  rss_full <- sum(stats::residuals(fit)^2)
  df_res <- fit$df.residual
  ms_res <- rss_full / df_res
  ss <- numeric(length(term_lbls))
  fval <- numeric(length(term_lbls))
  names(ss) <- term_lbls
  names(fval) <- term_lbls
  for (i in seq_along(term_lbls)) {
    keep <- assign_v != i
    df_t <- sum(!keep)
    rss_red <- sum(stats::lm.fit(X[, keep, drop = FALSE], y)$residuals^2)
    ss[i] <- rss_red - rss_full
    fval[i] <- (ss[i] / df_t) / ms_res
  }
  list(ss = ss, f = fval, rss = rss_full, df_res = df_res)
}

tw_t1 <- summary(stats::aov(y ~ A * B, data = tw_df))[[1L]]
old_contr <- options(contrasts = c("contr.sum", "contr.poly"))
tw_lm3 <- stats::lm(y ~ A * B, data = tw_df)
tw_t3 <- type3_ss(tw_lm3)
tw_ss_res <- tw_t3$rss

# Three-way 2x2x3 unbalanced
th_cells <- list(
  list(0,0,0, c(5.1, 5.4, 4.9)), list(0,0,1, c(6.2, 6.5)), list(0,0,2, c(7.8, 8.1)),
  list(0,1,0, c(6.0, 6.3)), list(0,1,1, c(8.2, 8.5, 8.0)), list(0,1,2, c(9.1, 9.4)),
  list(1,0,0, c(7.2, 7.5)), list(1,0,1, c(8.8, 9.0)), list(1,0,2, c(10.5, 10.9)),
  list(1,1,0, c(9.5, 9.8)), list(1,1,1, c(12.1, 12.4)), list(1,1,2, c(14.0, 14.3, 13.8))
)
th_df <- do.call(rbind, lapply(th_cells, function(x) {
  data.frame(A = factor(x[[1L]]), B = factor(x[[2L]]), C = factor(x[[3L]]), y = x[[4L]])
}))
th_t1 <- summary(stats::aov(y ~ A * B * C, data = th_df))[[1L]]
th_lm3 <- stats::lm(y ~ A * B * C, data = th_df)
th_t3 <- type3_ss(th_lm3)
options(old_contr)

cid <- "two_way_and_three_way_anova_type_i_iii"
cf_anova <- oracle_set_expected(cf_anova, cid, tw_ss_res, "tw_ss_resid")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(tw_t1[["Sum Sq"]][1:3]), "tw_t1_ss")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(tw_t3$ss[c("A", "B", "A:B")]), "tw_t3_ss")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(tw_t3$f["A"]), "tw_t3_f_a")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(tw_t3$f["B"]), "tw_t3_f_b")
cf_anova <- oracle_set_expected(cf_anova, cid, as.numeric(th_t3$df_res), "th_df_resid")
cf_anova <- oracle_set_expected(cf_anova, cid, th_t3$rss, "th_ss_resid")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(th_t3$ss[c("A", "B", "C", "A:B", "A:C", "B:C", "A:B:C")]), "th_t3_ss")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(th_t1[["Sum Sq"]][1L]), "th_t1_a")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(th_t1[["Sum Sq"]][7L]), "th_t1_abc")

# Case 3.5: rm_two_way_reml_nested
rm2_vals <- c(
  10.1, 11.2, 13.0, 12.5, 12.0, 13.4, 15.2, 14.8, 14.1, 15.0, 16.8, 16.2,
  11.0, 12.0, 13.9, 13.1, 12.9, 14.1, 16.0, 15.5, 15.0, 15.9, 17.7, 17.0,
  9.4, 10.6, 12.2, 11.8, 11.3, 12.6, 14.5, 14.0, 13.2, 14.3, 16.1, 15.4,
  10.6, 11.7, 13.4, 12.9, 12.4, 13.8, 15.7, 15.1, 14.5, 15.5, 17.2, 16.7,
  11.5, 12.6, 14.2, 13.8, 13.5, 14.7, 16.6, 16.0, 15.4, 16.4, 18.1, 17.5
)
# Layout: 5 subjects x 3 Dose (row) x 4 Time (col)
rm2_df <- data.frame(
  y = rm2_vals,
  Subj = factor(rep(1:5, each = 12)),
  Dose = factor(rep(rep(1:3, each = 4), times = 5)),
  Time = factor(rep(1:4, times = 15))
)
s_both <- summary(stats::aov(y ~ Dose * Time + Error(Subj / (Dose * Time)), data = rm2_df))
rm2_both_f <- c(
  s_both[["Error: Subj:Dose"]][[1L]][["F value"]][1L],
  s_both[["Error: Subj:Time"]][[1L]][["F value"]][1L],
  s_both[["Error: Subj:Dose:Time"]][[1L]][["F value"]][1L]
)
# ColumnFactorMatched: subjects nested in Dose (15 subjects), repeated over Time
rm2_df$SubjCol <- factor(paste(rm2_df$Dose, rm2_df$Subj, sep = "_"))
s_col <- summary(stats::aov(y ~ Dose * Time + Error(SubjCol / Time), data = rm2_df))
rm2_col_f <- c(
  s_col[["Error: SubjCol"]][[1L]][["F value"]][1L],
  s_col[["Error: SubjCol:Time"]][[1L]][["F value"]][1L],
  s_col[["Error: SubjCol:Time"]][[1L]][["F value"]][2L]
)
# RowFactorMatched: subjects nested in Time (20 subjects), repeated over Dose
rm2_df$SubjRow <- factor(paste(rm2_df$Time, rm2_df$Subj, sep = "_"))
s_row <- summary(stats::aov(y ~ Dose * Time + Error(SubjRow / Dose), data = rm2_df))
rm2_row_f <- c(
  s_row[["Error: SubjRow:Dose"]][[1L]][["F value"]][1L],
  s_row[["Error: SubjRow"]][[1L]][["F value"]][1L],
  s_row[["Error: SubjRow:Dose"]][[1L]][["F value"]][2L]
)

# REML random intercept
reml_df <- data.frame(
  y = c(10.1, 10.4, 9.9, 12.2, 12.5, 11.9, 12.1, 8.8, 9.1, 14.2, 14.5, 14.0, 16.1, 15.8, 16.4, 13.0, 13.3, 12.7, 13.1),
  cl = factor(c(0,0,0, 1,1,1,1, 2,2, 3,3,3, 4,4,4, 5,5,5,5)),
  grp = factor(c(rep("A", 9), rep("B", 10)))
)
reml_fit <- nlme::lme(y ~ grp, random = ~1 | cl, data = reml_df, method = "REML")
reml_vc <- as.numeric(nlme::VarCorr(reml_fit)[, "Variance"])
reml_an <- stats::anova(reml_fit)

# Nested balanced (2 groups x 4 subclusters x 3 reps)
nb_df <- data.frame(
  y = c(10.1, 10.3, 9.9, 11.4, 11.6, 11.2, 9.5, 9.7, 9.4, 10.8, 11.0, 10.6,
        14.2, 14.4, 14.0, 15.6, 15.8, 15.4, 13.7, 13.9, 13.5, 14.9, 15.1, 14.7),
  grp = factor(rep(c("Ctrl", "Drug"), each = 12)),
  sub = factor(rep(1:8, each = 3))
)
nb_aov <- summary(stats::aov(y ~ grp + sub, data = nb_df))[[1L]]
nb_lme <- nlme::lme(y ~ grp, random = ~1 | sub, data = nb_df, method = "REML")
nb_vc <- as.numeric(nlme::VarCorr(nb_lme)[, "Variance"])
nb_an <- stats::anova(nb_lme)

# Nested unbalanced
nu_df <- data.frame(
  y = c(5.1, 5.3, 6.2, 6.4, 6.1, 6.3, 5.7, 5.9, 5.8,
        8.2, 8.4, 8.0, 9.1, 9.3, 8.6, 8.8, 8.5, 8.7,
        11.0, 11.2, 12.1, 12.3, 11.9, 11.5, 11.7),
  grp = factor(c(rep("G0", 9), rep("G1", 9), rep("G2", 7))),
  sub = factor(c(rep(1, 2), rep(2, 4), rep(3, 3), rep(4, 3), rep(5, 2), rep(6, 4), rep(7, 2), rep(8, 3), rep(9, 2)))
)
nu_lme <- nlme::lme(y ~ grp, random = ~1 | sub, data = nu_df, method = "REML")
nu_vc <- as.numeric(nlme::VarCorr(nu_lme)[, "Variance"])
nu_an <- stats::anova(nu_lme)

cid <- "rm_two_way_reml_nested"
cf_anova <- oracle_set_expected(cf_anova, cid, unname(rm2_both_f), "rm2_both_f")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(rm2_col_f), "rm2_col_f")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(rm2_row_f), "rm2_row_f")
cf_anova <- oracle_set_expected(cf_anova, cid, reml_vc[1L], "reml_s2_rand")
cf_anova <- oracle_set_expected(cf_anova, cid, reml_vc[2L], "reml_s2_err")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(reml_an[["F-value"]][2L]), "reml_f")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(nb_aov[["Sum Sq"]][1L]), "nb_ss_grp")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(nb_aov[["Sum Sq"]][2L]), "nb_ss_sub")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(nb_aov[["Sum Sq"]][3L]), "nb_ss_err")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(nb_an[["F-value"]][2L]), "nb_f")
cf_anova <- oracle_set_expected(cf_anova, cid, nb_vc[1L], "nb_var_sub")
cf_anova <- oracle_set_expected(cf_anova, cid, nb_vc[2L], "nb_var_err")
cf_anova <- oracle_set_expected(cf_anova, cid, nu_vc[1L], "nu_var_sub")
cf_anova <- oracle_set_expected(cf_anova, cid, nu_vc[2L], "nu_var_err")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(nu_an[["F-value"]][2L]), "nu_f")

# Case 3.6: multiplicity_tukey_dunnett_and_padjust
tk_res <- stats::TukeyHSD(stats::aov(ow_y ~ ow_g))$ow_g
# Order in Rust compare_groups_with_procedure: (0,1)=Ctrl-Low, (0,2)=Ctrl-High, (0,3)=Ctrl-Mid, (1,2)=Low-High, (1,3)=Low-Mid, (2,3)=High-Mid
# In R TukeyHSD rows are: "Low-Ctrl", "High-Ctrl", "Mid-Ctrl", "High-Low", "Mid-Low", "Mid-High"
tk_rows <- c("Low-Ctrl", "High-Ctrl", "Mid-Ctrl", "High-Low", "Mid-Low", "Mid-High")
dun_t <- vapply(2:4, function(i) abs(g_m[i] - g_m[1L]) / sqrt(ms_w * (1.0 / g_n[i] + 1.0 / g_n[1L])), numeric(1L))
dun_p0 <- dunnett_two_sided_p(dun_t[1L], df2, g_n[1L], g_n[2:4])
dun_p2 <- dunnett_two_sided_p(dun_t[3L], df2, g_n[1L], g_n[2:4])

raw_padj <- c(0.001, 0.008, 0.039, 0.041, 0.25)
cid <- "multiplicity_tukey_dunnett_and_padjust"
cf_anova <- oracle_set_expected(cf_anova, cid, abs(tk_res["Low-Ctrl", "diff"]), "tukey_diff0")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(tk_res["Low-Ctrl", "p adj"]), "tukey_p0")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(tk_res["High-Ctrl", "p adj"]), "tukey_p1")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(tk_res["Mid-Ctrl", "p adj"]), "tukey_p2")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(tk_res["Mid-Ctrl", "lwr"]), "tukey_ci_lo")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(tk_res["Mid-Ctrl", "upr"]), "tukey_ci_hi")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(tk_res["High-Low", "p adj"]), "tukey_p3")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(tk_res["Mid-Low", "p adj"]), "tukey_p4")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(tk_res["Mid-High", "p adj"]), "tukey_p5")
cf_anova <- oracle_set_expected(cf_anova, cid, dun_t[1L], "dunnett_t0")
cf_anova <- oracle_set_expected(cf_anova, cid, dun_p0, "dunnett_p0")
cf_anova <- oracle_set_expected(cf_anova, cid, dun_t[2L], "dunnett_t1")
cf_anova <- oracle_set_expected(cf_anova, cid, dun_t[3L], "dunnett_t2")
cf_anova <- oracle_set_expected(cf_anova, cid, dun_p2, "dunnett_p2")
cf_anova <- oracle_set_expected(cf_anova, cid, stats::p.adjust(raw_padj, "bonferroni")[2L], "padj_bonf1")
cf_anova <- oracle_set_expected(cf_anova, cid, adjust_sidak(raw_padj)[2L], "padj_sidak1")
cf_anova <- oracle_set_expected(cf_anova, cid, stats::p.adjust(raw_padj, "holm")[2L], "padj_holm1")
cf_anova <- oracle_set_expected(cf_anova, cid, adjust_holm_sidak(raw_padj)[2L], "padj_hs1")
cf_anova <- oracle_set_expected(cf_anova, cid, stats::p.adjust(raw_padj, "BH")[3L], "padj_bh2")
cf_anova <- oracle_set_expected(cf_anova, cid, stats::p.adjust(raw_padj, "BY")[1L], "padj_by0")

# Case 3.7: standard_seven_padjust_procedures
raw_cases <- list(
  c(0.01, 0.02, 0.04, 0.05),
  c(0.01, 0.015, 0.05),
  c(0.005, 0.011, 0.025, 0.030, 0.045, 0.20, 0.50),
  c(0.01, 0.01, 0.04, 0.04, 0.04, 0.25),
  c(0.0, 0.0, 0.012, 0.5, 1.0, 1.0),
  c(0.037),
  c(0.421, 0.0031, 0.019, 0.019, 0.87, 0.0004, 0.048, 0.132, 0.0082, 0.61)
)
cid <- "standard_seven_padjust_procedures"
for (idx in seq_along(raw_cases)) {
  ci <- idx - 1L
  rv <- raw_cases[[idx]]
  cf_anova <- oracle_set_expected(cf_anova, cid, as.list(unname(stats::p.adjust(rv, "holm"))), sprintf("c%d_holm", ci))
  cf_anova <- oracle_set_expected(cf_anova, cid, as.list(unname(stats::p.adjust(rv, "hochberg"))), sprintf("c%d_hochberg", ci))
  cf_anova <- oracle_set_expected(cf_anova, cid, as.list(unname(stats::p.adjust(rv, "hommel"))), sprintf("c%d_hommel", ci))
  cf_anova <- oracle_set_expected(cf_anova, cid, as.list(unname(stats::p.adjust(rv, "bonferroni"))), sprintf("c%d_bonferroni", ci))
  cf_anova <- oracle_set_expected(cf_anova, cid, as.list(unname(stats::p.adjust(rv, "BH"))), sprintf("c%d_bh", ci))
  cf_anova <- oracle_set_expected(cf_anova, cid, as.list(unname(stats::p.adjust(rv, "BY"))), sprintf("c%d_by", ci))
}

# Case 3.8: issue_78_control_vs_all_one_way_and_two_way
g78 <- list(
  TrtA = c(14.2, 15.1, 13.8, 14.9, 15.5),
  Ctrl = c(10.1, 10.8, 9.7, 10.4, 11.0),
  TrtB = c(11.9, 12.6, 11.4, 12.2, 12.9),
  TrtC = c(10.6, 11.1, 10.2, 10.9, 11.3)
)
y78 <- unlist(g78, use.names = FALSE)
f78 <- factor(rep(names(g78), each = 5), levels = names(g78))
a78 <- summary(stats::aov(y78 ~ f78))[[1L]]
ms78 <- a78[["Mean Sq"]][2L]; df78 <- a78[["Df"]][2L]
se78 <- sqrt(ms78 * (1.0 / 5.0 + 1.0 / 5.0))
m78 <- vapply(g78, mean, numeric(1L))
tr78 <- c(1L, 3L, 4L); ctrl78 <- 2L
diffs78 <- m78[tr78] - m78[ctrl78]
t78 <- diffs78 / se78
p78_raw <- 2.0 * stats::pt(-abs(t78), df = df78)
q_bonf78 <- stats::qt(1.0 - 0.05 / (2.0 * 3.0), df = df78)
q_sid78 <- stats::qt(1.0 - (1.0 - 0.95^(1.0 / 3.0)) / 2.0, df = df78)
q_lsd78 <- stats::qt(0.975, df = df78)

# RM one-way on g78 (5 subjects x 4 conditions)
rm78_df <- data.frame(
  y = y78,
  subj = factor(rep(1:5, times = 4)),
  cond = f78
)
rm78_aov <- summary(stats::aov(y ~ cond + Error(subj / cond), data = rm78_df))[["Error: subj:cond"]][[1L]]
ms_rm78 <- rm78_aov[["Mean Sq"]][2L]; df_rm78 <- rm78_aov[["Df"]][2L]
se_rm78 <- sqrt(2.0 * ms_rm78 / 5.0)
p_rm78_sph <- adjust_holm_sidak(2.0 * stats::pt(-abs(diffs78 / se_rm78), df = df_rm78))
p_rm78_gg_raw <- vapply(tr78, function(idx) stats::t.test(g78[[idx]], g78[[ctrl78]], paired = TRUE)$p.value, numeric(1L))
p_rm78_gg <- adjust_holm_sidak(p_rm78_gg_raw)

# Nonparametric Dunn & Friedman on kw_groups78
kw78 <- list(
  G0 = c(5, 7, 7, 9, 11),
  G1 = c(1, 2, 3, 4, 5),
  Ctrl = c(10, 12, 12, 14, 15),
  G3 = c(18, 20, 22, 24, 26)
)
y_kw78 <- unlist(kw78, use.names = FALSE)
f_kw78 <- factor(rep(names(kw78), each = 5), levels = names(kw78))
rk78 <- rank(y_kw78, ties.method = "average")
mr78 <- tapply(rk78, f_kw78, mean)
tc78 <- table(y_kw78); ts78 <- sum(tc78^3 - tc78); N78 <- length(y_kw78)
se_kw78 <- sqrt((N78 * (N78 + 1.0) / 12.0 - ts78 / (12.0 * (N78 - 1.0))) * (1.0 / 5.0 + 1.0 / 5.0))
z_kw78 <- (mr78[c(1L, 2L, 4L)] - mr78[3L]) / se_kw78
p_kw78_raw <- 2.0 * stats::pnorm(-abs(z_kw78))
p_kw78_bonf <- pmin(1.0, 3.0 * p_kw78_raw)

# Friedman Dunn on kw78 (5 blocks x 4 groups, ctrl = 1, treats = 2, 3, 4)
fr78_mat <- do.call(cbind, kw78)
fr78_rk <- t(apply(fr78_mat, 1L, rank, ties.method = "average"))
fr78_rs <- colSums(fr78_rk)
b_fr78 <- nrow(fr78_mat); k_fr78 <- ncol(fr78_mat)
se_fr78 <- sqrt(b_fr78 * k_fr78 * (k_fr78 + 1.0) / 6.0)
z_fr78 <- (fr78_rs[2:4] - fr78_rs[1L]) / se_fr78
p_fr78 <- pmin(1.0, 3.0 * 2.0 * stats::pnorm(-abs(z_fr78)))

# Welch Dunnett T3 & Tamhane T2
w78 <- list(
  Ctrl = c(10.0, 10.5, 9.8, 10.2, 10.0),
  Trt1 = c(12.0, 14.5, 11.2, 13.8, 15.0),
  Trt2 = c(16.0, 19.5, 14.0, 18.2, 17.3),
  Trt3 = c(10.4, 11.1, 10.2, 10.9, 10.6)
)
w78_tests <- lapply(2:4, function(i) stats::t.test(w78[[i]], w78[[1L]], var.equal = FALSE))
t3_p78 <- vapply(w78_tests, function(tt) smm_two_sided_p(abs(unname(tt$statistic)), unname(tt$parameter), 3L), numeric(1L))
t2_p78 <- vapply(w78_tests, function(tt) adjust_sidak(unname(tt$p.value), 3L), numeric(1L))

# Two-way grp-78 (2 rows T1/T2 x 4 cols Veh/D1/D2/D3 x 3 reps)
c78 <- array(0, dim = c(2, 4, 3))
c78[1, 1, ] <- c(10.0, 10.6, 9.4); c78[1, 2, ] <- c(12.1, 12.8, 11.7)
c78[1, 3, ] <- c(15.4, 16.0, 14.8); c78[1, 4, ] <- c(11.0, 11.4, 10.6)
c78[2, 1, ] <- c(20.0, 20.5, 19.5); c78[2, 2, ] <- c(20.8, 21.3, 20.3)
c78[2, 3, ] <- c(26.2, 27.0, 25.4); c78[2, 4, ] <- c(23.1, 23.8, 22.4)
tw78_df <- expand.grid(Row = factor(1:2), Col = factor(1:4), Rep = factor(1:3))
tw78_df$y <- mapply(function(r, c, s) c78[r, c, s], as.integer(tw78_df$Row), as.integer(tw78_df$Col), as.integer(tw78_df$Rep))
tw78_aov <- summary(stats::aov(y ~ Row * Col, data = tw78_df))[[1L]]
ms_tw78 <- tw78_aov[["Mean Sq"]][4L]; df_tw78 <- tw78_aov[["Df"]][4L]
se_cell78 <- sqrt(ms_tw78 * (1.0 / 3.0 + 1.0 / 3.0))
q_dun_slice78 <- dunnett_crit(0.05, df_tw78, 3.0, c(3.0, 3.0, 3.0))

tw_dun_p <- numeric(6); tw_dun_lo <- numeric(6); tw_dun_hi <- numeric(6); tw_raw_p6 <- numeric(6)
idx6 <- 0L
for (r in 1:2) {
  m_ctrl <- mean(c78[r, 1, ])
  for (cc in 2:4) {
    idx6 <- idx6 + 1L
    d_v <- mean(c78[r, cc, ]) - m_ctrl
    t_v <- abs(d_v) / se_cell78
    tw_dun_p[idx6] <- dunnett_two_sided_p(t_v, df_tw78, 3.0, c(3.0, 3.0, 3.0))
    tw_dun_lo[idx6] <- d_v - q_dun_slice78 * se_cell78
    tw_dun_hi[idx6] <- d_v + q_dun_slice78 * se_cell78
    tw_raw_p6[idx6] <- 2.0 * stats::pt(-t_v, df = df_tw78)
  }
}
tw_sidak6_p <- adjust_sidak(tw_raw_p6, 6L)

tw_row_lsd_p <- vapply(1:4, function(cc) {
  d_v <- mean(c78[1, cc, ]) - mean(c78[2, cc, ])
  2.0 * stats::pt(-abs(d_v) / se_cell78, df = df_tw78)
}, numeric(1L))

se_marg78 <- sqrt(ms_tw78 * (1.0 / 6.0 + 1.0 / 6.0))
tw_dun_marg_p <- vapply(2:4, function(cc) {
  d_v <- mean(c78[, cc, ]) - mean(c78[, 1, ])
  dunnett_two_sided_p(abs(d_v) / se_marg78, df_tw78, 6.0, c(6.0, 6.0, 6.0))
}, numeric(1L))

# RM two-way ColumnFactorMatched on tw78_df (Subj nested in Row)
tw78_df$Subj <- factor(paste(tw78_df$Row, tw78_df$Rep, sep = "_"))
rm_tw78 <- summary(stats::aov(y ~ Row * Col + Error(Subj / Col), data = tw78_df))[["Error: Subj:Col"]][[1L]]
ms_rm_tw78 <- rm_tw78[["Mean Sq"]][3L]; df_rm_tw78 <- rm_tw78[["Df"]][3L]
se_rm_tw78 <- sqrt(ms_rm_tw78 * (1.0 / 3.0 + 1.0 / 3.0))
tw_dun_rm_p <- numeric(6)
idx6 <- 0L
for (r in 1:2) {
  m_ctrl <- mean(c78[r, 1, ])
  for (cc in 2:4) {
    idx6 <- idx6 + 1L
    t_v <- abs(mean(c78[r, cc, ]) - m_ctrl) / se_rm_tw78
    tw_dun_rm_p[idx6] <- dunnett_two_sided_p(t_v, df_rm_tw78, 3.0, c(3.0, 3.0, 3.0))
  }
}

cid <- "issue_78_control_vs_all_one_way_and_two_way"
cf_anova <- oracle_set_expected(cf_anova, cid, unname(pmin(1.0, 3.0 * p78_raw)), "ow_bonf_p")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(diffs78 - q_bonf78 * se78), "ow_bonf_lo")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(diffs78 + q_bonf78 * se78), "ow_bonf_hi")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(adjust_sidak(p78_raw, 3L)), "ow_sidak_p")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(diffs78 - q_sid78 * se78), "ow_sidak_lo")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(diffs78 + q_sid78 * se78), "ow_sidak_hi")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(adjust_holm_sidak(p78_raw)), "ow_hs_p")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(p78_raw), "ow_lsd_p")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(diffs78 - q_lsd78 * se78), "ow_lsd_lo")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(diffs78 + q_lsd78 * se78), "ow_lsd_hi")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(p_rm78_sph), "rm_hs_sph")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(p_rm78_gg), "rm_hs_gg")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(p_rm78_sph), "rm_hs_reml")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(p_kw78_bonf), "kw_bonf_p")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(p_kw78_raw), "kw_raw_p")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(p_fr78), "fr_p")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(t3_p78), "t3_p")
cf_anova <- oracle_set_expected(cf_anova, cid, unname(t2_p78), "t2_p")
cf_anova <- oracle_set_expected(cf_anova, cid, tw_dun_p, "tw_dun_slice_p")
cf_anova <- oracle_set_expected(cf_anova, cid, tw_dun_lo, "tw_dun_slice_lo")
cf_anova <- oracle_set_expected(cf_anova, cid, tw_dun_hi, "tw_dun_slice_hi")
cf_anova <- oracle_set_expected(cf_anova, cid, tw_sidak6_p, "tw_sidak6_p")
cf_anova <- oracle_set_expected(cf_anova, cid, tw_row_lsd_p, "tw_row_lsd_p")
cf_anova <- oracle_set_expected(cf_anova, cid, tw_dun_marg_p, "tw_dun_marg_p")
cf_anova <- oracle_set_expected(cf_anova, cid, tw_dun_rm_p, "tw_dun_rm_p")

# Case 3.9: issue_76_selected_pairs_one_way_and_two_way
g76 <- list(
  G1 = c(10.0, 11.0, 9.5, 10.5),
  G2 = c(14.0, 13.5, 14.5, 14.0),
  G3 = c(12.0, 12.2, 11.8, 12.0),
  G4 = c(18.0, 19.0, 17.5, 18.5)
)
y76 <- unlist(g76, use.names = FALSE)
f76 <- factor(rep(names(g76), each = 4), levels = names(g76))
a76 <- summary(stats::aov(y76 ~ f76))[[1L]]
ms76 <- a76[["Mean Sq"]][2L]; df76 <- a76[["Df"]][2L]
se76 <- sqrt(ms76 * (1.0 / 4.0 + 1.0 / 4.0))
m76 <- vapply(g76, mean, numeric(1L))
ch76 <- list(c(1L, 2L), c(2L, 4L), c(1L, 4L))
d76 <- vapply(ch76, function(pr) m76[pr[1L]] - m76[pr[2L]], numeric(1L))
p76_raw <- 2.0 * stats::pt(-abs(d76) / se76, df = df76)
q_bonf76 <- stats::qt(1.0 - 0.05 / (2.0 * 3.0), df = df76)
q_sid76 <- stats::qt(1.0 - (1.0 - 0.95^(1.0 / 3.0)) / 2.0, df = df76)
q_lsd76 <- stats::qt(0.975, df = df76)

# RM one-way on g76 with pairs2 = [(1,2), (3,4)]
rm76_df <- data.frame(y = y76, subj = factor(rep(1:4, times = 4)), cond = f76)
rm76_aov <- summary(stats::aov(y ~ cond + Error(subj / cond), data = rm76_df))[["Error: subj:cond"]][[1L]]
ms_rm76 <- rm76_aov[["Mean Sq"]][2L]; df_rm76 <- rm76_aov[["Df"]][2L]
se_rm76 <- sqrt(2.0 * ms_rm76 / 4.0)
rm_gg_sidak2 <- adjust_sidak(stats::t.test(g76$G1, g76$G2, paired = TRUE)$p.value, 2L)
rm_sph_sidak2_0 <- adjust_sidak(2.0 * stats::pt(-abs(m76[1L] - m76[2L]) / se_rm76, df = df_rm76), 2L)
rm_sph_sidak2_1 <- adjust_sidak(2.0 * stats::pt(-abs(m76[3L] - m76[4L]) / se_rm76, df = df_rm76), 2L)

# Friedman Dunn m=2 on g76
fr76_mat <- do.call(cbind, g76)
fr76_rk <- t(apply(fr76_mat, 1L, rank, ties.method = "average"))
fr76_rs <- colSums(fr76_rk)
se_fr76 <- sqrt(4.0 * 4.0 * 5.0 / 6.0)
friedman_dunn_m2 <- min(1.0, 2.0 * 2.0 * stats::pnorm(-abs(fr76_rs[1L] - fr76_rs[2L]) / se_fr76))

# Welch T2 & T3 m=2 on G1 vs G2
wt76 <- stats::t.test(g76$G1, g76$G2, var.equal = FALSE)
welch_t2_m2 <- adjust_sidak(unname(wt76$p.value), 2L)
welch_t3_m2 <- smm_two_sided_p(abs(unname(wt76$statistic)), unname(wt76$parameter), 2L)

# Two-way grp-76 (2 rows R0/R1 x 4 cols C0..C3 x 3 reps)
c76 <- array(0, dim = c(2, 4, 3))
c76[1, 1, ] <- c(10, 11, 9); c76[1, 2, ] <- c(14, 15, 13); c76[1, 3, ] <- c(16, 17, 15); c76[1, 4, ] <- c(22, 23, 21)
c76[2, 1, ] <- c(12, 13, 11); c76[2, 2, ] <- c(18, 19, 17); c76[2, 3, ] <- c(20, 21, 19); c76[2, 4, ] <- c(28, 29, 27)
tw76_df <- expand.grid(Row = factor(1:2), Col = factor(1:4), Rep = factor(1:3))
tw76_df$y <- mapply(function(r, c, s) c76[r, c, s], as.integer(tw76_df$Row), as.integer(tw76_df$Col), as.integer(tw76_df$Rep))
tw76_aov <- summary(stats::aov(y ~ Row * Col, data = tw76_df))[[1L]]
ms_tw76 <- tw76_aov[["Mean Sq"]][4L]; df_tw76 <- tw76_aov[["Df"]][4L]
se_m76 <- sqrt(ms_tw76 * (1.0 / 6.0 + 1.0 / 6.0))
se_c76 <- sqrt(ms_tw76 * (1.0 / 3.0 + 1.0 / 3.0))
se_r76 <- sqrt(ms_tw76 * (1.0 / 12.0 + 1.0 / 12.0))

tw_marg_sidak2 <- adjust_sidak(c(
  2.0 * stats::pt(-abs(mean(c76[, 1, ]) - mean(c76[, 2, ])) / se_m76, df = df_tw76),
  2.0 * stats::pt(-abs(mean(c76[, 3, ]) - mean(c76[, 4, ])) / se_m76, df = df_tw76)
), 2L)
tw_slice_raw4 <- c(
  2.0 * stats::pt(-abs(mean(c76[1, 1, ]) - mean(c76[1, 2, ])) / se_c76, df = df_tw76),
  2.0 * stats::pt(-abs(mean(c76[1, 3, ]) - mean(c76[1, 4, ])) / se_c76, df = df_tw76),
  2.0 * stats::pt(-abs(mean(c76[2, 1, ]) - mean(c76[2, 2, ])) / se_c76, df = df_tw76),
  2.0 * stats::pt(-abs(mean(c76[2, 3, ]) - mean(c76[2, 4, ])) / se_c76, df = df_tw76)
)
tw_slice_bonf2 <- pmin(1.0, 2.0 * tw_slice_raw4)
tw_single_bonf4 <- pmin(1.0, 4.0 * tw_slice_raw4)
tw_row_r0_r1_p <- 2.0 * stats::pt(-abs(mean(c76[1, , ]) - mean(c76[2, , ])) / se_r76, df = df_tw76)

cid <- "issue_76_selected_pairs_one_way_and_two_way"
cf_anova <- oracle_set_expected(cf_anova, cid, pmin(1.0, 3.0 * p76_raw), "ow_bonf_p")
cf_anova <- oracle_set_expected(cf_anova, cid, d76 - q_bonf76 * se76, "ow_bonf_lo")
cf_anova <- oracle_set_expected(cf_anova, cid, d76 + q_bonf76 * se76, "ow_bonf_hi")
cf_anova <- oracle_set_expected(cf_anova, cid, adjust_sidak(p76_raw, 3L), "ow_sidak_p")
cf_anova <- oracle_set_expected(cf_anova, cid, d76 - q_sid76 * se76, "ow_sidak_lo")
cf_anova <- oracle_set_expected(cf_anova, cid, d76 + q_sid76 * se76, "ow_sidak_hi")
cf_anova <- oracle_set_expected(cf_anova, cid, adjust_holm_sidak(p76_raw), "ow_hs_p")
cf_anova <- oracle_set_expected(cf_anova, cid, p76_raw, "ow_lsd_p")
cf_anova <- oracle_set_expected(cf_anova, cid, d76 - q_lsd76 * se76, "ow_lsd_lo")
cf_anova <- oracle_set_expected(cf_anova, cid, d76 + q_lsd76 * se76, "ow_lsd_hi")
cf_anova <- oracle_set_expected(cf_anova, cid, rm_gg_sidak2, "rm_gg_sidak2")
cf_anova <- oracle_set_expected(cf_anova, cid, rm_sph_sidak2_0, "rm_sph_sidak2_0")
cf_anova <- oracle_set_expected(cf_anova, cid, rm_sph_sidak2_1, "rm_sph_sidak2_1")
cf_anova <- oracle_set_expected(cf_anova, cid, friedman_dunn_m2, "friedman_dunn_m2")
cf_anova <- oracle_set_expected(cf_anova, cid, welch_t2_m2, "welch_t2_m2")
cf_anova <- oracle_set_expected(cf_anova, cid, welch_t3_m2, "welch_t3_m2")
cf_anova <- oracle_set_expected(cf_anova, cid, tw_marg_sidak2, "tw_marg_sidak2")
cf_anova <- oracle_set_expected(cf_anova, cid, tw_slice_bonf2, "tw_slice_bonf2")
cf_anova <- oracle_set_expected(cf_anova, cid, tw_single_bonf4, "tw_single_bonf4")
cf_anova <- oracle_set_expected(cf_anova, cid, tw_row_r0_r1_p, "tw_row_r0_r1_p")

cf_anova$versions <- NULL
cf_anova <- oracle_record_versions(cf_anova, packages = c("nlme", "stats"))
oracle_save_case_file(p_anova, cf_anova)
cat(sprintf("Updated %s (%d cases)\n", p_anova, length(cf_anova$cases)))

# ============================================================================
# 4. reference_categorical_survival_glm_legacy_r452.json
# ============================================================================
p_cat <- "crates/stats/tests/oracles/reference_categorical_survival_glm_legacy_r452.json"
cf_cat <- oracle_load_case_file(p_cat)
cf_cat$generator <- GEN_REL
cf_cat$notes <- "Contingency (Fisher/chi-square/McNemar/Cochran-Armitage/kappa/Wilson/Clopper-Pearson/Baptista-Pike/Koopman), ROC DeLong/Hanley-McNeil, survival (KM/Cox/log-rank/Gehan/RMST), GLM (logistic/Poisson/NB2), multivariate (correlations/PCA/hclust), and REML AR(1)/CS/UN reference oracles regenerated under pinned R 4.6.1 via reference_stats_oracles.R."

# Case 4.1: contingency_fisher_chi2_mcnemar_kappa_ratios_koopman
m2 <- matrix(c(14, 5, 6, 15), nrow = 2)
f_2x2 <- stats::fisher.test(m2)$p.value
c_no_y <- stats::chisq.test(m2, correct = FALSE)
c_yes_y <- stats::chisq.test(m2, correct = TRUE)
m3_mod <- matrix(c(8, 3, 2, 3, 9, 2, 2, 3, 9), nrow = 3)
f_3x3_mod <- stats::fisher.test(m3_mod)$p.value

ca_res <- stats::prop.trend.test(c(12, 18, 28, 35), c(50, 50, 50, 50))
ca_chi2 <- unname(ca_res$statistic)
ca_abs_z <- sqrt(ca_chi2)
ca_p <- unname(ca_res$p.value)

mc_chi2 <- unname(stats::mcnemar.test(matrix(c(0, 5, 18, 0), nrow = 2), correct = TRUE)$statistic)
mc_p <- stats::binom.test(18, 23, p = 0.5)$p.value

wilson_ci <- function(x, n, alpha = 0.05) {
  z <- stats::qnorm(1.0 - alpha / 2.0)
  p <- x / n
  den <- 1.0 + z^2 / n
  ctr <- (p + z^2 / (2.0 * n)) / den
  half <- (z / den) * sqrt(p * (1.0 - p) / n + z^2 / (4.0 * n^2))
  c(ctr - half, ctr + half)
}
wil18 <- wilson_ci(18, 25)
cp18 <- unname(stats::binom.test(18, 25)$conf.int)

or_val <- (14.0 * 15.0) / (6.0 * 5.0)
rr_val <- (14.0 / 20.0) / (5.0 / 20.0)
rd_val <- 14.0 / 20.0 - 5.0 / 20.0
w_p1 <- wilson_ci(14, 20); w_p2 <- wilson_ci(5, 20)
p1_v <- 14.0 / 20.0; p2_v <- 5.0 / 20.0
rd_ci_lo <- rd_val - sqrt((p1_v - w_p1[1L])^2 + (w_p2[2L] - p2_v)^2)
rd_ci_hi <- rd_val + sqrt((w_p1[2L] - p1_v)^2 + (p2_v - w_p2[1L])^2)

# Baptista & Pike (1977) exact conditional OR CI
bp_p <- function(a, b, c_, d, theta) {
  r1 <- a + b; r2 <- c_ + d; c1 <- a + c_
  lo <- max(0L, c1 - r2); hi <- min(r1, c1)
  xs <- lo:hi
  log_w <- lchoose(r1, xs) + lchoose(r2, c1 - xs) + xs * log(theta)
  log_w <- log_w - max(log_w)
  probs <- exp(log_w)
  probs <- probs / sum(probs)
  p_obs <- probs[xs == a]
  sum(probs[probs <= p_obs * (1.0 + 1e-12)])
}
bp_lo <- stats::uniroot(function(th) bp_p(14L, 6L, 5L, 15L, th) - 0.05, lower = 0.01, upper = or_val, tol = 1e-12)$root
bp_hi <- stats::uniroot(function(th) bp_p(14L, 6L, 5L, 15L, th) - 0.05, lower = or_val, upper = 500.0, tol = 1e-12)$root

# Cohen's kappa (unweighted & quadratic)
k_mat <- rbind(c(20, 3, 1), c(2, 18, 2), c(0, 3, 16))
N_k <- sum(k_mat)
P_o <- k_mat / N_k
P_e <- outer(rowSums(P_o), colSums(P_o))
kappa_u <- (sum(diag(P_o)) - sum(diag(P_e))) / (1.0 - sum(diag(P_e)))
idx_k <- seq_len(nrow(k_mat))
W_q <- 1.0 - (outer(idx_k, idx_k, "-") / (nrow(k_mat) - 1.0))^2
kappa_q <- (sum(W_q * P_o) - sum(W_q * P_e)) / (1.0 - sum(W_q * P_e))

# Fleiss' kappa
f_mat <- rbind(c(4,0,0), c(3,1,0), c(0,4,0), c(0,1,3), c(0,0,4), c(2,2,0))
n_sub <- nrow(f_mat); n_rat <- rowSums(f_mat)[1L]
p_j <- colSums(f_mat) / (n_sub * n_rat)
P_i <- (rowSums(f_mat^2) - n_rat) / (n_rat * (n_rat - 1.0))
P_bar <- mean(P_i)
P_ebar <- sum(p_j^2)
fleiss_k <- (P_bar - P_ebar) / (1.0 - P_ebar)

# Koopman (1984) score CI for RR (a=14, b=6, c=5, d=15 => n1=20, n2=20)
koopman_chi2 <- function(a, n1, c_, n2, theta) {
  A <- theta * (n1 + n2)
  B <- -(theta * (c_ + n1) + a + n2)
  C <- a + c_
  p2_hat <- (-B - sqrt(max(0.0, B^2 - 4.0 * A * C))) / (2.0 * A)
  p1_hat <- theta * p2_hat
  num <- (a - n1 * p1_hat)^2
  den <- n1 * p1_hat * (1.0 - p1_hat)
  num2 <- (c_ - n2 * p2_hat)^2
  den2 <- n2 * p2_hat * (1.0 - p2_hat)
  num / den + num2 / den2
}
z2_95 <- stats::qchisq(0.95, df = 1L)
koopman_lo <- stats::uniroot(function(th) koopman_chi2(14, 20, 5, 20, th) - z2_95, lower = 0.01, upper = rr_val, tol = 1e-12)$root
koopman_hi <- stats::uniroot(function(th) koopman_chi2(14, 20, 5, 20, th) - z2_95, lower = rr_val, upper = 100.0, tol = 1e-12)$root

cid <- "contingency_fisher_chi2_mcnemar_kappa_ratios_koopman"
cf_cat <- oracle_set_expected(cf_cat, cid, f_2x2, "fisher_2x2")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(c_no_y$statistic), "chi2_no_yates")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(c_no_y$p.value), "chi2_no_yates_p")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(c_yes_y$statistic), "chi2_yates")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(c_yes_y$p.value), "chi2_yates_p")
cf_cat <- oracle_set_expected(cf_cat, cid, f_3x3_mod, "fisher_3x3_mod")
cf_cat <- oracle_set_expected(cf_cat, cid, ca_abs_z, "ca_abs_z")
cf_cat <- oracle_set_expected(cf_cat, cid, ca_chi2, "ca_chi2")
cf_cat <- oracle_set_expected(cf_cat, cid, ca_p, "ca_p")
cf_cat <- oracle_set_expected(cf_cat, cid, mc_chi2, "mcnemar_chi2")
cf_cat <- oracle_set_expected(cf_cat, cid, mc_p, "mcnemar_p")
cf_cat <- oracle_set_expected(cf_cat, cid, wil18[1L], "wilson_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, wil18[2L], "wilson_hi")
cf_cat <- oracle_set_expected(cf_cat, cid, cp18[1L], "cp_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, cp18[2L], "cp_hi")
cf_cat <- oracle_set_expected(cf_cat, cid, or_val, "or")
cf_cat <- oracle_set_expected(cf_cat, cid, rr_val, "rr")
cf_cat <- oracle_set_expected(cf_cat, cid, rd_val, "rd")
cf_cat <- oracle_set_expected(cf_cat, cid, rd_ci_lo, "rd_ci_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, rd_ci_hi, "rd_ci_hi")
cf_cat <- oracle_set_expected(cf_cat, cid, bp_lo, "bp_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, bp_hi, "bp_hi")
cf_cat <- oracle_set_expected(cf_cat, cid, kappa_u, "kappa_u")
cf_cat <- oracle_set_expected(cf_cat, cid, kappa_q, "kappa_q")
cf_cat <- oracle_set_expected(cf_cat, cid, fleiss_k, "fleiss_kappa")
cf_cat <- oracle_set_expected(cf_cat, cid, koopman_lo, "koopman_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, koopman_hi, "koopman_hi")

# Case 4.2: roc_delong_and_hanley_mcneil
delong_struct <- function(ctrl, case_) {
  m <- length(case_); n <- length(ctrl)
  v10 <- vapply(case_, function(x) mean((x > ctrl) + 0.5 * (x == ctrl)), numeric(1L))
  v01 <- vapply(ctrl, function(y) mean((case_ > y) + 0.5 * (case_ == y)), numeric(1L))
  auc <- mean(v10)
  se <- sqrt(stats::var(v10) / m + stats::var(v01) / n)
  list(auc = auc, se = se, v10 = v10, v01 = v01)
}
ctrl_a <- c(1.2, 1.8, 2.1, 2.5, 2.9, 3.3, 3.6, 4.1)
case_a <- c(2.7, 3.4, 3.9, 4.4, 4.8, 5.2, 5.9, 6.3, 6.8, 7.4)
ctrl_b <- c(2.0, 2.5, 2.2, 3.1, 2.8, 3.5, 3.4, 4.3)
case_b <- c(2.5, 3.0, 3.2, 3.8, 4.0, 4.5, 4.9, 5.1, 5.6, 6.0)

dl_a <- delong_struct(ctrl_a, case_a)
dl_b <- delong_struct(ctrl_b, case_b)
z95 <- stats::qnorm(0.975)
dl_ci_lo <- max(0.0, dl_a$auc - z95 * dl_a$se)
dl_ci_hi <- min(1.0, dl_a$auc + z95 * dl_a$se)

# Hanley & McNeil (1982)
na_r <- length(case_a); nn_r <- length(ctrl_a)
q1_hm <- dl_a$auc / (2.0 - dl_a$auc)
q2_hm <- (2.0 * dl_a$auc^2) / (1.0 + dl_a$auc)
hm_se <- sqrt((dl_a$auc * (1.0 - dl_a$auc) + (na_r - 1.0) * (q1_hm - dl_a$auc^2) + (nn_r - 1.0) * (q2_hm - dl_a$auc^2)) / (na_r * nn_r))
hm_ci_lo <- max(0.0, dl_a$auc - z95 * hm_se)

cov_ab <- stats::cov(dl_a$v10, dl_b$v10) / length(case_a) + stats::cov(dl_a$v01, dl_b$v01) / length(ctrl_a)
paired_diff <- dl_a$auc - dl_b$auc
paired_se <- sqrt(dl_a$se^2 + dl_b$se^2 - 2.0 * cov_ab)
paired_z <- paired_diff / paired_se
paired_p <- 2.0 * stats::pnorm(-abs(paired_z))

cid <- "roc_delong_and_hanley_mcneil"
cf_cat <- oracle_set_expected(cf_cat, cid, dl_a$auc, "auc_a")
cf_cat <- oracle_set_expected(cf_cat, cid, dl_a$se, "dl_se")
cf_cat <- oracle_set_expected(cf_cat, cid, dl_ci_lo, "dl_ci_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, dl_ci_hi, "dl_ci_hi")
cf_cat <- oracle_set_expected(cf_cat, cid, hm_se, "hm_se")
cf_cat <- oracle_set_expected(cf_cat, cid, hm_ci_lo, "hm_ci_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, dl_b$auc, "auc_b")
cf_cat <- oracle_set_expected(cf_cat, cid, paired_diff, "paired_diff")
cf_cat <- oracle_set_expected(cf_cat, cid, paired_se, "paired_se")
cf_cat <- oracle_set_expected(cf_cat, cid, paired_z, "paired_z")
cf_cat <- oracle_set_expected(cf_cat, cid, paired_p, "paired_p")

# Case 4.3: survival_km_cox_logrank_gehan_rmst
km_t <- c(2, 4, 6, 6, 8, 10, 12, 15, 18, 20)
km_e <- c(1, 1, 1, 0, 1, 0, 1, 1, 0, 1)
sf_ll <- survival::survfit(survival::Surv(km_t, km_e) ~ 1, conf.type = "log-log")
sf_pl <- survival::survfit(survival::Surv(km_t, km_e) ~ 1, conf.type = "plain")
km_med <- unname(summary(sf_ll)$table["median"])
idx_t2 <- which(sf_ll$time == 2)
idx_t12 <- which(sf_ll$time == 12)

cox_df <- data.frame(
  time = c(4, 4, 7, 9, 9, 12, 15, 18, 20, 22, 25, 28),
  ev = c(1, 1, 0, 1, 1, 1, 0, 1, 1, 0, 1, 1),
  trt = c(1, 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 1),
  age = c(62, 55, 48, 70, 64, 58, 51, 66, 60, 49, 63, 57)
)
cx_bres <- survival::coxph(survival::Surv(time, ev) ~ trt + age, data = cox_df, ties = "breslow")
cx_efrn <- survival::coxph(survival::Surv(time, ev) ~ trt + age, data = cox_df, ties = "efron")
cx_exct <- survival::coxph(survival::Surv(time, ev) ~ trt + age, data = cox_df, ties = "exact")

# Log-rank & Gehan-Breslow-Wilcoxon
lr_df <- data.frame(
  time = c(2, 4, 6, 6, 8, 12, 15, 3, 7, 9, 11, 14, 18, 22),
  ev = c(1, 1, 1, 0, 1, 1, 0, 1, 0, 1, 1, 0, 1, 0),
  arm = factor(c(rep("A", 7), rep("B", 7)))
)
sd_lr <- survival::survdiff(survival::Surv(time, ev) ~ arm, data = lr_df, rho = 0)
lr_chi2 <- unname(sd_lr$chisq)
lr_p <- stats::pchisq(lr_chi2, df = 1L, lower.tail = FALSE)

# Gehan-Breslow-Wilcoxon weighted log-rank (w_j = n_j total at risk at event time t_j)
ev_times_gbw <- sort(unique(lr_df$time[lr_df$ev == 1]))
U_gbw <- 0.0; V_gbw <- 0.0
for (tt in ev_times_gbw) {
  n1 <- sum(lr_df$time[lr_df$arm == "A"] >= tt)
  n2 <- sum(lr_df$time[lr_df$arm == "B"] >= tt)
  d1 <- sum(lr_df$time[lr_df$arm == "A"] == tt & lr_df$ev[lr_df$arm == "A"] == 1)
  d2 <- sum(lr_df$time[lr_df$arm == "B"] == tt & lr_df$ev[lr_df$arm == "B"] == 1)
  n_tot <- n1 + n2; d_tot <- d1 + d2
  if (n_tot > 1L) {
    w <- n_tot
    e1 <- d_tot * n1 / n_tot
    v1 <- (n1 * n2 * d_tot * (n_tot - d_tot)) / (n_tot^2 * (n_tot - 1.0))
    U_gbw <- U_gbw + w * (d1 - e1)
    V_gbw <- V_gbw + w^2 * v1
  }
}
gbw_chi2 <- U_gbw^2 / V_gbw
gbw_p <- stats::pchisq(gbw_chi2, df = 1L, lower.tail = FALSE)

# RMST helper using survival::survfit
calc_rmst <- function(t_vec, e_vec, tau) {
  sf <- survival::survfit(survival::Surv(t_vec, e_vec) ~ 1)
  # Extract event times strictly < tau
  ev_mask <- sf$n.event > 0 & sf$time < tau
  t_ev <- sf$time[ev_mask]
  s_ev <- sf$surv[ev_mask]
  d_ev <- sf$n.event[ev_mask]
  n_ev <- sf$n.risk[ev_mask]
  times_all <- c(0.0, t_ev, tau)
  survs_all <- c(1.0, s_ev)
  rmst <- sum(diff(times_all) * survs_all)
  # Greenwood variance of RMST: sum_{j: t_j < tau} (int_{t_j}^tau S(u) du)^2 * d_j / (n_j * (n_j - d_j))
  var_rmst <- 0.0
  for (j in seq_along(t_ev)) {
    sub_t <- c(t_ev[j:length(t_ev)], tau)
    sub_s <- s_ev[j:length(t_ev)]
    area_j <- sum(diff(sub_t) * sub_s)
    if (n_ev[j] > d_ev[j]) {
      var_rmst <- var_rmst + area_j^2 * d_ev[j] / (n_ev[j] * (n_ev[j] - d_ev[j]))
    }
  }
  se <- sqrt(var_rmst)
  list(rmst = rmst, se = se, lo = rmst - z95 * se, hi = rmst + z95 * se)
}
rmst_ta <- c(1, 2, 2, 3, 4, 5, 6, 8, 10); rmst_ea <- c(1, 1, 1, 0, 1, 1, 0, 1, 0)
rmst_tb <- c(2, 4, 5, 5, 6, 7, 8, 9, 12); rmst_eb <- c(1, 0, 1, 1, 0, 1, 1, 0, 0)

r8_a <- calc_rmst(rmst_ta, rmst_ea, 8.0)
r8_b <- calc_rmst(rmst_tb, rmst_eb, 8.0)
r8_diff <- r8_a$rmst - r8_b$rmst
r8_diff_se <- sqrt(r8_a$se^2 + r8_b$se^2)
r8_diff_p <- 2.0 * stats::pnorm(-abs(r8_diff / r8_diff_se))
r8_ratio <- r8_a$rmst / r8_b$rmst
r8_log_se <- sqrt((r8_a$se / r8_a$rmst)^2 + (r8_b$se / r8_b$rmst)^2)
r8_ratio_lo <- exp(log(r8_ratio) - z95 * r8_log_se)
r8_ratio_hi <- exp(log(r8_ratio) + z95 * r8_log_se)
r8_ratio_p <- 2.0 * stats::pnorm(-abs(log(r8_ratio) / r8_log_se))

r10_a <- calc_rmst(rmst_ta, rmst_ea, 10.0)
r10_b <- calc_rmst(rmst_tb, rmst_eb, 10.0)
r10_diff <- r10_a$rmst - r10_b$rmst
r10_diff_se <- sqrt(r10_a$se^2 + r10_b$se^2)
r10_diff_p <- 2.0 * stats::pnorm(-abs(r10_diff / r10_diff_se))
r10_ratio <- r10_a$rmst / r10_b$rmst
r10_log_se <- sqrt((r10_a$se / r10_a$rmst)^2 + (r10_b$se / r10_b$rmst)^2)
r10_ratio_p <- 2.0 * stats::pnorm(-abs(log(r10_ratio) / r10_log_se))

cid <- "survival_km_cox_logrank_gehan_rmst"
cf_cat <- oracle_set_expected(cf_cat, cid, km_med, "km_median")
cf_cat <- oracle_set_expected(cf_cat, cid, sf_ll$surv[idx_t2], "km_s2")
cf_cat <- oracle_set_expected(cf_cat, cid, sf_ll$surv[idx_t2] * sf_ll$std.err[idx_t2], "km_se2")
cf_cat <- oracle_set_expected(cf_cat, cid, sf_ll$lower[idx_t2], "km_ll_lo2")
cf_cat <- oracle_set_expected(cf_cat, cid, sf_ll$upper[idx_t2], "km_ll_hi2")
cf_cat <- oracle_set_expected(cf_cat, cid, sf_pl$lower[idx_t2], "km_pl_lo2")
cf_cat <- oracle_set_expected(cf_cat, cid, sf_ll$surv[idx_t12], "km_s12")
cf_cat <- oracle_set_expected(cf_cat, cid, sf_ll$surv[idx_t12] * sf_ll$std.err[idx_t12], "km_se12")
cf_cat <- oracle_set_expected(cf_cat, cid, sf_ll$lower[idx_t12], "km_ll_lo12")
cf_cat <- oracle_set_expected(cf_cat, cid, sf_pl$lower[idx_t12], "km_pl_lo12")
cf_cat <- oracle_set_expected(cf_cat, cid, sf_pl$upper[idx_t12], "km_pl_hi12")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(cx_bres$loglik[1L]), "cox_bres_ll0")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(cx_bres$loglik[2L]), "cox_bres_ll")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(stats::coef(cx_bres)), "cox_bres_beta")
cf_cat <- oracle_set_expected(cf_cat, cid, sqrt(diag(stats::vcov(cx_bres))), "cox_bres_se")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(cx_efrn$loglik[1L]), "cox_efrn_ll0")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(cx_efrn$loglik[2L]), "cox_efrn_ll")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(stats::coef(cx_efrn)), "cox_efrn_beta")
cf_cat <- oracle_set_expected(cf_cat, cid, sqrt(diag(stats::vcov(cx_efrn))), "cox_efrn_se")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(cx_exct$loglik[1L]), "cox_exct_ll0")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(cx_exct$loglik[2L]), "cox_exct_ll")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(stats::coef(cx_exct)), "cox_exct_beta")
cf_cat <- oracle_set_expected(cf_cat, cid, sqrt(diag(stats::vcov(cx_exct))), "cox_exct_se")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(summary(cx_exct)$logtest["test"]), "cox_exct_lr")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(summary(cx_exct)$sctest["test"]), "cox_exct_score")
cf_cat <- oracle_set_expected(cf_cat, cid, as.numeric(t(stats::coef(cx_exct)) %*% solve(stats::vcov(cx_exct), stats::coef(cx_exct))), "cox_exct_wald")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(cx_exct$concordance["concordance"]), "cox_cindex")
cf_cat <- oracle_set_expected(cf_cat, cid, lr_chi2, "lr_chi2")
cf_cat <- oracle_set_expected(cf_cat, cid, lr_p, "lr_p")
cf_cat <- oracle_set_expected(cf_cat, cid, gbw_chi2, "gbw_chi2")
cf_cat <- oracle_set_expected(cf_cat, cid, gbw_p, "gbw_p")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_a$rmst, "rmst8_a")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_a$se, "rmst8_a_se")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_a$lo, "rmst8_a_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_a$hi, "rmst8_a_hi")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_b$rmst, "rmst8_b")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_b$se, "rmst8_b_se")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_b$lo, "rmst8_b_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_b$hi, "rmst8_b_hi")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_diff, "rmst8_diff")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_diff_se, "rmst8_diff_se")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_diff - z95 * r8_diff_se, "rmst8_diff_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_diff + z95 * r8_diff_se, "rmst8_diff_hi")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_diff_p, "rmst8_diff_p")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_ratio, "rmst8_ratio")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_ratio_lo, "rmst8_ratio_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_ratio_hi, "rmst8_ratio_hi")
cf_cat <- oracle_set_expected(cf_cat, cid, r8_ratio_p, "rmst8_ratio_p")
cf_cat <- oracle_set_expected(cf_cat, cid, r10_a$rmst, "rmst10_a")
cf_cat <- oracle_set_expected(cf_cat, cid, r10_a$se, "rmst10_a_se")
cf_cat <- oracle_set_expected(cf_cat, cid, r10_b$rmst, "rmst10_b")
cf_cat <- oracle_set_expected(cf_cat, cid, r10_b$se, "rmst10_b_se")
cf_cat <- oracle_set_expected(cf_cat, cid, r10_diff, "rmst10_diff")
cf_cat <- oracle_set_expected(cf_cat, cid, r10_diff_se, "rmst10_diff_se")
cf_cat <- oracle_set_expected(cf_cat, cid, r10_diff_p, "rmst10_diff_p")
cf_cat <- oracle_set_expected(cf_cat, cid, r10_ratio, "rmst10_ratio")
cf_cat <- oracle_set_expected(cf_cat, cid, r10_ratio_p, "rmst10_ratio_p")

# Case 4.4: glm_logistic_poisson_and_nb2
log_df <- data.frame(
  x1 = c(-2.1, -1.7, -1.3, -1.0, -0.8, -0.5, -0.2, 0.0, 0.3, 0.5, 0.7, 1.0, 1.2, 1.5, 1.8, 2.2),
  x2 = c(0.4, 1.2, -0.5, 0.8, -1.1, 0.2, 1.5, -0.3, 0.9, -0.8, 1.1, -0.4, 0.6, 1.3, -0.2, 0.5),
  y = c(0, 0, 0, 0, 0, 1, 0, 1, 0, 1, 1, 1, 1, 1, 1, 1)
)
g_log <- stats::glm(y ~ x1 + x2, data = log_df, family = stats::binomial(), control = stats::glm.control(epsilon = 1e-14, maxit = 100))

pois_df <- data.frame(
  dose = c(0.0, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 3.5, 4.0, 4.5),
  grp = c(0, 0, 1, 0, 1, 0, 1, 0, 1, 1),
  cnt = c(2, 3, 6, 4, 9, 7, 16, 11, 24, 31)
)
g_pois <- stats::glm(cnt ~ dose + grp, data = pois_df, family = stats::poisson(), control = stats::glm.control(epsilon = 1e-14, maxit = 100))

nb_df <- data.frame(
  x1 = c(0.0, 0.2, 0.4, 0.6, 0.8, 1.0, 1.2, 1.4, 1.6, 1.8, 0.1, 0.3, 0.5, 0.7, 0.9, 1.1, 1.3, 1.5, 1.7, 1.9),
  x2 = c(0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0),
  y = c(1, 7, 2, 14, 3, 5, 19, 8, 4, 38, 4, 1, 11, 2, 22, 6, 35, 9, 52, 16)
)
g_nb <- MASS::glm.nb(y ~ x1 + x2, data = nb_df, control = stats::glm.control(epsilon = 1e-14, maxit = 100))
g_nb_pois <- stats::glm(y ~ x1 + x2, data = nb_df, family = stats::poisson(), control = stats::glm.control(epsilon = 1e-14, maxit = 100))
nb_ll <- as.numeric(stats::logLik(g_nb))
nb_ll_p <- as.numeric(stats::logLik(g_nb_pois))
nb_lrt <- 2.0 * (nb_ll - nb_ll_p)
nb_lrt_p <- 0.5 * stats::pchisq(nb_lrt, df = 1L, lower.tail = FALSE)
nb_pchi2 <- sum(stats::residuals(g_nb, type = "pearson")^2)
nb_disp <- nb_pchi2 / g_nb$df.residual
nb_k <- 4.0; nb_n <- nrow(nb_df)
nb_aic <- stats::AIC(g_nb)
nb_aicc <- nb_aic + (2.0 * nb_k * (nb_k + 1.0)) / (nb_n - nb_k - 1.0)
nb_beta <- unname(stats::coef(g_nb))
nb_se <- unname(sqrt(diag(stats::vcov(g_nb))))
nb_prof <- suppressMessages(stats::confint(g_nb))

nb_lim_df <- data.frame(
  x1 = seq(0.0, 5.5, by = 0.5),
  y = c(2, 3, 4, 6, 8, 11, 14, 19, 25, 33, 44, 58)
)
g_nb_lim <- stats::glm(y ~ x1, data = nb_lim_df, family = stats::poisson(), control = stats::glm.control(epsilon = 1e-14, maxit = 100))

cid <- "glm_logistic_poisson_and_nb2"
cf_cat <- oracle_set_expected(cf_cat, cid, unname(stats::coef(g_log)[1L]), "log_b0")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(stats::coef(g_log)[2L]), "log_b1")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(stats::coef(g_log)[3L]), "log_b2")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(sqrt(diag(stats::vcov(g_log)))), "log_se")
cf_cat <- oracle_set_expected(cf_cat, cid, g_log$null.deviance, "log_dev_null")
cf_cat <- oracle_set_expected(cf_cat, cid, g_log$deviance, "log_dev_res")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::AIC(g_log), "log_aic")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(stats::coef(g_pois)), "pois_beta")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(sqrt(diag(stats::vcov(g_pois)))), "pois_se")
cf_cat <- oracle_set_expected(cf_cat, cid, g_pois$null.deviance, "pois_dev_null")
cf_cat <- oracle_set_expected(cf_cat, cid, g_pois$deviance, "pois_dev_res")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::AIC(g_pois), "pois_aic")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::BIC(g_pois), "pois_bic")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(g_nb$theta), "nb_theta")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(g_nb$SE.theta), "nb_se_theta")
cf_cat <- oracle_set_expected(cf_cat, cid, nb_ll, "nb_ll")
cf_cat <- oracle_set_expected(cf_cat, cid, nb_ll_p, "nb_ll_pois")
cf_cat <- oracle_set_expected(cf_cat, cid, g_nb$null.deviance, "nb_dev_null")
cf_cat <- oracle_set_expected(cf_cat, cid, g_nb$deviance, "nb_dev_res")
cf_cat <- oracle_set_expected(cf_cat, cid, nb_pchi2, "nb_pearson_chi2")
cf_cat <- oracle_set_expected(cf_cat, cid, nb_disp, "nb_disp_pearson")
cf_cat <- oracle_set_expected(cf_cat, cid, nb_aic, "nb_aic")
cf_cat <- oracle_set_expected(cf_cat, cid, nb_aicc, "nb_aicc")
cf_cat <- oracle_set_expected(cf_cat, cid, nb_lrt, "nb_lrt")
cf_cat <- oracle_set_expected(cf_cat, cid, nb_lrt_p, "nb_lrt_p")
cf_cat <- oracle_set_expected(cf_cat, cid, nb_beta, "nb_beta")
cf_cat <- oracle_set_expected(cf_cat, cid, nb_se, "nb_se")
cf_cat <- oracle_set_expected(cf_cat, cid, exp(nb_beta), "nb_irr")
cf_cat <- oracle_set_expected(cf_cat, cid, exp(nb_beta - z95 * nb_se), "nb_irr_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, exp(nb_beta + z95 * nb_se), "nb_irr_hi")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(nb_prof[, 1L]), "nb_prof_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(nb_prof[, 2L]), "nb_prof_hi")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(stats::coef(g_nb_lim)), "nb_lim_beta")

# Case 4.5: multivariate_correlations_pca_clustering
v1 <- c(2.5, 0.5, 2.2, 1.9, 3.1, 2.3, 2.0, 1.0, 1.5, 1.1)
v2 <- c(2.4, 0.7, 2.9, 2.2, 3.0, 2.7, 1.6, 1.1, 1.6, 0.9)
v3 <- c(1.1, 0.2, 1.5, 1.0, 1.8, 1.3, 0.9, 0.5, 0.8, 0.4)
ct_p <- stats::cor.test(v1, v2, method = "pearson")
ct_s <- suppressWarnings(stats::cor.test(v1, v2, method = "spearman"))
ct_k <- suppressWarnings(stats::cor.test(v1, v2, method = "kendall"))
pca_m <- cbind(v1, v2, v3)
pr_cov <- stats::prcomp(pca_m, scale. = FALSE)
pr_cor <- stats::prcomp(pca_m, scale. = TRUE)
pts_hc <- rbind(c(0,0), c(0,1), c(3,0), c(5,4), c(5,5))
d_hc <- stats::dist(pts_hc)

cid <- "multivariate_correlations_pca_clustering"
cf_cat <- oracle_set_expected(cf_cat, cid, unname(ct_p$estimate), "pearson_r")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(ct_p$statistic), "pearson_t")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(ct_p$p.value), "pearson_p")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(ct_p$conf.int[1L]), "pearson_ci_lo")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(ct_p$conf.int[2L]), "pearson_ci_hi")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(ct_s$estimate), "spearman_r")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(ct_s$p.value), "spearman_p")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(ct_k$estimate), "kendall_r")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(ct_k$p.value), "kendall_p")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(pr_cov$sdev^2), "pca_cov_eig")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(abs(pr_cov$rotation[, 1L])), "pca_cov_load")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(pr_cor$sdev^2), "pca_cor_eig")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::hclust(d_hc, method = "single")$height, "hc_single")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::hclust(d_hc, method = "complete")$height, "hc_complete")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::hclust(d_hc, method = "average")$height, "hc_average")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::hclust(d_hc, method = "ward.D2")$height, "hc_ward")

# Case 4.6: reml_ar1_aic_bic_balanced_and_unbalanced
y_bal <- c(
  10.4, 12.1, 13.8, 14.5, 8.1, 9.4, 11.7, 13.9, 12.3, 13.9, 14.6, 15.1, 9.2, 11.5, 13.9, 15.8,
  11.0, 12.2, 13.1, 13.4, 7.5, 8.9, 11.2, 13.6, 10.8, 11.7, 12.9, 14.8, 9.7, 11.0, 13.3, 14.1
)
df_bal <- data.frame(
  y = y_bal,
  subj = factor(rep(1:8, each = 4)),
  tp = factor(rep(1:4, times = 8)),
  tp_num = rep(1:4, times = 8)
)
df_unb <- df_bal[-c(2L, 7L, 20L), ]

old_contr <- options(contrasts = c("contr.sum", "contr.poly"))
gls_cs_bal <- nlme::gls(y ~ tp, data = df_bal, correlation = nlme::corCompSymm(form = ~ 1 | subj), method = "REML")
gls_ar_bal <- nlme::gls(y ~ tp, data = df_bal, correlation = nlme::corAR1(form = ~ tp_num | subj), method = "REML")
gls_un_bal <- nlme::gls(y ~ tp, data = df_bal, correlation = nlme::corSymm(form = ~ tp_num | subj), weights = nlme::varIdent(form = ~ 1 | tp), method = "REML")

gls_cs_unb <- nlme::gls(y ~ tp, data = df_unb, correlation = nlme::corCompSymm(form = ~ 1 | subj), method = "REML")
gls_ar_unb <- nlme::gls(y ~ tp, data = df_unb, correlation = nlme::corAR1(form = ~ tp_num | subj), method = "REML")
gls_un_unb <- nlme::gls(y ~ tp, data = df_unb, correlation = nlme::corSymm(form = ~ tp_num | subj), weights = nlme::varIdent(form = ~ 1 | tp), method = "REML")
options(old_contr)

cid <- "reml_ar1_aic_bic_balanced_and_unbalanced"
cf_cat <- oracle_set_expected(cf_cat, cid, gls_ar_bal$sigma^2, "bal_ar1_sigma2")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(stats::coef(gls_ar_bal$modelStruct$corStruct, unconstrained = FALSE)), "bal_ar1_rho")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(stats::anova(gls_ar_bal)[["F-value"]][2L]), "bal_ar1_f")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::AIC(gls_cs_bal), "bal_cs_aic")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::BIC(gls_cs_bal), "bal_cs_bic")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::AIC(gls_ar_bal), "bal_ar1_aic")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::BIC(gls_ar_bal), "bal_ar1_bic")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::AIC(gls_un_bal), "bal_un_aic")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::BIC(gls_un_bal), "bal_un_bic")
cf_cat <- oracle_set_expected(cf_cat, cid, gls_ar_unb$sigma^2, "unb_ar1_sigma2")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(stats::coef(gls_ar_unb$modelStruct$corStruct, unconstrained = FALSE)), "unb_ar1_rho")
cf_cat <- oracle_set_expected(cf_cat, cid, unname(stats::anova(gls_ar_unb)[["F-value"]][2L]), "unb_ar1_f")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::AIC(gls_cs_unb), "unb_cs_aic")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::BIC(gls_cs_unb), "unb_cs_bic")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::AIC(gls_ar_unb), "unb_ar1_aic")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::BIC(gls_ar_unb), "unb_ar1_bic")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::AIC(gls_un_unb), "unb_un_aic")
cf_cat <- oracle_set_expected(cf_cat, cid, stats::BIC(gls_un_unb), "unb_un_bic")

cf_cat$versions <- NULL
cf_cat <- oracle_record_versions(cf_cat, packages = c("MASS", "nlme", "stats", "survival"))
oracle_save_case_file(p_cat, cf_cat)
cat(sprintf("Updated %s (%d cases)\n", p_cat, length(cf_cat$cases)))
