# Reference oracle generator for extended mixed-effects REML, unstructured/multi-VC
# covariance, KR97/Satterthwaite df, sphericity, split-plot, and nested ANOVA (R28.8).
#
# Uses ONLY bundled Base R (`base`, `stats`) + bundled `nlme` (R 4.6.1) +
# `crates/testkit/reference/oracle_io.R` (zero external CRAN dependencies).
#
# Usage:
#   Rscript crates/stats/tests/reference/mixed_reml_extended.R
#   Rscript crates/stats/tests/reference/mixed_reml_extended.R <target_json_path>

suppressPackageStartupMessages({
  library(stats)
  library(nlme)
})

source("crates/testkit/reference/oracle_io.R")

args <- commandArgs(trailingOnly = TRUE)
env_path <- Sys.getenv("ORACLE_TARGET_PATH", unset = "")
target_path <- if (nzchar(env_path)) {
  env_path
} else if (length(args) >= 1L && nzchar(args[[1L]])) {
  args[[1L]]
} else {
  "crates/stats/tests/oracles/mixed_reml.json"
}

cf <- oracle_load_case_file(target_path)

# ============================================================================
# Shared Helpers: KR97 / Fai-Cornelius (1996) / Multi-VC REML / Unstructured / Sphericity
# ============================================================================

# Build block-indicator matrix G = Z Z^T for a cluster id vector.
cluster_g_mat <- function(cid) {
  outer(cid, cid, "==") * 1.0
}

# Build sum-contrast one-way design matrix (matches sum_contrast_one_way_matrix in Rust).
sum_contrast_one_way <- function(t_ids_0, t_levels) {
  n <- length(t_ids_0)
  X <- matrix(0.0, n, t_levels)
  X[, 1L] <- 1.0
  for (i in seq_len(n)) {
    tp <- t_ids_0[i]
    if (tp == t_levels - 1L) {
      X[i, 2L:t_levels] <- -1.0
    } else {
      X[i, tp + 2L] <- 1.0
    }
  }
  X
}

# Build sum-contrast 2-way design matrix: [1, R (r-1), C (c-1), R:C ((r-1)(c-1))].
sum_contrast_two_way <- function(r_ids_0, c_ids_0, n_r, n_c) {
  n <- length(r_ids_0)
  rm <- matrix(0.0, n, n_r - 1L)
  for (i in seq_len(n)) {
    rv <- r_ids_0[i]
    if (rv == n_r - 1L) rm[i, ] <- -1.0 else rm[i, rv + 1L] <- 1.0
  }
  cm <- matrix(0.0, n, n_c - 1L)
  for (i in seq_len(n)) {
    cv <- c_ids_0[i]
    if (cv == n_c - 1L) cm[i, ] <- -1.0 else cm[i, cv + 1L] <- 1.0
  }
  im <- matrix(0.0, n, (n_r - 1L) * (n_c - 1L))
  col_k <- 1L
  for (ri in seq_len(n_r - 1L)) {
    for (ci in seq_len(n_c - 1L)) {
      im[, col_k] <- rm[, ri] * cm[, ci]
      col_k <- col_k + 1L
    }
  }
  cbind(1.0, rm, cm, im)
}

# Build sum-contrast 3-way design matrix for A (n_a), B (n_b), C (n_c):
# Columns: 1, A, B, C, A:B, A:C, B:C, A:B:C.
sum_contrast_three_way <- function(a0, b0, c0, n_a, n_b, n_c) {
  encode1 <- function(v, nl) {
    m <- matrix(0.0, length(v), nl - 1L)
    for (i in seq_along(v)) {
      if (v[i] == nl - 1L) m[i, ] <- -1.0 else m[i, v[i] + 1L] <- 1.0
    }
    m
  }
  A <- encode1(a0, n_a)
  B <- encode1(b0, n_b)
  C <- encode1(c0, n_c)
  prod2 <- function(M1, M2) {
    out <- matrix(0.0, nrow(M1), ncol(M1) * ncol(M2))
    k <- 1L
    for (i in seq_len(ncol(M1))) {
      for (j in seq_len(ncol(M2))) {
        out[, k] <- M1[, i] * M2[, j]
        k <- k + 1L
      }
    }
    out
  }
  AB <- prod2(A, B)
  AC <- prod2(A, C)
  BC <- prod2(B, C)
  ABC <- prod2(AB, C)
  cbind(1.0, A, B, C, AB, AC, BC, ABC)
}

# Core Kenward & Roger (1997) + Fai & Cornelius (1996) Satterthwaite precomputation
# for any linear covariance structure V(theta) = sum_i theta_i * dV_list[[i]].
kr_fc_precompute <- function(X, y, V, dV_list) {
  p <- ncol(X)
  r <- length(dV_list)
  Vinv <- solve(V)
  XtVinv <- crossprod(X, Vinv)
  Phi <- solve(XtVinv %*% X)
  beta <- as.numeric(Phi %*% (XtVinv %*% y))
  P <- Vinv - crossprod(XtVinv, Phi %*% XtVinv)

  # Exact REML expected information matrix I_E (r x r)
  PdV <- lapply(dV_list, function(D) P %*% D)
  I_E <- matrix(0.0, r, r)
  for (i in seq_len(r)) {
    for (j in i:r) {
      val <- 0.5 * sum(PdV[[i]] * t(PdV[[j]]))
      I_E[i, j] <- val
      I_E[j, i] <- val
    }
  }
  W <- solve(I_E)

  # P_i and Q_ij
  Vinv_dV <- lapply(dV_list, function(D) Vinv %*% D)
  P_list <- vector("list", r)
  for (i in seq_len(r)) {
    P_list[[i]] <- -XtVinv %*% (dV_list[[i]] %*% t(XtVinv))
  }
  Lambda <- matrix(0.0, p, p)
  for (i in seq_len(r)) {
    ViDi_t <- t(Vinv_dV[[i]])
    for (j in seq_len(r)) {
      Q_ij <- crossprod(X, Vinv_dV[[i]] %*% (Vinv_dV[[j]] %*% t(XtVinv)))
      Lambda <- Lambda + W[i, j] * (Q_ij - P_list[[i]] %*% Phi %*% P_list[[j]])
    }
  }
  Phi_A <- Phi + 2.0 * Phi %*% Lambda %*% Phi
  dPhi_list <- lapply(P_list, function(Pi) -Phi %*% Pi %*% Phi)

  list(beta = beta, Phi = Phi, Phi_A = Phi_A, W = W, P_list = P_list, dPhi_list = dPhi_list)
}

# Evaluate KR97 and Fai-Cornelius Satterthwaite F, df, p for a contrast matrix L (l x p).
kr_fc_test <- function(prep, L) {
  if (is.null(dim(L))) L <- matrix(L, nrow = 1L)
  l <- nrow(L)
  r <- length(prep$dPhi_list)
  Lb <- as.numeric(L %*% prep$beta)

  # Satterthwaite / Fai & Cornelius (1996)
  C_sat <- L %*% prep$Phi %*% t(L)
  f_sat <- as.numeric(crossprod(Lb, solve(C_sat, Lb))) / l
  if (l == 1L) {
    v_hat <- C_sat[1L, 1L]
    g_vec <- vapply(seq_len(r), function(i) as.numeric(L %*% prep$dPhi_list[[i]] %*% t(L)), numeric(1L))
    var_v <- as.numeric(crossprod(g_vec, prep$W %*% g_vec))
    nu_sat <- 2.0 * v_hat * v_hat / var_v
  } else {
    eig <- eigen(C_sat, symmetric = TRUE)
    M <- crossprod(eig$vectors, L) # l x p
    E_sum <- 0.0
    for (k in seq_len(l)) {
      mk <- M[k, , drop = FALSE]
      dk <- eig$values[k]
      g_vec <- vapply(seq_len(r), function(i) as.numeric(mk %*% prep$dPhi_list[[i]] %*% t(mk)), numeric(1L))
      var_dk <- as.numeric(crossprod(g_vec, prep$W %*% g_vec))
      nu_k <- 2.0 * dk * dk / var_dk
      E_sum <- E_sum + nu_k / (nu_k - 2.0)
    }
    nu_sat <- 2.0 * E_sum / (E_sum - l)
  }
  p_sat <- stats::pf(f_sat, l, nu_sat, lower.tail = FALSE)

  # Kenward & Roger (1997)
  C_kr <- L %*% prep$Phi_A %*% t(L)
  f_raw_kr <- as.numeric(crossprod(Lb, solve(C_kr, Lb))) / l
  Theta <- crossprod(L, solve(C_sat, L))
  # T_i = Theta %*% Phi %*% P_i %*% Phi = -Theta %*% dPhi_i
  T_list <- lapply(prep$dPhi_list, function(dPhi_i) -Theta %*% dPhi_i)
  tr_T <- vapply(T_list, function(Ti) sum(diag(Ti)), numeric(1L))
  A1 <- as.numeric(crossprod(tr_T, prep$W %*% tr_T))
  A2 <- 0.0
  for (i in seq_len(r)) {
    for (j in seq_len(r)) {
      A2 <- A2 + prep$W[i, j] * sum(T_list[[i]] * t(T_list[[j]]))
    }
  }
  if (l == 1L) {
    nu_kr <- nu_sat
    f_kr <- f_raw_kr
  } else {
    B <- (A1 + 6.0 * A2) / (2.0 * l)
    g <- ((l + 1.0) * A1 - (l + 4.0) * A2) / ((l + 2.0) * A2)
    denom_c <- 3.0 * l + 2.0 * (1.0 - g)
    c1 <- g / denom_c
    c2 <- (l - g) / denom_c
    c3 <- (l + 2.0 - g) / denom_c
    E_star <- 1.0 / (1.0 - A2 / l)
    V_star <- (2.0 / l) * (1.0 + c1 * B) / ((1.0 - c2 * B)^2 * (1.0 - c3 * B))
    rho <- V_star / (2.0 * E_star * E_star)
    nu_kr <- 4.0 + (l + 2.0) / (l * rho - 1.0)
    lam <- nu_kr / (E_star * (nu_kr - 2.0))
    f_kr <- lam * f_raw_kr
  }
  p_kr <- stats::pf(f_kr, l, nu_kr, lower.tail = FALSE)

  list(
    f_sat = f_sat, nu_sat = nu_sat, p_sat = p_sat,
    f_kr = f_kr, nu_kr = nu_kr, p_kr = p_kr,
    se_sat = if (l == 1L) sqrt(C_sat[1L, 1L]) else NA_real_,
    se_kr = if (l == 1L) sqrt(C_kr[1L, 1L]) else NA_real_,
    diff = if (l == 1L) Lb[1L] else NA_real_
  )
}

# Build contrast matrix L selecting columns `col_indices` (1-based) of p columns.
term_contrast_L <- function(p, col_indices) {
  L <- matrix(0.0, length(col_indices), p)
  for (i in seq_along(col_indices)) {
    L[i, col_indices[i]] <- 1.0
  }
  L
}

# Multi-VC REML fit via profiled L-BFGS-B in base R `stats::optim`.
# V = sum_k sigma2_k * G_list[[k]] + sigma2_e * I_n.
fit_multi_vc_reml_r <- function(X, y, G_list) {
  n <- nrow(X)
  p <- ncol(X)
  m <- length(G_list)
  I_n <- diag(n)
  df_r <- n - p

  eval_gamma <- function(gamma) {
    H <- I_n
    for (k in seq_len(m)) {
      if (gamma[k] != 0.0) H <- H + gamma[k] * G_list[[k]]
    }
    R <- tryCatch(chol(H), error = function(e) NULL)
    if (is.null(R)) return(list(neg_ll = 1e30))
    logdet_H <- 2.0 * sum(log(diag(R)))
    WX <- backsolve(R, X, transpose = TRUE)
    wy <- backsolve(R, y, transpose = TRUE)
    XtHinvX <- crossprod(WX)
    RX <- tryCatch(chol(XtHinvX), error = function(e) NULL)
    if (is.null(RX)) return(list(neg_ll = 1e30))
    logdet_X <- 2.0 * sum(log(diag(RX)))
    beta <- backsolve(RX, backsolve(RX, crossprod(WX, wy), transpose = TRUE))
    resid_w <- wy - WX %*% beta
    rss <- sum(resid_w^2)
    s2_e <- rss / df_r
    ll_const <- -0.5 * (logdet_H + logdet_X + df_r * (1.0 + log(s2_e)))
    list(neg_ll = -ll_const, ll_const = ll_const, ll_full = ll_const - 0.5 * df_r * log(2.0 * pi),
         s2_e = s2_e, H = H, R = R, WX = WX, RX = RX, resid_w = resid_w, rss = rss)
  }

  fn <- function(gamma) eval_gamma(gamma)$neg_ll
  gr <- function(gamma) {
    ev <- eval_gamma(gamma)
    if (ev$neg_ll >= 1e29) return(rep(0.0, m))
    Hinv <- chol2inv(ev$R)
    HinvX <- backsolve(ev$R, ev$WX)
    Phi_H <- chol2inv(ev$RX)
    P_H <- Hinv - HinvX %*% Phi_H %*% t(HinvX)
    Py <- backsolve(ev$R, ev$resid_w) # H^{-1}(y - X beta) = P_H y
    g <- numeric(m)
    for (k in seq_len(m)) {
      Gk <- G_list[[k]]
      tr_term <- sum(P_H * Gk)
      quad_term <- as.numeric(crossprod(Py, Gk %*% Py))
      g[k] <- 0.5 * (tr_term - (df_r / ev$rss) * quad_term)
    }
    g
  }

  opt <- stats::optim(
    par = rep(1.0, m), fn = fn, gr = gr, method = "L-BFGS-B",
    lower = rep(0.0, m), upper = rep(1e6, m),
    control = list(factr = 1e1, pgtol = 1e-12, maxit = 500)
  )
  ev <- eval_gamma(opt$par)
  s2_e <- ev$s2_e
  s2_vc <- opt$par * s2_e
  V <- s2_e * ev$H
  dV_list <- c(G_list, list(I_n))
  prep <- kr_fc_precompute(X, y, V, dV_list)
  list(
    s2_vc = s2_vc, s2_e = s2_e,
    ll_const = ev$ll_const, ll_full = ev$ll_full,
    prep = prep
  )
}

# Extract t x t unstructured covariance matrix Sigma from nlme::gls(corSymm + varIdent).
extract_gls_unstructured_sigma <- function(fit, t_levels) {
  sigma0 <- fit$sigma
  var_coefs <- coef(fit$modelStruct$varStruct, unconstrained = FALSE)
  sds <- rep(1.0, t_levels)
  names(sds) <- as.character(seq_len(t_levels))
  for (nm in names(var_coefs)) {
    sds[nm] <- as.numeric(var_coefs[[nm]])
  }
  sds <- sigma0 * as.numeric(sds)

  cor_coefs <- as.numeric(coef(fit$modelStruct$corStruct, unconstrained = FALSE))
  R <- diag(t_levels)
  idx <- 1L
  for (j in seq_len(t_levels - 1L)) {
    for (i in (j + 1L):t_levels) {
      R[i, j] <- cor_coefs[idx]
      R[j, i] <- cor_coefs[idx]
      idx <- idx + 1L
    }
  }
  Sigma <- outer(sds, sds) * R
  list(Sigma = Sigma, Corr = R)
}

# Fit unstructured RM REML via nlme::gls + KR97/FC96.
# c_ids_0: 0-based subject/cluster ids; t_ids_0: 0-based timepoint ids (0..t_levels-1).
fit_unstructured_gls_kr <- function(X, y, c_ids_0, t_ids_0, t_levels) {
  n <- length(y)
  p <- ncol(X)
  # Order by (c_id, t_id) for clean gls corSymm indexing
  ord <- order(c_ids_0, t_ids_0)
  X <- X[ord, , drop = FALSE]
  y <- y[ord]
  c_ids_0 <- c_ids_0[ord]
  t_ids_0 <- t_ids_0[ord]

  df <- data.frame(
    y = y,
    subj = factor(c_ids_0),
    t_idx = t_ids_0 + 1L,
    time_f = factor(t_ids_0 + 1L, levels = seq_len(t_levels))
  )
  for (k in seq_len(p)) df[[paste0("x", k)]] <- X[, k]
  form_str <- paste0("y ~ 0 + ", paste0("x", seq_len(p), collapse = " + "))

  fit <- nlme::gls(
    stats::as.formula(form_str),
    data = df,
    correlation = nlme::corSymm(form = ~ t_idx | subj),
    weights = nlme::varIdent(form = ~ 1 | time_f),
    method = "REML",
    control = nlme::glsControl(opt = "optim", msTol = 1e-12, msMaxIter = 500, maxIter = 500, tolerance = 1e-10)
  )
  ext <- extract_gls_unstructured_sigma(fit, t_levels)
  Sigma <- ext$Sigma
  Corr <- ext$Corr
  ll_full <- as.numeric(logLik(fit))
  ll_const <- ll_full + 0.5 * (n - p) * log(2.0 * pi)

  # Build block-diagonal V and derivative matrices dV / dSigma_{a,b} (1 <= a <= b <= t_levels)
  V <- matrix(0.0, n, n)
  n_theta <- t_levels * (t_levels + 1L) / 2L
  dV_list <- replicate(n_theta, matrix(0.0, n, n), simplify = FALSE)

  # Map (a, b) with 1 <= a <= b <= t_levels to 1..n_theta
  pair_idx <- matrix(0L, t_levels, t_levels)
  k <- 1L
  for (a in seq_len(t_levels)) {
    for (b in a:t_levels) {
      pair_idx[a, b] <- k
      pair_idx[b, a] <- k
      k <- k + 1L
    }
  }
  for (c_val in unique(c_ids_0)) {
    rows <- which(c_ids_0 == c_val)
    ts <- t_ids_0[rows] + 1L
    V[rows, rows] <- Sigma[ts, ts, drop = FALSE]
    for (ii in seq_along(rows)) {
      for (jj in seq_along(rows)) {
        kk <- pair_idx[ts[ii], ts[jj]]
        dV_list[[kk]][rows[ii], rows[jj]] <- 1.0
      }
    }
  }
  prep <- kr_fc_precompute(X, y, V, dV_list)
  list(Sigma = Sigma, Corr = Corr, ll_const = ll_const, ll_full = ll_full, prep = prep)
}

# Orthonormal Helmert contrast matrix (k x (k-1), columns orthonormal, sum to 0).
orthonormal_helmert <- function(k) {
  H <- stats::contr.helmert(k)
  for (j in seq_len(ncol(H))) {
    H[, j] <- H[, j] / sqrt(sum(H[, j]^2))
  }
  H
}

# Sphericity diagnostics from residual SSCP matrix E (q x q) with error df = df_e.
# Uses Huynh-Feldt (1976) / Lecoutre (1991): eps_HF = ((df_e + 1)*q*eps_GG - 2) / (q*(df_e - q*eps_GG)).
sphericity_from_sscp <- function(E, df_e) {
  q <- nrow(E)
  S <- E / df_e
  tr_S <- sum(diag(S))
  tr_S2 <- sum(S * S)
  det_S <- det(S)
  W <- det_S / ((tr_S / q)^q)
  fc <- 1.0 - (2.0 * q^2 + q + 2.0) / (6.0 * q * df_e)
  chi2 <- -df_e * fc * log(W)
  df_chi <- q * (q + 1L) / 2L - 1L
  p_mauchly <- stats::pchisq(chi2, df = df_chi, lower.tail = FALSE)
  gg_eps <- max(1.0 / q, min(1.0, (tr_S^2) / (q * tr_S2)))
  hf_eps <- max(1.0 / q, min(1.0, ((df_e + 1.0) * q * gg_eps - 2.0) / (q * (df_e - q * gg_eps))))
  list(w = W, chi2 = chi2, p = p_mauchly, gg = gg_eps, hf = hf_eps)
}

# ============================================================================
# Case 1: unstructured_rm_balanced_c10_t4
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "unstructured_rm_balanced_c10_t4")
  mat <- oracle_as_num_matrix(inp$rows)
  ns <- nrow(mat)
  nt <- ncol(mat)
  c_ids <- rep(0:(ns - 1L), each = nt)
  t_ids <- rep(0:(nt - 1L), times = ns)
  y <- as.numeric(t(mat))
  X <- sum_contrast_one_way(t_ids, nt)
  fit <- fit_unstructured_gls_kr(X, y, c_ids, t_ids, nt)
  res <- kr_fc_test(fit$prep, term_contrast_L(nt, 2L:nt))

  cf <- oracle_set_expected(cf, "unstructured_rm_balanced_c10_t4", fit$ll_const, "reml_log_lik")
  cf <- oracle_set_expected(cf, "unstructured_rm_balanced_c10_t4", res$f_kr, "f_kr")
  cf <- oracle_set_expected(cf, "unstructured_rm_balanced_c10_t4", res$nu_sat, "nu_sat")
  cf <- oracle_set_expected(cf, "unstructured_rm_balanced_c10_t4", res$nu_kr, "nu_kr")
  cf <- oracle_set_expected(cf, "unstructured_rm_balanced_c10_t4", res$p_kr, "p_value")
  cf <- oracle_set_expected(cf, "unstructured_rm_balanced_c10_t4", fit$Sigma, "covariance_matrix")
}

# ============================================================================
# Case 2: unstructured_rm_missing_c12_t4
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "unstructured_rm_missing_c12_t4")
  grid <- inp$grid
  c_ids <- integer(0); t_ids <- integer(0); y <- numeric(0)
  for (s in seq_along(grid)) {
    for (t in seq_along(grid[[s]])) {
      v <- grid[[s]][[t]]
      if (!is.null(v)) {
        c_ids <- c(c_ids, s - 1L)
        t_ids <- c(t_ids, t - 1L)
        y <- c(y, as.numeric(v))
      }
    }
  }
  X <- sum_contrast_one_way(t_ids, 4L)
  fit <- fit_unstructured_gls_kr(X, y, c_ids, t_ids, 4L)
  res <- kr_fc_test(fit$prep, term_contrast_L(4L, 2L:4L))

  cf <- oracle_set_expected(cf, "unstructured_rm_missing_c12_t4", fit$ll_const, "reml_log_lik")
  cf <- oracle_set_expected(cf, "unstructured_rm_missing_c12_t4", res$f_kr, "f_kr")
  cf <- oracle_set_expected(cf, "unstructured_rm_missing_c12_t4", res$nu_sat, "nu_sat")
  cf <- oracle_set_expected(cf, "unstructured_rm_missing_c12_t4", res$nu_kr, "nu_kr")
  cf <- oracle_set_expected(cf, "unstructured_rm_missing_c12_t4", res$p_kr, "p_value")
  cf <- oracle_set_expected(cf, "unstructured_rm_missing_c12_t4", fit$Sigma, "covariance_matrix")
  cf <- oracle_set_expected(cf, "unstructured_rm_missing_c12_t4", fit$Corr, "correlation_matrix")
}

# ============================================================================
# Case 3: unstructured_rm_split_plot_2x4
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "unstructured_rm_split_plot_2x4")
  grid <- inp$grid
  c_ids <- integer(0); r_ids <- integer(0); t_ids <- integer(0); y <- numeric(0)
  for (s in seq_along(grid)) {
    for (r in seq_along(grid[[s]])) {
      for (t in seq_along(grid[[s]][[r]])) {
        v <- grid[[s]][[r]][[t]]
        if (!is.null(v)) {
          # ColumnFactorMatched: distinct subject per (r, s)
          c_ids <- c(c_ids, (r - 1L) * length(grid) + (s - 1L))
          r_ids <- c(r_ids, r - 1L)
          t_ids <- c(t_ids, t - 1L)
          y <- c(y, as.numeric(v))
        }
      }
    }
  }
  X <- sum_contrast_two_way(r_ids, t_ids, 2L, 4L)
  fit <- fit_unstructured_gls_kr(X, y, c_ids, t_ids, 4L)
  t_grp <- kr_fc_test(fit$prep, term_contrast_L(8L, 2L))
  t_tp  <- kr_fc_test(fit$prep, term_contrast_L(8L, 3L:5L))
  t_int <- kr_fc_test(fit$prep, term_contrast_L(8L, 6L:8L))

  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", fit$ll_const, "reml_log_lik")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", t_grp$f_kr, "group_f")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", t_grp$nu_sat, "group_sat_df")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", t_grp$nu_kr, "group_kr_df")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", t_grp$p_kr, "group_p")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", t_tp$f_kr, "timepoint_f")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", t_tp$nu_sat, "timepoint_sat_df")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", t_tp$nu_kr, "timepoint_kr_df")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", t_tp$p_kr, "timepoint_p")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", t_int$f_kr, "interaction_f")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", t_int$nu_kr, "interaction_kr_df")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", t_int$p_kr, "interaction_p")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", fit$Sigma[1L, 1L], "sigma_0_0")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", fit$Sigma[3L, 4L], "sigma_2_3")
  cf <- oracle_set_expected(cf, "unstructured_rm_split_plot_2x4", fit$Sigma[4L, 4L], "sigma_3_3")
}

# ============================================================================
# Case 4: unstructured_rm_both_matched_2x3
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "unstructured_rm_both_matched_2x3")
  grid <- inp$grid
  c_ids <- integer(0); r_ids <- integer(0); col_ids <- integer(0); t_ids <- integer(0); y <- numeric(0)
  for (s in seq_along(grid)) {
    for (r in seq_along(grid[[s]])) {
      for (cc in seq_along(grid[[s]][[r]])) {
        v <- grid[[s]][[r]][[cc]]
        if (!is.null(v)) {
          c_ids <- c(c_ids, s - 1L)
          r_ids <- c(r_ids, r - 1L)
          col_ids <- c(col_ids, cc - 1L)
          t_ids <- c(t_ids, (r - 1L) * 3L + (cc - 1L))
          y <- c(y, as.numeric(v))
        }
      }
    }
  }
  X <- sum_contrast_two_way(r_ids, col_ids, 2L, 3L)
  fit <- fit_unstructured_gls_kr(X, y, c_ids, t_ids, 6L)
  t_drug <- kr_fc_test(fit$prep, term_contrast_L(6L, 2L))
  t_dose <- kr_fc_test(fit$prep, term_contrast_L(6L, 3L:4L))
  t_int  <- kr_fc_test(fit$prep, term_contrast_L(6L, 5L:6L))

  cf <- oracle_set_expected(cf, "unstructured_rm_both_matched_2x3", fit$ll_const, "reml_log_lik")
  cf <- oracle_set_expected(cf, "unstructured_rm_both_matched_2x3", t_drug$f_kr, "drug_f")
  cf <- oracle_set_expected(cf, "unstructured_rm_both_matched_2x3", t_drug$nu_kr, "drug_kr_df")
  cf <- oracle_set_expected(cf, "unstructured_rm_both_matched_2x3", t_dose$f_kr, "dose_f")
  cf <- oracle_set_expected(cf, "unstructured_rm_both_matched_2x3", t_dose$nu_kr, "dose_kr_df")
  cf <- oracle_set_expected(cf, "unstructured_rm_both_matched_2x3", t_int$f_kr, "interaction_f")
  cf <- oracle_set_expected(cf, "unstructured_rm_both_matched_2x3", t_int$nu_kr, "interaction_kr_df")
  cf <- oracle_set_expected(cf, "unstructured_rm_both_matched_2x3", fit$Sigma[1L, 1L], "sigma_0_0")
  cf <- oracle_set_expected(cf, "unstructured_rm_both_matched_2x3", fit$Sigma[3L, 3L], "sigma_2_2")
  cf <- oracle_set_expected(cf, "unstructured_rm_both_matched_2x3", fit$Sigma[6L, 6L], "sigma_5_5")
}

# ============================================================================
# Case 5: unstructured_rm_more_tp_than_complete_subjects
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "unstructured_rm_more_tp_than_complete_subjects")
  c_ids <- as.integer(oracle_as_num_vec(inp$c_ids))
  t_ids <- as.integer(oracle_as_num_vec(inp$t_ids))
  y <- oracle_as_num_vec(inp$y)
  X <- sum_contrast_one_way(t_ids, 5L)
  fit <- fit_unstructured_gls_kr(X, y, c_ids, t_ids, 5L)
  res <- kr_fc_test(fit$prep, term_contrast_L(5L, 2L:5L))

  cf <- oracle_set_expected(cf, "unstructured_rm_more_tp_than_complete_subjects", fit$ll_const, "reml_log_lik")
  cf <- oracle_set_expected(cf, "unstructured_rm_more_tp_than_complete_subjects", res$f_kr, "f_kr")
  cf <- oracle_set_expected(cf, "unstructured_rm_more_tp_than_complete_subjects", res$nu_sat, "nu_sat")
  cf <- oracle_set_expected(cf, "unstructured_rm_more_tp_than_complete_subjects", res$nu_kr, "nu_kr")
  cf <- oracle_set_expected(cf, "unstructured_rm_more_tp_than_complete_subjects", res$p_kr, "p_value")
  cf <- oracle_set_expected(cf, "unstructured_rm_more_tp_than_complete_subjects", fit$Sigma[1L, 1L], "sigma_0_0")
  cf <- oracle_set_expected(cf, "unstructured_rm_more_tp_than_complete_subjects", fit$Sigma[4L, 4L], "sigma_3_3")
  cf <- oracle_set_expected(cf, "unstructured_rm_more_tp_than_complete_subjects", fit$Sigma[5L, 5L], "sigma_4_4")
}

# ============================================================================
# Case 6: reml_1ri_unbalanced_kr_sat
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "reml_1ri_unbalanced_kr_sat")
  c_id <- as.integer(oracle_as_num_vec(inp$c_id))
  grp <- as.integer(oracle_as_num_vec(inp$grp))
  x_cov <- oracle_as_num_vec(inp$x_cov)
  y <- oracle_as_num_vec(inp$y)
  df <- data.frame(y = y, grp = factor(grp), x_cov = x_cov, cid = factor(c_id))
  fit <- nlme::lme(y ~ grp + x_cov, random = ~1 | cid, data = df, method = "REML",
                   contrasts = list(grp = contr.sum),
                   control = nlme::lmeControl(msTol = 1e-12, msMaxIter = 500, maxIter = 500))
  s2_u <- as.numeric(nlme::getVarCov(fit)[1L, 1L])
  s2_e <- fit$sigma^2
  X <- cbind(sum_contrast_one_way(grp, 3L), x_cov)
  G <- cluster_g_mat(c_id)
  I_n <- diag(length(y))
  prep <- kr_fc_precompute(X, y, s2_u * G + s2_e * I_n, list(G, I_n))
  t_grp <- kr_fc_test(prep, term_contrast_L(4L, 2L:3L))
  t_cov <- kr_fc_test(prep, term_contrast_L(4L, 4L))

  cf <- oracle_set_expected(cf, "reml_1ri_unbalanced_kr_sat", s2_u, "sigma2_random")
  cf <- oracle_set_expected(cf, "reml_1ri_unbalanced_kr_sat", s2_e, "sigma2_error")
  cf <- oracle_set_expected(cf, "reml_1ri_unbalanced_kr_sat", t_grp$f_kr, "grp_f_kr")
  cf <- oracle_set_expected(cf, "reml_1ri_unbalanced_kr_sat", t_grp$nu_sat, "grp_nu_sat")
  cf <- oracle_set_expected(cf, "reml_1ri_unbalanced_kr_sat", t_grp$nu_kr, "grp_nu_kr")
  cf <- oracle_set_expected(cf, "reml_1ri_unbalanced_kr_sat", t_grp$p_kr, "grp_p_kr")
  cf <- oracle_set_expected(cf, "reml_1ri_unbalanced_kr_sat", t_cov$f_kr, "xcov_f_kr")
  cf <- oracle_set_expected(cf, "reml_1ri_unbalanced_kr_sat", t_cov$nu_sat, "xcov_nu_sat")
  cf <- oracle_set_expected(cf, "reml_1ri_unbalanced_kr_sat", t_cov$nu_kr, "xcov_nu_kr")
  cf <- oracle_set_expected(cf, "reml_1ri_unbalanced_kr_sat", t_cov$p_kr, "xcov_p_kr")
}

# ============================================================================
# Case 7: reml_1ri_boundary_tau_zero
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "reml_1ri_boundary_tau_zero")
  c_id <- as.integer(oracle_as_num_vec(inp$c_id))
  x_b <- oracle_as_num_vec(inp$x_b)
  # Deterministic response from anova_reml.rs (r35_1a)
  pat <- c(0.5, -0.5, -0.5, 0.5)
  y_b <- 10.0 + 2.0 * x_b + pat[((seq_along(x_b) - 1L) %% 4L) + 1L]
  y_b[1L:4L] <- y_b[1L:4L] + c(0.05, -0.05, 0.05, -0.05)
  X <- cbind(1.0, x_b)
  fit <- fit_multi_vc_reml_r(X, y_b, list(cluster_g_mat(c_id)))
  res <- kr_fc_test(fit$prep, term_contrast_L(2L, 2L))

  cf <- oracle_set_expected(cf, "reml_1ri_boundary_tau_zero", fit$s2_e, "sigma2_error")
  cf <- oracle_set_expected(cf, "reml_1ri_boundary_tau_zero", res$f_kr, "f_kr")
  cf <- oracle_set_expected(cf, "reml_1ri_boundary_tau_zero", res$nu_sat, "nu_sat")
  cf <- oracle_set_expected(cf, "reml_1ri_boundary_tau_zero", res$nu_kr, "nu_kr")
}

# ============================================================================
# Case 8: rm_two_way_reml_4_stratum_missing
# ============================================================================
rm_missing_rows_cache <- NULL
{
  inp <- oracle_get_inputs(cf, "rm_two_way_reml_4_stratum_missing")
  rows <- inp$rows
  rm_missing_rows_cache <- rows
  s_id <- vapply(rows, function(r) as.integer(r[[1L]]), integer(1L))
  c_id <- vapply(rows, function(r) as.integer(r[[2L]]), integer(1L))
  r_id <- vapply(rows, function(r) as.integer(r[[3L]]), integer(1L))
  y <- vapply(rows, function(r) as.numeric(r[[4L]]), numeric(1L))
  X <- sum_contrast_two_way(r_id, c_id, 3L, 2L)
  G_s  <- cluster_g_mat(s_id)
  G_sr <- cluster_g_mat(s_id * 3L + r_id)
  G_sc <- cluster_g_mat(s_id * 2L + c_id)
  fit <- fit_multi_vc_reml_r(X, y, list(G_s, G_sr, G_sc))
  t_tp  <- kr_fc_test(fit$prep, term_contrast_L(6L, 2L:3L))
  t_trt <- kr_fc_test(fit$prep, term_contrast_L(6L, 4L))
  t_int <- kr_fc_test(fit$prep, term_contrast_L(6L, 5L:6L))

  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", fit$s2_vc[1L], "sigma2_subject")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", fit$s2_vc[2L], "sigma2_subject_timepoint")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", fit$s2_vc[3L], "sigma2_subject_treatment")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", fit$s2_e, "sigma2_residual")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", fit$ll_const, "reml_log_lik")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", t_tp$f_kr, "timepoint_f")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", t_tp$nu_sat, "timepoint_sat_df")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", t_tp$nu_kr, "timepoint_kr_df")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", t_tp$p_kr, "timepoint_p")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", t_trt$f_kr, "treatment_f")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", t_trt$nu_sat, "treatment_sat_df")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", t_trt$nu_kr, "treatment_kr_df")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", t_trt$p_kr, "treatment_p")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", t_int$f_kr, "interaction_f")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", t_int$nu_sat, "interaction_sat_df")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", t_int$nu_kr, "interaction_kr_df")
  cf <- oracle_set_expected(cf, "rm_two_way_reml_4_stratum_missing", t_int$p_kr, "interaction_p")
}

# ============================================================================
# Case 9: multi_vc_reml_4_stratum_boundary
# ============================================================================
{
  s_eff <- c(-2.1, 1.8, -0.5, 2.4, -1.7, 0.9, -0.2, -0.6)
  sc_eff <- matrix(c(0.4, -0.4, -0.3, 0.3, 0.5, -0.5, -0.2, 0.2,
                     0.1, -0.1, -0.4, 0.4, 0.2, -0.2, -0.3, 0.3), ncol = 2L, byrow = TRUE)
  row_eff <- c(0.0, 2.5, 5.0)
  col_eff <- c(0.0, 3.0)
  rows <- rm_missing_rows_cache
  n <- length(rows)
  s_id <- vapply(rows, function(r) as.integer(r[[1L]]), integer(1L))
  c_id <- vapply(rows, function(r) as.integer(r[[2L]]), integer(1L))
  r_id <- vapply(rows, function(r) as.integer(r[[3L]]), integer(1L))
  y_bnd <- numeric(n)
  for (idx in seq_len(n)) {
    s <- s_id[idx]; col <- c_id[idx]; row <- r_id[idx]
    y_bnd[idx] <- 10.0 + s_eff[s + 1L] + row_eff[row + 1L] + col_eff[col + 1L] +
      sc_eff[s + 1L, col + 1L] + 0.4 * row * col + 0.25 * sin(idx * 1.7)
  }
  X <- sum_contrast_two_way(r_id, c_id, 3L, 2L)
  G_s  <- cluster_g_mat(s_id)
  G_sr <- cluster_g_mat(s_id * 3L + r_id)
  G_sc <- cluster_g_mat(s_id * 2L + c_id)
  fit <- fit_multi_vc_reml_r(X, y_bnd, list(G_s, G_sr, G_sc))
  t_row <- kr_fc_test(fit$prep, term_contrast_L(6L, 2L:3L))
  t_col <- kr_fc_test(fit$prep, term_contrast_L(6L, 4L))

  cf <- oracle_set_expected(cf, "multi_vc_reml_4_stratum_boundary", fit$s2_e, "sigma2_error")
  cf <- oracle_set_expected(cf, "multi_vc_reml_4_stratum_boundary", fit$s2_vc[1L], "sigma2_s")
  cf <- oracle_set_expected(cf, "multi_vc_reml_4_stratum_boundary", fit$s2_vc[3L], "sigma2_sc")
  cf <- oracle_set_expected(cf, "multi_vc_reml_4_stratum_boundary", t_row$f_kr, "row_f")
  cf <- oracle_set_expected(cf, "multi_vc_reml_4_stratum_boundary", t_row$nu_sat, "row_sat_df")
  cf <- oracle_set_expected(cf, "multi_vc_reml_4_stratum_boundary", t_row$nu_kr, "row_kr_df")
  cf <- oracle_set_expected(cf, "multi_vc_reml_4_stratum_boundary", t_col$f_kr, "col_f")
  cf <- oracle_set_expected(cf, "multi_vc_reml_4_stratum_boundary", t_col$nu_kr, "col_kr_df")
}

# Helper for nested 1-way REML + KR97 + Tukey HSD
nested_reml_kr <- function(groups) {
  y <- numeric(0); grp <- integer(0); sub <- integer(0)
  sub_id <- 0L
  k_grp <- length(groups)
  for (g in seq_len(k_grp)) {
    for (b in seq_along(groups[[g]])) {
      sub_id <- sub_id + 1L
      vals <- oracle_as_num_vec(groups[[g]][[b]])
      y <- c(y, vals)
      grp <- c(grp, rep(g - 1L, length(vals)))
      sub <- c(sub, rep(sub_id, length(vals)))
    }
  }
  df <- data.frame(y = y, grp = factor(grp), sub = factor(sub))
  fit <- nlme::lme(y ~ grp, random = ~1 | sub, data = df, method = "REML",
                   contrasts = list(grp = contr.sum),
                   control = nlme::lmeControl(msTol = 1e-12, msMaxIter = 500, maxIter = 500))
  s2_u <- as.numeric(nlme::getVarCov(fit)[1L, 1L])
  s2_e <- fit$sigma^2
  X <- sum_contrast_one_way(grp, k_grp)
  G <- cluster_g_mat(sub)
  I_n <- diag(length(y))
  prep <- kr_fc_precompute(X, y, s2_u * G + s2_e * I_n, list(G, I_n))
  overall <- kr_fc_test(prep, term_contrast_L(k_grp, 2L:k_grp))

  # Group-mean design rows for pairwise comparisons (0 vs 1, 0 vs 2, 1 vs 2, ...)
  Xg <- sum_contrast_one_way(0:(k_grp - 1L), k_grp)
  p_tukey <- numeric(0)
  for (i in seq_len(k_grp - 1L)) {
    for (j in (i + 1L):k_grp) {
      L_ij <- matrix(Xg[i, ] - Xg[j, ], nrow = 1L)
      ct <- kr_fc_test(prep, L_ij)
      q_stat <- sqrt(2.0) * abs(ct$diff) / ct$se_kr
      p_tukey <- c(p_tukey, stats::ptukey(q_stat, nmeans = k_grp, df = ct$nu_kr, lower.tail = FALSE))
    }
  }
  list(s2_u = s2_u, s2_e = s2_e, overall = overall, p_tukey = p_tukey)
}

# ============================================================================
# Cases 10 & 11: nested_posthoc_balanced_tukey & nested_posthoc_unbalanced_tukey
# ============================================================================
{
  r10 <- nested_reml_kr(oracle_get_inputs(cf, "nested_posthoc_balanced_tukey")$groups)
  cf <- oracle_set_expected(cf, "nested_posthoc_balanced_tukey", r10$p_tukey, "p_tukey")

  r11 <- nested_reml_kr(oracle_get_inputs(cf, "nested_posthoc_unbalanced_tukey")$groups)
  cf <- oracle_set_expected(cf, "nested_posthoc_unbalanced_tukey", r11$p_tukey, "p_tukey")
}

# ============================================================================
# Case 12: rm_two_way_3x4_sphericity
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "rm_two_way_3x4_sphericity")
  ns <- as.integer(inp$n_subjects)
  nr <- as.integer(inp$n_rows)
  nc <- as.integer(inp$n_cols)
  # Deterministic 3x4 x 12-subject dataset from anova_reml.rs (r35_3a)
  Y <- matrix(0.0, ns, nr * nc)
  for (s_idx in seq_len(ns)) {
    s <- as.numeric(s_idx)
    b_s <- (s - 6.5) * 1.1
    r_s <- c(sin(s * 1.3) * 1.1, cos(s * 0.8) * 0.6, sin(s * 2.1) * 0.3)
    c_s <- c(sin(s * 0.9) * 1.4, sin(s * 0.9 + 0.35) * 1.5, cos(s * 1.5) * 0.5, -sin(s * 2.3) * 0.7)
    for (i_idx in seq_len(nr)) {
      for (j_idx in seq_len(nc)) {
        h_idx <- as.numeric((s_idx - 1L) * 12L + (i_idx - 1L) * 4L + (j_idx - 1L))
        i <- as.numeric(i_idx); j <- as.numeric(j_idx)
        extra <- if (i_idx == 1L && j_idx == 1L) cos(s * 1.1) * 1.2 else 0.0
        int_noise <- 0.4 * sin(h_idx * h_idx * 0.37 + i * 1.9 - j * 0.7) + extra
        col_pos <- (i_idx - 1L) * nc + j_idx
        Y[s_idx, col_pos] <- 10.0 + b_s + 2.0 * i + 1.5 * j + 0.5 * i * j + r_s[i_idx] + c_s[j_idx] + int_noise
      }
    }
  }
  ones_r <- matrix(1.0 / sqrt(nr), nr, 1L)
  ones_c <- matrix(1.0 / sqrt(nc), nc, 1L)
  Hr <- orthonormal_helmert(nr)
  Hc <- orthonormal_helmert(nc)
  M_row <- kronecker(Hr, ones_c)
  M_col <- kronecker(ones_r, Hc)
  M_int <- kronecker(Hr, Hc)

  df_e <- ns - 1L
  eval_rm_effect <- function(M) {
    Z <- Y %*% M # ns x q
    q <- ncol(Z)
    means <- colMeans(Z)
    Zc <- sweep(Z, 2L, means, "-")
    E <- crossprod(Zc)
    ss_eff <- ns * sum(means^2)
    ss_err <- sum(diag(E))
    df1 <- q
    df2 <- q * df_e
    f_val <- (ss_eff / df1) / (ss_err / df2)
    sph <- sphericity_from_sscp(E, df_e)
    p_unc <- stats::pf(f_val, df1, df2, lower.tail = FALSE)
    p_gg  <- stats::pf(f_val, df1 * sph$gg, df2 * sph$gg, lower.tail = FALSE)
    p_hf  <- stats::pf(f_val, df1 * sph$hf, df2 * sph$hf, lower.tail = FALSE)
    list(sph = sph, f = f_val, p_unc = p_unc, p_gg = p_gg, p_hf = p_hf)
  }
  e_row <- eval_rm_effect(M_row)
  e_col <- eval_rm_effect(M_col)
  e_int <- eval_rm_effect(M_int)

  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_row$sph$w, "row_mauchly_w")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_row$sph$chi2, "row_mauchly_chi2")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_row$sph$p, "row_mauchly_p")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_row$sph$gg, "row_gg_eps")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_row$sph$hf, "row_hf_eps")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_col$sph$w, "col_mauchly_w")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_col$sph$chi2, "col_mauchly_chi2")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_col$sph$p, "col_mauchly_p")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_col$sph$gg, "col_gg_eps")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_col$sph$hf, "col_hf_eps")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_int$sph$w, "int_mauchly_w")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_int$sph$chi2, "int_mauchly_chi2")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_int$sph$p, "int_mauchly_p")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_int$sph$gg, "int_gg_eps")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_int$sph$hf, "int_hf_eps")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", c(e_row$f, e_col$f, e_int$f), "f_stats")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", c(e_row$p_unc, e_col$p_unc, e_int$p_unc), "p_uncorrected")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", c(e_row$p_gg, e_col$p_gg, e_int$p_gg), "p_gg")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", c(e_row$p_hf, e_col$p_hf, e_int$p_hf), "p_hf")
  cf <- oracle_set_expected(cf, "rm_two_way_3x4_sphericity", e_int$p_gg, "p_gg_int_scaled")
}

# Helper for multivariate Type III split-plot RM ANOVA (arbitrary group sizes n_g, W within levels).
split_plot_type3 <- function(group_mats) {
  G <- length(group_mats)
  W <- ncol(group_mats[[1L]])
  ns <- vapply(group_mats, nrow, integer(1L))
  N <- sum(ns)
  Y <- do.call(rbind, group_mats)
  grp <- factor(rep(seq_len(G), times = ns))
  X <- stats::model.matrix(~ grp, contrasts.arg = list(grp = stats::contr.sum))
  fit <- stats::lm.fit(X, Y)
  B <- fit$coefficients # G x W
  R_mat <- fit$residuals # N x W
  XtX_inv <- solve(crossprod(X))
  df_subj <- N - G

  # Between-subject factor G: project Y onto u0 = 1/sqrt(W)
  u0 <- matrix(1.0 / sqrt(W), W, 1L)
  L_G <- cbind(0.0, diag(G - 1L))
  M_G <- L_G %*% B %*% u0
  C_G <- L_G %*% XtX_inv %*% t(L_G)
  ss_g <- as.numeric(crossprod(M_G, solve(C_G, M_G)))
  ss_subj <- sum((R_mat %*% u0)^2)
  ms_subj <- ss_subj / df_subj
  f_g <- (ss_g / (G - 1L)) / ms_subj
  p_g <- stats::pf(f_g, G - 1L, df_subj, lower.tail = FALSE)

  # Within-subject factor W and G x W: project onto orthonormal Helmert Hw (W x (W-1))
  Hw <- orthonormal_helmert(W)
  E_w <- crossprod(R_mat %*% Hw) # (W-1) x (W-1)
  ss_err <- sum(diag(E_w))
  df_err <- df_subj * (W - 1L)
  ms_err <- ss_err / df_err

  # Type III W: L_W = [1, 0, ..., 0] (intercept under contr.sum = unweighted grand mean)
  L_W <- matrix(c(1.0, rep(0.0, G - 1L)), nrow = 1L)
  M_W <- L_W %*% B %*% Hw
  C_W <- L_W %*% XtX_inv %*% t(L_W)
  ss_w <- sum(diag(crossprod(M_W, solve(C_W, M_W))))
  f_w <- (ss_w / (W - 1L)) / ms_err

  # Type III G x W: L_GW = [0, I_{G-1}]
  M_GW <- L_G %*% B %*% Hw
  ss_gw <- sum(diag(crossprod(M_GW, solve(C_G, M_GW))))
  df_gw <- (G - 1L) * (W - 1L)
  f_gw <- (ss_gw / df_gw) / ms_err

  sph <- if (W >= 3L) sphericity_from_sscp(E_w, df_subj) else list(w = 1.0, chi2 = 0.0, p = 1.0, gg = 1.0, hf = 1.0)
  p_w_unc <- stats::pf(f_w, W - 1L, df_err, lower.tail = FALSE)
  p_w_gg  <- stats::pf(f_w, (W - 1L) * sph$gg, df_err * sph$gg, lower.tail = FALSE)
  p_w_hf  <- stats::pf(f_w, (W - 1L) * sph$hf, df_err * sph$hf, lower.tail = FALSE)
  p_gw_unc <- stats::pf(f_gw, df_gw, df_err, lower.tail = FALSE)
  p_gw_gg  <- stats::pf(f_gw, df_gw * sph$gg, df_err * sph$gg, lower.tail = FALSE)
  p_gw_hf  <- stats::pf(f_gw, df_gw * sph$hf, df_err * sph$hf, lower.tail = FALSE)

  # Additive model (pools SS_GW into SS_err; Type III W = unweighted or Type II? Wait: in additive model
  # y ~ G + W + S(G), since every subject has all W levels, W is orthogonal to S(G) and G, so SS_W = N * sum((ybar_w - ybar)^2))
  col_means <- colMeans(Y)
  add_ss_w <- N * sum((col_means - mean(col_means))^2)
  add_ss_err <- ss_err + ss_gw
  add_df_err <- (N - 1L) * (W - 1L)
  add_f_w <- (add_ss_w / (W - 1L)) / (add_ss_err / add_df_err)

  list(
    ss_g = ss_g, f_g = f_g, p_g = p_g,
    ss_w = ss_w, f_w = f_w, p_w_unc = p_w_unc, p_w_gg = p_w_gg, p_w_hf = p_w_hf,
    ss_gw = ss_gw, f_gw = f_gw, p_gw_unc = p_gw_unc, p_gw_gg = p_gw_gg, p_gw_hf = p_gw_hf,
    ss_err = ss_err, df_err = df_err, ms_err = ms_err,
    ms_subj = ms_subj, df_subj = df_subj, sph = sph,
    add_ss_w = add_ss_w, add_ss_err = add_ss_err, add_df_err = add_df_err, add_f_w = add_f_w
  )
}

# ============================================================================
# Case 13: split_plot_2x4_sphericity
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "split_plot_2x4_sphericity")
  g0 <- oracle_as_num_matrix(inp$g0)
  g1 <- oracle_as_num_matrix(inp$g1)
  sp <- split_plot_type3(list(g0, g1))

  cf <- oracle_set_expected(cf, "split_plot_2x4_sphericity", sp$sph$w, "mauchly_w")
  cf <- oracle_set_expected(cf, "split_plot_2x4_sphericity", sp$sph$chi2, "mauchly_chi2")
  cf <- oracle_set_expected(cf, "split_plot_2x4_sphericity", sp$sph$p, "mauchly_p")
  cf <- oracle_set_expected(cf, "split_plot_2x4_sphericity", sp$sph$gg, "gg_eps")
  cf <- oracle_set_expected(cf, "split_plot_2x4_sphericity", sp$sph$hf, "hf_eps")
  cf <- oracle_set_expected(cf, "split_plot_2x4_sphericity", sp$p_g, "group_p_unc")
  cf <- oracle_set_expected(cf, "split_plot_2x4_sphericity", sp$p_w_unc, "time_p_unc")
  cf <- oracle_set_expected(cf, "split_plot_2x4_sphericity", sp$p_w_gg, "time_p_gg")
  cf <- oracle_set_expected(cf, "split_plot_2x4_sphericity", sp$p_w_hf, "time_p_hf")
  cf <- oracle_set_expected(cf, "split_plot_2x4_sphericity", sp$p_gw_unc, "int_p_unc")
  cf <- oracle_set_expected(cf, "split_plot_2x4_sphericity", sp$p_gw_gg, "int_p_gg")
  cf <- oracle_set_expected(cf, "split_plot_2x4_sphericity", sp$p_gw_hf, "int_p_hf")
}

# ============================================================================
# Case 14: anova_effect_sizes_steiger_multiway
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "anova_effect_sizes_steiger_multiway")
  ss_eff <- as.numeric(inp$ss_effect)
  ss_err <- as.numeric(inp$ss_error)
  ss_tot <- as.numeric(inp$ss_total)
  df1 <- as.numeric(inp$df1)
  df2 <- as.numeric(inp$df2)
  ms_err <- ss_err / df2
  f_obs <- (ss_eff / df1) / ms_err
  omega_sq <- max(0.0, (ss_eff - df1 * ms_err) / (ss_tot + ms_err))

  # Steiger (2004, Eq. 16) 95% CI on noncentrality parameter lambda
  ncp_lo <- stats::uniroot(function(l) stats::pf(f_obs, df1, df2, ncp = l) - 0.975, c(0.0, 200.0), tol = 1e-13)$root
  ncp_hi <- stats::uniroot(function(l) stats::pf(f_obs, df1, df2, ncp = l) - 0.025, c(0.0, 200.0), tol = 1e-13)$root

  calc_for_n <- function(N) {
    p_lo <- ncp_lo / (ncp_lo + N)
    p_hi <- ncp_hi / (ncp_hi + N)
    f_lo <- sqrt(ncp_lo / N)
    f_hi <- sqrt(ncp_hi / N)
    list(p_lo = p_lo, p_hi = p_hi, f_lo = f_lo, f_hi = f_hi)
  }
  r30 <- calc_for_n(30.0)
  r36 <- calc_for_n(36.0)

  cf <- oracle_set_expected(cf, "anova_effect_sizes_steiger_multiway", omega_sq, "n30_omega_sq")
  cf <- oracle_set_expected(cf, "anova_effect_sizes_steiger_multiway", r30$p_lo, "n30_partial_eta_sq_ci_lo")
  cf <- oracle_set_expected(cf, "anova_effect_sizes_steiger_multiway", r30$p_hi, "n30_partial_eta_sq_ci_hi")
  cf <- oracle_set_expected(cf, "anova_effect_sizes_steiger_multiway", r30$f_lo, "n30_cohens_f_ci_lo")
  cf <- oracle_set_expected(cf, "anova_effect_sizes_steiger_multiway", r30$f_hi, "n30_cohens_f_ci_hi")
  cf <- oracle_set_expected(cf, "anova_effect_sizes_steiger_multiway", omega_sq, "n36_omega_sq")
  cf <- oracle_set_expected(cf, "anova_effect_sizes_steiger_multiway", r36$p_lo, "n36_partial_eta_sq_ci_lo")
  cf <- oracle_set_expected(cf, "anova_effect_sizes_steiger_multiway", r36$p_hi, "n36_partial_eta_sq_ci_hi")
  cf <- oracle_set_expected(cf, "anova_effect_sizes_steiger_multiway", r36$f_lo, "n36_cohens_f_ci_lo")
  cf <- oracle_set_expected(cf, "anova_effect_sizes_steiger_multiway", r36$f_hi, "n36_cohens_f_ci_hi")
}

# ============================================================================
# Case 15: kw_epsilon_squared_ties
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "kw_epsilon_squared_ties")
  grps <- lapply(inp$groups, oracle_as_num_vec)
  N <- sum(vapply(grps, length, integer(1L)))
  kw <- stats::kruskal.test(grps)
  eps2 <- as.numeric(kw$statistic) / (N - 1.0)
  cf <- oracle_set_expected(cf, "kw_epsilon_squared_ties", eps2, "epsilon_squared")
}

# ============================================================================
# Case 16: factorial_2x3_missing_cell_type3_type1
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "factorial_2x3_missing_cell_type3_type1")
  df <- data.frame(
    A = factor(as.integer(oracle_as_num_vec(inp$a))),
    B = factor(as.integer(oracle_as_num_vec(inp$b))),
    y = oracle_as_num_vec(inp$y)
  )
  fit <- stats::lm(y ~ A * B, data = df, contrasts = list(A = stats::contr.sum, B = stats::contr.sum))
  # Type I via stats::anova
  a1 <- stats::anova(fit)
  # Type III via exact full-rank-reduced drop1 / model-comparison (rank-preserving QR)
  X_full <- stats::model.matrix(fit)
  assign_v <- attr(X_full, "assign")
  rss_full <- sum(stats::residuals(fit)^2)
  df_res <- fit$df.residual
  ms_res <- rss_full / df_res
  rank_full <- fit$rank
  type3_term <- function(term_idx) {
    keep <- which(assign_v != term_idx)
    f_red <- stats::lm.fit(X_full[, keep, drop = FALSE], df$y)
    df_t <- rank_full - f_red$rank
    ss_t <- sum(f_red$residuals^2) - rss_full
    f_t <- (ss_t / df_t) / ms_res
    p_t <- stats::pf(f_t, df_t, df_res, lower.tail = FALSE)
    list(ss = ss_t, f = f_t, p = p_t)
  }
  t3_b  <- type3_term(2L)
  t3_ab <- type3_term(3L)

  cf <- oracle_set_expected(cf, "factorial_2x3_missing_cell_type3_type1", t3_b$ss, "t3_b_ss")
  cf <- oracle_set_expected(cf, "factorial_2x3_missing_cell_type3_type1", t3_b$f, "t3_b_f")
  cf <- oracle_set_expected(cf, "factorial_2x3_missing_cell_type3_type1", t3_b$p, "t3_b_p")
  cf <- oracle_set_expected(cf, "factorial_2x3_missing_cell_type3_type1", t3_ab$ss, "t3_ab_ss")
  cf <- oracle_set_expected(cf, "factorial_2x3_missing_cell_type3_type1", t3_ab$f, "t3_ab_f")
  cf <- oracle_set_expected(cf, "factorial_2x3_missing_cell_type3_type1", t3_ab$p, "t3_ab_p")
  cf <- oracle_set_expected(cf, "factorial_2x3_missing_cell_type3_type1", a1["A", "Sum Sq"], "t1_a_ss")
  cf <- oracle_set_expected(cf, "factorial_2x3_missing_cell_type3_type1", a1["A", "F value"], "t1_a_f")
  cf <- oracle_set_expected(cf, "factorial_2x3_missing_cell_type3_type1", a1["B", "Sum Sq"], "t1_b_ss")
  cf <- oracle_set_expected(cf, "factorial_2x3_missing_cell_type3_type1", a1["B", "F value"], "t1_b_f")
  cf <- oracle_set_expected(cf, "factorial_2x3_missing_cell_type3_type1", a1["A:B", "Sum Sq"], "t1_ab_ss")
}

# ============================================================================
# Case 17: issue_73_unbalanced_split_plot_3x4
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "issue_73_unbalanced_split_plot_3x4")
  g0 <- oracle_as_num_matrix(inp$g0)
  g1 <- oracle_as_num_matrix(inp$g1)
  g2 <- oracle_as_num_matrix(inp$g2)
  gm <- list(g0, g1, g2)
  sp <- split_plot_type3(gm)
  W <- 4L
  ns <- c(nrow(g0), nrow(g1), nrow(g2))
  G <- 3L

  # Post-hoc contrasts (Maxwell, Delaney & Kelley 2017, Ch. 12):
  # 1. Marginal G1 vs G2: mean over W of group means, SE = sqrt(ms_subj * (1/(n1*W) + 1/(n2*W))), df = df_subj
  d_g <- mean(g0) - mean(g1)
  se_g <- sqrt(sp$ms_subj * (1.0 / (ns[1L] * W) + 1.0 / (ns[2L] * W)))
  df_g <- as.numeric(sp$df_subj)

  # 2. Marginal T1 vs T4 (Type III unweighted across groups):
  #    mean_T = (1/G) * sum_g mean_{g,T}; Var(diff) = (2 * ms_err / G^2) * sum_g (1/n_g)
  m_t1 <- mean(vapply(gm, function(m) mean(m[, 1L]), numeric(1L)))
  m_t4 <- mean(vapply(gm, function(m) mean(m[, 4L]), numeric(1L)))
  d_w <- m_t1 - m_t4
  se_w <- sqrt((2.0 * sp$ms_err / (G^2)) * sum(1.0 / ns))
  df_w <- as.numeric(sp$df_err)

  # 3. Simple within-subject T1 vs T4 within G1:
  d_sw <- mean(g0[, 1L]) - mean(g0[, 4L])
  se_sw <- sqrt(2.0 * sp$ms_err / ns[1L])
  df_sw <- as.numeric(sp$df_err)

  # 4. Simple between-subject G1 vs G2 at T1:
  #    pooled MS = (ms_subj + (W-1)*ms_err) / W, Satterthwaite df
  d_sb <- mean(g0[, 1L]) - mean(g1[, 1L])
  ms_pool <- (sp$ms_subj + (W - 1.0) * sp$ms_err) / W
  se_sb <- sqrt(ms_pool * (1.0 / ns[1L] + 1.0 / ns[2L]))
  df_sb <- (sp$ms_subj + (W - 1.0) * sp$ms_err)^2 /
    (sp$ms_subj^2 / sp$df_subj + ((W - 1.0) * sp$ms_err)^2 / sp$df_err)

  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$ss_g, "ss_g")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$f_g, "f_g")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$p_g, "p_g")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$ss_w, "ss_w")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$f_w, "f_w")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$p_w_unc, "p_w_unc")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$p_w_gg, "p_w_gg")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$p_w_hf, "p_w_hf")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$ss_gw, "ss_gw")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$f_gw, "f_gw")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$p_gw_unc, "p_gw_unc")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$p_gw_gg, "p_gw_gg")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$p_gw_hf, "p_gw_hf")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$ss_err, "ss_err")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", as.numeric(sp$df_err), "df_err")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$ms_err, "ms_err")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$sph$w, "mauchly_w")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$sph$chi2, "mauchly_chi2")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$sph$p, "mauchly_p")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$sph$gg, "gg_eps")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$sph$hf, "hf_eps")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$add_ss_w, "add_ss_w")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$add_ss_err, "add_ss_err")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", as.numeric(sp$add_df_err), "add_df_err")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", sp$add_f_w, "add_f_w")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", d_g, "mc_g1_g2_diff")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", se_g, "mc_g1_g2_se")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", df_g, "mc_g1_g2_df")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", d_w, "mc_t1_t4_diff")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", se_w, "mc_t1_t4_se")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", df_w, "mc_t1_t4_df")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", d_sw, "mc_t1_t4_g1_diff")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", se_sw, "mc_t1_t4_g1_se")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", df_sw, "mc_t1_t4_g1_df")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", d_sb, "mc_g1_g2_t1_diff")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", se_sb, "mc_g1_g2_t1_se")
  cf <- oracle_set_expected(cf, "issue_73_unbalanced_split_plot_3x4", df_sb, "mc_g1_g2_t1_df")
}

# ============================================================================
# Case 18: issue_73_negative_icc_split_plot
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "issue_73_negative_icc_split_plot")
  g0 <- oracle_as_num_matrix(inp$g0)
  g1 <- oracle_as_num_matrix(inp$g1)
  sp <- split_plot_type3(list(g0, g1))

  cf <- oracle_set_expected(cf, "issue_73_negative_icc_split_plot", sp$f_g, "f_g")
  cf <- oracle_set_expected(cf, "issue_73_negative_icc_split_plot", sp$p_g, "p_g")
  cf <- oracle_set_expected(cf, "issue_73_negative_icc_split_plot", sp$f_w, "f_w")
  cf <- oracle_set_expected(cf, "issue_73_negative_icc_split_plot", sp$ms_err, "ms_err_within")
}

# ============================================================================
# Case 19: one_way_rm_missing_cell_cs_un_kr_sat
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "one_way_rm_missing_cell_cs_un_kr_sat")
  cols <- list(inp$c1, inp$c2, inp$c3, inp$c4)
  c_ids <- integer(0); t_ids <- integer(0); y <- numeric(0)
  for (t in seq_along(cols)) {
    for (s in seq_along(cols[[t]])) {
      v <- cols[[t]][[s]]
      if (!is.null(v)) {
        c_ids <- c(c_ids, s - 1L)
        t_ids <- c(t_ids, t - 1L)
        y <- c(y, as.numeric(v))
      }
    }
  }
  X <- sum_contrast_one_way(t_ids, 4L)
  # Compound symmetry via nlme::lme + KR97/FC96
  df_cs <- data.frame(y = y, trt = factor(t_ids), subj = factor(c_ids))
  fit_cs <- nlme::lme(y ~ trt, random = ~1 | subj, data = df_cs, method = "REML",
                      contrasts = list(trt = stats::contr.sum),
                      control = nlme::lmeControl(msTol = 1e-12, msMaxIter = 500, maxIter = 500))
  s2_u <- as.numeric(nlme::getVarCov(fit_cs)[1L, 1L])
  s2_e <- fit_cs$sigma^2
  cs_ll_full <- as.numeric(logLik(fit_cs))
  G <- cluster_g_mat(c_ids)
  I_n <- diag(length(y))
  prep_cs <- kr_fc_precompute(X, y, s2_u * G + s2_e * I_n, list(G, I_n))
  res_cs <- kr_fc_test(prep_cs, term_contrast_L(4L, 2L:4L))
  # Pairwise C1 vs C2
  Xg <- sum_contrast_one_way(0:3, 4L)
  L12 <- matrix(Xg[1L, ] - Xg[2L, ], nrow = 1L)
  ct12 <- kr_fc_test(prep_cs, L12)

  # Unstructured via nlme::gls + KR97/FC96
  fit_un <- fit_unstructured_gls_kr(X, y, c_ids, t_ids, 4L)
  res_un <- kr_fc_test(fit_un$prep, term_contrast_L(4L, 2L:4L))

  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", cs_ll_full, "cs_full_log_lik")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", s2_u, "cs_sigma2_subject")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", s2_e, "cs_sigma2_residual")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", res_cs$f_kr, "cs_kr_f")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", res_cs$nu_kr, "cs_kr_df2")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", res_cs$p_kr, "cs_kr_p")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", res_cs$f_sat, "cs_sat_f")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", res_cs$nu_sat, "cs_sat_df2")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", res_cs$p_sat, "cs_sat_p")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", ct12$diff, "c1_c2_diff")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", ct12$se_kr, "c1_c2_se_kr")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", ct12$se_sat, "c1_c2_se_sat")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", fit_un$ll_full, "un_full_log_lik")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", res_un$f_kr, "un_kr_f")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", res_un$nu_kr, "un_kr_df2")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", res_un$p_kr, "un_kr_p")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", res_un$f_sat, "un_sat_f")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", res_un$nu_sat, "un_sat_df2")
  cf <- oracle_set_expected(cf, "one_way_rm_missing_cell_cs_un_kr_sat", res_un$p_sat, "un_sat_p")
}

# ============================================================================
# Case 20: two_way_rm_missing_cell_kr_sat
# ============================================================================
{
  inp <- oracle_get_inputs(cf, "two_way_rm_missing_cell_kr_sat")
  grid <- inp$grid
  s_id <- integer(0); r_id <- integer(0); c_id <- integer(0); y <- numeric(0)
  for (s in seq_along(grid)) {
    for (r in seq_along(grid[[s]])) {
      for (cc in seq_along(grid[[s]][[r]])) {
        v <- grid[[s]][[r]][[cc]]
        if (!is.null(v)) {
          s_id <- c(s_id, s - 1L)
          r_id <- c(r_id, r - 1L)
          c_id <- c(c_id, cc - 1L)
          y <- c(y, as.numeric(v))
        }
      }
    }
  }
  X <- sum_contrast_two_way(r_id, c_id, 2L, 3L)
  G_s  <- cluster_g_mat(s_id)
  G_sr <- cluster_g_mat(s_id * 2L + r_id)
  G_sc <- cluster_g_mat(s_id * 3L + c_id)
  fit <- fit_multi_vc_reml_r(X, y, list(G_s, G_sr, G_sc))
  t_r  <- kr_fc_test(fit$prep, term_contrast_L(6L, 2L))
  t_c  <- kr_fc_test(fit$prep, term_contrast_L(6L, 3L:4L))
  t_rc <- kr_fc_test(fit$prep, term_contrast_L(6L, 5L:6L))

  cf <- oracle_set_expected(cf, "two_way_rm_missing_cell_kr_sat", fit$ll_full, "full_log_lik")
  cf <- oracle_set_expected(cf, "two_way_rm_missing_cell_kr_sat", t_r$f_kr, "kr_r_f")
  cf <- oracle_set_expected(cf, "two_way_rm_missing_cell_kr_sat", t_r$nu_kr, "kr_r_df")
  cf <- oracle_set_expected(cf, "two_way_rm_missing_cell_kr_sat", t_c$f_kr, "kr_c_f")
  cf <- oracle_set_expected(cf, "two_way_rm_missing_cell_kr_sat", t_c$nu_kr, "kr_c_df")
  cf <- oracle_set_expected(cf, "two_way_rm_missing_cell_kr_sat", t_rc$f_kr, "kr_rc_f")
  cf <- oracle_set_expected(cf, "two_way_rm_missing_cell_kr_sat", t_rc$nu_kr, "kr_rc_df")
  cf <- oracle_set_expected(cf, "two_way_rm_missing_cell_kr_sat", t_r$f_sat, "sat_r_f")
  cf <- oracle_set_expected(cf, "two_way_rm_missing_cell_kr_sat", t_c$f_sat, "sat_c_f")
  cf <- oracle_set_expected(cf, "two_way_rm_missing_cell_kr_sat", t_rc$f_sat, "sat_rc_f")
  cf <- oracle_set_expected(cf, "two_way_rm_missing_cell_kr_sat", t_rc$p_sat, "sat_rc_p")
}

# ============================================================================
# Cases 21 & 22: three_way_rm_balanced_aov_reml & three_way_rm_bm_missing_kr_sat
# ============================================================================
{
  # 5 subjects x 4 (A,B) x 3 C from anova_reml.rs (r36_3a)
  bm_list <- list(
    list(c(16.9200, 18.3602, 23.6879), c(11.3935, 12.9154, 14.6740), c(21.1499, 24.9756, NA),      c(18.6939, 22.7535, 28.1073)),
    list(c(15.6432, 18.4454, 25.1337), c(10.6218, 11.8531, 16.8192), c(18.9141, 25.4360, 32.0080), c(18.3193, 23.0788, 28.5433)),
    list(c(20.5139, 21.2541, 26.8844), c(14.0286, NA,      18.1492), c(23.6995, 25.9707, 31.1525), c(19.3956, 20.0019, 28.6880)),
    list(c(12.9297, 14.8166, 16.6393), c(9.8128,  11.3597, 12.2192), c(20.4947, 24.8722, 28.4321), c(16.6024, 23.0644, 26.9585)),
    list(c(11.7466, 13.9697, 16.7769), c(11.1308, 13.2638, 13.9137), c(16.1815, 22.9875, 27.3009), c(NA,      24.3865, 27.9729))
  )
  bal_list <- bm_list
  bal_list[[1L]][[3L]][3L] <- 33.3716
  bal_list[[3L]][[2L]][2L] <- 11.1727
  bal_list[[5L]][[4L]][1L] <- 16.8932

  unpack_3way <- function(lst) {
    s_id <- integer(0); a_id <- integer(0); b_id <- integer(0); c_id <- integer(0); y <- numeric(0)
    for (s in seq_along(lst)) {
      for (ab in 1L:4L) {
        for (cc in 1L:3L) {
          v <- lst[[s]][[ab]][cc]
          if (!is.na(v)) {
            s_id <- c(s_id, s - 1L)
            a_id <- c(a_id, (ab - 1L) %/% 2L)
            b_id <- c(b_id, (ab - 1L) %% 2L)
            c_id <- c(c_id, cc - 1L)
            y <- c(y, v)
          }
        }
      }
    }
    list(s = s_id, a = a_id, b = b_id, c = c_id, y = y)
  }

  # Case 21: Balanced 2x2x3 via stats::aov(y ~ A * B * C + Error(Sf / (A * B * C)))
  d_bal <- unpack_3way(bal_list)
  df_bal <- data.frame(y = d_bal$y, A = factor(d_bal$a), B = factor(d_bal$b),
                       C = factor(d_bal$c), Sf = factor(d_bal$s))
  s_aov <- summary(stats::aov(y ~ A * B * C + Error(Sf / (A * B * C)), data = df_bal))
  cf <- oracle_set_expected(cf, "three_way_rm_balanced_aov_reml", s_aov[["Error: Sf:A"]][[1L]]["A", "F value"], "a_f")
  cf <- oracle_set_expected(cf, "three_way_rm_balanced_aov_reml", s_aov[["Error: Sf:B"]][[1L]]["B", "F value"], "b_f")
  cf <- oracle_set_expected(cf, "three_way_rm_balanced_aov_reml", s_aov[["Error: Sf:C"]][[1L]]["C", "F value"], "c_f")
  cf <- oracle_set_expected(cf, "three_way_rm_balanced_aov_reml", s_aov[["Error: Sf:A:B"]][[1L]]["A:B", "F value"], "ab_f")
  cf <- oracle_set_expected(cf, "three_way_rm_balanced_aov_reml", s_aov[["Error: Sf:A:C"]][[1L]]["A:C", "F value"], "ac_f")
  cf <- oracle_set_expected(cf, "three_way_rm_balanced_aov_reml", s_aov[["Error: Sf:B:C"]][[1L]]["B:C", "F value"], "bc_f")
  cf <- oracle_set_expected(cf, "three_way_rm_balanced_aov_reml", s_aov[["Error: Sf:A:B:C"]][[1L]]["A:B:C", "F value"], "abc_f")
  cf <- oracle_set_expected(cf, "three_way_rm_balanced_aov_reml", as.numeric(s_aov[["Error: Sf:A"]][[1L]]["Residuals", "Df"]), "a_kr_df")
  cf <- oracle_set_expected(cf, "three_way_rm_balanced_aov_reml", as.numeric(s_aov[["Error: Sf:A:B:C"]][[1L]]["Residuals", "Df"]), "abc_kr_df")

  # Case 22: Missing-cell 2x2x3 BothFactorsMatched (8 random strata: S, S:A, S:B, S:C, S:A:B, S:A:C, S:B:C, eps)
  d_bm <- unpack_3way(bm_list)
  X_bm <- sum_contrast_three_way(d_bm$a, d_bm$b, d_bm$c, 2L, 2L, 3L)
  G_bm <- list(
    cluster_g_mat(d_bm$s),
    cluster_g_mat(d_bm$s * 2L + d_bm$a),
    cluster_g_mat(d_bm$s * 2L + d_bm$b),
    cluster_g_mat(d_bm$s * 3L + d_bm$c),
    cluster_g_mat(d_bm$s * 4L + d_bm$a * 2L + d_bm$b),
    cluster_g_mat(d_bm$s * 6L + d_bm$a * 3L + d_bm$c),
    cluster_g_mat(d_bm$s * 6L + d_bm$b * 3L + d_bm$c)
  )
  fit_bm <- fit_multi_vc_reml_r(X_bm, d_bm$y, G_bm)
  # Columns of X_bm: 1 (int), 2 (A), 3 (B), 4:5 (C), 6 (AB), 7:8 (AC), 9:10 (BC), 11:12 (ABC)
  t_bm_a   <- kr_fc_test(fit_bm$prep, term_contrast_L(12L, 2L))
  t_bm_abc <- kr_fc_test(fit_bm$prep, term_contrast_L(12L, 11L:12L))

  cf <- oracle_set_expected(cf, "three_way_rm_bm_missing_kr_sat", fit_bm$ll_full, "full_log_lik")
  cf <- oracle_set_expected(cf, "three_way_rm_bm_missing_kr_sat", t_bm_a$f_kr, "kr_a_f")
  cf <- oracle_set_expected(cf, "three_way_rm_bm_missing_kr_sat", t_bm_abc$f_kr, "kr_abc_f")
  cf <- oracle_set_expected(cf, "three_way_rm_bm_missing_kr_sat", t_bm_abc$nu_kr, "kr_abc_df")
  cf <- oracle_set_expected(cf, "three_way_rm_bm_missing_kr_sat", t_bm_a$f_sat, "sat_a_f")
  cf <- oracle_set_expected(cf, "three_way_rm_bm_missing_kr_sat", t_bm_abc$f_sat, "sat_abc_f")
}

# ============================================================================
# Case 23: three_way_rm_row_matched_missing_kr_sat
# ============================================================================
{
  row_list <- list(
    list(c(23.0321, 26.1816, 28.8704), c(17.9364, 21.5687, 22.9444), c(29.0022, 34.4595, 39.6467), c(15.8327, 21.2345, 27.0730)),
    list(c(17.4298, 20.0810, 25.2134), c(14.9865, 18.6131, NA),      c(28.3633, 31.2354, 35.8566), c(15.4142, 19.9441, 26.0109)),
    list(c(22.4867, 23.8358, 27.1156), c(12.1584, 14.6118, 16.0175), c(24.2345, 28.3376, 33.6210), c(16.7254, 23.2862, 27.7153)),
    list(c(23.3082, 26.5692, 28.8356), c(16.1434, 17.9904, 20.1032), c(NA,      29.6669, 33.7543), c(12.2167, 17.0602, 22.7469))
  )
  s_id <- integer(0); a_id <- integer(0); b_id <- integer(0); c_id <- integer(0); y <- numeric(0)
  for (s in seq_along(row_list)) {
    for (ab in 1L:4L) {
      for (cc in 1L:3L) {
        v <- row_list[[s]][[ab]][cc]
        if (!is.na(v)) {
          # RowFactorMatched: C (row factor) is within-subject; A and B (column factors) are between-subject
          s_id <- c(s_id, (ab - 1L) * 4L + (s - 1L))
          a_id <- c(a_id, (ab - 1L) %/% 2L)
          b_id <- c(b_id, (ab - 1L) %% 2L)
          c_id <- c(c_id, cc - 1L)
          y <- c(y, v)
        }
      }
    }
  }
  df_r3 <- data.frame(y = y, A = factor(a_id), B = factor(b_id), C = factor(c_id), S = factor(s_id))
  fit_r3 <- nlme::lme(y ~ A * B * C, random = ~1 | S, data = df_r3, method = "REML",
                      contrasts = list(A = stats::contr.sum, B = stats::contr.sum, C = stats::contr.sum),
                      control = nlme::lmeControl(msTol = 1e-12, msMaxIter = 500, maxIter = 500))
  s2_u <- as.numeric(nlme::getVarCov(fit_r3)[1L, 1L])
  s2_e <- fit_r3$sigma^2
  ll_full <- as.numeric(logLik(fit_r3))
  X_r3 <- sum_contrast_three_way(a_id, b_id, c_id, 2L, 2L, 3L)
  G_s <- cluster_g_mat(s_id)
  I_n <- diag(length(y))
  prep_r3 <- kr_fc_precompute(X_r3, y, s2_u * G_s + s2_e * I_n, list(G_s, I_n))
  t_c   <- kr_fc_test(prep_r3, term_contrast_L(12L, 4L:5L))
  t_abc <- kr_fc_test(prep_r3, term_contrast_L(12L, 11L:12L))

  cf <- oracle_set_expected(cf, "three_way_rm_row_matched_missing_kr_sat", ll_full, "full_log_lik")
  cf <- oracle_set_expected(cf, "three_way_rm_row_matched_missing_kr_sat", s2_u, "sigma2_subject")
  cf <- oracle_set_expected(cf, "three_way_rm_row_matched_missing_kr_sat", s2_e, "sigma2_residual")
  cf <- oracle_set_expected(cf, "three_way_rm_row_matched_missing_kr_sat", t_c$f_kr, "kr_c_f")
  cf <- oracle_set_expected(cf, "three_way_rm_row_matched_missing_kr_sat", t_c$nu_kr, "kr_c_df")
  cf <- oracle_set_expected(cf, "three_way_rm_row_matched_missing_kr_sat", t_abc$f_kr, "kr_abc_f")
  cf <- oracle_set_expected(cf, "three_way_rm_row_matched_missing_kr_sat", t_c$f_sat, "sat_c_f")
  cf <- oracle_set_expected(cf, "three_way_rm_row_matched_missing_kr_sat", t_abc$f_sat, "sat_abc_f")
}

# ============================================================================
# Case 24: three_way_rm_col_matched_missing_kr_sat
# ============================================================================
{
  col_list <- list(
    list(c(17.0093, 20.8985, 17.5348), c(14.6233, 18.3574, 14.2037), c(20.9341, 24.7166, 22.1836), c(19.1894, NA,      19.7769)),
    list(c(21.2883, 22.3124, 24.3353), c(18.9603, 19.3157, 21.3751), c(23.2783, 25.8352, 30.9468), c(20.5139, 24.5702, 29.2637)),
    list(c(19.8226, 18.8383, 17.6145), c(19.7749, 16.1727, NA),      c(24.8286, 23.8787, 21.2005), c(24.4400, 20.7195, 20.4334)),
    list(c(17.2483, 21.2226, 25.8465), c(16.3552, 18.5399, 22.4818), c(21.1269, 25.4615, 30.5300), c(19.8088, 23.7585, 28.9179))
  )
  s_id <- integer(0); a_id <- integer(0); b_id <- integer(0); c_id <- integer(0); y <- numeric(0)
  for (s in seq_along(col_list)) {
    for (ab in 1L:4L) {
      for (cc in 1L:3L) {
        v <- col_list[[s]][[ab]][cc]
        if (!is.na(v)) {
          # ColumnFactorMatched: C (row) is between-subject; A and B (columns) are within-subject
          s_id <- c(s_id, (cc - 1L) * 4L + (s - 1L))
          a_id <- c(a_id, (ab - 1L) %/% 2L)
          b_id <- c(b_id, (ab - 1L) %% 2L)
          c_id <- c(c_id, cc - 1L)
          y <- c(y, v)
        }
      }
    }
  }
  X_c3 <- sum_contrast_three_way(a_id, b_id, c_id, 2L, 2L, 3L)
  G_c3 <- list(
    cluster_g_mat(s_id),
    cluster_g_mat(s_id * 2L + a_id),
    cluster_g_mat(s_id * 2L + b_id)
  )
  fit_c3 <- fit_multi_vc_reml_r(X_c3, y, G_c3)
  t_a   <- kr_fc_test(fit_c3$prep, term_contrast_L(12L, 2L))
  t_ab  <- kr_fc_test(fit_c3$prep, term_contrast_L(12L, 6L))
  t_abc <- kr_fc_test(fit_c3$prep, term_contrast_L(12L, 11L:12L))

  cf <- oracle_set_expected(cf, "three_way_rm_col_matched_missing_kr_sat", fit_c3$ll_full, "full_log_lik")
  cf <- oracle_set_expected(cf, "three_way_rm_col_matched_missing_kr_sat", t_a$f_kr, "kr_a_f")
  cf <- oracle_set_expected(cf, "three_way_rm_col_matched_missing_kr_sat", t_ab$nu_kr, "kr_ab_df")
  cf <- oracle_set_expected(cf, "three_way_rm_col_matched_missing_kr_sat", t_abc$f_kr, "kr_abc_f")
  cf <- oracle_set_expected(cf, "three_way_rm_col_matched_missing_kr_sat", t_a$f_sat, "sat_a_f")
  cf <- oracle_set_expected(cf, "three_way_rm_col_matched_missing_kr_sat", t_abc$f_sat, "sat_abc_f")
}

# ============================================================================
# Cases 25 & 26: nested_2group_unbalanced_kr_sat & nested_3group_unbalanced_kr_sat
# ============================================================================
{
  r25 <- nested_reml_kr(oracle_get_inputs(cf, "nested_2group_unbalanced_kr_sat")$groups)
  cf <- oracle_set_expected(cf, "nested_2group_unbalanced_kr_sat", r25$s2_u, "variance_subclusters")
  cf <- oracle_set_expected(cf, "nested_2group_unbalanced_kr_sat", r25$s2_e, "variance_error")
  cf <- oracle_set_expected(cf, "nested_2group_unbalanced_kr_sat", r25$overall$f_kr, "f_kr")
  cf <- oracle_set_expected(cf, "nested_2group_unbalanced_kr_sat", r25$overall$f_sat, "f_sat")
  cf <- oracle_set_expected(cf, "nested_2group_unbalanced_kr_sat", r25$overall$p_kr, "p_kr")
  cf <- oracle_set_expected(cf, "nested_2group_unbalanced_kr_sat", r25$overall$p_sat, "p_sat")
  cf <- oracle_set_expected(cf, "nested_2group_unbalanced_kr_sat", r25$overall$nu_kr, "nu_kr")
  cf <- oracle_set_expected(cf, "nested_2group_unbalanced_kr_sat", r25$overall$nu_sat, "nu_sat")

  r26 <- nested_reml_kr(oracle_get_inputs(cf, "nested_3group_unbalanced_kr_sat")$groups)
  cf <- oracle_set_expected(cf, "nested_3group_unbalanced_kr_sat", r26$s2_u, "variance_subclusters")
  cf <- oracle_set_expected(cf, "nested_3group_unbalanced_kr_sat", r26$s2_e, "variance_error")
  cf <- oracle_set_expected(cf, "nested_3group_unbalanced_kr_sat", r26$overall$f_kr, "f_kr")
  cf <- oracle_set_expected(cf, "nested_3group_unbalanced_kr_sat", r26$overall$f_sat, "f_sat")
  cf <- oracle_set_expected(cf, "nested_3group_unbalanced_kr_sat", r26$overall$nu_kr, "nu_kr")
  cf <- oracle_set_expected(cf, "nested_3group_unbalanced_kr_sat", r26$overall$nu_sat, "nu_sat")
  cf <- oracle_set_expected(cf, "nested_3group_unbalanced_kr_sat", r26$overall$p_kr, "p_kr")
}

# Case 27 (`unbalanced_2x2_games_howell_welch_df_singleton`, kind = "exact") is preserved verbatim.

# ============================================================================
# Cases 28-33: selective model formulas in repeated-measures factorial designs
# ============================================================================
# The model holds A, B, C and A:C only (or time only in the two-way case). `grid` is
# [subject][AB column][C row]; C is within-subject and A, B are between-subject, except in the
# case where all three factors are within-subject.
{
  read_grid <- function(case_id) {
    grid <- oracle_get_inputs(cf, case_id)$grid
    out <- NULL
    for (s in seq_along(grid)) for (ab in seq_along(grid[[s]])) for (cc in seq_along(grid[[s]][[ab]])) {
      v <- grid[[s]][[ab]][[cc]]
      if (!is.null(v)) out <- rbind(out, data.frame(s = s - 1L, ab = ab - 1L, c = cc - 1L, y = as.numeric(v)))
    }
    out$a <- out$ab %/% 2L
    out$b <- out$ab %% 2L
    out$subj <- out$ab * length(grid) + out$s
    for (v in c("a", "b", "c", "subj")) out[[toupper(v)]] <- factor(out[[v]])
    out
  }
  sum3 <- list(A = stats::contr.sum, B = stats::contr.sum, C = stats::contr.sum)
  # Columns of the full design: 1 (int), 2 (A), 3 (B), 4:5 (C), 6 (AB), 7:8 (AC), 9:10 (BC), 11:12 (ABC).
  selective_x <- function(d) sum_contrast_three_way(d$a, d$b, d$c, 2L, 2L, 3L)[, c(1L:5L, 7L:8L)]
  selective_terms <- list(a = 2L, b = 3L, c = 4L:5L, ac = 6L:7L)
  set_kr <- function(cf, id, prep) {
    for (term in names(selective_terms)) {
      t <- kr_fc_test(prep, term_contrast_L(7L, selective_terms[[term]]))
      cf <- oracle_set_expected(cf, id, t$f_kr, paste0(term, "_kr_f"))
      cf <- oracle_set_expected(cf, id, t$nu_kr, paste0(term, "_kr_df"))
      cf <- oracle_set_expected(cf, id, t$p_kr, paste0(term, "_kr_p"))
    }
    cf
  }

  # Case 28: complete data, exact F tests from the two error strata of stats::aov.
  id <- "selective_formula_three_way_balanced_aov"
  d <- read_grid(id)
  strata <- summary(stats::aov(y ~ A + B + C + A:C + Error(SUBJ), data = d))
  between <- strata[["Error: SUBJ"]][[1L]]
  within <- strata[["Error: Within"]][[1L]]
  rownames(between) <- trimws(rownames(between))
  rownames(within) <- trimws(rownames(within))
  for (term in c("A", "B", "C", "A:C")) {
    tab <- if (term %in% c("A", "B")) between else within
    key <- tolower(sub(":", "", term))
    cf <- oracle_set_expected(cf, id, tab[term, "F value"], paste0(key, "_f"))
    cf <- oracle_set_expected(cf, id, tab["Residuals", "Df"], paste0(key, "_df"))
    cf <- oracle_set_expected(cf, id, tab[term, "Pr(>F)"], paste0(key, "_p"))
  }

  # Case 29: missing cells, variance components from nlme::lme and Wald F from its marginal ANOVA.
  id <- "selective_formula_three_way_missing_lme"
  d <- read_grid(id)
  fit <- nlme::lme(y ~ A + B + C + A:C, random = ~1 | SUBJ, data = d, method = "REML", contrasts = sum3,
                   control = nlme::lmeControl(msTol = 1e-12, msMaxIter = 500, maxIter = 500))
  s2_u <- as.numeric(nlme::getVarCov(fit)[1L, 1L])
  s2_e <- fit$sigma^2
  cf <- oracle_set_expected(cf, id, as.numeric(logLik(fit)), "full_log_lik")
  cf <- oracle_set_expected(cf, id, s2_u, "sigma2_subject")
  cf <- oracle_set_expected(cf, id, s2_e, "sigma2_residual")
  wald <- anova(fit, type = "marginal")
  for (term in c("A", "B", "C", "A:C")) {
    cf <- oracle_set_expected(cf, id, wald[term, "F-value"], paste0(tolower(sub(":", "", term)), "_wald_f"))
  }
  G <- cluster_g_mat(d$subj)
  I_n <- diag(nrow(d))
  cf <- set_kr(cf, id, kr_fc_precompute(selective_x(d), d$y, s2_u * G + s2_e * I_n, list(G, I_n)))

  # Case 30: the same formula with an unstructured residual covariance (nlme::gls).
  id <- "selective_formula_three_way_missing_unstructured_gls"
  d <- read_grid(id)
  fit <- fit_unstructured_gls_kr(selective_x(d), d$y, d$subj, d$c, 3L)
  cf <- oracle_set_expected(cf, id, fit$ll_full, "full_log_lik")
  cf <- set_kr(cf, id, fit$prep)

  # Case 31: the same formula with AR(1) residuals (nlme::gls), Wald F from its marginal ANOVA.
  id <- "selective_formula_three_way_missing_ar1_gls"
  d <- read_grid(id)
  d$t_idx <- d$c + 1L
  for (v in c("A", "B", "C")) contrasts(d[[v]]) <- stats::contr.sum(nlevels(d[[v]]))
  fit <- nlme::gls(y ~ A + B + C + A:C, data = d, correlation = nlme::corAR1(form = ~ t_idx | SUBJ), method = "REML",
                   control = nlme::glsControl(msTol = 1e-12, tolerance = 1e-10))
  cf <- oracle_set_expected(cf, id, as.numeric(logLik(fit)), "full_log_lik")
  wald <- anova(fit, type = "marginal")
  for (term in c("A", "B", "C", "A:C")) {
    cf <- oracle_set_expected(cf, id, wald[term, "F-value"], paste0(tolower(sub(":", "", term)), "_wald_f"))
  }

  # Case 32: all three factors within-subject with missing cells (seven random strata).
  id <- "selective_formula_three_way_both_matched_missing"
  d <- read_grid(id)
  fit <- fit_multi_vc_reml_r(selective_x(d), d$y, list(
    cluster_g_mat(d$s), cluster_g_mat(d$s * 2L + d$a), cluster_g_mat(d$s * 2L + d$b), cluster_g_mat(d$s * 3L + d$c),
    cluster_g_mat(d$s * 4L + d$ab), cluster_g_mat(d$s * 6L + d$a * 3L + d$c), cluster_g_mat(d$s * 6L + d$b * 3L + d$c)
  ))
  cf <- oracle_set_expected(cf, id, fit$ll_full, "full_log_lik")
  cf <- set_kr(cf, id, fit$prep)

  # Case 33: two-way split plot (rows = time, within-subject) with the time main effect only.
  id <- "selective_formula_two_way_time_only_aov"
  d <- read_grid(id)
  tab <- summary(stats::aov(y ~ C + Error(SUBJ), data = d))[["Error: Within"]][[1L]]
  cf <- oracle_set_expected(cf, id, tab[1L, "F value"], "time_f")
  cf <- oracle_set_expected(cf, id, tab["Residuals", "Df"], "time_df")
  cf <- oracle_set_expected(cf, id, tab[1L, "Pr(>F)"], "time_p")
}

cf$generator <- "crates/stats/tests/reference/mixed_reml_extended.R"
cf$notes <- "Extended mixed-effects REML, unstructured/multi-VC covariance, KR97/Satterthwaite df, sphericity, split-plot, and nested ANOVA oracles generated under R 4.6.1 (base, stats, nlme)."
cf <- oracle_record_versions(cf, packages = c("nlme", "stats"))
oracle_save_case_file(target_path, cf)
cat(sprintf("Updated %s (R %s, nlme %s, stats %s)\n",
            target_path, cf$versions[["R"]], cf$versions[["nlme"]], cf$versions[["stats"]]))
