//! Verbatim results summary tables and assumption/quality diagnostics sections.

use curvebook_doc::{
    AnalysisKind, ChecklistItem, ChecklistStatus, CiBound, DataSheet, PValueFormat, ProjectDocument, ResultCell, ResultSheet, ResultTab,
    ResultTabKind, ResultTabSeContext, SurvivalAnalysisSpec, format_significant_digits, format_with_decimal_places,
};

use super::{
    ReportBlock, TableBlock, TextRun, bold, bullet_kv, code, dataset_or_curve_label, effective_report_alpha, format_stat_value, math_pm, plain,
};

// ---------------------------------------------------------------------------
// Results & Diagnostics Sections (Verbatim Read-Out from ResultSheet)
// ---------------------------------------------------------------------------

/// Maximum number of scalar outputs rendered inline in a report.
const MAX_REPORT_SCALARS: usize = 64;
/// Maximum number of table columns rendered inline in a report.
const MAX_REPORT_COLUMNS: usize = 24;

pub(super) fn append_results_section(blocks: &mut Vec<ReportBlock>, doc: &ProjectDocument, res: &ResultSheet, source_ds: Option<&DataSheet>) {
    blocks.push(ReportBlock::Section(vec![plain("Stored Results Summary")]));

    if !res.scalars.is_empty() {
        let shown_scalars = res.scalars.len().min(MAX_REPORT_SCALARS);
        let mut scalar_bullets = Vec::with_capacity(shown_scalars + usize::from(res.scalars.len() > shown_scalars));
        for entry in res.scalars.iter().take(shown_scalars) {
            let ds_suffix = entry.data_set_index.map_or_else(String::new, |idx| format!(" [{}]", dataset_or_curve_label(res, source_ds, idx)));
            let units_suffix = entry.units.as_ref().map_or_else(String::new, |u| format!(" {u}"));
            scalar_bullets
                .push(bullet_kv(&format!("{}{ds_suffix}", entry.key), [plain(format!("{}{units_suffix}", format_stat_value(entry.value)))]));
        }
        if res.scalars.len() > shown_scalars {
            scalar_bullets.push(vec![plain(format!("Showing first {shown_scalars} of {} stored scalar outputs.", res.scalars.len()))]);
        }
        blocks.push(ReportBlock::Paragraph(vec![bold("Key scalar outputs:")]));
        blocks.push(ReportBlock::Bullets(scalar_bullets));
    }

    let p_star_ctx = PStarContext::for_sheet(doc, res);
    let sig_figs = res.analysis.kind.output_significant_digits();
    let is_imported = res.is_imported();
    for tab in &res.tabs {
        if let Some(tbl) = render_result_tab_block(tab, res.analysis.p_value_format, p_star_ctx, sig_figs, is_imported) {
            blocks.push(tbl);
        }
    }

    if !res.pairwise_comparisons.is_empty() {
        let sig_count = res.pairwise_comparisons.iter().filter(|p| p.significant).count();
        let total = res.pairwise_comparisons.len();
        blocks.push(ReportBlock::Paragraph(vec![plain(format!(
            "Pairwise comparison records: {sig_count} of {total} comparison(s) met the significance threshold."
        ))]));
    }
}

#[derive(Clone, Copy)]
struct PStarContext {
    default_alpha: f64,
    mult_threshold: Option<f64>,
    all_cells_use_threshold: bool,
    mc_raw_p_uses_threshold: bool,
}

impl PStarContext {
    fn for_sheet(doc: &ProjectDocument, res: &ResultSheet) -> Self {
        let default_alpha = match &res.analysis.kind {
            AnalysisKind::MultipleRowTTests(_) => res.analysis.confidence_level.alpha(),
            _ => effective_report_alpha(doc, res).1,
        };
        let mult_threshold = analysis_multiplicity_threshold(&res.analysis.kind, default_alpha);
        let all_cells_use_threshold = match &res.analysis.kind {
            AnalysisKind::PValueStack(_) => true,
            AnalysisKind::MultipleRowTTests(s) => s.multiplicity.method.is_unadjusted(),
            _ => false,
        };
        let mc_raw_p_uses_threshold = match &res.analysis.kind {
            AnalysisKind::OneWayAnova(s) => s.multiplicity.method.is_fdr(),
            AnalysisKind::Ancova(s) => s.multiplicity.method.is_fdr(),
            AnalysisKind::FactorialAnova(s) => s.multiplicity.method.is_fdr(),
            AnalysisKind::NestedComparison(s) => s.multiplicity.method.is_fdr(),
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => multiplicity.method.is_fdr(),
            _ => false,
        };
        Self { default_alpha, mult_threshold, all_cells_use_threshold, mc_raw_p_uses_threshold }
    }
}

fn analysis_multiplicity_threshold(kind: &AnalysisKind, default_alpha: f64) -> Option<f64> {
    match kind {
        AnalysisKind::MultipleRowTTests(s) => Some(s.multiplicity.threshold),
        AnalysisKind::TwoGroupComparison(s) if s.method.is_one_sample() => Some(s.multiplicity.effective_significance_alpha(default_alpha)),
        AnalysisKind::OneWayAnova(s) => Some(s.multiplicity.effective_significance_alpha(default_alpha)),
        AnalysisKind::Ancova(s) => Some(s.multiplicity.effective_significance_alpha(default_alpha)),
        AnalysisKind::FactorialAnova(s) => Some(s.multiplicity.effective_significance_alpha(default_alpha)),
        AnalysisKind::NestedComparison(s) => Some(s.multiplicity.effective_significance_alpha(default_alpha)),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) => {
            Some(multiplicity.effective_significance_alpha(default_alpha))
        }
        AnalysisKind::PValueStack(s) => Some(s.threshold),
        _ => None,
    }
}

fn cell_p_alpha(tab: &ResultTab, header: &str, row_label: &str, ctx: PStarContext) -> f64 {
    let Some(thresh) = ctx.mult_threshold.filter(|t| t.is_finite() && *t > 0.0 && *t < 1.0) else {
        return ctx.default_alpha;
    };
    if ctx.all_cells_use_threshold {
        return thresh;
    }
    let col_lower = header.to_ascii_lowercase();
    let row_lower = row_label.to_ascii_lowercase();
    let is_adjusted_col = (col_lower.contains("adjusted") && !col_lower.contains("unadjusted"))
        || col_lower.contains("bky decision")
        || col_lower.contains("fdr")
        || col_lower.contains("q value");
    if tab.kind == ResultTabKind::MultipleComparisons && (is_adjusted_col || (ctx.mc_raw_p_uses_threshold && col_lower == "raw p")) {
        return thresh;
    }
    let is_adjusted_row = (row_lower.contains("adjusted") && !row_lower.contains("unadjusted"))
        || row_lower.contains("bky decision")
        || row_lower.contains("fdr")
        || row_lower.contains("q value");
    if is_adjusted_row {
        return thresh;
    }
    ctx.default_alpha
}

fn render_result_tab_block(
    tab: &ResultTab,
    p_format: PValueFormat,
    ctx: PStarContext,
    sig_figs: Option<u8>,
    is_imported: bool,
) -> Option<ReportBlock> {
    if tab.rows.is_empty() {
        return None;
    }
    let is_coordinate_tab = matches!(
        tab.kind,
        ResultTabKind::Residuals
            | ResultTabKind::CurveCoordinates
            | ResultTabKind::NumberAtRisk
            | ResultTabKind::NormalQq
            | ResultTabKind::BaselineSurvival
            | ResultTabKind::LogMinusLog
    );
    let max_rows = if is_coordinate_tab { 12 } else { 30 };
    if is_coordinate_tab && tab.rows.len() > max_rows {
        return Some(ReportBlock::Paragraph(vec![
            bold(format!("{}:", tab.title)),
            plain(" "),
            plain(format!("{} row(s) across {} column(s) stored in result tab ", tab.rows.len(), tab.column_headers.len())),
            code(&tab.id),
            plain("."),
        ]));
    }

    let shown_cols = tab.column_headers.len().min(MAX_REPORT_COLUMNS);
    let mut headers = Vec::with_capacity(shown_cols + 1);
    headers.push(vec![plain("Measure / Row")]);
    for h in tab.column_headers.iter().take(shown_cols) {
        headers.push(vec![plain(h)]);
    }

    let shown = tab.rows.len().min(max_rows);
    let se_ctx = ResultTabSeContext::from_tab(tab);
    let mut rows = Vec::with_capacity(shown);
    let mut max_row_len = 0_usize;
    for (idx, row) in tab.rows.iter().take(shown).enumerate() {
        max_row_len = max_row_len.max(row.len());
        let label = tab.row_labels.get(idx).map_or_else(|| format!("Row {}", idx + 1), Clone::clone);
        let mut cells = Vec::with_capacity(shown_cols + 1);
        cells.push(vec![plain(&label)]);
        for c_idx in 0..shown_cols {
            let cell = row.get(c_idx).unwrap_or(&ResultCell::Empty);
            let header = tab.column_headers.get(c_idx).map_or("", String::as_str);
            let cell_alpha = cell_p_alpha(tab, header, &label, ctx);
            let se_decimals = se_ctx.decimals_for_cell(idx, c_idx);
            cells.push(format_result_cell(cell, p_format, cell_alpha, se_decimals, sig_figs, is_imported));
        }
        rows.push(cells);
    }

    let mut footnotes: Vec<Vec<TextRun>> = tab.footnotes.iter().map(|f| vec![plain(f)]).collect();
    if tab.rows.len() > shown {
        footnotes.push(vec![plain(format!("Showing first {shown} of {} stored rows.", tab.rows.len()))]);
    }
    if tab.column_headers.len() > shown_cols {
        footnotes.push(vec![plain(format!("Showing first {shown_cols} of {} stored columns.", tab.column_headers.len()))]);
    }
    if max_row_len > tab.column_headers.len() {
        footnotes.push(vec![plain(format!(
            "One or more rows contained up to {max_row_len} cells exceeding the {} declared column headers; trailing cells were omitted.",
            tab.column_headers.len()
        ))]);
    }

    Some(ReportBlock::Table(TableBlock { caption: vec![plain(&tab.title)], headers, rows, footnotes }))
}

fn format_result_cell(
    cell: &ResultCell,
    p_format: PValueFormat,
    alpha: f64,
    se_decimals: Option<usize>,
    sig_figs: Option<u8>,
    is_imported: bool,
) -> Vec<TextRun> {
    let fmt_num = |v: f64| match (sig_figs, se_decimals) {
        (Some(d), _) if v.is_finite() => format_significant_digits(v, d),
        (None, Some(d)) if v.is_finite() => format_with_decimal_places(v, d),
        _ => format_stat_value(v),
    };
    match cell {
        ResultCell::Empty => vec![plain("-")],
        ResultCell::Number { value, prefix, units } => {
            let pre = prefix.as_deref().unwrap_or("");
            let suf = units.as_deref().map_or_else(String::new, |u| format!(" {u}"));
            vec![plain(format!("{pre}{}{suf}", fmt_num(*value)))]
        }
        ResultCell::Integer(n) => vec![plain(n.to_string())],
        ResultCell::ConfidenceInterval { lower, upper } => {
            if matches!(lower, CiBound::Unavailable) && matches!(upper, CiBound::Unavailable) {
                return vec![plain("Unavailable")];
            }
            let lo = match lower {
                CiBound::Finite(v) => plain(fmt_num(*v)),
                CiBound::Open => math_pm("-inf", "-\\infty"),
                CiBound::Unavailable => plain("Unavailable"),
            };
            let hi = match upper {
                CiBound::Finite(v) => plain(fmt_num(*v)),
                CiBound::Open => math_pm("+inf", "+\\infty"),
                CiBound::Unavailable => plain("Unavailable"),
            };
            vec![plain("["), lo, plain(", "), hi, plain("]")]
        }
        ResultCell::PValue { raw, formatted, stars } => {
            let base = if !is_imported && raw.is_finite() && (0.0..=1.0).contains(raw) {
                p_format.format_p(*raw)
            } else if !formatted.trim().is_empty() {
                formatted.clone()
            } else if raw.is_finite() {
                p_format.format_p(*raw)
            } else {
                format_stat_value(*raw)
            };
            let trimmed_stars = stars.trim();
            if trimmed_stars.is_empty() {
                vec![plain(base)]
            } else if matches!(trimmed_stars, "ns" | "*" | "**" | "***" | "****") && raw.is_finite() && (0.0..=1.0).contains(raw) {
                let eff_stars = p_format.stars_at_alpha(*raw, alpha);
                vec![plain(format!("{base} ({eff_stars})"))]
            } else {
                vec![plain(format!("{base} ({stars})"))]
            }
        }
        ResultCell::Text(s) => vec![plain(s)],
        ResultCell::Boolean(b) => vec![plain(if *b { "Yes" } else { "No" })],
    }
}

pub(super) fn append_diagnostics_section(blocks: &mut Vec<ReportBlock>, res: &ResultSheet) {
    if res.checklist.is_empty() {
        return;
    }
    blocks.push(ReportBlock::Section(vec![plain("Assumption and Quality Diagnostics")]));
    let bullets: Vec<Vec<TextRun>> = res.checklist.iter().map(format_checklist_item).collect();
    blocks.push(ReportBlock::Bullets(bullets));
}

fn format_checklist_item(item: &ChecklistItem) -> Vec<TextRun> {
    let badge = match item.status {
        // Legacy `Pass` items on reopened sheets render as informational (`SP7.3`, decision 17).
        ChecklistStatus::Pass | ChecklistStatus::Info => "[INFO]",
        ChecklistStatus::Warn => "[WARN]",
        ChecklistStatus::Violated => "[VIOLATED]",
    };
    let mut runs = bullet_kv(&format!("{badge} {}", item.assumption), []);
    if let Some(metric) = &item.diagnostic_metric {
        runs.push(plain(format!("({metric}) ")));
    }
    runs.push(plain(&item.explanation));
    runs
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{CiBound, PValueFormat, ResultCell};

    use super::format_result_cell;
    use crate::TextRun;

    fn run_text(runs: Vec<TextRun>) -> String {
        runs.into_iter()
            .map(|r| match r {
                TextRun::Plain(s) | TextRun::Bold(s) | TextRun::Code(s) => s,
                TextRun::Math { plain, .. } => plain,
            })
            .collect()
    }

    #[test]
    fn format_result_cell_honors_sig_figs_se_decimals_and_live_p_format() {
        let num = ResultCell::Number { value: 12.3456, prefix: None, units: None };
        assert_eq!(run_text(format_result_cell(&num, PValueFormat::FourDecimal, 0.05, Some(2), Some(3), false)), "12.3");
        assert_eq!(run_text(format_result_cell(&num, PValueFormat::FourDecimal, 0.05, Some(2), None, false)), "12.35");

        let ci = ResultCell::ConfidenceInterval { lower: CiBound::Finite(1.2345), upper: CiBound::Finite(2.3456) };
        assert_eq!(run_text(format_result_cell(&ci, PValueFormat::FourDecimal, 0.05, Some(2), None, false)), "[1.23, 2.35]");
        assert_eq!(run_text(format_result_cell(&ci, PValueFormat::FourDecimal, 0.05, Some(2), Some(2), false)), "[1.2, 2.3]");

        // Computed sheet uses live p_value_format over stale stored `formatted` text.
        let p_tiny = ResultCell::PValue { raw: 5e-324, formatted: String::from("0.0000"), stars: String::new() };
        assert_eq!(run_text(format_result_cell(&p_tiny, PValueFormat::FourDecimal, 0.05, None, None, false)), "< 0.0001");
        assert_eq!(run_text(format_result_cell(&p_tiny, PValueFormat::Apa, 0.05, None, None, false)), "< .001");
        let sci = PValueFormat::new_custom(3, Some(1e-4));
        assert_eq!(run_text(format_result_cell(&p_tiny, sci, 0.05, None, None, false)), "4.941e-324");
        // Exact 0.0 never prints scientific 0 or "0.0000".
        let p_zero = ResultCell::PValue { raw: 0.0, formatted: String::new(), stars: String::new() };
        assert_eq!(run_text(format_result_cell(&p_zero, sci, 0.05, None, None, false)), "< 0.001");
        // Imported sheet retains its original stored `formatted` string.
        assert_eq!(run_text(format_result_cell(&p_tiny, PValueFormat::Apa, 0.05, None, None, true)), "0.0000");
    }
}
