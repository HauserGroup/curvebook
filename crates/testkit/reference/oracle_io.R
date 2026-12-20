# Shared R I/O helpers for CurveBook oracle case files (R28.4).
#
# Base-R / zero-external-CRAN-dependency JSON reader & minimal-diff writer
# (uses `jsonlite` when available for reading, with a pure-base-R fallback).
# Writes finite doubles at full `%.17g` precision, encodes non-finite values
# explicitly as `{"non_finite": "NaN" | "+Inf" | "-Inf"}`, updates interpreter
# and package `versions`, and leaves every other field untouched.

.oracle_empty_object <- function() {
  structure(list(), names = character(0))
}

# Minimal pure-base-R JSON parser fallback when `jsonlite` is not installed.
.oracle_parse_json <- function(txt) {
  chars <- strsplit(txt, "", fixed = TRUE)[[1L]]
  n <- length(chars)
  pos <- 1L
  skip_ws <- function() {
    while (pos <= n && chars[[pos]] %in% c(" ", "\t", "\n", "\r")) pos <<- pos + 1L
  }
  parse_str <- function() {
    pos <<- pos + 1L # opening '"'
    out <- character(0)
    read_hex4 <- function() {
      if (pos + 3L > n) stop("Truncated \\uXXXX escape in JSON string", call. = FALSE)
      hex <- paste0(chars[pos:(pos + 3L)], collapse = "")
      if (!grepl("^[0-9A-Fa-f]{4}$", hex)) {
        stop(sprintf("Invalid \\uXXXX escape in JSON string: \\u%s", hex), call. = FALSE)
      }
      pos <<- pos + 4L
      strtoi(hex, 16L)
    }
    while (pos <= n) {
      ch <- chars[[pos]]
      pos <<- pos + 1L
      if (ch == "\"") return(paste0(out, collapse = ""))
      if (ch == "\\") {
        if (pos > n) stop("Unterminated JSON string escape", call. = FALSE)
        esc <- chars[[pos]]
        pos <<- pos + 1L
        if (esc == "u") {
          cp <- read_hex4()
          if (cp >= 0xD800L && cp <= 0xDBFFL) {
            if (pos + 1L > n || chars[[pos]] != "\\" || chars[[pos + 1L]] != "u") {
              stop(sprintf("Unpaired high surrogate \\u%04X in JSON string", cp), call. = FALSE)
            }
            pos <<- pos + 2L
            low <- read_hex4()
            if (low < 0xDC00L || low > 0xDFFFL) {
              stop(sprintf("Invalid low surrogate \\u%04X following high surrogate \\u%04X in JSON string", low, cp), call. = FALSE)
            }
            cp <- 0x10000L + (cp - 0xD800L) * 1024L + (low - 0xDC00L)
          } else if (cp >= 0xDC00L && cp <= 0xDFFFL) {
            stop(sprintf("Unpaired low surrogate \\u%04X in JSON string", cp), call. = FALSE)
          }
          out <- c(out, intToUtf8(cp))
        } else {
          out <- c(out, switch(esc, n = "\n", r = "\r", t = "\t", b = "\b", f = "\f", "\"" = "\"", "\\" = "\\", "/" = "/", esc))
        }
      } else {
        out <- c(out, ch)
      }
    }
    stop("Unterminated JSON string", call. = FALSE)
  }
  parse_val <- function() {
    skip_ws()
    ch <- chars[[pos]]
    if (ch == "{") {
      pos <<- pos + 1L
      obj <- .oracle_empty_object()
      skip_ws()
      if (pos <= n && chars[[pos]] == "}") { pos <<- pos + 1L; return(obj) }
      repeat {
        skip_ws()
        k <- parse_str()
        skip_ws()
        if (chars[[pos]] != ":") stop("Expected ':' in JSON object", call. = FALSE)
        pos <<- pos + 1L
        obj[k] <- list(parse_val())
        skip_ws()
        if (chars[[pos]] == ",") { pos <<- pos + 1L }
        else if (chars[[pos]] == "}") { pos <<- pos + 1L; return(obj) }
        else stop("Expected ',' or '}' in JSON object", call. = FALSE)
      }
    }
    if (ch == "[") {
      pos <<- pos + 1L
      arr <- list()
      skip_ws()
      if (pos <= n && chars[[pos]] == "]") { pos <<- pos + 1L; return(arr) }
      repeat {
        arr[length(arr) + 1L] <- list(parse_val())
        skip_ws()
        if (chars[[pos]] == ",") { pos <<- pos + 1L }
        else if (chars[[pos]] == "]") { pos <<- pos + 1L; return(arr) }
        else stop("Expected ',' or ']' in JSON array", call. = FALSE)
      }
    }
    if (ch == "\"") return(parse_str())
    if (ch == "t") { pos <<- pos + 4L; return(TRUE) }
    if (ch == "f") { pos <<- pos + 5L; return(FALSE) }
    if (ch == "n") { pos <<- pos + 4L; return(NULL) }
    start <- pos
    while (pos <= n && grepl("[-+0-9.eE]", chars[[pos]])) pos <<- pos + 1L
    tok <- paste0(chars[start:(pos - 1L)], collapse = "")
    if (!grepl("[.eE]", tok)) {
      iv <- suppressWarnings(as.integer(tok))
      if (!is.na(iv) && as.character(iv) == tok) return(iv)
    }
    as.numeric(tok)
  }
  parse_val()
}

oracle_load_case_file <- function(path) {
  if (!file.exists(path)) {
    stop(sprintf("Oracle case file not found: %s", path), call. = FALSE)
  }
  if (requireNamespace("jsonlite", quietly = TRUE)) {
    cf <- jsonlite::fromJSON(path, simplifyVector = FALSE)
  } else {
    txt <- paste(readLines(path, warn = FALSE, encoding = "UTF-8"), collapse = "\n")
    cf <- .oracle_parse_json(txt)
  }
  if (!is.list(cf) || is.null(cf$cases)) {
    stop(sprintf("%s: invalid oracle case file (missing `cases`)", path), call. = FALSE)
  }
  cf
}

oracle_find_case_index <- function(cf, case_id) {
  for (i in seq_along(cf$cases)) {
    if (identical(cf$cases[[i]]$id, case_id)) {
      return(i)
    }
  }
  stop(sprintf("Case id '%s' not found", case_id), call. = FALSE)
}

oracle_get_case <- function(cf, case_id) {
  cf$cases[[oracle_find_case_index(cf, case_id)]]
}

oracle_get_inputs <- function(cf, case_id) {
  c_obj <- oracle_get_case(cf, case_id)
  if (is.null(c_obj$inputs)) .oracle_empty_object() else c_obj$inputs
}

oracle_get_settings <- function(cf, case_id) {
  c_obj <- oracle_get_case(cf, case_id)
  if (is.null(c_obj$settings)) .oracle_empty_object() else c_obj$settings
}

oracle_as_num_vec <- function(x) {
  as.numeric(unlist(x, use.names = FALSE))
}

oracle_as_num_matrix <- function(x) {
  rows <- lapply(x, oracle_as_num_vec)
  do.call(rbind, rows)
}

# Wrap a scalar/vector/matrix value into a list representation ready for serialization.
.oracle_wrap_scalar_num <- function(v) {
  if (is.na(v) && !is.nan(v)) {
    return(list(non_finite = "NaN"))
  }
  if (is.nan(v)) {
    return(list(non_finite = "NaN"))
  }
  if (is.infinite(v)) {
    return(list(non_finite = if (v > 0) "+Inf" else "-Inf"))
  }
  if (v == 0) v <- 0
  v
}

oracle_encode_value <- function(val) {
  if (is.null(val)) {
    return(NULL)
  }
  if (is.matrix(val)) {
    nr <- nrow(val)
    out <- vector("list", nr)
    for (r in seq_len(nr)) {
      row_vals <- as.numeric(val[r, ])
      out[[r]] <- lapply(row_vals, .oracle_wrap_scalar_num)
    }
    return(out)
  }
  if (is.logical(val)) {
    if (length(val) == 1L) return(unname(val))
    return(as.list(unname(val)))
  }
  if (is.character(val)) {
    if (length(val) == 1L) return(unname(val))
    return(as.list(unname(val)))
  }
  if (is.integer(val)) {
    if (length(val) == 1L) {
      if (is.na(val)) return(NULL)
      return(unname(val))
    }
    return(as.list(unname(val)))
  }
  if (is.numeric(val)) {
    if (length(val) == 1L) {
      return(.oracle_wrap_scalar_num(as.numeric(val)))
    }
    return(lapply(as.numeric(val), .oracle_wrap_scalar_num))
  }
  if (is.list(val)) {
    return(lapply(val, oracle_encode_value))
  }
  stop(sprintf("Unsupported oracle value class: %s", paste(class(val), collapse = "/")), call. = FALSE)
}

oracle_set_expected <- function(cf, case_id, value, assertion_name = NULL) {
  idx <- oracle_find_case_index(cf, case_id)
  encoded <- oracle_encode_value(value)
  if (is.null(assertion_name)) {
    if ("expected" %in% names(cf$cases[[idx]])) {
      cf$cases[[idx]]["expected"] <- list(encoded)
      return(cf)
    }
    if (!is.null(cf$cases[[idx]]$assertions) && length(cf$cases[[idx]]$assertions) == 1L) {
      cf$cases[[idx]]$assertions[[1L]]["expected"] <- list(encoded)
      return(cf)
    }
    stop(sprintf("Case '%s' has multiple assertions; pass assertion_name", case_id), call. = FALSE)
  }
  assertions <- cf$cases[[idx]]$assertions
  if (is.null(assertions)) {
    stop(sprintf("Case '%s' has no assertions list for '%s'", case_id, assertion_name), call. = FALSE)
  }
  for (j in seq_along(assertions)) {
    if (identical(assertions[[j]]$name, assertion_name)) {
      cf$cases[[idx]]$assertions[[j]]["expected"] <- list(encoded)
      return(cf)
    }
  }
  stop(sprintf("Assertion '%s' not found in case '%s'", assertion_name, case_id), call. = FALSE)
}

oracle_record_versions <- function(cf, packages = character(0), extra = list()) {
  versions <- if (is.null(cf$versions)) .oracle_empty_object() else cf$versions
  versions[["R"]] <- paste(R.version$major, R.version$minor, sep = ".")
  for (pkg in packages) {
    versions[[pkg]] <- as.character(utils::packageVersion(pkg))
  }
  for (nm in names(extra)) {
    versions[[nm]] <- as.character(extra[[nm]])
  }
  ord <- order(names(versions))
  cf$versions <- versions[ord]
  cf
}

# Pure base-R deterministic JSON serializer with exact `%.17g` precision.
.oracle_json_escape <- function(s) {
  s <- gsub("\\", "\\\\", s, fixed = TRUE)
  s <- gsub("\"", "\\\"", s, fixed = TRUE)
  s <- gsub("\n", "\\n", s, fixed = TRUE)
  s <- gsub("\r", "\\r", s, fixed = TRUE)
  s <- gsub("\t", "\\t", s, fixed = TRUE)
  paste0("\"", s, "\"")
}

.oracle_to_json <- function(x, indent = 0L) {
  pad <- strrep("  ", indent)
  pad_in <- strrep("  ", indent + 1L)
  if (is.null(x)) return("null")
  if (is.logical(x) && length(x) == 1L) {
    if (is.na(x)) return("null")
    return(if (x) "true" else "false")
  }
  if (is.character(x) && length(x) == 1L) {
    return(.oracle_json_escape(x))
  }
  if (is.integer(x) && length(x) == 1L) {
    if (is.na(x)) return("null")
    return(sprintf("%d", x))
  }
  if (is.numeric(x) && length(x) == 1L) {
    if (is.nan(x) || is.na(x)) return("{\"non_finite\": \"NaN\"}")
    if (is.infinite(x)) {
      return(if (x > 0) "{\"non_finite\": \"+Inf\"}" else "{\"non_finite\": \"-Inf\"}")
    }
    if (x == 0) return("0")
    return(sprintf("%.17g", x))
  }
  if (is.list(x)) {
    nms <- names(x)
    if (!is.null(nms)) {
      if (length(x) == 0L) return("{}")
      entries <- character(length(x))
      for (i in seq_along(x)) {
        entries[[i]] <- paste0(
          pad_in, .oracle_json_escape(nms[[i]]), ": ",
          .oracle_to_json(x[[i]], indent + 1L)
        )
      }
      return(paste0("{\n", paste(entries, collapse = ",\n"), "\n", pad, "}"))
    }
    if (length(x) == 0L) return("[]")
    # Compact single-line formatting for flat scalar arrays (numbers/bools/strings).
    is_flat <- all(vapply(x, function(el) {
      is.null(el) || ((is.atomic(el) && length(el) == 1L))
    }, logical(1L)))
    if (is_flat) {
      elems <- vapply(x, function(el) .oracle_to_json(el, indent + 1L), character(1L))
      return(paste0("[", paste(elems, collapse = ", "), "]"))
    }
    elems <- vapply(x, function(el) paste0(pad_in, .oracle_to_json(el, indent + 1L)), character(1L))
    return(paste0("[\n", paste(elems, collapse = ",\n"), "\n", pad, "]"))
  }
  if (is.atomic(x) && length(x) > 1L) {
    return(.oracle_to_json(as.list(x), indent))
  }
  stop(sprintf("Cannot serialize object of class %s", paste(class(x), collapse = "/")), call. = FALSE)
}

oracle_save_case_file <- function(path, cf) {
  txt <- paste0(.oracle_to_json(cf, 0L), "\n")
  tmp <- paste0(path, ".tmp")
  con <- file(tmp, open = "wb")
  closed <- FALSE
  on.exit(if (!closed) close(con), add = TRUE)
  writeBin(charToRaw(txt), con)
  close(con)
  closed <- TRUE
  file.rename(tmp, path)
  invisible(path)
}
