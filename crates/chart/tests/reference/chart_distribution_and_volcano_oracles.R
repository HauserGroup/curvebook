#!/usr/bin/env Rscript
# Independent Base R 4.6.1 reference oracle generator for chart box-and-whisker,
# violin/raincloud KDE profiles, and histogram density/cumulative/Gaussian overlays.
#
# Updates:
#   - crates/chart/tests/oracles/chart_distribution_and_volcano_oracles.json
#
# Uses bundled base R (`grDevices`, `graphics`, `stats`) only.
#
# Usage:
#   Rscript crates/chart/tests/reference/chart_distribution_and_volcano_oracles.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/chart/tests/oracles/chart_distribution_and_volcano_oracles.json"

source("crates/testkit/reference/oracle_io.R")

cf <- oracle_load_case_file(case_path)
cf$generator <- "crates/chart/tests/reference/chart_distribution_and_volcano_oracles.R"

# 1. Tukey box-and-whisker + Type-6 percentile whiskers
{
  cid <- "boxplot_tukey_and_percentile_whiskers_r"
  inp <- oracle_get_inputs(cf, cid)
  box_x <- oracle_as_num_vec(inp$box_x)
  bp <- grDevices::boxplot.stats(box_x)
  q6 <- unname(stats::quantile(box_x, c(0.25, 0.50, 0.75), type = 6))
  stopifnot(all(bp$stats[2:4] == q6))
  pct <- unname(stats::quantile(box_x, c(0.10, 0.90, 0.05, 0.95, 0.025, 0.975, 0.01, 0.99), type = 6))

  cf <- oracle_set_expected(cf, cid, as.numeric(bp$stats), "tukey_stats")
  cf <- oracle_set_expected(cf, cid, sort(as.numeric(bp$out)), "tukey_outliers")
  cf <- oracle_set_expected(cf, cid, pct[1:2], "p10_90")
  cf <- oracle_set_expected(cf, cid, pct[3:4], "p05_95")
  cf <- oracle_set_expected(cf, cid, pct[5:6], "p025_975")
  cf <- oracle_set_expected(cf, cid, pct[7:8], "p01_99")
}

# 2. Bimodal Gaussian KDE profile (Silverman nrd0 where sd < IQR/1.34)
{
  cid <- "violin_and_raincloud_kde_profile_r_density"
  inp <- oracle_get_inputs(cf, cid)
  set <- oracle_get_settings(cf, cid)
  kde_x <- oracle_as_num_vec(inp$kde_x)
  q6_iqr <- diff(unname(stats::quantile(kde_x, c(0.25, 0.75), type = 6)))
  stopifnot(stats::sd(kde_x) < stats::IQR(kde_x) / 1.34)
  stopifnot(stats::sd(kde_x) < q6_iqr / 1.34)

  d <- stats::density(kde_x, bw = "nrd0", kernel = "gaussian", from = min(kde_x), to = max(kde_x), n = 65L)
  probe_idx <- as.integer(unlist(set$probe_indices_0based, use.names = FALSE)) + 1L
  norm_y <- d$y / max(d$y)

  cf <- oracle_set_expected(cf, cid, as.numeric(d$x[probe_idx]), "probe_y")
  cf <- oracle_set_expected(cf, cid, as.numeric(norm_y[probe_idx]), "probe_norm_density")
}

# 3. Histogram counts, density, cumulative frequencies, and Gaussian overlay
{
  cid <- "histogram_density_cumulative_and_gaussian_overlay_r"
  inp <- oracle_get_inputs(cf, cid)
  x <- oracle_as_num_vec(inp$values)
  brks <- oracle_as_num_vec(inp$breaks)
  h <- graphics::hist(x, breaks = brks, right = FALSE, plot = FALSE)
  h_right <- graphics::hist(x, breaks = brks, right = TRUE, plot = FALSE)
  stopifnot(identical(h$counts, h_right$counts))

  mu <- mean(x)
  s <- stats::sd(x)
  bw <- diff(brks)[[1L]]
  cum_counts <- as.integer(cumsum(h$counts))
  cum_freq <- as.numeric(cum_counts / length(x))

  cf <- oracle_set_expected(cf, cid, as.integer(h$counts), "counts")
  cf <- oracle_set_expected(cf, cid, as.numeric(h$mids), "mids")
  cf <- oracle_set_expected(cf, cid, as.numeric(h$density), "density")
  cf <- oracle_set_expected(cf, cid, cum_counts, "cumulative_counts")
  cf <- oracle_set_expected(cf, cid, cum_freq, "cumulative_frequency")
  cf <- oracle_set_expected(cf, cid, stats::dnorm(h$mids, mean = mu, sd = s), "gaussian_density_at_mids")
  cf <- oracle_set_expected(cf, cid, length(x) * bw * stats::dnorm(h$mids, mean = mu, sd = s), "gaussian_counts_at_mids")
  cf <- oracle_set_expected(cf, cid, stats::pnorm(brks[-1L], mean = mu, sd = s), "gaussian_cdf_at_upper_edges")
}

cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
