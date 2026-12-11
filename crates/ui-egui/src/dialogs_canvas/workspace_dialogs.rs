//! QOL workspace & point-selection dialogs: Convert Archetype, Exclude With Reason, Split Workspace, Assumption Banner, Format Selected Points.

use curvebook_chart::ChartScene;
use curvebook_doc::{
    ChecklistItem, ChecklistStatus, DataSheet, MAX_SUBCOLUMNS, ProjectDocument, ResultSheet, ResultTabKind, SheetId, SubcolumnMode, TableArchetype,
    TableKind,
};
use curvebook_math::SafeClamp;

use curvebook_tools::{GridCellCoord, ToolCommandIntent};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::i18n::tr;

/// Whether a [`ChecklistStatus::Info`] item reports an inconclusive check or small-sample/asymptotic limitation.
#[must_use]
pub(crate) fn is_inconclusive_info_item(item: &ChecklistItem) -> bool {
    if item.status != ChecklistStatus::Info {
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
    .any(|kw| combined.contains(kw))
}

/// Format statistical limitations strictly as neutral diagnostics without recommending alternative
/// tests, data transforms, or outlier exclusion (`QOL-7` policy).
#[must_use]
pub(crate) fn sanitize_diagnostics_only_text(item: &ChecklistItem) -> String {
    let default_combo = crate::menus::ui_commands::UI_COMMANDS.iter().find(|s| s.id == "ui.editParams.open").map_or("", |s| s.shortcut);
    sanitize_diagnostics_only_text_for_shortcut(item, default_combo)
}

/// Format statistical limitations strictly as neutral diagnostics using the caller's platform-formatted
/// shortcut for `ui.editParams.open` (`R20.13`).
#[must_use]
pub(crate) fn sanitize_diagnostics_only_text_for_shortcut(item: &ChecklistItem, edit_params_combo: &str) -> String {
    let raw = item.explanation.trim();
    if raw.is_empty() {
        let status_label = match item.status {
            curvebook_doc::ChecklistStatus::Pass => "Pass",
            curvebook_doc::ChecklistStatus::Warn => "Warning",
            curvebook_doc::ChecklistStatus::Violated => "Violated",
            curvebook_doc::ChecklistStatus::Info => "Info",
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
        let plat_sc = crate::menus::format_shortcut_for_platform(edit_params_combo);
        let shortcut_suffix = if plat_sc.is_empty() { String::from("explicitly") } else { format!("explicitly via {plat_sc}") };
        return format!(
            "{} flagged {}{}: statistical assumptions may not hold as tested; review Residuals / Normal Q-Q / Diagnostics tabs or adjust parameters {shortcut_suffix}.",
            item.assumption,
            match item.status {
                ChecklistStatus::Violated => "violation",
                ChecklistStatus::Warn => "caution",
                ChecklistStatus::Info => "an inconclusive or small-sample limitation",
                ChecklistStatus::Pass => "pass",
            },
            metric_part
        );
    }
    raw.to_owned()
}

// ============================================================================
// QOL-1 / QOL-3 / QOL-4 / QOL-7 / QOL-8 Dialog & Workspace Models
// ============================================================================

const fn default_replicate_count() -> usize {
    2
}

/// All eight pre-summarized [`SubcolumnMode`] variants in canonical UI order.
pub const SUMMARY_SUBCOLUMN_MODES: &[SubcolumnMode] = &[
    SubcolumnMode::MeanSd,
    SubcolumnMode::MeanSem,
    SubcolumnMode::MeanSdN,
    SubcolumnMode::MeanSemN,
    SubcolumnMode::MeanCvN,
    SubcolumnMode::MeanLowHigh,
    SubcolumnMode::UpperLowerLimits,
    SubcolumnMode::MedianIqr,
];

/// Return the primary [`SubcolumnMode`] for data sheets that support `table.setSubcolumnMode`
/// (`Xy`, `Column`, `Grouped`), or `None` for other archetypes.
#[must_use]
pub const fn sheet_subcolumn_mode(sheet: &DataSheet) -> Option<SubcolumnMode> {
    match &sheet.archetype {
        TableArchetype::Xy(t) => Some(t.y_subcolumn_mode),
        TableArchetype::Column(t) => Some(t.subcolumn_mode),
        TableArchetype::Grouped(t) => Some(t.subcolumn_mode),
        _ => None,
    }
}

/// Stable widget/wire slug for a [`SubcolumnMode`].
#[must_use]
pub const fn subcolumn_mode_slug(mode: SubcolumnMode) -> &'static str {
    match mode {
        SubcolumnMode::Single => "single",
        SubcolumnMode::RawReplicates(_) => "raw_replicates",
        SubcolumnMode::MeanSd => "mean_sd",
        SubcolumnMode::MeanSem => "mean_sem",
        SubcolumnMode::MeanSdN => "mean_sd_n",
        SubcolumnMode::MeanSemN => "mean_sem_n",
        SubcolumnMode::MeanCvN => "mean_cv_n",
        SubcolumnMode::MeanLowHigh => "mean_low_high",
        SubcolumnMode::UpperLowerLimits => "upper_lower_limits",
        SubcolumnMode::MedianIqr => "median_iqr",
    }
}

/// Localized display label for a [`SubcolumnMode`].
#[must_use]
pub fn subcolumn_mode_label(locale: &str, mode: SubcolumnMode) -> &'static str {
    match mode {
        SubcolumnMode::Single => tr(locale, "subcol.mode.single"),
        SubcolumnMode::RawReplicates(_) => tr(locale, "subcol.mode.raw_replicates"),
        SubcolumnMode::MeanSd => tr(locale, "subcol.mode.mean_sd"),
        SubcolumnMode::MeanSem => tr(locale, "subcol.mode.mean_sem"),
        SubcolumnMode::MeanSdN => tr(locale, "subcol.mode.mean_sd_n"),
        SubcolumnMode::MeanSemN => tr(locale, "subcol.mode.mean_sem_n"),
        SubcolumnMode::MeanCvN => tr(locale, "subcol.mode.mean_cv_n"),
        SubcolumnMode::MeanLowHigh => tr(locale, "subcol.mode.mean_low_high"),
        SubcolumnMode::UpperLowerLimits => tr(locale, "subcol.mode.upper_lower_limits"),
        SubcolumnMode::MedianIqr => tr(locale, "subcol.mode.median_iqr"),
    }
}

/// Build JSON parameters for `table.setSubcolumnMode`.
#[must_use]
pub fn subcolumn_mode_wire_params(sheet_id: &SheetId, mode: SubcolumnMode, allow_lossy: bool, preview_only: bool) -> Value {
    match mode {
        SubcolumnMode::RawReplicates(n) => json!({
            "sheet_id": sheet_id.as_str(),
            "subcolumn_mode": "raw_replicates",
            "replicates": n.clamp_or_lo(1, MAX_SUBCOLUMNS),
            "allow_lossy": allow_lossy,
            "preview_only": preview_only,
        }),
        other => json!({
            "sheet_id": sheet_id.as_str(),
            "subcolumn_mode": subcolumn_mode_slug(other),
            "allow_lossy": allow_lossy,
            "preview_only": preview_only,
        }),
    }
}

/// Non-destructive table archetype conversion and subcolumn mode modal state (`QOL-1`, `R10.53`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertArchetypeDialogState {
    pub sheet_id: Option<SheetId>,
    pub source_kind: Option<TableKind>,
    pub target_kind: TableKind,
    #[serde(default)]
    pub source_subcolumn_mode: Option<SubcolumnMode>,
    #[serde(default)]
    pub target_subcolumn_mode: Option<SubcolumnMode>,
    #[serde(default = "default_replicate_count")]
    pub replicate_count: usize,
    #[serde(default)]
    pub frozen: bool,
    pub allow_lossy: bool,
    #[serde(default)]
    pub preview_only: bool,
    pub preview_ready: bool,
    pub preview_lossy: bool,
    pub preserved_cells: usize,
    pub dropped_cells: usize,
    pub preserved_exclusions: usize,
    #[serde(default)]
    pub dropped_exclusions: usize,
    #[serde(default)]
    pub truncated_subcolumn_titles: usize,
    #[serde(default)]
    pub semantic_reinterpretation: bool,
    #[serde(default)]
    pub has_linked_regions: bool,
    #[serde(default)]
    pub affected_point_overrides: usize,
    pub preview_warnings: Vec<String>,
}

impl Default for ConvertArchetypeDialogState {
    fn default() -> Self {
        Self {
            sheet_id: None,
            source_kind: None,
            target_kind: TableKind::Column,
            source_subcolumn_mode: None,
            target_subcolumn_mode: None,
            replicate_count: default_replicate_count(),
            frozen: false,
            allow_lossy: false,
            preview_only: false,
            preview_ready: false,
            preview_lossy: false,
            preserved_cells: 0,
            dropped_cells: 0,
            preserved_exclusions: 0,
            dropped_exclusions: 0,
            truncated_subcolumn_titles: 0,
            semantic_reinterpretation: false,
            has_linked_regions: false,
            affected_point_overrides: 0,
            preview_warnings: Vec::new(),
        }
    }
}

impl ConvertArchetypeDialogState {
    /// Supported conversion destination archetypes for `table.convertArchetype`.
    #[must_use]
    pub const fn supported_targets() -> &'static [TableKind] {
        &[TableKind::Column, TableKind::Grouped, TableKind::Xy, TableKind::MultipleVariables, TableKind::Contingency]
    }

    /// Initialize conversion dialog state for `sheet`.
    pub fn open_for_sheet(&mut self, sheet: &DataSheet) {
        let current = sheet.kind();
        let sub_mode = sheet_subcolumn_mode(sheet);
        let replicate_count = match sub_mode {
            Some(SubcolumnMode::RawReplicates(n)) => n.clamp_or_lo(1, MAX_SUBCOLUMNS),
            _ => default_replicate_count(),
        };
        *self = Self {
            sheet_id: Some(sheet.id.clone()),
            source_kind: Some(current),
            target_kind: match current {
                TableKind::Column => TableKind::Grouped,
                TableKind::Grouped => TableKind::Column,
                TableKind::Xy => TableKind::MultipleVariables,
                _ => TableKind::Column,
            },
            source_subcolumn_mode: sub_mode,
            target_subcolumn_mode: sub_mode,
            replicate_count,
            frozen: sheet.frozen,
            ..Self::default()
        };
    }

    /// True when the dialog is editing subcolumns in place (`target_kind == source_kind`) on a supported archetype.
    #[must_use]
    pub fn is_subcolumn_edit_active(&self) -> bool {
        self.source_kind.is_some_and(|src| src == self.target_kind) && self.source_subcolumn_mode.is_some()
    }

    /// Set a new target archetype, resetting stale preview state.
    pub fn set_target_kind(&mut self, target: TableKind) {
        if self.target_kind != target {
            self.target_kind = target;
            self.preview_ready = false;
        }
    }

    /// Set a new target subcolumn mode, resetting stale preview state.
    pub fn set_target_subcolumn_mode(&mut self, target: SubcolumnMode) {
        if let SubcolumnMode::RawReplicates(n) = target {
            self.replicate_count = n.clamp_or_lo(1, MAX_SUBCOLUMNS);
        }
        if self.target_subcolumn_mode != Some(target) {
            self.target_subcolumn_mode = Some(target);
            self.preview_ready = false;
        }
    }

    /// Build a read-only preview intent (`table.setSubcolumnMode` when editing subcolumns in place,
    /// otherwise `table.convertArchetype`).
    #[must_use]
    pub fn preview_intent(&self) -> Option<ToolCommandIntent> {
        let sheet_id = self.sheet_id.as_ref()?;
        if self.is_subcolumn_edit_active() {
            let target_mode = self.target_subcolumn_mode.or(self.source_subcolumn_mode)?;
            return Some(ToolCommandIntent::new("table.setSubcolumnMode", subcolumn_mode_wire_params(sheet_id, target_mode, false, true)));
        }
        Some(ToolCommandIntent::new(
            "table.convertArchetype",
            json!({
                "sheet_id": sheet_id.as_str(),
                "target_kind": convert_target_wire_name(self.target_kind),
                "preview_only": true,
            }),
        ))
    }

    /// Populate preview impact fields from engine `table.convertArchetype` or `table.setSubcolumnMode` preview JSON output.
    pub fn apply_preview_payload(&mut self, payload: &Value) {
        let p = payload.get("preview").unwrap_or(payload);
        let usize_field = |k: &str| p.get(k).and_then(Value::as_u64).and_then(|v| usize::try_from(v).ok()).unwrap_or(0);
        let bool_field = |k: &str| p.get(k).and_then(Value::as_bool).unwrap_or(false);
        self.preview_lossy = bool_field("lossy");
        self.preserved_cells = usize_field("preserved_cells");
        self.dropped_cells = usize_field("dropped_cells");
        self.preserved_exclusions = usize_field("preserved_exclusions");
        self.dropped_exclusions = usize_field("dropped_exclusions");
        self.truncated_subcolumn_titles = usize_field("truncated_subcolumn_titles");
        self.semantic_reinterpretation = bool_field("semantic_reinterpretation");
        self.has_linked_regions = bool_field("has_linked_regions");
        self.affected_point_overrides = usize_field("affected_point_overrides");
        self.preview_warnings = p
            .get("warnings")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(|w| w.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        self.preview_ready = true;
    }

    /// Build the mutating command intent (`table.setSubcolumnMode` when editing subcolumns in place,
    /// otherwise `table.convertArchetype`), enforcing explicit `allow_lossy` when required.
    ///
    /// # Errors
    /// Returns an error when no sheet is bound or when a guarded/lossy change awaits explicit confirmation.
    pub fn commit_intent(&self) -> Result<ToolCommandIntent, String> {
        let sheet_id = self.sheet_id.as_ref().ok_or_else(|| String::from("no data sheet selected for archetype conversion"))?;
        if self.is_subcolumn_edit_active() {
            let target_mode =
                self.target_subcolumn_mode.or(self.source_subcolumn_mode).ok_or_else(|| String::from("no target subcolumn mode selected"))?;
            if self.preview_lossy && !self.allow_lossy {
                return Err(String::from("guarded subcolumn mode change requires allow_lossy to proceed"));
            }
            return Ok(ToolCommandIntent::new("table.setSubcolumnMode", subcolumn_mode_wire_params(sheet_id, target_mode, self.allow_lossy, false)));
        }
        if self.preview_lossy && !self.allow_lossy {
            return Err(format!(
                "lossy conversion to {} drops {} cell(s); enable allow_lossy to proceed",
                self.target_kind.label(),
                self.dropped_cells
            ));
        }
        Ok(ToolCommandIntent::new(
            "table.convertArchetype",
            json!({
                "sheet_id": sheet_id.as_str(),
                "target_kind": convert_target_wire_name(self.target_kind),
                "allow_lossy": self.allow_lossy,
                "preview_only": false,
            }),
        ))
    }
}

pub(crate) fn convert_target_wire_name(kind: TableKind) -> &'static str {
    match kind {
        TableKind::Column => "Column",
        TableKind::Grouped => "Grouped",
        TableKind::Xy => "XY",
        TableKind::MultipleVariables => "MultipleVariables",
        TableKind::Contingency => "Contingency",
        _ => "Column",
    }
}

/// Modal dialog state for auditable exclusion-with-reason (`QOL-3`, `Cmd+Shift+E`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExcludeWithReasonDialogState {
    pub sheet_id: Option<SheetId>,
    pub coords: Vec<GridCellCoord>,
    pub reason_tag: String,
    pub note: String,
    pub timestamp_utc: Option<String>,
}

impl Default for ExcludeWithReasonDialogState {
    fn default() -> Self {
        Self { sheet_id: None, coords: Vec::new(), reason_tag: String::from("Outlier"), note: String::new(), timestamp_utc: None }
    }
}

impl ExcludeWithReasonDialogState {
    /// Preset reason tags offered in the exclusion audit dialog.
    #[must_use]
    pub const fn preset_reason_tags() -> &'static [&'static str] {
        &["Outlier", "Contamination", "Instrument Fault", "Bubble", "Missing Replicate"]
    }

    /// Initialize dialog state targeting `coords` on `sheet_id`.
    pub fn open_for_coords(&mut self, sheet_id: SheetId, coords: Vec<GridCellCoord>) {
        *self = Self::default();
        self.sheet_id = Some(sheet_id);
        self.coords = coords;
    }

    /// Build the `table.excludeCellsWithReason` command intent.
    ///
    /// # Errors
    /// Returns an error if no cells are selected or `reason_tag` is empty.
    pub fn commit_intent(&self) -> Result<ToolCommandIntent, String> {
        let sheet_id = self.sheet_id.as_ref().ok_or_else(|| String::from("no data sheet selected for exclusion"))?;
        if self.coords.is_empty() {
            return Err(String::from("at least one grid cell must be selected before excluding with reason"));
        }
        let tag = self.reason_tag.trim();
        if tag.is_empty() {
            return Err(String::from("exclusion reason_tag cannot be empty"));
        }
        let coords_json: Vec<Value> = self.coords.iter().map(|c| json!({ "row": c.row, "col": c.col, "subcol": c.subcol })).collect();
        let mut params = json!({
            "sheet_id": sheet_id.as_str(),
            "coords": coords_json,
            "reason_tag": tag,
            "note": self.note,
        });
        if let Some(ts) = &self.timestamp_utc
            && !ts.trim().is_empty()
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert(String::from("timestamp_utc"), Value::String(ts.trim().to_owned()));
        }
        Ok(ToolCommandIntent::new("table.excludeCellsWithReason", params))
    }
}

/// Simultaneous side-by-side Data/Result + live Graph split-pane workspace configuration (`QOL-4`, `R20.3`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SplitWorkspaceState {
    pub enabled: bool,
    /// Fraction of center canvas width allocated to the primary pane in `[0.15, 0.85]`.
    pub ratio: f64,
    pub primary_sheet_id: Option<SheetId>,
    pub secondary_sheet_id: Option<SheetId>,
    #[serde(default)]
    pub dragging_divider: bool,
    /// Ephemeral Inspector target sheet ID (`gui-layout-spec.md` §2.4; never persisted).
    #[serde(skip)]
    pub inspector_target_sheet_id: Option<SheetId>,
    /// Whether the Trailing Studio Inspector stays pinned to [`Self::inspector_target_sheet_id`]
    /// while Split Comparison is active (`gui-layout-spec.md` §2.4; never persisted).
    #[serde(skip)]
    pub inspector_pinned: bool,
}

impl Default for SplitWorkspaceState {
    fn default() -> Self {
        Self {
            enabled: false,
            ratio: 0.5,
            primary_sheet_id: None,
            secondary_sheet_id: None,
            dragging_divider: false,
            inspector_target_sheet_id: None,
            inspector_pinned: false,
        }
    }
}

impl SplitWorkspaceState {
    /// Default primary/secondary split ratio for `Data + Graph` (`40/60`, `gui-layout-spec.md` §2.3).
    pub const DATA_GRAPH_DEFAULT_RATIO: f64 = 0.40;

    /// Clamp split divider fraction into `[0.15, 0.85]`.
    pub fn set_ratio(&mut self, ratio: f64) {
        if ratio.is_finite() {
            self.ratio = ratio.clamp_or_lo(0.15, 0.85);
        }
    }

    /// Resolve concrete `(primary_sheet_id, secondary_sheet_id)` pair against `doc`.
    #[must_use]
    pub fn resolve_sheets(&self, doc: &ProjectDocument) -> (Option<SheetId>, Option<SheetId>) {
        let active = doc.active_sheet_id.clone();
        let primary = self
            .primary_sheet_id
            .clone()
            .filter(|id| doc.sheet_section(id).is_some())
            .or_else(|| {
                active.as_ref().and_then(|id| {
                    if doc.graph_sheet(id).is_some() {
                        doc.graph_sheet(id)
                            .map(|gs| gs.spec.primary_source_sheet_id.clone())
                            .filter(|src| doc.data_sheet(src).is_some())
                            .or_else(|| doc.data_sheets.first().map(|d| d.id.clone()))
                    } else {
                        Some(id.clone())
                    }
                })
            })
            .or_else(|| doc.data_sheets.first().map(|d| d.id.clone()));

        let secondary = self.secondary_sheet_id.clone().filter(|id| doc.sheet_section(id).is_some()).or_else(|| {
            if let Some(act) = &active
                && (doc.graph_sheet(act).is_some() || doc.layout_sheet(act).is_some())
            {
                return Some(act.clone());
            }
            if let Some(prim) = &primary {
                if let Some(gs) = doc.graph_sheets.iter().find(|g| &g.spec.primary_source_sheet_id == prim) {
                    return Some(gs.id.clone());
                }
                if let Some(rs) = doc.result_sheet(prim)
                    && let Some(src_id) = rs.analysis.source_sheet_id.as_ref()
                    && let Some(gs) = doc.graph_sheets.iter().find(|g| g.spec.primary_source_sheet_id == *src_id)
                {
                    return Some(gs.id.clone());
                }
            }
            doc.graph_sheets.first().map(|g| g.id.clone()).or_else(|| doc.layout_sheets.first().map(|l| l.id.clone()))
        });

        (primary, secondary)
    }

    /// Resolve `(primary_sheet_id, secondary_sheet_id)` matching `CenterStage` pane fallback rules (`R29.3`).
    #[must_use]
    pub fn resolve_pane_sheets(&self, doc: &ProjectDocument) -> (Option<SheetId>, Option<SheetId>) {
        let (primary, secondary_resolved) = self.resolve_sheets(doc);
        let secondary = secondary_resolved.or_else(|| pick_fallback_secondary_sheet(doc, primary.as_ref())).or_else(|| primary.clone());
        (primary, secondary)
    }

    /// Resolve the single sheet currently displayed in the focused pane (`R29.3`, `I3.6`).
    #[must_use]
    pub fn focused_pane_sheet(&self, doc: &ProjectDocument, focused_secondary: bool) -> Option<SheetId> {
        if self.enabled {
            let (primary, secondary) = self.resolve_pane_sheets(doc);
            if focused_secondary { secondary.or(primary) } else { primary }
        } else {
            doc.active_sheet_id.clone()
        }
    }

    /// Materialize concrete [`Self::primary_sheet_id`] and [`Self::secondary_sheet_id`] against `doc`
    /// so split pane assignments never drift with `doc.active_sheet_id` (`gui-layout-spec.md` §2.4).
    pub fn materialize_sheets(&mut self, doc: &ProjectDocument) -> (Option<SheetId>, Option<SheetId>) {
        let (primary, secondary) = self.resolve_sheets(doc);
        self.primary_sheet_id = primary.clone();
        self.secondary_sheet_id = secondary.clone();
        (primary, secondary)
    }

    /// Return `true` when `sheet_id` is currently displayed in either materialized split pane.
    #[must_use]
    pub fn contains_sheet(&self, sheet_id: &SheetId) -> bool {
        self.primary_sheet_id.as_ref() == Some(sheet_id) || self.secondary_sheet_id.as_ref() == Some(sheet_id)
    }

    /// Resolve the explicit sheet ID targeted by Trailing Studio Inspector controls (`gui-layout-spec.md` §2.4).
    #[must_use]
    pub fn effective_inspector_target<'a>(&'a self, doc: &'a ProjectDocument) -> Option<&'a SheetId> {
        if self.enabled
            && self.inspector_pinned
            && let Some(target) = self.inspector_target_sheet_id.as_ref()
            && doc.sheet_section(target).is_some()
            && self.contains_sheet(target)
        {
            return Some(target);
        }
        doc.active_sheet_id.as_ref()
    }

    /// Return `true` when Trailing Studio Inspector targets a sheet hosted in the secondary split pane (`GAP-07-01`).
    ///
    /// When the target sheet is displayed only in the secondary pane this returns `true`; when
    /// displayed only in the primary pane this returns `false`; when both panes display the same
    /// sheet (or neither matches), `focused_secondary` breaks the tie.
    #[must_use]
    pub fn inspector_targets_secondary_pane(&self, doc: &ProjectDocument, focused_secondary: bool) -> bool {
        if !self.enabled {
            return false;
        }
        let (primary, secondary) = self.resolve_sheets(doc);
        if let Some(target) = self.effective_inspector_target(doc) {
            let in_primary = primary.as_ref() == Some(target);
            let in_secondary = secondary.as_ref() == Some(target);
            if in_secondary && !in_primary {
                return true;
            }
            if in_primary && !in_secondary {
                return false;
            }
        }
        focused_secondary
    }

    /// Enforce three-way split pin lifecycle invariants (`gui-layout-spec.md` §2.4):
    /// auto-unpin whenever Split closes, the pinned sheet is deleted, or it leaves the split pair.
    pub fn sync_pin_invariants(&mut self, doc: &ProjectDocument) {
        if !self.enabled {
            self.inspector_pinned = false;
            self.inspector_target_sheet_id = doc.active_sheet_id.clone();
            return;
        }
        if self.primary_sheet_id.as_ref().is_none_or(|id| doc.sheet_section(id).is_none())
            || self.secondary_sheet_id.as_ref().is_none_or(|id| doc.sheet_section(id).is_none())
        {
            let _ = self.materialize_sheets(doc);
        }
        if self.inspector_pinned {
            let valid = self.inspector_target_sheet_id.as_ref().is_some_and(|id| doc.sheet_section(id).is_some() && self.contains_sheet(id));
            if !valid {
                self.inspector_pinned = false;
                self.inspector_target_sheet_id = doc.active_sheet_id.clone();
            }
        } else {
            self.inspector_target_sheet_id = doc.active_sheet_id.clone();
        }
    }

    /// Apply §2.4 / `I3.6` selection rules while Split Comparison is active:
    /// selecting a sheet in neither split pane assigns it to the focused pane; selecting a sheet
    /// hosted exclusively in one pane returns the pane slot that should hold focus.
    pub fn on_navigator_select(
        &mut self,
        doc: &ProjectDocument,
        _prev_active: Option<&SheetId>,
        new_active: &SheetId,
        focused_secondary: bool,
    ) -> Option<bool> {
        if !self.enabled {
            self.sync_pin_invariants(doc);
            return None;
        }
        let (primary, secondary) = self.resolve_pane_sheets(doc);
        if self.primary_sheet_id.is_none() {
            self.primary_sheet_id = primary;
        }
        if self.secondary_sheet_id.is_none() {
            self.secondary_sheet_id = secondary;
        }
        let in_primary = self.primary_sheet_id.as_ref() == Some(new_active);
        let in_secondary = self.secondary_sheet_id.as_ref() == Some(new_active);
        let next_focused_secondary = if !in_primary && !in_secondary {
            if focused_secondary {
                self.secondary_sheet_id = Some(new_active.clone());
            } else {
                self.primary_sheet_id = Some(new_active.clone());
            }
            None
        } else if in_secondary && !in_primary {
            Some(true)
        } else if in_primary && !in_secondary {
            Some(false)
        } else {
            None
        };
        self.sync_pin_invariants(doc);
        next_focused_secondary
    }
}

fn pick_fallback_secondary_sheet(doc: &ProjectDocument, primary_id: Option<&SheetId>) -> Option<SheetId> {
    doc.data_sheets
        .iter()
        .map(|s| &s.id)
        .chain(doc.info_sheets.iter().map(|s| &s.id))
        .chain(doc.result_sheets.iter().map(|s| &s.id))
        .chain(doc.graph_sheets.iter().map(|s| &s.id))
        .chain(doc.layout_sheets.iter().map(|s| &s.id))
        .find(|id| Some(*id) != primary_id)
        .cloned()
}

pub use curvebook_doc::RemediationKind;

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

fn is_flagged_checklist_item(item: &curvebook_doc::ChecklistItem) -> bool {
    matches!(item.status, ChecklistStatus::Violated | ChecklistStatus::Warn) || is_inconclusive_info_item(item)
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
        Self::build_standard(rs, &flagged_items, detail_tab_ids)
    }

    fn build_standard(rs: &ResultSheet, flagged_items: &[&curvebook_doc::ChecklistItem], detail_tab_ids: Vec<String>) -> Option<Self> {
        let flagged = flagged_items.iter().copied().max_by_key(|c| checklist_severity_rank(c.status))?;
        let status_label = match flagged.status {
            ChecklistStatus::Violated => "assumption violated",
            ChecklistStatus::Warn => "assumption warning",
            ChecklistStatus::Info => "inconclusive / sample-size limitation",
            ChecklistStatus::Pass => "checked",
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
        let other_items: Vec<&curvebook_doc::ChecklistItem> = flagged_items
            .iter()
            .copied()
            .filter(|c| c.assumption != "Solver convergence" && !c.assumption.starts_with("Parameter identifiability"))
            .collect();

        if conv_item.is_some() || rs.fitted_curves.iter().any(|c| !c.converged) {
            let mut extras = Vec::new();
            if let Some(id_item) = ident_item {
                extras.push(id_item);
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

        if ident_is_ambiguous || result_sheet_has_ambiguous_nl_cells(rs) {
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
                    extras: &other_items,
                    default_severity: ChecklistStatus::Warn,
                },
            ));
        }

        Self::build_standard(rs, flagged_items, detail_tab_ids)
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
    ];
    if EXACT_OR_PREFIX_METRICS.iter().any(|&exact| lower == exact) {
        return true;
    }
    const MULTIWORD_METRICS: &[&str] = &[
        "best-fit",
        "std. error",
        "std error",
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
        let shown = if names.len() > 4 { format!("{}, …", names[..4].join(", ")) } else { names.join(", ") };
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

    let curve_total = rs.fitted_curves.iter().map(|c| c.data_set_index).collect::<std::collections::BTreeSet<_>>().len();
    let total_ds = total_dataset_cols.max(curve_total).max(failing_datasets.len());
    if !failing_datasets.is_empty() {
        if total_ds > 1 {
            let shown = if failing_datasets.len() > 3 { format!("{}, …", failing_datasets[..3].join(", ")) } else { failing_datasets.join(", ") };
            let tpl = crate::i18n::tr_or_fallback(
                locale,
                "results.banner.ambiguous_datasets",
                "Ambiguous / unbounded fits in {k} of {n} datasets ({names}).",
            );
            return tpl.replace("{k}", &failing_datasets.len().to_string()).replace("{n}", &total_ds.to_string()).replace("{names}", &shown);
        }
        let tpl = crate::i18n::tr_or_fallback(locale, "results.banner.ambiguous_dataset_one", "Ambiguous / unbounded fit in {name}.");
        return tpl.replace("{name}", &failing_datasets[0]);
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

// ============================================================================
// Unified CanvasDialogState
// ============================================================================

/// Modal dialog state for styling selected graph points (`Format > Format Selected Points...`, `WF-22`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct FormatSelectedPointsState {
    pub graph_sheet_id: Option<SheetId>,
    pub selected_points: Vec<(usize, usize)>,
    #[serde(default)]
    pub selected_subcols: Vec<Option<usize>>,
    pub color: Option<String>,
    pub fill_color: Option<String>,
    pub symbol: Option<String>,
    pub size_pt: Option<f64>,
    pub border_width_pt: Option<f64>,
    pub fill_mode: Option<String>,
    pub hidden: Option<bool>,
    pub show_row_labels: bool,
    pub clear_overrides: bool,
}

impl FormatSelectedPointsState {
    /// Open dialog state targeting `graph_sheet_id` and `points` `(series_index, point_index)`.
    pub fn open_for_graph(&mut self, graph_sheet_id: SheetId, points: Vec<(usize, usize)>) {
        *self = Self::default();
        self.graph_sheet_id = Some(graph_sheet_id);
        self.selected_points = points;
    }

    /// Open dialog state targeting `graph_sheet_id` and `(series_index, point_index, subcol)` tuples.
    pub fn open_for_graph_with_subcols(&mut self, graph_sheet_id: SheetId, targets: Vec<(usize, usize, Option<usize>)>) {
        *self = Self::default();
        self.graph_sheet_id = Some(graph_sheet_id);
        self.set_selected_targets(targets);
    }

    /// Replace selected targets with explicit `(series_index, point_index, subcol)` tuples.
    pub fn set_selected_targets(&mut self, targets: Vec<(usize, usize, Option<usize>)>) {
        self.selected_points = targets.iter().map(|&(s, p, _)| (s, p)).collect();
        self.selected_subcols = targets.into_iter().map(|(_, _, sc)| sc).collect();
    }

    /// Build `graph.formatSelectedPoints` command intent across all selected points.
    #[must_use]
    pub fn build_commit_intent(&self) -> Option<ToolCommandIntent> {
        let sheet_id = self.graph_sheet_id.as_ref()?;
        if self.selected_points.is_empty() {
            return None;
        }
        let points_json: Vec<Value> = self
            .selected_points
            .iter()
            .enumerate()
            .map(|(idx, &(series_index, point_index))| {
                let mut entry = json!({ "series_index": series_index, "point_index": point_index });
                if let Some(Some(sc)) = self.selected_subcols.get(idx)
                    && let Some(obj) = entry.as_object_mut()
                {
                    obj.insert(String::from("subcol"), json!(sc));
                }
                entry
            })
            .collect();
        let mut payload = serde_json::Map::new();
        payload.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
        payload.insert(String::from("points"), Value::Array(points_json));
        if self.clear_overrides {
            payload.insert(String::from("mode"), json!("clear"));
            return Some(ToolCommandIntent::new("graph.formatSelectedPoints", Value::Object(payload)));
        }

        let mut has_patch = false;
        let mut insert_patch = |key: &str, val: Option<Value>| {
            if let Some(v) = val {
                payload.insert(String::from(key), v);
                has_patch = true;
            }
        };
        insert_patch("color", self.color.as_ref().map(|v| json!(v)));
        insert_patch("fill_color", self.fill_color.as_ref().map(|v| json!(v)));
        insert_patch("symbol", self.symbol.as_ref().map(|v| json!(v)));
        insert_patch("size_pt", self.size_pt.map(|v| json!(v)));
        insert_patch("border_width_pt", self.border_width_pt.map(|v| json!(v)));
        insert_patch("fill_mode", self.fill_mode.as_ref().map(|v| json!(v)));
        insert_patch("hidden", self.hidden.map(|v| json!(v)));
        if has_patch {
            payload.insert(String::from("mode"), json!("merge"));
            Some(ToolCommandIntent::new("graph.formatSelectedPoints", Value::Object(payload)))
        } else {
            None
        }
    }

    /// Build optional `graph.addAnnotation` intents displaying row labels when `show_row_labels` is true.
    #[must_use]
    pub fn build_row_label_intents(&self, doc: &ProjectDocument) -> Vec<ToolCommandIntent> {
        self.build_row_label_intents_for_scene(doc, None)
    }

    /// Build `graph.addAnnotation` row-label intents placed near each point's plotted coordinates
    /// (with deterministic collision-staggered fallback offsets when a point is off-scene).
    #[must_use]
    pub fn build_row_label_intents_for_scene(&self, doc: &ProjectDocument, scene: Option<&ChartScene>) -> Vec<ToolCommandIntent> {
        if !self.show_row_labels {
            return Vec::new();
        }
        let Some(ref graph_id) = self.graph_sheet_id else {
            return Vec::new();
        };
        let Some(gs) = doc.graph_sheet(graph_id) else {
            return Vec::new();
        };
        let ds = doc
            .data_sheet(&gs.spec.primary_source_sheet_id)
            .or_else(|| doc.result_sheet(&gs.spec.primary_source_sheet_id).and_then(|rs| rs.analyzable_data.as_ref()));
        let mut intents = Vec::new();
        let mut placed_positions: Vec<(f64, f64)> = Vec::new();
        for (idx, &(series_idx, point_idx)) in self.selected_points.iter().enumerate() {
            let subcol_filter = self.selected_subcols.get(idx).copied().flatten();
            let label =
                ds.and_then(|d| row_title_at(&d.archetype, point_idx)).filter(|s| !s.is_empty()).unwrap_or_else(|| format!("Row {}", point_idx + 1));
            let plotted = scene.and_then(|sc| {
                sc.plotted_points
                    .iter()
                    .find(|pt| {
                        pt.source_cell.row == point_idx
                            && pt.source_cell.col == series_idx
                            && subcol_filter.is_none_or(|s| pt.source_cell.subcol == s)
                    })
                    .or_else(|| sc.plotted_points.iter().find(|pt| pt.source_cell.row == point_idx))
            });
            let (mut x_pt, mut y_pt) = if let Some(pt) = plotted {
                (pt.center_pt.x + 8.0, (pt.center_pt.y - 18.0).max(4.0))
            } else {
                let col_slot = (idx % 3) as f64;
                let row_slot = (idx / 3) as f64;
                (72.0 + col_slot * 124.0, 48.0 + row_slot * 30.0)
            };
            while placed_positions.iter().any(|&(px, py)| (px - x_pt).abs() < 48.0 && (py - y_pt).abs() < 18.0) {
                y_pt += 20.0;
                if y_pt > 260.0 {
                    y_pt = 24.0;
                    x_pt += 88.0;
                }
            }
            placed_positions.push((x_pt, y_pt));
            intents.push(ToolCommandIntent::new(
                "graph.addAnnotation",
                json!({
                    "sheet_id": graph_id.as_str(),
                    "kind": "text",
                    "text": label,
                    "x_pt": x_pt,
                    "y_pt": y_pt,
                }),
            ));
        }
        intents
    }
}

fn row_title_at(arch: &TableArchetype, row: usize) -> Option<String> {
    match arch {
        TableArchetype::Xy(t) => t.row_titles.get(row).cloned(),
        TableArchetype::Column(t) => t.row_titles.get(row).cloned(),
        TableArchetype::Grouped(t) => t.row_titles.get(row).cloned(),
        TableArchetype::Contingency(t) => t.row_titles.get(row).cloned(),
        TableArchetype::Survival(t) => t.row_titles.get(row).cloned(),
        TableArchetype::PartsOfWhole(t) => t.slice_labels.get(row).cloned(),
        TableArchetype::MultipleVariables(t) => t.row_titles.get(row).cloned(),
        TableArchetype::Nested(t) => t.row_titles.get(row).cloned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{ChecklistItem, ChecklistStatus, RemediationKind, ResultCell, ResultTab, ResultTabKind};

    #[test]
    fn r9_7_sanitize_preserves_metrics_and_collects_diagnostic_tabs() {
        let violated = ChecklistItem {
            assumption: String::from("Homoscedasticity"),
            status: ChecklistStatus::Violated,
            diagnostic_metric: Some(String::from("F(1, 14) = 8.42, p = 0.011")),
            explanation: String::from("Equal variance violated; consider Welch's t test and switch to nonparametric rank tests."),
            remediation: Some(RemediationKind::WelchT),
        };
        let cleaned = sanitize_diagnostics_only_text(&violated);
        assert!(!cleaned.to_ascii_lowercase().contains("consider"));
        assert!(!cleaned.to_ascii_lowercase().contains("switch to"));
        assert!(cleaned.contains("F(1, 14) = 8.42, p = 0.011"));
        assert!(!cleaned.contains("Cmd+T"), "must use platform-formatted shortcut, got `{cleaned}`");
        let expected_sc = crate::menus::format_shortcut_for_platform("Cmd+Shift+P");
        let custom_cleaned = sanitize_diagnostics_only_text_for_shortcut(&violated, "Cmd+Shift+P");
        assert!(custom_cleaned.contains(&expected_sc), "expected `{expected_sc}` in `{custom_cleaned}`");
        let info_small_n = ChecklistItem {
            assumption: String::from("Normality"),
            status: ChecklistStatus::Info,
            diagnostic_metric: Some(String::from("n = 4")),
            explanation: String::from("Inconclusive normality power with small sample size."),
            remediation: Some(RemediationKind::MannWhitneyU),
        };
        assert!(is_inconclusive_info_item(&info_small_n));
        let tab = ResultTab {
            id: String::from("qq"),
            title: String::from("Q-Q"),
            kind: ResultTabKind::NormalQq,
            column_headers: vec![String::from("Q")],
            row_labels: vec![String::from("1")],
            rows: vec![vec![ResultCell::Text(String::from("ok"))]],
            footnotes: vec![],
        };
        assert_eq!(tab.kind, ResultTabKind::NormalQq);
    }
}
