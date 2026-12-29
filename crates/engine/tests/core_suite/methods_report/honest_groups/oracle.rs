//! General, principled `honest-methods` oracle checks run alongside
//! `curvebook_testkit::metamorphic::check_methods_report_honesty` on every generated case.
//!
//! All checks inspect only portable public `ResultSheet` fields (`status`, `provenance`, `tabs`,
//! `scalars`, `checklist`, `pairwise_comparisons`, `analysis`, `runtime_p_value_method()`) and the
//! rendered `methods` / `full` report texts.

use curvebook_doc::analysis::AlternativeHypothesis;

use crate::prelude::*;

/// Single violation reported by the generated `honest-methods` guard suite.
#[derive(Debug, Clone)]
pub(super) struct HonestyFinding {
    pub(super) case_label: String,
    pub(super) code: String,
    pub(super) detail: String,
}

impl HonestyFinding {
    pub(super) fn new(case_label: impl Into<String>, code: impl Into<String>, detail: impl Into<String>) -> Self {
        Self { case_label: case_label.into(), code: code.into(), detail: detail.into() }
    }
}

/// Verify a single `(ResultSheet, methods_report, full_report)` triple against the `honest-methods`
/// class rule and `curvebook_testkit::metamorphic::check_methods_report_honesty`.
pub(super) fn verify_report_honesty(sheet: &ResultSheet, methods_text: &str, full_text: &str, case_label: &str, findings: &mut Vec<HonestyFinding>) {
    assert_clean_room_prose(methods_text);
    assert_clean_room_prose(full_text);

    // 1. Always invoke the canonical testkit oracle on both scopes.
    for (scope_name, text) in [("methods", methods_text), ("full", full_text)] {
        for v in curvebook_testkit::metamorphic::check_methods_report_honesty(sheet, text) {
            findings.push(HonestyFinding::new(case_label, format!("testkit:{scope_name}/{}", v.code), v.detail));
        }
    }

    // 2. Status & staleness honesty across both `methods` and `full` scopes.
    check_status_and_staleness(sheet, methods_text, full_text, case_label, findings);

    if !sheet.is_computed_up_to_date() {
        return;
    }

    // Isolate the prose portion of the full report (before Stored Results Summary) so table cell
    // text does not mask missing methods prose.
    let full_prose = full_text.split("Stored Results Summary").next().unwrap_or(full_text);

    // 3. Multiplicity table headers, footnotes, CI coverage & methods-text alignment (CB-1855 class).
    check_multiplicity_tables_and_prose(sheet, methods_text, full_prose, case_label, findings);

    // 4. Comparison count (`m` / family size) consistency.
    check_comparison_counts(sheet, methods_text, case_label, findings);

    // 5. Alpha / confidence level / FDR Q consistency.
    check_alpha_and_confidence(sheet, methods_text, case_label, findings);

    // 6. Runtime P-value method, estimator & fallback honesty (CB-2034 class).
    check_runtime_method_and_fallbacks(sheet, methods_text, case_label, findings);

    // 7. Ignored formula / overridden terms / skipped optional tests (CB-2030 class).
    check_formula_and_optional_tests(sheet, methods_text, case_label, findings);

    // 8. Effect-size bidirectional honesty (CB-2035 class).
    check_effect_sizes(sheet, methods_text, case_label, findings);

    // 9. Sidedness / tail honesty.
    check_sidedness(sheet, methods_text, case_label, findings);

    // 10. Checklist & design honesty (paired/ratio-paired/RM never explained as independent/unpaired).
    check_checklist_honesty(sheet, case_label, findings);
}

// ---------------------------------------------------------------------------
// 2. Status & Staleness Honesty
// ---------------------------------------------------------------------------

fn check_status_and_staleness(sheet: &ResultSheet, methods_text: &str, full_text: &str, case_label: &str, findings: &mut Vec<HonestyFinding>) {
    let m_low = methods_text.to_ascii_lowercase();
    let f_low = full_text.to_ascii_lowercase();

    match &sheet.status {
        ResultStatus::Failed { .. } => {
            for (scope, low) in [("methods", &m_low), ("full", &f_low)] {
                let discloses = low.contains("failed") || low.contains("did not complete") || low.contains("did not produce");
                if !discloses {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "status_failed_undisclosed",
                        format!("{scope} report for Failed sheet `{}` does not disclose failure", sheet.id),
                    ));
                }
            }
            if m_low.contains("was performed") || m_low.contains("were compared") || m_low.contains("were evaluated") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "status_failed_false_claim",
                    format!("methods report for Failed sheet `{}` claims analysis was performed", sheet.id),
                ));
            }
        }
        ResultStatus::Dirty => {
            for (scope, low) in [("methods", &m_low), ("full", &f_low)] {
                let discloses =
                    low.contains("dirty") || low.contains("pending recalculation") || low.contains("out of date") || low.contains("stale");
                if !discloses {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "status_dirty_undisclosed",
                        format!("{scope} report for Dirty sheet `{}` does not disclose out-of-date/pending-recalculation status", sheet.id),
                    ));
                }
            }
        }
        ResultStatus::FrozenStale => {
            for (scope, low) in [("methods", &m_low), ("full", &f_low)] {
                let discloses = low.contains("stale")
                    || low.contains("out of date")
                    || low.contains("frozen")
                    || low.contains("upstream data changed")
                    || low.contains("pending recalculation");
                if !discloses {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "status_frozen_stale_undisclosed",
                        format!("{scope} report for FrozenStale sheet `{}` does not disclose that upstream data changed while frozen", sheet.id),
                    ));
                }
            }
        }
        ResultStatus::Imported => {
            for (scope, low) in [("methods", &m_low), ("full", &f_low)] {
                if !(low.contains("imported") || low.contains("snapshot")) {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "status_imported_undisclosed",
                        format!("{scope} report for Imported sheet `{}` omits imported provenance", sheet.id),
                    ));
                }
            }
        }
        ResultStatus::ImportedStale => {
            for (scope, low) in [("methods", &m_low), ("full", &f_low)] {
                if !low.contains("stale") {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "status_imported_stale_undisclosed",
                        format!("{scope} report for ImportedStale sheet `{}` omits stale warning", sheet.id),
                    ));
                }
            }
        }
        ResultStatus::UpToDate => {}
    }
}

// ---------------------------------------------------------------------------
// 3. Multiplicity Table Headers, Footnotes & Prose Alignment (CB-1855 class)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CorrectionKind {
    Unadjusted,
    Tukey,
    Dunnett,
    Bonferroni,
    Sidak,
    HolmBonferroni,
    HolmSidak,
    Hochberg,
    Hommel,
    GamesHowell,
    DunnettT3,
    TamhaneT2,
    Dunn,
    Scheffe,
    NewmanKeuls,
    Duncan,
    BenjaminiHochberg,
    BenjaminiYekutieli,
    TwoStageBky,
}

impl CorrectionKind {
    fn from_footnote(note: &str) -> Option<Self> {
        let (_, after) = note.split_once("Correction:")?;
        let head = after.trim().split('(').next()?.trim().to_ascii_lowercase();
        match head.as_str() {
            "none" | "fisher's lsd" => Some(Self::Unadjusted),
            "tukey-kramer" | "tukey" | "tukey hsd" => Some(Self::Tukey),
            "dunnett" => Some(Self::Dunnett),
            "bonferroni" => Some(Self::Bonferroni),
            "sidak" | "šídák" | "šidák" => Some(Self::Sidak),
            "holm-bonferroni" | "holm" => Some(Self::HolmBonferroni),
            "holm-sidak" | "holm-šídák" => Some(Self::HolmSidak),
            "hochberg" => Some(Self::Hochberg),
            "hommel" => Some(Self::Hommel),
            "games-howell" => Some(Self::GamesHowell),
            "dunnett's t3" => Some(Self::DunnettT3),
            "tamhane's t2" => Some(Self::TamhaneT2),
            "dunn" => Some(Self::Dunn),
            "scheffe" | "scheffé" => Some(Self::Scheffe),
            "newman-keuls" => Some(Self::NewmanKeuls),
            "duncan" => Some(Self::Duncan),
            "benjamini-hochberg" => Some(Self::BenjaminiHochberg),
            "benjamini-yekutieli" => Some(Self::BenjaminiYekutieli),
            "two-stage bky" => Some(Self::TwoStageBky),
            _ => None,
        }
    }

    fn is_unadjusted(self) -> bool {
        matches!(self, Self::Unadjusted)
    }

    fn is_fdr(self) -> bool {
        matches!(self, Self::BenjaminiHochberg | Self::BenjaminiYekutieli | Self::TwoStageBky)
    }

    fn expected_prose_tokens(self) -> &'static [&'static str] {
        match self {
            Self::Unadjusted => &[
                "unadjusted",
                "without multiplicity correction",
                "no multiplicity correction",
                "no post-hoc multiplicity correction",
                "not adjusted",
            ],
            Self::Tukey => &["tukey"],
            Self::Dunnett => &["dunnett"],
            Self::Bonferroni => &["bonferroni"],
            Self::Sidak => &["sidak", "šídák", "šidák"],
            Self::HolmBonferroni => &["holm-bonferroni", "holm (1979)", "holm 1979"],
            Self::HolmSidak => &["holm-sidak", "holm–šídák", "holm-šídák"],
            Self::Hochberg => &["hochberg"],
            Self::Hommel => &["hommel"],
            Self::GamesHowell => &["games-howell", "games–howell"],
            Self::DunnettT3 => &["dunnett's t3", "dunnett t3"],
            Self::TamhaneT2 => &["tamhane"],
            Self::Dunn => &["dunn", "bonferroni"],
            Self::Scheffe => &["scheffe", "scheffé"],
            Self::NewmanKeuls => &["newman-keuls"],
            Self::Duncan => &["duncan"],
            Self::BenjaminiHochberg => &["benjamini-hochberg", "benjamini–hochberg"],
            Self::BenjaminiYekutieli => &["benjamini-yekutieli", "benjamini–yekutieli"],
            Self::TwoStageBky => &["benjamini-krieger-yekutieli", "bky"],
        }
    }

    fn conflicting_method_tokens(self) -> &'static [&'static str] {
        match self {
            Self::Unadjusted => &[
                "bonferroni fwer",
                "tukey's honestly significant",
                "tukey-kramer",
                "dunnett's many-to-one",
                "dunnett's t3",
                "games-howell",
                "tamhane's t2",
                "scheffé's simultaneous",
                "scheffe's simultaneous",
                "holm-bonferroni",
                "holm-sidak",
                "hochberg step-up",
                "hommel closed-testing",
                "benjamini-hochberg",
                "benjamini-yekutieli",
                "benjamini-krieger-yekutieli",
            ],
            Self::Sidak => &["scheffé's simultaneous", "scheffe's simultaneous", "tukey's honestly", "games-howell", "benjamini-hochberg"],
            Self::GamesHowell => &["tukey's honestly", "newman-keuls", "duncan's multiple range"],
            Self::DunnettT3 => &["tukey's honestly", "games-howell", "newman-keuls", "duncan's multiple range"],
            Self::Bonferroni => &["tukey's honestly", "games-howell", "scheffé's simultaneous", "benjamini-hochberg"],
            _ => &[],
        }
    }
}

fn check_multiplicity_tables_and_prose(
    sheet: &ResultSheet,
    methods_text: &str,
    full_prose: &str,
    case_label: &str,
    findings: &mut Vec<HonestyFinding>,
) {
    let m_low = methods_text.to_ascii_lowercase();
    let f_low = full_prose.to_ascii_lowercase();

    let mc_tabs: Vec<&ResultTab> = sheet
        .tabs
        .iter()
        .filter(|t| t.kind == ResultTabKind::MultipleComparisons || t.id.starts_with("multiple-comparisons") || t.id == "survival-pairwise")
        .collect();

    for tab in &mc_tabs {
        let joined_notes = tab.footnotes.join(" ");
        let notes_low = joined_notes.to_ascii_lowercase();
        let title_low = tab.title.to_ascii_lowercase();

        let footnote_corr = tab.footnotes.iter().find_map(|n| CorrectionKind::from_footnote(n));
        let is_unadjusted_tab = footnote_corr.is_some_and(CorrectionKind::is_unadjusted)
            || notes_low.contains("p values unadjusted")
            || notes_low.contains("no multiplicity")
            || title_low.contains("unadjusted")
            || title_low.contains("fisher's lsd")
            || (sheet.analysis.kind.multiplicity_spec().is_some_and(|ms| ms.method.is_unadjusted())
                && !notes_low.contains("p values adjusted")
                && !notes_low.contains("fdr q values"));

        // CB-1855: An unadjusted multiplicity table must NEVER label its P-value column "Adjusted P" / "FDR q value".
        if is_unadjusted_tab {
            for hdr in &tab.column_headers {
                let h = hdr.to_ascii_lowercase();
                let falsely_adjusted = (h.contains("adjusted") && !h.contains("unadjusted")) || h.contains("adj. p") || h.contains("fdr q");
                if falsely_adjusted {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "unadjusted_labeled_adjusted_header",
                        format!("tab `{}` (`{}`) is unadjusted but column header says `{hdr}`", tab.id, tab.title),
                    ));
                }
                if h.contains("simultaneous ci") {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "unadjusted_labeled_simultaneous_ci",
                        format!("tab `{}` (`{}`) is unadjusted but CI column header says `{hdr}`", tab.id, tab.title),
                    ));
                }
            }
        }

        // Check tab title vs executed correction footnote (e.g., Sidak fallback labeled Scheffe in title).
        if let Some(corr) = footnote_corr {
            if corr.is_fdr() {
                let has_q_col = tab.column_headers.iter().any(|h| {
                    let hl = h.to_ascii_lowercase();
                    hl.contains("q value") || hl.contains("fdr")
                });
                if !has_q_col {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "fdr_missing_q_header",
                        format!("tab `{}` uses FDR ({corr:?}) but column headers {:?} omit FDR q value", tab.id, tab.column_headers),
                    ));
                }
            } else if !corr.is_unadjusted() {
                let has_unadj_col_only = tab.column_headers.iter().any(|h| h.eq_ignore_ascii_case("Unadjusted P"))
                    && !tab.column_headers.iter().any(|h| h.eq_ignore_ascii_case("Adjusted P"));
                if has_unadj_col_only {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "adjusted_labeled_unadjusted_header",
                        format!("tab `{}` uses {corr:?} but labels adjusted column `Unadjusted P`", tab.id),
                    ));
                }
            }

            // Tab footnote correction vs methods_text AND full_prose.
            let expected_tokens = corr.expected_prose_tokens();
            for (scope, low) in [("methods", &m_low), ("full", &f_low)] {
                if !expected_tokens.iter().any(|tok| low.contains(tok)) {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "multiplicity_prose_mismatch",
                        format!("{scope} prose omits executed correction `{corr:?}` recorded on tab `{}` (footnote: `{joined_notes}`)", tab.id),
                    ));
                }
                for conflict in corr.conflicting_method_tokens() {
                    if low.contains(conflict) {
                        findings.push(HonestyFinding::new(
                            case_label,
                            "multiplicity_prose_contradiction",
                            format!("{scope} prose mentions `{conflict}` which contradicts executed correction `{corr:?}` on tab `{}`", tab.id),
                        ));
                    }
                }
            }

            // Tab title contradiction check (e.g. title names Scheffe while footnote names Sidak).
            if corr == CorrectionKind::Sidak && (title_low.contains("scheffe") || title_low.contains("scheffé")) {
                findings.push(HonestyFinding::new(
                    case_label,
                    "tab_title_correction_mismatch",
                    format!("tab `{}` title `{}` names Scheffe while footnote executed Sidak", tab.id, tab.title),
                ));
            }
            if corr == CorrectionKind::GamesHowell && title_low.contains("tukey") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "tab_title_correction_mismatch",
                    format!("tab `{}` title `{}` names Tukey while footnote executed Games-Howell", tab.id, tab.title),
                ));
            }
            if corr == CorrectionKind::Unadjusted && (title_low.contains("bonferroni") || title_low.contains("tukey")) {
                findings.push(HonestyFinding::new(
                    case_label,
                    "tab_title_correction_mismatch",
                    format!("tab `{}` title `{}` names an FWER test while footnote is unadjusted", tab.id, tab.title),
                ));
            }
        }

        // Check CI claims in methods_text against actual CI cells in multiple-comparisons tabs.
        let tab_has_ci = tab.rows.iter().any(|r| r.iter().any(|c| matches!(c, ResultCell::ConfidenceInterval { .. })));
        if tab_has_ci && is_unadjusted_tab && m_low.contains("multiplicity-adjusted confidence intervals") {
            findings.push(HonestyFinding::new(
                case_label,
                "unadjusted_claims_simultaneous_ci",
                format!("methods prose claims multiplicity-adjusted CIs for unadjusted tab `{}`", tab.id),
            ));
        }
    }

    // If MultipleComparisons tabs exist and NONE of them contain any ConfidenceInterval cell,
    // methods_text must not claim multiplicity-adjusted or unadjusted post-hoc CIs were reported.
    if !mc_tabs.is_empty() {
        let any_mc_ci = mc_tabs.iter().any(|t| t.rows.iter().any(|r| r.iter().any(|c| matches!(c, ResultCell::ConfidenceInterval { .. }))));
        if !any_mc_ci && m_low.contains("with multiplicity-adjusted confidence intervals") {
            findings.push(HonestyFinding::new(
                case_label,
                "claimed_omitted_posthoc_ci",
                "methods prose claims multiplicity-adjusted confidence intervals, but no MultipleComparisons tab contains any CI",
            ));
        }
        if !any_mc_ci && m_low.contains("with unadjusted confidence intervals") {
            findings.push(HonestyFinding::new(
                case_label,
                "claimed_omitted_posthoc_ci",
                "methods prose claims unadjusted post-hoc confidence intervals, but no MultipleComparisons tab contains any CI",
            ));
        }
    }

    // If NO multiple-comparisons / linear-trend tab was generated, methods prose must not claim a
    // post-hoc multiplicity adjustment was executed (e.g. Friedman + Tukey/Scheffe, or <3 cohorts).
    if mc_tabs.is_empty()
        && !sheet.tabs.iter().any(|t| t.id == "linear-trend" || t.id == "run-blocked-contrasts")
        && matches!(
            sheet.analysis.kind,
            AnalysisKind::OneWayAnova(_)
                | AnalysisKind::FactorialAnova(_)
                | AnalysisKind::NestedComparison(_)
                | AnalysisKind::Ancova(_)
                | AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. })
        )
        && m_low.contains("multiple comparisons used ")
        && !m_low.contains("no post-hoc multiplicity correction")
        && !m_low.contains("not requested")
        && !m_low.contains("not computed")
    {
        findings.push(HonestyFinding::new(
            case_label,
            "claimed_uncomputed_posthoc",
            "methods prose claims `Multiple comparisons used ...`, but ResultSheet has no MultipleComparisons tab",
        ));
    }
}

// ---------------------------------------------------------------------------
// 4. Comparison Count (`m` / family size) Honesty
// ---------------------------------------------------------------------------

fn extract_usize_after(haystack: &str, needle: &str) -> Option<usize> {
    let (_, after) = haystack.split_once(needle)?;
    let digits: String = after.trim_start().chars().take_while(char::is_ascii_digit).collect();
    if digits.is_empty() { None } else { digits.parse::<usize>().ok() }
}

fn check_comparison_counts(sheet: &ResultSheet, methods_text: &str, case_label: &str, findings: &mut Vec<HonestyFinding>) {
    let mut total_mc_rows = 0_usize;
    let mut has_mc_tabs = false;
    for tab in &sheet.tabs {
        if tab.kind == ResultTabKind::MultipleComparisons || tab.id.starts_with("multiple-comparisons") || tab.id == "survival-pairwise" {
            has_mc_tabs = true;
            let row_count = tab.rows.len();
            total_mc_rows += row_count;
            for note in &tab.footnotes {
                if let Some(reported_all) = extract_usize_after(note, "; all ")
                    && note.contains("comparisons reported")
                    && reported_all != row_count
                {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "comparison_count_footnote_mismatch",
                        format!("tab `{}` footnote reports `{reported_all}` comparisons, but tab has {row_count} rows", tab.id),
                    ));
                }
                if !note.contains("per-slice")
                    && let Some(reported_m) = extract_usize_after(note, "(m = ")
                    && reported_m != row_count
                {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "comparison_count_m_mismatch",
                        format!("tab `{}` footnote reports `m = {reported_m}`, but tab has {row_count} rows", tab.id),
                    ));
                }
            }
        }
    }

    // Check explicit selected-pair counts in methods prose against actual executed row count.
    for phrase in ["evaluated ", "across ", "family size m = "] {
        if phrase == "evaluated " {
            for suffix in [
                " selected pair(s)",
                " selected group pair(s)",
                " selected row-factor pair(s)",
                " selected column-factor pair(s)",
                " selected factor pair(s)",
                " preselected cell pair(s)",
            ] {
                if let Some((prefix, _)) = methods_text.split_once(suffix)
                    && let Some(num_str) = prefix.split_whitespace().last()
                    && let Ok(stated) = num_str.parse::<usize>()
                    && has_mc_tabs
                    && total_mc_rows != stated
                    && !matches!(sheet.analysis.kind, AnalysisKind::FactorialAnova(_))
                {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "comparison_count_prose_mismatch",
                        format!("methods prose states `{stated}{suffix}`, but MultipleComparisons tabs have {total_mc_rows} rows"),
                    ));
                }
            }
        } else if phrase == "across " {
            for suffix in [" selected pair(s)", " selected cohort pair(s)"] {
                if let Some((prefix, _)) = methods_text.split_once(suffix)
                    && let Some(num_str) = prefix.split_whitespace().last()
                    && let Ok(stated) = num_str.parse::<usize>()
                    && has_mc_tabs
                    && total_mc_rows != stated
                {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "comparison_count_prose_mismatch",
                        format!("methods prose states `{stated}{suffix}`, but MultipleComparisons tabs have {total_mc_rows} rows"),
                    ));
                }
            }
        } else if let Some(stated) = extract_usize_after(methods_text, phrase)
            && has_mc_tabs
            && total_mc_rows != stated
        {
            findings.push(HonestyFinding::new(
                case_label,
                "comparison_count_prose_mismatch",
                format!("methods prose states `family size m = {stated}`, but MultipleComparisons tabs have {total_mc_rows} rows"),
            ));
        }
    }

    // Check one-sample multi-column family size count in methods prose vs actual column count.
    if let Some(stated_cols) = extract_usize_after(methods_text, "Across the family of ")
        && let Some(main_tab) = sheet.tabs.first()
        && stated_cols != main_tab.column_headers.len()
        && sheet.lookup_scalar("MultiplicityFamilySize", None).is_none_or(|v| (v.round() as usize) != stated_cols)
    {
        findings.push(HonestyFinding::new(
            case_label,
            "one_sample_family_count_mismatch",
            format!("methods prose states family of {stated_cols} columns, but summary tab has {} columns", main_tab.column_headers.len()),
        ));
    }

    // Check MultipleRowTTests / PValueStack tab row counts vs pairwise/summary consistency.
    if let AnalysisKind::PValueStack(_) = sheet.analysis.kind
        && let Some(tab) = sheet.tabs.first()
        && let Some(m_scalar) = sheet.lookup_scalar("Number of P values", None).or_else(|| sheet.lookup_scalar("Total tests (m)", None))
        && (m_scalar.round() as usize) != tab.rows.len()
    {
        findings.push(HonestyFinding::new(
            case_label,
            "pvalue_stack_count_mismatch",
            format!("PValueStack scalar m={} disagrees with table rows={}", m_scalar, tab.rows.len()),
        ));
    }
}

// ---------------------------------------------------------------------------
// 5. Alpha / Confidence Level / FDR Q Honesty
// ---------------------------------------------------------------------------

fn extract_f64_after(haystack: &str, needle: &str) -> Option<f64> {
    let (_, after) = haystack.split_once(needle)?;
    let token: String =
        after.trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == '.' || *c == '-' || *c == 'e' || *c == 'E' || *c == '+').collect();
    let trimmed = token.trim_end_matches('.');
    trimmed.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn check_alpha_and_confidence(sheet: &ResultSheet, methods_text: &str, case_label: &str, findings: &mut Vec<HonestyFinding>) {
    let conf_alpha = sheet.analysis.confidence_level.alpha();

    // Check multiplicity footnote `at alpha = X` against methods_text `familywise alpha = Y` / `per-comparison alpha = Y`.
    let tab_alpha = sheet
        .tabs
        .iter()
        .filter(|t| t.kind == ResultTabKind::MultipleComparisons || t.id.starts_with("multiple-comparisons"))
        .flat_map(|t| t.footnotes.iter())
        .find_map(|note| extract_f64_after(note, "at alpha = "));

    let tab_fdr_q = sheet
        .tabs
        .iter()
        .filter(|t| t.kind == ResultTabKind::MultipleComparisons || t.id.starts_with("multiple-comparisons"))
        .flat_map(|t| t.footnotes.iter())
        .find_map(|note| extract_f64_after(note, ", Q = "));

    if let Some(prose_fwer_alpha) =
        extract_f64_after(methods_text, "familywise alpha = ").or_else(|| extract_f64_after(methods_text, "per-comparison alpha = "))
    {
        let expected = tab_alpha.unwrap_or(conf_alpha);
        if (prose_fwer_alpha - expected).abs() > 1e-4 {
            findings.push(HonestyFinding::new(
                case_label,
                "multiplicity_alpha_mismatch",
                format!(
                    "methods prose reports post-hoc alpha = {prose_fwer_alpha}, but executed alpha on result sheet is {expected:.4} (confidence_level = {}%)",
                    sheet.analysis.confidence_level.percent()
                ),
            ));
        }
    }

    if let (Some(tab_q), Some(prose_q)) = (tab_fdr_q, extract_f64_after(methods_text, "at Q = "))
        && (tab_q - prose_q).abs() > 1e-4
    {
        findings.push(HonestyFinding::new(
            case_label,
            "multiplicity_fdr_q_mismatch",
            format!("methods prose reports FDR Q = {prose_q}, but result tab footnote executed Q = {tab_q:.4}"),
        ));
    }

    // Check PowerAnalysis resolved alpha vs methods prose.
    if let AnalysisKind::PowerAnalysis(_) = sheet.analysis.kind
        && let Some(exec_alpha) = sheet.lookup_scalar("Alpha", None)
        && let Some(prose_alpha) = extract_f64_after(methods_text, "alpha = ")
        && (exec_alpha - prose_alpha).abs() > 1e-4
    {
        findings.push(HonestyFinding::new(
            case_label,
            "power_alpha_mismatch",
            format!("PowerAnalysis methods prose reports alpha = {prose_alpha}, but sheet scalar Alpha = {exec_alpha}"),
        ));
    }
}

// ---------------------------------------------------------------------------
// 6. Runtime P-value Method, Estimator & Fallback Honesty (CB-2034 class)
// ---------------------------------------------------------------------------

fn tab_first_row_text<'a>(sheet: &'a ResultSheet, tab_id: &str, header: &str) -> Option<&'a str> {
    let tab = sheet.tabs.iter().find(|t| t.id == tab_id)?;
    let col = tab.column_headers.iter().position(|h| h == header)?;
    match tab.rows.first()?.get(col) {
        Some(ResultCell::Text(s)) if !s.trim().is_empty() => Some(s.trim()),
        _ => None,
    }
}

fn check_runtime_method_and_fallbacks(sheet: &ResultSheet, methods_text: &str, case_label: &str, findings: &mut Vec<HonestyFinding>) {
    let m_low = methods_text.to_ascii_lowercase();
    check_runtime_p_method(sheet, methods_text, &m_low, case_label, findings);
    check_rm_and_fallback_estimators(sheet, &m_low, case_label, findings);
    check_survival_optional_claims(sheet, &m_low, case_label, findings);
}

fn check_runtime_p_method(sheet: &ResultSheet, methods_text: &str, m_low: &str, case_label: &str, findings: &mut Vec<HonestyFinding>) {
    let Some(p_method) = sheet.runtime_p_value_method() else {
        return;
    };
    match p_method {
        RuntimePValueMethod::ExactConditionalPermutation => {
            if !m_low.contains("exact") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "runtime_p_method_omitted",
                    "ResultSheet ran ExactConditionalPermutation, but methods prose omits `exact`",
                ));
            }
            if m_low.contains("asymptotic normal") || m_low.contains("asymptotic chi-square") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "runtime_p_method_contradiction",
                    "ResultSheet ran ExactConditionalPermutation, but methods prose claims asymptotic approximation",
                ));
            }
        }
        RuntimePValueMethod::ExactSignedRank | RuntimePValueMethod::ExactSmirnov | RuntimePValueMethod::ExactHypergeometric => {
            if !m_low.contains("exact") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "runtime_p_method_omitted",
                    format!("ResultSheet ran {p_method:?}, but methods prose omits `exact`"),
                ));
            }
            if m_low.contains("asymptotic") && !m_low.contains("asymptotic score") && !m_low.contains("asymptotic chi-square adequacy") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "runtime_p_method_contradiction",
                    format!("ResultSheet ran {p_method:?}, but methods prose mentions asymptotic approximation"),
                ));
            }
        }
        RuntimePValueMethod::ExactPermutation { evaluations } => {
            let eval_str = evaluations.to_string();
            if !m_low.contains("exact") || !methods_text.contains(&eval_str) {
                findings.push(HonestyFinding::new(
                    case_label,
                    "runtime_perm_count_mismatch",
                    format!("ResultSheet ran ExactPermutation({evaluations}), but methods prose omits exact/{evaluations}"),
                ));
            }
            if m_low.contains("monte carlo") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "runtime_perm_contradiction",
                    "ResultSheet ran ExactPermutation, but methods prose claims Monte Carlo",
                ));
            }
        }
        RuntimePValueMethod::MonteCarloPermutation { evaluations, .. } => {
            let eval_str = evaluations.to_string();
            if !m_low.contains("monte carlo") || !methods_text.contains(&eval_str) {
                findings.push(HonestyFinding::new(
                    case_label,
                    "runtime_mc_perm_mismatch",
                    format!("ResultSheet ran MonteCarloPermutation({evaluations}), but methods prose omits Monte Carlo/{evaluations}"),
                ));
            }
        }
        RuntimePValueMethod::AsymptoticNormal | RuntimePValueMethod::AsymptoticKolmogorov if !m_low.contains("asymptotic") => {
            findings.push(HonestyFinding::new(
                case_label,
                "runtime_asymptotic_omitted",
                format!("ResultSheet ran {p_method:?}, but methods prose omits `asymptotic`"),
            ));
        }
        RuntimePValueMethod::AsymptoticChiSquare => {
            if !m_low.contains("asymptotic") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "runtime_asymptotic_omitted",
                    "ResultSheet ran AsymptoticChiSquare, but methods prose omits `asymptotic`",
                ));
            }
            if m_low.contains("exact conditional hypergeometric") || m_low.contains("exact conditional permutation") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "runtime_asymptotic_contradiction",
                    "ResultSheet ran AsymptoticChiSquare, but methods prose claims exact conditional test",
                ));
            }
        }
        RuntimePValueMethod::ExactMannWhitneyRank if !m_low.contains("exact mann-whitney") => {
            findings.push(HonestyFinding::new(
                case_label,
                "runtime_roc_p_mismatch",
                "ResultSheet ran ExactMannWhitneyRank, but methods prose omits `exact Mann-Whitney`",
            ));
        }
        RuntimePValueMethod::AsymptoticMannWhitneyRank if !m_low.contains("asymptotic mann-whitney") => {
            findings.push(HonestyFinding::new(
                case_label,
                "runtime_roc_p_mismatch",
                "ResultSheet ran AsymptoticMannWhitneyRank, but methods prose omits `asymptotic Mann-Whitney`",
            ));
        }
        _ => {}
    }
}

fn check_rm_and_fallback_estimators(sheet: &ResultSheet, m_low: &str, case_label: &str, findings: &mut Vec<HonestyFinding>) {
    // B. REML vs Classical RM estimator honesty.
    let ran_reml =
        sheet.tabs.iter().any(|t| matches!(t.id.as_str(), "mixed-reml" | "ar1-reml" | "ar1-reml-covariance" | "unstructured-reml-covariance"));
    let ran_classical_rm = !ran_reml
        && (sheet.tabs.iter().any(|t| t.id == "rm-sphericity" || (t.id == "rm-one-way-anova" && !t.title.contains("REML")))
            || sheet.scalars.iter().any(|sc| sc.key == "Greenhouse-Geisser epsilon"));
    if ran_reml {
        if !m_low.contains("reml") && !m_low.contains("restricted maximum likelihood") {
            findings.push(HonestyFinding::new(
                case_label,
                "reml_undisclosed",
                "ResultSheet fitted REML mixed model, but methods prose does not mention REML",
            ));
        }
        if m_low.contains("classical balanced repeated-measures") || m_low.contains("classical repeated-measures") {
            findings.push(HonestyFinding::new(
                case_label,
                "reml_labeled_classical_rm",
                "ResultSheet fitted REML mixed model, but methods prose claims classical repeated-measures ANOVA",
            ));
        }
        if sheet.tabs.iter().any(|t| t.id == "ar1-reml" || t.id == "ar1-reml-covariance") && !m_low.contains("ar(1)") {
            findings.push(HonestyFinding::new(case_label, "ar1_undisclosed", "ResultSheet fitted AR(1) REML, but methods prose omits AR(1)"));
        }
        if sheet.tabs.iter().any(|t| t.id == "unstructured-reml-covariance") && !m_low.contains("unstructured") {
            findings.push(HonestyFinding::new(
                case_label,
                "unstructured_reml_undisclosed",
                "ResultSheet fitted unstructured REML, but methods prose omits `unstructured`",
            ));
        }
        if matches!(sheet.analysis.kind, AnalysisKind::FactorialAnova(_)) && m_low.contains("type i (sequential)") {
            findings.push(HonestyFinding::new(
                case_label,
                "reml_type_i_contradiction",
                "Factorial REML fit tests Type III marginal hypotheses, but methods prose says Type I (sequential)",
            ));
        }
    } else if ran_classical_rm && (m_low.contains("mixed-effects reml") || m_low.contains("reml) was fitted")) {
        findings.push(HonestyFinding::new(
            case_label,
            "classical_rm_labeled_reml",
            "ResultSheet ran classical RM ANOVA, but methods prose claims REML mixed-effects model was fitted",
        ));
    }

    // C. ROC CI method fallback honesty.
    if let Some(ci_lbl) = tab_first_row_text(sheet, "roc-summary", "CI method") {
        let expected_ci = match ci_lbl {
            "Wilson score" => "wilson score",
            "DeLong (1988)" => "delong",
            "Hanley-McNeil (1982)" => "hanley-mcneil",
            "Newcombe (2006) score" => "newcombe",
            _ => "",
        };
        if !expected_ci.is_empty() && !m_low.contains(expected_ci) {
            findings.push(HonestyFinding::new(
                case_label,
                "roc_ci_fallback_mismatch",
                format!("roc-summary recorded CI method `{ci_lbl}`, but methods prose omits `{expected_ci}`"),
            ));
        }
        if ci_lbl == "Wilson score" && (m_low.contains("delong") || m_low.contains("hanley-mcneil") || m_low.contains("newcombe")) {
            findings.push(HonestyFinding::new(
                case_label,
                "roc_ci_fallback_contradiction",
                "roc-summary fell back to `Wilson score`, but methods prose still names DeLong/Hanley-McNeil/Newcombe",
            ));
        }
    }

    // D. Cox PH CI fallback honesty.
    if let Some(ci_lbl) = tab_first_row_text(sheet, "cox-beta-cis", "CI method")
        && ci_lbl == "Wald"
        && m_low.contains("used asymmetrical profile partial likelihood")
    {
        findings.push(HonestyFinding::new(
            case_label,
            "cox_ci_fallback_contradiction",
            "cox-beta-cis recorded `Wald`, but methods prose claims asymmetrical profile partial likelihood was used",
        ));
    }

    // E. FrequencyDistribution binning fallback honesty.
    if let Some(bin_warn) = sheet.checklist.iter().find(|c| c.assumption == "Binning rule" && c.status == ChecklistStatus::Warn) {
        if bin_warn.explanation.contains("to Scott's rule") && !m_low.contains("scott") {
            findings.push(HonestyFinding::new(
                case_label,
                "freq_binning_fallback_undisclosed",
                "FrequencyDistribution fell back to Scott's rule, but methods prose does not mention Scott",
            ));
        }
        if bin_warn.explanation.contains("to Sturges' rule") && !m_low.contains("sturges") {
            findings.push(HonestyFinding::new(
                case_label,
                "freq_binning_fallback_undisclosed",
                "FrequencyDistribution fell back to Sturges' rule, but methods prose does not mention Sturges",
            ));
        }
        if bin_warn.explanation.contains("single unit-width bin") && !m_low.contains("single unit-width bin") {
            findings.push(HonestyFinding::new(
                case_label,
                "freq_binning_fallback_undisclosed",
                "FrequencyDistribution fell back to a single unit-width bin, but methods prose omits fallback",
            ));
        }
    }
}

fn check_survival_optional_claims(sheet: &ResultSheet, m_low: &str, case_label: &str, findings: &mut Vec<HonestyFinding>) {
    // F. Survival Kaplan-Meier optional test honesty (trend test, median ratio, log-rank).
    if let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { .. }) = &sheet.analysis.kind {
        let has_trend_output = sheet.scalars.iter().any(|sc| sc.key.to_ascii_lowercase().contains("trend"))
            || sheet.tabs.iter().any(|t| t.row_labels.iter().any(|r| r.to_ascii_lowercase().contains("trend")));
        if m_low.contains("log-rank test for trend") && !has_trend_output {
            findings.push(HonestyFinding::new(
                case_label,
                "survival_uncomputed_trend_claimed",
                "methods prose claims `log-rank test for trend` was performed, but ResultSheet contains no trend test output",
            ));
        }
        let has_median_ratio_output =
            sheet.scalars.iter().any(|sc| sc.key.to_ascii_lowercase().contains("median") && sc.key.to_ascii_lowercase().contains("ratio"))
                || sheet
                    .tabs
                    .iter()
                    .any(|t| t.row_labels.iter().any(|r| r.to_ascii_lowercase().contains("median") && r.to_ascii_lowercase().contains("ratio")));
        if m_low.contains("ratio of median survival times with confidence interval was computed") && !has_median_ratio_output {
            findings.push(HonestyFinding::new(
                case_label,
                "survival_uncomputed_median_ratio_claimed",
                "methods prose claims ratio of median survival times with CI was computed, but ResultSheet contains no median-ratio output",
            ));
        }
        let has_comparison_output =
            sheet.scalars.iter().any(|sc| {
                let k = sc.key.to_ascii_lowercase();
                k.contains("log-rank") || k.contains("gehan")
            }) || sheet.tabs.iter().any(|t| t.id == "survival-comparison" || t.title.to_ascii_lowercase().contains("comparison"));
        if m_low.contains("survival curves were compared via mantel-cox") && !has_comparison_output {
            findings.push(HonestyFinding::new(
                case_label,
                "survival_single_cohort_comparison_claimed",
                "methods prose claims survival curves were compared via Mantel-Cox log-rank, but ResultSheet has no inter-cohort comparison output",
            ));
        }
    }
}

// ---------------------------------------------------------------------------
// 7. Ignored Formula / Overridden Terms / Skipped Options (CB-2030 class)
// ---------------------------------------------------------------------------

fn check_formula_and_optional_tests(sheet: &ResultSheet, methods_text: &str, case_label: &str, findings: &mut Vec<HonestyFinding>) {
    let m_low = methods_text.to_ascii_lowercase();

    if let AnalysisKind::FactorialAnova(fac) = &sheet.analysis.kind {
        let fitted_terms: Vec<&str> = sheet.scalars.iter().filter_map(|sc| sc.key.strip_suffix(": F")).collect();
        // If a checklist warning says max_interaction_order was overridden to full model, prose must not claim reduced order.
        let order_overridden = sheet.checklist.iter().any(|c| c.assumption == "Three-way RM interaction order");
        if order_overridden && (m_low.contains("up to order-1") || m_low.contains("up to order-2")) {
            findings.push(HonestyFinding::new(
                case_label,
                "factorial_overridden_order_misstated",
                "three-way RM overrode max_interaction_order to full 3-way model, but methods prose states reduced order",
            ));
        }
        // If explicit formula was provided and fitted_terms exist, verify every fitted term appears in methods prose.
        if fac.formula.is_some() && !fitted_terms.is_empty() {
            let names_all_fitted = fitted_terms.iter().all(|term| methods_text.contains(term));
            if !names_all_fitted && m_low.contains("an explicit model formula") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "factorial_formula_terms_mismatch",
                    format!("FactorialAnova with custom formula fitted terms {fitted_terms:?}, which do not match methods prose:\n{methods_text}"),
                ));
            }
        }
        // If custom formula requested fewer terms than the full model, verify the sheet did NOT silently ignore it and fit extra interaction terms while prose claims selective formula.
        if let Some(ref f) = fac.formula {
            let requested_has_interaction = f.terms.iter().any(|t| matches!(t, FormulaTerm::Interaction2(_, _) | FormulaTerm::Interaction3(_, _, _)));
            let fitted_has_interaction = fitted_terms.iter().any(|t| t.contains(':') || t.contains('×') || t.contains(" x "));
            if !requested_has_interaction && fitted_has_interaction && !m_low.contains("fitted model contained only these terms") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "ignored_formula_reported_as_used",
                    format!("main-effects-only formula still fitted interaction terms {fitted_terms:?}, and methods prose did not disclose actual fitted terms"),
                ));
            }
        }
    }

    // ANCOVA homogeneity of slopes skipped vs tested.
    if let AnalysisKind::Ancova(anc) = &sheet.analysis.kind
        && anc.test_homogeneity_of_slopes
    {
        let has_homog_tab = sheet.tabs.iter().any(|t| t.id == "ancova-homogeneity");
        if !has_homog_tab && m_low.contains("homogeneity of regression slopes was tested") {
            findings.push(HonestyFinding::new(
                case_label,
                "ancova_skipped_slopes_claimed_tested",
                "ANCOVA skipped homogeneity-of-slopes tab, but methods prose claims it was tested",
            ));
        }
    }

    // Contingency diagnostic CI method (Wilson vs Clopper-Pearson) + phi/Cramer's V presence.
    if let AnalysisKind::Contingency(c) = &sheet.analysis.kind {
        if let Some(tab) = sheet.tabs.iter().find(|t| t.id == "contingency-ratios") {
            let tab_cp = tab.row_labels.iter().any(|l| l.contains("Clopper-Pearson"));
            let tab_wilson = tab.row_labels.iter().any(|l| l.contains("Wilson"));
            if tab_cp && m_low.contains("with wilson score intervals") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "contingency_diag_ci_mismatch",
                    "contingency-ratios tab used Clopper-Pearson CIs, but methods prose claims Wilson score intervals",
                ));
            }
            if tab_wilson && m_low.contains("exact clopper-pearson (1934) intervals") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "contingency_diag_ci_mismatch",
                    "contingency-ratios tab used Wilson score CIs, but methods prose claims Clopper-Pearson intervals",
                ));
            }
        }
        if c.compute_phi_and_cramers_v && m_low.contains("phi / cramer's v") {
            let has_phi_or_v = sheet.scalars.iter().any(|sc| {
                let k = sc.key.to_ascii_lowercase();
                k.contains("phi") || k.contains("cramer") || k.contains("cramér")
            }) || sheet.tabs.iter().any(|t| {
                t.row_labels.iter().any(|r| {
                    let rl = r.to_ascii_lowercase();
                    rl.contains("phi") || rl.contains("cramer") || rl.contains("cramér")
                })
            });
            if !has_phi_or_v {
                findings.push(HonestyFinding::new(
                    case_label,
                    "contingency_uncomputed_phi_claimed",
                    "methods prose claims phi / Cramer's V was computed, but ResultSheet contains neither",
                ));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 8. Effect-Size Bidirectional Honesty (CB-2035 class)
// ---------------------------------------------------------------------------

fn sheet_has_finite_tab_metric(sheet: &ResultSheet, needles: &[&str]) -> bool {
    for tab in &sheet.tabs {
        for (c_idx, hdr) in tab.column_headers.iter().enumerate() {
            let h = hdr.to_ascii_lowercase();
            if needles.iter().any(|n| h.contains(n))
                && tab.rows.iter().any(|row| row.get(c_idx).and_then(ResultCell::as_f64).is_some_and(f64::is_finite))
            {
                return true;
            }
        }
        for (r_idx, lbl) in tab.row_labels.iter().enumerate() {
            let rl = lbl.to_ascii_lowercase();
            if needles.iter().any(|n| rl.contains(n))
                && tab.rows.get(r_idx).is_some_and(|row| row.iter().any(|c| c.as_f64().is_some_and(f64::is_finite)))
            {
                return true;
            }
        }
    }
    false
}

fn sheet_has_finite_metric(sheet: &ResultSheet, needles: &[&str]) -> bool {
    let scalar_hit = sheet.scalars.iter().any(|sc| {
        sc.value.is_finite() && {
            let k = sc.key.to_ascii_lowercase();
            needles.iter().any(|n| k.contains(n))
        }
    });
    scalar_hit || sheet_has_finite_tab_metric(sheet, needles)
}

fn check_effect_sizes(sheet: &ResultSheet, methods_text: &str, case_label: &str, findings: &mut Vec<HonestyFinding>) {
    let m_low = methods_text.to_ascii_lowercase();

    // Direction A (Omission — CB-2035): finite effect sizes displayed in a ResultSheet tab must be disclosed in methods prose.
    let checks_present: &[(&str, &[&str], &[&str])] = &[
        ("cohens_d_or_hedges_g", &["cohen's d", "hedges' g", "hedges g", "cohen's d_z", "hedges' g_z"], &["cohen's d", "hedges' g", "hedges' g_z"]),
        ("rank_biserial_or_cliffs_delta", &["rank-biserial", "cliff's delta"], &["rank-biserial", "cliff's delta", "dominance effect"]),
        (
            "partial_eta_squared",
            &["partial eta squared", "partial eta-squared", "partial eta^2", "eta_p^2"],
            &["eta-squared", "eta squared", "eta_p"],
        ),
        ("eta_squared", &["eta squared", "eta-squared", "eta^2"], &["eta-squared", "eta squared"]),
        ("omega_squared", &["omega squared", "omega-squared", "omega^2"], &["omega-squared", "omega squared"]),
        ("epsilon_squared", &["epsilon squared", "epsilon-squared"], &["epsilon-squared", "epsilon squared"]),
        ("kendalls_w", &["kendall's w", "kendall w"], &["kendall's w", "kendall"]),
        ("cramers_v_or_phi", &["cramér's v", "cramer's v", "phi coefficient"], &["cramer's v", "cramér's v", "phi"]),
    ];

    // Skip power analysis (effect size is an input parameter, not an observed result effect size) and descriptive/Monte Carlo.
    if !matches!(
        sheet.analysis.kind,
        AnalysisKind::PowerAnalysis(_)
            | AnalysisKind::DescriptiveStats(_)
            | AnalysisKind::FrequencyDistribution(_)
            | AnalysisKind::OutlierDetection(_)
            | AnalysisKind::PValueStack(_)
            | AnalysisKind::MonteCarloSimulation(_)
            | AnalysisKind::LeveneTest(_)
    ) {
        for (metric_id, sheet_needles, prose_needles) in checks_present {
            // Avoid matching "partial eta squared" as plain "eta squared" when REML/RM/ANCOVA only computes partial eta squared.
            let present_on_tab = if *metric_id == "eta_squared" {
                sheet.tabs.iter().any(|t| {
                    t.column_headers.iter().enumerate().any(|(ci, h)| {
                        let hl = h.to_ascii_lowercase();
                        (hl == "eta squared" || hl.starts_with("eta squared ("))
                            && t.rows.iter().any(|r| r.get(ci).and_then(ResultCell::as_f64).is_some_and(f64::is_finite))
                    }) || t.row_labels.iter().enumerate().any(|(ri, l)| {
                        let ll = l.to_ascii_lowercase();
                        (ll == "eta squared" || ll.starts_with("eta squared ("))
                            && t.rows.get(ri).is_some_and(|r| r.iter().any(|c| c.as_f64().is_some_and(f64::is_finite)))
                    })
                })
            } else {
                sheet_has_finite_tab_metric(sheet, sheet_needles)
            };

            if present_on_tab && !prose_needles.iter().any(|p| m_low.contains(p)) {
                findings.push(HonestyFinding::new(
                    case_label,
                    "effect_size_omitted_in_prose",
                    format!("ResultSheet tab displays finite `{metric_id}`, but methods prose omits it"),
                ));
            }
            if present_on_tab && (m_low.contains("effect sizes are not reported") || m_low.contains("effect sizes are undefined")) {
                findings.push(HonestyFinding::new(
                    case_label,
                    "effect_size_falsely_declared_absent",
                    format!("ResultSheet tab displays finite `{metric_id}`, but methods prose says effect sizes are not reported/undefined"),
                ));
            }
        }
    }

    // Direction B (Fabrication): methods prose explicitly claiming an effect size was computed must match ResultSheet.
    let claims: &[(&str, &[&str])] = &[
        ("standardized effect size index (hedges' g) was computed", &["hedges' g", "hedges g"]),
        ("standardized effect size indices (cohen's d", &["cohen's d", "hedges' g"]),
        ("standardized paired effect size indices (cohen's d_z", &["cohen's d_z", "hedges' g_z", "cohen's d", "hedges' g"]),
        ("rank-biserial / cliff's delta effect sizes", &["rank-biserial", "cliff's delta", "cliff"]),
        ("partial eta-squared and eta-squared effect sizes were calculated", &["partial eta squared", "partial eta^2", "eta squared"]),
        (
            "partial eta-squared and partial omega-squared effect sizes were reported",
            &["partial eta squared", "partial eta^2", "partial omega squared", "partial omega^2"],
        ),
        ("variance-explained effect sizes (eta-squared", &["eta squared", "eta^2"]),
        ("variance-explained effect size (partial eta-squared) was computed", &["partial eta squared", "partial eta^2"]),
    ];

    for (claim_phrase, sheet_needles) in claims {
        if m_low.contains(claim_phrase) && !sheet_has_finite_metric(sheet, sheet_needles) {
            // Allow when response is constant and cells exist as NaN/Empty only if prose says undefined.
            if !m_low.contains("undefined") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "effect_size_claimed_but_absent",
                    format!("methods prose claims `{claim_phrase}`, but ResultSheet has no finite metric matching {sheet_needles:?}"),
                ));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 9. Sidedness / Tail Honesty
// ---------------------------------------------------------------------------

fn check_sidedness(sheet: &ResultSheet, methods_text: &str, case_label: &str, findings: &mut Vec<HonestyFinding>) {
    let m_low = methods_text.to_ascii_lowercase();
    if let AnalysisKind::TwoGroupComparison(tg) = &sheet.analysis.kind {
        let alt = tg.effective_alternative();
        if tg.method == TwoGroupMethod::KolmogorovSmirnov {
            if !m_low.contains("two-tailed") && !m_low.contains("two-sided") {
                findings.push(HonestyFinding::new(
                    case_label,
                    "ks_sidedness_mismatch",
                    "Kolmogorov-Smirnov is always two-sided, but methods prose omits two-tailed/two-sided",
                ));
            }
            return;
        }
        if tg.method == TwoGroupMethod::ShiftFunction {
            return;
        }
        match alt {
            AlternativeHypothesis::TwoSided => {
                if !m_low.contains("two-sided") && !m_low.contains("two-tailed") {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "sidedness_mismatch",
                        "TwoGroupComparison ran TwoSided, but methods prose omits two-sided/two-tailed",
                    ));
                }
            }
            AlternativeHypothesis::Greater | AlternativeHypothesis::Less => {
                if !m_low.contains("one-sided") && !m_low.contains("one-tailed") {
                    findings.push(HonestyFinding::new(
                        case_label,
                        "sidedness_mismatch",
                        format!("TwoGroupComparison ran {alt:?}, but methods prose omits one-sided/one-tailed"),
                    ));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 10. Checklist & Design Honesty (CB-2034 class)
// ---------------------------------------------------------------------------

fn analysis_is_paired_or_rm(kind: &AnalysisKind) -> bool {
    match kind {
        AnalysisKind::TwoGroupComparison(tg) => matches!(
            tg.method,
            TwoGroupMethod::PairedT
                | TwoGroupMethod::RatioPairedT
                | TwoGroupMethod::WilcoxonSignedRank
                | TwoGroupMethod::PairedSignTest
                | TwoGroupMethod::PairedYuenT
        ),
        AnalysisKind::MultipleRowTTests(mr) => mr.paired || matches!(mr.lognormal_mode, LognormalRowTestMode::RatioPaired),
        AnalysisKind::OneWayAnova(ow) => {
            matches!(ow.method, OneWayMethod::RepeatedMeasures { .. } | OneWayMethod::LognormalRepeatedMeasures { .. } | OneWayMethod::Friedman)
        }
        AnalysisKind::FactorialAnova(fac) => {
            fac.repeated_measures != RepeatedMeasuresDesign::None || fac.three_way_rm_factors.is_some_and(|flags| flags.iter().any(|&f| f))
        }
        _ => false,
    }
}

fn check_checklist_honesty(sheet: &ResultSheet, case_label: &str, findings: &mut Vec<HonestyFinding>) {
    if !analysis_is_paired_or_rm(&sheet.analysis.kind) {
        return;
    }
    for item in &sheet.checklist {
        let low = format!("{} {}", item.assumption, item.explanation).to_ascii_lowercase();
        let misstates_independent =
            low.contains("independent groups") || low.contains("observations in different groups are independent") || low.contains("unpaired t");
        if misstates_independent {
            findings.push(HonestyFinding::new(
                case_label,
                "checklist_paired_labeled_independent",
                format!(
                    "paired/RM analysis checklist item `{}` falsely describes independent/unpaired groups: `{}`",
                    item.assumption, item.explanation
                ),
            ));
        }
    }
}
