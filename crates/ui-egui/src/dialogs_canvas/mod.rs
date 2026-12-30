//! Graph/layout canvas interaction controller, scientific analysis/formatting dialog state
//! machines, and Command Palette (`Cmd+K`) fuzzy matching.
//!
//! Pure dialog state machines live in [`curvebook_ui_state::dialogs_canvas`] and are re-exported
//! here alongside the `UiApp`/`egui_shell`/`UI_COMMANDS`-coupled adapters.

mod command_palette;
mod edit_params;
mod graph_overlays;
mod results_hooks;

#[cfg(test)]
mod tests;

pub use command_palette::{CommandOrigin, CommandPaletteEntry, CommandPaletteState};
pub use curvebook_ui_state::dialogs_canvas::{
    ADVERTISED_ANALYZE_SEARCH_EXAMPLES, ANALYSIS_CATALOG, ActiveDialog, ActiveInspector, AnalysisCatalogItem, AnalysisCategory, AnalyzeDialogState,
    AnalyzeDuplicateChoice, ApplyPipelineDonorCandidate, ApplyPipelineState, ApplyStyleFromState, AssumptionDiagnosticBanner, AvailableHookOption,
    BubblePlotInspectorState, ChangeDataAnalyzedState, ChangeGraphTypeState, ChecklistSeverityFilter, CheckpointsDialogState,
    ConstantHookPickerState, ConvertArchetypeDialogState, CreateGraphDialogState, CsvExcludedExportMode, CsvExportOptionsState, CsvExportTargetKind,
    DocxMethodsScopeChoice, DoseResponseXScale, DuplicateChoice, EditAnalysisParametersState, EqualizeScalingDialogState,
    ExcludeWithReasonDialogState, ExportDocxState, ExportFigureFormat, ExportFigureState, ExportPptxState, FormatEmbeddedTableDialogState,
    FormatImageDialogState, FormatSelectedPointsState, GRAPH_TYPE_OPTIONS, GraphTypeOption, HookTargetKind, ImportThousandsSeparator,
    ImportWizardSavedPreset, InsertModelEquationDialogState, MAX_RECENT_NOTICES, MvCorrelationOptions, NoticeKey, NoticeSeverity, OoxmlVectorMode,
    PAGE_PRESETS, PageLayoutComposerState, PairwiseComparisonsState, PptxSlideSizeChoice, PrintDialogState, RandomSampleRowsDialogState,
    RandomizationSchemeKind, RandomizeGroupsDialogState, RemediationKind, ResultSheetViewState, RetargetCandidate, SUMMARY_SUBCOLUMN_MODES,
    SimDistKind, SimulateDistributionsDialogState, SimulatedDistColumnDraft, SplitWorkspaceState, StatusNotice, ThumbnailGlyphKind,
    TwoGroupSubmethodMemory, VariableCandidate, VariableRoleFilter, WizardBlockReshape, WizardColumnSplitMode, active_graph_type_option_id,
    analyze_search_matches, catalog_item_by_id, count_live_pipeline_sheets, curated_entry_ids_for_table_kind, data_column_title, data_row_title,
    default_analysis_kind_for_id, default_analysis_kind_for_table, discover_pipeline_donor_candidates, format_compact_f64,
    format_duplicate_result_labels, graph_supports_pairwise_result, has_applicable_pipeline_pair, next_notice_event_id,
    normalize_analyze_search_text, notice_key_for_command, resolve_compatible_pairwise_results, sanitize_diagnostics_only_text_for_shortcut,
    sheet_subcolumn_mode, subcolumn_mode_label, subcolumn_mode_slug, subcolumn_mode_wire_params, toggle_sorted_col, variable_role_badge,
    variable_role_badge_fg, variable_role_color,
};
#[cfg(test)]
pub(crate) use curvebook_ui_state::dialogs_canvas::{collect_variable_candidates, convert_target_wire_name, draft_forces_reml_mode};
pub(crate) use edit_params::{clear_fit_parameter_inputs, sync_fit_parameter_inputs};
pub use graph_overlays::{build_auto_add_brackets_intent, resolve_bracket_target_graphs};
pub use results_hooks::copy_result_table_to_clipboard;

/// Concrete desktop [`CanvasDialogState`](curvebook_ui_state::dialogs_canvas::CanvasDialogState)
/// parameterized with [`CommandPaletteState`].
pub type CanvasDialogState = curvebook_ui_state::dialogs_canvas::CanvasDialogState<CommandPaletteState>;

impl curvebook_ui_state::dialogs_canvas::CommandPaletteReset for CommandPaletteState {
    fn open(&mut self) {
        CommandPaletteState::open(self);
    }
}
