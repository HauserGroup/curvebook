//! Single-commit `egui_shell` intent definitions, multi-pass merge queue, and settlement committers.

mod executors;
mod stat_params;

pub(crate) use executors::{
    FamilyGoToDownstreamOutcome, FamilyGoToSourceOutcome, FamilySelectOutcome, SplitToggleRequest, apply_brush_point, apply_clear_brush,
    apply_locale, apply_preview_filter, apply_theme_mode, apply_workspace_preset, collect_downstream_sheets_in_nav_order,
    execute_family_go_to_downstream, execute_family_go_to_source, execute_family_select_in_navigator, execute_family_toggle, execute_split_toggle,
    reset_workspace_layout, resolve_source_sheet_for,
};

use curvebook_doc::{ConfidenceLevel, LevelOrderSpec, PValueStackMethod, SheetId, SheetSection, SubcolumnMode, TableKind};
use curvebook_engine::{CommandOutcome, EngineCommand, EngineError, Session};
use curvebook_palette::CanvasPreviewFilter;

use super::{app_modals, transform_modals};
use crate::UiApp;
use crate::dialogs_canvas::{
    ApplyStyleFromState, BubblePlotInspectorState, ChangeGraphTypeState, CreateGraphDialogState, DoseResponseXScale, DuplicateChoice,
    EqualizeScalingDialogState, ExportDocxState, ExportFigureState, ExportPptxState, FormatEmbeddedTableDialogState, FormatImageDialogState,
    FormatSelectedPointsState, InsertModelEquationDialogState, PageLayoutComposerState, PairwiseComparisonsState, PrintDialogState,
    RandomSampleRowsDialogState, RandomizeGroupsDialogState, SimulateDistributionsDialogState, VariableRoleFilter,
};
use crate::grid_view::{ImportOriginKind, ImportPasteWizardState, ImportReshapeState};
use crate::import_preview_state::{SpreadsheetImportPreviewState, SpreadsheetImportRequest};
use crate::power_wizard::PowerWizardState;
use crate::theme::UiThemeMode;
use crate::workspace_nav::{ActiveWorkspacePane, GallerySortOrder, NavigatorNestingMode};

/// Target CI method cycled inside the Contingency `EditAnalysisParameters` modal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContingencyCiTarget {
    OddsRatio,
    RelativeRisk,
    AttributableRisk,
    Diagnostic,
}

/// Diagnostic preview checkbox toggled inside `EditAnalysisParameters`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagToggleFlag {
    QqPlot,
    Residuals,
    Homoscedasticity,
    Checklist,
    Influence,
}

/// Typed `Analyze...` picker and duplicate-analysis disambiguation actions.
#[derive(Debug, Clone, PartialEq)]
pub enum AnalyzePickerIntent {
    ClearSearch,
    SetShowAll { show_all: bool },
    SelectCatalogEntry { entry_id: String },
    SetDoseResponseXScale { scale: DoseResponseXScale },
    TogglePcaPredictor { col: usize },
    SetPcaPredictors { cols: Vec<usize> },
    SetPcrOutcome { col: usize },
    SetMvRoleFilter { filter: VariableRoleFilter },
    ToggleMvVar { col: usize },
    SetOutlierMethod { method: String },
    StepOutlierParam { delta: f64 },
    ToggleOutlierIterative,
    SetPValueStackMethod { method: PValueStackMethod },
    SetPValueStackThreshold { threshold: f64 },
    SetPValueStackColumn { column: Option<usize> },
    SetDuplicateChoice { choice: DuplicateChoice },
    SetDuplicateTarget { target_id: String },
    SetEquationId { equation_id: String },
}

/// Typed `EditAnalysisParameters` statistical modal actions (with `R1`–`R9` predicate gating).
#[derive(Debug, Clone, PartialEq)]
pub enum StatParamsIntent {
    SetCustomTitle { title: String },
    SetOneWayMethod { method: String },
    SelectAllDatasets,
    ToggleDataset { idx: usize },
    ToggleSchematic,
    ToggleGeisserGreenhouse,
    SetResidualCovariance { cov: String },
    SetMultiplicityMethod { slug: String },
    StepMultiplicityThreshold { delta: f64 },
    SetCompareAgainstControl { enabled: bool },
    CycleControlColumn,
    SetCompareSelectedPairs { enabled: bool },
    ToggleSelectedPair { a: usize, b: usize },
    ToggleMultiplicityReportCi,
    ToggleEffectSizes,
    SetPValueFormat { slug: String },
    StepPValueDigits { delta: i32 },
    SetShowSignificanceStars { show: bool },
    StepTwoGroupHypothetical { delta: f64 },
    CycleContingencyCi { which: ContingencyCiTarget },
    ToggleCorrAllPairs,
    ToggleCorrHeatmap,
    TogglePcaBiplot,
    ToggleClusteringDendrogram,
    ToggleCurveCalculusGraph,
    ToggleDiag { flag: DiagToggleFlag },
}

/// User intent captured during an `egui` pass and deferred until `!ctx.will_discard()` settles.
#[derive(Debug, Clone, PartialEq)]
pub enum UiIntent {
    /// Typed engine command executed through [`UiApp::execute_typed`] once layout settles (`R16.22`).
    Exec(Box<EngineCommand>),
    EngineCommand {
        command_id: String,
        params: serde_json::Value,
    },
    EngineCommandGroup {
        commands: Vec<(String, serde_json::Value)>,
    },
    UiCommand {
        command_id: String,
        params: serde_json::Value,
    },
    SetTheme(UiThemeMode),
    SetLocale(String),
    SetUiScale(f32),
    SelectGridCell {
        sheet_id: Option<SheetId>,
        coord: curvebook_tools::GridCellCoord,
    },
    SelectXCell {
        sheet_id: SheetId,
        row: usize,
        subcol: usize,
    },
    ExtendGridSelection {
        sheet_id: Option<SheetId>,
        coord: curvebook_tools::GridCellCoord,
    },
    ToggleGridCell {
        sheet_id: Option<SheetId>,
        coord: curvebook_tools::GridCellCoord,
    },
    SetRowTitlesCollapsed {
        collapsed: bool,
    },
    DialogWidgetClick {
        widget_id: String,
    },
    DialogButtonAction {
        action: String,
    },
    SetTextFieldBuffer {
        widget_id: String,
        text: String,
    },
    OpenProjectFile {
        initial_directory: Option<String>,
    },
    ClearRecentItems,
    CopyResultTable {
        sheet_id: SheetId,
        force_full: bool,
    },
    SetFloatingNotePosition {
        sheet_id: SheetId,
        note_id: String,
        pos_pt: [f64; 2],
    },
    ToggleFloatingNoteCollapsed {
        sheet_id: SheetId,
        note_id: String,
    },
    ClearHookPickerSearch,
    AnalyzePicker(AnalyzePickerIntent),
    StatParams(StatParamsIntent),
    SelectResultTab {
        index: usize,
        sheet_id: Option<SheetId>,
    },
    SetResultReportOptions {
        format: String,
        scope: String,
    },
    OpenGraphInspector {
        sheet_id: Option<SheetId>,
        tab: Option<crate::egui_shell::trailing_studio::GraphStudioTab>,
        axis: Option<u8>,
        series_index: Option<usize>,
    },
    SetFocusPane {
        pane: ActiveWorkspacePane,
    },
    SetCanvasZoom {
        zoom: f64,
    },
    ToggleNavigatorSection {
        section: SheetSection,
    },
    SetNavigatorSectionCollapsed {
        section: SheetSection,
        collapsed: bool,
    },
    SetNavigatorNestedParentCollapsed {
        sheet_id: SheetId,
        collapsed: bool,
    },
    SetNavigatorSearch {
        query: String,
    },
    SetNavigatorNesting {
        mode: NavigatorNestingMode,
    },
    SetSplitRatio {
        ratio: f64,
    },
    ToggleInspectorPin,
    SwitchInspectorTarget {
        sheet_id: SheetId,
    },
    SetPreviewFilter {
        filter: CanvasPreviewFilter,
    },
    SetCompactToolbar {
        compact: bool,
    },
    SetPaletteOpen {
        open: bool,
    },
    OpenCheckpointsDialog,
    SetLauncherOpen {
        open: bool,
    },
    SyncLeadingWidth {
        width_pt: f32,
    },
    SyncTrailingWidth {
        width_pt: f32,
    },
    ToggleLeadingCollapsedRail,
    ToggleTrailingCollapsedRail,
    OpenInspector,
    HistoryBack,
    HistoryForward,
    DismissDiagnosticBanner {
        sheet_id: SheetId,
    },
    /// Hide the figure-export warning notice in the status footer (`R0.36`).
    DismissFigureExportWarning,
    /// Hide the shell status-banner notice outside the Welcome hub (`R0.36`).
    DismissStatusBanner,
    /// Request deletion of `sheet_id`: opens the dependent-sheet confirmation modal when
    /// cascading dependents exist, or executes `sheet.delete` with `cascade: false` for leaf sheets.
    RequestDeleteSheet {
        sheet_id: SheetId,
    },
    /// Open CurveBook's allowlisted citation URL (DOI or repository) in the OS browser (`R14.7`).
    OpenCitationUrl,
    OpenRepositoryUrl,
    OpenHelpEmail,
    OpenManualWebsite,
    OpenGitHubIssues,
    OpenHelpLinksModal,
    OpenRetargetDialog {
        result_sheet_id: SheetId,
        target_data_sheet_id: Option<SheetId>,
    },
    BrushPoint {
        sheet_id: SheetId,
        coord: curvebook_tools::GridCellCoord,
    },
    AddBrushedPoint {
        sheet_id: SheetId,
        coord: curvebook_tools::GridCellCoord,
    },
    ClearBrush,
    SetRetargetSelectedDatasets {
        cols: Vec<usize>,
    },
    UpdateImportReshapeState(Box<ImportReshapeState>),
    SetImportReshapePlateValuesText {
        text: String,
        ensure_default_roles: bool,
    },
    SetConvertArchetypeTarget {
        target_kind: TableKind,
    },
    SetConvertArchetypeSubcolumnMode {
        target_mode: SubcolumnMode,
    },
    RequestTableSubcolumnMode {
        sheet_id: SheetId,
        target_mode: SubcolumnMode,
    },
    ConfirmTableSubcolumnMode {
        sheet_id: SheetId,
    },
    SetExcludeWithReason {
        reason_tag: Option<String>,
        note: Option<String>,
    },
    UpdateFormatSelectedPointsState(Box<FormatSelectedPointsState>),
    UpdateInsertModelEquationState(Box<InsertModelEquationDialogState>),
    SetCommandPaletteQuery {
        query: String,
    },
    SetCommandPaletteSelection {
        selected_index: usize,
    },
    TriggerEasterEgg(crate::search_engine::SearchEasterEgg),
    SetHookPickerSearch {
        query: String,
    },
    SetCheckpointsDraft {
        name: Option<String>,
        note: Option<String>,
    },
    CloseAllModals,
    OpenManageVariables {
        sheet_id: SheetId,
        column: Option<usize>,
    },
    SelectManageVarColumn {
        sheet_id: SheetId,
        column: usize,
    },
    StageManageVarRecode {
        from: String,
        to: String,
    },
    ClearManageVarRecodes,
    ApplyManageVarRecodes {
        sheet_id: SheetId,
    },
    ApplyManageVarOrder {
        sheet_id: SheetId,
        column: usize,
        order: LevelOrderSpec,
        reference_level: Option<String>,
    },
    CloseManageVariables,
    CancelManageVariables {
        revert_steps: usize,
    },
    OpenImportWizard {
        origin: ImportOriginKind,
        is_live_link: bool,
        target_sheet_id: Option<SheetId>,
    },
    UpdateImportWizard(Box<ImportPasteWizardState>),
    PasteClipboardIntoImportReshape,
    CloseImportWizard,
    /// Unified desktop spreadsheet import request (`R10.38`): host supplies the file chooser only
    /// when `request.needs_file()` is true, otherwise opens preview directly for `request.path`.
    RequestSpreadsheetImport(SpreadsheetImportRequest),
    UpdateImportDataPreview(Box<SpreadsheetImportPreviewState>),
    LoadImportDataPreviewPath {
        path: String,
    },
    CommitImportDataPreview,
    OpenPlateMapFromImportPreview,
    CloseImportDataPreview,
    SavePlateMapFile {
        path: String,
    },
    LoadPlateMapFile {
        path: String,
    },
    LoadPlateLayoutFromSheet {
        layout_sheet_id: SheetId,
        x_grid_sheet_id: Option<SheetId>,
        blank_labels: Vec<String>,
        positive_control_labels: Vec<String>,
    },
    ApplyPlateGridsText {
        label_grid_text: String,
        x_grid_text: String,
        blank_labels: Vec<String>,
        positive_control_labels: Vec<String>,
    },
    OpenTransformModal {
        sheet_id: SheetId,
        kind: transform_modals::TransformModalKind,
    },
    CloseTransformModal,
    GridCopySelection,
    GridCutSelection,
    GridPasteFromClipboard {
        start_coord: Option<curvebook_tools::GridCellCoord>,
    },
    GridPasteTransposeFromClipboard {
        start_coord: Option<curvebook_tools::GridCellCoord>,
    },
    PasteXCellText {
        sheet_id: SheetId,
        x_row: usize,
        x_subcol: usize,
        text: String,
    },
    WorkspaceCopy {
        dpi: u16,
    },
    SyncResultSelection {
        sheet_id: SheetId,
        tab_index: usize,
        anchor: (usize, usize),
        focus: (usize, usize),
    },
    CanvasPaste {
        target_sheet_id: SheetId,
        anchor_pt: Option<[f64; 2]>,
    },
    PasteImageFromClipboard {
        target_sheet_id: SheetId,
        anchor_pt: Option<[f64; 2]>,
    },
    SetAnalyzeQuery {
        query: String,
    },
    SetAnalyzeSelectedDatasets {
        cols: Vec<usize>,
    },
    SetEditParamsDraft {
        spec: Box<curvebook_doc::AnalysisSpec>,
    },
    SetEditParamsActiveTab {
        tab: String,
    },
    SetEditParamsConfidence {
        level: ConfidenceLevel,
    },
    SaveEditParamsAsDefault,
    SelectRetargetSource {
        target_data_sheet_id: SheetId,
    },
    SelectHookConstant {
        index: Option<usize>,
    },
    UnlinkHookConstant,
    UpdatePowerWizardState(Box<PowerWizardState>),
    CommitPowerWizard {
        action: String,
    },
    UpdateChangeGraphTypeState(Box<ChangeGraphTypeState>),
    UpdateBubblePlotState(Box<BubblePlotInspectorState>),
    UpdatePairwiseState(Box<PairwiseComparisonsState>),
    UpdatePageLayoutState(Box<PageLayoutComposerState>),
    UpdateExportFigureState(Box<ExportFigureState>),
    UpdateExportPptxState(Box<ExportPptxState>),
    UpdateExportDocxState(Box<ExportDocxState>),
    SaveExportFigureDefault,
    UpdatePrintDialogState(Box<PrintDialogState>),
    UpdateCreateGraphState(Box<CreateGraphDialogState>),
    UpdateEqualizeScalingState(Box<EqualizeScalingDialogState>),
    UpdateFormatEmbeddedTableState(Box<FormatEmbeddedTableDialogState>),
    UpdateFormatImageState(Box<FormatImageDialogState>),
    UpdateApplyStyleState(Box<ApplyStyleFromState>),
    UpdateRandomizeGroupsState(Box<RandomizeGroupsDialogState>),
    UpdateRandomSampleRowsState(Box<RandomSampleRowsDialogState>),
    UpdateSimulateDistributionsState(Box<SimulateDistributionsDialogState>),
    SetGallerySelection {
        sheet_ids: Vec<SheetId>,
    },
    SetGalleryViewOptions {
        search_query: Option<String>,
        sort_order: Option<GallerySortOrder>,
        current_family_only: Option<bool>,
    },
    OpenExportFigure {
        sheet_id: SheetId,
        target_selected: bool,
    },
    OpenPrintForSheets {
        sheet_ids: Vec<SheetId>,
    },
    OpenCsvExportForSheets {
        sheet_ids: Vec<SheetId>,
    },
    PlaceSelectedOntoNewLayout {
        graph_ids: Vec<SheetId>,
    },
    OpenPreferences {
        category: Option<app_modals::PreferencesCategory>,
    },
    ClosePreferences {
        save: bool,
    },
    SetShortcutBinding {
        command_id: String,
        combo: String,
    },
    ResetShortcutBinding {
        command_id: Option<String>,
    },
    UpdatePreferencesDraft(Box<app_modals::PreferencesModalState>),
    ResolveUnsavedChanges {
        action: app_modals::UnsavedCloseAction,
    },
    ResolveWriteConflict {
        action: app_modals::WriteConflictAction,
    },
    OpenFindReplace {
        initial_query: Option<String>,
    },
    CloseFindReplace,
    CloseShellActionModal,
    ExecuteFindReplace {
        replace_all: bool,
        find_query: String,
        replace_with: String,
        match_case: bool,
        match_entire_cell: bool,
    },
    CopyImportWarnings,
    UpdateCsvExportOptions(Box<crate::dialogs_canvas::CsvExportOptionsState>),
    SetFormulaBarInput {
        text: String,
    },
    CommitFormulaBar,
    CancelFormulaBar,
    AcceptFormulaBarCompletion,
    CanvasPinchZoom {
        secondary: bool,
        scale_delta: f64,
        anchor_pt: [f64; 2],
    },
    CanvasPanDelta {
        secondary: bool,
        delta_x: f32,
        delta_y: f32,
    },
    OpenPaletteWithQuery {
        query: String,
    },
    OpenAnalyzeWithCatalog {
        catalog_id: String,
    },
    OpenFitWithEquation {
        equation_id: String,
    },
    JumpToDataColumn {
        sheet_id: SheetId,
        col: usize,
    },
    OpenSheetFind,
    CloseSheetFind,
    RecordSearchRecent(Box<crate::search_engine::UnifiedSearchItem>),
    /// Remove annotation `removed_idx` from `sheet_id` and reconcile canvas selection/editing state across split panes.
    RemoveGraphAnnotation {
        sheet_id: SheetId,
        removed_idx: usize,
    },
}

/// Outcome produced when committing a buffered [`UiIntent`].
#[derive(Debug, Clone, PartialEq)]
pub enum UiIntentOutcome {
    Engine { command_id: String, outcome: CommandOutcome },
    Ui { command_id: String, result: Option<serde_json::Value> },
    ShellUpdated,
}

/// User-facing summary of the first failure in a [`UiIntentBatchResult`], carrying any actionable
/// remediation text and counting additional failures in the same batch (`R10.48`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchErrorSummary {
    pub message: String,
    pub remediation: Option<String>,
    pub extra_error_count: usize,
}

/// Per-intent batch commit report returned by [`PendingUiIntents::commit_all_if_settled`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UiIntentBatchResult {
    pub results: Vec<Result<UiIntentOutcome, EngineError>>,
}

impl UiIntentBatchResult {
    /// Collect all successful [`UiIntentOutcome`] entries in FIFO order.
    #[must_use]
    pub fn outcomes(&self) -> Vec<UiIntentOutcome> {
        self.results.iter().filter_map(|res| res.as_ref().ok().cloned()).collect()
    }

    /// Return the first [`EngineError`] encountered during batch execution, if any.
    #[must_use]
    pub fn first_error(&self) -> Option<&EngineError> {
        self.results.iter().find_map(|res| res.as_ref().err())
    }

    /// Count how many intents failed in this batch.
    #[must_use]
    pub fn error_count(&self) -> usize {
        self.results.iter().filter(|res| res.is_err()).count()
    }

    /// Build a localized user-facing summary for the first [`EngineError`] in this batch,
    /// carrying its remediation text (if any) and noting additional batch failures (`R10.48`).
    #[must_use]
    pub fn first_error_summary(&self, locale: &str) -> Option<BatchErrorSummary> {
        let first = self.first_error()?;
        let extra_error_count = self.error_count().saturating_sub(1);
        let base = first.to_string();
        let message = match extra_error_count {
            0 => base,
            1 => format!("{base} ({})", crate::i18n::tr(locale, "status.toast.more_errors_one")),
            n => format!("{base} (+{n} {})", crate::i18n::tr(locale, "status.toast.more_errors")),
        };
        let remediation = first.remediation.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        Some(BatchErrorSummary { message, remediation, extra_error_count })
    }

    /// Return the first command ID that succeeded in this batch, useful for recovery journal labels.
    #[must_use]
    pub fn first_succeeded_command_id(&self) -> Option<&str> {
        self.results.iter().find_map(|res| match res {
            Ok(UiIntentOutcome::Engine { command_id, .. } | UiIntentOutcome::Ui { command_id, .. }) => Some(command_id.as_str()),
            _ => None,
        })
    }

    /// Convert to `Result<Vec<UiIntentOutcome>, EngineError>`, preserving the first error when any
    /// intent in the batch failed.
    ///
    /// # Errors
    /// Returns the first [`EngineError`] encountered in the batch.
    pub fn into_first_error_result(self) -> Result<Vec<UiIntentOutcome>, EngineError> {
        let mut outcomes = Vec::with_capacity(self.results.len());
        let mut first_err: Option<EngineError> = None;
        for res in self.results {
            match res {
                Ok(out) => outcomes.push(out),
                Err(err) => {
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }
        if let Some(err) = first_err { Err(err) } else { Ok(outcomes) }
    }
}

/// Single-commit FIFO queue buffering GUI intents across discardable `egui` layout passes.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PendingUiIntents {
    queue: Vec<UiIntent>,
}

impl PendingUiIntents {
    /// Construct an empty intent queue.
    #[must_use]
    pub const fn new() -> Self {
        Self { queue: Vec::new() }
    }

    /// Discard all buffered intents without executing them.
    pub fn clear(&mut self) {
        self.queue.clear();
    }

    /// Number of queued intents awaiting frame settlement.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.queue.len()
    }

    /// Returns `true` when no intents are buffered.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.queue.is_empty()
    }

    /// Inspect queued intents in FIFO order.
    #[must_use]
    pub fn intents(&self) -> &[UiIntent] {
        &self.queue
    }

    /// Enqueue a typed [`UiIntent`].
    pub fn push(&mut self, intent: UiIntent) {
        self.queue.push(intent);
    }

    /// Prepend an engine command at the front of the queue so buffered studio edits
    /// always commit before any follow-up action in the same frame (`R17.10`, `#125`).
    pub fn prepend_engine(&mut self, command_id: impl Into<String>, params: serde_json::Value) {
        self.queue.insert(0, UiIntent::EngineCommand { command_id: command_id.into(), params });
    }

    /// Merge intents captured in a subsequent layout pass of the same frame without duplicating
    /// intents already buffered from an earlier discarded pass (`R15-GUI-05`).
    ///
    /// Preserves intra-pass multiplicity: if the earlier pass buffered `k` copies of an intent and
    /// `next_pass` buffers `m` copies, the merged queue retains `max(k, m)` copies in FIFO order.
    pub fn merge_pass(&mut self, next_pass: Self) {
        if self.queue.is_empty() {
            self.queue = next_pass.queue;
            return;
        }
        if next_pass.queue.is_empty() {
            return;
        }
        let mut unmatched_existing = vec![true; self.queue.len()];
        for intent in next_pass.queue {
            if let Some(pos) =
                self.queue.iter().enumerate().position(|(idx, existing)| unmatched_existing.get(idx).copied().unwrap_or(false) && *existing == intent)
            {
                if let Some(slot) = unmatched_existing.get_mut(pos) {
                    *slot = false;
                }
            } else {
                self.queue.push(intent);
            }
        }
    }

    /// Enqueue a typed [`EngineCommand`] to execute once via [`UiApp::execute_typed`] after layout settles.
    pub fn push_exec(&mut self, cmd: EngineCommand) {
        self.queue.push(UiIntent::Exec(Box::new(cmd)));
    }

    /// Enqueue an engine command to execute once via `Caller::Ui` after layout settles.
    pub fn push_engine(&mut self, command_id: impl Into<String>, params: serde_json::Value) {
        self.queue.push(UiIntent::EngineCommand { command_id: command_id.into(), params });
    }

    /// Enqueue a front-end `ui.*` / `app.*` shell command to execute once after layout settles.
    pub fn push_ui(&mut self, command_id: impl Into<String>, params: serde_json::Value) {
        self.queue.push(UiIntent::UiCommand { command_id: command_id.into(), params });
    }

    /// Commit every buffered intent one by one via `Session::execute_as_ui` (`Caller::Ui`) when
    /// `!will_discard`, collecting per-intent results instead of aborting on the first failure.
    ///
    /// When `will_discard` is `true`, leaves the buffered intents intact without executing any
    /// mutations so first-pass input intents survive `egui` layout discard retries and commit once
    /// the frame settles (`R15-GUI-05`).
    ///
    /// Always runs `app.sync_views()` and `sync_history_with_document()` after processing a
    /// non-empty batch so earlier/later mutations never leave views or history stale, and mirrors
    /// the first batch error into `app.canvas_dialogs.status_banner`.
    pub fn commit_all_if_settled(&mut self, app: &mut UiApp, will_discard: bool) -> UiIntentBatchResult {
        if will_discard || self.queue.is_empty() {
            return UiIntentBatchResult::default();
        }
        let pending = std::mem::take(&mut self.queue);
        let mut results = Vec::with_capacity(pending.len());
        let mut had_error = false;
        for intent in pending {
            // Preserve active modal state when a preceding commit intent in the same batch fails
            // (e.g. `ExportFigure` / `CsvExportOptions` queuing `[EngineCommand, CloseAllModals]`; `AUD-10-22`).
            if matches!(intent, UiIntent::CloseAllModals) && had_error {
                continue;
            }
            let res = executors::apply_single_ui_intent(app, intent);
            if res.is_err() {
                had_error = true;
            }
            results.push(res);
        }
        let batch = UiIntentBatchResult { results };
        if let Some(summary) = batch.first_error_summary(&app.locale) {
            app.canvas_dialogs.publish_notice(crate::dialogs_canvas::NoticeSeverity::Error, summary.message, summary.remediation, None);
        }
        app.sync_views();
        app.egui_views.sync_history_with_document(app.session.document());
        batch
    }

    /// Commit buffered intents once via `Session::execute_as_ui` (`Caller::Ui`) when `!will_discard`.
    ///
    /// Applies every queued intent one by one (without dropping later intents on an earlier error),
    /// preserves queued intents while `will_discard` is `true`, always syncs views and navigation
    /// history, and returns the first [`EngineError`] if any failed.
    ///
    /// # Errors
    /// Returns the first [`EngineError`] if any queued engine or UI command fails validation or preconditions.
    pub fn commit_if_settled(&mut self, app: &mut UiApp, will_discard: bool) -> Result<Vec<UiIntentOutcome>, EngineError> {
        self.commit_all_if_settled(app, will_discard).into_first_error_result()
    }

    /// Commit only [`UiIntent::EngineCommand`] items directly on `session` (`Caller::Ui`) when `!will_discard`.
    ///
    /// # Errors
    /// Returns the first [`EngineError`] if any queued command fails.
    pub fn commit_engine_intents_on_session(&mut self, session: &mut Session, will_discard: bool) -> Result<Vec<CommandOutcome>, EngineError> {
        if will_discard || self.queue.is_empty() {
            return Ok(Vec::new());
        }
        let pending = std::mem::take(&mut self.queue);
        let mut outcomes = Vec::new();
        let mut first_err: Option<EngineError> = None;
        for intent in pending {
            match intent {
                UiIntent::Exec(cmd) => match session.execute_typed(*cmd) {
                    Ok(out) => outcomes.push(out),
                    Err(err) => {
                        if first_err.is_none() {
                            first_err = Some(err);
                        }
                    }
                },
                UiIntent::EngineCommand { command_id, params } => match session.execute_as_ui(&command_id, params) {
                    Ok(out) => outcomes.push(out),
                    Err(err) => {
                        if first_err.is_none() {
                            first_err = Some(err);
                        }
                    }
                },
                _ => {}
            }
        }
        if let Some(err) = first_err { Err(err) } else { Ok(outcomes) }
    }
}

#[cfg(test)]
mod tests {
    use super::{PendingUiIntents, UiIntent};
    use crate::UiApp;
    use serde_json::json;

    #[test]
    fn pending_intents_discard_on_multi_pass_and_commit_once_when_settled() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = UiApp::new();
        let mut intents = PendingUiIntents::new();
        let create_params = json!({"sheet_id": "d-1", "title": "Committed Test", "kind": "column", "auto_graph": false});
        intents.push_engine("sheet.createData", create_params.clone());
        let discarded = intents.commit_if_settled(&mut app, true)?;
        assert!(discarded.is_empty());
        // Pass-0 intents stay buffered across discarded passes until the frame settles (`R15-GUI-05`).
        assert_eq!(intents.len(), 1);
        assert_eq!(app.document().total_sheet_count(), 0);

        // Re-running on pass 1 and merging the identical intent deduplicates cleanly.
        let mut pass1 = PendingUiIntents::new();
        pass1.push_engine("sheet.createData", create_params);
        intents.merge_pass(pass1);
        assert_eq!(intents.len(), 1);

        let committed = intents.commit_if_settled(&mut app, false)?;
        assert_eq!(committed.len(), 1);
        assert!(intents.is_empty());
        assert_eq!(app.document().total_sheet_count(), 1);
        assert_eq!(app.session().undo_depth(), 1);
        Ok(())
    }

    #[test]
    fn pending_intents_route_grid_and_dialog_actions_once_settled() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = UiApp::new();
        let sid = curvebook_doc::SheetId::new("d1");
        let mut intents = PendingUiIntents::new();
        intents.push(UiIntent::SelectGridCell { sheet_id: Some(sid.clone()), coord: curvebook_tools::GridCellCoord::new(2, 1, 0) });
        intents.push(UiIntent::SetRowTitlesCollapsed { collapsed: true });
        let outcomes = intents.commit_if_settled(&mut app, false)?;
        assert_eq!(outcomes.len(), 2);
        assert_eq!(app.grid.active_cell_for_sheet(&sid), Some(curvebook_tools::GridCellCoord::new(2, 1, 0)));
        assert_eq!(app.focus_widget_id.as_deref(), Some("grid.cell.2.1.0"));
        assert_eq!(app.grid.row_titles_collapsed_override, Some(true));
        Ok(())
    }

    #[test]
    fn place_selected_onto_new_layout_over_64_warns_user_with_placed_and_skipped_counts() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{DataSheet, GraphSheet, ProjectDocument, SheetId, SubcolumnMode, TableArchetype, XyTable};
        use curvebook_engine::Session;

        let mut doc = ProjectDocument::new("Batch Layout Cap").unwrap();
        let ds = DataSheet::new("xy-1", "Data", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2).unwrap())).unwrap();
        let mut graph_ids = Vec::with_capacity(70);
        let mut graphs = Vec::with_capacity(70);
        for i in 0..70 {
            let gid = SheetId::new(format!("g-{i}"));
            let gs = GraphSheet::new_uninitialized_for_data(gid.clone(), &ds).unwrap();
            graph_ids.push(gid);
            graphs.push(gs);
        }
        doc.add_data_sheet(ds).unwrap();
        for gs in graphs {
            doc.add_graph_sheet(gs).unwrap();
        }
        let mut app = UiApp::from_session(Session::from_document(doc));
        let mut intents = PendingUiIntents::new();
        intents.push(UiIntent::PlaceSelectedOntoNewLayout { graph_ids });
        let outcomes = intents.commit_if_settled(&mut app, false)?;
        assert_eq!(outcomes.len(), 1);

        let banner = app.canvas_dialogs.status_banner.as_deref().expect("overflow placement must warn user");
        assert!(banner.contains("64/70") && banner.contains("6 skipped"), "banner was: {banner}");
        let layout = app.document().layout_sheets.last().expect("created layout");
        assert_eq!(layout.spec.items.len(), 64);
        Ok(())
    }

    #[test]
    fn batch_error_summary_carries_remediation_and_localized_extra_count() -> Result<(), Box<dyn std::error::Error>> {
        let mut app = UiApp::new();
        let _ = app.execute_command("sheet.createData", json!({ "sheet_id": "ds-err", "title": "Data", "kind": "column", "auto_graph": false }))?;

        // 1. Single failing command with remediation: no "more" suffix, remediation preserved.
        let mut single = PendingUiIntents::new();
        single.push_engine("sheet.rename", json!({ "sheet_id": "ds-err", "title": "   " }));
        let batch1 = single.commit_all_if_settled(&mut app, false);
        assert_eq!(batch1.error_count(), 1);
        let msg1 = app.canvas_dialogs.status_banner.as_deref().ok_or("expected single-error banner")?;
        assert!(msg1.contains("title") && !msg1.contains("more"), "unexpected single-error banner: {msg1}");
        assert_eq!(app.canvas_dialogs.status_banner_remediation.as_deref(), Some("Provide a non-empty sheet title."));

        // 2. Two failing commands in English: appends "(and 1 more)" and keeps first remediation.
        let mut pair = PendingUiIntents::new();
        pair.push_engine("sheet.rename", json!({ "sheet_id": "ds-err", "title": "   " }));
        pair.push_engine("project.open", json!({}));
        let batch2 = pair.commit_all_if_settled(&mut app, false);
        assert_eq!(batch2.error_count(), 2);
        let msg2 = app.canvas_dialogs.status_banner.as_deref().ok_or("expected 2-error banner")?;
        assert!(msg2.ends_with("(and 1 more)"), "expected '(and 1 more)' suffix, got: {msg2}");
        assert_eq!(app.canvas_dialogs.status_banner_remediation.as_deref(), Some("Provide a non-empty sheet title."));

        // 3. Three failing commands in German: uses localized "(+2 weitere)" suffix.
        app.locale = String::from("de");
        let mut triple = PendingUiIntents::new();
        triple.push_engine("sheet.rename", json!({ "sheet_id": "ds-err", "title": "   " }));
        triple.push_engine("project.open", json!({}));
        triple.push_engine("sheet.delete", json!({ "sheet_id": "missing-sheet" }));
        let batch3 = triple.commit_all_if_settled(&mut app, false);
        assert_eq!(batch3.error_count(), 3);
        let msg3 = app.canvas_dialogs.status_banner.as_deref().ok_or("expected 3-error banner")?;
        assert!(msg3.ends_with("(+2 weitere)"), "expected localized '(+2 weitere)' suffix, got: {msg3}");
        assert_eq!(app.canvas_dialogs.status_banner_remediation.as_deref(), Some("Provide a non-empty sheet title."));

        // 4. DismissStatusBanner clears both message and remediation.
        let mut dismiss = PendingUiIntents::new();
        dismiss.push(UiIntent::DismissStatusBanner);
        let _ = dismiss.commit_all_if_settled(&mut app, false);
        assert!(app.canvas_dialogs.status_banner.is_none());
        assert!(app.canvas_dialogs.status_banner_remediation.is_none());
        Ok(())
    }

    #[test]
    fn ui_intent_exec_deduplicates_across_passes_and_commits_typed() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_engine::EngineCommand;
        use curvebook_engine::cmd::{sheet, table};

        let mut app = UiApp::new();
        let create_cmd = EngineCommand::SheetCreateData(sheet::CreateDataParams {
            sheet_id: Some(String::from("typed-1")),
            title: Some(String::from("Typed Sheet")),
            kind: Some(String::from("column")),
            rows: Some(3),
            cols: Some(1),
            auto_graph: Some(false),
            ..Default::default()
        });
        let mut pass0 = PendingUiIntents::new();
        pass0.push_exec(create_cmd.clone());
        let mut pass1 = PendingUiIntents::new();
        pass1.push_exec(create_cmd);
        pass0.merge_pass(pass1);
        assert_eq!(pass0.len(), 1, "identical UiIntent::Exec must deduplicate across layout passes");

        // Discarded pass keeps intent buffered without mutating.
        let discarded = pass0.commit_if_settled(&mut app, true)?;
        assert!(discarded.is_empty());
        assert_eq!(pass0.len(), 1);
        assert_eq!(app.document().total_sheet_count(), 0);

        // Settled pass commits via UiApp::execute_typed.
        let outcomes = pass0.commit_if_settled(&mut app, false)?;
        assert_eq!(outcomes.len(), 1);
        assert_eq!(app.document().total_sheet_count(), 1);
        assert_eq!(app.mutation_seq(), 1);

        // commit_engine_intents_on_session also executes UiIntent::Exec directly on Session.
        let mut cell_intents = PendingUiIntents::new();
        cell_intents.push_exec(EngineCommand::TableSetCell(table::SetCellParams {
            sheet_id: String::from("typed-1"),
            coord: table::CoordInput { coord: None, row: Some(0), col: Some(0), subcol: None },
            cell: table::CellPayloadFields { value: json!(42.5), decimal_separator: None, parse_asterisk_exclusion: None, excluded: None },
        }));
        let direct_outcomes = cell_intents.commit_engine_intents_on_session(app.session_mut(), false)?;
        assert_eq!(direct_outcomes.len(), 1);
        assert_eq!(
            app.document()
                .data_sheet(&curvebook_doc::SheetId::new("typed-1"))
                .and_then(|ds| ds.cell(curvebook_doc::CellCoord::new(0, 0, 0)))
                .and_then(|c| c.active_number()),
            Some(42.5)
        );
        Ok(())
    }

    #[test]
    fn shared_shell_executors_and_modal_commits_match_control_parity() -> Result<(), Box<dyn std::error::Error>> {
        use crate::control_io::{dispatch_ui_command, host_routing::commit_active_modal_dialog};
        use crate::dialogs_canvas::ActiveDialog;
        use crate::theme::UiThemeMode;
        use curvebook_palette::CanvasPreviewFilter;

        let mut app = UiApp::new();
        let created = app.execute_command(
            "sheet.createData",
            json!({ "sheet_id": "ds-p", "title": "Parity", "kind": "column", "cols": 2, "rows": 3, "auto_family": false }),
        )?;
        let ds_id = curvebook_doc::SheetId::new(created.payload["sheet_id"].as_str().ok_or("missing ds-p")?);

        // 1. Shared theme / locale / previewFilter / brush executors match control_io JSON parity.
        let mut intents = PendingUiIntents::new();
        intents.push(UiIntent::SetTheme(UiThemeMode::Dark));
        intents.push(UiIntent::SetLocale(String::from("de")));
        intents.push(UiIntent::SetPreviewFilter { filter: CanvasPreviewFilter::Deuteranopia });
        intents.push(UiIntent::BrushPoint { sheet_id: ds_id.clone(), coord: curvebook_tools::GridCellCoord::new(1, 0, 0) });
        let _ = intents.commit_if_settled(&mut app, false)?;
        assert_eq!(app.theme.mode, UiThemeMode::Dark);
        assert_eq!(app.locale, "de");
        assert_eq!(app.preview_filter, CanvasPreviewFilter::Deuteranopia);
        assert_eq!(app.brushed_cell.as_ref().map(|b| (b.sheet_id.as_str(), b.row)), Some(("ds-p", 1)));

        let theme_res = dispatch_ui_command(&mut app, "ui.theme.set", &json!({ "mode": "light" }))?.ok_or("theme res")?;
        assert_eq!(theme_res["mode"], json!("light"));
        let clear_res = dispatch_ui_command(&mut app, "ui.brush.point", &json!({ "clear": true }))?.ok_or("brush clear res")?;
        assert_eq!(clear_res["brushed_cell"], serde_json::Value::Null);
        assert!(app.brushed_cell.is_none());

        // 2. Modal commits route through dialog_actions with exact UiEventOutcome.action parity.
        let doc = app.document().clone();
        assert!(app.canvas_dialogs.open_create_graph(&doc, Some(&ds_id)));
        let out_graph = commit_active_modal_dialog(&mut app, |_, _| Err(String::from("unused")))?;
        assert_eq!(out_graph.action, "dialog.create_graph_committed");
        assert_eq!(out_graph.command_id.as_deref(), Some("graph.create"));
        assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::None));

        let doc = app.document().clone();
        app.canvas_dialogs.open_checkpoints(&doc);
        app.canvas_dialogs.checkpoints.name_draft = String::from("CP-Parity");
        let out_cp = commit_active_modal_dialog(&mut app, |_, _| Err(String::from("unused")))?;
        assert_eq!(out_cp.action, "dialog.checkpoint_created");
        assert_eq!(out_cp.command_id.as_deref(), Some("project.createCheckpoint"));
        assert_eq!(app.document().checkpoints.len(), 1);

        app.canvas_dialogs.active_dialog = ActiveDialog::About;
        let out_about = commit_active_modal_dialog(&mut app, |_, _| Err(String::from("unused")))?;
        assert_eq!(out_about.action, "dialog.closed");
        assert!(matches!(app.canvas_dialogs.active_dialog, ActiveDialog::None));
        Ok(())
    }
}
