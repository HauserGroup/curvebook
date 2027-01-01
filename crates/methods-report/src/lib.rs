//! Clean-room ICMJE/ARRIVE statistical methods and results report generator (`QOL-6`).
//!
//! Produces deterministic [`ReportFormat::PlainText`], [`ReportFormat::Markdown`], and
//! [`ReportFormat::Latex`] narratives directly from stored [`curvebook_doc::AnalysisSpec`], [`DataSheet`],
//! and [`ResultSheet`] records without mutating any stored numbers.
//!
//! Layer L3 OS-free reporting crate.
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]

mod accounting;
mod describe;
mod describe_groups;
mod describe_model_comparison;
mod describe_models;
mod describe_regression;
mod labels;
mod render;
mod results;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_survival;

use std::fmt::Write as _;

use curvebook_doc::{
    AnalysisKind, CURVEBOOK_CITATION, DataSheet, ErrorCode, FitMethod, PValueFormat, ProjectDocument, ResultSheet, ResultStatus, SheetId,
    StudyIntent, TableArchetype,
};
use curvebook_math::format_exact_float;

pub use describe::describe_power_analysis_spec;
pub(crate) use labels::{column_title_at, dataset_or_curve_label, format_stat_value, p_format_label, passing_bablok_column_title};

use accounting::{
    build_manuscript_sample_size_paragraph, effective_analyzed_column_indices, exclusion_audit_bullet, observation_accounting_bullet,
    paired_observations_bullet, resolve_exclusion_counts,
};
use describe::{describe_analysis_kind, resolve_effective_power_spec};
use describe_regression::describe_nonlinear_regression_manuscript;
use render::render_blocks;
use results::{append_diagnostics_section, append_results_section};

/// Serialization format for [`generate_methods_report`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReportFormat {
    PlainText,
    Markdown,
    Latex,
}

impl ReportFormat {
    /// Parse a format string case-insensitively (`"plain"`, `"plaintext"`, `"text"`,
    /// `"markdown"`, `"md"`, `"latex"`, `"tex"`).
    #[must_use]
    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "plain" | "plaintext" | "plain_text" | "plain-text" | "text" => Some(Self::PlainText),
            "markdown" | "md" => Some(Self::Markdown),
            "latex" | "tex" => Some(Self::Latex),
            _ => None,
        }
    }

    /// Canonical lowercase format identifier (`"plain"`, `"markdown"`, or `"latex"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PlainText => "plain",
            Self::Markdown => "markdown",
            Self::Latex => "latex",
        }
    }
}

/// Software version and optional concept DOI interpolated into generated methods prose (`R14.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SoftwareAttribution<'a> {
    pub version: &'a str,
    pub concept_doi: Option<&'a str>,
}

impl<'a> SoftwareAttribution<'a> {
    /// Construct an explicit software attribution (for deterministic fixtures or custom callers).
    #[must_use]
    pub const fn new(version: &'a str, concept_doi: Option<&'a str>) -> Self {
        Self { version, concept_doi }
    }

    /// Running build version (`CARGO_PKG_VERSION`) paired with [`CURVEBOOK_CITATION`]'s concept DOI.
    #[must_use]
    pub const fn running() -> Self {
        Self { version: env!("CARGO_PKG_VERSION"), concept_doi: CURVEBOOK_CITATION.concept_doi }
    }
}

/// Scope of the generated methods report (`R20.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ReportScope {
    /// Concise, publication-ready manuscript Methods prose interpolating the exact test/model,
    /// equation, weighting, multiplicity correction, sample sizes/exclusions, and CurveBook version.
    Methods,
    /// Complete four-section ARRIVE/ICMJE audit report (provenance, methods, stored results
    /// summary tables, and assumption/quality diagnostics).
    #[default]
    FullReport,
}

impl ReportScope {
    /// Parse a scope string case-insensitively (`"methods"`, `"manuscript"`, `"full"`, `"full_report"`).
    #[must_use]
    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "methods" | "manuscript" | "paragraph" | "methods_only" | "methods-only" => Some(Self::Methods),
            "full" | "full_report" | "full-report" | "audit" | "complete" => Some(Self::FullReport),
            _ => None,
        }
    }

    /// Canonical lowercase scope identifier (`"methods"` or `"full"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Methods => "methods",
            Self::FullReport => "full",
        }
    }
}

/// Errors returned when generating a methods report for a result sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MethodsReportError {
    /// Provided result sheet identifier was empty or whitespace-only.
    EmptyResultId,
    /// Result sheet identifier did not match any [`ResultSheet`] in the document.
    ResultSheetNotFound(SheetId),
}

impl MethodsReportError {
    /// Structured [`ErrorCode`] corresponding to this error.
    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::EmptyResultId => ErrorCode::BadInput,
            Self::ResultSheetNotFound(_) => ErrorCode::NotFound,
        }
    }
}

impl std::fmt::Display for MethodsReportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyResultId => f.write_str("result sheet identifier must not be empty"),
            Self::ResultSheetNotFound(id) => write!(f, "result sheet `{id}` not found"),
        }
    }
}

impl std::error::Error for MethodsReportError {}

/// Generate a deterministic, clean-room ICMJE/ARRIVE statistical methods and summary report
/// (full four-section audit scope) for `result_sheet_id` inside `doc` in the requested [`ReportFormat`].
///
/// # Errors
/// Returns [`MethodsReportError`] if `result_sheet_id` is empty or does not match a [`ResultSheet`] in `doc`.
pub fn generate_methods_report(doc: &ProjectDocument, result_sheet_id: &SheetId, format: ReportFormat) -> Result<String, MethodsReportError> {
    generate_methods_report_with_scope(doc, result_sheet_id, format, ReportScope::FullReport)
}

/// Generate a deterministic, clean-room statistical methods report for `result_sheet_id` inside
/// `doc` in the requested [`ReportFormat`] and [`ReportScope`] (`R20.7`) using
/// [`SoftwareAttribution::running`].
///
/// # Errors
/// Returns [`MethodsReportError`] if `result_sheet_id` is empty or does not match a [`ResultSheet`] in `doc`.
pub fn generate_methods_report_with_scope(
    doc: &ProjectDocument,
    result_sheet_id: &SheetId,
    format: ReportFormat,
    scope: ReportScope,
) -> Result<String, MethodsReportError> {
    generate_methods_report_for_software(doc, result_sheet_id, format, scope, SoftwareAttribution::running())
}

/// Build the structured [`ReportBlock`] AST for `result_sheet_id` inside `doc` using an explicit
/// [`SoftwareAttribution`], shared across PlainText, Markdown, LaTeX, and Word (`.docx`) exporters.
///
/// # Errors
/// Returns [`MethodsReportError`] if `result_sheet_id` is empty or does not match a [`ResultSheet`] in `doc`.
pub fn build_methods_report_blocks(
    doc: &ProjectDocument,
    result_sheet_id: &SheetId,
    scope: ReportScope,
    software: SoftwareAttribution<'_>,
) -> Result<Vec<ReportBlock>, MethodsReportError> {
    if result_sheet_id.as_str().trim().is_empty() {
        return Err(MethodsReportError::EmptyResultId);
    }
    let res = doc.result_sheet(result_sheet_id).ok_or_else(|| MethodsReportError::ResultSheetNotFound(result_sheet_id.clone()))?;
    let source_ds = res.analysis.source_sheet_id.as_ref().and_then(|sid| doc.resolve_source_data_sheet(sid));
    let blocks = match scope {
        ReportScope::Methods => build_manuscript_methods_blocks(doc, res, source_ds, software),
        ReportScope::FullReport => build_report_blocks(doc, res, source_ds, software),
    };
    Ok(blocks)
}

/// Optional figure-specific display reconciliation attached when a caller requests a report
/// scoped to one figure revision (`R38.5`). Analysis-only report entry points remain strictly
/// scene-independent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FigureDisplayContext {
    /// Graph sheet ID whose scene supplied the display accounting.
    pub graph_sheet_id: SheetId,
    /// Display title of the figure.
    pub graph_title: String,
    /// Factual figure-display clauses resolved from the same revision as the compiled scene.
    pub clauses: Vec<String>,
}

impl FigureDisplayContext {
    /// Build a [`FigureDisplayContext`] from locale-free [`curvebook_chart::FigureCaptionFacts`].
    ///
    /// Returns `None` if no non-empty display clauses are present beyond the figure title.
    #[must_use]
    pub fn from_caption_facts(facts: &curvebook_chart::FigureCaptionFacts) -> Option<Self> {
        let clauses: Vec<String> = facts
            .clauses
            .iter()
            .filter(|clause| !matches!(clause, curvebook_chart::CaptionClause::FigureTitle { .. }))
            .map(curvebook_chart::render_clause_english)
            .map(|text| text.trim().to_owned())
            .filter(|text| !text.is_empty())
            .collect();
        if clauses.is_empty() {
            return None;
        }
        Some(Self { graph_sheet_id: facts.graph_sheet_id.clone(), graph_title: facts.graph_title.clone(), clauses })
    }
}

/// Generate a deterministic, clean-room statistical methods report for `result_sheet_id` inside
/// `doc`, optionally appending figure-specific display reconciliation context (`R38.5`).
///
/// Passing `display: None` produces output byte-identical to [`generate_methods_report_with_scope`],
/// keeping analysis-only reports strictly scene-independent.
///
/// # Errors
/// Returns [`MethodsReportError`] if `result_sheet_id` is empty or does not match a [`ResultSheet`] in `doc`.
pub fn generate_methods_report_with_figure_display(
    doc: &ProjectDocument,
    result_sheet_id: &SheetId,
    format: ReportFormat,
    scope: ReportScope,
    display: Option<&FigureDisplayContext>,
) -> Result<String, MethodsReportError> {
    let mut blocks = build_methods_report_blocks(doc, result_sheet_id, scope, SoftwareAttribution::running())?;
    if let Some(ctx) = display
        && !ctx.clauses.is_empty()
    {
        match scope {
            ReportScope::Methods => {
                blocks.push(ReportBlock::Paragraph(vec![
                    plain(format!("Figure display context (figure \"{}\"): ", ctx.graph_title)),
                    plain(ctx.clauses.join(" ")),
                ]));
            }
            ReportScope::FullReport => {
                blocks.push(ReportBlock::Section(vec![plain(format!("Figure Display Context ({})", ctx.graph_title))]));
                let bullets = ctx.clauses.iter().map(|c| vec![plain(c.clone())]).collect();
                blocks.push(ReportBlock::Bullets(bullets));
            }
        }
    }
    Ok(render_blocks(&blocks, format))
}

/// Generate a deterministic, clean-room statistical methods report for `result_sheet_id` inside
/// `doc` using an explicit [`SoftwareAttribution`] (`R14.7`), keeping formatting independent of
/// compile-time package versions when callers supply a fixed version.
///
/// # Errors
/// Returns [`MethodsReportError`] if `result_sheet_id` is empty or does not match a [`ResultSheet`] in `doc`.
pub fn generate_methods_report_for_software(
    doc: &ProjectDocument,
    result_sheet_id: &SheetId,
    format: ReportFormat,
    scope: ReportScope,
    software: SoftwareAttribution<'_>,
) -> Result<String, MethodsReportError> {
    let blocks = build_methods_report_blocks(doc, result_sheet_id, scope, software)?;
    Ok(render_blocks(&blocks, format))
}

// ---------------------------------------------------------------------------
// Intermediate Report AST (single prose source across all 3 output formats)
// ---------------------------------------------------------------------------

/// Inline styled text span within a structured methods report block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TextRun {
    Plain(String),
    Bold(String),
    Code(String),
    Math { plain: String, markdown: String, latex: String },
}

/// Structured table block within a methods report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableBlock {
    pub caption: Vec<TextRun>,
    pub headers: Vec<Vec<TextRun>>,
    pub rows: Vec<Vec<Vec<TextRun>>>,
    pub footnotes: Vec<Vec<TextRun>>,
}

/// Structured top-level block within a methods report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportBlock {
    Title(Vec<TextRun>),
    Section(Vec<TextRun>),
    Paragraph(Vec<TextRun>),
    Bullets(Vec<Vec<TextRun>>),
    Table(TableBlock),
}

pub(crate) fn plain(s: impl Into<String>) -> TextRun {
    TextRun::Plain(s.into())
}

pub(crate) fn bold(s: impl Into<String>) -> TextRun {
    TextRun::Bold(s.into())
}

pub(crate) fn code(s: impl Into<String>) -> TextRun {
    TextRun::Code(s.into())
}

pub(crate) fn math_pm(plain_md: impl Into<String>, tex_s: impl Into<String>) -> TextRun {
    let s = plain_md.into();
    TextRun::Math { plain: s.clone(), markdown: s, latex: tex_s.into() }
}

pub(crate) fn math_same(s: impl Into<String>) -> TextRun {
    let s = s.into();
    TextRun::Math { plain: s.clone(), markdown: s.clone(), latex: s }
}

pub(crate) fn pct_math(pct: &str) -> TextRun {
    math_pm(format!("{pct}%"), format!("{pct}\\%"))
}

pub(crate) fn para(runs: Vec<TextRun>) -> Vec<ReportBlock> {
    vec![ReportBlock::Paragraph(runs)]
}

pub(crate) fn plain_para(s: impl Into<String>) -> Vec<ReportBlock> {
    para(vec![plain(s)])
}

pub(crate) fn push_labeled_code(runs: &mut Vec<TextRun>, prefix: &str, value: impl Into<String>, suffix: &str) {
    runs.push(plain(prefix));
    runs.push(code(value));
    if !suffix.is_empty() {
        runs.push(plain(suffix));
    }
}

pub(crate) fn push_selected_pairs_clause(runs: &mut Vec<TextRun>, lead: String, pairs: &[(usize, usize)], mut label_at: impl FnMut(usize) -> String) {
    runs.push(plain(lead));
    for (idx, &(a, b)) in pairs.iter().enumerate() {
        if idx > 0 {
            runs.push(plain(", "));
        }
        runs.push(code(label_at(a)));
        runs.push(plain(" vs. "));
        runs.push(code(label_at(b)));
    }
    runs.push(plain("."));
}

pub(crate) fn fwer_math(thresh: &str) -> TextRun {
    math_pm(format!("familywise alpha = {thresh}"), format!("\\textrm{{familywise }}\\alpha = {thresh}"))
}

pub(crate) fn fdr_math(thresh: &str) -> TextRun {
    math_same(format!("Q = {thresh}"))
}

pub(crate) fn multiplicity_adjustment_clause(lead: impl Into<String>, is_fdr: bool, thresh: &str, suffix: impl Into<String>) -> [TextRun; 3] {
    [plain(lead), if is_fdr { fdr_math(thresh) } else { fwer_math(thresh) }, plain(suffix)]
}

pub(crate) fn bullet_kv<I>(label: &str, value: I) -> Vec<TextRun>
where
    I: IntoIterator<Item = TextRun>,
{
    let mut runs = vec![bold(format!("{label}:")), plain(" ")];
    runs.extend(value);
    runs
}

pub(crate) fn push_code_list<I>(runs: &mut Vec<TextRun>, items: I)
where
    I: IntoIterator<Item = String>,
{
    for (idx, item) in items.into_iter().enumerate() {
        if idx > 0 {
            runs.push(plain(", "));
        }
        runs.push(code(item));
    }
}

// ---------------------------------------------------------------------------
// Report Assembly
// ---------------------------------------------------------------------------

fn is_imported_snapshot_sheet(res: &ResultSheet) -> bool {
    matches!(res.analysis.kind, AnalysisKind::ImportedSnapshot(_))
        || (res.is_imported() && matches!(res.provenance, curvebook_doc::ResultProvenance::Imported { .. }))
}

fn build_manuscript_methods_blocks(
    doc: &ProjectDocument,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
    software: SoftwareAttribution<'_>,
) -> Vec<ReportBlock> {
    let mut blocks = Vec::new();
    let spec = &res.analysis;
    let software_tag = CURVEBOOK_CITATION.methods_software_tag_with_doi(software.version, software.concept_doi);

    if let ResultStatus::Failed { code: err_code, message } = &res.status {
        let proc_title = spec.kind.derive_auto_title();
        blocks.push(ReportBlock::Paragraph(vec![plain(format!(
            "Analysis failed in {software_tag} ({err_code}: {message}); {proc_title} did not produce computed results."
        ))]));
        if let Some(sample_block) = build_manuscript_sample_size_paragraph(doc, res, source_ds) {
            blocks.push(sample_block);
        }
        return blocks;
    }

    if is_imported_snapshot_sheet(res) {
        let (source_format, original_kind, _reason) = imported_snapshot_metadata(res);
        let label = if original_kind.trim().is_empty() { res.title() } else { original_kind };
        let origin_phrase = if source_format.eq_ignore_ascii_case("external") {
            String::from("an external file")
        } else {
            format!("an external {source_format} file")
        };
        let staleness = if matches!(res.status, ResultStatus::ImportedStale) {
            " Snapshot is stale because upstream source data was edited or removed after import."
        } else {
            ""
        };
        blocks.push(ReportBlock::Paragraph(vec![plain(format!(
            "Results ({label}) were imported from {origin_phrase} as a preserved snapshot and were not computed by CurveBook.{staleness}"
        ))]));
        return blocks;
    }

    let (eff_conf_pct, eff_alpha) = effective_report_alpha(doc, res);
    let conf_pct = format_exact_float(eff_conf_pct);

    let mut lead_runs = build_analysis_lead_runs(spec, &software_tag, &conf_pct, eff_alpha, false);
    match res.status {
        ResultStatus::Dirty => {
            lead_runs.push(plain(" Result status is pending recalculation (Dirty)."));
        }
        ResultStatus::FrozenStale => {
            lead_runs.push(plain(" Result is a frozen snapshot and may be stale because upstream data changed while frozen."));
        }
        _ => {}
    }
    blocks.push(ReportBlock::Paragraph(lead_runs));

    let mut method_blocks = match &spec.kind {
        AnalysisKind::NonlinearRegression(nl) => describe_nonlinear_regression_manuscript(doc, nl, res, source_ds),
        _ => describe_analysis_kind(doc, spec, res, source_ds),
    };
    blocks.append(&mut method_blocks);

    if let Some(norm_block) = build_upstream_normalisation_paragraph(doc, res) {
        blocks.push(norm_block);
    }
    if let Some(sample_block) = build_manuscript_sample_size_paragraph(doc, res, source_ds) {
        blocks.push(sample_block);
    }
    if let Some(cld_block) = build_cld_explanation_paragraph(doc, res) {
        blocks.push(cld_block);
    }
    if let Some(disp_block) = build_figure_dispersion_paragraph(doc, res) {
        blocks.push(disp_block);
    }
    blocks.push(build_manuscript_study_fields_paragraph(spec));
    if let Some(custom_block) = build_custom_bracket_provenance_paragraph(doc, res) {
        blocks.push(custom_block);
    }

    blocks
}

fn build_report_blocks(
    doc: &ProjectDocument,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
    software: SoftwareAttribution<'_>,
) -> Vec<ReportBlock> {
    let mut blocks = Vec::new();
    blocks.push(ReportBlock::Title(vec![plain(format!("Statistical Methods and Results Report: {}", res.title()))]));

    append_study_context_section(&mut blocks, doc, res, source_ds);
    append_methods_section(&mut blocks, doc, res, source_ds, software);
    append_results_section(&mut blocks, doc, res, source_ds);
    append_diagnostics_section(&mut blocks, res);

    blocks
}

fn append_study_context_section(blocks: &mut Vec<ReportBlock>, doc: &ProjectDocument, res: &ResultSheet, source_ds: Option<&DataSheet>) {
    blocks.push(ReportBlock::Section(vec![plain("Study Context and Data Provenance (ARRIVE / ICMJE)")]));

    let mut bullets = vec![
        bullet_kv("Project", [plain(&doc.title)]),
        bullet_kv("Analysis sheet", [plain(res.title()), plain(" ("), code(res.id.as_str()), plain(")")]),
        bullet_kv("Procedure", [plain(res.analysis.kind.derive_auto_title())]),
        bullet_kv("Experimental unit", [plain(optional_study_label(res.analysis.experimental_unit.as_deref(), "Unspecified"))]),
        bullet_kv("Target estimand", [plain(optional_study_label(res.analysis.target_estimand.as_deref(), "Unspecified"))]),
        bullet_kv("Study intent", [plain(res.analysis.study_intent.map_or("Unspecified", study_intent_declaration_text))]),
        bullet_kv("Recalculation status", [status_run(&res.status)]),
    ];

    if let Some(ds) = source_ds {
        let arch_label = ds.kind().label();
        let rows = ds.archetype.row_count();
        let cols = ds.archetype.column_count();
        let mut src_line = bullet_kv(
            "Source table",
            [plain(&ds.title), plain(" ("), code(ds.id.as_str()), plain(format!("; {arch_label}, {rows} rows x {cols} columns"))],
        );
        if ds.frozen {
            src_line.push(plain("; frozen snapshot"));
        }
        src_line.push(plain(")"));
        bullets.push(src_line);

        let is_mv_nl_curves = matches!(&ds.archetype, TableArchetype::MultipleVariables(_))
            && matches!(&res.analysis.kind, AnalysisKind::NonlinearRegression(nl) if curvebook_doc::nl_selected_data_sets_are_curves(nl))
            && !res.analysis.selected_data_sets.is_empty();
        if is_mv_nl_curves {
            let curve_labels: Vec<String> = res.analysis.selected_data_sets.iter().map(|&idx| dataset_or_curve_label(res, Some(ds), idx)).collect();
            bullets.push(bullet_kv("Selected curves analyzed", [plain(curve_labels.join(", "))]));
        } else {
            let xy_mv_x_zero = matches!(&ds.archetype, TableArchetype::Xy(_)) && matches!(&res.analysis.kind, AnalysisKind::Multivariate(_));
            let effective_cols = effective_analyzed_column_indices(ds, &res.analysis);
            let selected_labels: Vec<String> = effective_cols
                .iter()
                .map(|&idx| if xy_mv_x_zero { passing_bablok_column_title(Some(ds), idx) } else { column_title_at(Some(ds), idx) })
                .collect();
            if !selected_labels.is_empty() {
                let total_cols = match &ds.archetype {
                    TableArchetype::Xy(xy) if xy_mv_x_zero => 1 + xy.data_sets.len(),
                    _ => ds.archetype.column_count(),
                };
                let scope = if res.analysis.selected_data_sets.is_empty() && effective_cols.len() == total_cols {
                    "All columns analyzed"
                } else {
                    "Selected columns analyzed"
                };
                bullets.push(bullet_kv(scope, [plain(selected_labels.join(", "))]));
            }
        }

        let (excluded_count, documented_count) = resolve_exclusion_counts(ds, res);
        bullets.push(exclusion_audit_bullet(ds, res, excluded_count, documented_count));
    } else if let Some(src_id) = &res.analysis.source_sheet_id {
        bullets.push(bullet_kv("Source table ID", [code(src_id.as_str())]));
    } else {
        bullets.push(bullet_kv("Source table", [plain("None (unlinked imported snapshot)")]));
    }
    if let Some(norm_prose) = describe_upstream_normalisation_provenance(doc, res) {
        bullets.push(bullet_kv("Normalisation provenance", [plain(norm_prose)]));
    }
    if let Some(accounting) = res.paired_observation_accounting() {
        bullets.push(paired_observations_bullet(&accounting));
    } else if let Some(accounting) = res.observation_accounting() {
        bullets.push(observation_accounting_bullet(accounting));
    }
    let custom_brackets = collect_custom_bracket_labels_for_result(doc, res);
    if !custom_brackets.is_empty() {
        let items: Vec<String> = custom_brackets.iter().map(|(graph_title, label)| format!("\"{label}\" on figure \"{graph_title}\"")).collect();
        bullets.push(bullet_kv("Custom bracket labels (user-typed text, not live result output)", [plain(items.join("; "))]));
    }

    blocks.push(ReportBlock::Bullets(bullets));
}

fn build_upstream_normalisation_paragraph(doc: &ProjectDocument, res: &ResultSheet) -> Option<ReportBlock> {
    describe_upstream_normalisation_provenance(doc, res).map(|prose| ReportBlock::Paragraph(vec![plain(prose)]))
}

/// Describe every normalising step between the entered data and `res`, nearest the data first.
///
/// The control note appears when any step divides by a control, matching the engine's own walk for
/// the one-sample note (`CB-2008`).
fn describe_upstream_normalisation_provenance(doc: &ProjectDocument, res: &ResultSheet) -> Option<String> {
    use std::collections::HashSet;

    use curvebook_doc::TwoGroupMethod;

    let mut steps: Vec<(String, String)> = Vec::new();
    let mut control_reference: Option<&'static str> = None;
    let mut visited: HashSet<&SheetId> = HashSet::new();
    let mut cursor = res.analysis.source_sheet_id.as_ref();
    while let Some(sid) = cursor {
        if !visited.insert(sid) {
            break;
        }
        let Some(up) = doc.result_sheet(sid) else {
            break;
        };
        if let Some((description, control)) = describe_normalising_step(doc, up) {
            let origin = up.analysis.source_sheet_id.as_ref().and_then(|osid| doc.resolve_source_data_sheet(osid));
            steps.push((origin.map_or_else(|| String::from("upstream table"), |d| format!("'{}'", d.title)), description));
            control_reference = control_reference.or(control);
        }
        cursor = up.analysis.source_sheet_id.as_ref();
    }

    steps.reverse();
    let (origin_label, _) = steps.first()?;
    let descriptions = steps.iter().map(|(_, description)| description.as_str()).collect::<Vec<_>>().join("), then (");
    let is_one_sample = matches!(
        &res.analysis.kind,
        AnalysisKind::TwoGroupComparison(s)
            if matches!(
                s.method,
                TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleWilcoxon { .. } | TwoGroupMethod::OneSampleRatioT { .. }
            )
    );
    let control_note = match control_reference {
        Some(_) if is_one_sample => String::from(
            " The control's own variation is not included in this one-sample test; comparing directly with the control group would include it.",
        ),
        Some(reference) => {
            format!(
                " Because values were divided by a sample-estimated {reference}, control-group variation is not preserved on the normalised scale."
            )
        }
        None => String::new(),
    };
    Some(format!("Input values were normalised from {origin_label} ({descriptions}).{control_note}"))
}

/// Describe one upstream result sheet when it divides by a reference, with the kind of control
/// reference it used, if any.
fn describe_normalising_step(doc: &ProjectDocument, up: &ResultSheet) -> Option<(String, Option<&'static str>)> {
    use curvebook_doc::{BaselineKind, BaselineOperation, NormalizeAnchor, TransformAnalysisSpec};

    let origin_ds = up.analysis.source_sheet_id.as_ref().and_then(|osid| doc.resolve_source_data_sheet(osid));
    match &up.analysis.kind {
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, output_percent, .. }) => {
            let is_control = matches!(zero_anchor, NormalizeAnchor::ControlColumnMean { .. })
                || matches!(hundred_anchor, NormalizeAnchor::ControlColumnMean { .. });
            Some((
                describe::describe_normalize_division(zero_anchor, hundred_anchor, *output_percent, origin_ds),
                is_control.then_some("control reference"),
            ))
        }
        AnalysisKind::Transform(TransformAnalysisSpec::RemoveBaseline { baseline_columns, operation, baseline_kind, .. }) => {
            let src = describe::describe_baseline_source(baseline_columns, baseline_kind.as_ref(), origin_ds);
            let description = match operation {
                BaselineOperation::Ratio => format!("each value was divided by {src}"),
                BaselineOperation::PercentChange => format!("100 * (Y - baseline) / baseline relative to {src}"),
                BaselineOperation::FractionalChange => format!("(Y - baseline) / baseline relative to {src}"),
                _ => return None,
            };
            let is_control = match baseline_kind {
                None => !baseline_columns.is_empty(),
                Some(BaselineKind::ColumnsRowWise(_) | BaselineKind::ColumnsMean(_) | BaselineKind::PairedEveryOtherColumn) => true,
                Some(
                    BaselineKind::Constant(_)
                    | BaselineKind::RowRangeMean { .. }
                    | BaselineKind::FirstAndLastLinear { .. }
                    | BaselineKind::OlsLinearWithX { .. },
                ) => false,
            };
            Some((description, is_control.then_some("control baseline")))
        }
        _ => None,
    }
}

fn collect_custom_bracket_labels_for_result(doc: &ProjectDocument, res: &ResultSheet) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for gs in &doc.graph_sheets {
        let shares_source = res.analysis.source_sheet_id.as_ref().is_some_and(|sid| gs.spec.primary_source_sheet_id == *sid);
        for cmp in &gs.spec.comparisons {
            if let curvebook_doc::BracketLabelMode::Custom(raw) = &cmp.label_mode
                && (cmp.result_sheet_id == res.id || shares_source)
            {
                let entry = (gs.title.clone(), raw.clone());
                if !out.contains(&entry) {
                    out.push(entry);
                }
            }
        }
    }
    out
}

fn collect_cld_figures_for_result(doc: &ProjectDocument, res: &ResultSheet) -> Vec<(String, Option<f64>)> {
    if matches!(res.status, ResultStatus::Failed { .. }) {
        return Vec::new();
    }
    const CLD_SKIP_WARNING_CODES: &[&str] = &[
        "missing_cld_result",
        "failed_cld_result",
        "mismatched_cld_source",
        "incompatible_cld_result",
        "stacked_cld_guarded",
        "overlapping_cld_x_guarded",
    ];
    let mut out = Vec::new();
    for gs in &doc.graph_sheets {
        if !matches!(
            gs.spec.pairwise_display_mode,
            curvebook_doc::PairwiseDisplayMode::CompactLetterDisplayOnly | curvebook_doc::PairwiseDisplayMode::BracketsAndCompactLetterDisplay
        ) {
            continue;
        }
        let Some(cld) = &gs.spec.compact_letter_display else {
            continue;
        };
        if cld.result_sheet_id != res.id {
            continue;
        }
        if !matches!(gs.spec.kind, curvebook_doc::GraphKind::Column | curvebook_doc::GraphKind::Grouped | curvebook_doc::GraphKind::MultipleVariables)
        {
            continue;
        }
        if res.analysis.source_sheet_id.as_ref().is_some_and(|sid| gs.spec.primary_source_sheet_id != *sid) {
            continue;
        }
        let Ok(scene) = curvebook_chart::compile_graph(gs, doc) else {
            continue;
        };
        if scene.warnings.iter().any(|w| CLD_SKIP_WARNING_CODES.contains(&w.code.as_str())) {
            continue;
        }
        let drew_cld = scene
            .primitives
            .iter()
            .any(|p| matches!(p, curvebook_chart::ScenePrimitive::Text(t) if t.rich.plain_text().contains("sharing at least one letter")));
        if drew_cld {
            out.push((gs.title.clone(), cld.alpha_override));
        }
    }
    out
}

fn build_cld_explanation_paragraph(doc: &ProjectDocument, res: &ResultSheet) -> Option<ReportBlock> {
    let cld_figures = collect_cld_figures_for_result(doc, res);
    if cld_figures.is_empty() {
        return None;
    }
    // Group figures that share the same effective (test_name, threshold, is_fdr) metadata.
    let mut runs = Vec::new();
    let mut grouped: Vec<(curvebook_stats::cld::CldCaptionMeta, Vec<String>)> = Vec::new();
    for (title, alpha_override) in cld_figures {
        let meta = curvebook_stats::cld::describe_cld_source(res, alpha_override);
        if let Some((_, titles)) = grouped.iter_mut().find(|(m, _)| *m == meta) {
            if !titles.contains(&title) {
                titles.push(title);
            }
        } else {
            grouped.push((meta, vec![title]));
        }
    }
    for (idx, (meta, titles)) in grouped.into_iter().enumerate() {
        if idx > 0 {
            runs.push(plain(" "));
        }
        let fig_list: Vec<String> = titles.iter().map(|t| format!("\"{t}\"")).collect();
        let fig_noun = if fig_list.len() == 1 { "figure" } else { "figures" };
        let subject_lower = meta.subject.to_ascii_lowercase();
        let cutoff = format_exact_float(meta.threshold);
        let threshold_run =
            if meta.is_fdr { math_same(format!("Q = {cutoff}")) } else { math_pm(format!("\u{03b1} = {cutoff}"), format!("\\alpha = {cutoff}")) };
        runs.push(plain(format!(
            "Compact letter display ({fig_noun} {}): {subject_lower} sharing at least one letter are not significantly different ({}, ",
            fig_list.join(", "),
            meta.test_name,
        )));
        runs.push(threshold_run);
        runs.push(plain("); differing letter sets that still share a letter do not indicate a difference, and sharing a letter does not prove equality (Piepho 2018)."));
    }
    Some(ReportBlock::Paragraph(runs))
}

/// Format an `SPD19`/`VPD9` comparison-family disclosure statement for reports and captions,
/// keeping displayed, planned, and estimable counts distinct without inferring family size from
/// visible marks (`R38.13`, `FIG-A8`).
#[must_use]
pub fn describe_comparison_subset(shown: usize, planned: Option<usize>, estimable: Option<usize>, selection_rule: Option<&str>) -> String {
    let base = match (planned, estimable) {
        (Some(p), Some(e)) if e < p => format!("{shown} of {p} planned comparisons shown ({e} estimable)"),
        (Some(p), _) if shown == 0 => format!("0 of {p} planned comparisons shown"),
        (Some(p), _) => format!("{shown} of {p} comparisons shown"),
        (None, _) => format!("{shown} comparisons shown (planned family size unknown)"),
    };
    match selection_rule.map(str::trim).filter(|s| !s.is_empty()) {
        Some(rule) => format!("{base}; selection rule: {rule}"),
        None => base,
    }
}

fn build_figure_dispersion_paragraph(doc: &ProjectDocument, res: &ResultSheet) -> Option<ReportBlock> {
    type DispersionKey = (Vec<&'static str>, Vec<&'static str>, String, Option<String>);
    let mut grouped: Vec<(DispersionKey, Vec<String>)> = Vec::new();
    for gs in &doc.graph_sheets {
        let linked = res
            .analysis
            .source_sheet_id
            .as_ref()
            .is_some_and(|sid| gs.spec.primary_source_sheet_id == *sid || gs.spec.series.iter().any(|s| s.source_sheet_id == *sid))
            || gs.spec.primary_source_sheet_id == res.id
            || gs.spec.series.iter().any(|s| s.source_sheet_id == res.id);
        if !linked {
            continue;
        }
        let (mut error_bars, whiskers) = curvebook_chart::scales::collect_graph_dispersion_labels(&gs.spec, doc);
        if !error_bars.is_empty()
            && gs.spec.kind != curvebook_doc::GraphKind::Survival
            && let Ok(scene) = curvebook_chart::compile_graph(gs, doc)
            && !scene.primitives.iter().any(|p| matches!(p, curvebook_chart::ScenePrimitive::PushGroup { id } if id == "error-bars"))
        {
            error_bars.clear();
        }
        if error_bars.is_empty() && whiskers.is_empty() {
            continue;
        }
        let note = curvebook_chart::scales::small_n_omission_note(&gs.spec, doc, &error_bars);
        let per_series = curvebook_chart::scales::format_per_series_dispersion_detail(&gs.spec, doc);
        let key = (error_bars, whiskers, note, per_series);
        let title = if gs.title.trim().is_empty() { gs.id.as_str().to_owned() } else { gs.title.clone() };
        if let Some((_, titles)) = grouped.iter_mut().find(|(k, _)| *k == key) {
            if !titles.contains(&title) {
                titles.push(title);
            }
        } else {
            grouped.push((key, vec![title]));
        }
    }
    if grouped.is_empty() {
        return None;
    }
    let mut sentences = Vec::with_capacity(grouped.len());
    for ((error_bars, whiskers, note, per_series), titles) in grouped {
        let fig_list: Vec<String> = titles.iter().map(|t| format!("\"{t}\"")).collect();
        let fig_noun = if fig_list.len() == 1 { "figure" } else { "figures" };
        let desc = if let Some(series_detail) = per_series {
            format!("dispersion by series: {series_detail}{note}")
        } else {
            match (error_bars.is_empty(), whiskers.is_empty()) {
                (false, true) => format!("error bars represent {}{note}", error_bars.join(", ")),
                (true, false) => format!("box-plot whiskers represent {}", whiskers.join(", ")),
                (false, false) => {
                    format!("error bars represent {}{note}; box-plot whiskers represent {}", error_bars.join(", "), whiskers.join(", "))
                }
                (true, true) => continue,
            }
        };
        sentences.push(format!("Figure dispersion ({fig_noun} {}): {desc}.", fig_list.join(", ")));
    }
    if sentences.is_empty() {
        return None;
    }
    Some(ReportBlock::Paragraph(vec![plain(sentences.join(" "))]))
}

fn build_custom_bracket_provenance_paragraph(doc: &ProjectDocument, res: &ResultSheet) -> Option<ReportBlock> {
    let custom_brackets = collect_custom_bracket_labels_for_result(doc, res);
    if custom_brackets.is_empty() {
        return None;
    }
    let items: Vec<String> = custom_brackets.iter().map(|(graph_title, label)| format!("\"{label}\" (figure \"{graph_title}\")")).collect();
    Some(ReportBlock::Paragraph(vec![plain(format!(
        "Custom significance bracket label(s) are user-typed text rather than live statistical result output: {}.",
        items.join("; ")
    ))]))
}

fn optional_study_label<'a>(raw: Option<&'a str>, fallback: &'a str) -> &'a str {
    raw.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(fallback)
}

const fn study_intent_declaration_text(intent: StudyIntent) -> &'static str {
    match intent {
        StudyIntent::PreSpecified => {
            "Pre-specified (scientist's declaration; CurveBook does not verify when analytical choices were made, and post-selection or exploratory labels remain unchanged)"
        }
        StudyIntent::Exploratory => {
            "Exploratory (scientist's declaration; numeric P values are exploratory, and CurveBook does not verify when analytical choices were made)"
        }
    }
}

fn build_manuscript_study_fields_paragraph(spec: &curvebook_doc::AnalysisSpec) -> ReportBlock {
    let unit = optional_study_label(spec.experimental_unit.as_deref(), "unspecified");
    let estimand = optional_study_label(spec.target_estimand.as_deref(), "unspecified");
    let mut text = format!("Experimental unit: {unit}; target estimand: {estimand}.");
    if let Some(intent) = spec.study_intent {
        let _ = write!(text, " Study intent: {}.", study_intent_declaration_text(intent));
    }
    ReportBlock::Paragraph(vec![plain(text)])
}

fn status_run(status: &ResultStatus) -> TextRun {
    match status {
        ResultStatus::UpToDate => plain("Up to date"),
        ResultStatus::Dirty => plain("Pending recalculation (Dirty)"),
        ResultStatus::Imported => plain("Imported snapshot (not computed by CurveBook)"),
        ResultStatus::ImportedStale => plain("Imported snapshot — stale (upstream data changed after import; not computed by CurveBook)"),
        ResultStatus::FrozenStale => plain("Frozen snapshot — upstream data changed while frozen"),
        ResultStatus::Failed { code: err_code, message } => plain(format!("Failed ({err_code}): {message}")),
    }
}

fn clean_percent_from_alpha(alpha: f64) -> f64 {
    if !alpha.is_finite() || alpha <= 0.0 || alpha >= 1.0 {
        return 95.0;
    }
    (((1.0 - alpha) * 100.0) * 1e9).round() / 1e9
}

pub(crate) fn clean_alpha_cutoff(v: f64) -> f64 {
    if !v.is_finite() {
        return v;
    }
    (v * 1e12).round() / 1e12
}

pub(crate) fn effective_report_alpha(doc: &ProjectDocument, res: &ResultSheet) -> (f64, f64) {
    if let AnalysisKind::PowerAnalysis(p_spec) = &res.analysis.kind {
        let eff = resolve_effective_power_spec(doc, res, p_spec);
        let alpha = clean_alpha_cutoff(eff.alpha);
        return (clean_percent_from_alpha(alpha), alpha);
    }
    if let AnalysisKind::PValueStack(p_spec) = &res.analysis.kind
        && p_spec.threshold.is_finite()
        && p_spec.threshold > 0.0
        && p_spec.threshold < 1.0
    {
        let alpha = clean_alpha_cutoff(p_spec.threshold);
        return (clean_percent_from_alpha(alpha), alpha);
    }
    let spec = &res.analysis;
    if let AnalysisKind::MultipleRowTTests(mr) = &spec.kind
        && !mr.multiplicity.method.is_fdr()
        && mr.multiplicity.threshold.is_finite()
        && mr.multiplicity.threshold > 0.0
        && mr.multiplicity.threshold < 1.0
    {
        return (spec.confidence_level.percent(), clean_alpha_cutoff(mr.multiplicity.threshold));
    }
    (spec.confidence_level.percent(), clean_alpha_cutoff(spec.confidence_level.alpha()))
}

fn imported_snapshot_metadata(res: &ResultSheet) -> (&str, &str, &str) {
    match &res.provenance {
        curvebook_doc::ResultProvenance::Imported { source_format, original_kind_label, reason } => {
            (source_format.as_str(), original_kind_label.as_str(), reason.as_str())
        }
        curvebook_doc::ResultProvenance::Computed => match &res.analysis.kind {
            AnalysisKind::ImportedSnapshot(s) => ("external", s.original_kind_label.as_str(), "Imported read-only snapshot"),
            _ => ("external", res.title(), "Imported read-only snapshot"),
        },
    }
}

fn append_methods_section(
    blocks: &mut Vec<ReportBlock>,
    doc: &ProjectDocument,
    res: &ResultSheet,
    source_ds: Option<&DataSheet>,
    software: SoftwareAttribution<'_>,
) {
    if let ResultStatus::Failed { code: err_code, message } = &res.status {
        blocks.push(ReportBlock::Section(vec![plain("Statistical and Mathematical Methods")]));
        let proc_title = res.analysis.kind.derive_auto_title();
        let software_tag = CURVEBOOK_CITATION.methods_software_tag_with_doi(software.version, software.concept_doi);
        blocks.push(ReportBlock::Paragraph(vec![plain(format!(
            "Analysis failed in {software_tag} ({err_code}: {message}); {proc_title} did not produce computed results."
        ))]));
        return;
    }

    if is_imported_snapshot_sheet(res) {
        blocks.push(ReportBlock::Section(vec![plain("Imported results (not computed by CurveBook)")]));
        let (source_format, original_kind, reason) = imported_snapshot_metadata(res);
        let staleness = if matches!(res.status, ResultStatus::ImportedStale) {
            "Stale — upstream source data was edited or removed after import"
        } else {
            "Fresh snapshot (upstream data untouched since import)"
        };
        blocks.push(ReportBlock::Paragraph(vec![plain(
            "This result sheet contains preserved output values imported from an external file and was not computed or verified by CurveBook's statistical or regression engines.",
        )]));
        let mut bullets = vec![
            bullet_kv("Source format", [code(source_format)]),
            bullet_kv("Original analysis kind", [plain(if original_kind.trim().is_empty() { res.title() } else { original_kind })]),
            bullet_kv("Snapshot status", [plain(staleness)]),
        ];
        if !reason.trim().is_empty() {
            bullets.push(bullet_kv("Import note", [plain(reason)]));
        }
        blocks.push(ReportBlock::Bullets(bullets));
        return;
    }

    blocks.push(ReportBlock::Section(vec![plain("Statistical and Mathematical Methods")]));

    let spec = &res.analysis;
    let (eff_conf_pct, eff_alpha) = effective_report_alpha(doc, res);
    let conf_pct = format_exact_float(eff_conf_pct);
    let software_tag = CURVEBOOK_CITATION.methods_software_tag_with_doi(software.version, software.concept_doi);
    blocks.push(ReportBlock::Paragraph(build_analysis_lead_runs(spec, &software_tag, &conf_pct, eff_alpha, true)));

    let mut method_paragraphs = describe_analysis_kind(doc, spec, res, source_ds);
    blocks.append(&mut method_paragraphs);
    if let Some(cld_block) = build_cld_explanation_paragraph(doc, res) {
        blocks.push(cld_block);
    }
    if let Some(disp_block) = build_figure_dispersion_paragraph(doc, res) {
        blocks.push(disp_block);
    }
}

fn build_analysis_lead_runs(
    spec: &curvebook_doc::AnalysisSpec,
    software_tag: &str,
    conf_pct: &str,
    eff_alpha: f64,
    full_report: bool,
) -> Vec<TextRun> {
    let summary_fmt_note = " Stored summary estimates use exact integer or short verbatim decimal formatting, or compact 6-decimal fixed/scientific formatting when representations exceed 10-12 characters.";
    match &spec.kind {
        AnalysisKind::PowerAnalysis(_) => {
            let mut runs = vec![plain(format!("Power and sample-size calculations were performed in {software_tag}."))];
            if full_report {
                runs.push(plain(summary_fmt_note));
            }
            runs
        }
        AnalysisKind::Transform(_) => {
            let mut runs = vec![plain(format!("Data processing was performed in {software_tag}."))];
            if full_report {
                runs.push(plain(summary_fmt_note));
            }
            runs
        }
        AnalysisKind::NonlinearRegression(nl) if nl.plot_function_only || nl.plot_distribution.is_some() => {
            let mut runs = vec![plain(format!("Theoretical curve evaluation was performed in {software_tag}."))];
            if full_report {
                runs.push(plain(summary_fmt_note));
            }
            runs
        }
        AnalysisKind::NonlinearRegression(nl) if nl.method == FitMethod::RobustCauchy => {
            let mut runs = vec![plain(format!("Statistical analyses were performed in {software_tag}."))];
            if full_report {
                runs.push(plain(summary_fmt_note));
            }
            runs
        }
        AnalysisKind::PValueStack(ps) => {
            let is_fdr = matches!(
                ps.method,
                curvebook_doc::PValueStackMethod::BenjaminiHochberg
                    | curvebook_doc::PValueStackMethod::TwoStageBky
                    | curvebook_doc::PValueStackMethod::BenjaminiYekutieli
            );
            let thresh = format_exact_float(eff_alpha);
            if spec.show_significance_stars && full_report {
                let (t2_raw, t3_raw, t4_raw) = PValueFormat::star_thresholds(eff_alpha);
                let t2 = format_exact_float(clean_alpha_cutoff(t2_raw));
                let t3 = format_exact_float(clean_alpha_cutoff(t3_raw));
                let t4 = format_exact_float(clean_alpha_cutoff(t4_raw));
                let is_bky = ps.method == curvebook_doc::PValueStackMethod::TwoStageBky;
                let (sym, tex_sym, metric_sym, desc) = if is_bky {
                    ("Q", "Q", "decision value", "false discovery rate threshold ")
                } else if is_fdr {
                    ("Q", "Q", "q", "false discovery rate threshold ")
                } else {
                    ("alpha", "\\alpha", "p", "nominal significance threshold ")
                };
                let mut star_legend = format!(
                    "ns for {metric_sym} > {thresh}, * for {metric_sym} <= {thresh}, ** for {metric_sym} <= {t2}, *** for {metric_sym} <= {t3}"
                );
                if spec.p_value_format.star_ceiling() >= 4 {
                    let _ = write!(star_legend, ", **** for {metric_sym} <= {t4}");
                }
                vec![
                    plain(format!("Analyses were conducted in {software_tag} with {desc}")),
                    math_pm(format!("{sym} = {thresh}"), format!("{tex_sym} = {thresh}")),
                    plain(format!(" (significance stars at {sym} = {thresh}: {star_legend}), using stored P-value formatting rule ")),
                    plain(p_format_label(spec.p_value_format)),
                    plain(format!(".{summary_fmt_note}")),
                ]
            } else if spec.show_significance_stars {
                let (sym, tex_sym, desc) = if is_fdr {
                    ("Q", "Q", "a false discovery rate threshold of ")
                } else {
                    ("alpha", "\\alpha", "a nominal significance threshold of ")
                };
                vec![
                    plain(format!("Statistical analyses were performed in {software_tag} with {desc}")),
                    math_pm(format!("{sym} = {thresh}"), format!("{tex_sym} = {thresh}")),
                    plain("."),
                ]
            } else if full_report {
                let output_label = match ps.method {
                    curvebook_doc::PValueStackMethod::TwoStageBky => "FDR discovery decisions (two-stage BKY)",
                    curvebook_doc::PValueStackMethod::BenjaminiHochberg | curvebook_doc::PValueStackMethod::BenjaminiYekutieli => "FDR q-values",
                    _ => "adjusted P values",
                };
                vec![
                    plain(format!("Analyses were conducted in {software_tag} reporting {output_label}, using stored P-value formatting rule ")),
                    plain(p_format_label(spec.p_value_format)),
                    plain(format!(".{summary_fmt_note}")),
                ]
            } else {
                let output_label = match ps.method {
                    curvebook_doc::PValueStackMethod::TwoStageBky => "FDR discovery decisions (two-stage BKY)",
                    curvebook_doc::PValueStackMethod::BenjaminiHochberg | curvebook_doc::PValueStackMethod::BenjaminiYekutieli => "FDR q-values",
                    _ => "adjusted P values",
                };
                vec![plain(format!("Statistical analyses were performed in {software_tag} reporting {output_label}."))]
            }
        }
        _ if spec.show_significance_stars && full_report => {
            let alpha = format_exact_float(eff_alpha);
            let (t2_raw, t3_raw, t4_raw) = PValueFormat::star_thresholds(eff_alpha);
            let t2 = format_exact_float(clean_alpha_cutoff(t2_raw));
            let t3 = format_exact_float(clean_alpha_cutoff(t3_raw));
            let t4 = format_exact_float(clean_alpha_cutoff(t4_raw));
            let mut star_legend = format!("ns for p > {alpha}, * for p <= {alpha}, ** for p <= {t2}, *** for p <= {t3}");
            if spec.p_value_format.star_ceiling() >= 4 {
                let _ = write!(star_legend, ", **** for p <= {t4}");
            }
            vec![
                plain(format!("Analyses were conducted in {software_tag} with ")),
                pct_math(conf_pct),
                plain(" confidence intervals and nominal significance threshold "),
                math_pm(format!("alpha = {alpha}"), format!("\\alpha = {alpha}")),
                plain(" ("),
                math_pm("p < alpha", "p < \\alpha"),
                plain(" vs. "),
                math_pm("p >= alpha", "p \\ge \\alpha"),
                plain("; inclusive test-rejection and star boundary "),
                math_pm("p <= alpha", "p \\le \\alpha"),
                plain(format!("; significance stars at alpha = {alpha}: {star_legend}), using stored P-value formatting rule ")),
                plain(p_format_label(spec.p_value_format)),
                plain(format!(".{summary_fmt_note}")),
            ]
        }
        _ if spec.show_significance_stars => {
            let alpha = format_exact_float(eff_alpha);
            vec![
                plain(format!("Statistical analyses were performed in {software_tag} with ")),
                pct_math(conf_pct),
                plain(" confidence intervals and a nominal significance threshold of "),
                math_pm(format!("alpha = {alpha}"), format!("\\alpha = {alpha}")),
                plain("."),
            ]
        }
        _ if full_report => vec![
            plain(format!("Analyses were conducted in {software_tag} reporting ")),
            pct_math(conf_pct),
            plain(" confidence intervals and P values, using stored P-value formatting rule "),
            plain(p_format_label(spec.p_value_format)),
            plain(format!(".{summary_fmt_note}")),
        ],
        _ => vec![
            plain(format!("Statistical analyses were performed in {software_tag} reporting ")),
            pct_math(conf_pct),
            plain(" confidence intervals and P values."),
        ],
    }
}
