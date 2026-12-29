//! Table header, row label, footnote, multiplicity correction, and comparison-count (`m`)
//! honesty checks (`CB-1855` class and `docs/pitfalls.md #10`).

use curvebook_doc::{
    AnalysisKind, CurveContrastAdjustment, MultiplicityMethod, MultivariateSpec, OneWayMethod, PValueStackMethod, ResultCell, ResultSheet, ResultTab,
    ResultTabKind, SurvivalAnalysisSpec,
};

use super::text::{
    affirms_any, clause_is_negated, extract_alpha_values, extract_confidence_percents, extract_fdr_q_values, find_word, normalize_text,
    parse_unsigned_after, split_sentences,
};
use crate::metamorphic::runner::CoherenceViolation;

/// Canonical multiplicity correction family actually executed on a `ResultSheet`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ExecutedMultiplicity {
    Unadjusted,
    Tukey,
    Dunnett,
    Sidak,
    Bonferroni,
    HolmBonferroni,
    HolmSidak,
    Hochberg,
    Hommel,
    GamesHowell,
    DunnettT3,
    TamhaneT2,
    DunnBonferroni,
    NewmanKeuls,
    Duncan,
    Scheffe,
    BenjaminiHochbergFdr,
    BenjaminiYekutieliFdr,
    TwoStageBkyFdr,
    LinearTrend,
}

impl ExecutedMultiplicity {
    const fn is_unadjusted(self) -> bool {
        matches!(self, Self::Unadjusted)
    }

    const fn is_fdr(self) -> bool {
        matches!(self, Self::BenjaminiHochbergFdr | Self::BenjaminiYekutieliFdr | Self::TwoStageBkyFdr)
    }

    const fn is_fwer_adjusted(self) -> bool {
        !self.is_unadjusted() && !self.is_fdr() && !matches!(self, Self::LinearTrend)
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Unadjusted => "unadjusted",
            Self::Tukey => "Tukey",
            Self::Dunnett => "Dunnett",
            Self::Sidak => "Sidak",
            Self::Bonferroni => "Bonferroni",
            Self::HolmBonferroni => "Holm-Bonferroni",
            Self::HolmSidak => "Holm-Sidak",
            Self::Hochberg => "Hochberg",
            Self::Hommel => "Hommel",
            Self::GamesHowell => "Games-Howell",
            Self::DunnettT3 => "Dunnett's T3",
            Self::TamhaneT2 => "Tamhane's T2",
            Self::DunnBonferroni => "Dunn (Bonferroni)",
            Self::NewmanKeuls => "Newman-Keuls",
            Self::Duncan => "Duncan",
            Self::Scheffe => "Scheffe",
            Self::BenjaminiHochbergFdr => "Benjamini-Hochberg FDR",
            Self::BenjaminiYekutieliFdr => "Benjamini-Yekutieli FDR",
            Self::TwoStageBkyFdr => "Two-stage BKY FDR",
            Self::LinearTrend => "Linear trend",
        }
    }

    fn from_method(method: MultiplicityMethod) -> Self {
        match method {
            MultiplicityMethod::None | MultiplicityMethod::FisherLsd => Self::Unadjusted,
            MultiplicityMethod::TukeyHsd => Self::Tukey,
            MultiplicityMethod::Dunnett { .. } => Self::Dunnett,
            MultiplicityMethod::Sidak => Self::Sidak,
            MultiplicityMethod::Bonferroni => Self::Bonferroni,
            MultiplicityMethod::HolmBonferroni => Self::HolmBonferroni,
            MultiplicityMethod::HolmSidak => Self::HolmSidak,
            MultiplicityMethod::Hochberg => Self::Hochberg,
            MultiplicityMethod::Hommel => Self::Hommel,
            MultiplicityMethod::GamesHowell => Self::GamesHowell,
            MultiplicityMethod::DunnettT3 => Self::DunnettT3,
            MultiplicityMethod::TamhaneT2 => Self::TamhaneT2,
            MultiplicityMethod::DunnRankSum => Self::DunnBonferroni,
            MultiplicityMethod::NewmanKeuls => Self::NewmanKeuls,
            MultiplicityMethod::Duncan => Self::Duncan,
            MultiplicityMethod::Scheffe => Self::Scheffe,
            MultiplicityMethod::BenjaminiHochbergFdr => Self::BenjaminiHochbergFdr,
            MultiplicityMethod::BenjaminiYekutieliFdr => Self::BenjaminiYekutieliFdr,
            MultiplicityMethod::TwoStageBkyFdr => Self::TwoStageBkyFdr,
            MultiplicityMethod::LinearTrend => Self::LinearTrend,
        }
    }

    fn from_p_value_stack(method: PValueStackMethod) -> Self {
        match method {
            PValueStackMethod::Bonferroni => Self::Bonferroni,
            PValueStackMethod::HolmBonferroni => Self::HolmBonferroni,
            PValueStackMethod::Hochberg => Self::Hochberg,
            PValueStackMethod::Hommel => Self::Hommel,
            PValueStackMethod::Sidak => Self::Sidak,
            PValueStackMethod::HolmSidak => Self::HolmSidak,
            PValueStackMethod::BenjaminiHochberg => Self::BenjaminiHochbergFdr,
            PValueStackMethod::TwoStageBky => Self::TwoStageBkyFdr,
            PValueStackMethod::BenjaminiYekutieli => Self::BenjaminiYekutieliFdr,
        }
    }
}

/// Resolve the multiplicity procedure that actually executes for `sheet`.
pub(super) fn resolve_executed_multiplicity(sheet: &ResultSheet) -> Option<ExecutedMultiplicity> {
    match &sheet.analysis.kind {
        AnalysisKind::OneWayAnova(spec) => {
            let req = spec.multiplicity.method;
            let eff = match spec.method {
                OneWayMethod::KruskalWallis => match req {
                    MultiplicityMethod::None | MultiplicityMethod::FisherLsd => ExecutedMultiplicity::Unadjusted,
                    MultiplicityMethod::TamhaneT2 => ExecutedMultiplicity::Sidak,
                    m if m.is_pairwise_adjustment() => ExecutedMultiplicity::from_method(m),
                    _ => ExecutedMultiplicity::DunnBonferroni,
                },
                OneWayMethod::Friedman => match req {
                    MultiplicityMethod::None | MultiplicityMethod::FisherLsd => ExecutedMultiplicity::Unadjusted,
                    MultiplicityMethod::DunnRankSum | MultiplicityMethod::Dunnett { .. } => ExecutedMultiplicity::DunnBonferroni,
                    m if m.is_pairwise_adjustment() => ExecutedMultiplicity::from_method(m),
                    _ => return None,
                },
                OneWayMethod::WelchAnova | OneWayMethod::BrownForsytheAndWelch | OneWayMethod::LognormalWelch | OneWayMethod::LognormalWelchBf
                    if matches!(req, MultiplicityMethod::TukeyHsd | MultiplicityMethod::NewmanKeuls | MultiplicityMethod::Duncan) =>
                {
                    ExecutedMultiplicity::GamesHowell
                }
                OneWayMethod::TrimmedMeansAnova
                    if matches!(
                        req,
                        MultiplicityMethod::TukeyHsd
                            | MultiplicityMethod::GamesHowell
                            | MultiplicityMethod::Dunnett { .. }
                            | MultiplicityMethod::NewmanKeuls
                            | MultiplicityMethod::Duncan
                    ) =>
                {
                    ExecutedMultiplicity::DunnettT3
                }
                _ => ExecutedMultiplicity::from_method(req),
            };
            Some(eff)
        }
        AnalysisKind::FactorialAnova(spec) => {
            if spec.multiplicity.method == MultiplicityMethod::Scheffe {
                let mc_tabs: Vec<&ResultTab> = sheet.tabs.iter().filter(|t| is_pairwise_multiplicity_tab(t)).collect();
                if !mc_tabs.is_empty() && mc_tabs.iter().all(|t| tab_replaced_scheffe_with_sidak(t)) {
                    return Some(ExecutedMultiplicity::Sidak);
                }
            }
            Some(ExecutedMultiplicity::from_method(spec.multiplicity.method))
        }
        AnalysisKind::Ancova(spec) => Some(ExecutedMultiplicity::from_method(spec.multiplicity.method)),
        AnalysisKind::NestedComparison(spec) => Some(ExecutedMultiplicity::from_method(spec.multiplicity.method)),
        AnalysisKind::MultipleRowTTests(spec) => {
            let m = spec.multiplicity.method;
            if m.is_unadjusted() || m.is_pairwise_adjustment() {
                Some(ExecutedMultiplicity::from_method(m))
            } else if m == MultiplicityMethod::TamhaneT2 {
                Some(ExecutedMultiplicity::Sidak)
            } else {
                Some(ExecutedMultiplicity::Bonferroni)
            }
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            let m = multiplicity.method;
            let targeted = multiplicity.selected_pairs.is_some() || multiplicity.control_column.is_some();
            if m.is_unadjusted() || m.is_pairwise_adjustment() {
                Some(ExecutedMultiplicity::from_method(m))
            } else if m == MultiplicityMethod::TamhaneT2 && targeted {
                Some(ExecutedMultiplicity::Sidak)
            } else {
                Some(ExecutedMultiplicity::Bonferroni)
            }
        }
        AnalysisKind::NonlinearRegression(nl) => {
            if !sheet.tabs.iter().any(|t| t.id == "curve_parameter_contrasts") {
                return None;
            }
            let adj = nl.parameter_contrasts.as_ref().map_or(CurveContrastAdjustment::Holm, |c| c.adjustment);
            Some(match adj {
                CurveContrastAdjustment::Holm => ExecutedMultiplicity::HolmBonferroni,
                CurveContrastAdjustment::BenjaminiHochbergFdr => ExecutedMultiplicity::BenjaminiHochbergFdr,
                CurveContrastAdjustment::Unadjusted => ExecutedMultiplicity::Unadjusted,
            })
        }
        AnalysisKind::PValueStack(ps) => Some(ExecutedMultiplicity::from_p_value_stack(ps.method)),
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { .. }) => {
            sheet.tabs.iter().any(|t| t.id == "corr-matrix-fdr").then_some(ExecutedMultiplicity::BenjaminiHochbergFdr)
        }
        _ => None,
    }
}

/// Inspect every tab of `sheet` directly for dishonest headers, row labels, footnotes,
/// named correction contradictions, and comparison-count (`m`) mismatches (`CB-1855` class).
pub(super) fn check_result_sheet_multiplicity_labels(sheet: &ResultSheet, violations: &mut Vec<CoherenceViolation>) {
    let executed_opt = resolve_executed_multiplicity(sheet);
    let expected_conf_pct = sheet.analysis.confidence_level.percent();
    let tost_conf_pct = 100.0 * (1.0 - 2.0 * sheet.analysis.confidence_level.alpha());

    for tab in &sheet.tabs {
        check_tab_ci_header_confidence(sheet, tab, expected_conf_pct, tost_conf_pct, violations);

        if tab.id == "multiple-row-summary" && executed_opt == Some(ExecutedMultiplicity::Unadjusted) {
            check_unadjusted_summary_row_labels(sheet, tab, violations);
        }

        if is_multi_column_one_sample_tab(tab) {
            check_one_sample_multiplicity_tab(sheet, tab, violations);
            continue;
        }

        if !is_pairwise_multiplicity_tab(tab) {
            continue;
        }
        let tab_executed = infer_tab_executed_multiplicity(tab, executed_opt);
        if let Some(exec) = tab_executed {
            check_mc_tab_headers(sheet, tab, exec, violations);
            check_mc_tab_footnotes(sheet, tab, exec, violations);
            check_mc_tab_named_correction(sheet, tab, exec, violations);
        }
        check_mc_tab_comparison_count_footnotes(sheet, tab, violations);
    }
}

fn is_multi_column_one_sample_tab(tab: &ResultTab) -> bool {
    tab.footnotes.iter().any(|f| f.contains("Family: multi-column one-sample"))
}

fn check_one_sample_multiplicity_tab(sheet: &ResultSheet, tab: &ResultTab, violations: &mut Vec<CoherenceViolation>) {
    let Some(exec) = infer_tab_executed_multiplicity(tab, None) else {
        return;
    };
    let m_cols = tab.column_headers.len();
    if exec.is_unadjusted() {
        for lbl in &tab.row_labels {
            let norm = normalize_text(lbl);
            if is_adjusted_p_label(&norm) || is_fdr_q_label(&norm) {
                violations.push(CoherenceViolation::new(
                    "table_label_dishonest",
                    format!("sheet `{}` tab `{}` row `{lbl}` labels unadjusted one-sample P values as adjusted/FDR", sheet.id.as_str(), tab.id),
                ));
            }
        }
    }
    check_mc_tab_footnotes(sheet, tab, exec, violations);
    for note in &tab.footnotes {
        let norm = normalize_text(note);
        for (_, m_val) in parse_unsigned_after(&norm, "m =") {
            if m_cols > 0 && m_val != m_cols {
                violations.push(CoherenceViolation::new(
                    "comparison_count_mismatch",
                    format!("sheet `{}` tab `{}` footnote reports m = {m_val} but tab has {m_cols} column(s)", sheet.id.as_str(), tab.id),
                ));
            }
        }
    }
}

fn is_pairwise_multiplicity_tab(tab: &ResultTab) -> bool {
    if matches!(tab.id.as_str(), "linear-trend" | "power-sensitivity") {
        return false;
    }
    if tab.kind == ResultTabKind::MultipleComparisons {
        return true;
    }
    let id_lower = tab.id.to_ascii_lowercase();
    id_lower.contains("multiple-comparisons")
        || id_lower.contains("pairwise")
        || id_lower == "curve_parameter_contrasts"
        || id_lower == "multiple-row-comparisons"
}

fn tab_replaced_scheffe_with_sidak(tab: &ResultTab) -> bool {
    tab.footnotes.iter().any(|f| f.contains("Scheffe correction was replaced with Sidak"))
}

fn infer_tab_executed_multiplicity(tab: &ResultTab, spec_exec: Option<ExecutedMultiplicity>) -> Option<ExecutedMultiplicity> {
    if spec_exec == Some(ExecutedMultiplicity::Scheffe) && tab_replaced_scheffe_with_sidak(tab) {
        return Some(ExecutedMultiplicity::Sidak);
    }
    if let Some(exec) = spec_exec {
        return Some(exec);
    }
    // Fallback for tabs whose spec multiplicity is not exposed on old commits (e.g. multi-column one-sample):
    for note in &tab.footnotes {
        let norm = normalize_text(note);
        if norm.contains("p values unadjusted") || norm.contains("correction: none") || norm.contains("fisher's lsd (unadjusted)") {
            return Some(ExecutedMultiplicity::Unadjusted);
        }
        if norm.contains("fdr q values reported") {
            if norm.contains("benjamini-yekutieli") {
                return Some(ExecutedMultiplicity::BenjaminiYekutieliFdr);
            }
            if norm.contains("bky") || norm.contains("benjamini-krieger-yekutieli") {
                return Some(ExecutedMultiplicity::TwoStageBkyFdr);
            }
            return Some(ExecutedMultiplicity::BenjaminiHochbergFdr);
        }
    }
    None
}

fn check_tab_ci_header_confidence(
    sheet: &ResultSheet,
    tab: &ResultTab,
    expected_conf_pct: f64,
    tost_conf_pct: f64,
    violations: &mut Vec<CoherenceViolation>,
) {
    let is_tost_tab = tab.id == "tost-equivalence";
    for header in &tab.column_headers {
        let norm = normalize_text(header);
        for pct in extract_confidence_percents(&norm) {
            let matches_main = (pct - expected_conf_pct).abs() <= 0.05;
            let matches_tost = is_tost_tab && (pct - tost_conf_pct).abs() <= 0.05;
            if !matches_main && !matches_tost {
                violations.push(CoherenceViolation::new(
                    "confidence_level_mismatch",
                    format!(
                        "sheet `{}` tab `{}` column header `{header}` claims {pct}% CI, expected {expected_conf_pct}%",
                        sheet.id.as_str(),
                        tab.id
                    ),
                ));
            }
        }
    }
}

fn check_unadjusted_summary_row_labels(sheet: &ResultSheet, tab: &ResultTab, violations: &mut Vec<CoherenceViolation>) {
    for label in &tab.row_labels {
        let norm = normalize_text(label);
        if is_adjusted_p_label(&norm) {
            violations.push(CoherenceViolation::new(
                "table_label_dishonest",
                format!(
                    "sheet `{}` tab `{}` row `{label}` labels unadjusted P values as adjusted when multiplicity is unadjusted (CB-1855 class)",
                    sheet.id.as_str(),
                    tab.id
                ),
            ));
        }
    }
}

fn is_adjusted_p_label(norm: &str) -> bool {
    if norm.contains("unadjusted") {
        return false;
    }
    norm.contains("adjusted p")
        || norm.contains("adj. p")
        || norm.contains("adj p")
        || norm.contains("multiplicity-adjusted")
        || norm.contains("multiplicity adjusted")
}

fn is_fdr_q_label(norm: &str) -> bool {
    norm.contains("fdr q") || norm.contains("q value") || norm.contains("q-value") || norm.contains("bky decision")
}

fn check_mc_tab_headers(sheet: &ResultSheet, tab: &ResultTab, exec: ExecutedMultiplicity, violations: &mut Vec<CoherenceViolation>) {
    let norm_headers: Vec<String> = tab.column_headers.iter().map(|h| normalize_text(h)).collect();
    let row_count = count_comparison_rows(tab);

    if exec.is_unadjusted() {
        for (raw, norm) in tab.column_headers.iter().zip(&norm_headers) {
            if is_adjusted_p_label(norm) || is_fdr_q_label(norm) {
                violations.push(CoherenceViolation::new(
                    "table_header_dishonest",
                    format!(
                        "sheet `{}` tab `{}` header `{raw}` labels unadjusted P values as adjusted/FDR (CB-1855 class)",
                        sheet.id.as_str(),
                        tab.id
                    ),
                ));
            }
            if norm.contains("simultaneous") && norm.contains("ci") {
                violations.push(CoherenceViolation::new(
                    "table_header_dishonest",
                    format!("sheet `{}` tab `{}` header `{raw}` claims simultaneous CI for an unadjusted procedure", sheet.id.as_str(), tab.id),
                ));
            }
        }
        return;
    }

    if exec.is_fdr() {
        let has_q_col = norm_headers.iter().any(|h| is_fdr_q_label(h));
        let has_adj_p_col = norm_headers.iter().any(|h| is_adjusted_p_label(h));
        if has_adj_p_col && !has_q_col {
            violations.push(CoherenceViolation::new(
                "table_header_dishonest",
                format!(
                    "sheet `{}` tab `{}` labels {} FDR q values with `Adjusted P` instead of an FDR q-value header",
                    sheet.id.as_str(),
                    tab.id,
                    exec.label()
                ),
            ));
        }
        return;
    }

    if exec.is_fwer_adjusted() && row_count >= 2 {
        for (raw, norm) in tab.column_headers.iter().zip(&norm_headers) {
            if is_fdr_q_label(norm) {
                violations.push(CoherenceViolation::new(
                    "table_header_dishonest",
                    format!("sheet `{}` tab `{}` header `{raw}` labels FWER ({}) P values as FDR q values", sheet.id.as_str(), tab.id, exec.label()),
                ));
            }
        }
        let has_adj_col = norm_headers.iter().any(|h| is_adjusted_p_label(h));
        let has_unadj_col = norm_headers.iter().any(|h| h.contains("unadjusted p") || h.contains("p value (unadjusted)"));
        if has_unadj_col && !has_adj_col {
            violations.push(CoherenceViolation::new(
                "table_header_dishonest",
                format!("sheet `{}` tab `{}` only labels P column unadjusted even though {} ran", sheet.id.as_str(), tab.id, exec.label()),
            ));
        }
    }
}

fn expected_tab_alpha_and_q(sheet: &ResultSheet, exec: ExecutedMultiplicity) -> (f64, Option<f64>) {
    let base_alpha = sheet.analysis.confidence_level.alpha();
    if exec.is_fdr() {
        let q = match &sheet.analysis.kind {
            AnalysisKind::PValueStack(ps) => Some(sheet.lookup_scalar("Threshold", None).unwrap_or(ps.threshold)),
            AnalysisKind::NonlinearRegression(_) => Some(base_alpha),
            other => other.multiplicity_spec().map(|m| m.threshold),
        };
        return (base_alpha, q);
    }
    let alpha = match &sheet.analysis.kind {
        AnalysisKind::MultipleRowTTests(mr) => mr.multiplicity.threshold,
        AnalysisKind::PValueStack(ps) => sheet.lookup_scalar("Threshold", None).unwrap_or(ps.threshold),
        _ => base_alpha,
    };
    (alpha, None)
}

fn extract_expected_fp_alpha(norm: &str) -> Option<f64> {
    let (_, rhs) = norm.split_once("m * alpha =")?;
    let (_, after_star) = rhs.split_once('*')?;
    let token = after_star.trim_start().split(|c: char| !(c.is_ascii_digit() || c == '.')).next()?;
    token.parse::<f64>().ok().filter(|v| v.is_finite() && *v > 0.0 && *v < 1.0)
}

fn check_mc_tab_footnotes(sheet: &ResultSheet, tab: &ResultTab, exec: ExecutedMultiplicity, violations: &mut Vec<CoherenceViolation>) {
    let (expected_alpha, expected_q) = expected_tab_alpha_and_q(sheet, exec);
    for note in &tab.footnotes {
        let norm = normalize_text(note);
        if exec.is_unadjusted() {
            let claims_control = affirms_any(
                &norm,
                &[
                    "controls fwer",
                    "controls familywise error",
                    "controls family-wise error",
                    "controls fdr",
                    "controls false discovery rate",
                    "p values adjusted",
                    "p values are adjusted",
                    "fdr q values reported",
                    "intervals are simultaneous",
                ],
            );
            if claims_control {
                violations.push(CoherenceViolation::new(
                    "table_footnote_dishonest",
                    format!(
                        "sheet `{}` tab `{}` footnote falsely claims multiplicity adjustment/control for unadjusted method: `{note}`",
                        sheet.id.as_str(),
                        tab.id
                    ),
                ));
            }
        } else if exec.is_fdr() {
            if affirms_any(&norm, &["p values unadjusted", "controls fwer", "controls family-wise error", "controls familywise error"]) {
                violations.push(CoherenceViolation::new(
                    "table_footnote_dishonest",
                    format!("sheet `{}` tab `{}` footnote contradicts executed {} FDR control: `{note}`", sheet.id.as_str(), tab.id, exec.label()),
                ));
            }
        } else if exec.is_fwer_adjusted() {
            let single_per_slice_note = norm.contains("1 comparison per slice") || norm.contains("leaves unadjusted p values unchanged");
            if !single_per_slice_note && affirms_any(&norm, &["p values unadjusted", "fdr q values reported"]) {
                violations.push(CoherenceViolation::new(
                    "table_footnote_dishonest",
                    format!(
                        "sheet `{}` tab `{}` footnote contradicts executed {} FWER adjustment: `{note}`",
                        sheet.id.as_str(),
                        tab.id,
                        exec.label()
                    ),
                ));
            }
        }

        // Cross-check numeric `alpha = ...` / `m * alpha = ...` / `Q = ...` printed in tab footnotes.
        if let Some(exp_q) = expected_q {
            for q_val in extract_fdr_q_values(&norm) {
                if (q_val - exp_q).abs() > 1e-4 {
                    violations.push(CoherenceViolation::new(
                        "table_footnote_dishonest",
                        format!(
                            "sheet `{}` tab `{}` footnote states Q = {q_val}, expected executed Q = {exp_q}: `{note}`",
                            sheet.id.as_str(),
                            tab.id
                        ),
                    ));
                }
            }
        } else {
            for alpha_val in extract_alpha_values(&norm) {
                if (alpha_val - expected_alpha).abs() > 1e-4 {
                    violations.push(CoherenceViolation::new(
                        "table_footnote_dishonest",
                        format!(
                            "sheet `{}` tab `{}` footnote states alpha = {alpha_val}, expected executed alpha = {expected_alpha}: `{note}`",
                            sheet.id.as_str(),
                            tab.id
                        ),
                    ));
                }
            }
            if let Some(fp_alpha) = extract_expected_fp_alpha(&norm)
                && (fp_alpha - expected_alpha).abs() > 1e-4
            {
                violations.push(CoherenceViolation::new(
                    "table_footnote_dishonest",
                    format!(
                        "sheet `{}` tab `{}` footnote uses m * alpha with alpha = {fp_alpha}, expected executed alpha = {expected_alpha}: `{note}`",
                        sheet.id.as_str(),
                        tab.id
                    ),
                ));
            }
        }
    }
}

fn check_mc_tab_named_correction(sheet: &ResultSheet, tab: &ResultTab, exec: ExecutedMultiplicity, violations: &mut Vec<CoherenceViolation>) {
    let title_norm = normalize_text(&tab.title);
    for claimed in extract_named_corrections(&title_norm) {
        if !correction_compatible(exec, claimed) {
            violations.push(CoherenceViolation::new(
                "multiplicity_label_mismatch",
                format!(
                    "sheet `{}` tab `{}` title `{}` names {} but executed multiplicity was {}",
                    sheet.id.as_str(),
                    tab.id,
                    tab.title,
                    claimed.label(),
                    exec.label()
                ),
            ));
        }
    }

    for note in &tab.footnotes {
        let norm = normalize_text(note);
        let target_clause = norm.split_once("correction:").map(|(_, r)| r).or_else(|| norm.split_once("multiplicity:").map(|(_, r)| r));
        if let Some(clause) = target_clause {
            // In `Correction: <method>` footnotes, "Correction: Dunn" specifically denotes Dunn's
            // Bonferroni-adjusted rank-sum procedure (`CB-1855`), NOT another adjustment like Sidak/Holm.
            let strictly_compatible = |claimed: ExecutedMultiplicity| {
                if claimed == ExecutedMultiplicity::DunnBonferroni {
                    matches!(exec, ExecutedMultiplicity::DunnBonferroni | ExecutedMultiplicity::Bonferroni)
                } else {
                    correction_compatible(exec, claimed)
                }
            };
            for claimed in extract_named_corrections(clause) {
                if !strictly_compatible(claimed) {
                    violations.push(CoherenceViolation::new(
                        "multiplicity_label_mismatch",
                        format!(
                            "sheet `{}` tab `{}` footnote names {} but executed multiplicity was {}: `{note}`",
                            sheet.id.as_str(),
                            tab.id,
                            claimed.label(),
                            exec.label()
                        ),
                    ));
                }
            }
        }
    }
}

/// Check that every explicit `m = <N>` or `all <N> comparisons reported` in a multiplicity tab's
/// footnotes matches the actual comparison row count of that tab.
fn check_mc_tab_comparison_count_footnotes(sheet: &ResultSheet, tab: &ResultTab, violations: &mut Vec<CoherenceViolation>) {
    let actual_rows = count_comparison_rows(tab);
    if actual_rows == 0 {
        return;
    }
    let is_curve_contrasts = tab.id == "curve_parameter_contrasts";
    let curve_family_m = sheet.lookup_scalar("contrast_family_size", None).filter(|v| v.is_finite() && *v >= 1.0).map(|v| v.round() as usize);

    for note in &tab.footnotes {
        let norm = normalize_text(note);
        let is_per_slice = norm.contains("per-slice") || norm.contains("per slice");
        for (_, reported_all) in parse_unsigned_after(&norm, "all ") {
            let pattern = format!("all {reported_all} comparison");
            if norm.contains(&pattern) && reported_all != actual_rows {
                violations.push(CoherenceViolation::new(
                    "comparison_count_mismatch",
                    format!(
                        "sheet `{}` tab `{}` footnote reports `all {reported_all} comparisons` but tab has {actual_rows} comparison row(s)",
                        sheet.id.as_str(),
                        tab.id
                    ),
                ));
            }
        }
        if is_per_slice {
            if let Some((_, tail)) = norm.split_once("family:")
                && let Some((n_slices, per_slice)) = parse_exact_per_slice_counts(tail)
                && n_slices.saturating_mul(per_slice) != actual_rows
            {
                violations.push(CoherenceViolation::new(
                    "comparison_count_mismatch",
                    format!(
                        "sheet `{}` tab `{}` footnote states {n_slices} per-slice families of {per_slice} comparisons ({}) but tab has {actual_rows} row(s)",
                        sheet.id.as_str(),
                        tab.id,
                        n_slices.saturating_mul(per_slice)
                    ),
                ));
            }
            for (_, m_val) in parse_unsigned_after(&norm, "m =") {
                if m_val == 0 || m_val > actual_rows {
                    violations.push(CoherenceViolation::new(
                        "comparison_count_mismatch",
                        format!(
                            "sheet `{}` tab `{}` per-slice footnote reports impossible `m = {m_val}` for tab with {actual_rows} comparison row(s)",
                            sheet.id.as_str(),
                            tab.id
                        ),
                    ));
                }
            }
        } else {
            for (pos, m_val) in parse_unsigned_after(&norm, "m =") {
                let after = norm.get(pos..).unwrap_or("");
                if after.starts_with("m = 1 comparison in family") {
                    if actual_rows != 1 {
                        violations.push(CoherenceViolation::new(
                            "comparison_count_mismatch",
                            format!(
                                "sheet `{}` tab `{}` footnote says `m = 1` but tab has {actual_rows} comparison row(s)",
                                sheet.id.as_str(),
                                tab.id
                            ),
                        ));
                    }
                    continue;
                }
                let expected = if is_curve_contrasts { curve_family_m.unwrap_or(actual_rows) } else { actual_rows };
                if m_val != expected {
                    violations.push(CoherenceViolation::new(
                        "comparison_count_mismatch",
                        format!(
                            "sheet `{}` tab `{}` footnote reports `m = {m_val}` but executed comparison count is {expected}",
                            sheet.id.as_str(),
                            tab.id
                        ),
                    ));
                }
            }
        }
    }
}

fn parse_exact_per_slice_counts(family_tail: &str) -> Option<(usize, usize)> {
    let (_, slices_val) = parse_unsigned_after(family_tail, " ").into_iter().next()?;
    let after_sep = family_tail.split_once("separate per-slice families (")?.1;
    if after_sep.starts_with("up to ") {
        return None;
    }
    let per_digits: String = after_sep.chars().take_while(char::is_ascii_digit).collect();
    let per_val = per_digits.parse::<usize>().ok()?;
    after_sep.get(per_digits.len()..)?.trim_start().starts_with("comparison").then_some((slices_val, per_val))
}

/// Count actual comparison rows in a multiplicity tab (excluding blank and summary rows).
#[must_use]
pub(super) fn count_comparison_rows(tab: &ResultTab) -> usize {
    tab.rows
        .iter()
        .enumerate()
        .filter(|&(idx, row)| {
            let non_empty = row.iter().any(|cell| !matches!(cell, ResultCell::Empty));
            if !non_empty {
                return false;
            }
            let lbl = tab.row_labels.get(idx).map_or("", String::as_str).trim().to_ascii_lowercase();
            !(lbl.starts_with("total") || lbl.starts_with("summary") || lbl.starts_with("overall") || lbl.starts_with("note"))
        })
        .count()
}

/// Cross-check multiplicity correction wording and explicit comparison counts in `prose`
/// against what actually executed on `sheet`.
pub(super) fn check_multiplicity_prose(sheet: &ResultSheet, prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let executed_opt = resolve_executed_multiplicity(sheet);
    let mc_tabs: Vec<&ResultTab> = sheet.tabs.iter().filter(|t| is_pairwise_multiplicity_tab(t)).collect();
    let has_mc_results =
        !mc_tabs.is_empty() || matches!(sheet.analysis.kind, AnalysisKind::PValueStack(_)) || sheet.tabs.iter().any(|t| t.id == "corr-matrix-fdr");

    if let Some(exec) = executed_opt {
        if !has_mc_results && !matches!(exec, ExecutedMultiplicity::Unadjusted | ExecutedMultiplicity::LinearTrend) {
            if affirms_any(prose, &["multiple comparisons used ", "pairwise log-rank comparisons used "]) {
                violations.push(CoherenceViolation::new(
                    "multiplicity_prose_mismatch",
                    format!(
                        "sheet `{}` methods report claims pairwise comparisons ran, but no MultipleComparisons tab was produced",
                        sheet.id.as_str()
                    ),
                ));
            }
        } else if has_mc_results {
            check_prose_correction_alignment(sheet, prose, exec, violations);
        }
    }

    check_prose_comparison_counts(sheet, &mc_tabs, prose, violations);
}

fn sheet_has_mixed_scheffe_and_sidak(sheet: &ResultSheet) -> bool {
    if !matches!(&sheet.analysis.kind, AnalysisKind::FactorialAnova(s) if s.multiplicity.method == MultiplicityMethod::Scheffe) {
        return false;
    }
    let mc_tabs: Vec<&ResultTab> = sheet.tabs.iter().filter(|t| is_pairwise_multiplicity_tab(t)).collect();
    let sidak_count = mc_tabs.iter().filter(|t| tab_replaced_scheffe_with_sidak(t)).count();
    sidak_count > 0 && sidak_count < mc_tabs.len()
}

fn sheet_used_dunnett_smm_fallback(sheet: &ResultSheet) -> bool {
    sheet
        .tabs
        .iter()
        .filter(|t| is_pairwise_multiplicity_tab(t))
        .any(|t| t.column_headers.iter().any(|h| h.contains("(SMM)")) || t.footnotes.iter().any(|f| f.contains("Studentized Maximum Modulus")))
}

fn check_prose_correction_alignment(sheet: &ResultSheet, prose: &str, exec: ExecutedMultiplicity, violations: &mut Vec<CoherenceViolation>) {
    let claimed = extract_named_corrections(prose);
    if exec.is_unadjusted() {
        for c in &claimed {
            if !c.is_unadjusted() {
                violations.push(CoherenceViolation::new(
                    "multiplicity_prose_mismatch",
                    format!("sheet `{}` executed unadjusted comparisons but methods report affirmatively claims {}", sheet.id.as_str(), c.label()),
                ));
            }
        }
        if affirms_any(prose, &["multiplicity-adjusted", "controls family-wise error", "controls familywise error", "false discovery rate"]) {
            violations.push(CoherenceViolation::new(
                "multiplicity_prose_mismatch",
                format!(
                    "sheet `{}` executed unadjusted comparisons but methods report claims multiplicity adjustment or FWER/FDR control",
                    sheet.id.as_str()
                ),
            ));
        }
        if !prose_mentions_synonym(prose, ExecutedMultiplicity::Unadjusted) {
            violations.push(CoherenceViolation::new(
                "multiplicity_prose_omitted",
                format!(
                    "sheet `{}` executed unadjusted comparisons but methods report does not disclose that P values are unadjusted",
                    sheet.id.as_str()
                ),
            ));
        }
        return;
    }

    if exec == ExecutedMultiplicity::LinearTrend {
        return;
    }

    let mixed_scheffe_sidak = sheet_has_mixed_scheffe_and_sidak(sheet);
    let dunnett_smm_fallback = exec == ExecutedMultiplicity::Dunnett && sheet_used_dunnett_smm_fallback(sheet);
    let is_compatible = |c: ExecutedMultiplicity| correction_compatible(exec, c) || (mixed_scheffe_sidak && c == ExecutedMultiplicity::Sidak);

    for c in &claimed {
        if !is_compatible(*c) {
            violations.push(CoherenceViolation::new(
                "multiplicity_prose_mismatch",
                format!("sheet `{}` executed {} but methods report affirmatively names {}", sheet.id.as_str(), exec.label(), c.label()),
            ));
        }
    }

    // Must mention the executed correction (or a canonical synonym) in the methods prose.
    let mentions_smm = prose.contains("studentized maximum modulus") || prose.contains("smm fallback") || prose.contains("(smm)");
    let mentions_expected =
        claimed.iter().any(|&c| is_compatible(c)) || prose_mentions_synonym(prose, exec) || (dunnett_smm_fallback && mentions_smm);
    if !mentions_expected {
        violations.push(CoherenceViolation::new(
            "multiplicity_prose_omitted",
            format!("sheet `{}` executed {} but methods report does not name it", sheet.id.as_str(), exec.label()),
        ));
    }
    if dunnett_smm_fallback && !mentions_smm {
        violations.push(CoherenceViolation::new(
            "fallback_undisclosed",
            format!(
                "sheet `{}` fell back from Dunnett to conservative Studentized Maximum Modulus (SMM), but methods report omits SMM disclosure",
                sheet.id.as_str()
            ),
        ));
    }
}

fn prose_mentions_synonym(prose: &str, exec: ExecutedMultiplicity) -> bool {
    match exec {
        ExecutedMultiplicity::Unadjusted => {
            prose.contains("unadjusted")
                || prose.contains("uncorrected")
                || prose.contains("no multiplicity")
                || prose.contains("without multiplicity")
                || prose.contains("without correction")
                || prose.contains("fisher's unprotected")
                || prose.contains("fisher's lsd")
                || prose.contains("unprotected lsd")
        }
        ExecutedMultiplicity::Tukey => prose.contains("tukey"),
        ExecutedMultiplicity::Dunnett => prose.contains("dunnett"),
        ExecutedMultiplicity::Sidak => prose.contains("sidak"),
        ExecutedMultiplicity::Bonferroni => prose.contains("bonferroni"),
        ExecutedMultiplicity::HolmBonferroni => prose.contains("holm"),
        ExecutedMultiplicity::HolmSidak => prose.contains("holm-sidak") || prose.contains("holm sidak"),
        ExecutedMultiplicity::Hochberg => prose.contains("hochberg"),
        ExecutedMultiplicity::Hommel => prose.contains("hommel"),
        ExecutedMultiplicity::GamesHowell => prose.contains("games-howell") || prose.contains("games howell"),
        ExecutedMultiplicity::DunnettT3 => prose.contains("dunnett's t3") || prose.contains("dunnett t3"),
        ExecutedMultiplicity::TamhaneT2 => prose.contains("tamhane"),
        ExecutedMultiplicity::DunnBonferroni => prose.contains("dunn") || prose.contains("bonferroni"),
        ExecutedMultiplicity::NewmanKeuls => prose.contains("newman-keuls") || prose.contains("newman keuls"),
        ExecutedMultiplicity::Duncan => prose.contains("duncan"),
        ExecutedMultiplicity::Scheffe => prose.contains("scheffe"),
        ExecutedMultiplicity::BenjaminiHochbergFdr => prose.contains("benjamini-hochberg") || prose.contains("benjamini hochberg"),
        ExecutedMultiplicity::BenjaminiYekutieliFdr => prose.contains("benjamini-yekutieli") || prose.contains("benjamini yekutieli"),
        ExecutedMultiplicity::TwoStageBkyFdr => {
            prose.contains("bky") || prose.contains("benjamini-krieger-yekutieli") || prose.contains("benjamini, krieger")
        }
        ExecutedMultiplicity::LinearTrend => prose.contains("linear trend"),
    }
}

fn correction_compatible(executed: ExecutedMultiplicity, claimed: ExecutedMultiplicity) -> bool {
    if executed == claimed {
        return true;
    }
    match (executed, claimed) {
        // Dunn's rank-sum post-hoc uses Bonferroni adjustment by default, so naming either Dunn or Bonferroni is honest.
        (ExecutedMultiplicity::DunnBonferroni, ExecutedMultiplicity::Bonferroni)
        | (ExecutedMultiplicity::Bonferroni, ExecutedMultiplicity::DunnBonferroni) => true,
        // Kruskal-Wallis / Friedman Dunn's test paired with another pairwise adjustment (Holm/Sidak/BH/etc.) legitimately
        // says "Dunn's nonparametric ... pairwise z-tests with <Holm/Sidak/BH> adjustment".
        (
            ExecutedMultiplicity::Sidak
            | ExecutedMultiplicity::HolmBonferroni
            | ExecutedMultiplicity::HolmSidak
            | ExecutedMultiplicity::Hochberg
            | ExecutedMultiplicity::Hommel
            | ExecutedMultiplicity::BenjaminiHochbergFdr
            | ExecutedMultiplicity::BenjaminiYekutieliFdr
            | ExecutedMultiplicity::TwoStageBkyFdr
            | ExecutedMultiplicity::Unadjusted,
            ExecutedMultiplicity::DunnBonferroni,
        ) => true,
        _ => false,
    }
}

/// Extract all multiplicity procedures affirmatively claimed in normalized text, matching
/// compound names before component words and ignoring citations (e.g. `Dunn 1961`),
/// non-multiplicity uses (`Tukey bisquare`, `Tukey-McLaughlin`, `Fisher-Yates`), and negated clauses.
fn extract_named_corrections(norm: &str) -> Vec<ExecutedMultiplicity> {
    let mut found = Vec::new();
    for sentence in split_sentences(norm) {
        // Mask compound/non-multiplicity tokens inside a scratch buffer so component words don't double-fire.
        let mut s = sentence.to_owned();
        for non_mc in [
            "tukey bisquare",
            "tukey-mclaughlin",
            "tukey mclaughlin",
            "fisher-yates",
            "fisher scoring",
            "fisher-snedecor",
            "fisher's exact",
            "fisher exact",
            "dunn 1961",
            "dunn, 1961",
            "holm 1979",
            "holm, 1979",
        ] {
            s = s.replace(non_mc, " __masked__ ");
        }

        let ordered: &[(&[&str], ExecutedMultiplicity)] = &[
            (&["holm-sidak", "holm sidak"], ExecutedMultiplicity::HolmSidak),
            (&["holm-bonferroni", "holm bonferroni"], ExecutedMultiplicity::HolmBonferroni),
            (&["dunnett's t3", "dunnett t3"], ExecutedMultiplicity::DunnettT3),
            (&["games-howell", "games howell"], ExecutedMultiplicity::GamesHowell),
            (&["tamhane's t2", "tamhane t2", "tamhane"], ExecutedMultiplicity::TamhaneT2),
            (
                &["benjamini-krieger-yekutieli", "benjamini, krieger, & yekutieli", "benjamini, krieger", "two-stage bky"],
                ExecutedMultiplicity::TwoStageBkyFdr,
            ),
            (
                &["benjamini-yekutieli", "benjamini yekutieli", "benjamini & yekutieli", "benjamini and yekutieli"],
                ExecutedMultiplicity::BenjaminiYekutieliFdr,
            ),
            (
                &["benjamini-hochberg", "benjamini hochberg", "benjamini & hochberg", "benjamini and hochberg"],
                ExecutedMultiplicity::BenjaminiHochbergFdr,
            ),
            (&["newman-keuls", "newman keuls"], ExecutedMultiplicity::NewmanKeuls),
            (&["fisher's unprotected", "fisher's lsd", "fisher lsd", "least significant difference"], ExecutedMultiplicity::Unadjusted),
            (&["unadjusted dunn's", "unadjusted dunn", "uncorrected dunn"], ExecutedMultiplicity::Unadjusted),
            (&["dunn's nonparametric", "dunn's test", "dunn's rank", "dunn rank-sum", "dunn rank sum", "dunn"], ExecutedMultiplicity::DunnBonferroni),
            (&["tukey-kramer", "tukey kramer", "tukey's honestly", "tukey hsd", "tukey"], ExecutedMultiplicity::Tukey),
            (&["dunnett"], ExecutedMultiplicity::Dunnett),
            (&["scheffe"], ExecutedMultiplicity::Scheffe),
            (&["hochberg"], ExecutedMultiplicity::Hochberg),
            (&["hommel"], ExecutedMultiplicity::Hommel),
            (&["duncan"], ExecutedMultiplicity::Duncan),
            (&["bonferroni"], ExecutedMultiplicity::Bonferroni),
            (&["sidak"], ExecutedMultiplicity::Sidak),
            (&["holm"], ExecutedMultiplicity::HolmBonferroni),
            (&["bky"], ExecutedMultiplicity::TwoStageBkyFdr),
        ];

        for &(patterns, kind) in ordered {
            let mut matched = false;
            for &pat in patterns {
                if let Some(pos) = find_word(&s, pat) {
                    if !clause_is_negated(&s, pos) {
                        matched = true;
                    }
                    // Always mask matched pattern (even if negated, e.g. "fallback from Tukey" or "Holm-Bonferroni")
                    // so inner component words like "bonferroni" or "sidak" don't match again.
                    s = s.replace(pat, " __masked__ ");
                }
            }
            if matched && !found.contains(&kind) {
                found.push(kind);
            }
        }
    }
    found
}

fn check_prose_comparison_counts(sheet: &ResultSheet, mc_tabs: &[&ResultTab], prose: &str, violations: &mut Vec<CoherenceViolation>) {
    let valid_counts = collect_valid_comparison_counts(sheet, mc_tabs);
    if valid_counts.is_empty() {
        return;
    }

    // 1. Explicit `m = <N>` family size (excluding Multiple Imputation `m = <N> imputed datasets`).
    if !matches!(sheet.analysis.kind, AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { .. })) {
        for (pos, m_val) in parse_unsigned_after(prose, "m =") {
            let after = prose.get(pos..).unwrap_or("");
            if after.contains("imputed") || after.contains("imputation") {
                continue;
            }
            if !valid_counts.contains(&m_val) {
                violations.push(CoherenceViolation::new(
                    "comparison_count_mismatch",
                    format!(
                        "sheet `{}` methods report states `m = {m_val}` but executed comparison count(s) on sheet are {valid_counts:?}",
                        sheet.id.as_str()
                    ),
                ));
            }
        }
    }

    // 2. Explicit `<N> selected ... pair(s)` / `<N> preselected cell pair(s)` / `family of <N> columns`.
    for (prefix, suffix) in [("evaluated ", " selected"), ("across ", " selected"), ("evaluated ", " preselected"), ("family of ", " columns")] {
        for (pos, count) in parse_unsigned_after(prose, prefix) {
            let snippet = prose.get(pos..).unwrap_or("");
            let expected_phrase = format!("{prefix}{count}{suffix}");
            if snippet.starts_with(&expected_phrase) && !valid_counts.contains(&count) {
                violations.push(CoherenceViolation::new(
                    "comparison_count_mismatch",
                    format!(
                        "sheet `{}` methods report states `{expected_phrase}` but executed comparison count(s) on sheet are {valid_counts:?}",
                        sheet.id.as_str()
                    ),
                ));
            }
        }
    }
}

fn collect_valid_comparison_counts(sheet: &ResultSheet, mc_tabs: &[&ResultTab]) -> Vec<usize> {
    let mut counts = Vec::new();
    let mut push_unique = |n: usize| {
        if n > 0 && !counts.contains(&n) {
            counts.push(n);
        }
    };

    let mut total_mc_rows = 0_usize;
    for tab in mc_tabs {
        let rows = count_comparison_rows(tab);
        push_unique(rows);
        total_mc_rows = total_mc_rows.saturating_add(rows);
        // Also collect per-slice comparison counts disclosed in per-slice footnotes.
        for note in &tab.footnotes {
            let norm = normalize_text(note);
            if norm.contains("per slice") {
                for (_, n) in parse_unsigned_after(&norm, "(") {
                    push_unique(n);
                }
                for (_, n) in parse_unsigned_after(&norm, "up to ") {
                    push_unique(n);
                }
            }
        }
    }
    push_unique(total_mc_rows);
    push_unique(sheet.pairwise_comparisons.len());

    for key in ["contrast_family_size", "MultiplicityFamilySize", "TotalInputCount", "InputCount"] {
        for sc in &sheet.scalars {
            if sc.key == key && sc.value.is_finite() && sc.value >= 1.0 {
                push_unique(sc.value.round() as usize);
            }
        }
    }
    if let Some(tab_r) = sheet.tabs.iter().find(|t| t.id == "corr-matrix-r") {
        let n = tab_r.rows.len();
        push_unique(n * n.saturating_sub(1) / 2);
    }
    if matches!(sheet.analysis.kind, AnalysisKind::OneWayAnova(_) | AnalysisKind::TwoGroupComparison(_))
        && let Some(first_tab) = sheet.tabs.first()
        && first_tab.id.contains("one-sample")
    {
        push_unique(first_tab.column_headers.len());
    }
    counts
}
