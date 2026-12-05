# Independent D1 clustering validity oracle generator (R 4.6.1).
# Uses ONLY bundled R packages (`cluster::silhouette`, `stats::aov`) plus
# exact-symmetry analytical geometric fixtures for Calinski-Harabasz and
# Davies-Bouldin (no external CRAN packages, no white-box p-D formula mirrors).
#
# Run:
#   rig run --rscript -f crates/stats/tests/reference/clustering_validity.R

source("crates/testkit/reference/oracle_io.R")

args <- commandArgs(trailingOnly = TRUE)
out_path <- if (length(args) >= 1) args[1] else "crates/stats/tests/oracles/clustering_validity.json"

# 1. Silhouette via bundled cluster::silhouette (Rousseeuw 1987)
sil_pts <- matrix(c(
  0.2, 0.5,  0.8, 0.1,  1.1, 0.9,  0.4, 1.3,  1.5, 0.4,
  5.2, 4.8,  5.9, 5.5,  4.6, 5.3,  6.1, 4.9,  5.4, 6.0,
  1.0, 6.2,  1.6, 5.8,  0.7, 6.9,  2.0, 6.5,  1.3, 7.1
), ncol = 2, byrow = TRUE)
sil_labels <- c(rep(1L, 5), rep(2L, 5), rep(3L, 5))
sil_obj <- cluster::silhouette(sil_labels, dist(sil_pts))
sil_mean <- mean(sil_obj[, "sil_width"])

# 2. 1-D Calinski-Harabasz = exact one-way ANOVA F-statistic via bundled stats::aov
ch1d_x <- c(1.0, 1.4, 1.8, 2.2, 5.1, 5.6, 6.0, 6.5, 6.9, 10.2, 10.8, 11.4, 12.0)
ch1d_labels <- factor(c(rep(1L, 4), rep(2L, 5), rep(3L, 4)))
ch1d_f <- summary(aov(ch1d_x ~ ch1d_labels))[[1]][1, "F value"]

# 3. Exact-symmetry 2D geometric fixtures (k=2 squares & k=3 equilateral squares)
# Fixture A: 2 squares of half-side 1 centered at (0,0) and (10,0):
#   SS_B = 200, SS_W = 16, n=8, k=2 => CH = (200/1)/(16/6) = 75.0
#   s_0 = s_1 = sqrt(2), d_01 = 10 => DB = 2*sqrt(2)/10 = sqrt(2)/5
# Fixture B: 3 squares of half-side 1 centered at (0,0), (12,0), (6, 6*sqrt(3)):
#   SS_B = 576, SS_W = 24, n=12, k=3 => CH = (576/2)/(24/9) = 108.0
#   s_i = sqrt(2), d_ij = 12 => DB = 2*sqrt(2)/12 = sqrt(2)/6

cf <- list(
  schema_version = 1L,
  generator = "crates/stats/tests/reference/clustering_validity.R",
  versions = .oracle_empty_object(),
  notes = "Independent D1 clustering validity oracles (bundled cluster::silhouette, stats::aov 1-D CH identity, and exact-symmetry geometric CH/DB fixtures).",
  cases = list(
    list(
      id = "silhouette_cluster_pkg_15x2",
      kind = "tool",
      source = "R 4.6.1 cluster::silhouette(labels, dist(pts)) (Rousseeuw 1987)",
      inputs = .oracle_empty_object(),
      assertions = list(
        list(
          name = "mean_silhouette",
          expected = oracle_encode_value(sil_mean),
          comparator = list(kind = "approx", abs_tol = 1e-12, rel_tol = 1e-12)
        )
      )
    ),
    list(
      id = "calinski_harabasz_1d_anova_f_identity",
      kind = "tool",
      source = "R 4.6.1 stats::aov(x ~ factor(labels)) 1-D exact ANOVA F-statistic identity (Calinski & Harabasz 1974)",
      inputs = .oracle_empty_object(),
      assertions = list(
        list(
          name = "calinski_harabasz_1d",
          expected = oracle_encode_value(ch1d_f),
          comparator = list(kind = "approx", abs_tol = 1e-10, rel_tol = 1e-10)
        )
      )
    ),
    list(
      id = "calinski_harabasz_davies_bouldin_exact_symmetry",
      kind = "exact",
      source = "Analytical exact-symmetry 2D geometric fixtures (k=2 squares: CH=75, DB=sqrt(2)/5; k=3 equilateral squares: CH=108, DB=sqrt(2)/6)",
      inputs = .oracle_empty_object(),
      assertions = list(
        list(
          name = "k2_ch",
          expected = oracle_encode_value(75.0),
          comparator = list(kind = "approx", abs_tol = 1e-12, rel_tol = 1e-12)
        ),
        list(
          name = "k2_db",
          expected = oracle_encode_value(sqrt(2.0) / 5.0),
          comparator = list(kind = "approx", abs_tol = 1e-12, rel_tol = 1e-12)
        ),
        list(
          name = "k3_ch",
          expected = oracle_encode_value(108.0),
          comparator = list(kind = "approx", abs_tol = 1e-12, rel_tol = 1e-12)
        ),
        list(
          name = "k3_db",
          expected = oracle_encode_value(sqrt(2.0) / 6.0),
          comparator = list(kind = "approx", abs_tol = 1e-12, rel_tol = 1e-12)
        )
      )
    )
  )
)

cf <- oracle_record_versions(cf, packages = c("cluster"))
oracle_save_case_file(out_path, cf)
