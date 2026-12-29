//! Graph overlay & style inspectors: Pairwise Comparisons, Bubble Plot channels, and Apply Style From.

use curvebook_math::SafeClamp;
use std::collections::HashSet;

use curvebook_doc::{
    AnalysisKind, BracketLabelMode, BracketStyle, CldOrdering, ColorChannelMapping, CompactLetterDisplaySpec, EquationDisplayMode, GraphAnnotation,
    GraphKind, GraphSheet, GraphSpec, GroupedArrangement, MultivariateGraphEncoding, MultivariatePlotMode, PairwiseBracketSpec, PairwiseDisplayMode,
    ProjectDocument, RectPt, ResultSheet, ResultStatus, SheetId, SizeChannelMapping, TableArchetype,
};
use curvebook_palette::{ColorRamp, ColormapId, PaletteId, Rgba8};

use curvebook_tools::ToolCommandIntent;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::analyze_dialog::{VariableCandidate, collect_variable_candidates};

pub(crate) fn equation_display_mode_str(mode: EquationDisplayMode) -> &'static str {
    match mode {
        EquationDisplayMode::Substituted => "substituted",
        EquationDisplayMode::Symbolic => "symbolic",
    }
}

pub(crate) fn pairwise_display_mode_str(mode: PairwiseDisplayMode) -> &'static str {
    match mode {
        PairwiseDisplayMode::BracketsOnly => "brackets_only",
        PairwiseDisplayMode::CompactLetterDisplayOnly => "compact_letter_display_only",
        PairwiseDisplayMode::BracketsAndCompactLetterDisplay => "brackets_and_compact_letter_display",
    }
}

pub(crate) fn cld_ordering_str(ordering: CldOrdering) -> &'static str {
    match ordering {
        CldOrdering::DescendingMean => "descending_mean",
        CldOrdering::AscendingMean => "ascending_mean",
    }
}

fn grouped_row_display_label(titles: &[String], r: usize) -> String {
    titles.get(r).map(|s| s.trim()).filter(|s| !s.is_empty()).map_or_else(|| format!("Row {}", r + 1), str::to_owned)
}

pub fn bracket_style_str(style: BracketStyle) -> &'static str {
    match style {
        BracketStyle::Square => "square",
        BracketStyle::HalfTick => "half_tick",
        BracketStyle::FlatLine => "flat_line",
        BracketStyle::CurlyBrace => "curly_brace",
    }
}

/// Returns `true` when `gs` is a bracket-rendering category graph (`Column`, or non-stacked `Grouped`)
/// that plots `rs`'s source `DataSheet` and includes every group referenced by `rs.pairwise_comparisons`.
#[must_use]
pub fn graph_supports_pairwise_result(doc: &ProjectDocument, gs: &GraphSheet, rs: &ResultSheet) -> bool {
    if rs.pairwise_comparisons.is_empty() || matches!(rs.status, ResultStatus::Failed { .. }) {
        return false;
    }
    match gs.spec.kind {
        GraphKind::Column => {}
        GraphKind::Grouped if gs.spec.grouped_arrangement != GroupedArrangement::Stacked => {}
        _ => return false,
    }
    let Some(src_id) = rs.analysis.source_sheet_id.as_ref() else {
        return false;
    };
    if gs.spec.primary_source_sheet_id != *src_id {
        return false;
    }
    let Some(ds) = doc.data_sheet(src_id) else {
        return false;
    };

    let col_count = ds.archetype.column_count();
    let plotted_cols: HashSet<usize> = if gs.spec.series.is_empty() {
        (0..col_count).collect()
    } else {
        gs.spec.series.iter().filter(|s| s.source_sheet_id == *src_id).map(|s| s.data_set_index).collect()
    };
    if plotted_cols.is_empty() {
        return false;
    }

    match &ds.archetype {
        TableArchetype::Column(col) => {
            let group_present = |group_idx: usize, label: &str| -> bool {
                let trimmed = label.trim();
                if !trimmed.is_empty()
                    && let Some(matched_col) = col.data_sets.iter().position(|d| d.title.trim() == trimmed)
                {
                    return plotted_cols.contains(&matched_col);
                }
                group_idx < col.data_sets.len() && plotted_cols.contains(&group_idx)
            };
            rs.pairwise_comparisons.iter().all(|cmp| group_present(cmp.group_a, &cmp.label_a) && group_present(cmp.group_b, &cmp.label_b))
        }
        TableArchetype::Nested(nested) => {
            let group_present = |group_idx: usize, label: &str| -> bool {
                let trimmed = label.trim();
                if !trimmed.is_empty()
                    && let Some(matched_col) = nested.groups.iter().position(|g| g.title.trim() == trimmed)
                {
                    return plotted_cols.contains(&matched_col);
                }
                group_idx < nested.groups.len() && plotted_cols.contains(&group_idx)
            };
            rs.pairwise_comparisons.iter().all(|cmp| group_present(cmp.group_a, &cmp.label_a) && group_present(cmp.group_b, &cmp.label_b))
        }
        TableArchetype::Grouped(grouped) => {
            let nrows = grouped.row_count();
            let ncols = grouped.data_sets.len();
            if nrows == 0 || ncols == 0 {
                return false;
            }
            let mut slots: Vec<(usize, String, String)> = Vec::with_capacity(nrows * ncols);
            let push_slot = |slots: &mut Vec<(usize, String, String)>, r: usize, c: usize| {
                let col_title = grouped.data_sets.get(c).map_or_else(|| format!("Col {}", c + 1), |d| d.title.clone());
                let row_label = grouped_row_display_label(&grouped.row_titles, r);
                slots.push((c, format!("{col_title}:{row_label}"), col_title));
            };
            match gs.spec.grouped_arrangement {
                GroupedArrangement::Separated => {
                    for c in 0..ncols {
                        for r in 0..nrows {
                            push_slot(&mut slots, r, c);
                        }
                    }
                }
                GroupedArrangement::Interleaved | GroupedArrangement::Superimposed => {
                    for r in 0..nrows {
                        for c in 0..ncols {
                            push_slot(&mut slots, r, c);
                        }
                    }
                }
                GroupedArrangement::Stacked => return false,
            }
            let group_present = |group_idx: usize, label: &str| -> bool {
                let trimmed = label.trim();
                if !trimmed.is_empty()
                    && let Some((c, _, _)) = slots.iter().find(|(_, m, alt)| m.trim() == trimmed || alt.trim() == trimmed)
                {
                    return plotted_cols.contains(c);
                }
                slots.get(group_idx).is_some_and(|(c, _, _)| plotted_cols.contains(c))
            };
            rs.pairwise_comparisons.iter().all(|cmp| group_present(cmp.group_a, &cmp.label_a) && group_present(cmp.group_b, &cmp.label_b))
        }
        _ => false,
    }
}

/// Resolve compatible pairwise `ResultSheet`s for `gs` (`R10.51`).
///
/// Prioritizes results already referenced by `gs.spec.comparisons` or `gs.spec.compact_letter_display`,
/// with no project-wide fallback to unrelated results.
#[must_use]
pub fn resolve_compatible_pairwise_results(doc: &ProjectDocument, gs: &GraphSheet) -> Vec<SheetId> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push_if_compat = |id: &SheetId| {
        if !seen.contains(id)
            && let Some(rs) = doc.result_sheet(id)
            && graph_supports_pairwise_result(doc, gs, rs)
        {
            seen.insert(id.clone());
            out.push(id.clone());
        }
    };
    for bracket in &gs.spec.comparisons {
        push_if_compat(&bracket.result_sheet_id);
    }
    if let Some(cld) = &gs.spec.compact_letter_display {
        push_if_compat(&cld.result_sheet_id);
    }
    for rs in &doc.result_sheets {
        push_if_compat(&rs.id);
    }
    out
}

/// Live Pairwise Comparison Bracket & Compact Letter Display inspector (`Auto-add from analysis`, `R10.11`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairwiseComparisonsState {
    pub graph_sheet_id: Option<SheetId>,
    pub selected_result_sheet_id: Option<SheetId>,
    pub available_result_ids: Vec<SheetId>,
    pub bracket_style: BracketStyle,
    pub label_mode: BracketLabelMode,
    pub hide_non_significant: bool,
    pub brackets: Vec<PairwiseBracketSpec>,
    #[serde(default)]
    pub brackets_dirty: bool,
    #[serde(default)]
    pub had_brackets_on_graph: bool,
    #[serde(default)]
    pub synced_brackets: Vec<PairwiseBracketSpec>,
    #[serde(default)]
    pub had_cld_on_graph: bool,
    #[serde(default)]
    pub display_mode: PairwiseDisplayMode,
    #[serde(default)]
    pub cld_enabled: bool,
    #[serde(default)]
    pub cld_ordering: CldOrdering,
    #[serde(default)]
    pub cld_uppercase: bool,
    #[serde(default)]
    pub cld_alpha_override: Option<f64>,
    #[serde(default)]
    pub cld_font_size_pt: f64,
    #[serde(default)]
    pub cld_offset_pt: f64,
    #[serde(default)]
    pub cld_offset_explicit: bool,
    #[serde(default)]
    pub cld_color: Rgba8,
    #[serde(default)]
    pub synced_cld: Option<CompactLetterDisplaySpec>,
    #[serde(default)]
    pub synced_display_mode: Option<PairwiseDisplayMode>,
    #[serde(skip)]
    pub open_session_seq: u64,
}

impl Default for PairwiseComparisonsState {
    fn default() -> Self {
        Self {
            graph_sheet_id: None,
            selected_result_sheet_id: None,
            available_result_ids: Vec::new(),
            bracket_style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_non_significant: false,
            brackets: Vec::new(),
            brackets_dirty: false,
            had_brackets_on_graph: false,
            synced_brackets: Vec::new(),
            had_cld_on_graph: false,
            display_mode: PairwiseDisplayMode::BracketsOnly,
            cld_enabled: false,
            cld_ordering: CldOrdering::DescendingMean,
            cld_uppercase: false,
            cld_alpha_override: None,
            cld_font_size_pt: 9.5,
            cld_offset_pt: 6.0,
            cld_offset_explicit: false,
            cld_color: Rgba8::BLACK,
            synced_cld: None,
            synced_display_mode: None,
            open_session_seq: 0,
        }
    }
}

impl PairwiseComparisonsState {
    /// Synchronize brackets, CLD settings, and discover upstream [`curvebook_doc::ResultSheet`]s carrying pairwise comparisons.
    pub fn sync_from_graph(&mut self, graph: &GraphSheet, doc: &ProjectDocument) {
        let defaults = Self::default();
        self.open_session_seq = self.open_session_seq.wrapping_add(1);
        self.graph_sheet_id = Some(graph.id.clone());
        self.brackets = graph.spec.comparisons.clone();
        self.brackets_dirty = false;
        self.had_brackets_on_graph = !graph.spec.comparisons.is_empty();
        self.synced_brackets = graph.spec.comparisons.clone();
        if let Some(first) = graph.spec.comparisons.first() {
            self.bracket_style = first.style;
            self.label_mode = first.label_mode.clone();
            self.hide_non_significant = first.hide_if_non_significant;
        } else {
            self.bracket_style = defaults.bracket_style;
            self.label_mode = defaults.label_mode;
            self.hide_non_significant = defaults.hide_non_significant;
        }
        self.available_result_ids = resolve_compatible_pairwise_results(doc, graph);
        self.display_mode = graph.spec.pairwise_display_mode;
        self.synced_display_mode = Some(graph.spec.pairwise_display_mode);
        self.synced_cld = graph.spec.compact_letter_display.clone();
        if let Some(cld) = &graph.spec.compact_letter_display {
            self.had_cld_on_graph = true;
            self.cld_enabled = graph.spec.pairwise_display_mode != PairwiseDisplayMode::BracketsOnly;
            self.cld_ordering = cld.ordering;
            self.cld_uppercase = cld.uppercase;
            self.cld_alpha_override = cld.alpha_override;
            self.cld_font_size_pt = cld.font_size_pt;
            self.cld_offset_explicit = cld.offset_pt.is_some();
            self.cld_offset_pt = cld.offset_pt.unwrap_or(defaults.cld_offset_pt);
            self.cld_color = cld.color;
            // Always preserve the saved CLD source result id even when currently failed/unavailable.
            self.selected_result_sheet_id = Some(cld.result_sheet_id.clone());
        } else {
            self.had_cld_on_graph = false;
            self.cld_enabled = false;
            self.cld_ordering = defaults.cld_ordering;
            self.cld_uppercase = defaults.cld_uppercase;
            self.cld_alpha_override = defaults.cld_alpha_override;
            self.cld_font_size_pt = defaults.cld_font_size_pt;
            self.cld_offset_explicit = false;
            self.cld_offset_pt = defaults.cld_offset_pt;
            self.cld_color = defaults.cld_color;
            if let Some(first_bracket_res) = self.brackets.first().map(|b| &b.result_sheet_id)
                && self.available_result_ids.contains(first_bracket_res)
            {
                self.selected_result_sheet_id = Some(first_bracket_res.clone());
            }
        }
        let keeps_saved_cld_src = self.synced_cld.as_ref().is_some_and(|c| self.selected_result_sheet_id.as_ref() == Some(&c.result_sheet_id));
        if !keeps_saved_cld_src && self.selected_result_sheet_id.as_ref().is_none_or(|id| !self.available_result_ids.contains(id)) {
            self.selected_result_sheet_id = self.available_result_ids.first().cloned();
        }
    }

    /// Populate brackets automatically from the selected [`curvebook_doc::ResultSheet`]'s `pairwise_comparisons`.
    pub fn auto_add_from_analysis(&mut self, doc: &ProjectDocument) -> usize {
        let Some(res_id) = &self.selected_result_sheet_id else {
            return 0;
        };
        let Some(res) = doc.result_sheet(res_id) else {
            return 0;
        };
        let mut added = 0usize;
        for cmp in &res.pairwise_comparisons {
            if self.hide_non_significant && !cmp.significant {
                continue;
            }
            let duplicate = self.brackets.iter().any(|b| {
                &b.result_sheet_id == res_id
                    && res.bracket_groups(b).is_some_and(|groups| groups == (cmp.group_a, cmp.group_b) || groups == (cmp.group_b, cmp.group_a))
            });
            if duplicate {
                continue;
            }
            self.brackets.push(PairwiseBracketSpec {
                result_sheet_id: res_id.clone(),
                group_a: cmp.group_a,
                group_b: cmp.group_b,
                style: self.bracket_style,
                label_mode: self.label_mode.clone(),
                hide_if_non_significant: self.hide_non_significant,
                stroke_width_pt: 1.0,
                font_size_pt: 9.0,
                bracket_step_pt: None,
                cells: res.bracket_cells(cmp.group_a, cmp.group_b),
            });
            added += 1;
        }
        if added > 0 {
            self.brackets_dirty = true;
        }
        added
    }

    /// Toggle `cld_enabled` and synchronize `display_mode` cleanly when still in default mode.
    pub fn toggle_cld_enabled(&mut self) {
        self.cld_enabled = !self.cld_enabled;
        if self.cld_enabled {
            if self.display_mode == PairwiseDisplayMode::BracketsOnly {
                self.display_mode = if self.brackets.is_empty() {
                    PairwiseDisplayMode::CompactLetterDisplayOnly
                } else {
                    PairwiseDisplayMode::BracketsAndCompactLetterDisplay
                };
            }
        } else {
            self.display_mode = PairwiseDisplayMode::BracketsOnly;
        }
    }

    /// Cycle `pairwise_display_mode` across brackets-only, CLD-only, and both.
    pub fn cycle_display_mode(&mut self) {
        self.display_mode = match self.display_mode {
            PairwiseDisplayMode::BracketsOnly => PairwiseDisplayMode::CompactLetterDisplayOnly,
            PairwiseDisplayMode::CompactLetterDisplayOnly => PairwiseDisplayMode::BracketsAndCompactLetterDisplay,
            PairwiseDisplayMode::BracketsAndCompactLetterDisplay => PairwiseDisplayMode::BracketsOnly,
        };
        self.cld_enabled = self.display_mode != PairwiseDisplayMode::BracketsOnly;
    }

    fn effective_cld_spec(&self) -> Option<CompactLetterDisplaySpec> {
        if !self.cld_enabled {
            return None;
        }
        self.selected_result_sheet_id.as_ref().map(|res_id| CompactLetterDisplaySpec {
            result_sheet_id: res_id.clone(),
            alpha_override: self.cld_alpha_override,
            ordering: self.cld_ordering,
            uppercase: self.cld_uppercase,
            font_size_pt: self.cld_font_size_pt,
            offset_pt: self.cld_offset_explicit.then_some(self.cld_offset_pt),
            color: self.cld_color,
        })
    }

    fn is_cld_unchanged(&self) -> bool {
        self.synced_display_mode == Some(self.display_mode)
            && (self.effective_cld_spec() == self.synced_cld || (!self.cld_enabled && self.display_mode == PairwiseDisplayMode::BracketsOnly))
    }

    /// Apply current bracket and CLD settings back onto `spec`.
    pub fn apply_to_spec(&self, spec: &mut GraphSpec) {
        spec.comparisons = self.brackets.clone();
        spec.pairwise_display_mode = self.display_mode;
        spec.compact_letter_display = self.effective_cld_spec();
    }

    fn effective_brackets(&self) -> Vec<PairwiseBracketSpec> {
        let mut out = self.brackets.clone();
        let (sc, lc, hc) = self.synced_brackets.first().map_or((true, true, true), |f| {
            (f.style != self.bracket_style, f.label_mode != self.label_mode, f.hide_if_non_significant != self.hide_non_significant)
        });
        for b in &mut out {
            if sc {
                b.style = self.bracket_style;
            }
            if lc {
                b.label_mode = self.label_mode.clone();
            }
            if hc {
                b.hide_if_non_significant = self.hide_non_significant;
            }
        }
        out
    }

    #[must_use]
    fn brackets_commit_intent(&self) -> Option<ToolCommandIntent> {
        let id = self.graph_sheet_id.as_ref()?;
        let effective = self.effective_brackets();
        if effective == self.synced_brackets {
            return None;
        }
        if effective.is_empty() {
            if self.had_brackets_on_graph || !self.synced_brackets.is_empty() {
                return Some(ToolCommandIntent::new(
                    "graph.setSpec",
                    json!({
                        "sheet_id": id.as_str(),
                        "comparisons": [],
                    }),
                ));
            }
            return None;
        }
        if effective.len() == 1
            && self.synced_brackets.is_empty()
            && !self.had_brackets_on_graph
            && let Some(res_id) = self.selected_result_sheet_id.as_ref()
            && let [first] = effective.as_slice()
            && first.result_sheet_id == *res_id
        {
            let style_str = match self.bracket_style {
                BracketStyle::Square => "square",
                BracketStyle::HalfTick => "half_tick",
                BracketStyle::FlatLine => "flat_line",
                BracketStyle::CurlyBrace => "curly_brace",
            };
            return Some(ToolCommandIntent::new(
                "graph.addComparisonBrackets",
                json!({
                    "sheet_id": id.as_str(),
                    "result_sheet_id": res_id.as_str(),
                    "clear_existing": true,
                    "style": style_str,
                    "label_mode": self.label_mode,
                    "hide_if_non_significant": self.hide_non_significant,
                    "significant_only": self.hide_non_significant,
                    "stroke_width_pt": first.stroke_width_pt,
                    "font_size_pt": first.font_size_pt,
                    "bracket_step_pt": first.bracket_step_pt,
                    "group_a": first.group_a,
                    "group_b": first.group_b,
                }),
            ));
        }
        Some(ToolCommandIntent::new(
            "graph.setSpec",
            json!({
                "sheet_id": id.as_str(),
                "comparisons": effective,
            }),
        ))
    }

    /// Emit `graph.setCompactLetterDisplay` intent when CLD or pairwise display mode should be updated.
    #[must_use]
    pub fn cld_commit_intent(&self) -> Option<ToolCommandIntent> {
        let id = self.graph_sheet_id.as_ref()?;
        if self.is_cld_unchanged() {
            return None;
        }
        if !self.cld_enabled && !self.had_cld_on_graph && self.display_mode == PairwiseDisplayMode::BracketsOnly {
            return None;
        }
        let mode_str = pairwise_display_mode_str(self.display_mode);
        if !self.cld_enabled {
            return Some(ToolCommandIntent::new(
                "graph.setCompactLetterDisplay",
                json!({
                    "sheet_id": id.as_str(),
                    "enabled": false,
                    "pairwise_display_mode": mode_str,
                }),
            ));
        }
        let res_id = self.selected_result_sheet_id.as_ref()?;
        let mut payload = serde_json::Map::new();
        payload.insert(String::from("sheet_id"), json!(id.as_str()));
        payload.insert(String::from("enabled"), json!(true));
        payload.insert(String::from("result_sheet_id"), json!(res_id.as_str()));
        payload.insert(String::from("pairwise_display_mode"), json!(mode_str));
        payload.insert(String::from("ordering"), json!(cld_ordering_str(self.cld_ordering)));
        payload.insert(String::from("uppercase"), json!(self.cld_uppercase));
        payload.insert(String::from("alpha_override"), json!(self.cld_alpha_override));
        payload.insert(String::from("font_size_pt"), json!(self.cld_font_size_pt));
        if self.cld_offset_explicit {
            payload.insert(String::from("offset_pt"), json!(self.cld_offset_pt));
        }
        payload.insert(String::from("color"), json!([self.cld_color.r, self.cld_color.g, self.cld_color.b, self.cld_color.a]));
        Some(ToolCommandIntent::new("graph.setCompactLetterDisplay", serde_json::Value::Object(payload)))
    }

    /// Emit primary intent (`graph.addComparisonBrackets` when brackets exist, else `graph.setCompactLetterDisplay`).
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        self.brackets_commit_intent().or_else(|| self.cld_commit_intent())
    }

    /// Emit all applicable pairwise intents (`graph.addComparisonBrackets` and/or `graph.setCompactLetterDisplay`).
    #[must_use]
    pub fn commit_intents(&self) -> Vec<ToolCommandIntent> {
        let mut intents = Vec::new();
        if self.brackets_dirty
            && let Some(brackets_intent) = self.brackets_commit_intent()
        {
            intents.push(brackets_intent);
        }
        if let Some(cld_intent) = self.cld_commit_intent() {
            intents.push(cld_intent);
        }
        intents
    }
}

/// 5-channel `MultipleVariables` Bubble Plot inspector (`X`, `Y`, `Color`, `Size`, `Label`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BubblePlotInspectorState {
    pub graph_sheet_id: Option<SheetId>,
    pub plot_mode: MultivariatePlotMode,
    pub x_column: usize,
    pub y_column: usize,
    pub color_channel: ColorChannelMapping,
    pub size_channel: SizeChannelMapping,
    pub label_column: Option<usize>,
    pub show_convex_hulls: bool,
    pub show_confidence_ellipses: bool,
    pub available_columns: Vec<VariableCandidate>,
    #[serde(default)]
    pub x_level_order_override: Option<curvebook_doc::LevelOrderSpec>,
    #[serde(skip)]
    pub open_session_seq: u64,
    #[serde(skip)]
    pub synced_multivariate: Option<Option<MultivariateGraphEncoding>>,
    #[serde(skip)]
    pub synced_was_mv_kind: bool,
    #[serde(skip)]
    pub edited: bool,
}

impl Default for BubblePlotInspectorState {
    fn default() -> Self {
        Self {
            graph_sheet_id: None,
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 0,
            y_column: 1,
            color_channel: ColorChannelMapping::Constant(PaletteId::OkabeIto.color_at(0)),
            size_channel: SizeChannelMapping::Constant { radius_pt: 5.0 },
            label_column: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
            available_columns: Vec::new(),
            x_level_order_override: None,
            open_session_seq: 0,
            synced_multivariate: None,
            synced_was_mv_kind: false,
            edited: false,
        }
    }
}

impl BubblePlotInspectorState {
    /// Load 5-channel encodings and typed source columns for `graph`.
    pub fn sync_from_graph(&mut self, graph: &GraphSheet, doc: &ProjectDocument) {
        let next_seq = self.open_session_seq.wrapping_add(1);
        let available_columns = doc.resolve_source_data_sheet(&graph.spec.primary_source_sheet_id).map_or_else(Vec::new, collect_variable_candidates);
        *self = Self {
            graph_sheet_id: Some(graph.id.clone()),
            available_columns,
            open_session_seq: next_seq,
            synced_multivariate: Some(graph.spec.multivariate.clone()),
            synced_was_mv_kind: graph.spec.kind == GraphKind::MultipleVariables,
            edited: false,
            ..Self::default()
        };
        if let Some(mv) = &graph.spec.multivariate {
            self.plot_mode = mv.plot_mode.clone();
            self.x_column = mv.x_column;
            self.y_column = mv.y_column;
            self.color_channel = mv.color.clone();
            self.size_channel = mv.size;
            self.label_column = mv.label_column;
            self.show_convex_hulls = mv.show_convex_hulls;
            self.show_confidence_ellipses = mv.show_confidence_ellipses;
            self.x_level_order_override = mv.x_level_order_override.clone();
        }
    }

    /// True when the dialog opened on a `MultipleVariables` graph and confirming produces no change.
    #[must_use]
    pub fn is_unchanged(&self) -> bool {
        self.synced_was_mv_kind
            && match &self.synced_multivariate {
                Some(None) => !self.edited || self.to_encoding() == Self::default().to_encoding(),
                Some(Some(orig)) => self.to_encoding() == *orig,
                None => false,
            }
    }

    /// Assign categorical column color channel.
    pub fn set_color_categorical(&mut self, column: usize, palette: PaletteId) {
        self.color_channel = ColorChannelMapping::Categorical { column, palette, level_order_override: None };
        self.edited = true;
    }

    /// Assign continuous colormap ramp color channel.
    pub fn set_color_continuous(&mut self, column: usize, colormap: ColormapId, domain_clamp: Option<(f64, f64)>) {
        self.color_channel = ColorChannelMapping::continuous(column, ColorRamp::Named { id: colormap, reversed: false }, domain_clamp);
        self.edited = true;
    }

    /// Assign variable bubble radius channel.
    pub fn set_size_variable(&mut self, column: usize, min_radius_pt: f64, max_radius_pt: f64) {
        let min_r = if min_radius_pt.is_finite() { min_radius_pt.clamp_or_lo(1.0, 24.0) } else { 2.5 };
        let max_r = if max_radius_pt.is_finite() { max_radius_pt.clamp_or_lo(min_r, 36.0) } else { 14.0 };
        self.size_channel = SizeChannelMapping::Variable { column, min_radius_pt: min_r, max_radius_pt: max_r };
        self.edited = true;
    }

    /// Materialize the 5-channel [`MultivariateGraphEncoding`].
    #[must_use]
    pub fn to_encoding(&self) -> MultivariateGraphEncoding {
        MultivariateGraphEncoding {
            plot_mode: self.plot_mode.clone(),
            x_column: self.x_column,
            y_column: self.y_column,
            color: self.color_channel.clone(),
            size: self.size_channel,
            label_column: self.label_column,
            x_level_order_override: self.x_level_order_override.clone(),
            show_convex_hulls: self.show_convex_hulls,
            show_confidence_ellipses: self.show_confidence_ellipses,
        }
    }

    /// Apply 5-channel encodings to `spec`.
    pub fn apply_to_spec(&self, spec: &mut GraphSpec) {
        spec.kind = GraphKind::MultipleVariables;
        spec.multivariate = Some(self.to_encoding());
    }

    /// Emit `graph.setSpec` updating multivariate 5-channel encodings.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        let id = self.graph_sheet_id.as_ref()?;
        Some(ToolCommandIntent::new(
            "graph.setSpec",
            json!({
                "sheet_id": id.as_str(),
                "kind": GraphKind::MultipleVariables,
                "multivariate": self.to_encoding(),
            }),
        ))
    }
}

/// `Apply Style From...` cross-graph style cloning dialog (`graph.applyStyleFrom`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ApplyStyleFromState {
    #[serde(default)]
    pub donor_source_external: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub donor_path: Option<String>,
    #[serde(default)]
    pub donor_path_draft: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub donor_error: Option<String>,
    #[serde(skip)]
    pub donor_load_seq: u64,
    #[serde(skip)]
    pub external_donor_specs: Vec<(SheetId, GraphSpec)>,
    pub target_graph_id: Option<SheetId>,
    #[serde(default)]
    pub target_graph_ids: Vec<SheetId>,
    #[serde(default)]
    pub target_candidates: Vec<(SheetId, String)>,
    pub donor_graph_id: Option<SheetId>,
    pub donor_candidates: Vec<(SheetId, String)>,
    pub clone_palette: bool,
    pub clone_frame_and_axes: bool,
    pub clone_error_bars_and_legend: bool,
    #[serde(default)]
    pub clone_marks_and_annotations: bool,
    #[serde(default)]
    pub reset_target_overrides: bool,
}

impl ApplyStyleFromState {
    /// Discover candidate donor & target graph sheets in `doc` for single target `target_graph_id`.
    pub fn open_for_graph(&mut self, target_graph_id: &SheetId, doc: &ProjectDocument) {
        self.open_for_graphs(std::slice::from_ref(target_graph_id), doc);
    }

    /// Discover candidate donor & target graph sheets in `doc` for one or more targets.
    pub fn open_for_graphs(&mut self, targets: &[SheetId], doc: &ProjectDocument) {
        self.donor_source_external = false;
        self.donor_path = None;
        self.donor_path_draft.clear();
        self.donor_error = None;
        self.donor_load_seq = self.donor_load_seq.wrapping_add(1);
        self.external_donor_specs.clear();
        self.target_candidates = doc.graph_sheets.iter().map(|g| (g.id.clone(), g.title.clone())).collect();
        let mut selected: Vec<SheetId> = Vec::new();
        for tid in targets {
            if doc.graph_sheet(tid).is_some() && !selected.contains(tid) {
                selected.push(tid.clone());
            }
        }
        if selected.is_empty()
            && let Some(first) = doc.graph_sheets.first()
        {
            selected.push(first.id.clone());
        }
        self.target_graph_id = selected.first().cloned();
        self.target_graph_ids = selected;
        self.clone_palette = true;
        self.clone_frame_and_axes = true;
        self.clone_error_bars_and_legend = true;
        self.clone_marks_and_annotations = true;
        self.reset_target_overrides = false;

        self.refresh_current_project_donors();
    }

    fn refresh_current_project_donors(&mut self) {
        self.donor_candidates = if let [single] = self.target_graph_ids.as_slice() {
            self.target_candidates.iter().filter(|(id, _)| id != single).cloned().collect()
        } else {
            let (mut non_targets, in_targets): (Vec<_>, Vec<_>) =
                self.target_candidates.iter().cloned().partition(|(id, _)| !self.target_graph_ids.contains(id));
            non_targets.extend(in_targets);
            non_targets
        };
        self.donor_graph_id = self.donor_candidates.first().map(|(id, _)| id.clone());
    }

    /// Switch back to donor graphs from the current project.
    pub fn use_current_project(&mut self, doc: &ProjectDocument) {
        self.donor_source_external = false;
        self.donor_path = None;
        self.donor_error = None;
        self.donor_load_seq = self.donor_load_seq.wrapping_add(1);
        self.external_donor_specs.clear();
        self.target_candidates = doc.graph_sheets.iter().map(|g| (g.id.clone(), g.title.clone())).collect();
        self.refresh_current_project_donors();
    }

    /// Populate cached external donor graph candidates and their specs loaded from `path` (read-only).
    pub fn set_external_donors(&mut self, path: String, graphs: Vec<(SheetId, String, GraphSpec)>) {
        self.donor_source_external = true;
        self.donor_path_draft = path.clone();
        self.donor_path = Some(path);
        self.donor_error = None;
        self.donor_load_seq = self.donor_load_seq.wrapping_add(1);
        self.donor_candidates = graphs.iter().map(|(id, title, _)| (id.clone(), title.clone())).collect();
        self.external_donor_specs = graphs.into_iter().map(|(id, _, spec)| (id, spec)).collect();
        self.donor_graph_id = self.donor_candidates.first().map(|(id, _)| id.clone());
    }

    /// Record a failed external donor file load.
    pub fn set_external_error(&mut self, path: String, error: String) {
        self.donor_source_external = true;
        self.donor_path_draft = path;
        self.donor_path = None;
        self.donor_load_seq = self.donor_load_seq.wrapping_add(1);
        self.donor_candidates.clear();
        self.external_donor_specs.clear();
        self.donor_graph_id = None;
        self.donor_error = Some(error);
    }

    fn resolve_donor_spec<'a>(&'a self, doc: &'a ProjectDocument) -> Option<&'a GraphSpec> {
        let donor_id = self.donor_graph_id.as_ref()?;
        if self.donor_path.is_some() {
            self.external_donor_specs.iter().find(|(id, _)| id == donor_id).map(|(_, spec)| spec)
        } else {
            doc.graph_sheet(donor_id).map(|gs| &gs.spec)
        }
    }

    /// Return the currently toggled four-group copy switches (`F6.1`).
    #[must_use]
    pub const fn style_copy_groups(&self) -> curvebook_doc::StyleCopyGroups {
        curvebook_doc::StyleCopyGroups {
            palette: self.clone_palette,
            frame_and_axes: self.clone_frame_and_axes,
            error_bars_and_legend: self.clone_error_bars_and_legend,
            marks_and_annotations: self.clone_marks_and_annotations,
        }
    }

    /// Preview the styled [`GraphSpec`] without mutating target data bindings.
    #[must_use]
    pub fn preview_applied_spec(&self, doc: &ProjectDocument) -> Option<GraphSpec> {
        let target = doc.graph_sheet(self.target_graph_id.as_ref()?)?;
        let donor_spec = self.resolve_donor_spec(doc)?;
        let mut preview = target.spec.clone();
        let _ = preview.apply_style_from_with_reset(donor_spec, self.style_copy_groups(), self.reset_target_overrides);
        Some(preview)
    }

    /// Preview how many target series- and element-level overrides will be preserved across
    /// the currently selected target graph(s) (`F6.1`).
    #[must_use]
    pub fn preview_preserved_override_count(&self, doc: &ProjectDocument) -> usize {
        let Some(donor_id) = self.donor_graph_id.as_ref() else {
            return 0;
        };
        let Some(donor_spec) = self.resolve_donor_spec(doc) else {
            return 0;
        };
        let groups = self.style_copy_groups();
        let targets: Vec<&SheetId> = if !self.target_graph_ids.is_empty() {
            self.target_graph_ids.iter().collect()
        } else if let Some(tid) = self.target_graph_id.as_ref() {
            vec![tid]
        } else {
            Vec::new()
        };
        let is_batch = targets.len() > 1;
        let external = self.donor_path.is_some();
        let mut total: usize = 0;
        for tid in targets {
            if is_batch && !external && tid == donor_id {
                continue;
            }
            if let Some(target) = doc.graph_sheet(tid) {
                let mut preview = target.spec.clone();
                let outcome = preview.apply_style_from_selective(donor_spec, groups);
                total = total.saturating_add(outcome.preserved_override_count);
            }
        }
        total
    }

    /// Emit `graph.applyStyleFrom` command intent.
    #[must_use]
    pub fn commit_intent(&self) -> Option<ToolCommandIntent> {
        if self.donor_source_external && self.donor_path.as_deref() != Some(self.donor_path_draft.trim()) {
            return None;
        }
        let donor = self.donor_graph_id.as_ref()?;
        let mut payload = json!({
            "donor_sheet_id": donor.as_str(),
            "clone_palette": self.clone_palette,
            "clone_frame_and_axes": self.clone_frame_and_axes,
            "clone_error_bars_and_legend": self.clone_error_bars_and_legend,
            "clone_marks_and_annotations": self.clone_marks_and_annotations,
            "reset_target_overrides": self.reset_target_overrides,
        });
        let obj = payload.as_object_mut()?;
        if let Some(ref dp) = self.donor_path {
            obj.insert(String::from("donor_path"), json!(dp));
        }
        if self.target_graph_ids.len() > 1 {
            let target_ids: Vec<&str> = self.target_graph_ids.iter().map(SheetId::as_str).collect();
            obj.insert(String::from("target_sheet_ids"), json!(target_ids));
        } else {
            let target = self.target_graph_ids.first().or(self.target_graph_id.as_ref())?;
            obj.insert(String::from("sheet_id"), json!(target.as_str()));
        }
        Some(ToolCommandIntent::new("graph.applyStyleFrom", payload))
    }
}

/// Modal state for inserting or toggling a `GraphAnnotation::ModelEquation` callout (`QOL-16`).
///
/// Strictly equations-only: renders symbolic or substituted model equations from an existing
/// regression [`ResultSheet`](curvebook_doc::ResultSheet) without Compact Letter Display (CLD) or fit-statistic callouts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InsertModelEquationDialogState {
    pub graph_sheet_id: Option<SheetId>,
    pub result_sheet_id: Option<SheetId>,
    pub available_result_ids: Vec<SheetId>,
    pub data_set_index: usize,
    pub mode: EquationDisplayMode,
    pub font_size_pt: f64,
    pub bordered: bool,
    pub bounds_pt: RectPt,
    pub update_existing: bool,
    #[serde(skip)]
    pub open_session_seq: u64,
    #[serde(skip)]
    pub synced_existing: Option<(SheetId, usize, EquationDisplayMode, f64, bool, RectPt)>,
}

impl Default for InsertModelEquationDialogState {
    fn default() -> Self {
        Self {
            graph_sheet_id: None,
            result_sheet_id: None,
            available_result_ids: Vec::new(),
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            font_size_pt: 10.0,
            bordered: false,
            bounds_pt: RectPt::new(24.0, 24.0, 210.0, 42.0),
            update_existing: false,
            open_session_seq: 0,
            synced_existing: None,
        }
    }
}

impl InsertModelEquationDialogState {
    /// Discover equation-bearing regression result sheets and prefill existing annotation state.
    pub fn open_for_graph(&mut self, graph: &GraphSheet, doc: &ProjectDocument) {
        self.open_session_seq = self.open_session_seq.wrapping_add(1);
        self.graph_sheet_id = Some(graph.id.clone());
        self.available_result_ids = doc
            .result_sheets
            .iter()
            .filter(|rs| {
                matches!(
                    rs.analysis.kind,
                    AnalysisKind::NonlinearRegression(_)
                        | AnalysisKind::LinearRegression(_)
                        | AnalysisKind::PassingBablok(_)
                        | AnalysisKind::SimpleLogisticRegression(_)
                )
            })
            .map(|rs| rs.id.clone())
            .collect();
        if let Some(GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, mode, bounds_pt, font_size_pt, bordered }) =
            graph.spec.annotations.iter().find(|a| matches!(a, GraphAnnotation::ModelEquation { .. }))
        {
            self.result_sheet_id = Some(result_sheet_id.clone());
            self.data_set_index = *data_set_index;
            self.mode = *mode;
            self.bounds_pt = *bounds_pt;
            self.font_size_pt = *font_size_pt;
            self.bordered = *bordered;
            self.update_existing = true;
            self.synced_existing = Some((result_sheet_id.clone(), *data_set_index, *mode, *font_size_pt, *bordered, *bounds_pt));
        } else {
            let defaults = Self::default();
            self.data_set_index = defaults.data_set_index;
            self.mode = defaults.mode;
            self.bounds_pt = defaults.bounds_pt;
            self.font_size_pt = defaults.font_size_pt;
            self.bordered = defaults.bordered;
            self.update_existing = false;
            self.synced_existing = None;
            if self.result_sheet_id.as_ref().is_none_or(|id| !self.available_result_ids.contains(id)) {
                self.result_sheet_id = self.available_result_ids.first().cloned();
            }
        }
    }

    /// True when updating an already-present equation annotation whose fields are unchanged.
    #[must_use]
    pub fn is_unchanged_existing(&self) -> bool {
        self.update_existing
            && self.synced_existing.as_ref().is_some_and(|(rid, ds, m, sz, b, r)| {
                self.result_sheet_id.as_ref() == Some(rid)
                    && (self.data_set_index, self.mode, self.font_size_pt, self.bordered, self.bounds_pt) == (*ds, *m, *sz, *b, *r)
            })
    }

    /// Toggle draft display mode between `Substituted` (fitted parameters) and `Symbolic` (formula).
    pub fn toggle_mode(&mut self) -> EquationDisplayMode {
        self.mode = match self.mode {
            EquationDisplayMode::Substituted => EquationDisplayMode::Symbolic,
            EquationDisplayMode::Symbolic => EquationDisplayMode::Substituted,
        };
        self.mode
    }

    /// Emit `graph.addAnnotation` (`kind: "equation"`) or update an existing `ModelEquation` for
    /// the exact same `(result_sheet_id, data_set_index)` curve via `graph.setSpec` (`CB-1918`).
    #[must_use]
    pub fn commit_intent(&self, doc: Option<&ProjectDocument>) -> Option<ToolCommandIntent> {
        let graph_id = self.graph_sheet_id.as_ref()?;
        let res_id = self.result_sheet_id.as_ref()?;
        if self.update_existing
            && let Some(gs) = doc.and_then(|d| d.graph_sheet(graph_id))
            && let Some(idx) = gs.spec.annotations.iter().position(|ann| {
                matches!(
                    ann,
                    GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, .. }
                        if result_sheet_id == res_id && *data_set_index == self.data_set_index
                )
            })
        {
            let mut next_annotations = gs.spec.annotations.clone();
            if let Some(GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, mode, bounds_pt, font_size_pt, bordered }) =
                next_annotations.get_mut(idx)
            {
                *result_sheet_id = res_id.clone();
                *data_set_index = self.data_set_index;
                *mode = self.mode;
                *bounds_pt = self.bounds_pt;
                *font_size_pt = self.font_size_pt;
                *bordered = self.bordered;
                return Some(ToolCommandIntent::new("graph.setSpec", json!({ "sheet_id": graph_id.as_str(), "annotations": next_annotations })));
            }
        }
        Some(ToolCommandIntent::new(
            "graph.addAnnotation",
            json!({
                "sheet_id": graph_id.as_str(),
                "kind": "equation",
                "result_sheet_id": res_id.as_str(),
                "data_set_index": self.data_set_index,
                "mode": equation_display_mode_str(self.mode),
                "bounds_pt": self.bounds_pt,
                "font_size_pt": self.font_size_pt,
                "bordered": self.bordered,
            }),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ColumnTable, DataSheet, GraphKind, GraphSheet, LinearRegressionSpec, ProjectDocument, ResultSheet, ResultStatus,
        TableArchetype,
    };

    #[test]
    fn r9_16_insert_model_equation_toggles_modes_and_excludes_cld() {
        let mut doc = ProjectDocument::new("Eq Project").unwrap();
        let col = ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
        doc.add_data_sheet(DataSheet::new("data-1", "Raw", TableArchetype::Column(col)).unwrap()).unwrap();
        let res_spec = AnalysisSpec::new("res-lin", "data-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
        let mut res = ResultSheet::new(res_spec).unwrap();
        res.status = ResultStatus::UpToDate;
        doc.add_result_sheet(res).unwrap();
        let mut graph = GraphSheet::new_uninitialized_for_data("g-lin", doc.data_sheet(&"data-1".into()).unwrap()).unwrap();
        graph.initialized = true;
        graph.spec.kind = GraphKind::Xy;
        doc.add_graph_sheet(graph).unwrap();

        let mut dlg = InsertModelEquationDialogState::default();
        dlg.open_for_graph(doc.graph_sheet(&"g-lin".into()).unwrap(), &doc);
        assert_eq!(dlg.result_sheet_id.as_ref().map(SheetId::as_str), Some("res-lin"));
        assert_eq!(dlg.mode, EquationDisplayMode::Substituted);

        let insert_intent = dlg.commit_intent(Some(&doc)).expect("insert equation");
        assert_eq!(insert_intent.command_id, "graph.addAnnotation");
        assert_eq!(insert_intent.params["kind"], "equation");
        assert_eq!(insert_intent.params["mode"], "substituted");

        assert_eq!(dlg.toggle_mode(), EquationDisplayMode::Symbolic);
        // Simulate updating an already-present ModelEquation annotation via `graph.setSpec`.
        doc.graph_sheet_mut(&"g-lin".into()).unwrap().spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("res-lin"),
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(10.0, 10.0, 180.0, 36.0),
            font_size_pt: 10.0,
            bordered: false,
        });
        dlg.open_for_graph(doc.graph_sheet(&"g-lin".into()).unwrap(), &doc);
        assert!(dlg.update_existing);
        assert_eq!(dlg.toggle_mode(), EquationDisplayMode::Symbolic);
        let update_intent = dlg.commit_intent(Some(&doc)).expect("update equation");
        assert_eq!(update_intent.command_id, "graph.setSpec");
        let serialized = serde_json::to_string(&update_intent).unwrap();
        assert!(serialized.contains("\"ModelEquation\""));
        assert!(!serialized.contains("CompactLetterDisplay"));

        // Opening on a fresh graph without an equation resets custom settings to defaults.
        let fresh_graph = GraphSheet::new_uninitialized_for_data("g-fresh", doc.data_sheet(&"data-1".into()).unwrap()).unwrap();
        dlg.bounds_pt = RectPt::new(99.0, 88.0, 300.0, 60.0);
        dlg.font_size_pt = 16.0;
        dlg.bordered = true;
        dlg.data_set_index = 4;
        dlg.mode = EquationDisplayMode::Symbolic;
        dlg.open_for_graph(&fresh_graph, &doc);
        let defaults = InsertModelEquationDialogState::default();
        assert!(!dlg.update_existing);
        assert_eq!(dlg.data_set_index, defaults.data_set_index);
        assert_eq!(dlg.mode, defaults.mode);
        assert_eq!(dlg.bounds_pt, defaults.bounds_pt);
        assert_eq!(dlg.font_size_pt, defaults.font_size_pt);
        assert_eq!(dlg.bordered, defaults.bordered);
    }

    #[test]
    fn cld_commit_intent_always_includes_black_color() {
        let st = PairwiseComparisonsState {
            graph_sheet_id: Some(SheetId::new("g-1")),
            selected_result_sheet_id: Some(SheetId::new("r-1")),
            cld_enabled: true,
            cld_color: Rgba8::BLACK,
            ..PairwiseComparisonsState::default()
        };
        let intent = st.cld_commit_intent().expect("cld intent");
        assert_eq!(intent.params.get("color"), Some(&json!([0, 0, 0, 255])));
    }

    #[test]
    fn cb_1523_and_cb_1576_apply_style_external_draft_gating_and_load_seq() {
        let col = ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
        let ds = DataSheet::new("d-ext", "Ext Data", TableArchetype::Column(col)).unwrap();
        let spec = GraphSpec::default_for_data_sheet(&ds);
        let mut st = ApplyStyleFromState {
            target_graph_id: Some(SheetId::new("g-target")),
            target_graph_ids: vec![SheetId::new("g-target")],
            ..ApplyStyleFromState::default()
        };
        let seq0 = st.donor_load_seq;
        st.set_external_donors(String::from("/tmp/a.curvebook"), vec![(SheetId::new("g-1"), String::from("Graph 1"), spec.clone())]);
        let seq1 = st.donor_load_seq;
        assert_ne!(seq1, seq0);
        assert!(st.commit_intent().is_some());

        // Editing draft path without reloading must block commit_intent (CB-1523).
        st.donor_path_draft = String::from("/tmp/b.curvebook");
        assert!(st.commit_intent().is_none());

        // Reloading the same path with new contents still bumps donor_load_seq (CB-1576).
        st.set_external_donors(String::from("/tmp/a.curvebook"), vec![(SheetId::new("g-1"), String::from("Graph 1"), spec)]);
        assert_ne!(st.donor_load_seq, seq1);
        assert!(st.commit_intent().is_some());
    }

    #[test]
    fn cb_1918_insert_model_equation_never_overwrites_other_result_or_dataset() {
        let mut doc = ProjectDocument::new("Eq Multi").unwrap();
        let col = ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
        doc.add_data_sheet(DataSheet::new("data-1", "Raw", TableArchetype::Column(col)).unwrap()).unwrap();
        for rid in ["res-1", "res-2"] {
            let spec = AnalysisSpec::new(rid, "data-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
            let mut res = ResultSheet::new(spec).unwrap();
            res.status = ResultStatus::UpToDate;
            doc.add_result_sheet(res).unwrap();
        }
        let mut graph = GraphSheet::new_uninitialized_for_data("g-1", doc.data_sheet(&"data-1".into()).unwrap()).unwrap();
        graph.initialized = true;
        graph.spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("res-1"),
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(10.0, 10.0, 180.0, 36.0),
            font_size_pt: 10.0,
            bordered: false,
        });
        doc.add_graph_sheet(graph).unwrap();

        let mut dlg = InsertModelEquationDialogState::default();
        dlg.open_for_graph(doc.graph_sheet(&"g-1".into()).unwrap(), &doc);
        assert!(dlg.update_existing);

        // Switching to a second result sheet must ADD a new annotation instead of overwriting res-1.
        dlg.result_sheet_id = Some(SheetId::new("res-2"));
        let intent_res2 = dlg.commit_intent(Some(&doc)).expect("intent res-2");
        assert_eq!(intent_res2.command_id, "graph.addAnnotation");
        assert_eq!(intent_res2.params["result_sheet_id"], "res-2");

        // Switching to dataset 1 of res-1 must ALSO add a new annotation instead of overwriting dataset 0.
        dlg.result_sheet_id = Some(SheetId::new("res-1"));
        dlg.data_set_index = 1;
        let intent_ds1 = dlg.commit_intent(Some(&doc)).expect("intent ds-1");
        assert_eq!(intent_ds1.command_id, "graph.addAnnotation");
        assert_eq!(intent_ds1.params["data_set_index"], 1);
    }
}
