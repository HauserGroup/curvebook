//! Typed [`EngineCommand`] enum, canonical command dispatch, and single-point typed
//! [`ExternalPathPolicy`] enforcement (`R16.22` Stage 1).

use curvebook_doc::{AnalysisKind, ErrorCode, ProjectDocument, SheetId};
use serde_json::Value;

use super::params::parse_params;
use super::{CommandSpec, Ctx, analysis, edit, export, graph, info, layout, project, registry, sheet, table};
use crate::{CommandOutcome, EngineError, ExternalPathPolicy};

/// Typed path-confinement hook implemented by command parameter structs.
///
/// File-touching `*Params` structs enforce [`ExternalPathPolicy`] on their typed path fields
/// (and any open parameter maps / nested `link_spec` payloads) so both wire (`Session::execute`)
/// and typed (`Session::execute_typed`) callers share one security check.
pub(crate) trait CommandPathAccess {
    fn enforce_path_policy(&mut self, _policy: &ExternalPathPolicy, _doc: &ProjectDocument) -> Result<(), EngineError> {
        Ok(())
    }
}

macro_rules! impl_no_path_access {
    ($($ty:ty),* $(,)?) => {
        $(
            impl CommandPathAccess for $ty {}
        )*
    };
}

macro_rules! impl_opt_path_access {
    ($($ty:ty => $field:ident),* $(,)?) => {
        $(
            impl CommandPathAccess for $ty {
                fn enforce_path_policy(&mut self, policy: &ExternalPathPolicy, _doc: &ProjectDocument) -> Result<(), EngineError> {
                    policy.enforce_opt_path_string(stringify!($field), &mut self.$field)
                }
            }
        )*
    };
}

impl_opt_path_access!(
    project::OpenProjectParams => path,
    project::MergeProjectParams => path,
    project::SaveProjectParams => path,
    project::SaveTemplateParams => path,
    project::ExportPzfxParams => path,
    project::ExportPrismParams => path,
    project::InstantiateTemplateParams => path,
    edit::EditPasteImageParams => path,
    table::ImportCsvParams => path,
    table::ExportCsvParams => path,
    table::ImportPrismParams => path,
    table::ImportPzfxParams => path,
    table::ImportXlsxParams => path,
    table::ImportTidyLongParams => path,
    analysis::ExportResultJsonParams => path,
    analysis::ExportResultCsvParams => path,
    analysis::GenerateReportParams => path,
    analysis::UserEquationListParams => dir,
    analysis::UserEquationIdParams => dir,
    analysis::UserEquationSaveParams => dir,
    analysis::UserEquationCloneBuiltinParams => dir,
    graph::GraphInsertImageParams => path,
    layout::LayoutInsertImageParams => path,
    export::ExportSvgParams => path,
    export::ExportPdfParams => path,
    export::ExportPngParams => path,
    export::ExportTiffParams => path,
    export::ExportEmfParams => path,
);

impl CommandPathAccess for table::PasteLinkParams {
    fn enforce_path_policy(&mut self, policy: &ExternalPathPolicy, _doc: &ProjectDocument) -> Result<(), EngineError> {
        policy.enforce_opt_path_string("source_path", &mut self.source_path)?;
        policy.enforce_opt_value_paths(&mut self.link_spec)
    }
}

fn kind_is_frequency_distribution(kind: Option<&Value>, spec: Option<&Value>) -> bool {
    let check = |val: &Value| -> bool {
        if let Some(raw) = val.as_str() {
            let norm: String = raw.trim().chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
            return matches!(norm.as_str(), "frequencydistribution" | "frequency" | "histogram" | "freqdist" | "statsfrequencydistribution");
        }
        val.as_object().is_some_and(|obj| obj.contains_key("FrequencyDistribution") || obj.contains_key("frequency_distribution"))
    };
    if let Some(val) = kind.filter(|v| !v.is_null()) {
        return check(val);
    }
    spec.and_then(|s| s.get("kind")).is_some_and(check)
}

fn rename_frequency_output_alias(map: &mut serde_json::Map<String, Value>) {
    if !map.contains_key("output_mode")
        && let Some(val) = map.remove("output")
    {
        map.insert(String::from("output_mode"), val);
    }
}

impl CommandPathAccess for analysis::RunAnalysisParams {
    fn enforce_path_policy(&mut self, policy: &ExternalPathPolicy, doc: &ProjectDocument) -> Result<(), EngineError> {
        let is_freq = kind_is_frequency_distribution(self.kind.as_ref(), self.spec.as_ref())
            || self
                .sheet_id
                .as_deref()
                .and_then(|sid| doc.result_sheet(&SheetId::new(sid)))
                .is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::FrequencyDistribution(_)));
        if is_freq {
            rename_frequency_output_alias(&mut self.extra);
        }
        policy.enforce_open_map_paths(&mut self.extra)
    }
}

impl CommandPathAccess for analysis::AnalysisUpdateParams {
    fn enforce_path_policy(&mut self, policy: &ExternalPathPolicy, doc: &ProjectDocument) -> Result<(), EngineError> {
        let is_freq = kind_is_frequency_distribution(self.kind.as_ref(), None)
            || doc.result_sheet(&SheetId::new(&self.sheet_id)).is_some_and(|rs| matches!(rs.analysis.kind, AnalysisKind::FrequencyDistribution(_)));
        if is_freq {
            rename_frequency_output_alias(&mut self.extra);
            if let Some(Value::Object(nested)) = self.params.as_mut() {
                rename_frequency_output_alias(nested);
            }
        }
        policy.enforce_open_map_paths(&mut self.extra)?;
        policy.enforce_opt_value_paths(&mut self.params)
    }
}

impl_no_path_access!(
    project::NewProjectParams,
    project::InspectProjectParams,
    project::RecalculateParams,
    project::CreateCheckpointParams,
    project::ListCheckpointsParams,
    project::CheckpointRefParams,
    edit::EmptyEditParams,
    edit::EditPasteResultTableParams,
    sheet::CreateDataParams,
    sheet::RenameSheetParams,
    sheet::DeleteSheetParams,
    sheet::DuplicateSheetParams,
    sheet::DuplicateFamilyParams,
    sheet::ClonePipelineParams,
    sheet::SheetIdParams,
    sheet::ReorderSheetParams,
    sheet::SelectSheetParams,
    sheet::ExtractResultTabParams,
    sheet::ClearOriginParams,
    sheet::AddFloatingNoteParams,
    sheet::UpdateFloatingNoteParams,
    sheet::DeleteFloatingNoteParams,
    table::SetCellParams,
    table::SetCellsParams,
    table::SetXCellsParams,
    table::SetRowTitlesParams,
    table::SetTitlesParams,
    table::SetSubcolumnTitlesParams,
    table::ExcludeCellsParams,
    table::ExcludeCellsWithReasonParams,
    table::ExclusionAuditReportParams,
    table::ClearCellsParams,
    table::PasteParams,
    table::PasteTransposeParams,
    table::SortRowsParams,
    table::SetVariableRoleParams,
    table::RecodeLevelsParams,
    table::SetCategoricalOrderParams,
    table::SetCalculatedVariableParams,
    table::UnlinkCalculatedVariableParams,
    table::SimulateXyParams,
    table::ConvertArchetypeParams,
    table::SetSubcolumnModeParams,
    table::ImportPlateMapParams,
    table::RandomizeGroupsParams,
    table::RandomSampleRowsParams,
    table::SimulateDistributionsParams,
    info::SetNoteParams,
    info::SetConstantParams,
    info::RemoveConstantParams,
    analysis::AnalyzeRunParams,
    analysis::StatsPvalueStackParams,
    analysis::RetargetDataParams,
    graph::GraphCreateParams,
    graph::GraphInitializeParams,
    graph::GraphSetKindParams,
    graph::GraphSetSpecParams,
    graph::GraphSetAxesParams,
    graph::GraphSetAdditionalTicksParams,
    graph::GraphSetSeriesParams,
    graph::GraphSetRegressionOverlayParams,
    graph::GraphAddComparisonBracketsParams,
    graph::GraphAddAnnotationParams,
    graph::GraphApplyStyleFromParams,
    graph::ApplyCanvasPresetParams,
    graph::PreflightCheckParams,
    graph::GraphFormatSelectedPointsParams,
    graph::GraphSetCompactLetterDisplayParams,
    graph::GraphUpdateImageParams,
    layout::LayoutCreateParams,
    layout::LayoutSetSpecParams,
    layout::LayoutAddPanelParams,
    layout::LayoutAlignOriginsParams,
    layout::LayoutApplyCanvasPresetParams,
    layout::LayoutEqualizeScalingParams,
    layout::LayoutReorderPanelParams,
    layout::LayoutUpdateImageParams,
);

macro_rules! define_engine_commands {
    (
        $(
            $variant:ident => ($id:literal, $params:ty, $exec:path)
        ),* $(,)?
    ) => {
        /// Typed representation of every registered CurveBook engine command.
        ///
        /// Both the JSON wire path ([`crate::Session::execute`]) and the typed in-process path
        /// ([`crate::Session::execute_typed`]) converge onto this enum before enforcing
        /// [`ExternalPathPolicy`], transactional undo/rollback, panic guards, and command execution.
        #[derive(Debug, Clone)]
        pub enum EngineCommand {
            $(
                $variant($params),
            )*
        }

        impl PartialEq for EngineCommand {
            fn eq(&self, other: &Self) -> bool {
                self.command_id() == other.command_id() && self.to_wire_json().ok() == other.to_wire_json().ok()
            }
        }

        impl EngineCommand {
            /// All canonical command IDs covered by [`EngineCommand`].
            pub const ALL_COMMAND_IDS: &'static [&'static str] = &[
                $(
                    $id,
                )*
            ];

            /// Return the canonical dot-delimited command identifier for this command.
            #[must_use]
            pub const fn command_id(&self) -> &'static str {
                match self {
                    $(
                        Self::$variant(_) => $id,
                    )*
                }
            }

            /// Look up the registered [`CommandSpec`] for this command.
            #[must_use]
            pub fn spec(&self) -> &'static CommandSpec {
                registry().get(self.command_id()).unwrap_or_else(|| {
                    unreachable!("EngineCommand `{}` must be registered in cmd::registry()", self.command_id())
                })
            }

            /// Decode a JSON wire parameter payload into a typed [`EngineCommand`] using the
            /// command's registered JSON Schema (reporting RFC-6901 pointer errors and recording
            /// any deprecated alias hits in the active `DeprecationScope`).
            ///
            /// # Errors
            /// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `command_id` is unknown, or
            /// [`ErrorCode::BadInput`] if schema validation or deserialization fails.
            pub fn decode_wire(command_id: &str, raw: Value) -> Result<Self, EngineError> {
                let spec = registry().get(command_id).ok_or_else(|| {
                    EngineError::with_code(ErrorCode::NotFound, format!("unknown engine command `{command_id}`"))
                        .with_remediation("Inspect the command registry to discover valid command IDs.")
                        .with_details(serde_json::json!({ "command_id": command_id }))
                })?;
                Self::decode_wire_with_spec(spec, raw)
            }

            /// Decode a JSON wire parameter payload using an already-resolved [`CommandSpec`].
            pub(crate) fn decode_wire_with_spec(spec: &CommandSpec, raw: Value) -> Result<Self, EngineError> {
                let schema = (spec.input_schema)();
                match spec.id {
                    $(
                        $id => Ok(Self::$variant(parse_params::<$params>(&schema, raw)?)),
                    )*
                    other => Err(EngineError::with_code(ErrorCode::NotFound, format!("unknown engine command `{other}`"))
                        .with_details(serde_json::json!({ "command_id": other }))),
                }
            }

            /// Serialize this typed command's parameters into canonical wire JSON suitable for
            /// `ops.journal` recording and deterministic replay.
            ///
            /// # Errors
            /// Returns [`EngineError`] with [`ErrorCode::InternalError`] if serialization fails.
            pub fn to_wire_json(&self) -> Result<Value, EngineError> {
                let res = match self {
                    $(
                        Self::$variant(p) => serde_json::to_value(p),
                    )*
                };
                res.map_err(|err| {
                    EngineError::with_code(ErrorCode::InternalError, format!("failed serializing `{}` to wire JSON: {err}", self.command_id()))
                })
            }

            /// Enforce [`ExternalPathPolicy`] once on this typed command's file-touching parameters.
            ///
            /// # Errors
            /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] or [`ErrorCode::BadInput`]
            /// when any filesystem path parameter violates `policy`.
            pub(crate) fn enforce_path_policy(&mut self, policy: &ExternalPathPolicy, doc: &ProjectDocument) -> Result<(), EngineError> {
                match self {
                    $(
                        Self::$variant(p) => CommandPathAccess::enforce_path_policy(p, policy, doc),
                    )*
                }
            }

            /// Return `true` when this command carries an explicit `preview_only: true` request flag.
            #[must_use]
            pub const fn is_preview_only_request(&self) -> bool {
                match self {
                    Self::TableConvertArchetype(p) => matches!(p.preview_only, Some(true)),
                    Self::TableSetSubcolumnMode(p) => matches!(p.preview_only, Some(true)),
                    _ => false,
                }
            }

            /// Execute this typed command against `ctx`.
            pub(crate) fn execute(self, ctx: &mut Ctx<'_>) -> Result<CommandOutcome, EngineError> {
                match self {
                    $(
                        Self::$variant(p) => $exec(ctx, p),
                    )*
                }
            }
        }
    };
}

define_engine_commands!(
    // Project
    FileNew => ("file.new", project::NewProjectParams, project::exec_file_new),
    ProjectNew => ("project.new", project::NewProjectParams, project::exec_project_new),
    ProjectOpen => ("project.open", project::OpenProjectParams, project::exec_project_open),
    ProjectMerge => ("project.merge", project::MergeProjectParams, project::exec_project_merge),
    ProjectSave => ("project.save", project::SaveProjectParams, project::exec_project_save),
    ProjectSaveTemplate => ("project.saveTemplate", project::SaveTemplateParams, project::exec_project_save_template),
    ProjectExportPzfx => ("project.exportPzfx", project::ExportPzfxParams, project::exec_project_export_pzfx),
    ProjectExportPrism => ("project.exportPrism", project::ExportPrismParams, project::exec_project_export_prism),
    ProjectInstantiateTemplate => ("project.instantiateTemplate", project::InstantiateTemplateParams, project::exec_project_instantiate_template),
    ProjectInspect => ("project.inspect", project::InspectProjectParams, project::exec_project_inspect),
    ProjectRecalculate => ("project.recalculate", project::RecalculateParams, project::exec_project_recalculate),
    ProjectCreateCheckpoint => ("project.createCheckpoint", project::CreateCheckpointParams, project::exec_project_create_checkpoint),
    ProjectListCheckpoints => ("project.listCheckpoints", project::ListCheckpointsParams, project::exec_project_list_checkpoints),
    ProjectRestoreCheckpoint => ("project.restoreCheckpoint", project::CheckpointRefParams, project::exec_project_restore_checkpoint),
    ProjectDeleteCheckpoint => ("project.deleteCheckpoint", project::CheckpointRefParams, project::exec_project_delete_checkpoint),

    // Edit
    EditUndo => ("edit.undo", edit::EmptyEditParams, edit::exec_edit_undo),
    EditRedo => ("edit.redo", edit::EmptyEditParams, edit::exec_edit_redo),
    EditPasteResultTable => ("edit.pasteResultTable", edit::EditPasteResultTableParams, edit::exec_edit_paste_result_table),
    EditPasteImage => ("edit.pasteImage", edit::EditPasteImageParams, edit::exec_edit_paste_image),

    // Sheet
    SheetCreateData => ("sheet.createData", sheet::CreateDataParams, sheet::exec_sheet_create_data),
    SheetRename => ("sheet.rename", sheet::RenameSheetParams, sheet::exec_sheet_rename),
    SheetDelete => ("sheet.delete", sheet::DeleteSheetParams, sheet::exec_sheet_delete),
    SheetDuplicate => ("sheet.duplicate", sheet::DuplicateSheetParams, sheet::exec_sheet_duplicate),
    SheetDuplicateFamily => ("sheet.duplicateFamily", sheet::DuplicateFamilyParams, sheet::exec_sheet_duplicate_family),
    SheetClonePipeline => ("sheet.clonePipeline", sheet::ClonePipelineParams, sheet::exec_sheet_clone_pipeline),
    SheetFreeze => ("sheet.freeze", sheet::SheetIdParams, sheet::exec_sheet_freeze),
    SheetUnfreeze => ("sheet.unfreeze", sheet::SheetIdParams, sheet::exec_sheet_unfreeze),
    SheetReorder => ("sheet.reorder", sheet::ReorderSheetParams, sheet::exec_sheet_reorder),
    SheetSelect => ("sheet.select", sheet::SelectSheetParams, sheet::exec_sheet_select),
    SheetExtractResultTab => ("sheet.extractResultTab", sheet::ExtractResultTabParams, sheet::exec_sheet_extract_result_tab),
    SheetClearOrigin => ("sheet.clearOrigin", sheet::ClearOriginParams, sheet::exec_sheet_clear_origin),
    SheetAddFloatingNote => ("sheet.addFloatingNote", sheet::AddFloatingNoteParams, sheet::exec_sheet_add_floating_note),
    SheetUpdateFloatingNote => ("sheet.updateFloatingNote", sheet::UpdateFloatingNoteParams, sheet::exec_sheet_update_floating_note),
    SheetDeleteFloatingNote => ("sheet.deleteFloatingNote", sheet::DeleteFloatingNoteParams, sheet::exec_sheet_delete_floating_note),

    // Table
    TableSetCell => ("table.setCell", table::SetCellParams, table::exec_set_cell),
    TableSetCells => ("table.setCells", table::SetCellsParams, table::exec_set_cells),
    TableSetXCells => ("table.setXCells", table::SetXCellsParams, table::exec_set_x_cells),
    TableSetRowTitles => ("table.setRowTitles", table::SetRowTitlesParams, table::exec_set_row_titles),
    TableSetGroupTitles => ("table.setGroupTitles", table::SetTitlesParams, table::exec_set_group_titles),
    TableSetTitles => ("table.setTitles", table::SetTitlesParams, table::exec_set_titles),
    TableSetSubcolumnTitles => ("table.setSubcolumnTitles", table::SetSubcolumnTitlesParams, table::exec_set_subcolumn_titles),
    TableExcludeCells => ("table.excludeCells", table::ExcludeCellsParams, table::exec_exclude_cells),
    TableExcludeCellsWithReason => ("table.excludeCellsWithReason", table::ExcludeCellsWithReasonParams, table::exec_exclude_cells_with_reason),
    TableExclusionAuditReport => ("table.exclusionAuditReport", table::ExclusionAuditReportParams, table::exec_exclusion_audit_report),
    TableClearCells => ("table.clearCells", table::ClearCellsParams, table::exec_clear_cells),
    TablePaste => ("table.paste", table::PasteParams, table::exec_paste),
    TablePasteTranspose => ("table.pasteTranspose", table::PasteTransposeParams, table::exec_paste_transpose),
    TableSortRows => ("table.sortRows", table::SortRowsParams, table::exec_sort_rows),
    TablePasteLink => ("table.pasteLink", table::PasteLinkParams, table::import::exec_paste_link),
    TableImportCsv => ("table.importCsv", table::ImportCsvParams, table::import::exec_import_csv),
    TableExportCsv => ("table.exportCsv", table::ExportCsvParams, table::exec_export_csv),
    TableImportPrism => ("table.importPrism", table::ImportPrismParams, table::import::exec_import_prism),
    TableImportPzfx => ("table.importPzfx", table::ImportPzfxParams, table::import::exec_import_pzfx),
    TableImportXlsx => ("table.importXlsx", table::ImportXlsxParams, table::import::exec_import_xlsx),
    TableSetVariableRole => ("table.setVariableRole", table::SetVariableRoleParams, table::exec_set_variable_role),
    TableRecodeLevels => ("table.recodeLevels", table::RecodeLevelsParams, table::exec_recode_levels),
    TableSetCategoricalOrder => ("table.setCategoricalOrder", table::SetCategoricalOrderParams, table::exec_set_categorical_order),
    TableSetCalculatedVariable => ("table.setCalculatedVariable", table::SetCalculatedVariableParams, table::exec_set_calculated_variable),
    TableUnlinkCalculatedVariable => ("table.unlinkCalculatedVariable", table::UnlinkCalculatedVariableParams, table::exec_unlink_calculated_variable),
    TableSimulateXy => ("table.simulateXy", table::SimulateXyParams, table::simulate::exec_simulate_xy),
    TableConvertArchetype => ("table.convertArchetype", table::ConvertArchetypeParams, table::convert::exec_convert_archetype),
    TableSetSubcolumnMode => ("table.setSubcolumnMode", table::SetSubcolumnModeParams, table::subcolumn_mode::exec_set_subcolumn_mode),
    TableImportPlateMap => ("table.importPlateMap", table::ImportPlateMapParams, table::import::exec_import_plate_map),
    TableImportTidyLong => ("table.importTidyLong", table::ImportTidyLongParams, table::import::exec_import_tidy_long),
    TableRandomizeGroups => ("table.randomizeGroups", table::RandomizeGroupsParams, table::simulate::exec_randomize_groups),
    TableRandomSampleRows => ("table.randomSampleRows", table::RandomSampleRowsParams, table::simulate::exec_random_sample_rows),
    TableSimulateDistributions => ("table.simulateDistributions", table::SimulateDistributionsParams, table::simulate::exec_simulate_distributions),

    // Info
    InfoSetNote => ("info.setNote", info::SetNoteParams, info::exec_info_set_note),
    InfoSetConstant => ("info.setConstant", info::SetConstantParams, info::exec_info_set_constant),
    InfoRemoveConstant => ("info.removeConstant", info::RemoveConstantParams, info::exec_info_remove_constant),

    // Analysis
    AnalyzeRun => ("analyze.run", analysis::AnalyzeRunParams, analysis::exec_analyze_run),
    TransformRun => ("transform.run", analysis::RunAnalysisParams, analysis::exec_transform_run),
    StatsRun => ("stats.run", analysis::RunAnalysisParams, analysis::exec_stats_run),
    FitRun => ("fit.run", analysis::RunAnalysisParams, analysis::exec_fit_run),
    AnalysisAdd => ("analysis.add", analysis::RunAnalysisParams, analysis::exec_analysis_add),
    AnalysisRun => ("analysis.run", analysis::RunAnalysisParams, analysis::exec_analysis_run),
    AnalysisUpdateParams => ("analysis.updateParams", analysis::AnalysisUpdateParams, analysis::exec_analysis_update_params),
    AnalysisRetargetData => ("analysis.retargetData", analysis::RetargetDataParams, analysis::exec_analysis_retarget_data),
    AnalysisExportJson => ("analysis.exportJson", analysis::ExportResultJsonParams, analysis::exec_analysis_export_json),
    AnalysisExportCsv => ("analysis.exportCsv", analysis::ExportResultCsvParams, analysis::exec_analysis_export_csv),
    ResultGenerateReport => ("result.generateReport", analysis::GenerateReportParams, analysis::exec_result_generate_report),
    StatsPvalueStack => ("stats.pvalueStack", analysis::StatsPvalueStackParams, analysis::exec_stats_pvalue_stack),
    FitListUserEquations => ("fit.listUserEquations", analysis::UserEquationListParams, analysis::exec_fit_list_user_equations),
    FitGetUserEquation => ("fit.getUserEquation", analysis::UserEquationIdParams, analysis::exec_fit_get_user_equation),
    FitSaveUserEquation => ("fit.saveUserEquation", analysis::UserEquationSaveParams, analysis::exec_fit_save_user_equation),
    FitDeleteUserEquation => ("fit.deleteUserEquation", analysis::UserEquationIdParams, analysis::exec_fit_delete_user_equation),
    FitCloneBuiltinEquation => ("fit.cloneBuiltinEquation", analysis::UserEquationCloneBuiltinParams, analysis::exec_fit_clone_builtin_equation),

    // Graph
    GraphCreate => ("graph.create", graph::GraphCreateParams, graph::exec_graph_create),
    GraphInitialize => ("graph.initialize", graph::GraphInitializeParams, graph::exec_graph_initialize),
    GraphSetKind => ("graph.setKind", graph::GraphSetKindParams, graph::exec_graph_set_kind),
    GraphSetSpec => ("graph.setSpec", graph::GraphSetSpecParams, graph::exec_graph_set_spec),
    GraphSetAxes => ("graph.setAxes", graph::GraphSetAxesParams, graph::exec_graph_set_axes),
    GraphSetAdditionalTicks => ("graph.setAdditionalTicks", graph::GraphSetAdditionalTicksParams, graph::exec_graph_set_additional_ticks),
    GraphSetSeries => ("graph.setSeries", graph::GraphSetSeriesParams, graph::exec_graph_set_series),
    GraphSetRegressionOverlay => ("graph.setRegressionOverlay", graph::GraphSetRegressionOverlayParams, graph::exec_graph_set_regression_overlay),
    GraphAddComparisonBrackets => ("graph.addComparisonBrackets", graph::GraphAddComparisonBracketsParams, graph::exec_graph_add_comparison_brackets),
    GraphAddAnnotation => ("graph.addAnnotation", graph::GraphAddAnnotationParams, graph::exec_graph_add_annotation),
    GraphApplyStyleFrom => ("graph.applyStyleFrom", graph::GraphApplyStyleFromParams, graph::exec_graph_apply_style_from),
    GraphApplyCanvasPreset => ("graph.applyCanvasPreset", graph::ApplyCanvasPresetParams, graph::exec_graph_apply_canvas_preset),
    GraphPreflightCheck => ("graph.preflightCheck", graph::PreflightCheckParams, graph::exec_graph_preflight_check),
    GraphFormatSelectedPoints => ("graph.formatSelectedPoints", graph::GraphFormatSelectedPointsParams, graph::exec_graph_format_selected_points),
    GraphSetCompactLetterDisplay => ("graph.setCompactLetterDisplay", graph::GraphSetCompactLetterDisplayParams, graph::exec_graph_set_compact_letter_display),
    GraphInsertImage => ("graph.insertImage", graph::GraphInsertImageParams, graph::exec_graph_insert_image),
    GraphUpdateImage => ("graph.updateImage", graph::GraphUpdateImageParams, graph::exec_graph_update_image),

    // Layout
    LayoutCreate => ("layout.create", layout::LayoutCreateParams, layout::exec_layout_create),
    LayoutSetSpec => ("layout.setSpec", layout::LayoutSetSpecParams, layout::exec_layout_set_spec),
    LayoutAddPanel => ("layout.addPanel", layout::LayoutAddPanelParams, layout::exec_layout_add_panel),
    LayoutAlignOrigins => ("layout.alignOrigins", layout::LayoutAlignOriginsParams, layout::exec_layout_align_origins),
    LayoutApplyCanvasPreset => ("layout.applyCanvasPreset", layout::LayoutApplyCanvasPresetParams, layout::exec_layout_apply_canvas_preset),
    LayoutEqualizeScaling => ("layout.equalizeScaling", layout::LayoutEqualizeScalingParams, layout::exec_layout_equalize_scaling),
    LayoutReorderPanel => ("layout.reorderPanel", layout::LayoutReorderPanelParams, layout::exec_layout_reorder_panel),
    LayoutInsertImage => ("layout.insertImage", layout::LayoutInsertImageParams, layout::exec_layout_insert_image),
    LayoutUpdateImage => ("layout.updateImage", layout::LayoutUpdateImageParams, layout::exec_layout_update_image),

    // Export
    ExportSvg => ("export.svg", export::ExportSvgParams, export::exec_export_svg),
    ExportPdf => ("export.pdf", export::ExportPdfParams, export::exec_export_pdf),
    ExportPng => ("export.png", export::ExportPngParams, export::exec_export_png),
    ExportTiff => ("export.tiff", export::ExportTiffParams, export::exec_export_tiff),
    GraphExportSvg => ("graph.exportSvg", export::ExportSvgParams, export::exec_graph_export_svg),
    GraphExportPdf => ("graph.exportPdf", export::ExportPdfParams, export::exec_graph_export_pdf),
    GraphExportPng => ("graph.exportPng", export::ExportPngParams, export::exec_graph_export_png),
    GraphExportEmf => ("graph.exportEmf", export::ExportEmfParams, export::exec_graph_export_emf),
    LayoutExportEmf => ("layout.exportEmf", export::ExportEmfParams, export::exec_layout_export_emf),
);

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    #[test]
    fn engine_command_bijects_with_registry() {
        let reg_ids: BTreeSet<&str> = registry().specs().map(|s| s.id).collect();
        let enum_ids: BTreeSet<&str> = EngineCommand::ALL_COMMAND_IDS.iter().copied().collect();
        assert_eq!(EngineCommand::ALL_COMMAND_IDS.len(), enum_ids.len(), "duplicate ID in EngineCommand::ALL_COMMAND_IDS");
        assert_eq!(enum_ids, reg_ids, "EngineCommand variants must match cmd::registry() 1:1");
    }
}
