//! Semantic cell formatting, full-precision readouts, and accessibility labels.

use curvebook_doc::{AnalysisKind, CiBound, PValueFormat, ResultCell, ResultSheet, ResultTab, ResultTabKind};

use crate::dialogs_canvas::ResultSheetViewState;
use crate::i18n::{tr, tr_or_fallback};

#[derive(Debug, Clone)]
pub(super) struct FormattedCellDisplay {
    pub(super) text: String,
    pub(super) is_ambiguous: bool,
    pub(super) is_significant: bool,
    pub(super) is_muted: bool,
}

pub(super) fn contains_ascii_case_insensitive(haystack: &str, needle_lower: &[u8]) -> bool {
    !needle_lower.is_empty() && haystack.as_bytes().windows(needle_lower.len()).any(|w| w.eq_ignore_ascii_case(needle_lower))
}

pub(super) fn result_cell_is_ambiguous(cell: &ResultCell, is_survival_summary: bool) -> bool {
    match cell {
        ResultCell::Empty | ResultCell::Integer(_) | ResultCell::PValue { .. } | ResultCell::Boolean(_) => false,
        ResultCell::Number { value, prefix, .. } => value.is_finite() && prefix.as_deref() == Some("~"),
        ResultCell::ConfidenceInterval { lower, upper } => !is_survival_summary && (matches!(lower, CiBound::Open) || matches!(upper, CiBound::Open)),
        ResultCell::Text(s) => {
            s.contains("???")
                || contains_ascii_case_insensitive(s, b"ambiguous")
                || contains_ascii_case_insensitive(s, b"unstable")
                || contains_ascii_case_insensitive(s, b"very wide")
                || contains_ascii_case_insensitive(s, b"not converged")
                || contains_ascii_case_insensitive(s, b"did not converge")
                || contains_ascii_case_insensitive(s, b"failed (")
        }
    }
}

pub(super) fn format_result_cell_semantic(
    cell: &ResultCell,
    p_format: PValueFormat,
    is_survival_summary: bool,
    sig_figs: Option<u8>,
) -> FormattedCellDisplay {
    format_result_cell_semantic_localized(cell, p_format, is_survival_summary, sig_figs, "en")
}

pub(super) fn format_result_cell_semantic_localized(
    cell: &ResultCell,
    p_format: PValueFormat,
    is_survival_summary: bool,
    sig_figs: Option<u8>,
    locale: &str,
) -> FormattedCellDisplay {
    format_result_cell_semantic_with_se(cell, p_format, is_survival_summary, sig_figs, None, locale)
}

pub(super) fn format_result_cell_semantic_with_se(
    cell: &ResultCell,
    p_format: PValueFormat,
    is_survival_summary: bool,
    sig_figs: Option<u8>,
    se_decimals: Option<usize>,
    locale: &str,
) -> FormattedCellDisplay {
    match cell {
        ResultCell::Empty => FormattedCellDisplay { text: String::new(), is_ambiguous: false, is_significant: false, is_muted: false },
        ResultCell::Number { value, prefix, units } => {
            if !value.is_finite() {
                // Unreached medians or undefined scalars must remain explicitly blank, never "NaN" or "0".
                return FormattedCellDisplay { text: String::new(), is_ambiguous: false, is_significant: false, is_muted: false };
            }
            let base = if let Some(d) = sig_figs {
                let mut out = String::new();
                if let Some(p) = prefix {
                    out.push_str(p);
                }
                out.push_str(&curvebook_doc::format_significant_digits(*value, d));
                if let Some(u) = units.as_deref().filter(|u| !u.is_empty()) {
                    out.push(' ');
                    out.push_str(u);
                }
                out
            } else if let Some(d) = se_decimals {
                let mut out = String::new();
                if let Some(p) = prefix {
                    out.push_str(p);
                }
                // Snap IEEE-754 near-zero floating-point noise (e.g. `4.441e-16` in Dependency /
                // Hougaard |g1|) to exact unsigned zero for fixed-decimal display (`R10.65`).
                let display_val = if d <= 10 && value.abs() < 1e-12 { 0.0 } else { *value };
                out.push_str(&curvebook_doc::format_with_decimal_places(display_val, d));
                if let Some(u) = units.as_deref().filter(|u| !u.is_empty()) {
                    out.push(' ');
                    out.push_str(u);
                }
                out
            } else {
                ResultSheetViewState::format_result_cell(cell, p_format)
            };
            let is_amb = prefix.as_deref() == Some("~");
            FormattedCellDisplay { text: base, is_ambiguous: is_amb, is_significant: false, is_muted: false }
        }
        ResultCell::Integer(n) => FormattedCellDisplay { text: n.to_string(), is_ambiguous: false, is_significant: false, is_muted: false },
        ResultCell::ConfidenceInterval { lower, upper } => {
            if matches!(lower, CiBound::Unavailable) && matches!(upper, CiBound::Unavailable) {
                FormattedCellDisplay {
                    text: tr_or_fallback(locale, "results.ci.unavailable", "Unavailable").to_owned(),
                    is_ambiguous: false,
                    is_significant: false,
                    is_muted: true,
                }
            } else if matches!(lower, CiBound::Unavailable) || matches!(upper, CiBound::Unavailable) {
                let lo = format_ci_bound_semantic_sig_se(*lower, is_survival_summary, sig_figs, se_decimals, locale);
                let hi = format_ci_bound_semantic_sig_se(*upper, is_survival_summary, sig_figs, se_decimals, locale);
                FormattedCellDisplay { text: format!("[{lo}, {hi}]"), is_ambiguous: false, is_significant: false, is_muted: true }
            } else if matches!(lower, CiBound::Open) && matches!(upper, CiBound::Open) {
                if is_survival_summary {
                    FormattedCellDisplay {
                        text: tr_or_fallback(locale, "results.ci.not_reached", "Not reached").to_owned(),
                        is_ambiguous: false,
                        is_significant: false,
                        is_muted: true,
                    }
                } else {
                    FormattedCellDisplay {
                        text: tr_or_fallback(locale, "results.ci.not_bounded", "Not bounded").to_owned(),
                        is_ambiguous: true,
                        is_significant: false,
                        is_muted: false,
                    }
                }
            } else if matches!(lower, CiBound::Open) || matches!(upper, CiBound::Open) {
                let lo = format_ci_bound_semantic_sig_se(*lower, is_survival_summary, sig_figs, se_decimals, locale);
                let hi = format_ci_bound_semantic_sig_se(*upper, is_survival_summary, sig_figs, se_decimals, locale);
                FormattedCellDisplay { text: format!("[{lo}, {hi}]"), is_ambiguous: !is_survival_summary, is_significant: false, is_muted: false }
            } else if sig_figs.is_some() || se_decimals.is_some() {
                let lo = format_ci_bound_semantic_sig_se(*lower, is_survival_summary, sig_figs, se_decimals, locale);
                let hi = format_ci_bound_semantic_sig_se(*upper, is_survival_summary, sig_figs, se_decimals, locale);
                FormattedCellDisplay { text: format!("[{lo}, {hi}]"), is_ambiguous: false, is_significant: false, is_muted: false }
            } else {
                FormattedCellDisplay {
                    text: ResultSheetViewState::format_result_cell_with_survival(cell, p_format, is_survival_summary),
                    is_ambiguous: false,
                    is_significant: false,
                    is_muted: false,
                }
            }
        }
        ResultCell::PValue { stars, .. } => {
            let text = ResultSheetViewState::format_result_cell(cell, p_format);
            let is_sig = !stars.is_empty() && stars != "ns";
            FormattedCellDisplay { text, is_ambiguous: false, is_significant: is_sig, is_muted: false }
        }
        ResultCell::Text(s) => {
            let trimmed = s.trim();
            if trimmed.contains("???") || trimmed.eq_ignore_ascii_case("Unstable") {
                FormattedCellDisplay {
                    text: tr_or_fallback(locale, "fit.ident.unstable", "Unstable").to_owned(),
                    is_ambiguous: true,
                    is_significant: false,
                    is_muted: false,
                }
            } else if trimmed.eq_ignore_ascii_case("Very wide") {
                FormattedCellDisplay {
                    text: tr_or_fallback(locale, "results.ci.very_wide", "Very wide").to_owned(),
                    is_ambiguous: true,
                    is_significant: false,
                    is_muted: false,
                }
            } else {
                let is_amb = contains_ascii_case_insensitive(trimmed, b"ambiguous")
                    || contains_ascii_case_insensitive(trimmed, b"unstable")
                    || contains_ascii_case_insensitive(trimmed, b"very wide")
                    || contains_ascii_case_insensitive(trimmed, b"not converged")
                    || contains_ascii_case_insensitive(trimmed, b"did not converge")
                    || contains_ascii_case_insensitive(trimmed, b"failed (");
                FormattedCellDisplay { text: s.clone(), is_ambiguous: is_amb, is_significant: false, is_muted: false }
            }
        }
        ResultCell::Boolean(b) => {
            FormattedCellDisplay { text: String::from(if *b { "Yes" } else { "No" }), is_ambiguous: false, is_significant: false, is_muted: false }
        }
    }
}

pub(super) fn format_ci_bound_semantic_sig_se(
    bound: CiBound,
    is_survival_summary: bool,
    sig_figs: Option<u8>,
    se_decimals: Option<usize>,
    locale: &str,
) -> String {
    match bound {
        CiBound::Finite(v) if v.is_finite() => match (sig_figs, se_decimals) {
            (Some(d), _) => curvebook_doc::format_significant_digits(v, d),
            (None, Some(d)) => curvebook_doc::format_with_decimal_places(v, d),
            (None, None) => crate::dialogs_canvas::format_compact_f64(v),
        },
        CiBound::Finite(_) | CiBound::Open => {
            if is_survival_summary {
                tr_or_fallback(locale, "results.ci.not_reached", "Not reached").to_owned()
            } else {
                tr_or_fallback(locale, "results.ci.unbounded", "unbounded").to_owned()
            }
        }
        CiBound::Unavailable => tr_or_fallback(locale, "results.ci.unavailable", "Unavailable").to_owned(),
    }
}

/// Format `cell` identically to how [`super::render_results_view_for_sheet`] displays it on screen.
#[must_use]
pub fn format_result_cell_display_text(cell: &ResultCell, rs: &ResultSheet, tab: &ResultTab) -> String {
    let is_survival_summary = matches!(rs.analysis.kind, AnalysisKind::Survival(_)) && matches!(tab.kind, ResultTabKind::MainSummary);
    let sig_figs = rs.analysis.kind.output_significant_digits();
    format_result_cell_semantic(cell, rs.analysis.p_value_format, is_survival_summary, sig_figs).text
}

/// Format `cell` display text reusing `buf` (zero-alloc for text, boolean, integer, and empty cells).
pub fn format_result_cell_display_text_into<'a>(
    cell: &'a ResultCell,
    rs: &ResultSheet,
    tab: &ResultTab,
    locale: &str,
    se_decimals: Option<usize>,
    buf: &'a mut String,
) -> &'a str {
    match cell {
        ResultCell::Empty => "",
        ResultCell::Boolean(b) => {
            if *b {
                "Yes"
            } else {
                "No"
            }
        }
        ResultCell::Integer(n) => {
            buf.clear();
            let _ = std::fmt::Write::write_fmt(buf, format_args!("{n}"));
            buf.as_str()
        }
        ResultCell::Text(s) => {
            let trimmed = s.trim();
            if trimmed.contains("???") || trimmed.eq_ignore_ascii_case("Unstable") {
                tr_or_fallback(locale, "fit.ident.unstable", "Unstable")
            } else if trimmed.eq_ignore_ascii_case("Very wide") {
                tr_or_fallback(locale, "results.ci.very_wide", "Very wide")
            } else {
                s.as_str()
            }
        }
        ResultCell::Number { value, .. } if !value.is_finite() => "",
        _ => {
            buf.clear();
            let is_survival_summary = matches!(rs.analysis.kind, AnalysisKind::Survival(_)) && matches!(tab.kind, ResultTabKind::MainSummary);
            let sig_figs = rs.analysis.kind.output_significant_digits();
            let text = format_result_cell_semantic_with_se(cell, rs.analysis.p_value_format, is_survival_summary, sig_figs, se_decimals, locale).text;
            buf.push_str(&text);
            buf.as_str()
        }
    }
}

pub(super) fn tab_contains_ambiguity(tab: &ResultTab, _p_format: PValueFormat, is_survival_summary: bool) -> bool {
    tab.rows.iter().any(|row| row.iter().any(|cell| result_cell_is_ambiguous(cell, is_survival_summary)))
}

pub(super) fn diagnostic_metric_summary(locale: &str, label: &str) -> Option<&'static str> {
    let trimmed = label.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.contains("hougaard") || lower.contains("|g1|") {
        Some(tr_or_fallback(locale, "results.diag.hougaard.summary", "Curvature |g1|: < 0.1 linear; > 1.0 skewed"))
    } else if lower == "dependency" || lower == "parameter dependency" {
        Some(tr_or_fallback(locale, "results.diag.dependency.summary", "Parameter collinearity (0 to 1): > 0.99 signals redundant parameters"))
    } else if lower == "sy.x" {
        Some(tr_or_fallback(locale, "results.diag.syx.summary", "Residual standard deviation around fitted curve; lower means closer fit"))
    } else if lower == "aicc" {
        Some(tr_or_fallback(locale, "results.diag.aicc.summary", "Corrected Akaike criterion balancing fit and parameters; lower is better"))
    } else if lower == "bic" {
        Some(tr_or_fallback(locale, "results.diag.bic.summary", "Bayesian criterion penalizing extra parameters; lower is better"))
    } else if lower == "confidence interval" || lower == "ci" || lower.ends_with("% ci") {
        Some(tr(locale, "results.diag.ci.summary"))
    } else if lower.starts_with("pseudo r") {
        Some(tr(locale, "results.diag.pseudo_r2.summary"))
    } else if trimmed == "R²" || lower == "r^2" || lower == "r squared" || lower == "adj. r²" || lower == "adjusted r-squared" {
        Some(tr(locale, "results.diag.r2.summary"))
    } else if lower == "vif" {
        Some(tr_or_fallback(locale, "results.diag.vif.summary", "Variance inflation factor: < 5 low collinearity; > 10 severe overlap"))
    } else if lower == "std. error" || lower == "se" || lower == "std. error of mean" {
        Some(tr_or_fallback(locale, "results.diag.se.summary", "Standard error measuring uncertainty of the parameter estimate"))
    } else if lower.starts_with("p value") || lower == "g-g p" || lower == "h-f p" {
        Some(tr(locale, "results.diag.pvalue.summary"))
    } else {
        None
    }
}

pub(super) fn format_full_precision_scalar(value: f64) -> String {
    if !value.is_finite() {
        return String::new();
    }
    if value == 0.0 {
        return String::from("0");
    }
    let abs_v = value.abs();
    if (1e-4..1e12).contains(&abs_v) {
        let s = curvebook_doc::format_significant_digits(value, 12);
        if s.contains('.') && !s.contains('e') && !s.contains('E') {
            return s.trim_end_matches('0').trim_end_matches('.').to_owned();
        }
        return s;
    }
    format!("{value:.10e}")
}

fn parse_localized_display_number(raw: &str, preset: &crate::i18n::LocalePreset) -> Option<f64> {
    let normalized = raw.trim().replace('\u{2212}', "-");
    crate::grid_view::parse_localized_number_input(&normalized, preset).filter(|v| v.is_finite())
}

fn localize_full_precision_scalar(raw: &str, preset: &crate::i18n::LocalePreset) -> String {
    if preset.decimal_separator == ',' { raw.replace('.', ",") } else { raw.to_owned() }
}

pub(super) fn full_precision_detail_for_cell(cell: &ResultCell, disp_text: &str, locale: &str, preset: &crate::i18n::LocalePreset) -> Option<String> {
    match cell {
        ResultCell::Number { value, prefix, units } if value.is_finite() => {
            let full_raw_ascii = format_full_precision_scalar(*value);
            if full_raw_ascii.is_empty() {
                return None;
            }
            let full_raw = localize_full_precision_scalar(&full_raw_ascii, preset);
            let mut full_disp = String::new();
            if let Some(p) = prefix {
                full_disp.push_str(p);
            }
            full_disp.push_str(&full_raw);
            if let Some(u) = units.as_deref().filter(|u| !u.is_empty()) {
                full_disp.push(' ');
                full_disp.push_str(u);
            }
            let rounded_by_text = full_disp != disp_text.trim() && {
                let core = disp_text.trim().trim_prefix('~');
                let numeric_head = core.split_whitespace().next().unwrap_or(core);
                parse_localized_display_number(numeric_head, preset).is_none_or(|parsed| (parsed - *value).abs() > value.abs() * 1e-12)
            };
            if rounded_by_text {
                let lbl = tr_or_fallback(locale, "results.cell.full_precision", "Full precision");
                Some(format!("{lbl}: {full_disp}"))
            } else {
                None
            }
        }
        ResultCell::PValue { raw, .. } if raw.is_finite() => {
            let full_raw = localize_full_precision_scalar(&format_full_precision_scalar(*raw), preset);
            let same = parse_localized_display_number(disp_text.trim(), preset).is_some_and(|p| (p - *raw).abs() <= raw.abs() * 1e-12);
            if !same && full_raw != disp_text.trim() {
                let lbl = tr_or_fallback(locale, "results.cell.full_precision", "Full precision");
                Some(format!("{lbl}: {full_raw}"))
            } else {
                None
            }
        }
        ResultCell::ConfidenceInterval { lower, upper } => {
            let (CiBound::Finite(lo), CiBound::Finite(hi)) = (lower, upper) else {
                return None;
            };
            if !lo.is_finite() || !hi.is_finite() {
                return None;
            }
            let lo_s = localize_full_precision_scalar(&format_full_precision_scalar(*lo), preset);
            let hi_s = localize_full_precision_scalar(&format_full_precision_scalar(*hi), preset);
            let full_ci = format!("[{lo_s}, {hi_s}]");
            if full_ci != disp_text.trim() {
                let lbl = tr_or_fallback(locale, "results.cell.full_precision", "Full precision");
                Some(format!("{lbl}: {full_ci}"))
            } else {
                None
            }
        }
        _ => None,
    }
}

pub(super) fn hougaard_band_note(cell: &ResultCell) -> Option<&'static str> {
    let ResultCell::Number { value, .. } = cell else {
        return None;
    };
    if !value.is_finite() {
        return None;
    }
    let abs_g1 = value.abs();
    if abs_g1 < 0.1 {
        Some("|g1| < 0.1: close-to-linear asymptotic CI behavior")
    } else if abs_g1 <= 1.0 {
        Some("0.1 <= |g1| <= 1.0: moderate parameter nonlinearity")
    } else {
        Some("|g1| > 1.0: strong nonlinearity; symmetric CI is skewed")
    }
}

pub(super) fn is_fdr_q_label(label: &str) -> bool {
    let lower = label.trim().to_ascii_lowercase();
    lower == "q"
        || lower.starts_with("q ")
        || lower.starts_with("q-")
        || lower.starts_with("q(")
        || lower.contains("q value")
        || lower.contains("q-value")
        || lower.contains("adjusted q")
        || lower.contains("fdr")
        || lower.contains("bky decision")
}

const fn analysis_uses_fdr(kind: &AnalysisKind) -> bool {
    match kind {
        AnalysisKind::PValueStack(s) => s.method.is_fdr(),
        AnalysisKind::MultipleRowTTests(s) => s.multiplicity.method.is_fdr(),
        AnalysisKind::OneWayAnova(s) => s.multiplicity.method.is_fdr(),
        AnalysisKind::Ancova(s) => s.multiplicity.method.is_fdr(),
        AnalysisKind::FactorialAnova(s) => s.multiplicity.method.is_fdr(),
        AnalysisKind::NestedComparison(s) => s.multiplicity.method.is_fdr(),
        AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => multiplicity.method.is_fdr(),
        _ => false,
    }
}

pub(super) fn is_fdr_or_bky_result_cell(rs: &ResultSheet, col_hdr: &str, row_lbl: &str, r_idx: usize) -> bool {
    if is_fdr_q_label(col_hdr) || is_fdr_q_label(row_lbl) {
        return true;
    }
    let is_ambiguous_p_or_q_field = col_hdr.to_ascii_lowercase().contains("p / q") || row_lbl.to_ascii_lowercase().contains("p / q");
    if !is_ambiguous_p_or_q_field {
        return false;
    }
    analysis_uses_fdr(&rs.analysis.kind)
        || rs.pairwise_comparisons.get(r_idx).is_some_and(|c| c.is_fdr_q)
        || (!rs.pairwise_comparisons.is_empty() && rs.pairwise_comparisons.iter().all(|c| c.is_fdr_q))
}

/// Format the Shannon information / surprisal S-value (`s = -log2(p)` bits) for a
/// [`ResultCell::PValue`] hover tooltip (Greenland 2019; Rafi & Greenland 2020).
///
/// Returns `None` for non-`PValue` cells, out-of-range/non-finite probabilities, or FDR *q*-value
/// columns (a *q*-value is an estimated false discovery rate rather than a tail probability).
pub(super) fn pvalue_s_value_note_with_decimal(cell: &ResultCell, col_hdr: &str, row_lbl: &str, dec: char) -> Option<String> {
    let ResultCell::PValue { raw, .. } = cell else {
        return None;
    };
    if !raw.is_finite() || *raw < 0.0 || *raw > 1.0 || is_fdr_q_label(col_hdr) || is_fdr_q_label(row_lbl) {
        return None;
    }
    if *raw == 0.0 {
        return Some(String::from("S = ∞ bits"));
    }
    let s = (-raw.log2()).max(0.0);
    let formatted = if dec == ',' { format!("{s:.1}").replace('.', ",") } else { format!("{s:.1}") };
    Some(format!("S = {formatted} bits"))
}

#[cfg(test)]
pub(super) fn pvalue_s_value_note(cell: &ResultCell, col_hdr: &str, row_lbl: &str, locale: &str) -> Option<String> {
    pvalue_s_value_note_with_decimal(cell, col_hdr, row_lbl, crate::i18n::LocalePreset::for_locale(locale).decimal_separator)
}

/// Format the accessible AccessKit label for a results table cell combining column header,
/// row label, and formatted cell value (`R10.56`).
#[must_use]
pub fn format_result_cell_accessible_label(col_hdr: &str, row_lbl: &str, value_text: &str, r_idx: usize, c_idx: usize) -> String {
    let col_trimmed = col_hdr.trim();
    let row_trimmed = row_lbl.trim();
    let val_trimmed = value_text.trim();
    let col_part = if col_trimmed.is_empty() { format!("Col {}", c_idx + 1) } else { col_trimmed.to_owned() };
    let row_part = if row_trimmed.is_empty() { format!("Row {}", r_idx + 1) } else { row_trimmed.to_owned() };
    if val_trimmed.is_empty() { format!("{col_part}, {row_part}") } else { format!("{col_part}, {row_part}: {val_trimmed}") }
}
