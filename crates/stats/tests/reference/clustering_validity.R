# Independent D1 clustering validity oracle generator (R 4.6.1).
# Uses ONLY bundled R packages (`cluster::silhouette`, `stats::aov`, `stats::manova`, `datasets::iris`) plus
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

# 5. Scatter-matrix and distance indices on real data (Fisher's iris, bundled with R's datasets
#    package) from base R only. stats::manova supplies the within (W) and between (B) SSCP
#    matrices, Wilks' Lambda (= det(W) / det(T), so Rubin = 1 / Lambda; Friedman & Rubin 1967) and
#    the Hotelling-Lawley trace (= tr(W^-1 B), Friedman's index); stats::dist and stats::cor supply
#    the point-biserial correlation (Milligan 1981); cluster::silhouette the mean silhouette.
#    Index definitions follow Charrad et al. (2014, J Stat Softw 61(6), section 2).
iris_x <- as.matrix(datasets::iris[, 1:4])
iris_n <- nrow(iris_x)
iris_d <- dist(iris_x)
iris_partitions <- list(
  species_k3 = as.integer(datasets::iris$Species) - 1L,
  setosa_vs_rest_k2 = ifelse(datasets::iris$Species == "setosa", 0L, 1L)
)
iris_indices <- function(labels) {
  k <- length(unique(labels))
  grp <- factor(labels)
  fit <- manova(iris_x ~ grp)
  ss <- summary(fit)$SS
  w_mat <- ss$Residuals
  b_mat <- ss$grp
  wilks <- summary(fit, test = "Wilks")$stats[1, "Wilks"]
  hotelling_lawley <- summary(fit, test = "Hotelling-Lawley")$stats[1, "Hotelling-Lawley"]
  stopifnot(abs(hotelling_lawley - sum(diag(solve(w_mat, b_mat)))) < 1e-9 * hotelling_lawley)
  per_variable_r2 <- vapply(summary.aov(fit), function(t) t["grp", "Sum Sq"] / sum(t[, "Sum Sq"]), numeric(1))
  between <- as.vector(outer(labels, labels, "!=")[lower.tri(diag(iris_n))])
  dv <- as.vector(iris_d)
  list(
    trace_w = sum(diag(w_mat)),
    ball_hall = sum(diag(w_mat)) / k,
    calinski_harabasz = (sum(diag(b_mat)) / (k - 1)) / (sum(diag(w_mat)) / (iris_n - k)),
    rubin = 1 / wilks,
    friedman = hotelling_lawley,
    marriot = k^2 * det(w_mat),
    ratkowsky = sqrt(mean(per_variable_r2)) / sqrt(k),
    ptbiserial = cor(dv, as.numeric(between)),
    mean_within_dist = mean(dv[!between]),
    mean_between_dist = mean(dv[between]),
    silhouette = mean(cluster::silhouette(labels + 1L, iris_d)[, "sil_width"])
  )
}
iris_values <- lapply(iris_partitions, iris_indices)
iris_case <- function(name) {
  vals <- iris_values[[name]]
  list(
    id = paste0("iris_", name, "_base_r"),
    kind = "tool",
    source = "R 4.6.1 stats::manova (SSCP matrices, Wilks, Hotelling-Lawley), summary.aov, base::det, stats::dist, stats::cor, cluster::silhouette on datasets::iris",
    inputs = list(x = unname(lapply(seq_len(iris_n), function(i) unname(iris_x[i, ]))), labels = iris_partitions[[name]]),
    notes = "Rubin = 1 / Wilks' Lambda and Friedman = Hotelling-Lawley trace are read from summary.manova; trace W, Ball-Hall (tr W / k), Calinski-Harabasz, Marriot (k^2 det W) and Ratkowsky-Lance (sqrt(mean_j BGSS_j / TSS_j) / sqrt(k), from the per-variable ANOVA tables) are the Charrad et al. (2014) definitions applied to the manova matrices. Point-biserial is the Pearson correlation between all pairwise distances and the between-cluster indicator, which equals Charrad et al. (2014) equation 10 with the standard deviation taken over N_t.",
    assertions = lapply(names(vals), function(nm) {
      list(name = nm, expected = oracle_encode_value(vals[[nm]]), comparator = list(kind = "approx", abs_tol = 1e-12, rel_tol = 1e-10))
    })
  )
}

# 6. Frey & van Groenewoud (1972) on four well-separated 2-D clusters at x = 0, 4, 16, 50, whose
#    k = 2, 3, 4 k-means partitions are unique ({0,4,16}|{50}, {0,4}|{16}|{50}, singletons;
#    confirmed with stats::kmeans(nstart = 50)). Mean within- and between-cluster distances come
#    from stats::dist; the ratio (s_b(k+1) - s_b(k)) / (s_w(k+1) - s_w(k)) is CurveBook's own
#    formula, so this case is a regression pin that replaces inline literals in the test.
frey_offsets <- rbind(c(0, 0), c(0.2, 0.1), c(-0.1, 0.2), c(0.1, -0.2))
frey_x <- do.call(rbind, lapply(c(0, 4, 16, 50), function(cx) sweep(frey_offsets, 2, c(cx, 0), "+")))
frey_dv <- as.vector(dist(frey_x))
frey_parts <- list(rep(c(0L, 0L, 0L, 1L), each = 4), rep(c(0L, 0L, 1L, 2L), each = 4), rep(0:3, each = 4))
for (k in 2:4) {
  km <- stats::kmeans(frey_x, k, nstart = 50)
  stopifnot(length(unique(paste(km$cluster, frey_parts[[k - 1]]))) == k)
}
frey_means <- lapply(frey_parts, function(g) {
  b <- as.vector(outer(g, g, "!=")[lower.tri(diag(nrow(frey_x)))])
  c(w = mean(frey_dv[!b]), b = mean(frey_dv[b]))
})
frey_value <- function(i) unname((frey_means[[i + 1]]["b"] - frey_means[[i]]["b"]) / (frey_means[[i + 1]]["w"] - frey_means[[i]]["w"]))
frey_k2 <- frey_value(1)
frey_k3 <- frey_value(2)

cf <- list(
  schema_version = 1L,
  generator = "crates/stats/tests/reference/clustering_validity.R",
  versions = .oracle_empty_object(),
  notes = "Independent D1 clustering validity oracles (bundled cluster::silhouette, stats::aov 1-D CH identity, exact-symmetry geometric CH/DB fixtures, hand-derived exact Dunn, C-index, McClain-Rao, CH, and DB fixtures, and base-R stats::manova / stats::cor scatter-matrix and point-biserial indices on datasets::iris).",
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
    ),
    iris_case("species_k3"),
    iris_case("setosa_vs_rest_k2"),
    list(
      id = "frey_four_separated_clusters",
      kind = "regression",
      source = "crates/stats/tests/reference/clustering_validity.R section 6 (stats::dist mean distances on unique k-means partitions; Frey & van Groenewoud 1972 ratio as defined in Charrad et al. 2014)",
      inputs = .oracle_empty_object(),
      notes = "Pins the two Frey values the k-means consensus test previously typed in. The partitions are confirmed by stats::kmeans; the ratio itself follows CurveBook's formula, so this is not independent evidence.",
      assertions = list(
        list(name = "frey_k2", expected = oracle_encode_value(frey_k2), comparator = list(kind = "approx", abs_tol = 1e-9, rel_tol = 1e-9)),
        list(name = "frey_k3", expected = oracle_encode_value(frey_k3), comparator = list(kind = "approx", abs_tol = 1e-9, rel_tol = 1e-9))
      )
    )
  )
)

cf <- oracle_record_versions(cf, packages = c("cluster"))
oracle_save_case_file(out_path, cf)
