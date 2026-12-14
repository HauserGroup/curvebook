//! Graph/layout canvas interaction controller, scientific analysis/formatting dialog state
//! machines, Command Palette (`Cmd+K`) fuzzy matching, and deterministic software frame
//! compositing (`RasterImage` / PNG) for headless screenshots and visual regression tests.

mod analysis_catalog;
mod analyze_dialog;
mod apply_pipeline;
mod command_palette;
mod data_generation;
mod edit_params;
mod graph_layout_dialogs;
mod graph_overlays;
mod graph_type;
mod layout_export;
mod print_dialog;
mod results_hooks;
pub(crate) use results_hooks::format_compact_f64;
mod workspace_dialogs;

#[cfg(test)]
mod tests;

use curvebook_chart::{ChartScene, PreflightIssue};
use curvebook_doc::{AnalysisSpec, CanvasResizeMode, FigureCanvasPreset, GraphKind, ProjectDocument, SheetId};
use curvebook_engine::{EngineError, Session};
use curvebook_tools::{CanvasToolState, GridCellCoord, PanZoomInertiaState, PhysicalUnit, ToolCommandIntent};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::power_wizard::PowerWizardState;

pub use analysis_catalog::{
    ADVERTISED_ANALYZE_SEARCH_EXAMPLES, ANALYSIS_CATALOG, AnalysisCatalogItem, AnalysisCategory, analyze_search_matches, catalog_item_by_id,
    curated_entry_ids_for_table_kind, default_analysis_kind_for_id, normalize_analyze_search_text,
};
pub use analyze_dialog::{
    AnalyzeDialogState, AnalyzeDuplicateChoice, DoseResponseXScale, DuplicateChoice, VariableCandidate, VariableRoleFilter,
    format_duplicate_result_labels, variable_role_badge, variable_role_badge_fg, variable_role_color,
};
pub use apply_pipeline::{ApplyPipelineDonorCandidate, ApplyPipelineState, count_live_pipeline_sheets, has_applicable_pipeline_pair};
pub use command_palette::{CommandOrigin, CommandPaletteEntry, CommandPaletteState};
pub use data_generation::{
    RandomSampleRowsDialogState, RandomizationSchemeKind, RandomizeGroupsDialogState, SimDistKind, SimulateDistributionsDialogState,
    SimulatedDistColumnDraft,
};
pub use edit_params::{EditAnalysisParametersState, MvCorrelationOptions, TwoGroupSubmethodMemory};
pub(crate) use edit_params::{clear_fit_parameter_inputs, sync_fit_parameter_inputs, toggle_sorted_col};
pub use graph_layout_dialogs::{CreateGraphDialogState, EqualizeScalingDialogState, FormatEmbeddedTableDialogState, FormatImageDialogState};
pub use graph_overlays::{
    ApplyStyleFromState, BubblePlotInspectorState, InsertModelEquationDialogState, PairwiseComparisonsState, build_auto_add_brackets_intent,
    graph_supports_pairwise_result, resolve_bracket_target_graphs, resolve_compatible_pairwise_results,
};
pub use graph_type::{ChangeGraphTypeState, GRAPH_TYPE_OPTIONS, GraphTypeOption, ThumbnailGlyphKind, active_graph_type_option_id};
pub use layout_export::{
    CsvExportOptionsState, CsvExportTargetKind, DocxMethodsScopeChoice, ExportDocxState, ExportFigureFormat, ExportFigureState, ExportPptxState,
    OoxmlVectorMode, PageLayoutComposerState, PptxSlideSizeChoice,
};
pub use print_dialog::PrintDialogState;
pub(crate) use results_hooks::data_column_title;
pub use results_hooks::{
    AvailableHookOption, ChangeDataAnalyzedState, ChecklistSeverityFilter, ConstantHookPickerState, HookTargetKind, ResultSheetViewState,
    RetargetCandidate, copy_result_table_to_clipboard,
};
pub(crate) use workspace_dialogs::sanitize_diagnostics_only_text_for_shortcut;
pub use workspace_dialogs::{
    AssumptionDiagnosticBanner, ConvertArchetypeDialogState, ExcludeWithReasonDialogState, FormatSelectedPointsState, RemediationKind,
    SUMMARY_SUBCOLUMN_MODES, SplitWorkspaceState, sheet_subcolumn_mode, subcolumn_mode_label, subcolumn_mode_slug, subcolumn_mode_wire_params,
};

// ============================================================================
// Dialog & Inspector Discriminators
// ============================================================================

/// Active modal dialog open in the front-end shell.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ActiveDialog {
    #[default]
    None,
    AnalyzeSheet {
        source_sheet_id: SheetId,
    },
    DuplicateAnalysisPrompt {
        source_sheet_id: SheetId,
        existing_result_ids: Vec<SheetId>,
        pending_entry_id: String,
    },
    EditAnalysisParameters {
        result_sheet_id: SheetId,
    },
    ChangeDataAnalyzed {
        result_sheet_id: SheetId,
    },
    ResultViewer {
        result_sheet_id: SheetId,
    },
    ConstantHookPicker {
        target_sheet_id: SheetId,
    },
    ChangeGraphType {
        graph_sheet_id: SheetId,
    },
    PairwiseComparisons {
        graph_sheet_id: SheetId,
    },
    BubblePlotInspector {
        graph_sheet_id: SheetId,
    },
    ApplyStyleFrom {
        target_graph_id: SheetId,
    },
    ApplyPipeline {
        target_sheet_id: SheetId,
    },
    PageLayoutComposer {
        layout_sheet_id: SheetId,
    },
    ExportFigure {
        sheet_id: SheetId,
    },
    ConvertArchetype {
        sheet_id: SheetId,
    },
    ImportReshape,
    /// Unified desktop spreadsheet import preview (`.xlsx`, `.csv`, `.tsv`) (`R10.38`).
    ImportDataPreview,
    ExcludeWithReason {
        sheet_id: SheetId,
    },
    FormatSelectedPoints {
        graph_sheet_id: SheetId,
    },
    PowerAndSampleSize,
    Print {
        sheet_id: Option<SheetId>,
    },
    RandomizeGroups,
    RandomSampleRows {
        source_sheet_id: Option<SheetId>,
    },
    SimulateDistributions,
    InsertModelEquation {
        graph_sheet_id: SheetId,
    },
    CreateGraph {
        source_sheet_id: Option<SheetId>,
    },
    EqualizeScaling {
        layout_sheet_id: SheetId,
    },
    FormatEmbeddedTable {
        sheet_id: SheetId,
        target_index: usize,
        is_layout: bool,
    },
    FormatImage {
        sheet_id: SheetId,
        target_index: usize,
        is_layout: bool,
    },
    CommandPalette,
    Checkpoints,
    About,
    Cite,
    ImportWarnings,
    ImportProjectMode {
        command_id: String,
        path: String,
        has_unsaved_changes: bool,
    },
    CsvExportOptions(CsvExportTargetKind),
    /// Export All Data Tables found files with the planned names already in the chosen folder
    /// and is waiting for the user to replace them, keep both, or cancel (`R10.29`).
    ExportAllTablesExistingFiles {
        /// Folder the user picked.
        dir: String,
        /// File names in `dir` that the export would replace.
        existing_files: Vec<String>,
    },
    /// Pre-export confirmation modal listing non-tabular items dropped by `.pzfx` export (§4.2).
    PzfxExportConfirm {
        preflight: curvebook_format::PzfxExportPreflight,
    },
    /// Pre-export confirmation modal listing non-tabular items dropped by `.prism` export (§6.3).
    ArchiveExportConfirm {
        preflight: curvebook_format::PzfxExportPreflight,
    },
    /// Export selected graphs & layouts to a PowerPoint (`.pptx`) presentation (`R17.9`).
    ExportPptx,
    /// Export selected figures, result tables, and methods report to a Word (`.docx`) document (`R17.9`).
    ExportDocx,
}

impl ActiveDialog {
    /// Whether this modal may dismiss on a clean (unchanged) backdrop click (`#33`).
    ///
    /// Confirmation and destructive dialogs never dismiss on outside click.
    #[must_use]
    pub const fn allows_clean_backdrop_dismiss(&self) -> bool {
        !matches!(
            self,
            Self::None
                | Self::ImportProjectMode { .. }
                | Self::ExportAllTablesExistingFiles { .. }
                | Self::PzfxExportConfirm { .. }
                | Self::ArchiveExportConfirm { .. }
        )
    }
}

/// Editable draft state for the `Checkpoints` modal (`R15-GUI-31`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CheckpointsDialogState {
    pub name_draft: String,
    pub note_draft: String,
}

/// Active non-modal inspector docked on the right side of the workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ActiveInspector {
    #[default]
    None,
    GraphInspector,
    PairwiseComparisons,
    BubblePlot,
    PageLayout,
    ResultDetails,
}

impl ActiveInspector {
    /// Human-readable header label for the right inspector panel.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::None => "Inspector",
            Self::GraphInspector => "Graph Inspector",
            Self::PairwiseComparisons => "Pairwise Comparisons",
            Self::BubblePlot => "Bubble Plot Channels",
            Self::PageLayout => "Page Layout",
            Self::ResultDetails => "Analysis & Checklist",
        }
    }
}

const fn default_grid_overlay_spacing_pt() -> f64 {
    18.0
}

static NEXT_NOTICE_EVENT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// Allocate a strictly monotonic event ID for a newly published status notice (`R10.58`).
#[must_use]
pub fn next_notice_event_id() -> u64 {
    NEXT_NOTICE_EVENT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Severity of a per-window desktop or shell notice, set where the notice is created (`R10.58`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NoticeSeverity {
    /// Clean summary or confirmation (e.g. `.pzfx`/`.prism` export with zero warnings).
    Info,
    /// Non-blocking warning (e.g. figure or `.pzfx`/`.prism` export with warnings).
    Warning,
    /// Blocking failure or error (e.g. failed save, failed analysis, validation/command error).
    Error,
}

/// Retry-clearing key attached to a [`StatusNotice`] so a subsequent successful retry clears
/// only the specific failure it resolved while unrelated successes leave the notice in place (`R10.58`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "key", rename_all = "snake_case")]
pub enum NoticeKey {
    /// Analysis failure tied to a specific result sheet ID.
    AnalysisSheet(String),
    /// Crash-recovery journal / lease failure.
    RecoveryJournal,
    /// Figure export warning or failure.
    FigureExport,
    /// Named host or shell operation (e.g. `"project.save"`, `"ui.export.allTablesCsv"`, `"clipboard"`, `"file.drop"`).
    Operation(String),
    /// External browser URL launch fallback.
    ExternalUrl(String),
}

/// Canonical retry-clearing key for a host or engine command ID (`R10.58`).
#[must_use]
pub fn notice_key_for_command(command_id: &str) -> NoticeKey {
    if crate::is_figure_export_command(command_id) {
        return NoticeKey::FigureExport;
    }
    match command_id {
        "project.save" | "file.save" | "file.save_as" | "project.saveAs" => NoticeKey::Operation(String::from("project.save")),
        "project.exportPzfx" | "project.exportPrism" => NoticeKey::Operation(String::from("project.export_interchange")),
        "project.open" | "file.open" => NoticeKey::Operation(String::from("project.open")),
        "project.saveTemplate" | "file.save_template" => NoticeKey::Operation(String::from("project.saveTemplate")),
        "edit.copy" | "edit.cut" | "edit.paste" => NoticeKey::Operation(String::from("clipboard")),
        other => NoticeKey::Operation(other.to_owned()),
    }
}

/// Structured per-window status notice (`R10.58`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusNotice {
    /// Strictly monotonic event ID distinguishing repeated publications of identical text.
    pub event_id: u64,
    /// Severity set where the notice is created (never guessed from message prefix).
    pub severity: NoticeSeverity,
    /// Primary user-facing message.
    pub message: String,
    /// Optional actionable recovery / remediation text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remediation: Option<String>,
    /// Optional key identifying the operation or result sheet whose failure this notice reports.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<NoticeKey>,
    /// Whether the user copied this notice event (preserved across repaints and window switches).
    #[serde(skip)]
    pub copied: bool,
    /// Whether this notice event has already been announced via AccessKit live region.
    #[serde(skip)]
    pub announced: bool,
}

impl StatusNotice {
    /// Construct a new notice with a fresh monotonic `event_id` and normalized remediation.
    #[must_use]
    pub fn new(severity: NoticeSeverity, message: String, remediation: Option<String>, key: Option<NoticeKey>) -> Self {
        let remediation = remediation.and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() { None } else { Some(trimmed.to_owned()) }
        });
        Self { event_id: next_notice_event_id(), severity, message, remediation, key, copied: false, announced: false }
    }

    /// Plain-text payload copied by the Copy action and announced by AccessKit (message + recovery text).
    #[must_use]
    pub fn copy_text(&self) -> String {
        match self.remediation.as_deref() {
            Some(rem) => format!("{}\n{rem}", self.message),
            None => self.message.clone(),
        }
    }
}

/// Interactive state for the graph/layout canvas, non-modal inspectors, and parameter dialogs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasDialogState {
    pub canvas: CanvasToolState,
    pub active_dialog: ActiveDialog,
    /// Structured per-window status notice (`R10.58`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<StatusNotice>,
    pub status_banner: Option<String>,
    /// Optional actionable remediation paired with `status_banner` when sourced from a failing
    /// [`curvebook_engine::EngineError`] (`R10.48`).
    #[serde(default)]
    pub status_banner_remediation: Option<String>,
    /// Non-fatal warnings from the last figure export, shown by the standalone shell status footer
    /// when no desktop host toast is active (`GAP-06-02`, `R0.36`).
    #[serde(default)]
    pub figure_export_warning: Option<String>,
    pub active_inspector: ActiveInspector,
    pub analyze: AnalyzeDialogState,
    pub edit_params: EditAnalysisParametersState,
    pub change_data: ChangeDataAnalyzedState,
    pub result_view: ResultSheetViewState,
    pub hook_picker: ConstantHookPickerState,
    pub change_graph_type: ChangeGraphTypeState,
    pub pairwise: PairwiseComparisonsState,
    pub bubble_plot: BubblePlotInspectorState,
    pub apply_style: ApplyStyleFromState,
    #[serde(default)]
    pub apply_pipeline: ApplyPipelineState,
    pub page_layout: PageLayoutComposerState,
    pub export_figure: ExportFigureState,
    #[serde(default)]
    pub export_pptx: ExportPptxState,
    #[serde(default)]
    pub export_docx: ExportDocxState,
    pub command_palette: CommandPaletteState,
    #[serde(default)]
    pub convert_archetype: ConvertArchetypeDialogState,
    #[serde(default)]
    pub exclude_with_reason: ExcludeWithReasonDialogState,
    #[serde(default)]
    pub active_canvas_preset: Option<FigureCanvasPreset>,
    #[serde(default)]
    pub canvas_resize_mode: CanvasResizeMode,
    #[serde(default)]
    pub preflight_issues: Vec<PreflightIssue>,
    #[serde(default)]
    pub rulers_visible: bool,
    #[serde(default)]
    pub ruler_unit: PhysicalUnit,
    #[serde(default)]
    pub grid_overlay_visible: bool,
    #[serde(default = "default_grid_overlay_spacing_pt")]
    pub grid_overlay_spacing_pt: f64,
    #[serde(default)]
    pub journal_preset: Option<curvebook_tools::JournalWidthPreset>,
    #[serde(default)]
    pub pan_zoom: PanZoomInertiaState,
    #[serde(default)]
    pub print: PrintDialogState,
    #[serde(default)]
    pub power_wizard: PowerWizardState,
    #[serde(default)]
    pub format_points: FormatSelectedPointsState,
    #[serde(default)]
    pub randomize_groups: RandomizeGroupsDialogState,
    #[serde(default)]
    pub random_sample_rows: RandomSampleRowsDialogState,
    #[serde(default)]
    pub simulate_distributions: SimulateDistributionsDialogState,
    #[serde(default)]
    pub insert_model_equation: InsertModelEquationDialogState,
    #[serde(default)]
    pub create_graph: CreateGraphDialogState,
    #[serde(default)]
    pub equalize_scaling: EqualizeScalingDialogState,
    #[serde(default)]
    pub format_embedded_table: FormatEmbeddedTableDialogState,
    #[serde(default)]
    pub format_image: FormatImageDialogState,
    #[serde(default)]
    pub checkpoints: CheckpointsDialogState,
    #[serde(default)]
    pub csv_export: CsvExportOptionsState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub saved_descriptive_default: Option<curvebook_doc::DescriptiveSpec>,
    pub saved_export_figure_default: Option<ExportFigureState>,
    #[serde(skip)]
    pub(crate) suppress_auto_open_fit_params: bool,
    /// Sheet IDs explicitly zoomed by the user during the current session (`R29.1`).
    /// Skipped during serialization so saved state never opens a sheet outside `Fit`.
    #[serde(skip)]
    pub user_zoomed_sheets: std::collections::BTreeSet<SheetId>,
}

impl Default for CanvasDialogState {
    fn default() -> Self {
        Self {
            canvas: CanvasToolState::default(),
            active_dialog: ActiveDialog::default(),
            notice: None,
            status_banner: None,
            status_banner_remediation: None,
            figure_export_warning: None,
            active_inspector: ActiveInspector::default(),
            analyze: AnalyzeDialogState::default(),
            edit_params: EditAnalysisParametersState::default(),
            change_data: ChangeDataAnalyzedState::default(),
            result_view: ResultSheetViewState::default(),
            hook_picker: ConstantHookPickerState::default(),
            change_graph_type: ChangeGraphTypeState::default(),
            pairwise: PairwiseComparisonsState::default(),
            bubble_plot: BubblePlotInspectorState::default(),
            apply_style: ApplyStyleFromState::default(),
            apply_pipeline: ApplyPipelineState::default(),
            page_layout: PageLayoutComposerState::default(),
            export_figure: ExportFigureState::default(),
            export_pptx: ExportPptxState::default(),
            export_docx: ExportDocxState::default(),
            command_palette: CommandPaletteState::default(),
            convert_archetype: ConvertArchetypeDialogState::default(),
            exclude_with_reason: ExcludeWithReasonDialogState::default(),
            active_canvas_preset: None,
            canvas_resize_mode: CanvasResizeMode::default(),
            preflight_issues: Vec::new(),
            rulers_visible: false,
            ruler_unit: PhysicalUnit::default(),
            grid_overlay_visible: false,
            grid_overlay_spacing_pt: default_grid_overlay_spacing_pt(),
            journal_preset: None,
            pan_zoom: PanZoomInertiaState::default(),
            print: PrintDialogState::default(),
            power_wizard: PowerWizardState::default(),
            format_points: FormatSelectedPointsState::default(),
            randomize_groups: RandomizeGroupsDialogState::default(),
            random_sample_rows: RandomSampleRowsDialogState::default(),
            simulate_distributions: SimulateDistributionsDialogState::default(),
            insert_model_equation: InsertModelEquationDialogState::default(),
            create_graph: CreateGraphDialogState::default(),
            equalize_scaling: EqualizeScalingDialogState::default(),
            format_embedded_table: FormatEmbeddedTableDialogState::default(),
            format_image: FormatImageDialogState::default(),
            checkpoints: CheckpointsDialogState::default(),
            csv_export: CsvExportOptionsState::default(),
            saved_descriptive_default: None,
            saved_export_figure_default: None,
            suppress_auto_open_fit_params: false,
            user_zoomed_sheets: std::collections::BTreeSet::new(),
        }
    }
}

impl CanvasDialogState {
    /// Stable hash of the active modal's draft fields, used to detect whether a user has made
    /// edits before permitting a clean backdrop-click dismissal (`#33`).
    #[must_use]
    pub fn active_dialog_fingerprint(&self, import_revision: u64, import_reshape: &crate::ImportReshapeState) -> Option<u64> {
        use std::collections::hash_map::DefaultHasher;
        use std::fmt::Write as _;
        use std::hash::{Hash, Hasher};

        /// Feeds `Debug` output straight into the hasher without a heap `String`.
        struct HashWriter<'a>(&'a mut DefaultHasher);
        impl std::fmt::Write for HashWriter<'_> {
            fn write_str(&mut self, s: &str) -> std::fmt::Result {
                self.0.write(s.as_bytes());
                Ok(())
            }
        }

        if matches!(self.active_dialog, ActiveDialog::None) {
            return None;
        }
        let mut hasher = DefaultHasher::new();
        let _ = write!(HashWriter(&mut hasher), "{:?}", self.active_dialog);
        match &self.active_dialog {
            ActiveDialog::AnalyzeSheet { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.analyze);
            }
            ActiveDialog::EditAnalysisParameters { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.edit_params);
            }
            ActiveDialog::ChangeDataAnalyzed { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.change_data);
            }
            ActiveDialog::ConstantHookPicker { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.hook_picker);
            }
            ActiveDialog::ChangeGraphType { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.change_graph_type);
            }
            ActiveDialog::PairwiseComparisons { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.pairwise);
            }
            ActiveDialog::BubblePlotInspector { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.bubble_plot);
            }
            ActiveDialog::ApplyStyleFrom { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.apply_style);
            }
            ActiveDialog::ApplyPipeline { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.apply_pipeline);
            }
            ActiveDialog::PageLayoutComposer { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.page_layout);
            }
            ActiveDialog::ExportFigure { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.export_figure);
            }
            ActiveDialog::ConvertArchetype { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.convert_archetype);
            }
            ActiveDialog::ExcludeWithReason { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.exclude_with_reason);
            }
            ActiveDialog::FormatSelectedPoints { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.format_points);
            }
            ActiveDialog::PowerAndSampleSize => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.power_wizard);
            }
            ActiveDialog::Print { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.print);
            }
            ActiveDialog::RandomizeGroups => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.randomize_groups);
            }
            ActiveDialog::RandomSampleRows { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.random_sample_rows);
            }
            ActiveDialog::SimulateDistributions => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.simulate_distributions);
            }
            ActiveDialog::InsertModelEquation { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.insert_model_equation);
            }
            ActiveDialog::CreateGraph { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.create_graph);
            }
            ActiveDialog::EqualizeScaling { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.equalize_scaling);
            }
            ActiveDialog::FormatEmbeddedTable { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.format_embedded_table);
            }
            ActiveDialog::FormatImage { .. } => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.format_image);
            }
            ActiveDialog::Checkpoints => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.checkpoints);
            }
            ActiveDialog::CsvExportOptions(_) => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.csv_export);
            }
            ActiveDialog::ExportPptx => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.export_pptx);
            }
            ActiveDialog::ExportDocx => {
                let _ = write!(HashWriter(&mut hasher), "{:?}", self.export_docx);
            }
            ActiveDialog::ImportDataPreview => import_revision.hash(&mut hasher),
            ActiveDialog::ImportReshape => {
                let _ = write!(HashWriter(&mut hasher), "{import_reshape:?}");
            }
            ActiveDialog::About
            | ActiveDialog::Cite
            | ActiveDialog::ImportWarnings
            | ActiveDialog::CommandPalette
            | ActiveDialog::ResultViewer { .. }
            | ActiveDialog::DuplicateAnalysisPrompt { .. }
            | ActiveDialog::ImportProjectMode { .. }
            | ActiveDialog::ExportAllTablesExistingFiles { .. }
            | ActiveDialog::PzfxExportConfirm { .. }
            | ActiveDialog::ArchiveExportConfirm { .. }
            | ActiveDialog::None => {}
        }
        Some(hasher.finish())
    }
    /// Publish a new per-window status notice, replacing any prior notice for this window (`R10.58`).
    pub fn publish_notice(
        &mut self,
        severity: NoticeSeverity,
        message: String,
        remediation: Option<String>,
        key: Option<NoticeKey>,
    ) -> &StatusNotice {
        let notice = StatusNotice::new(severity, message, remediation, key);
        self.status_banner = Some(notice.message.clone());
        self.status_banner_remediation = notice.remediation.clone();
        self.figure_export_warning = None;
        self.notice.insert(notice)
    }

    /// Publish a figure-export warning notice (`R10.58`). When `mirror_footer_warning` is `true`
    /// (standalone shell without a desktop host toast), mirrors into `figure_export_warning` and
    /// leaves `status_banner` untouched so the Welcome Hub never treats it as an open-file error.
    pub fn publish_figure_export_warning(&mut self, message: String, mirror_footer_warning: bool) -> &StatusNotice {
        let notice = StatusNotice::new(NoticeSeverity::Warning, message.clone(), None, Some(NoticeKey::FigureExport));
        if mirror_footer_warning {
            self.figure_export_warning = Some(message);
        } else {
            self.figure_export_warning = None;
            self.status_banner = Some(message);
            self.status_banner_remediation = None;
        }
        self.notice.insert(notice)
    }

    /// Clear the current per-window status notice (`R10.58`).
    pub fn clear_notice(&mut self) {
        self.notice = None;
        self.status_banner = None;
        self.status_banner_remediation = None;
        self.figure_export_warning = None;
    }

    /// Clear the current notice only when its retry-clearing key matches `key` (`R10.58`).
    pub fn clear_notice_if_key(&mut self, key: &NoticeKey) -> bool {
        if self.notice.as_ref().and_then(|n| n.key.as_ref()) == Some(key) {
            self.clear_notice();
            true
        } else {
            false
        }
    }

    /// Borrow the active structured per-window notice, if any (`R10.58`).
    #[must_use]
    pub const fn active_notice(&self) -> Option<&StatusNotice> {
        self.notice.as_ref()
    }

    /// Mutably borrow the active structured per-window notice, if any (`R10.58`).
    pub fn active_notice_mut(&mut self) -> Option<&mut StatusNotice> {
        self.notice.as_mut()
    }

    /// Compile the currently active graph or layout sheet into a [`ChartScene`], if applicable.
    pub fn active_scene(&self, session: &Session) -> Result<Option<ChartScene>, EngineError> {
        let Some(active_id) = &session.document().active_sheet_id else {
            return Ok(None);
        };
        if session.document().graph_sheet(active_id).is_none() && session.document().layout_sheet(active_id).is_none() {
            return Ok(None);
        }
        Ok(Some(session.render_sheet_scene(active_id)?))
    }

    /// Reset canvas zoom to fit the sheet cleanly (`ui.zoom.fitSheet`).
    pub fn reset_zoom_to_fit(&mut self) {
        self.canvas.set_zoom(1.0);
        self.canvas.pan_pt.x = 0.0;
        self.canvas.pan_pt.y = 0.0;
        self.pan_zoom = PanZoomInertiaState::default();
    }

    /// Reset canvas zoom to fit `sheet_id` cleanly and clear its session manual-zoom flag (`R29.1`).
    pub fn reset_sheet_zoom_to_fit(&mut self, sheet_id: Option<&SheetId>) {
        self.reset_zoom_to_fit();
        if let Some(id) = sheet_id {
            self.user_zoomed_sheets.remove(id);
        }
    }

    /// Record that the user explicitly zoomed `sheet_id` during the current session (`R29.1`).
    pub fn mark_sheet_zoomed_in_session(&mut self, sheet_id: &SheetId) {
        self.user_zoomed_sheets.insert(sheet_id.clone());
    }

    /// Return `true` when the user explicitly zoomed `sheet_id` during the current session (`R29.1`).
    #[must_use]
    pub fn is_sheet_zoomed_in_session(&self, sheet_id: &SheetId) -> bool {
        self.user_zoomed_sheets.contains(sheet_id)
    }

    pub(crate) fn effective_zoom_and_pan(&self) -> (f64, [f64; 2]) {
        let zoom = if (self.pan_zoom.zoom - 1.0).abs() > 1e-9 { self.pan_zoom.zoom } else { self.canvas.zoom };
        let pan_x = if self.pan_zoom.pan_pt[0].abs() > 1e-9 { self.pan_zoom.pan_pt[0] } else { self.canvas.pan_pt.x };
        let pan_y = if self.pan_zoom.pan_pt[1].abs() > 1e-9 { self.pan_zoom.pan_pt[1] } else { self.canvas.pan_pt.y };
        (zoom.max(0.05), [pan_x, pan_y])
    }

    /// Open `Convert Table Archetype...` modal dialog (`QOL-1`).
    pub fn open_convert_archetype(&mut self, doc: &ProjectDocument, sheet_id: &SheetId) -> bool {
        let Some(ds) = doc.data_sheet(sheet_id) else {
            return false;
        };
        self.convert_archetype.open_for_sheet(ds);
        self.active_dialog = ActiveDialog::ConvertArchetype { sheet_id: sheet_id.clone() };
        true
    }

    /// Open `Import Reshape (Plate Map / Tidy Long)` modal dialog (`QOL-2`).
    pub fn open_import_reshape(&mut self) {
        self.active_dialog = ActiveDialog::ImportReshape;
    }

    /// Open the unified desktop spreadsheet import preview modal (`R10.38`).
    pub fn open_import_data_preview(&mut self) {
        self.active_dialog = ActiveDialog::ImportDataPreview;
    }

    /// Open `Exclude Selection with Reason...` (`Cmd+Shift+E`) modal dialog (`QOL-3`).
    pub fn open_exclude_with_reason(&mut self, sheet_id: SheetId, coords: Vec<GridCellCoord>) {
        self.exclude_with_reason.open_for_coords(sheet_id.clone(), coords);
        self.active_dialog = ActiveDialog::ExcludeWithReason { sheet_id };
    }

    /// Build `graph.applyCanvasPreset` or `layout.applyCanvasPreset` intent (`QOL-8`).
    #[must_use]
    pub fn apply_canvas_preset_intent(&mut self, sheet_id: &SheetId, is_layout: bool, preset: FigureCanvasPreset) -> ToolCommandIntent {
        self.active_canvas_preset = Some(preset);
        let cmd = if is_layout { "layout.applyCanvasPreset" } else { "graph.applyCanvasPreset" };
        ToolCommandIntent::new(
            cmd,
            json!({
                "sheet_id": sheet_id.as_str(),
                "preset": format!("{preset:?}"),
                "resize_mode": format!("{:?}", self.canvas_resize_mode),
            }),
        )
    }

    /// Refresh [`Self::preflight_issues`] directly from a compiled [`ChartScene`] (`QOL-8`).
    pub fn refresh_preflight(&mut self, scene: &ChartScene) {
        self.preflight_issues = curvebook_chart::preflight_check_scene(scene);
    }

    /// Synchronize inspector/dialog state when navigating to `sheet_id`.
    ///
    /// First-time visits to an uninitialized [`curvebook_doc::GraphSheet`] automatically present
    /// [`ActiveDialog::ChangeGraphType`].
    pub fn on_sheet_selected(&mut self, doc: &ProjectDocument, sheet_id: &SheetId) {
        self.on_sheet_selected_with_auto_modal(doc, sheet_id, true);
    }

    /// Synchronize inspector state when selecting `sheet_id`, optionally auto-opening
    /// [`ActiveDialog::ChangeGraphType`] on first-time visits to uninitialized graphs.
    pub fn on_sheet_selected_with_auto_modal(&mut self, doc: &ProjectDocument, sheet_id: &SheetId, open_uninitialized_graph_chooser: bool) {
        if let Some(gs) = doc.graph_sheet(sheet_id) {
            self.pairwise.sync_from_graph(gs, doc);
            self.bubble_plot.sync_from_graph(gs, doc);
            if open_uninitialized_graph_chooser && !gs.initialized {
                self.change_graph_type.open_for_graph(gs, doc);
                self.active_dialog = ActiveDialog::ChangeGraphType { graph_sheet_id: gs.id.clone() };
            }
            self.active_inspector =
                if matches!(gs.spec.kind, GraphKind::MultipleVariables) { ActiveInspector::BubblePlot } else { ActiveInspector::GraphInspector };
        } else if let Some(ls) = doc.layout_sheet(sheet_id) {
            self.page_layout.sync_from_layout(ls);
            self.active_inspector = ActiveInspector::PageLayout;
        } else if let Some(rs) = doc.result_sheet(sheet_id) {
            self.result_view.sync_with_result(rs);
            self.active_inspector = ActiveInspector::ResultDetails;
        } else if let Some(ds) = doc.data_sheet(sheet_id) {
            self.analyze.open_for_data_sheet(ds);
            if let Some(saved) = &self.saved_descriptive_default {
                self.analyze.apply_saved_descriptive_default(saved);
            }
            self.active_inspector = ActiveInspector::None;
        }
    }

    /// Open standalone 4-stage Power & Sample Size Wizard (`WF-15`, `R8.7`).
    pub fn open_power_wizard(&mut self) {
        let _ = self.power_wizard.recalculate();
        self.active_dialog = ActiveDialog::PowerAndSampleSize;
    }

    /// Open `Format Selected Points...` dialog targeting `graph_sheet_id` and `points` (`WF-22`).
    pub fn open_format_selected_points(&mut self, doc: &ProjectDocument, graph_sheet_id: &SheetId, points: Vec<(usize, usize)>) -> bool {
        if doc.graph_sheet(graph_sheet_id).is_none() {
            return false;
        }
        self.format_points.open_for_graph(graph_sheet_id.clone(), points);
        self.active_dialog = ActiveDialog::FormatSelectedPoints { graph_sheet_id: graph_sheet_id.clone() };
        true
    }

    /// Open `Format Selected Points...` dialog preserving optional replicate `subcol` per point (`R2-S08-03`).
    pub fn open_format_selected_points_with_subcols(
        &mut self,
        doc: &ProjectDocument,
        graph_sheet_id: &SheetId,
        targets: Vec<(usize, usize, Option<usize>)>,
    ) -> bool {
        if doc.graph_sheet(graph_sheet_id).is_none() {
            return false;
        }
        self.format_points.open_for_graph_with_subcols(graph_sheet_id.clone(), targets);
        self.active_dialog = ActiveDialog::FormatSelectedPoints { graph_sheet_id: graph_sheet_id.clone() };
        true
    }

    /// Open `Randomize Subjects to Groups...` dialog (`R9.14`, `table.randomizeGroups`).
    pub fn open_randomize_groups(&mut self, doc: &ProjectDocument) {
        self.randomize_groups.open_for_document(doc);
        self.active_dialog = ActiveDialog::RandomizeGroups;
    }

    /// Open `Random Sample Rows...` dialog (`R9.14`, `table.randomSampleRows`).
    pub fn open_random_sample_rows(&mut self, doc: &ProjectDocument, source_sheet_id: Option<&SheetId>) -> bool {
        let target_id = source_sheet_id.cloned().or_else(|| doc.data_sheets.first().map(|d| d.id.clone()));
        let Some(id) = target_id else {
            return false;
        };
        if !self.random_sample_rows.open_for_sheet(doc, &id) {
            return false;
        }
        self.active_dialog = ActiveDialog::RandomSampleRows { source_sheet_id: Some(id) };
        true
    }

    /// Open `Simulate Distributions...` dialog (`R9.14`, `table.simulateDistributions`).
    pub fn open_simulate_distributions(&mut self) {
        self.active_dialog = ActiveDialog::SimulateDistributions;
    }

    /// Open `Insert Model Equation...` dialog targeting `graph_sheet_id` (`R9.16`, strictly equations only).
    pub fn open_insert_model_equation(&mut self, doc: &ProjectDocument, graph_sheet_id: &SheetId) -> bool {
        let Some(gs) = doc.graph_sheet(graph_sheet_id) else {
            return false;
        };
        self.insert_model_equation.open_for_graph(gs, doc);
        self.active_dialog = ActiveDialog::InsertModelEquation { graph_sheet_id: gs.id.clone() };
        true
    }

    /// Open `Bubble Plot Channels` dialog & inspector targeting `graph_sheet_id` (`WF-44`).
    pub fn open_bubble_plot(&mut self, doc: &ProjectDocument, graph_sheet_id: &SheetId) -> bool {
        let Some(gs) = doc.graph_sheet(graph_sheet_id) else {
            return false;
        };
        self.bubble_plot.sync_from_graph(gs, doc);
        self.active_inspector = ActiveInspector::BubblePlot;
        self.active_dialog = ActiveDialog::BubblePlotInspector { graph_sheet_id: gs.id.clone() };
        true
    }

    /// Open `Pairwise Comparisons` dialog & inspector targeting `graph_sheet_id` (`WF-46`).
    pub fn open_pairwise_comparisons(&mut self, doc: &ProjectDocument, graph_sheet_id: &SheetId) -> bool {
        let Some(gs) = doc.graph_sheet(graph_sheet_id) else {
            return false;
        };
        self.pairwise.sync_from_graph(gs, doc);
        self.active_inspector = ActiveInspector::PairwiseComparisons;
        self.active_dialog = ActiveDialog::PairwiseComparisons { graph_sheet_id: gs.id.clone() };
        true
    }

    /// Open `Page Layout Composer` dialog & inspector targeting `layout_sheet_id` (`WF-48`).
    pub fn open_page_layout_composer(&mut self, doc: &ProjectDocument, layout_sheet_id: &SheetId) -> bool {
        let Some(ls) = doc.layout_sheet(layout_sheet_id) else {
            return false;
        };
        self.page_layout.sync_from_layout(ls);
        self.active_inspector = ActiveInspector::PageLayout;
        self.active_dialog = ActiveDialog::PageLayoutComposer { layout_sheet_id: ls.id.clone() };
        true
    }

    /// Open `Export Figure...` dialog targeting `sheet_id` (`WF-48`).
    pub fn open_export_figure(&mut self, sheet_id: &SheetId) {
        self.active_dialog = ActiveDialog::ExportFigure { sheet_id: sheet_id.clone() };
    }

    /// Open `Export Figure...` and seed raster pixel dimensions from `sheet_id`'s geometry (`CB-121`).
    pub fn open_export_figure_for_doc(&mut self, doc: &ProjectDocument, sheet_id: &SheetId) {
        self.export_figure.seed_from_sheet(doc, sheet_id);
        self.open_export_figure(sheet_id);
    }

    /// Open `Export PowerPoint (.pptx)...` seeded from `preferred_ids` or the active/all renderables (`R17.9`).
    pub fn open_export_pptx_for_doc(&mut self, doc: &ProjectDocument, preferred_ids: &[SheetId]) -> bool {
        if doc.graph_sheets.is_empty() && doc.layout_sheets.is_empty() {
            return false;
        }
        self.export_pptx.seed_for_doc(doc, preferred_ids);
        self.active_dialog = ActiveDialog::ExportPptx;
        true
    }

    /// Open `Export Word (.docx)...` seeded from all figures and non-failed result sheets (`R17.9`).
    pub fn open_export_docx_for_doc(&mut self, doc: &ProjectDocument) -> bool {
        if doc.graph_sheets.is_empty() && doc.layout_sheets.is_empty() && doc.result_sheets.is_empty() {
            return false;
        }
        self.export_docx.seed_for_doc(doc);
        self.active_dialog = ActiveDialog::ExportDocx;
        true
    }

    /// Open `Analyze...` for `source_sheet_id` (`DataSheet`, analyzable `ResultSheet`, or tabular `ResultSheet`).
    pub fn open_analyze_dialog(&mut self, doc: &ProjectDocument, source_sheet_id: &SheetId) -> bool {
        if let Some(ds) = doc.data_sheet(source_sheet_id) {
            self.analyze.open_for_data_sheet(ds);
            if let Some(saved) = &self.saved_descriptive_default {
                self.analyze.apply_saved_descriptive_default(saved);
            }
            self.active_dialog = ActiveDialog::AnalyzeSheet { source_sheet_id: ds.id.clone() };
            return true;
        }
        if let Some(rs) = doc.result_sheet(source_sheet_id) {
            if let Some(analyzable) = &rs.analyzable_data {
                self.analyze.open_for_data_sheet(analyzable);
                if let Some(saved) = &self.saved_descriptive_default {
                    self.analyze.apply_saved_descriptive_default(saved);
                }
                self.analyze.source_sheet_id = Some(rs.id.clone());
                self.active_dialog = ActiveDialog::AnalyzeSheet { source_sheet_id: rs.id.clone() };
                return true;
            }
            let active_tab = self
                .result_view
                .active_tab(rs)
                .filter(|t| !t.column_headers.is_empty() && !t.rows.is_empty())
                .or_else(|| rs.tabs.iter().find(|t| !t.column_headers.is_empty() && !t.rows.is_empty()));
            if let Some(tab) = active_tab {
                self.analyze.open_for_result_tab(rs, tab);
                if let Some(saved) = &self.saved_descriptive_default {
                    self.analyze.apply_saved_descriptive_default(saved);
                }
                self.active_dialog = ActiveDialog::AnalyzeSheet { source_sheet_id: rs.id.clone() };
                return true;
            }
        }
        false
    }

    /// Open parameter re-entry (`Cmd+T`) for `result_sheet_id`.
    pub fn open_edit_parameters(&mut self, doc: &ProjectDocument, result_sheet_id: &SheetId) -> bool {
        let Some(rs) = doc.result_sheet(result_sheet_id) else {
            return false;
        };
        if rs.is_imported() {
            return false;
        }
        self.edit_params.open_for_result(rs);
        if let curvebook_doc::AnalysisKind::PowerAnalysis(ref pa) = rs.analysis.kind {
            self.power_wizard.sync_from_doc_spec(pa);
        }
        self.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: rs.id.clone() };
        true
    }

    /// Stage an uncommitted first-run analysis in `EditAnalysisParameters` (`R20.20` item #4).
    ///
    /// Returns the transient non-colliding draft `SheetId` used as the modal session identifier.
    pub fn open_edit_parameters_for_create(
        &mut self,
        doc: &ProjectDocument,
        mut spec: AnalysisSpec,
        pending_extract: Option<(SheetId, String)>,
    ) -> SheetId {
        let draft_id = if doc.sheet_section(&spec.id).is_none() {
            spec.id.clone()
        } else {
            let mut n = 2_usize;
            loop {
                let candidate_str = format!("pending-analysis-{n}");
                if let Ok(cand) = SheetId::try_new(&candidate_str)
                    && doc.sheet_section(&cand).is_none()
                {
                    break cand;
                }
                n += 1;
            }
        };
        spec.id = draft_id.clone();
        if let curvebook_doc::AnalysisKind::PowerAnalysis(ref pa) = spec.kind {
            self.power_wizard.sync_from_doc_spec(pa);
        }
        self.edit_params.open_for_pending_create(spec, pending_extract);
        self.active_dialog = ActiveDialog::EditAnalysisParameters { result_sheet_id: draft_id.clone() };
        draft_id
    }

    /// Open `Change Data Analyzed` cross-table retargeting for `result_sheet_id`.
    pub fn open_change_data_analyzed(&mut self, doc: &ProjectDocument, result_sheet_id: &SheetId) -> bool {
        let Some(rs) = doc.result_sheet(result_sheet_id) else {
            return false;
        };
        if rs.is_imported() {
            return false;
        }
        self.change_data.open_for_result(rs, doc);
        self.active_dialog = ActiveDialog::ChangeDataAnalyzed { result_sheet_id: rs.id.clone() };
        true
    }

    /// Open the constant hook picker targeting `target_sheet_id`.
    pub fn open_hook_picker(&mut self, doc: &ProjectDocument, target_sheet_id: &SheetId, param_name: Option<String>) {
        self.hook_picker.open_for_document(target_sheet_id.clone(), param_name, doc);
        self.active_dialog = ActiveDialog::ConstantHookPicker { target_sheet_id: target_sheet_id.clone() };
    }

    /// Open the constant hook picker targeting `target_sheet_id` using `preset` for localized numeric column titles.
    pub fn open_hook_picker_with_locale(
        &mut self,
        doc: &ProjectDocument,
        target_sheet_id: &SheetId,
        param_name: Option<String>,
        preset: &crate::LocalePreset,
    ) {
        self.hook_picker.open_for_document_with_locale(target_sheet_id.clone(), param_name, doc, preset);
        self.active_dialog = ActiveDialog::ConstantHookPicker { target_sheet_id: target_sheet_id.clone() };
    }

    /// Open `Apply Style From...` for `target_graph_id`.
    pub fn open_apply_style_from(&mut self, doc: &ProjectDocument, target_graph_id: &SheetId) -> bool {
        if doc.graph_sheet(target_graph_id).is_none() {
            return false;
        }
        self.apply_style.open_for_graph(target_graph_id, doc);
        self.active_dialog = ActiveDialog::ApplyStyleFrom { target_graph_id: target_graph_id.clone() };
        true
    }

    /// Open `Apply Style From...` targeting multiple selected graphs (`WF-56` / `R13.3`).
    pub fn open_apply_style_from_targets(&mut self, doc: &ProjectDocument, targets: &[SheetId]) -> bool {
        let valid: Vec<SheetId> = targets.iter().filter(|id| doc.graph_sheet(id).is_some()).cloned().collect();
        let Some(first) = valid.first().cloned() else {
            return false;
        };
        self.apply_style.open_for_graphs(&valid, doc);
        self.active_dialog = ActiveDialog::ApplyStyleFrom { target_graph_id: first };
        true
    }

    /// Open `Apply Pipeline From...` targeting one or more populated data tables (`R24.9`).
    pub fn open_apply_pipeline_targets(&mut self, doc: &ProjectDocument, targets: &[SheetId]) -> bool {
        if doc.data_sheets.is_empty() {
            return false;
        }
        self.apply_pipeline.open_for_targets(targets, doc);
        let focus = self
            .apply_pipeline
            .target_sheet_id
            .clone()
            .or_else(|| targets.first().cloned())
            .or_else(|| doc.data_sheets.first().map(|ds| ds.id.clone()));
        let Some(target_sheet_id) = focus else {
            return false;
        };
        self.active_dialog = ActiveDialog::ApplyPipeline { target_sheet_id };
        true
    }

    /// Open `Create New Graph...` dialog (`WF-56` / `R13.3`).
    pub fn open_create_graph(&mut self, doc: &ProjectDocument, preferred_source: Option<&SheetId>) -> bool {
        self.create_graph.open_for_document(doc, preferred_source);
        let Some(src) = self.create_graph.source_sheet_id.clone() else {
            return false;
        };
        self.active_dialog = ActiveDialog::CreateGraph { source_sheet_id: Some(src) };
        true
    }

    /// Open `Equalize Scaling...` dialog targeting `layout_id` (`WF-63` / `R13.5`).
    pub fn open_equalize_scaling(&mut self, doc: &ProjectDocument, layout_id: &SheetId) -> bool {
        let Some(ls) = doc.layout_sheet(layout_id) else {
            return false;
        };
        self.equalize_scaling.open_for_layout(doc, ls);
        self.active_dialog = ActiveDialog::EqualizeScaling { layout_sheet_id: ls.id.clone() };
        true
    }

    /// Open `Format Embedded Table...` targeting annotation/panel `target_index` on `sheet_id` (`WF-58` / `R13.4`).
    pub fn open_format_embedded_table(&mut self, doc: &ProjectDocument, sheet_id: &SheetId, target_index: usize) -> bool {
        if let Some(gs) = doc.graph_sheet(sheet_id)
            && self.format_embedded_table.open_for_graph(doc, gs, target_index)
        {
            self.active_dialog = ActiveDialog::FormatEmbeddedTable { sheet_id: gs.id.clone(), target_index, is_layout: false };
            return true;
        }
        if let Some(ls) = doc.layout_sheet(sheet_id)
            && self.format_embedded_table.open_for_layout(doc, ls, target_index)
        {
            self.active_dialog = ActiveDialog::FormatEmbeddedTable { sheet_id: ls.id.clone(), target_index, is_layout: true };
            return true;
        }
        false
    }

    /// Open `Format Image...` targeting embedded image `target_index` on `sheet_id` (`WF-57` / `R13.7`).
    pub fn open_format_image(&mut self, doc: &ProjectDocument, sheet_id: &SheetId, target_index: usize) -> bool {
        if let Some(gs) = doc.graph_sheet(sheet_id)
            && self.format_image.open_for_graph(doc, gs, target_index)
        {
            self.active_dialog = ActiveDialog::FormatImage { sheet_id: gs.id.clone(), target_index, is_layout: false };
            return true;
        }
        if let Some(ls) = doc.layout_sheet(sheet_id)
            && self.format_image.open_for_layout(doc, ls, target_index)
        {
            self.active_dialog = ActiveDialog::FormatImage { sheet_id: ls.id.clone(), target_index, is_layout: true };
            return true;
        }
        false
    }

    /// Open `Cmd+K` Command Palette.
    pub fn open_command_palette(&mut self) {
        self.command_palette.open();
        self.active_dialog = ActiveDialog::CommandPalette;
    }

    /// Open `Checkpoints` manager modal (`R15-GUI-31`).
    pub fn open_checkpoints(&mut self, doc: &ProjectDocument) {
        self.checkpoints.name_draft = format!("Checkpoint {}", doc.checkpoints.len() + 1);
        self.checkpoints.note_draft.clear();
        self.active_dialog = ActiveDialog::Checkpoints;
    }

    /// Open `Print...` dialog for `sheet_id` (or first printable sheet in `doc`).
    pub fn open_print_dialog(&mut self, doc: &ProjectDocument, sheet_id: Option<&SheetId>, discovered_printers: Vec<String>) {
        self.print.open_for_document(doc, sheet_id, discovered_printers);
        let target = self.print.job.sheet_ids.first().cloned().or_else(|| sheet_id.cloned());
        self.active_dialog = ActiveDialog::Print { sheet_id: target };
    }

    /// Confirm `Analyze...`, opening [`ActiveDialog::DuplicateAnalysisPrompt`] if a matching
    /// analysis already exists on the source sheet.
    pub fn submit_analyze_or_prompt(&mut self, doc: &ProjectDocument) -> Option<ToolCommandIntent> {
        match self.analyze.try_build_run_intent(doc) {
            Ok(intent) => {
                self.active_dialog = ActiveDialog::None;
                Some(intent)
            }
            Err(existing_result_ids) if !existing_result_ids.is_empty() => {
                if let (Some(src), Some(entry_id)) = (&self.analyze.source_sheet_id, &self.analyze.selected_entry_id) {
                    self.active_dialog = ActiveDialog::DuplicateAnalysisPrompt {
                        source_sheet_id: src.clone(),
                        existing_result_ids,
                        pending_entry_id: entry_id.clone(),
                    };
                }
                None
            }
            Err(_) => None,
        }
    }

    /// Dismiss any open modal dialog.
    pub fn close_dialog(&mut self) {
        self.active_dialog = ActiveDialog::None;
    }
}
