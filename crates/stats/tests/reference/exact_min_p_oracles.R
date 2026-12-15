# Independent D1 oracle generator for exact minimum attainable P values (R 4.6.1).
# Uses ONLY Base R (`base`, `stats`) exact null distributions and `stats::p.adjust`.
#
# Generates:
#   - crates/stats/tests/oracles/exact_min_p.json
#
# Run: Rscript crates/stats/tests/reference/exact_min_p_oracles.R

options(digits = 15)
source("crates/testkit/reference/oracle_io.R")

GEN_REL <- "crates/stats/tests/reference/exact_min_p_oracles.R"
OUT_PATH <- "crates/stats/tests/oracles/exact_min_p.json"

approx_cmp <- function(tol = 1e-12) {
  list(kind = "approx", abs_tol = tol, rel_tol = tol)
}

make_assertion <- function(name, expected, tol = 1e-12) {
  list(name = name, expected = unname(expected), comparator = approx_cmp(tol))
}

make_case <- function(id, source, inputs, assertions) {
  list(
    id = id,
    kind = "tool",
    source = source,
    inputs = inputs,
    assertions = assertions
  )
}

# Independent exact Kruskal-Wallis permutation enumerator over all N! / prod(n_i!) partitions
# of distinct ranks 1..N into k groups of sizes `ns`, returning the smallest attainable exact P.
kw_exact_min_p_r <- function(ns) {
  k <- length(ns)
  N <- sum(ns)
  ranks <- seq_len(N)
  # Observed max H from completely separated contiguous blocks
  max_q <- 0
  offset <- 0L
  for (ni in ns) {
    rs <- sum(ranks[(offset + 1L):(offset + ni)])
    max_q <- max_q + (rs * rs) / ni
    offset <- offset + ni
  }

  total <- 0L
  hits <- 0L
  enumerate <- function(pool, idx, acc_q) {
    if (idx == k) {
      rs <- sum(pool)
      q <- acc_q + (rs * rs) / ns[[k]]
      total <<- total + 1L
      if (q >= max_q - 1e-11) {
        hits <<- hits + 1L
      }
      return(invisible(NULL))
    }
    ni <- ns[[idx]]
    combs <- utils::combn(length(pool), ni, simplify = FALSE)
    for (c_idx in combs) {
      rs <- sum(pool[c_idx])
      enumerate(pool[-c_idx], idx + 1L, acc_q + (rs * rs) / ni)
    }
  }
  enumerate(ranks, 1L, 0)
  hits / total
}

cases <- list(
  make_case(
    "mann_whitney_exact_min_p",
    "R 4.6.1 stats::wilcox.test(..., exact = TRUE) on completely separated samples",
    list(pairs = list(c(3L, 3L), c(3L, 4L), c(4L, 4L), c(2L, 5L), c(1L, 1L), c(5L, 5L))),
    list(
      make_assertion("mw_3_3_two_sided", stats::wilcox.test(1:3, 4:6, exact = TRUE, alternative = "two.sided")$p.value),
      make_assertion("mw_3_3_one_sided", stats::wilcox.test(4:6, 1:3, exact = TRUE, alternative = "greater")$p.value),
      make_assertion("mw_3_4_two_sided", stats::wilcox.test(1:3, 4:7, exact = TRUE, alternative = "two.sided")$p.value),
      make_assertion("mw_3_4_one_sided", stats::wilcox.test(4:7, 1:3, exact = TRUE, alternative = "greater")$p.value),
      make_assertion("mw_4_4_two_sided", stats::wilcox.test(1:4, 5:8, exact = TRUE, alternative = "two.sided")$p.value),
      make_assertion("mw_2_5_two_sided", stats::wilcox.test(1:2, 3:7, exact = TRUE, alternative = "two.sided")$p.value),
      make_assertion("mw_1_1_two_sided", stats::wilcox.test(1, 2, exact = TRUE, alternative = "two.sided")$p.value),
      make_assertion("mw_5_5_two_sided", stats::wilcox.test(1:5, 6:10, exact = TRUE, alternative = "two.sided")$p.value)
    )
  ),
  make_case(
    "wilcoxon_signed_rank_exact_min_p",
    "R 4.6.1 stats::wilcox.test(1:n, exact = TRUE) exact signed-rank null distribution",
    list(ns = c(4L, 5L, 6L, 7L, 8L)),
    list(
      make_assertion("sr_4_two_sided", stats::wilcox.test(1:4, exact = TRUE, alternative = "two.sided")$p.value),
      make_assertion("sr_4_one_sided", stats::wilcox.test(1:4, exact = TRUE, alternative = "greater")$p.value),
      make_assertion("sr_5_two_sided", stats::wilcox.test(1:5, exact = TRUE, alternative = "two.sided")$p.value),
      make_assertion("sr_5_one_sided", stats::wilcox.test(1:5, exact = TRUE, alternative = "greater")$p.value),
      make_assertion("sr_6_two_sided", stats::wilcox.test(1:6, exact = TRUE, alternative = "two.sided")$p.value),
      make_assertion("sr_7_two_sided", stats::wilcox.test(1:7, exact = TRUE, alternative = "two.sided")$p.value),
      make_assertion("sr_8_two_sided", stats::wilcox.test(1:8, exact = TRUE, alternative = "two.sided")$p.value)
    )
  ),
  make_case(
    "sign_test_exact_min_p",
    "R 4.6.1 stats::binom.test(n, n, p = 0.5) exact binomial sign test null distribution",
    list(ns = c(4L, 5L, 6L)),
    list(
      make_assertion("sign_4_two_sided", stats::binom.test(4, 4, p = 0.5, alternative = "two.sided")$p.value),
      make_assertion("sign_4_one_sided", stats::binom.test(4, 4, p = 0.5, alternative = "greater")$p.value),
      make_assertion("sign_5_two_sided", stats::binom.test(5, 5, p = 0.5, alternative = "two.sided")$p.value),
      make_assertion("sign_5_one_sided", stats::binom.test(5, 5, p = 0.5, alternative = "greater")$p.value),
      make_assertion("sign_6_two_sided", stats::binom.test(6, 6, p = 0.5, alternative = "two.sided")$p.value)
    )
  ),
  make_case(
    "two_sample_ks_exact_min_p",
    "R 4.6.1 stats::ks.test(..., exact = TRUE) on completely separated samples",
    list(pairs = list(c(3L, 3L), c(3L, 4L), c(4L, 4L))),
    list(
      make_assertion("ks_3_3", stats::ks.test(1:3, 4:6, exact = TRUE)$p.value),
      make_assertion("ks_3_4", stats::ks.test(1:3, 4:7, exact = TRUE)$p.value),
      make_assertion("ks_4_4", stats::ks.test(1:4, 5:8, exact = TRUE)$p.value)
    )
  ),
  make_case(
    "kruskal_wallis_exact_min_p",
    "R 4.6.1 exact permutation enumeration over all N! / prod(n_i!) partitions",
    list(designs = list(c(2L, 2L, 2L), c(1L, 2L, 3L), c(2L, 2L, 3L), c(3L, 3L, 3L))),
    list(
      make_assertion("kw_2_2_2", kw_exact_min_p_r(c(2L, 2L, 2L))),
      make_assertion("kw_1_2_3", kw_exact_min_p_r(c(1L, 2L, 3L))),
      make_assertion("kw_2_2_3", kw_exact_min_p_r(c(2L, 2L, 3L))),
      make_assertion("kw_3_3_3", kw_exact_min_p_r(c(3L, 3L, 3L)))
    )
  ),
  make_case(
    "spearman_exact_min_p",
    "R 4.6.1 stats::cor.test(1:n, 1:n, method = 'spearman', exact = TRUE)",
    list(ns = c(3L, 4L, 5L, 6L)),
    list(
      make_assertion("spearman_3", stats::cor.test(1:3, 1:3, method = "spearman", exact = TRUE)$p.value),
      make_assertion("spearman_4", stats::cor.test(1:4, 1:4, method = "spearman", exact = TRUE)$p.value),
      make_assertion("spearman_5", stats::cor.test(1:5, 1:5, method = "spearman", exact = TRUE)$p.value),
      make_assertion("spearman_6", stats::cor.test(1:6, 1:6, method = "spearman", exact = TRUE)$p.value)
    )
  ),
  make_case(
    "multiplicity_adjusted_exact_min_p",
    "R 4.6.1 stats::p.adjust applied to exact minimum P value vectors",
    list(mw_4_4_m3 = 3L, spearman_hetero_ns = c(4L, 4L, 5L)),
    list(
      make_assertion("mw_4_4_m3_bonferroni", stats::p.adjust(rep(stats::wilcox.test(1:4, 5:8, exact = TRUE)$p.value, 3L), method = "bonferroni")[[1L]]),
      make_assertion("mw_4_4_m3_holm", stats::p.adjust(rep(stats::wilcox.test(1:4, 5:8, exact = TRUE)$p.value, 3L), method = "holm")[[1L]]),
      make_assertion("mw_4_4_m3_bh", stats::p.adjust(rep(stats::wilcox.test(1:4, 5:8, exact = TRUE)$p.value, 3L), method = "BH")[[1L]]),
      make_assertion("mw_4_4_m3_by", stats::p.adjust(rep(stats::wilcox.test(1:4, 5:8, exact = TRUE)$p.value, 3L), method = "BY")[[1L]]),
      make_assertion(
        "spearman_hetero_bh",
        stats::p.adjust(
          c(
            stats::cor.test(1:4, 1:4, method = "spearman", exact = TRUE)$p.value,
            stats::cor.test(1:4, 1:4, method = "spearman", exact = TRUE)$p.value,
            stats::cor.test(1:5, 1:5, method = "spearman", exact = TRUE)$p.value
          ),
          method = "BH"
        )
      ),
      make_assertion(
        "spearman_hetero_holm",
        stats::p.adjust(
          c(
            stats::cor.test(1:4, 1:4, method = "spearman", exact = TRUE)$p.value,
            stats::cor.test(1:4, 1:4, method = "spearman", exact = TRUE)$p.value,
            stats::cor.test(1:5, 1:5, method = "spearman", exact = TRUE)$p.value
          ),
          method = "holm"
        )
      )
    )
  )
)

cf <- list(
  schema_version = 1L,
  generator = GEN_REL,
  notes = "Exact null-distribution smallest attainable P values for Mann-Whitney, Wilcoxon signed-rank, sign test, two-sample KS, Kruskal-Wallis, Spearman, and multiplicity-adjusted families (Krzywinski & Altman 2014c), generated by Base R 4.6.1.",
  cases = cases
)
cf <- oracle_record_versions(cf, packages = c("stats"))
oracle_save_case_file(OUT_PATH, cf)
cat(sprintf("Generated %s (%d cases)\n", OUT_PATH, length(cf$cases)))
