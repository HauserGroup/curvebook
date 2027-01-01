# Independent R 4.6.1 + MASS::rms.curv reference generator and cross-checker for Bates & Watts
# relative curvature measures (`R44.1`, Bates & Watts 1980 JRSS-B 42:1-25; 1988 Ch. 7 §§7.2-7.3).
#
# Uses pinned base R (`stats::nls`, `stats::deriv3`, `stats::qf`) and recommended package `MASS`
# (`MASS::rms.curv`, zero external CRAN dependencies) to:
#   1. Populate `crates/fit/tests/oracles/bates_watts_curvature_r_mass.json` directly from
#      `MASS::rms.curv` on all 5 curved benchmark cases (Puromycin, BOD, 4PL linear EC50,
#      4PL LogEC50, WLS 1/Y^2 one-phase decay).
#   2. Cross-check all 6 cases in `crates/fit/tests/oracles/bates_watts_curvature.json`
#      (including `bw_planar_nonlinear_dsl`, `Y = A^2 + B * X`, verifying `stats::nls` estimates
#      and confirming `MASS::rms.curv` emits `"regression apparently linear"` because the planar
#      expectation surface has rank `[V, H] == p` and exact `c^iota = 0`).
#
# Run from repository root:
#   Rscript crates/fit/tests/reference/bates_watts_curvature.R [case_file_path]

suppressPackageStartupMessages(library(MASS))
source("crates/testkit/reference/oracle_io.R")

args <- commandArgs(trailingOnly = TRUE)
case_path <- if (length(args) >= 1L) args[[1L]] else "crates/fit/tests/oracles/bates_watts_curvature_r_mass.json"
mpmath_path <- "crates/fit/tests/oracles/bates_watts_curvature.json"

cf <- oracle_load_case_file(case_path)
cf_mp <- oracle_load_case_file(mpmath_path)

fit_with_deriv3 <- function(expr_str, pnames, x, y, w, start_vals) {
  sw <- sqrt(w)
  yt <- sw * y
  f_d3 <- stats::deriv3(parse(text = paste0("sw * (", expr_str, ")")), pnames, function(p) NULL)
  args_list <- c(
    stats::setNames(rep(list(quote(expr = )), length(pnames)), pnames),
    list(x = quote(expr = ), sw = quote(expr = ))
  )
  fn <- as.function(c(args_list, list(body(f_d3))))
  call_args <- c(lapply(pnames, as.name), list(quote(x), quote(sw)))
  fml <- stats::as.formula(call("~", quote(yt), as.call(c(list(quote(fn)), call_args))))
  stats::nls(fml, start = start_vals, algorithm = "port", control = stats::nls.control(tol = 1e-10, maxiter = 500L))
}

lookup_assertion <- function(case_file, case_id, name) {
  idx <- oracle_find_case_index(case_file, case_id)
  for (a in case_file$cases[[idx]]$assertions) {
    if (identical(a$name, name)) {
      return(as.numeric(a$expected))
    }
  }
  stop(sprintf("Missing assertion '%s' in case '%s'", name, case_id), call. = FALSE)
}

assert_close <- function(got, want, label, tol = 1e-6) {
  err <- abs(got - want) / max(1.0, abs(want))
  if (!is.finite(err) || err >= tol) {
    stop(sprintf("R MASS cross-check mismatch on %s: got=%.15g want=%.15g rel=%.3e", label, got, want, err), call. = FALSE)
  }
}

specs <- list(
  bw_puromycin_treated = list(
    expr = "Vmax * x / (Km + x)",
    pnames = c("Vmax", "Km"),
    start = list(Vmax = 200.0, Km = 0.05)
  ),
  bw_bod_association = list(
    expr = "b1 * (1 - exp(-b2 * x))",
    pnames = c("b1", "b2"),
    start = list(b1 = 20.0, b2 = 0.5)
  ),
  bw_4pl_linear_ec50 = list(
    expr = "Bottom + (Top - Bottom) * x^HillSlope / (EC50^HillSlope + x^HillSlope)",
    pnames = c("Bottom", "Top", "EC50", "HillSlope"),
    start = list(Bottom = 10.0, Top = 100.0, EC50 = 1.0, HillSlope = 0.45)
  ),
  bw_4pl_log_ec50 = list(
    expr = "Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - x) * HillSlope))",
    pnames = c("Bottom", "Top", "LogEC50", "HillSlope"),
    start = list(Bottom = 10.0, Top = 100.0, LogEC50 = 0.0, HillSlope = 0.45)
  ),
  bw_one_phase_decay_wls = list(
    expr = "(Y0 - Plateau) * exp(-K * x) + Plateau",
    pnames = c("Y0", "Plateau", "K"),
    start = list(Y0 = 110.0, Plateau = 10.0, K = 0.3)
  )
)

for (cid in names(specs)) {
  sp <- specs[[cid]]
  inp <- oracle_get_inputs(cf, cid)
  sett <- oracle_get_settings(cf, cid)
  x <- oracle_as_num_vec(inp$x)
  y <- oracle_as_num_vec(inp$y)
  w <- if (identical(sett$weighting, "RelativeSquare")) 1.0 / (y * y) else rep(1.0, length(y))
  alpha <- as.numeric(sett$alpha)
  p <- length(sp$pnames)
  df <- length(x) - p

  fm <- fit_with_deriv3(sp$expr, sp$pnames, x, y, w, sp$start)
  rc <- MASS::rms.curv(fm)
  coefs <- stats::coef(fm)
  crit <- 1.0 / (2.0 * sqrt(stats::qf(1.0 - alpha, p, df)))

  for (pn in sp$pnames) {
    val <- unname(coefs[[pn]])
    cf <- oracle_set_expected(cf, cid, val, pn)
    assert_close(val, lookup_assertion(cf_mp, cid, pn), paste0(cid, ".", pn))
  }
  cf <- oracle_set_expected(cf, cid, rc$ci, "intrinsic_rms")
  cf <- oracle_set_expected(cf, cid, rc$ct, "parameter_effects_rms")
  cf <- oracle_set_expected(cf, cid, rc$ic, "intrinsic_scaled")
  cf <- oracle_set_expected(cf, cid, rc$pe, "parameter_effects_scaled")
  cf <- oracle_set_expected(cf, cid, crit, "critical_curvature")

  assert_close(rc$ci, lookup_assertion(cf_mp, cid, "intrinsic_rms"), paste0(cid, ".intrinsic_rms"))
  assert_close(rc$ct, lookup_assertion(cf_mp, cid, "parameter_effects_rms"), paste0(cid, ".parameter_effects_rms"))
  assert_close(rc$ic, lookup_assertion(cf_mp, cid, "intrinsic_scaled"), paste0(cid, ".intrinsic_scaled"))
  assert_close(rc$pe, lookup_assertion(cf_mp, cid, "parameter_effects_scaled"), paste0(cid, ".parameter_effects_scaled"))
  assert_close(crit, lookup_assertion(cf_mp, cid, "critical_curvature"), paste0(cid, ".critical_curvature"), tol = 1e-12)

  cat(sprintf(
    "[MASS::rms.curv] %s: ci=%.10g ct=%.10g ic=%.10g pe=%.10g crit=%.10g\n",
    cid, rc$ci, rc$ct, rc$ic, rc$pe, crit
  ))
}

# Cross-check Case 6: planar nonlinear model `Y = A^2 + B * X` (rank([V, H]) == p => exact c^iota = 0).
# MASS::rms.curv signals "regression apparently linear" (and errors on (p+1):rnk when rnk == p),
# confirming the expectation surface is strictly planar in R.
inp_pl <- oracle_get_inputs(cf_mp, "bw_planar_nonlinear_dsl")
sett_pl <- oracle_get_settings(cf_mp, "bw_planar_nonlinear_dsl")
x_pl <- oracle_as_num_vec(inp_pl$x)
y_pl <- oracle_as_num_vec(inp_pl$y)
fm_pl <- fit_with_deriv3("A^2 + B * x", c("A", "B"), x_pl, y_pl, rep(1.0, length(y_pl)), list(A = 2.0, B = 1.5))
coefs_pl <- stats::coef(fm_pl)
assert_close(unname(coefs_pl[["A"]]), lookup_assertion(cf_mp, "bw_planar_nonlinear_dsl", "A"), "bw_planar_nonlinear_dsl.A")
assert_close(unname(coefs_pl[["B"]]), lookup_assertion(cf_mp, "bw_planar_nonlinear_dsl", "B"), "bw_planar_nonlinear_dsl.B")

saw_linear_warning <- FALSE
invisible(tryCatch(
  withCallingHandlers(
    MASS::rms.curv(fm_pl),
    warning = function(w) {
      if (grepl("regression apparently linear", conditionMessage(w), fixed = TRUE)) {
        saw_linear_warning <<- TRUE
      }
      invokeRestart("muffleWarning")
    }
  ),
  error = function(e) NULL
))
if (!saw_linear_warning) {
  stop("Expected MASS::rms.curv to detect planar surface ('regression apparently linear') on bw_planar_nonlinear_dsl", call. = FALSE)
}
# Verify critical guide & exact planar c^iota == 0 from JSON
crit_pl <- 1.0 / (2.0 * sqrt(stats::qf(1.0 - as.numeric(sett_pl$alpha), 2L, length(x_pl) - 2L)))
assert_close(crit_pl, lookup_assertion(cf_mp, "bw_planar_nonlinear_dsl", "critical_curvature"), "bw_planar_nonlinear_dsl.critical_curvature", tol = 1e-12)
if (lookup_assertion(cf_mp, "bw_planar_nonlinear_dsl", "intrinsic_rms") != 0.0) {
  stop("Expected exact 0 intrinsic_rms for planar model in bates_watts_curvature.json", call. = FALSE)
}
cat(sprintf(
  "[R nls + MASS planar check] bw_planar_nonlinear_dsl: A=%.10g B=%.10g (MASS confirmed planar surface: c^iota=0)\n",
  unname(coefs_pl[["A"]]), unname(coefs_pl[["B"]])
))

cf <- oracle_record_versions(cf, packages = c("MASS"))
oracle_save_case_file(case_path, cf)
cat(sprintf("Updated %s (%d MASS::rms.curv cases, all 6 JSON cases cross-checked)\n", case_path, length(cf$cases)))
