//! Diagnostic assumption banner synthesis and non-linear convergence/ambiguity summaries.

use curvebook_doc::{ChecklistItem, ChecklistStatus, ResultSheet, ResultTabKind, SheetId};
use serde::{Deserialize, Serialize};

/// Match `needle` inside lowercase `haystack` with ASCII word boundaries on both ends when the
/// needle starts/ends with an ASCII alphanumeric character (`CB-1939`: prevents `"ties"` matching `"probabilities"`).
fn contains_keyword_bounded(haystack: &str, needle: &str) -> bool {
    let bytes = haystack.as_bytes();
    let n_bytes = needle.as_bytes();
    if n_bytes.is_empty() || n_bytes.len() > bytes.len() {
        return false;
    }
    let check_left = n_bytes.first().is_some_and(u8::is_ascii_alphanumeric);
    let check_right = n_bytes.last().is_some_and(u8::is_ascii_alphanumeric);
    let mut start = 0usize;
    while let Some(rel) = haystack.get(start..).and_then(|s| s.find(needle)) {
        let pos = start + rel;
        let end = pos + n_bytes.len();
        let left_ok = !check_left || pos == 0 || !bytes.get(pos - 1).is_some_and(u8::is_ascii_alphanumeric);
        let right_ok = !check_right || end == bytes.len() || !bytes.get(end).is_some_and(u8::is_ascii_alphanumeric);
        if left_ok && right_ok {
            return true;
        }
        start = pos + 1;
    }
    false
}

/// Whether a [`ChecklistStatus::Info`] item reports an inconclusive check or small-sample/asymptotic limitation.
#[must_use]
pub(crate) fn is_inconclusive_info_item(item: &ChecklistItem) -> bool {
    if item.status != ChecklistStatus::Info || item.assumption == "Null hypothesis and supporting assumptions" {
        return false;
    }
    // Details-drawer-only universal caveats (SP7.5 / SP8.3 / SP10.1) must never raise a result-sheet banner.
    // Calibrated residual-normality rejections use `ChecklistStatus::Warn` directly (`DP5`); `Info` entries
    // for residual normality are non-rejections, inapplicable non-Gaussian GLMs, or caveats for the drawer.
    if matches!(item.assumption.as_str(), "Uncheckable assumptions" | "Small-sample note (n <= 5)" | "Residual normality (Shapiro-Wilk)") {
        return false;
    }
    // Routine non-rejecting assumption checks (SP7.3) use `ChecklistStatus::Info` with a low-power
    // disclaimer so they never claim confirmation; per SP10.1 those universal caveats belong in the
    // Interpret details drawer rather than popping a bottom banner on every clean result.
    if item.explanation.trim_start().to_ascii_lowercase().starts_with("no violation detected") {
        return false;
    }
    let combined = format!("{} {}", item.assumption, item.explanation).to_ascii_lowercase();
    [
        "small",
        "n <",
        "n=",
        "inconclusive",
        "underpowered",
        "low power",
        "asymptotic",
        "expected <",
        "sparse",
        "ties",
        "unbalanced",
        "too few",
        "insufficient",
        "cannot test",
        "not enough",
        "normality test",
    ]
    .iter()
    .any(|kw| contains_keyword_bounded(&combined, kw))
}

/// Default canonical shortcut for `ui.editParams.open` (`Change Analysis Parameters...`).
pub const DEFAULT_EDIT_PARAMS_SHORTCUT: &str = "Cmd+Shift+R";

/// Format statistical limitations strictly as neutral diagnostics without recommending alternative
/// tests, data transforms, or outlier exclusion (`QOL-7` policy).
#[must_use]
pub(crate) fn sanitize_diagnostics_only_text(item: &ChecklistItem) -> String {
    sanitize_diagnostics_only_text_for_shortcut(item, DEFAULT_EDIT_PARAMS_SHORTCUT)
}

/// Format statistical limitations strictly as neutral diagnostics using the caller's platform-formatted
/// shortcut for `ui.editParams.open` (`R20.13`).
#[must_use]
pub fn sanitize_diagnostics_only_text_for_shortcut(item: &ChecklistItem, edit_params_combo: &str) -> String {
    let raw = item.explanation.trim();
    if raw.is_empty() {
        let status_label = match item.status {
            curvebook_doc::ChecklistStatus::Pass | curvebook_doc::ChecklistStatus::Info => "Info",
            curvebook_doc::ChecklistStatus::Warn => "Warning",
            curvebook_doc::ChecklistStatus::Violated => "Violated",
        };
        return format!("Diagnostic status for {} ({status_label}); inspect the Diagnostics tab on this result sheet.", item.assumption);
    }
    let lower = raw.to_ascii_lowercase();
    let prescriptive = [
        "recommend",
        "consider ",
        "consider running",
        "consider switching",
        "switch to",
        "re-run with",
        "use welch",
        "use mann",
        "use kruskal",
        "use wilcoxon",
        "use friedman",
        "apply ",
        "transform ",
        "exclude ",
        "remove outlier",
    ]
    .iter()
    .any(|kw| lower.contains(kw));
    if prescriptive {
        let metric_part = item.diagnostic_metric.as_deref().map(|m| format!(" ({m})")).unwrap_or_default();
        let plat_sc = crate::shortcut_format::format_shortcut_for_platform(edit_params_combo);
        let shortcut_suffix = if plat_sc.is_empty() { String::from("explicitly") } else { format!("explicitly via {plat_sc}") };
        return format!(
            "{} flagged {}{}: statistical assumptions may not hold as tested; review the diagnostic tabs on this result sheet or adjust parameters {shortcut_suffix}.",
            item.assumption,
            match item.status {
                ChecklistStatus::Violated => "violation",
                ChecklistStatus::Warn => "caution",
                ChecklistStatus::Info | ChecklistStatus::Pass => "an inconclusive or small-sample limitation",
            },
            metric_part
        );
    }
    raw.to_owned()
}

// ============================================================================
// QOL-1 / QOL-3 / QOL-4 / QOL-7 / QOL-8 Dialog & Workspace Models
// ============================================================================

/// Non-prescriptive assumption diagnostic strip displayed above a [`ResultSheet`] (`QOL-7`).
///
/// Surfaces checked assumptions, numeric diagnostic metrics, statistical/sample-size limitations,
/// and detail-tab navigation links on the *same* [`ResultSheet`] without prescribing alternative
/// tests, data transforms, or outlier exclusion, and never creates sibling sheets automatically.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssumptionDiagnosticBanner {
    pub source_result_id: SheetId,
    pub severity: ChecklistStatus,
    pub summary: String,
    pub diagnostic_metric: Option<String>,
    pub limitation_note: String,
    pub detail_tab_ids: Vec<String>,
}

const fn checklist_severity_rank(status: ChecklistStatus) -> u8 {
    match status {
        ChecklistStatus::Violated => 3,
        ChecklistStatus::Warn => 2,
        ChecklistStatus::Info => 1,
        ChecklistStatus::Pass => 0,
    }
}

fn is_control_normalised_one_sample_item(item: &curvebook_doc::ChecklistItem) -> bool {
    item.status == ChecklistStatus::Info && item.diagnostic_metric.as_deref() == Some("ControlNormalisedOneSample")
}

fn is_flagged_checklist_item(item: &curvebook_doc::ChecklistItem) -> bool {
    matches!(item.status, ChecklistStatus::Violated | ChecklistStatus::Warn)
        || is_inconclusive_info_item(item)
        || is_control_normalised_one_sample_item(item)
}

struct NlBannerInput<'a> {
    headline: String,
    primary: Option<&'a curvebook_doc::ChecklistItem>,
    fallback_note: Option<String>,
    extras: &'a [&'a curvebook_doc::ChecklistItem],
    default_severity: ChecklistStatus,
}

impl AssumptionDiagnosticBanner {
    /// Derive a strictly diagnostics-only banner from `rs` (`Violated`, `Warn`,
    /// inconclusive/small-sample `Info`, or ambiguous/unbounded nonlinear-fit cells).
    #[must_use]
    pub fn from_result(rs: &ResultSheet) -> Option<Self> {
        Self::from_result_localized(rs, "en")
    }

    /// Derive a strictly diagnostics-only banner from `rs` with localized nonlinear-fit dataset copy.
    #[must_use]
    pub fn from_result_localized(rs: &ResultSheet, locale: &str) -> Option<Self> {
        let mut detail_tab_ids: Vec<String> = rs
            .tabs
            .iter()
            .filter(|tab| {
                matches!(
                    tab.kind,
                    ResultTabKind::Diagnostics
                        | ResultTabKind::NormalQq
                        | ResultTabKind::Residuals
                        | ResultTabKind::CovarianceMatrix
                        | ResultTabKind::LogMinusLog
                )
            })
            .map(|tab| tab.id.clone())
            .collect();
        if detail_tab_ids.is_empty() {
            detail_tab_ids = rs.tabs.iter().map(|tab| tab.id.clone()).collect();
        }

        let flagged_items: Vec<&curvebook_doc::ChecklistItem> = rs.checklist.iter().filter(|c| is_flagged_checklist_item(c)).collect();
        if matches!(rs.analysis.kind, curvebook_doc::AnalysisKind::NonlinearRegression(_)) {
            return Self::from_nonlinear_result_localized(rs, locale, &flagged_items, detail_tab_ids);
        }
        Self::build_standard(rs, locale, &flagged_items, detail_tab_ids)
    }

    fn build_standard(rs: &ResultSheet, locale: &str, flagged_items: &[&curvebook_doc::ChecklistItem], detail_tab_ids: Vec<String>) -> Option<Self> {
        let flagged = flagged_items.iter().copied().max_by_key(|c| checklist_severity_rank(c.status))?;
        if is_control_normalised_one_sample_item(flagged) {
            let title =
                crate::i18n::tr_or_fallback(locale, "results.banner.control_normalised_one_sample_title", "Control-normalised one-sample test");
            let note = crate::i18n::tr_or_fallback(
                locale,
                "results.banner.control_normalised_one_sample_note",
                "The control's own variation isn't in this test. Comparing with the control directly would include it.",
            );
            let summary = if flagged_items.len() > 1 { format!("{title} ({} notes)", flagged_items.len()) } else { title.to_owned() };
            return Some(Self {
                source_result_id: rs.id.clone(),
                severity: ChecklistStatus::Info,
                summary,
                diagnostic_metric: flagged.diagnostic_metric.clone(),
                limitation_note: note.to_owned(),
                detail_tab_ids,
            });
        }
        let status_label = match flagged.status {
            ChecklistStatus::Violated => "assumption violated",
            ChecklistStatus::Warn => "assumption warning",
            ChecklistStatus::Info => "inconclusive / sample-size limitation",
            ChecklistStatus::Pass => "informational",
        };
        let summary = if flagged_items.len() > 1 {
            format!("{} ({status_label}; {} checks flagged)", flagged.assumption, flagged_items.len())
        } else {
            format!("{} ({status_label})", flagged.assumption)
        };
        Some(Self {
            source_result_id: rs.id.clone(),
            severity: flagged.status,
            summary,
            diagnostic_metric: flagged.diagnostic_metric.clone(),
            limitation_note: sanitize_diagnostics_only_text(flagged),
            detail_tab_ids,
        })
    }

    fn build_nl_banner(
        rs: &ResultSheet,
        locale: &str,
        flagged_items: &[&curvebook_doc::ChecklistItem],
        detail_tab_ids: Vec<String>,
        input: NlBannerInput<'_>,
    ) -> Self {
        let summary = if input.extras.is_empty() {
            input.headline
        } else {
            let extra_names: Vec<&str> = input.extras.iter().map(|c| c.assumption.as_str()).collect();
            let also_lbl = crate::i18n::tr_or_fallback(locale, "results.banner.also_warning", "Also");
            format!("{} {also_lbl}: {}.", input.headline, extra_names.join("; "))
        };
        let severity = flagged_items
            .iter()
            .map(|c| c.status)
            .max_by_key(|&s| checklist_severity_rank(s))
            .filter(|s| matches!(s, ChecklistStatus::Violated | ChecklistStatus::Warn))
            .unwrap_or(input.default_severity);
        let diagnostic_metric =
            input.primary.and_then(|c| c.diagnostic_metric.clone()).or_else(|| input.extras.iter().find_map(|c| c.diagnostic_metric.clone()));
        let mut notes = Vec::new();
        if let Some(item) = input.primary {
            let note = sanitize_diagnostics_only_text(item);
            if !note.is_empty() {
                notes.push(note);
            }
        } else if let Some(note) = input.fallback_note {
            notes.push(note);
        }
        for item in input.extras {
            let note = sanitize_diagnostics_only_text(item);
            if !note.is_empty() {
                notes.push(format!("{}: {note}", item.assumption));
            }
        }
        Self { source_result_id: rs.id.clone(), severity, summary, diagnostic_metric, limitation_note: notes.join(" "), detail_tab_ids }
    }

    fn from_nonlinear_result_localized(
        rs: &ResultSheet,
        locale: &str,
        flagged_items: &[&curvebook_doc::ChecklistItem],
        detail_tab_ids: Vec<String>,
    ) -> Option<Self> {
        let conv_item = flagged_items.iter().copied().find(|c| c.assumption == "Solver convergence");
        let ident_item = flagged_items.iter().copied().find(|c| c.assumption.starts_with("Parameter identifiability"));
        let boundary_item = flagged_items.iter().copied().find(|c| c.assumption == "Constraint boundary reached");
        let other_items: Vec<&curvebook_doc::ChecklistItem> = flagged_items
            .iter()
            .copied()
            .filter(|c| {
                c.assumption != "Solver convergence"
                    && !c.assumption.starts_with("Parameter identifiability")
                    && c.assumption != "Constraint boundary reached"
            })
            .collect();

        if conv_item.is_some() || rs.fitted_curves.iter().any(|c| !c.converged) {
            let mut extras = Vec::new();
            if let Some(id_item) = ident_item {
                extras.push(id_item);
            }
            if let Some(b_item) = boundary_item {
                extras.push(b_item);
            }
            extras.extend(other_items.iter().copied());
            return Some(Self::build_nl_banner(
                rs,
                locale,
                flagged_items,
                detail_tab_ids,
                NlBannerInput {
                    headline: format_nl_convergence_headline(rs, conv_item),
                    primary: conv_item,
                    fallback_note: None,
                    extras: &extras,
                    default_severity: ChecklistStatus::Violated,
                },
            ));
        }

        let ident_is_ambiguous = ident_item.is_some_and(|item| {
            item.assumption.contains("Ambiguous")
                || ["ambiguous", "unbounded", "redundant", "unstable"].iter().any(|kw| contains_ascii_ci(&item.explanation, kw))
        });

        let has_non_boundary_ambig = ident_is_ambiguous || result_sheet_has_non_boundary_ambiguous_nl_cells(rs, boundary_item);

        if let Some(b_item) = boundary_item
            && !has_non_boundary_ambig
        {
            let has_open_ci = result_sheet_has_open_ci_cells(rs);
            let params = b_item.diagnostic_metric.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("parameter");
            let headline = if has_open_ci {
                crate::i18n::tr_or_fallback(
                    locale,
                    "results.banner.boundary_hit_ci",
                    "Constraint boundary reached ({params}): profile-likelihood CI is bounded by an active constraint.",
                )
                .replace("{params}", params)
            } else {
                crate::i18n::tr_or_fallback(
                    locale,
                    "results.banner.boundary_hit_estimate",
                    "Constraint boundary reached ({params}): parameter estimate is pinned at an active constraint.",
                )
                .replace("{params}", params)
            };
            return Some(Self::build_nl_banner(
                rs,
                locale,
                flagged_items,
                detail_tab_ids,
                NlBannerInput { headline, primary: Some(b_item), fallback_note: None, extras: &other_items, default_severity: ChecklistStatus::Warn },
            ));
        }

        if ident_is_ambiguous || result_sheet_has_ambiguous_nl_cells(rs) {
            let mut extras = Vec::new();
            if let Some(b_item) = boundary_item {
                extras.push(b_item);
            }
            extras.extend(other_items.iter().copied());
            let fallback_note = crate::i18n::tr_or_fallback(
                locale,
                "results.banner.ambiguous_summary",
                "Ambiguous / unbounded fit: profile-likelihood bounds did not close or parameters are unstable.",
            )
            .to_owned();
            return Some(Self::build_nl_banner(
                rs,
                locale,
                flagged_items,
                detail_tab_ids,
                NlBannerInput {
                    headline: format_nl_ambiguity_headline(rs, ident_item, locale),
                    primary: ident_item,
                    fallback_note: Some(fallback_note),
                    extras: &extras,
                    default_severity: ChecklistStatus::Warn,
                },
            ));
        }

        Self::build_standard(rs, locale, flagged_items, detail_tab_ids)
    }

    /// Preferred same-sheet diagnostic detail tab ID (`Diagnostics`, `NormalQq`, `Residuals`, ...).
    #[must_use]
    pub fn preferred_diagnostic_tab_id(&self) -> Option<&str> {
        self.detail_tab_ids.first().map(String::as_str)
    }

    /// Single-line diagnostics-only banner text rendered above the result sheet grid.
    #[must_use]
    pub fn format_banner_line(&self) -> String {
        match &self.diagnostic_metric {
            Some(metric) => format!("! {} [{}]: {} — Inspect Diagnostics", self.summary, metric, self.limitation_note),
            None => format!("! {}: {} — Inspect Diagnostics", self.summary, self.limitation_note),
        }
    }
}

fn contains_ascii_ci(haystack: &str, needle_lower: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle_lower.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

fn is_ambiguous_nl_cell(cell: &curvebook_doc::ResultCell) -> bool {
    match cell {
        curvebook_doc::ResultCell::ConfidenceInterval { lower, upper } => {
            matches!(lower, curvebook_doc::CiBound::Open) || matches!(upper, curvebook_doc::CiBound::Open)
        }
        curvebook_doc::ResultCell::Text(s) => {
            s.contains("???") || contains_ascii_ci(s, "ambiguous") || contains_ascii_ci(s, "unstable") || contains_ascii_ci(s, "very wide")
        }
        _ => false,
    }
}

pub(crate) fn result_sheet_has_ambiguous_nl_cells(rs: &ResultSheet) -> bool {
    rs.tabs.iter().any(|tab| tab.rows.iter().any(|row| row.iter().any(is_ambiguous_nl_cell)))
}

fn result_sheet_has_open_ci_cells(rs: &ResultSheet) -> bool {
    rs.tabs.iter().any(|tab| {
        tab.rows.iter().any(|row| {
            row.iter().any(|cell| {
                matches!(
                    cell,
                    curvebook_doc::ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Open, .. }
                        | curvebook_doc::ResultCell::ConfidenceInterval { upper: curvebook_doc::CiBound::Open, .. }
                )
            })
        })
    })
}

fn result_sheet_has_non_boundary_ambiguous_nl_cells(rs: &ResultSheet, boundary_item: Option<&curvebook_doc::ChecklistItem>) -> bool {
    let hit_labels: Vec<&str> = boundary_item
        .and_then(|item| item.diagnostic_metric.as_deref())
        .map(|s| s.split(',').map(str::trim).filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();
    for tab in &rs.tabs {
        for (r_idx, row) in tab.rows.iter().enumerate() {
            let row_label = tab.row_labels.get(r_idx).map(String::as_str).unwrap_or("");
            let row_is_boundary_hit = hit_labels.contains(&row_label);
            for cell in row {
                match cell {
                    curvebook_doc::ResultCell::Text(s)
                        if s.contains("???")
                            || contains_ascii_ci(s, "ambiguous")
                            || contains_ascii_ci(s, "unstable")
                            || contains_ascii_ci(s, "very wide") =>
                    {
                        return true;
                    }
                    curvebook_doc::ResultCell::ConfidenceInterval { lower, upper }
                        if (matches!(lower, curvebook_doc::CiBound::Open) || matches!(upper, curvebook_doc::CiBound::Open))
                            && !row_is_boundary_hit =>
                    {
                        return true;
                    }
                    _ => {}
                }
            }
        }
    }
    false
}

fn is_generic_metric_col_header(hdr: &str) -> bool {
    let lower = hdr.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    const EXACT_OR_PREFIX_METRICS: &[&str] = &[
        "se",
        "df",
        "r2",
        "r²",
        "value",
        "values",
        "status",
        "note",
        "notes",
        "term",
        "estimate",
        "comparison",
        "comparisons",
        "metric",
        "group",
        "summary",
        "lower",
        "upper",
        "dependency",
    ];
    if EXACT_OR_PREFIX_METRICS.iter().any(|&exact| lower == exact) {
        return true;
    }
    const MULTIWORD_METRICS: &[&str] = &[
        "best-fit",
        "std. error",
        "std error",
        "confidence interval",
        "95% ci",
        "90% ci",
        "99% ci",
        "ci (",
        "profile",
        "p value",
        "p-value",
        "r squared",
        "aicc",
        "sum of squares",
        "sy.x",
        "dataset",
        "parameter",
        "metric",
        "ambiguous",
        "hougaard",
        "identifiability",
    ];
    if MULTIWORD_METRICS.iter().any(|term| lower.contains(term)) {
        return true;
    }
    // Check whole alphanumeric tokens for short abbreviations (`se`, `df`, `r2`) so
    // `"Mean (SE)"` or `"Est. Value"` matches while `"Dose"`, `"Response"`, `"Baseline"` do not.
    lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|tok| matches!(tok, "se" | "df" | "r2" | "ci" | "sd" | "sem"))
}

fn format_nl_convergence_headline(rs: &ResultSheet, conv_item: Option<&curvebook_doc::ChecklistItem>) -> String {
    if let Some(item) = conv_item {
        let trimmed = item.explanation.trim();
        if let Some(rest) = trimmed.strip_prefix("Did not converge in ")
            && let Some((prefix, _)) = rest.split_once(").")
        {
            return format!("Did not converge in {prefix}).");
        }
        if let Some(metric) = item.diagnostic_metric.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            return format!("Did not converge: {metric}.");
        }
    }
    let total = rs.fitted_curves.len();
    let failed_count = rs.fitted_curves.iter().filter(|c| !c.converged).count();
    if failed_count > 0 && total > 1 {
        let gof_headers = rs.tabs.iter().find(|t| t.id == "nonlinear_gof").map(|t| t.column_headers.as_slice());
        let names: Vec<String> = rs
            .fitted_curves
            .iter()
            .enumerate()
            .filter(|(_, fc)| !fc.converged)
            .map(|(i, fc)| {
                gof_headers
                    .filter(|h| h.len() == total)
                    .and_then(|h| h.get(i))
                    .cloned()
                    .unwrap_or_else(|| format!("DS{}", fc.data_set_index.saturating_add(1)))
            })
            .collect();
        let shown = if let Some(head) = names.get(..4)
            && names.len() > 4
        {
            format!("{}, …", head.join(", "))
        } else {
            names.join(", ")
        };
        return format!("Did not converge in {failed_count} of {total} datasets ({shown}).");
    }
    String::from("Nonlinear fit did not converge.")
}

fn format_nl_ambiguity_headline(rs: &ResultSheet, ident_item: Option<&curvebook_doc::ChecklistItem>, locale: &str) -> String {
    if let Some(item) = ident_item {
        let trimmed = item.explanation.trim();
        if let Some(rest) = trimmed.strip_prefix("Ambiguous / unbounded fits in ")
            && let Some((counts_part, names_and_more)) = rest.split_once(" datasets (")
            && let Some((k_str, n_str)) = counts_part.split_once(" of ")
        {
            let names = names_and_more.split(')').next().unwrap_or(names_and_more).trim();
            if locale == "en" {
                return format!("Ambiguous / unbounded fits in {} of {} datasets ({names}).", k_str.trim(), n_str.trim());
            }
            let tpl = crate::i18n::tr_or_fallback(
                locale,
                "results.banner.ambiguous_datasets",
                "Ambiguous / unbounded fits in {k} of {n} datasets ({names}).",
            );
            return tpl.replace("{k}", k_str.trim()).replace("{n}", n_str.trim()).replace("{names}", names);
        }
    }

    let mut failing_datasets: Vec<String> = Vec::new();
    let mut total_dataset_cols = 0usize;
    for tab in &rs.tabs {
        if matches!(tab.kind, ResultTabKind::Diagnostics | ResultTabKind::CovarianceMatrix | ResultTabKind::Residuals | ResultTabKind::NormalQq) {
            continue;
        }
        let col_count = tab.column_headers.len();
        if col_count == 0 {
            continue;
        }
        let non_metric_cols: Vec<(usize, &str)> =
            tab.column_headers.iter().enumerate().filter_map(|(c, hdr)| (!is_generic_metric_col_header(hdr)).then_some((c, hdr.trim()))).collect();
        let tab_ds_count = non_metric_cols.len();
        for (c, hdr) in non_metric_cols {
            let col_has_ambig = tab.rows.iter().any(|row| row.get(c).is_some_and(is_ambiguous_nl_cell));
            if col_has_ambig && !failing_datasets.iter().any(|d| d == hdr) {
                failing_datasets.push(hdr.to_owned());
            }
        }
        if !failing_datasets.is_empty() {
            total_dataset_cols = tab_ds_count;
            break;
        }
        if tab_ds_count > total_dataset_cols {
            total_dataset_cols = tab_ds_count;
        }
    }

    if failing_datasets.is_empty() {
        let mut row_datasets: Vec<String> = Vec::new();
        for tab in &rs.tabs {
            if matches!(tab.kind, ResultTabKind::Diagnostics | ResultTabKind::CovarianceMatrix | ResultTabKind::Residuals | ResultTabKind::NormalQq) {
                continue;
            }
            for (r, row) in tab.rows.iter().enumerate() {
                let Some(label) = tab.row_labels.get(r).and_then(|lbl| extract_bracketed_dataset_name(lbl)) else {
                    continue;
                };
                if !row_datasets.iter().any(|d| d == label) {
                    row_datasets.push(label.to_owned());
                }
                if row.iter().any(is_ambiguous_nl_cell) && !failing_datasets.iter().any(|d| d == label) {
                    failing_datasets.push(label.to_owned());
                }
            }
            if !failing_datasets.is_empty() {
                total_dataset_cols = total_dataset_cols.max(row_datasets.len());
                break;
            }
        }
    }

    let curve_total = rs.fitted_curves.iter().map(|c| c.data_set_index).collect::<std::collections::BTreeSet<_>>().len();
    let total_ds = total_dataset_cols.max(curve_total).max(failing_datasets.len());
    if let Some(first_ds) = failing_datasets.first() {
        if total_ds > 1 {
            let shown = if let Some(head) = failing_datasets.get(..3)
                && failing_datasets.len() > 3
            {
                format!("{}, …", head.join(", "))
            } else {
                failing_datasets.join(", ")
            };
            let tpl = crate::i18n::tr_or_fallback(
                locale,
                "results.banner.ambiguous_datasets",
                "Ambiguous / unbounded fits in {k} of {n} datasets ({names}).",
            );
            return tpl.replace("{k}", &failing_datasets.len().to_string()).replace("{n}", &total_ds.to_string()).replace("{names}", &shown);
        }
        let tpl = crate::i18n::tr_or_fallback(locale, "results.banner.ambiguous_dataset_one", "Ambiguous / unbounded fit in {name}.");
        return tpl.replace("{name}", first_ds);
    }

    if let Some(item) = ident_item {
        let trimmed = item.explanation.trim();
        if locale == "en" && !trimmed.is_empty() && (contains_ascii_ci(trimmed, "ambiguous") || contains_ascii_ci(trimmed, "unbounded")) {
            return trimmed.to_owned();
        }
    }

    crate::i18n::tr_or_fallback(
        locale,
        "results.banner.ambiguous_summary",
        "Ambiguous / unbounded fit: profile-likelihood bounds did not close or parameters are unstable.",
    )
    .to_owned()
}

fn extract_bracketed_dataset_name(row_label: &str) -> Option<&str> {
    let trimmed = row_label.trim();
    let without_close = trimmed.strip_suffix(']')?;
    let name = if let Some(inner) = without_close.strip_prefix('[') {
        inner.trim()
    } else {
        let open_idx = without_close.find(" [")?;
        without_close.get(open_idx + 2..)?.trim()
    };
    (!name.is_empty()).then_some(name)
}

// ============================================================================
// Unified CanvasDialogState
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cb_1572_bracketed_dataset_name_preserves_nested_brackets() {
        assert_eq!(extract_bracketed_dataset_name("Top [Drug [10 uM]]"), Some("Drug [10 uM]"));
        assert_eq!(extract_bracketed_dataset_name("LogEC50 [Control]"), Some("Control"));
        assert_eq!(extract_bracketed_dataset_name("[Cohort [A]]"), Some("Cohort [A]"));
        assert_eq!(extract_bracketed_dataset_name("Top []"), None);
        assert_eq!(extract_bracketed_dataset_name("No brackets"), None);
    }

    #[test]
    fn row_oriented_nl_ambiguity_banner_names_datasets_not_confidence_interval_header() {
        use curvebook_doc::{AnalysisKind, AnalysisSpec, NonlinearFitSpec, ResultCell, ResultSheet, ResultTab, ResultTabKind};
        let spec = AnalysisSpec::new(
            "res-nl",
            "Fit",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_variable_slope"))),
        )
        .expect("nl spec");
        let mut rs = ResultSheet::new(spec).expect("result sheet");
        let num = |value: f64| ResultCell::Number { value, prefix: None, units: None };
        rs.tabs.push(ResultTab {
            id: String::from("best_fit"),
            title: String::from("Best-Fit Values & Confidence Intervals"),
            kind: ResultTabKind::ParametersAndConfidenceIntervals,
            column_headers: vec![String::from("Best-fit value"), String::from("Std. Error"), String::from("Confidence Interval")],
            row_labels: vec![
                String::from("LogEC50 [Control]"),
                String::from("LogEC50 [Drug A]"),
                String::from("LogEC50 [Drug B]"),
                String::from("LogEC50 [Drug C]"),
            ],
            rows: vec![
                vec![num(-6.2), num(0.1), ResultCell::Text(String::from("-6.4 to -6.0"))],
                vec![num(-5.1), ResultCell::Text(String::from("Ambiguous")), ResultCell::Text(String::from("Unbounded"))],
                vec![num(-7.0), num(0.2), ResultCell::Text(String::from("-7.4 to -6.6"))],
                vec![num(-4.8), ResultCell::Text(String::from("Ambiguous")), ResultCell::Text(String::from("(Very wide)"))],
            ],
            footnotes: Vec::new(),
        });

        let headline = format_nl_ambiguity_headline(&rs, None, "en");
        assert!(!headline.contains("Confidence Interval"), "metric header must never be reported as a dataset name: {headline}");
        assert_eq!(headline, "Ambiguous / unbounded fits in 2 of 4 datasets (Drug A, Drug C).");
    }

    #[test]
    fn hougaard_nonlinearity_text_does_not_reference_phantom_normal_qq_tab() {
        let item = ChecklistItem {
            assumption: String::from("Hougaard's skewness (nonlinearity)"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(String::from("max |g1| = 1.649")),
            explanation: String::from(
                "Strong parameter nonlinearity (|g1| > 1); symmetric asymptotic CIs may be inaccurate compared with profile-likelihood CIs.",
            ),
            remediation: None,
        };
        let sanitized = sanitize_diagnostics_only_text(&item);
        assert!(sanitized.contains("profile-likelihood CIs"), "factual explanation should be preserved: {sanitized}");
        assert!(!sanitized.contains("Normal Q-Q"), "must not point to phantom Normal Q-Q tab: {sanitized}");

        let prescriptive_item = ChecklistItem {
            assumption: String::from("Normality"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(String::from("W = 0.88")),
            explanation: String::from("Consider switching to a nonparametric test."),
            remediation: None,
        };
        let rewritten = sanitize_diagnostics_only_text(&prescriptive_item);
        assert!(!rewritten.contains("Normal Q-Q"), "generic rewrite must not hardcode missing tabs: {rewritten}");
    }

    #[test]
    fn details_drawer_universal_caveats_never_trigger_banner() {
        let uncheckable = ChecklistItem {
            assumption: String::from("Uncheckable assumptions"),
            status: ChecklistStatus::Info,
            diagnostic_metric: None,
            explanation: String::from("Data alone cannot verify independence of experimental units."),
            remediation: None,
        };
        let small_n = ChecklistItem {
            assumption: String::from("Small-sample note (n <= 5)"),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(String::from("min n = 4 (per group)")),
            explanation: String::from("At n <= 5, variance and uncertainty are imprecisely estimated."),
            remediation: None,
        };
        assert!(!is_inconclusive_info_item(&uncheckable));
        assert!(!is_flagged_checklist_item(&uncheckable));
        assert!(!is_inconclusive_info_item(&small_n));
        assert!(!is_flagged_checklist_item(&small_n));

        // Non-rejecting SP7.3 Info items with a low-power disclaimer stay in the Interpret drawer
        // rather than triggering a bottom result-sheet banner (SP10.1 / F8c).
        let clean_sw = ChecklistItem {
            assumption: String::from("Group normality (Shapiro-Wilk)"),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(String::from("min Shapiro-Wilk W = 0.9612, p = 0.81")),
            explanation: String::from("No violation detected by Shapiro-Wilk among the groups tested. Small samples can give this check low power."),
            remediation: None,
        };
        let clean_bf = ChecklistItem {
            assumption: String::from("Homogeneity of variances (Brown-Forsythe)"),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(String::from("F = 0.120, P = 0.89")),
            explanation: String::from("No violation detected by the Brown-Forsythe variance test. Small samples can give this check low power."),
            remediation: None,
        };
        assert!(!is_inconclusive_info_item(&clean_sw));
        assert!(!is_flagged_checklist_item(&clean_sw));
        assert!(!is_inconclusive_info_item(&clean_bf));
        assert!(!is_flagged_checklist_item(&clean_bf));

        // Genuine assumption warnings/violations still raise a banner.
        let warn_sw = ChecklistItem { status: ChecklistStatus::Warn, ..clean_sw };
        assert!(is_flagged_checklist_item(&warn_sw));

        // Residual normality (Shapiro-Wilk): Warn raises banner, Info (non-rejection/caveat) stays in drawer (DP5).
        let res_warn = ChecklistItem {
            assumption: String::from("Residual normality (Shapiro-Wilk)"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(String::from("Shapiro-Wilk W = 0.71, P = 0.001")),
            explanation: String::from("Diagnostics-only Shapiro-Wilk W suggests residuals may depart from Gaussian normality."),
            remediation: None,
        };
        let res_info = ChecklistItem {
            status: ChecklistStatus::Info,
            explanation: String::from("Small samples can distort the null distribution of W."),
            ..res_warn.clone()
        };
        assert!(is_flagged_checklist_item(&res_warn));
        assert!(!is_inconclusive_info_item(&res_info));
        assert!(!is_flagged_checklist_item(&res_info));
    }

    #[test]
    fn control_normalised_one_sample_checklist_note_surfaces_quiet_localized_banner() {
        use curvebook_doc::{AnalysisKind, AnalysisSpec, ChecklistItem, ChecklistStatus, ResultSheet, TwoGroupMethod, TwoGroupSpec};
        let spec = AnalysisSpec::new(
            "res-os",
            "res-norm",
            AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 100.0 }, ..Default::default() }),
        )
        .expect("one-sample spec");
        let mut rs = ResultSheet::new(spec).expect("result sheet");
        rs.checklist.push(ChecklistItem {
            assumption: String::from("Control-normalised one-sample test"),
            status: ChecklistStatus::Info,
            explanation: String::from("The control's own variation isn't in this test. Comparing with the control directly would include it."),
            diagnostic_metric: Some(String::from("ControlNormalisedOneSample")),
            remediation: None,
        });

        let en = AssumptionDiagnosticBanner::from_result_localized(&rs, "en").expect("quiet Info banner");
        assert_eq!(en.severity, ChecklistStatus::Info);
        assert_eq!(en.summary, "Control-normalised one-sample test");
        assert!(en.limitation_note.contains("control's own variation isn't in this test"));

        let de = AssumptionDiagnosticBanner::from_result_localized(&rs, "de").expect("German quiet Info banner");
        assert_eq!(de.severity, ChecklistStatus::Info);
        assert_ne!(de.limitation_note, en.limitation_note);
        assert!(de.limitation_note.contains("Kontrolle"));
    }

    #[test]
    fn cb_1939_probabilities_word_does_not_match_ties_keyword() {
        let binomial_info = ChecklistItem {
            assumption: String::from("Exact binomial probabilities"),
            status: ChecklistStatus::Info,
            diagnostic_metric: None,
            explanation: String::from("Exact two-sided probabilities were computed under the binomial distribution."),
            remediation: None,
        };
        assert!(!is_inconclusive_info_item(&binomial_info));

        let real_ties = ChecklistItem {
            assumption: String::from("Rank ties"),
            status: ChecklistStatus::Info,
            diagnostic_metric: None,
            explanation: String::from("Ties detected in ranks; asymptotic approximation applied."),
            remediation: None,
        };
        assert!(is_inconclusive_info_item(&real_ties));
    }

    #[test]
    fn boundary_hit_nl_banner_distinguishes_active_constraint_from_unidentifiability() {
        use curvebook_doc::{AnalysisKind, AnalysisSpec, CiBound, NonlinearFitSpec, ResultCell, ResultSheet, ResultTab, ResultTabKind};
        let spec = AnalysisSpec::new(
            "res-nl-bound",
            "XY",
            AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("log_agonist_vs_response_4pl"))),
        )
        .expect("nl spec");
        let mut rs = ResultSheet::new(spec).expect("result sheet");
        let num = |value: f64| ResultCell::Number { value, prefix: None, units: None };
        rs.tabs.push(ResultTab {
            id: String::from("nonlinear_parameters"),
            title: String::from("Best-Fit Values & Confidence Intervals"),
            kind: ResultTabKind::ParametersAndConfidenceIntervals,
            column_headers: vec![String::from("Best-fit value"), String::from("95% Confidence Interval")],
            row_labels: vec![String::from("Bottom"), String::from("Top")],
            rows: vec![
                vec![num(5.0), ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(6.04) }],
                vec![num(98.2), ResultCell::ConfidenceInterval { lower: CiBound::Finite(96.5), upper: CiBound::Finite(99.9) }],
            ],
            footnotes: Vec::new(),
        });
        rs.checklist.push(ChecklistItem {
            assumption: String::from("Constraint boundary reached"),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(String::from("Bottom")),
            explanation: String::from("Bottom (lower bound) converged onto its configured bound. Active constraints: Bottom >= 5."),
            remediation: None,
        });

        let en = AssumptionDiagnosticBanner::from_result_localized(&rs, "en").expect("boundary banner en");
        assert_eq!(en.severity, ChecklistStatus::Warn);
        assert!(en.summary.contains("Constraint boundary reached (Bottom)"), "expected boundary-hit banner, got: {}", en.summary);
        assert!(!en.summary.contains("Ambiguous / unbounded fit"), "must not show generic ambiguity copy: {}", en.summary);

        let de = AssumptionDiagnosticBanner::from_result_localized(&rs, "de").expect("boundary banner de");
        assert!(de.summary.contains("Beschränkungsgrenze erreicht (Bottom)"), "expected German boundary banner, got: {}", de.summary);

        // If another unconstrained parameter ALSO has an open CI, genuine ambiguity must still surface.
        rs.tabs[0].rows[1][1] = ResultCell::ConfidenceInterval { lower: CiBound::Finite(96.5), upper: CiBound::Open };
        let amb = AssumptionDiagnosticBanner::from_result_localized(&rs, "en").expect("mixed ambiguity banner");
        assert!(amb.summary.contains("Ambiguous / unbounded fit"), "unconstrained open CI must still surface ambiguity: {}", amb.summary);
        assert!(amb.summary.contains("Constraint boundary reached"), "boundary note should remain in extras: {}", amb.summary);
    }
}
