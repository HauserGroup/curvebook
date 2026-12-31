//! `Change Data Analyzed`, multi-tab `ResultSheet` view state, narrative checklist, and Constant Hook Picker.

use curvebook_doc::{
    AnalysisKind, ChecklistItem, ChecklistStatus, CiBound, DataSheet, HookSource, PValueFormat, ParameterRule, ParameterScope, ProjectDocument,
    ResultCell, ResultSheet, ResultTab, SheetId, TableArchetype, TableKind,
};

use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::json;

/// Candidate table listed in `Change Data Analyzed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetargetCandidate {
    pub sheet_id: SheetId,
    pub title: String,
    pub table_kind: TableKind,
    pub compatible: bool,
    pub incompatible_reason: Option<String>,
}

/// Cross-table source retargeting state (`analysis.retargetData`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ChangeDataAnalyzedState {
    pub result_sheet_id: Option<SheetId>,
    pub current_source_id: Option<SheetId>,
    pub selected_target_id: Option<SheetId>,
    pub selected_data_sets: Vec<usize>,
    pub candidates: Vec<RetargetCandidate>,
}

impl ChangeDataAnalyzedState {
    /// Populate compatible and incompatible `DataSheet` candidates for `result`.
    pub fn open_for_result(&mut self, result: &ResultSheet, doc: &ProjectDocument) {
        self.result_sheet_id = Some(result.id.clone());
        self.current_source_id = result.analysis.source_sheet_id.clone();
        self.selected_data_sets = result.analysis.selected_data_sets.clone();
        self.candidates = doc
            .data_sheets
            .iter()
            .map(|ds| {
                let compatible = result.analysis.kind.is_compatible_with(ds.kind());
                let incompatible_reason =
                    (!compatible).then(|| format!("{} cannot run on {} tables", result.analysis.effective_title(), ds.kind().label()));
                RetargetCandidate { sheet_id: ds.id.clone(), title: ds.title.clone(), table_kind: ds.kind(), compatible, incompatible_reason }
            })
            .collect();
        self.selected_target_id = self
            .candidates
            .iter()
            .find(|c| c.compatible && Some(&c.sheet_id) == self.current_source_id.as_ref())
            .or_else(|| self.candidates.iter().find(|c| c.compatible))
            .map(|c| c.sheet_id.clone());
        if let Some(target_ds) = self.selected_target_id.as_ref().and_then(|id| doc.data_sheet(id)) {
            let col_count = match (&result.analysis.kind, &target_ds.archetype) {
                (AnalysisKind::Multivariate(_), TableArchetype::Xy(xy)) => 1 + xy.data_sets.len(),
                _ => target_ds.archetype.column_count(),
            };
            self.selected_data_sets.retain(|&col| col < col_count);
        }
    }

    /// Select a candidate target sheet id. Returns `Err` if incompatible.
    pub fn select_target(&mut self, target_sheet_id: &SheetId) -> Result<(), String> {
        let Some(candidate) = self.candidates.iter().find(|c| &c.sheet_id == target_sheet_id) else {
            return Err(format!("unknown target sheet {}", target_sheet_id.as_str()));
        };
        if !candidate.compatible {
            return Err(candidate.incompatible_reason.clone().unwrap_or_else(|| String::from("incompatible table archetype")));
        }
        if self.selected_target_id.as_ref() != Some(&candidate.sheet_id) {
            self.selected_data_sets.clear();
        }
        self.selected_target_id = Some(candidate.sheet_id.clone());
        Ok(())
    }

    /// Emit `analysis.retargetData` only when the selected target sheet is compatible.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        let res_id = self.result_sheet_id.as_ref()?;
        let target = self.selected_target_id.as_ref()?;
        let compatible = self.candidates.iter().any(|c| &c.sheet_id == target && c.compatible);
        if !compatible {
            return None;
        }
        Some(ToolCommandIntent::new(
            "analysis.retargetData",
            json!({
                "sheet_id": res_id.as_str(),
                "source_sheet_id": target.as_str(),
                "selected_data_sets": self.selected_data_sets,
            }),
        ))
    }
}

// ============================================================================
// Multi-tab ResultSheet, Narrative Checklist, and Constant Hook Picker
// ============================================================================

/// Filter applied to plain-language assumption [`ChecklistItem`] diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ChecklistSeverityFilter {
    #[default]
    All,
    WarningsAndViolations,
}

/// Interactive view state for a multi-tab [`ResultSheet`] and its narrative [`ChecklistItem`] pane.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ResultSheetViewState {
    pub result_sheet_id: Option<SheetId>,
    pub active_tab_index: usize,
    pub checklist_expanded: bool,
    pub checklist_filter: ChecklistSeverityFilter,
    #[serde(default = "default_report_format")]
    pub report_format: String,
    #[serde(default = "default_report_scope")]
    pub report_scope: String,
    #[serde(default)]
    pub last_methods_report: Option<String>,
    #[serde(default)]
    pub bound_sheet_id: Option<String>,
    #[serde(default)]
    pub bound_tab_idx: Option<usize>,
    #[serde(default)]
    pub selected_anchor: Option<(usize, usize)>,
    #[serde(default)]
    pub selected_focus: Option<(usize, usize)>,
    #[serde(default)]
    pub last_copied_tsv: Option<String>,
}

fn default_report_format() -> String {
    String::from("markdown")
}

fn default_report_scope() -> String {
    String::from("methods")
}

impl ResultSheetViewState {
    fn clear_cell_selection(&mut self) {
        self.bound_tab_idx = None;
        self.selected_anchor = None;
        self.selected_focus = None;
    }

    /// Synchronize active tab bounds against `result`.
    pub fn sync_with_result(&mut self, result: &ResultSheet) {
        if self.result_sheet_id.as_ref() != Some(&result.id) {
            self.result_sheet_id = Some(result.id.clone());
            self.active_tab_index = 0;
            self.checklist_expanded = !result.checklist.is_empty();
            self.last_methods_report = None;
            if self.bound_sheet_id.as_deref() != Some(result.id.as_str()) {
                self.bound_sheet_id = None;
                self.clear_cell_selection();
            }
        }
        if result.tabs.is_empty() {
            self.active_tab_index = 0;
            self.clear_cell_selection();
        } else {
            if self.active_tab_index >= result.tabs.len() {
                self.active_tab_index = result.tabs.len() - 1;
            }
            if self.bound_sheet_id.as_deref() == Some(result.id.as_str())
                && self.bound_tab_idx.is_some_and(|idx| idx >= result.tabs.len() || idx != self.active_tab_index)
            {
                self.clear_cell_selection();
            }
        }
    }

    /// Select tab by zero-based index, clamped within `tab_count`.
    pub fn select_tab(&mut self, index: usize, tab_count: usize) {
        let next = if tab_count == 0 { 0 } else { index.min(tab_count - 1) };
        if next != self.active_tab_index || self.bound_tab_idx.is_some_and(|idx| idx != next) {
            self.clear_cell_selection();
        }
        self.active_tab_index = next;
    }

    /// Select a [`ResultTab`] by its stable `id`.
    pub fn select_tab_by_id(&mut self, result: &ResultSheet, tab_id: &str) -> bool {
        let Some(pos) = result.tabs.iter().position(|t| t.id == tab_id) else {
            return false;
        };
        self.select_tab(pos, result.tabs.len());
        true
    }

    /// Active rectangular selection `(min_row, max_row, min_col, max_col)` if bound to `(sheet_id, tab_idx)`.
    #[must_use]
    pub fn selection_bounds(&self, sheet_id: &str, tab_idx: usize) -> Option<(usize, usize, usize, usize)> {
        if self.bound_sheet_id.as_deref() != Some(sheet_id) || self.bound_tab_idx != Some(tab_idx) {
            return None;
        }
        let a = self.selected_anchor?;
        let b = self.selected_focus.unwrap_or(a);
        Some((a.0.min(b.0), a.0.max(b.0), a.1.min(b.1), a.1.max(b.1)))
    }

    /// Currently active [`ResultTab`], if any.
    #[must_use]
    pub fn active_tab<'a>(&self, result: &'a ResultSheet) -> Option<&'a ResultTab> {
        result.tabs.get(self.active_tab_index).or_else(|| result.tabs.first())
    }

    /// Assumption diagnostics filtered by [`Self::checklist_filter`].
    #[must_use]
    pub fn visible_checklist<'a>(&self, result: &'a ResultSheet) -> Vec<&'a ChecklistItem> {
        result
            .checklist
            .iter()
            .filter(|item| match self.checklist_filter {
                ChecklistSeverityFilter::All => true,
                ChecklistSeverityFilter::WarningsAndViolations => {
                    matches!(item.status, ChecklistStatus::Warn | ChecklistStatus::Violated)
                }
            })
            .collect()
    }

    /// Return `(pass, warn, violated, info)` counts across `result.checklist`.
    ///
    /// Newly calculated statistical results emit [`ChecklistStatus::Info`]; `pass` counts
    /// legacy [`ChecklistStatus::Pass`] entries preserved on reopened sheets.
    #[must_use]
    pub fn checklist_summary_counts(result: &ResultSheet) -> (usize, usize, usize, usize) {
        let mut pass = 0usize;
        let mut warn = 0usize;
        let mut violated = 0usize;
        let mut info = 0usize;
        for item in &result.checklist {
            match item.status {
                ChecklistStatus::Pass => pass += 1,
                ChecklistStatus::Warn => warn += 1,
                ChecklistStatus::Violated => violated += 1,
                ChecklistStatus::Info => info += 1,
            }
        }
        (pass, warn, violated, info)
    }

    /// Canonical non-empty report format (`"plain"`, `"markdown"`, or `"latex"`).
    #[must_use]
    pub fn effective_report_format(&self) -> &str {
        let trimmed = self.report_format.trim();
        if trimmed.is_empty() { "markdown" } else { trimmed }
    }

    /// Canonical non-empty report scope (`"methods"` or `"full"`).
    #[must_use]
    pub fn effective_report_scope(&self) -> &str {
        let trimmed = self.report_scope.trim();
        if trimmed.is_empty() { "methods" } else { trimmed }
    }

    /// Build a `result.generateReport` intent for `result_sheet_id` (`QOL-6`, `R20.7`).
    #[must_use]
    pub fn generate_report_intent(&self, result_sheet_id: &SheetId) -> ToolCommandIntent {
        ToolCommandIntent::new(
            "result.generateReport",
            json!({
                "result_sheet_id": result_sheet_id.as_str(),
                "format": self.effective_report_format(),
                "scope": self.effective_report_scope(),
            }),
        )
    }

    /// Format a typed [`ResultCell`] cleanly without panicking on `CiBound::Open` or non-finite values.
    #[must_use]
    pub fn format_result_cell(cell: &ResultCell, p_format: PValueFormat) -> String {
        Self::format_result_cell_with_survival(cell, p_format, false)
    }

    /// Format a typed [`ResultCell`] cleanly with explicit survival-median wording when `is_survival_summary` is true.
    #[must_use]
    pub fn format_result_cell_with_survival(cell: &ResultCell, p_format: PValueFormat, is_survival_summary: bool) -> String {
        Self::format_result_cell_with_sig_figs(cell, p_format, is_survival_summary, None)
    }

    /// Format a typed [`ResultCell`] cleanly, honoring `sig_figs` on floating-point numbers and CIs
    /// while rendering [`ResultCell::Integer`] verbatim in base 10 without sig-fig rounding.
    #[must_use]
    pub fn format_result_cell_with_sig_figs(cell: &ResultCell, p_format: PValueFormat, is_survival_summary: bool, sig_figs: Option<u8>) -> String {
        match cell {
            ResultCell::Empty => String::new(),
            ResultCell::Number { value, prefix, units } => {
                let num = if value.is_finite() { format_finite_f64(*value, sig_figs) } else { String::from("—") };
                let pfx = prefix.as_deref().unwrap_or("");
                match units.as_deref() {
                    Some(u) if !u.is_empty() => format!("{pfx}{num} {u}"),
                    _ => format!("{pfx}{num}"),
                }
            }
            ResultCell::Integer(n) => n.to_string(),
            ResultCell::ConfidenceInterval { lower, upper } => {
                if matches!(lower, CiBound::Unavailable) && matches!(upper, CiBound::Unavailable) {
                    String::from("Unavailable")
                } else if matches!(lower, CiBound::Open) && matches!(upper, CiBound::Open) {
                    String::from(if is_survival_summary { "Not reached" } else { "Not bounded" })
                } else {
                    let lo = format_ci_bound(*lower, is_survival_summary, sig_figs);
                    let hi = format_ci_bound(*upper, is_survival_summary, sig_figs);
                    format!("[{lo}, {hi}]")
                }
            }
            ResultCell::PValue { raw, formatted, stars } => {
                let p_text = if raw.is_finite() && (0.0..=1.0).contains(raw) {
                    p_format.format_p(*raw)
                } else if !formatted.is_empty() {
                    formatted.clone()
                } else {
                    p_format.format_p(*raw)
                };
                if stars.is_empty() { p_text } else { format!("{p_text} {stars}") }
            }
            ResultCell::Text(s) => {
                if s.contains("???") {
                    String::from("Unstable")
                } else {
                    s.clone()
                }
            }
            ResultCell::Boolean(b) => String::from(if *b { "Yes" } else { "No" }),
        }
    }

    /// Format a typed [`ResultCell`] at full IEEE-754 `f64` precision for clipboard copy / TSV
    /// export (`CB-1868`), preserving exact numeric values without display-rounding truncation.
    #[must_use]
    pub fn format_result_cell_full_precision(cell: &ResultCell, _p_format: PValueFormat, is_survival_summary: bool) -> String {
        match cell {
            ResultCell::Empty => String::new(),
            ResultCell::Number { value, prefix, units } => {
                let num = if value.is_finite() { format_full_precision_f64(*value) } else { String::from("—") };
                let pfx = prefix.as_deref().unwrap_or("");
                match units.as_deref() {
                    Some(u) if !u.is_empty() => format!("{pfx}{num} {u}"),
                    _ => format!("{pfx}{num}"),
                }
            }
            ResultCell::Integer(n) => n.to_string(),
            ResultCell::ConfidenceInterval { lower, upper } => {
                if matches!(lower, CiBound::Unavailable) && matches!(upper, CiBound::Unavailable) {
                    String::from("Unavailable")
                } else if matches!(lower, CiBound::Open) && matches!(upper, CiBound::Open) {
                    String::from(if is_survival_summary { "Not reached" } else { "Not bounded" })
                } else {
                    let lo = format_ci_bound_full_precision(*lower, is_survival_summary);
                    let hi = format_ci_bound_full_precision(*upper, is_survival_summary);
                    format!("[{lo}, {hi}]")
                }
            }
            ResultCell::PValue { raw, formatted, .. } => {
                if raw.is_finite() {
                    format_full_precision_f64(*raw)
                } else {
                    formatted.clone()
                }
            }
            ResultCell::Text(s) => {
                if s.contains("???") {
                    String::from("Unstable")
                } else {
                    s.clone()
                }
            }
            ResultCell::Boolean(b) => String::from(if *b { "Yes" } else { "No" }),
        }
    }
}

fn format_ci_bound_full_precision(bound: CiBound, is_survival_summary: bool) -> String {
    match bound {
        CiBound::Finite(v) if v.is_finite() => format_full_precision_f64(v),
        CiBound::Finite(_) | CiBound::Open => String::from(if is_survival_summary { "Not reached" } else { "unbounded" }),
        CiBound::Unavailable => String::from("Unavailable"),
    }
}

/// Lossless decimal representation of a finite `f64` for clipboard copy and downstream reuse (`CB-1868`).
#[must_use]
pub fn format_full_precision_f64(v: f64) -> String {
    if !v.is_finite() {
        return String::from("NaN");
    }
    if v == 0.0 {
        return String::from("0");
    }
    v.to_string()
}

fn format_finite_f64(v: f64, sig_figs: Option<u8>) -> String {
    sig_figs.map_or_else(|| format_compact_f64(v), |d| curvebook_doc::format_significant_digits(v, d))
}

fn format_ci_bound(bound: CiBound, is_survival_summary: bool, sig_figs: Option<u8>) -> String {
    match bound {
        CiBound::Finite(v) if v.is_finite() => format_finite_f64(v, sig_figs),
        CiBound::Finite(_) | CiBound::Open => String::from(if is_survival_summary { "Not reached" } else { "unbounded" }),
        CiBound::Unavailable => String::from("Unavailable"),
    }
}

pub fn format_compact_f64(v: f64) -> String {
    if !v.is_finite() {
        return String::from("NaN");
    }
    if v == 0.0 {
        return String::from("0");
    }
    let abs = v.abs();
    if !(5e-5..1e6).contains(&abs) {
        format!("{v:.3e}")
    } else if (v - v.round()).abs() < 1e-9 {
        format!("{:.0}", v.round())
    } else if abs < 1e-2 {
        format!("{v:.6}").trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        format!("{v:.4}").trim_end_matches('0').trim_end_matches('.').to_owned()
    }
}

/// Hookable upstream value surfaced by [`ConstantHookPickerState`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailableHookOption {
    pub label: String,
    pub preview_value: String,
    pub template_token: String,
    pub source: HookSource,
}

/// Target sheet category for [`ConstantHookPickerState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HookTargetKind {
    #[default]
    AnalysisParameter,
    GraphTextBox,
    LayoutTextCallout,
}

/// Specific analysis parameter binding supported by [`ConstantHookPickerState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AnalysisHookTarget {
    #[default]
    NonlinearParameter,
    NormalizeZeroAnchor,
    NormalizeHundredAnchor,
    Unsupported,
}

/// Dialog picker inserting live `InfoConstant`, `ResultScalar`, and `ColumnTitleValue` hooks.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ConstantHookPickerState {
    pub target_sheet_id: Option<SheetId>,
    pub target_parameter_name: Option<String>,
    #[serde(default)]
    pub target_kind: HookTargetKind,
    #[serde(default)]
    pub analysis_hook_target: AnalysisHookTarget,
    #[serde(default)]
    pub existing_parameter_rules: Vec<ParameterRule>,
    pub search_query: String,
    pub options: Vec<AvailableHookOption>,
    pub selected_index: Option<usize>,
}

impl ConstantHookPickerState {
    /// Scan all `InfoSheet`, `ResultSheet`, and numeric data-set column titles in `doc`.
    pub fn open_for_document(&mut self, target_sheet_id: SheetId, parameter_name: Option<String>, doc: &ProjectDocument) {
        self.open_for_document_with_locale(target_sheet_id, parameter_name, doc, &crate::LocalePreset::default());
    }

    /// Scan all `InfoSheet`, `ResultSheet`, and numeric data-set column titles in `doc` using
    /// `preset` to recognize localized numeric column titles (e.g. `"0,5"` under comma-decimal locales).
    pub fn open_for_document_with_locale(
        &mut self,
        target_sheet_id: SheetId,
        parameter_name: Option<String>,
        doc: &ProjectDocument,
        preset: &crate::LocalePreset,
    ) {
        self.existing_parameter_rules.clear();
        if let Some(res) = doc.result_sheet(&target_sheet_id) {
            self.target_kind = HookTargetKind::AnalysisParameter;
            match &res.analysis.kind {
                AnalysisKind::NonlinearRegression(nl) => {
                    self.existing_parameter_rules = nl.parameter_rules.clone();
                    self.analysis_hook_target = AnalysisHookTarget::NonlinearParameter;
                }
                AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::Normalize { .. }) => {
                    let is_zero = parameter_name.as_deref().is_some_and(|raw| {
                        let norm = raw.trim().to_ascii_lowercase();
                        matches!(norm.as_str(), "zero" | "0" | "0%" | "zero_anchor" | "baseline" | "bottom")
                    });
                    self.analysis_hook_target =
                        if is_zero { AnalysisHookTarget::NormalizeZeroAnchor } else { AnalysisHookTarget::NormalizeHundredAnchor };
                }
                _ => {
                    self.analysis_hook_target = AnalysisHookTarget::Unsupported;
                }
            }
        } else if doc.graph_sheet(&target_sheet_id).is_some() {
            self.target_kind = HookTargetKind::GraphTextBox;
            self.analysis_hook_target = AnalysisHookTarget::NonlinearParameter;
        } else if doc.layout_sheet(&target_sheet_id).is_some() {
            self.target_kind = HookTargetKind::LayoutTextCallout;
            self.analysis_hook_target = AnalysisHookTarget::NonlinearParameter;
        } else {
            self.target_kind = HookTargetKind::AnalysisParameter;
            self.analysis_hook_target = AnalysisHookTarget::Unsupported;
        }
        self.target_sheet_id = Some(target_sheet_id.clone());
        self.target_parameter_name = parameter_name;
        self.search_query.clear();
        self.options.clear();
        let numeric_only = self.target_kind == HookTargetKind::AnalysisParameter;
        collect_info_hooks(doc, numeric_only, &mut self.options);
        collect_result_hooks(doc, Some(&target_sheet_id), &mut self.options);
        // `HookSource::ColumnTitleValue` is only supported on analysis parameters (where engine
        // remaps the typed `HookSource`); text annotations/callouts only expand `{{info:...}}`
        // and `{{result:...}}`, never `{{col:...}}`.
        if self.target_kind == HookTargetKind::AnalysisParameter {
            collect_column_title_hooks(doc, preset, &mut self.options);
        }
        self.selected_index = (!self.options.is_empty()).then_some(0);
    }

    /// Options matching `search_query`, sorted by relevance when a query is typed.
    #[must_use]
    pub fn filtered_options(&self) -> Vec<&AvailableHookOption> {
        use crate::search_match::{WeightedField, match_multi_field};

        let q = self.search_query.trim();
        if q.is_empty() {
            return self.options.iter().collect();
        }
        let mut scored: Vec<(i32, usize, &AvailableHookOption)> = self
            .options
            .iter()
            .enumerate()
            .filter_map(|(idx, opt)| {
                let fields = [WeightedField::primary(&opt.label, 20), WeightedField::secondary(&opt.template_token, 0)];
                let (score, _) = match_multi_field(q, &fields)?;
                Some((score, idx, opt))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored.into_iter().map(|(_, _, opt)| opt).collect()
    }

    /// Return the currently selected [`AvailableHookOption`].
    #[must_use]
    pub fn selected_option(&self) -> Option<&AvailableHookOption> {
        self.selected_index.and_then(|idx| self.options.get(idx))
    }

    /// Emit `analysis.updateParams`, `graph.addAnnotation`, or `layout.addPanel` binding the chosen
    /// [`HookSource`] or template token onto `target_sheet_id`.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        let target = self.target_sheet_id.as_ref()?;
        let opt = self.selected_option()?;
        match self.target_kind {
            HookTargetKind::AnalysisParameter => match self.analysis_hook_target {
                AnalysisHookTarget::NonlinearParameter => {
                    let param_name = self.target_parameter_name.clone().unwrap_or_else(|| String::from("Bottom"));
                    let mut rules: Vec<ParameterRule> = self.existing_parameter_rules.iter().filter(|r| r.name != param_name).cloned().collect();
                    rules.push(ParameterRule {
                        name: param_name,
                        scope: ParameterScope::HookedConstant(opt.source.clone()),
                        initial_override: None,
                        lower_bound: None,
                        upper_bound: None,
                    });
                    Some(ToolCommandIntent::new(
                        "analysis.updateParams",
                        json!({
                            "sheet_id": target.as_str(),
                            "parameter_rules": rules,
                        }),
                    ))
                }
                AnalysisHookTarget::NormalizeZeroAnchor | AnalysisHookTarget::NormalizeHundredAnchor => {
                    let key = if self.analysis_hook_target == AnalysisHookTarget::NormalizeZeroAnchor { "zero_anchor" } else { "hundred_anchor" };
                    Some(ToolCommandIntent::new(
                        "analysis.updateParams",
                        json!({
                            "sheet_id": target.as_str(),
                            key: curvebook_doc::NormalizeAnchor::Hooked(opt.source.clone()),
                        }),
                    ))
                }
                AnalysisHookTarget::Unsupported => None,
            },
            HookTargetKind::GraphTextBox => Some(ToolCommandIntent::new(
                "graph.addAnnotation",
                json!({
                    "sheet_id": target.as_str(),
                    "kind": "text",
                    "text": opt.template_token,
                }),
            )),
            HookTargetKind::LayoutTextCallout => Some(ToolCommandIntent::new(
                "layout.addPanel",
                json!({
                    "sheet_id": target.as_str(),
                    "kind": "text",
                    "markdown": opt.template_token,
                }),
            )),
        }
    }
}

fn collect_info_hooks(doc: &ProjectDocument, numeric_only: bool, out: &mut Vec<AvailableHookOption>) {
    let mut deferred_empty = Vec::new();
    for info in &doc.info_sheets {
        for c in &info.constants {
            if numeric_only && c.value.as_finite_f64().is_none() {
                continue;
            }
            let preview = c.value.display_text();
            let is_empty = preview.is_empty();
            let shown_preview = if is_empty { String::from("<empty>") } else { preview };
            let opt = AvailableHookOption {
                label: format!("Info [{}]: {}", info.title, c.name),
                preview_value: shown_preview,
                template_token: format!("{{{{info:{}:{}}}}}", info.id.as_str(), c.name),
                source: HookSource::InfoConstant { info_sheet_id: Some(info.id.clone()), constant_name: c.name.clone() },
            };
            if is_empty {
                deferred_empty.push(opt);
            } else {
                out.push(opt);
            }
        }
    }
    out.extend(deferred_empty);
}

fn format_mv_curve_numbering_label(mv: &curvebook_doc::MultipleVariablesTable, y_cols: &[usize], tokens: &[String]) -> Option<String> {
    if let Some(last) = tokens.last()
        && let Some(y_slot_str) = last.strip_prefix("__cb_y_")
        && let Ok(y_slot) = y_slot_str.parse::<usize>()
    {
        let group_label = tokens.get(..tokens.len().saturating_sub(1)).map_or_else(String::new, |head| head.join(" / "));
        let y_title = y_cols.get(y_slot).and_then(|&col| mv.variables.get(col)).map(|v| v.title.trim()).filter(|t| !t.is_empty());
        return match (y_title, group_label.is_empty()) {
            (Some(yt), false) => Some(format!("{yt}: {group_label}")),
            (Some(yt), true) => Some(yt.to_owned()),
            (None, false) => Some(group_label),
            (None, true) => None,
        };
    }
    let joined = tokens.join(" / ");
    (!joined.trim().is_empty()).then_some(joined)
}

fn result_scalar_dataset_label(res: &ResultSheet, source_ds: Option<&DataSheet>, ds: usize) -> Option<String> {
    if let Some(numbering) = res.analysis.level_numbering.first().filter(|n| !n.levels.is_empty()) {
        if let Some(tokens) = numbering.levels.get(ds) {
            if let (AnalysisKind::NonlinearRegression(nl), Some(TableArchetype::MultipleVariables(mv))) =
                (&res.analysis.kind, source_ds.map(|s| &s.archetype))
            {
                let y_cols = nl.effective_mv_y_columns();
                if let Some(lbl) = format_mv_curve_numbering_label(mv, &y_cols, tokens) {
                    return Some(lbl);
                }
            }
            if let Some(lbl) = numbering.label(ds)
                && !lbl.trim().is_empty()
            {
                return Some(lbl);
            }
        }
        return None;
    }
    if let Some(sheet) = source_ds {
        match (&res.analysis.kind, &sheet.archetype) {
            (AnalysisKind::NonlinearRegression(nl), TableArchetype::MultipleVariables(mv)) => {
                if !nl.mv_group_columns.is_empty() {
                    return None;
                }
                let y_cols = nl.effective_mv_y_columns();
                return y_cols.get(ds).and_then(|&col| mv.variables.get(col)).map(|v| v.title.trim()).filter(|t| !t.is_empty()).map(str::to_owned);
            }
            (
                AnalysisKind::Survival(curvebook_doc::SurvivalAnalysisSpec::KaplanMeier { mv_group_column, mv_group_columns, .. }),
                TableArchetype::MultipleVariables(_),
            ) if mv_group_column.is_some() || !mv_group_columns.is_empty() => {
                return res
                    .tabs
                    .iter()
                    .find(|t| t.kind == curvebook_doc::ResultTabKind::MainSummary)
                    .and_then(|t| t.row_labels.get(ds))
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
            }
            (AnalysisKind::CompetingRisks(cr), TableArchetype::MultipleVariables(_)) if cr.group_column.is_some() => {
                return res
                    .tabs
                    .iter()
                    .find(|t| t.kind == curvebook_doc::ResultTabKind::MainSummary)
                    .and_then(|t| t.row_labels.get(ds))
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
            }
            (AnalysisKind::TwoGroupComparison(tg), TableArchetype::MultipleVariables(mv)) if tg.mv_group_column.is_some() => {
                return tg
                    .mv_group_column
                    .and_then(|gc| mv.variables.get(gc))
                    .and_then(|v| v.ordered_levels().into_iter().nth(ds))
                    .map(|s| s.level)
                    .filter(|t| !t.trim().is_empty());
            }
            (AnalysisKind::Ancova(anc), TableArchetype::MultipleVariables(mv)) => {
                return mv
                    .variables
                    .get(anc.group_column)
                    .and_then(|v| v.ordered_levels().into_iter().nth(ds))
                    .map(|s| s.level)
                    .filter(|t| !t.trim().is_empty());
            }
            (AnalysisKind::Multivariate(_), TableArchetype::Xy(xy)) => {
                return if ds == 0 {
                    let t = xy.x_title.trim();
                    Some(if t.is_empty() { String::from("X") } else { t.to_owned() })
                } else {
                    xy.data_sets.get(ds - 1).map(|c| c.title.trim()).filter(|t| !t.is_empty()).map(str::to_owned)
                };
            }
            _ => {}
        }
    }
    source_ds.and_then(|sheet| data_column_title(sheet, ds)).map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned)
}

fn collect_result_hooks(doc: &ProjectDocument, exclude_sheet_id: Option<&SheetId>, out: &mut Vec<AvailableHookOption>) {
    for res in &doc.result_sheets {
        if exclude_sheet_id.is_some_and(|ex| ex == &res.id) {
            continue;
        }
        let source_ds = res.analysis.source_sheet_id.as_ref().and_then(|src| doc.resolve_source_data_sheet(src));
        for scalar in &res.scalars {
            if !scalar.value.is_finite() {
                continue;
            }
            let ds_suffix = scalar.data_set_index.map_or(String::new(), |ds| match result_scalar_dataset_label(res, source_ds, ds) {
                Some(name) => format!(" [{name}]"),
                None => format!(" [Data set {}]", ds + 1),
            });
            let token = match scalar.data_set_index {
                Some(ds) => format!("{{{{result:{}:{ds}:{}}}}}", res.id.as_str(), scalar.key),
                None => format!("{{{{result:{}:{}}}}}", res.id.as_str(), scalar.key),
            };
            out.push(AvailableHookOption {
                label: format!("Result [{}]: {}{ds_suffix}", res.title(), scalar.key),
                preview_value: format_compact_f64(scalar.value),
                template_token: token,
                source: HookSource::ResultScalar {
                    result_sheet_id: res.id.clone(),
                    parameter_key: scalar.key.clone(),
                    data_set_index: scalar.data_set_index,
                },
            });
        }
    }
}

fn collect_column_title_hooks(doc: &ProjectDocument, preset: &crate::LocalePreset, out: &mut Vec<AvailableHookOption>) {
    for ds in &doc.data_sheets {
        for col_idx in 0..ds.archetype.column_count() {
            let Some(title) = data_column_title(ds, col_idx) else {
                continue;
            };
            let trimmed = title.trim();
            let is_numeric = crate::parse_localized_number_input(trimmed, preset).or_else(|| trimmed.parse::<f64>().ok()).is_some_and(f64::is_finite);
            if is_numeric {
                out.push(AvailableHookOption {
                    label: format!("Column Title [{}]: Col {} = {title}", ds.title, curvebook_doc::default_column_label(col_idx)),
                    preview_value: title.to_owned(),
                    template_token: format!("{{{{col:{}:{col_idx}}}}}", ds.id.as_str()),
                    source: HookSource::ColumnTitleValue { data_sheet_id: ds.id.clone(), data_set_index: col_idx },
                });
            }
        }
    }
}

pub fn data_column_title(sheet: &DataSheet, col_idx: usize) -> Option<&str> {
    sheet.archetype.column_title(col_idx)
}

pub fn data_row_title(arch: &TableArchetype, row_idx: usize) -> Option<&str> {
    arch.row_title(row_idx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{AnalysisSpec, ColumnDesignHint, ColumnTable, ResultScalarEntry, ResultTabKind, TwoGroupSpec};

    #[test]
    fn cb_1868_full_precision_result_cell_copy_preserves_exact_f64() {
        let cell = ResultCell::Number { value: 1.234_567_890_123_45, prefix: None, units: None };
        assert_eq!(ResultSheetViewState::format_result_cell(&cell, PValueFormat::Apa), "1.2346");
        let full = ResultSheetViewState::format_result_cell_full_precision(&cell, PValueFormat::Apa, false);
        let parsed: f64 = full.parse().expect("parse full precision");
        assert!((parsed - 1.234_567_890_123_45).abs() < 1e-14);

        let p_cell = ResultCell::PValue { raw: 1.234_567e-9, formatted: String::from("<0.0001"), stars: String::from("****") };
        let full_p = ResultSheetViewState::format_result_cell_full_precision(&p_cell, PValueFormat::Apa, false);
        assert_eq!(full_p.parse::<f64>().expect("parse p"), 1.234_567e-9);
    }

    #[test]
    fn cb_1870_sync_with_result_clears_selection_when_bound_tab_differs_from_active() {
        let spec = AnalysisSpec::new("res-1", "d-1", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).expect("spec");
        let mut rs = ResultSheet::new(spec).expect("rs");
        rs.tabs.push(ResultTab {
            id: String::from("tab-a"),
            title: String::from("Summary"),
            kind: ResultTabKind::default(),
            column_headers: vec![String::from("A")],
            row_labels: Vec::new(),
            rows: Vec::new(),
            footnotes: Vec::new(),
        });
        rs.tabs.push(ResultTab {
            id: String::from("tab-b"),
            title: String::from("Details"),
            kind: ResultTabKind::Diagnostics,
            column_headers: vec![String::from("B")],
            row_labels: Vec::new(),
            rows: Vec::new(),
            footnotes: Vec::new(),
        });

        let mut view = ResultSheetViewState::default();
        view.sync_with_result(&rs);
        view.bound_sheet_id = Some(String::from("res-1"));
        view.bound_tab_idx = Some(0);
        view.selected_anchor = Some((0, 0));
        view.selected_focus = Some((1, 0));

        // Direct tab index mutation without calling select_tab is still cleaned up on sync.
        view.active_tab_index = 1;
        view.sync_with_result(&rs);
        assert_eq!(view.bound_tab_idx, None);
        assert_eq!(view.selected_anchor, None);
        assert_eq!(view.selected_focus, None);
    }

    #[test]
    fn cb_1943_result_hook_label_uses_human_column_title_not_zero_based_ds_index() {
        let mut doc = ProjectDocument::new("Hooks").expect("doc");
        let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).expect("col");
        col.data_sets[0].title = String::from("Vehicle");
        col.data_sets[1].title = String::from("Drug A");
        doc.add_data_sheet(DataSheet::new("d-1", "Assay", TableArchetype::Column(col)).expect("ds")).expect("add ds");

        let spec = AnalysisSpec::new("res-1", "d-1", AnalysisKind::TwoGroupComparison(TwoGroupSpec::default())).expect("spec");
        let mut rs = ResultSheet::new(spec).expect("rs");
        rs.scalars.push(ResultScalarEntry { key: String::from("Mean"), data_set_index: Some(0), value: 4.2, units: None });
        rs.scalars.push(ResultScalarEntry { key: String::from("Mean"), data_set_index: Some(1), value: 9.8, units: None });
        doc.add_result_sheet(rs).expect("add rs");

        let mut picker = ConstantHookPickerState::default();
        picker.open_for_document(SheetId::new("g-target"), None, &doc);
        let labels: Vec<&str> = picker.options.iter().map(|o| o.label.as_str()).collect();
        assert!(labels.iter().any(|l| l.contains("[Vehicle]")), "expected human title Vehicle, got {labels:?}");
        assert!(labels.iter().any(|l| l.contains("[Drug A]")), "expected human title Drug A, got {labels:?}");
        assert!(!labels.iter().any(|l| l.contains("[ds 0]") || l.contains("[ds 1]")), "must not expose 0-based [ds N]: {labels:?}");
        // Template tokens remain 0-based for stable hook resolution.
        assert!(picker.options.iter().any(|o| o.template_token == "{{result:res-1:0:Mean}}"));
        assert!(picker.options.iter().any(|o| o.template_token == "{{result:res-1:1:Mean}}"));
    }

    #[test]
    fn mv_result_hooks_use_curve_and_level_labels_and_omit_col_tokens_on_text_targets() {
        use curvebook_doc::{
            GraphSheet, JournalWidthPreset, LayoutSheet, LayoutSpec, LevelNumbering, MultipleVariablesTable, NonlinearFitSpec, VariableRole,
        };

        let mut doc = ProjectDocument::new("MvHooks").expect("doc");
        let mut mv = MultipleVariablesTable::new(4, 3).expect("mv");
        mv.variables[0].title = String::from("0.5");
        mv.variables[1].title = String::from("ResponseA");
        mv.variables[2].title = String::from("ResponseB");
        mv.variables[3].title = String::from("Treatment");
        mv.variables[3].role = VariableRole::Categorical;
        let ds = DataSheet::new("mv-1", "Assay", TableArchetype::MultipleVariables(mv)).expect("ds");
        doc.add_data_sheet(ds.clone()).expect("add ds");

        // Grouped MV nonlinear fit with level_numbering ["WT", "KO"].
        let mut nl_grp = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl_grp.mv_x_columns = vec![0];
        nl_grp.mv_y_column = Some(1);
        nl_grp.mv_group_columns = vec![3];
        let mut spec_grp = AnalysisSpec::new("res-grp", "mv-1", AnalysisKind::NonlinearRegression(Box::new(nl_grp))).expect("spec");
        spec_grp.level_numbering = vec![LevelNumbering::single(3, vec![String::from("WT"), String::from("KO")])];
        let mut rs_grp = ResultSheet::new(spec_grp).expect("rs");
        rs_grp.scalars.push(ResultScalarEntry { key: String::from("LogEC50"), data_set_index: Some(0), value: -6.5, units: None });
        rs_grp.scalars.push(ResultScalarEntry { key: String::from("LogEC50"), data_set_index: Some(1), value: -5.2, units: None });
        doc.add_result_sheet(rs_grp).expect("add rs_grp");

        // Multi-Y MV nonlinear fit (no group columns): curves 0 and 1 are ResponseA and ResponseB.
        let mut nl_multi = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl_multi.mv_x_columns = vec![0];
        nl_multi.mv_y_columns = vec![1, 2];
        let spec_multi = AnalysisSpec::new("res-multi", "mv-1", AnalysisKind::NonlinearRegression(Box::new(nl_multi))).expect("spec");
        let mut rs_multi = ResultSheet::new(spec_multi).expect("rs");
        rs_multi.scalars.push(ResultScalarEntry { key: String::from("Top"), data_set_index: Some(0), value: 100.0, units: None });
        rs_multi.scalars.push(ResultScalarEntry { key: String::from("Top"), data_set_index: Some(1), value: 80.0, units: None });
        doc.add_result_sheet(rs_multi).expect("add rs_multi");

        let gs = GraphSheet::new_uninitialized_for_data("g-1", &ds).expect("gs");
        doc.add_graph_sheet(gs).expect("add gs");
        let layout = LayoutSheet::new("l-1", "Fig", LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm)).expect("layout");
        doc.add_layout_sheet(layout).expect("add layout");

        let mut picker = ConstantHookPickerState::default();
        picker.open_for_document(SheetId::new("g-1"), None, &doc);
        let labels: Vec<&str> = picker.options.iter().map(|o| o.label.as_str()).collect();
        assert!(labels.iter().any(|l| l.contains("LogEC50 [WT]")), "expected [WT] from level_numbering, got {labels:?}");
        assert!(labels.iter().any(|l| l.contains("LogEC50 [KO]")), "expected [KO] from level_numbering, got {labels:?}");
        assert!(!labels.iter().any(|l| l.contains("LogEC50 [0.5]")), "must not mislabel MV curve 0 as column 0: {labels:?}");
        assert!(labels.iter().any(|l| l.contains("Top [ResponseA]")), "expected [ResponseA], got {labels:?}");
        assert!(labels.iter().any(|l| l.contains("Top [ResponseB]")), "expected [ResponseB], got {labels:?}");
        assert!(
            !picker.options.iter().any(|o| matches!(o.source, HookSource::ColumnTitleValue { .. }) || o.template_token.starts_with("{{col:")),
            "GraphTextBox must not emit unexpanded {{{{col:...}}}} tokens"
        );

        picker.open_for_document(SheetId::new("l-1"), None, &doc);
        assert!(
            !picker.options.iter().any(|o| matches!(o.source, HookSource::ColumnTitleValue { .. }) || o.template_token.starts_with("{{col:")),
            "LayoutTextCallout must not emit unexpanded {{{{col:...}}}} tokens"
        );

        // AnalysisParameter targets still surface numeric ColumnTitleValue hooks.
        picker.open_for_document(SheetId::new("res-grp"), Some(String::from("Bottom")), &doc);
        assert!(
            picker.options.iter().any(|o| matches!(o.source, HookSource::ColumnTitleValue { data_set_index: 0, .. })),
            "AnalysisParameter must retain ColumnTitleValue hook options"
        );
    }
}
