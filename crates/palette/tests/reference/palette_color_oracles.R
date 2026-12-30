#!/usr/bin/env Rscript
# Independent Base R 4.6.1 reference oracle generator for `curvebook-palette`
# IEC 61966-2-1 sRGB EOTF relative luminance and WCAG 2.1 contrast ratios.
#
# Updates:
#   - crates/palette/tests/oracles/palette_color_oracles.json
#
# Uses bundled base R (`grDevices`) only.
#
# Usage:
#   Rscript crates/palette/tests/reference/palette_color_oracles.R [path/to/case_file.json]

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/palette/tests/oracles/palette_color_oracles.json"

source("crates/testkit/reference/oracle_io.R")

cf <- oracle_load_case_file(case_path)
cf$generator <- "crates/palette/tests/reference/palette_color_oracles.R"

{
  cid <- "wcag21_srgb_eotf_and_contrast_r_grdevices"
  inp <- oracle_get_inputs(cf, cid)
  grays <- as.integer(unlist(inp$gray_u8, use.names = FALSE))
  g <- grays / 255
  xyz <- grDevices::convertColor(cbind(g, g, g), from = "sRGB", to = "XYZ", to.ref.white = "D65")
  lum <- as.numeric(xyz[, 2L])
  lum_white <- lum[[length(lum)]]
  stopifnot(grays[[length(grays)]] == 255L, abs(lum_white - 1.0) < 1e-15)
  contrast_vs_white <- (lum_white + 0.05) / (lum + 0.05)

  cf <- oracle_set_expected(cf, cid, lum, "relative_luminances")
  cf <- oracle_set_expected(cf, cid, contrast_vs_white, "contrast_vs_white")
}

cf <- oracle_record_versions(cf)
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (R %s)\n", case_path, cf$versions[["R"]]))
