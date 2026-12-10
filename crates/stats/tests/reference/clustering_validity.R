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

# 4. Hand-derived exact fixtures for Dunn (1974), Hubert & Levin (1976) C-index, McClain & Rao (1975),
#    Calinski & Harabasz (1974), and Davies & Bouldin (1979; q = 1 mean distance to centroid, p = 2
#    Euclidean centroid separation). Euclidean distances; values are closed forms, not a re-implementation.
# Fixture C (k = 2, n = 5, unequal sizes): A = {(0,0), (3,0), (0,4)}, B = {(7,0), (7,2)}.
#   Within distances 3, 4, 5 (A) and 2 (B): N_W = 4, S_W = 14.
#   Between distances 7, sqrt(53), 4, 2*sqrt(5), sqrt(65), sqrt(53): N_B = 6.
#   C-index: S_min = 2 + 3 + 4 + 4 = 13, S_max = sqrt(65) + 2*sqrt(53) + 7 => 1 / (2*sqrt(53) + sqrt(65) - 6).
#   McClain-Rao: (14 / 4) / ((11 + 2*sqrt(53) + 2*sqrt(5) + sqrt(65)) / 6).
#   Dunn: min between 4 / max diameter 5.
#   CH: centroids (1, 4/3), (7, 1), grand mean (17/5, 6/5); W = 56/3, B = 130/3 => (130/3) / ((56/3) / 3) = 195/28.
#   DB: s_A = (5 + 2*sqrt(13) + sqrt(73)) / 9, s_B = 1, M_AB = 5*sqrt(13)/3 => (14 + 2*sqrt(13) + sqrt(73)) / (15*sqrt(13)).
# Fixture D (k = 3, n = 9): C0 = {(0,0), (1,0)}, C1 = {(2,0), (2,1), (3,0)}, C2 = unit square {(0,5), (0,6), (1,5), (1,6)}.
#   Within: seven 1s and three sqrt(2)s: N_W = 10, S_W = 7 + 3*sqrt(2).
#   Squared between distances: 1, 2, 4, 4, 5, 9, 17, 20, 25, 25, 26 x4, 29 x3, 34, 36 x2, 37 x3, 40 x2, 45 (N_B = 26).
#   C-index: S_min = 8 + 2*sqrt(2); S_max = sqrt(45) + 2*sqrt(40) + 3*sqrt(37) + 12 + sqrt(34) + sqrt(29).
#   McClain-Rao: ((7 + 3*sqrt(2)) / 10) / (S_B / 26) with
#     S_B = 30 + sqrt(2) + 6*sqrt(5) + 4*sqrt(10) + sqrt(17) + 4*sqrt(26) + 3*sqrt(29) + sqrt(34) + 3*sqrt(37).
#   Dunn: min between 1 / max diameter sqrt(2).
#   CH: W = 23/6, B = 1247/18 (TSS = 658/9) => (B / 2) / (W / 6) = 1247/23.
#   DB: s = (1/2, (sqrt(2) + 2*sqrt(5)) / 9, sqrt(2)/2); M01 = 5*sqrt(5)/6, M02 = 11/2, M12 = sqrt(1082)/6;
#     R01 = (9 + 2*sqrt(2) + 4*sqrt(5)) / (15*sqrt(5)), R02 = (1 + sqrt(2)) / 11, R12 = (11*sqrt(2) + 4*sqrt(5)) / (3*sqrt(1082));
#     DB = (R01 + R01 + R12) / 3 since R01 > R02 and R01 > R12 > R02.
fc_ch <- 195 / 28
fc_db <- (14 + 2 * sqrt(13) + sqrt(73)) / (15 * sqrt(13))
fc_dunn <- 4 / 5
fc_c <- 1 / (2 * sqrt(53) + sqrt(65) - 6)
fc_mr <- 21 / (11 + 2 * sqrt(53) + 2 * sqrt(5) + sqrt(65))
fd_r01 <- (9 + 2 * sqrt(2) + 4 * sqrt(5)) / (15 * sqrt(5))
fd_r02 <- (1 + sqrt(2)) / 11
fd_r12 <- (11 * sqrt(2) + 4 * sqrt(5)) / (3 * sqrt(1082))
stopifnot(fd_r01 > fd_r02, fd_r01 > fd_r12, fd_r12 > fd_r02)
fd_ch <- 1247 / 23
fd_db <- (2 * fd_r01 + fd_r12) / 3
fd_dunn <- sqrt(2) / 2
fd_smax <- sqrt(45) + 2 * sqrt(40) + 3 * sqrt(37) + 12 + sqrt(34) + sqrt(29)
fd_c <- (sqrt(2) - 1) / (fd_smax - 8 - 2 * sqrt(2))
fd_sb <- 30 + sqrt(2) + 6 * sqrt(5) + 4 * sqrt(10) + sqrt(17) + 4 * sqrt(26) + 3 * sqrt(29) + sqrt(34) + 3 * sqrt(37)
fd_mr <- 13 * (7 + 3 * sqrt(2)) / (5 * fd_sb)
exact_assertion <- function(name, value) {
  list(name = name, expected = oracle_encode_value(value), comparator = list(kind = "approx", abs_tol = 1e-12, rel_tol = 1e-12))
}

cf <- list(
  schema_version = 1L,
  generator = "crates/stats/tests/reference/clustering_validity.R",
  versions = .oracle_empty_object(),
  notes = "Independent D1 clustering validity oracles (bundled cluster::silhouette, stats::aov 1-D CH identity, exact-symmetry geometric CH/DB fixtures, and hand-derived exact Dunn, C-index, McClain-Rao, CH, and DB fixtures).",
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
    ),
    list(
      id = "validity_indices_exact_k2_unequal_triangle",
      kind = "exact",
      source = "Hand-derived closed forms from the published definitions: Dunn (1974); Hubert & Levin (1976) C-index; McClain & Rao (1975); Calinski & Harabasz (1974); Davies & Bouldin (1979) with q = 1, p = 2. Fixture C in crates/stats/tests/reference/clustering_validity.R section 4.",
      inputs = .oracle_empty_object(),
      notes = "A = {(0,0),(3,0),(0,4)}, B = {(7,0),(7,2)}. Within 3,4,5,2 (S_W = 14); between 7, sqrt(53), 4, 2 sqrt(5), sqrt(65), sqrt(53). C = 1/(2 sqrt(53) + sqrt(65) - 6); McClain-Rao = 21/(11 + 2 sqrt(53) + 2 sqrt(5) + sqrt(65)); Dunn = 4/5; CH = (130/3)/((56/3)/3) = 195/28; DB = (14 + 2 sqrt(13) + sqrt(73))/(15 sqrt(13)).",
      assertions = list(
        exact_assertion("dunn", fc_dunn),
        exact_assertion("c_index", fc_c),
        exact_assertion("mcclain", fc_mr),
        exact_assertion("calinski_harabasz", fc_ch),
        exact_assertion("davies_bouldin", fc_db)
      )
    ),
    list(
      id = "validity_indices_exact_k3_unequal_lattice",
      kind = "exact",
      source = "Hand-derived closed forms from the published definitions: Dunn (1974); Hubert & Levin (1976) C-index; McClain & Rao (1975); Calinski & Harabasz (1974); Davies & Bouldin (1979) with q = 1, p = 2. Fixture D in crates/stats/tests/reference/clustering_validity.R section 4.",
      inputs = .oracle_empty_object(),
      notes = "C0 = {(0,0),(1,0)}, C1 = {(2,0),(2,1),(3,0)}, C2 = {(0,5),(0,6),(1,5),(1,6)}. S_W = 7 + 3 sqrt(2) over 10 pairs; S_min = 8 + 2 sqrt(2); S_max = sqrt(45) + 2 sqrt(40) + 3 sqrt(37) + 12 + sqrt(34) + sqrt(29); Dunn = 1/sqrt(2); CH = 1247/23 (W = 23/6, B = 1247/18); DB = (2 R01 + R12)/3 with R01 = (9 + 2 sqrt(2) + 4 sqrt(5))/(15 sqrt(5)), R12 = (11 sqrt(2) + 4 sqrt(5))/(3 sqrt(1082)).",
      assertions = list(
        exact_assertion("dunn", fd_dunn),
        exact_assertion("c_index", fd_c),
        exact_assertion("mcclain", fd_mr),
        exact_assertion("calinski_harabasz", fd_ch),
        exact_assertion("davies_bouldin", fd_db)
      )
    )
  )
)

cf <- oracle_record_versions(cf, packages = c("cluster"))
oracle_save_case_file(out_path, cf)
