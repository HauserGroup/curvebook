//! Typed [`EngineCommand`] enum, canonical command dispatch, and single-point typed
//! [`ExternalPathPolicy`] enforcement (`R16.22` Stage 1).

use curvebook_doc::{AnalysisKind, ErrorCode, ProjectDocument, SheetId};
use serde_json::Value;

use super::params::parse_params;
use super::{CommandGroup, CommandSpec, Ctx, Effects, analysis, edit, export, graph, helpers, info, layout, project, registry, sheet, table};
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

impl CommandPathAccess for table::PasteLinkParams {
    fn enforce_path_policy(&mut self, policy: &ExternalPathPolicy, _doc: &ProjectDocument) -> Result<(), EngineError> {
        policy.enforce_opt_path_string("source_path", &mut self.source_path)?;
        policy.enforce_opt_value_paths(&mut self.link_spec)
    }
}

impl CommandPathAccess for project::RecalculateParams {
    fn enforce_path_policy(&mut self, policy: &ExternalPathPolicy, _doc: &ProjectDocument) -> Result<(), EngineError> {
        if let Some(paths) = self.authorized_external_paths.as_mut() {
            for p in paths.iter_mut() {
                policy.enforce_path_string("authorized_external_paths", p)?;
            }
        }
        Ok(())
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

const MUTATE_IDEMPOTENT: Effects = Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT);
const EXPORT_EFFECTS: Effects = Effects::WRITES_FILESYSTEM.with(Effects::IDEMPOTENT);
const READ_ONLY_IDEMPOTENT: Effects = Effects::NONE.with(Effects::IDEMPOTENT);

macro_rules! define_engine_commands {
    (@shortcut) => { "" };
    (@shortcut $shortcut:expr) => { $shortcut };

    (@schema $params:ty) => { $crate::cmd::params::command_schema::<$params> };
    (@schema $params:ty, $schema:expr) => { $schema };

    (@path_access none, $p:ident, $policy:ident, $doc:ident) => {{
        let _ = ($p, $policy, $doc);
        Ok(())
    }};
    (@path_access opt($field:ident), $p:ident, $policy:ident, $doc:ident) => {{
        let _ = $doc;
        $policy.enforce_opt_path_string(stringify!($field), &mut $p.$field)
    }};
    (@path_access custom, $p:ident, $policy:ident, $doc:ident) => {
        CommandPathAccess::enforce_path_policy($p, $policy, $doc)
    };

    (@preview_only $p:ident) => {{
        let _ = $p;
        false
    }};
    (@preview_only $p:ident, true) => {
        matches!($p.preview_only, Some(true))
    };

    (
        $(
            group $group:expr => $specs_const:ident {
                $(
                    $variant:ident => {
                        id: $id:literal,
                        params: $params:ty,
                        exec: $exec:path,
                        path_access: $path_kind:ident $(($path_arg:ident))?,
                        label: $label:expr,
                        menu_path: $menu_path:expr,
                        $(shortcut: $shortcut:expr,)?
                        summary: $summary:expr,
                        beginner: $beginner:expr,
                        effects: $effects:expr,
                        $(input_schema: $input_schema:expr,)?
                        enabled: $enabled:expr,
                        $(preview_only: $preview_only:tt,)?
                    }
                ),* $(,)?
            }
        )*
    ) => {
        #[allow(non_upper_case_globals)]
        mod generated_specs {
            use super::*;
            $(
                $(
                    pub(super) const $variant: CommandSpec = CommandSpec {
                        id: $id,
                        label: $label,
                        menu_path: $menu_path,
                        shortcut: define_engine_commands!(@shortcut $($shortcut)?),
                        summary: $summary,
                        beginner: $beginner,
                        group: $group,
                        effects: $effects,
                        input_schema: define_engine_commands!(@schema $params $(, $input_schema)?),
                        enabled: $enabled,
                        run: |ctx, raw| EngineCommand::decode_wire_with_spec(&generated_specs::$variant, raw)?.execute(ctx),
                    };
                )*
            )*
        }

        $(
            pub(crate) const $specs_const: &[CommandSpec] = &[
                $(
                    generated_specs::$variant,
                )*
            ];
        )*

        /// Typed representation of every registered CurveBook engine command.
        ///
        /// Both the JSON wire path ([`crate::Session::execute`]) and the typed in-process path
        /// ([`crate::Session::execute_typed`]) converge onto this enum before enforcing
        /// [`ExternalPathPolicy`], transactional undo/rollback, panic guards, and command execution.
        #[derive(Debug, Clone)]
        pub enum EngineCommand {
            $(
                $(
                    $variant($params),
                )*
            )*
        }

        impl PartialEq for EngineCommand {
            fn eq(&self, other: &Self) -> bool {
                self.command_id() == other.command_id() && self.to_wire_json().ok() == other.to_wire_json().ok()
            }
        }

        impl EngineCommand {
            /// All registered [`CommandSpec`] definitions generated from this unified table.
            pub const ALL_SPECS: &'static [CommandSpec] = &[
                $(
                    $(
                        generated_specs::$variant,
                    )*
                )*
            ];

            /// All canonical command IDs covered by [`EngineCommand`].
            pub const ALL_COMMAND_IDS: &'static [&'static str] = &[
                $(
                    $(
                        $id,
                    )*
                )*
            ];

            /// Return the canonical dot-delimited command identifier for this command.
            #[must_use]
            pub const fn command_id(&self) -> &'static str {
                match self {
                    $(
                        $(
                            Self::$variant(_) => $id,
                        )*
                    )*
                }
            }

            /// Return the compile-time [`CommandSpec`] for this command.
            #[must_use]
            pub const fn spec(&self) -> &'static CommandSpec {
                match self {
                    $(
                        $(
                            Self::$variant(_) => &generated_specs::$variant,
                        )*
                    )*
                }
            }

            /// Decode a JSON wire parameter payload into a typed [`EngineCommand`] using the
            /// command's registered JSON Schema (reporting RFC-6901 pointer errors).
            ///
            /// # Errors
            /// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `command_id` is unknown, or
            /// [`ErrorCode::BadInput`] if schema validation or deserialization fails.
            pub fn decode_wire(command_id: &str, raw: Value) -> Result<Self, EngineError> {
                let spec = registry().get(command_id).ok_or_else(|| super::unknown_command_error(command_id))?;
                Self::decode_wire_with_spec(spec, raw)
            }

            /// Decode a JSON wire parameter payload using an already-resolved [`CommandSpec`].
            pub(crate) fn decode_wire_with_spec(spec: &CommandSpec, raw: Value) -> Result<Self, EngineError> {
                match spec.id {
                    $(
                        $(
                            $id => {
                                static SCHEMA: std::sync::OnceLock<Value> = std::sync::OnceLock::new();
                                let schema = SCHEMA.get_or_init(|| (spec.input_schema)());
                                Ok(Self::$variant(parse_params::<$params>(schema, raw)?))
                            }
                        )*
                    )*
                    other => Err(super::unknown_command_error(other)),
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
                        $(
                            Self::$variant(p) => serde_json::to_value(p),
                        )*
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
                        $(
                            Self::$variant(p) => define_engine_commands!(@path_access $path_kind $(($path_arg))?, p, policy, doc),
                        )*
                    )*
                }
            }

            /// Return `true` when this command carries an explicit `preview_only: true` request flag.
            #[must_use]
            pub const fn is_preview_only_request(&self) -> bool {
                match self {
                    $(
                        $(
                            Self::$variant(p) => define_engine_commands!(@preview_only p $(, $preview_only)?),
                        )*
                    )*
                }
            }

            /// Execute this typed command against `ctx`.
            pub(crate) fn execute(self, ctx: &mut Ctx<'_>) -> Result<CommandOutcome, EngineError> {
                match self {
                    $(
                        $(
                            Self::$variant(p) => $exec(ctx, p),
                        )*
                    )*
                }
            }
        }
    };
}

define_engine_commands!(
    group CommandGroup::Project => PROJECT_SPECS {
        FileNew => {
            id: "file.new",
            params: project::NewProjectParams,
            exec: project::exec_file_new,
            path_access: none,
            label: "New Project",
            menu_path: "File/New Project",
            shortcut: "Cmd+N",
            summary: "Create a fresh empty CurveBook project.",
            beginner: "Replaces the active workspace with an empty project document (preserving undo history in this session).",
            effects: Effects::MUTATES_DOCUMENT
                .with(Effects::MAY_DISCARD_DATA)
                .with(Effects::MODIFIES_CHECKPOINTS)
                .with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::always_enabled,
        },
        ProjectNew => {
            id: "project.new",
            params: project::NewProjectParams,
            exec: project::exec_project_new,
            path_access: none,
            label: "New Project",
            menu_path: "File/New Project",
            summary: "Create a fresh empty CurveBook project.",
            beginner: "Creates a clean empty project document with an optional title; alias for `file.new`.",
            effects: Effects::MUTATES_DOCUMENT
                .with(Effects::MAY_DISCARD_DATA)
                .with(Effects::MODIFIES_CHECKPOINTS)
                .with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::always_enabled,
        },
        ProjectOpenExample => {
            id: "project.openExample",
            params: project::OpenExampleParams,
            exec: project::exec_project_open_example,
            path_access: none,
            label: "Open Example",
            menu_path: "File/Open Example",
            summary: "Load one of the built-in scientific example projects into the active session.",
            beginner: "Replaces the active workspace with a built-in example project (either the finished analysis and figure or its starter data table).",
            effects: Effects::MUTATES_DOCUMENT
                .with(Effects::MAY_DISCARD_DATA)
                .with(Effects::MODIFIES_CHECKPOINTS)
                .with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::always_enabled,
        },
        ProjectOpen => {
            id: "project.open",
            params: project::OpenProjectParams,
            exec: project::exec_project_open,
            path_access: opt(path),
            label: "Open Project",
            menu_path: "File/Open",
            shortcut: "Cmd+O",
            summary: "Load a `.curvebook` archive or unpacked `.curvebook.d/` directory.",
            beginner: "Opens a project from a filesystem path or base64 archive payload and replaces the current session document.",
            effects: Effects::MUTATES_DOCUMENT
                .with(Effects::READS_FILESYSTEM)
                .with(Effects::MAY_DISCARD_DATA)
                .with(Effects::MODIFIES_CHECKPOINTS)
                .with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::always_enabled,
        },
        ProjectMerge => {
            id: "project.merge",
            params: project::MergeProjectParams,
            exec: project::exec_project_merge,
            path_access: opt(path),
            label: "Merge Project",
            menu_path: "File/Merge Project...",
            summary: "Merge sheets and referenced image assets from another `.curvebook`, `.curvebook.d/`, or `.cbtemplate` project into the active project.",
            beginner: "Brings data tables, info sheets, results, graphs, layouts, and embedded images from another project into this project in one undoable step without changing the open project's file path.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::READS_FILESYSTEM).with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::always_enabled,
        },
        ProjectSave => {
            id: "project.save",
            params: project::SaveProjectParams,
            exec: project::exec_project_save,
            path_access: opt(path),
            label: "Save Project",
            menu_path: "File/Save",
            shortcut: "Cmd+S",
            summary: "Save the active project atomically to `.curvebook`, unpacked directory, or bytes.",
            beginner: "Serializes the project document using atomic filesystem writes when a path is provided, or returns base64 bytes.",
            effects: Effects::WRITES_FILESYSTEM,
            enabled: helpers::always_enabled,
        },
        ProjectSaveTemplate => {
            id: "project.saveTemplate",
            params: project::SaveTemplateParams,
            exec: project::exec_project_save_template,
            path_access: opt(path),
            label: "Save Template",
            menu_path: "File/Save Template",
            summary: "Export the project structure as a data-stripped `.cbtemplate` file.",
            beginner: "Strips raw data values while preserving table schemas, analyses, graphs, and layouts, then writes atomically to disk or base64.",
            effects: Effects::WRITES_FILESYSTEM,
            enabled: helpers::always_enabled,
        },
        ProjectExportPzfx => {
            id: "project.exportPzfx",
            params: project::ExportPzfxParams,
            exec: project::exec_project_export_pzfx,
            path_access: opt(path),
            label: "Export .pzfx File",
            menu_path: "File/Export/Export .pzfx File...",
            summary: "Export data tables and info sheets as a deterministic `.pzfx` XML file.",
            beginner: "Saves data tables and info sheets only (analyses, graphs, and layouts stay in your `.curvebook` project; written to match the `.pzfx` structure of real files and not tested in other applications) without changing the active file path or unsaved state.",
            effects: Effects::WRITES_FILESYSTEM.with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        ProjectExportPrism => {
            id: "project.exportPrism",
            params: project::ExportPrismParams,
            exec: project::exec_project_export_prism,
            path_access: opt(path),
            label: "Export .prism File",
            menu_path: "File/Export/Export .prism File...",
            summary: "Export data tables, info sheets, and data-sheet floating notes as a deterministic `.prism` archive.",
            beginner: "Writes all eight data-table archetypes, linked info sheets, and data-sheet floating notes as an atomic `.prism` copy (analyses, graphs, and layouts stay in `.curvebook`). Never changes the active file path or unsaved state.",
            effects: Effects::WRITES_FILESYSTEM.with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        ProjectInstantiateTemplate => {
            id: "project.instantiateTemplate",
            params: project::InstantiateTemplateParams,
            exec: project::exec_project_instantiate_template,
            path_access: opt(path),
            label: "New Project from Template",
            menu_path: "File/New From Template",
            summary: "Create a new project from a `.cbtemplate` archive.",
            beginner: "Loads a saved template with its analysis pipelines, graphs, and layouts ready for new experimental data.",
            effects: Effects::MUTATES_DOCUMENT
                .with(Effects::READS_FILESYSTEM)
                .with(Effects::MAY_DISCARD_DATA)
                .with(Effects::MODIFIES_CHECKPOINTS)
                .with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::always_enabled,
        },
        ProjectInspect => {
            id: "project.inspect",
            params: project::InspectProjectParams,
            exec: project::exec_project_inspect,
            path_access: none,
            label: "Inspect Project",
            menu_path: "",
            summary: "Inspect sheet structure, metadata, and upstream dependency edges.",
            beginner: "Returns a structured read-only summary of all sheets, constants, checkpoints, and optional single-sheet dependencies.",
            effects: Effects::IDEMPOTENT,
            enabled: helpers::always_enabled,
        },
        ProjectRecalculate => {
            id: "project.recalculate",
            params: project::RecalculateParams,
            exec: project::exec_project_recalculate,
            path_access: custom,
            label: "Recalculate All",
            menu_path: "Analyze/Recalculate All",
            summary: "Refresh live links and recalculate all downstream analyses and graphs.",
            beginner: "Re-evaluates linked regions, calculated variables, statistical analyses, curve fits, and derived tables in dependency order.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::READS_FILESYSTEM).with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        ProjectCreateCheckpoint => {
            id: "project.createCheckpoint",
            params: project::CreateCheckpointParams,
            exec: project::exec_project_create_checkpoint,
            path_access: none,
            label: "Create Checkpoint",
            menu_path: "File/Checkpoints/Create Checkpoint",
            summary: "Save a named project snapshot checkpoint inside the document.",
            beginner: "Captures a named milestone copy of all sheets so you can restore or branch back to it later.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::MODIFIES_CHECKPOINTS).with(Effects::REQUIRES_WAL_CHECKPOINT),
            enabled: helpers::always_enabled,
        },
        ProjectListCheckpoints => {
            id: "project.listCheckpoints",
            params: project::ListCheckpointsParams,
            exec: project::exec_project_list_checkpoints,
            path_access: none,
            label: "List Checkpoints",
            menu_path: "File/Checkpoints/List Checkpoints",
            summary: "List named checkpoints stored in the project.",
            beginner: "Lists each checkpoint's ID, name, note, and UTC timestamp without dumping full snapshot payloads.",
            effects: Effects::IDEMPOTENT,
            input_schema: crate::cmd::params::empty_object_schema,
            enabled: helpers::always_enabled,
        },
        ProjectRestoreCheckpoint => {
            id: "project.restoreCheckpoint",
            params: project::CheckpointRefParams,
            exec: project::exec_project_restore_checkpoint,
            path_access: none,
            label: "Restore Checkpoint",
            menu_path: "File/Checkpoints/Restore Checkpoint",
            summary: "Restore the document to a previously saved named checkpoint.",
            beginner: "Replaces the current sheets with the chosen checkpoint snapshot while keeping existing checkpoints intact.",
            effects: Effects::MUTATES_DOCUMENT
                .with(Effects::MAY_DISCARD_DATA)
                .with(Effects::MODIFIES_CHECKPOINTS)
                .with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::always_enabled,
        },
        ProjectDeleteCheckpoint => {
            id: "project.deleteCheckpoint",
            params: project::CheckpointRefParams,
            exec: project::exec_project_delete_checkpoint,
            path_access: none,
            label: "Delete Checkpoint",
            menu_path: "File/Checkpoints/Delete Checkpoint",
            summary: "Remove a named checkpoint from the project.",
            beginner: "Deletes a stored checkpoint by ID or name without altering active data sheets.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::MAY_DISCARD_DATA).with(Effects::MODIFIES_CHECKPOINTS),
            enabled: helpers::always_enabled,
        },
    }
    group CommandGroup::Edit => EDIT_SPECS {
        EditUndo => {
            id: "edit.undo",
            params: edit::EmptyEditParams,
            exec: edit::exec_edit_undo,
            path_access: none,
            label: "Undo",
            menu_path: "Edit/Undo",
            shortcut: "Cmd+Z",
            summary: "Undo the most recent document-mutating command.",
            beginner: "Restores the project snapshot captured immediately before the last edit; succeeds with mutated=false when the undo stack is empty.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::REQUIRES_WAL_CHECKPOINT),
            input_schema: crate::cmd::params::empty_object_schema,
            enabled: helpers::always_enabled,
        },
        EditRedo => {
            id: "edit.redo",
            params: edit::EmptyEditParams,
            exec: edit::exec_edit_redo,
            path_access: none,
            label: "Redo",
            menu_path: "Edit/Redo",
            shortcut: "Cmd+Shift+Z",
            summary: "Redo the most recently undone document edit.",
            beginner: "Re-applies the project snapshot reverted by the last undo command; succeeds with mutated=false when the redo stack is empty.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::REQUIRES_WAL_CHECKPOINT),
            input_schema: crate::cmd::params::empty_object_schema,
            enabled: helpers::always_enabled,
        },
        EditPasteResultTable => {
            id: "edit.pasteResultTable",
            params: edit::EditPasteResultTableParams,
            exec: edit::exec_edit_paste_result_table,
            path_access: none,
            label: "Paste Result Table",
            menu_path: "Edit/Paste Special/Paste Result Table",
            summary: "Paste a live result or data table onto a graph annotation or multi-panel layout.",
            beginner: "Places a formatted, auto-updating result table onto the selected graph or layout page.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_graph_or_layout,
        },
        EditPasteImage => {
            id: "edit.pasteImage",
            params: edit::EditPasteImageParams,
            exec: edit::exec_edit_paste_image,
            path_access: opt(path),
            label: "Paste Image",
            menu_path: "Edit/Paste Special/Paste Image",
            summary: "Paste or insert a PNG, JPEG, or TIFF raster image onto a graph annotation or multi-panel layout.",
            beginner: "Pastes an image from bytes, local file path, or existing project asset onto a graph or layout page.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::READS_FILESYSTEM).with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::has_graph_or_layout,
        },
    }
    group CommandGroup::Sheet => SHEET_SPECS {
        SheetCreateData => {
            id: "sheet.createData",
            params: sheet::CreateDataParams,
            exec: sheet::exec_sheet_create_data,
            path_access: none,
            label: "New Data Table",
            menu_path: "Insert/New Data Table",
            shortcut: "Cmd+Shift+T",
            summary: "Create a typed data table sheet and optional paired info/graph sheets.",
            beginner: "Creates one of the eight scientific table archetypes (XY, Column, Grouped, Contingency, Survival, Parts of Whole, Multiple Variables, or Nested).",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
        SheetRename => {
            id: "sheet.rename",
            params: sheet::RenameSheetParams,
            exec: sheet::exec_sheet_rename,
            path_access: none,
            label: "Rename Sheet",
            menu_path: "Edit/Rename Sheet",
            summary: "Rename any sheet in Data, Info, Results, Graphs, or Layouts.",
            beginner: "Updates the display title of a sheet (refusing frozen DataSheets) and refreshes dependent labels.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        SheetDelete => {
            id: "sheet.delete",
            params: sheet::DeleteSheetParams,
            exec: sheet::exec_sheet_delete,
            path_access: none,
            label: "Delete Sheet",
            menu_path: "Edit/Delete Sheet",
            summary: "Delete a sheet and optionally cascade to its dependent family.",
            beginner: "Removes a sheet from the project, blocking deletion on frozen sheets or when `cascade: false` with active dependents.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::MAY_DISCARD_DATA),
            enabled: helpers::always_enabled,
        },
        SheetDuplicate => {
            id: "sheet.duplicate",
            params: sheet::DuplicateSheetParams,
            exec: sheet::exec_sheet_duplicate,
            path_access: none,
            label: "Duplicate Sheet",
            menu_path: "Insert/Duplicate Sheet",
            summary: "Duplicate a single sheet within its section.",
            beginner: "Creates an independent copy of one Data, Info, Result, Graph, or Layout sheet.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
        SheetDuplicateFamily => {
            id: "sheet.duplicateFamily",
            params: sheet::DuplicateFamilyParams,
            exec: sheet::exec_sheet_duplicate_family,
            path_access: none,
            label: "Duplicate Family",
            menu_path: "Insert/Duplicate Family",
            summary: "Duplicate a data sheet together with its paired info, analyses, graphs, and layouts.",
            beginner: "Clones a complete linked family of sheets so all formulas, analyses, and figures remain wired to the copied table.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
        SheetClonePipeline => {
            id: "sheet.clonePipeline",
            params: sheet::ClonePipelineParams,
            exec: sheet::exec_sheet_clone_pipeline,
            path_access: none,
            label: "Clone Pipeline",
            menu_path: "Insert/Clone Pipeline",
            summary: "Clone a table structure and downstream analysis/graph/layout pipeline for a new experimental run.",
            beginner: "Creates a new table preserving X coordinates, analyses, graphs, and layouts while clearing Y replicates for new measurements.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
        SheetApplyPipeline => {
            id: "sheet.applyPipeline",
            params: sheet::ApplyPipelineParams,
            exec: sheet::exec_sheet_apply_pipeline,
            path_access: none,
            label: "Apply Pipeline From",
            menu_path: "Analyze/Apply Pipeline From",
            summary: "Apply a donor table's live analyses, graphs, and optional layouts onto one or more already-populated data tables.",
            beginner: "Repeats an existing table's analyses and styled graphs onto one or more populated data tables of the same type.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
        SheetFreeze => {
            id: "sheet.freeze",
            params: sheet::SheetIdParams,
            exec: sheet::exec_sheet_freeze,
            path_access: none,
            label: "Freeze Sheet",
            menu_path: "Edit/Freeze Sheet",
            summary: "Lock a DataSheet against accidental cell, link, or structural edits.",
            beginner: "Prevents mutations, link refreshes, renaming, and deletion on a DataSheet while allowing downstream reads and graphs.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        SheetUnfreeze => {
            id: "sheet.unfreeze",
            params: sheet::SheetIdParams,
            exec: sheet::exec_sheet_unfreeze,
            path_access: none,
            label: "Unfreeze Sheet",
            menu_path: "Edit/Unfreeze Sheet",
            summary: "Unlock a frozen DataSheet and recalculate linked dependents.",
            beginner: "Restores mutability to a frozen DataSheet and triggers immediate link/DAG recalculation.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        SheetReorder => {
            id: "sheet.reorder",
            params: sheet::ReorderSheetParams,
            exec: sheet::exec_sheet_reorder,
            path_access: none,
            label: "Reorder Sheet",
            menu_path: "Edit/Reorder Sheet",
            summary: "Reorder sheets within a project navigator folder.",
            beginner: "Moves a sheet to a new index by (`sheet_id`, `index`), by (`folder`, `from_index`, `to_index`), or by explicit `order` array.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        SheetSelect => {
            id: "sheet.select",
            params: sheet::SelectSheetParams,
            exec: sheet::exec_sheet_select,
            path_access: none,
            label: "Select Sheet",
            menu_path: "View/Select Sheet",
            summary: "Select the active sheet in the navigator or family pane.",
            beginner: "Focuses a sheet in the navigator (`mode: \"navigator\"`) or sub-sheet family view (`mode: \"family\"`).",
            effects: Effects::CHANGES_UI_STATE.with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        SheetExtractResultTab => {
            id: "sheet.extractResultTab",
            params: sheet::ExtractResultTabParams,
            exec: sheet::exec_sheet_extract_result_tab,
            path_access: none,
            label: "Extract Result Tab",
            menu_path: "Insert/Extract Result Tab",
            summary: "Create a reactive linked DataSheet from a ResultSheet sub-tab (such as PC scores, residuals, or cleaned data).",
            beginner: "Copies a computed result table tab into a new linked data table so you can analyze or graph it.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_result_sheet,
        },
        SheetClearOrigin => {
            id: "sheet.clearOrigin",
            params: sheet::ClearOriginParams,
            exec: sheet::exec_sheet_clear_origin,
            path_access: none,
            label: "Clear Origin Badge",
            menu_path: "Change/Clear Origin Badge",
            summary: "Clear the merge/import origin badge from one sheet or every sheet from the same source file.",
            beginner: "Removes the navigator provenance badge from a single sheet or from all sheets merged from the same source file without changing titles or data.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        SheetAddFloatingNote => {
            id: "sheet.addFloatingNote",
            params: sheet::AddFloatingNoteParams,
            exec: sheet::exec_sheet_add_floating_note,
            path_access: none,
            label: "Add Floating Note",
            menu_path: "Insert/Floating Note",
            summary: "Attach a collapsible Markdown floating note callout to any Data, Info, Analysis, Graph, or Layout sheet.",
            beginner: "Adds a movable sticky note with Markdown text and color presets to the active sheet.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
        SheetUpdateFloatingNote => {
            id: "sheet.updateFloatingNote",
            params: sheet::UpdateFloatingNoteParams,
            exec: sheet::exec_sheet_update_floating_note,
            path_access: none,
            label: "Update Floating Note",
            menu_path: "Change/Floating Note",
            summary: "Update the Markdown text, bounds, fill color, or minimized state of an existing floating note on a sheet.",
            beginner: "Edits an existing sticky note's text, position, size, background color, or collapsed state.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        SheetDeleteFloatingNote => {
            id: "sheet.deleteFloatingNote",
            params: sheet::DeleteFloatingNoteParams,
            exec: sheet::exec_sheet_delete_floating_note,
            path_access: none,
            label: "Delete Floating Note",
            menu_path: "Edit/Delete Floating Note",
            summary: "Delete a floating note callout from a Data, Info, Analysis, Graph, or Layout sheet.",
            beginner: "Removes a sticky note from its owning sheet.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::MAY_DISCARD_DATA),
            enabled: helpers::always_enabled,
        },
    }
    group CommandGroup::Table => TABLE_SPECS {
        TableSetCell => {
            id: "table.setCell",
            params: table::SetCellParams,
            exec: table::exec_set_cell,
            path_access: none,
            label: "Set Cell Value",
            menu_path: "Edit/Set Cell Value",
            summary: "Set or update a single data cell value and optional exclusion flag, then recalculate downstream sheets.",
            beginner: "Enter or edit one cell in a data table. Connected analyses and graphs refresh automatically.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_data_sheet,
        },
        TableSetCells => {
            id: "table.setCells",
            params: table::SetCellsParams,
            exec: table::exec_set_cells,
            path_access: none,
            label: "Set Multiple Cells",
            menu_path: "Edit/Set Multiple Cells",
            summary: "Apply a batch of cell edits or a 2D row/column block to a data table, then recalculate.",
            beginner: "Update multiple cells in a data table at once from a list of edits or a 2D grid.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_data_sheet,
        },
        TableSetXCells => {
            id: "table.setXCells",
            params: table::SetXCellsParams,
            exec: table::exec_set_x_cells,
            path_access: none,
            label: "Set X / Time Column",
            menu_path: "Edit/Set X Values",
            summary: "Set one or more X or elapsed-time column cells on an XY or Survival table.",
            beginner: "Fill or edit values in the X (or Survival time) column.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_data_sheet,
        },
        TableSetRowTitles => {
            id: "table.setRowTitles",
            params: table::SetRowTitlesParams,
            exec: table::exec_set_row_titles,
            path_access: none,
            label: "Set Row Titles",
            menu_path: "Change/Set Row Titles",
            summary: "Set or clear one or more row titles (or PartsOfWhole slice labels) in a data table.",
            beginner: "Label rows along the left edge of a data table.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_data_sheet,
        },
        TableSetGroupTitles => {
            id: "table.setGroupTitles",
            params: table::SetTitlesParams,
            exec: table::exec_set_group_titles,
            path_access: none,
            label: "Set Group Column Titles",
            menu_path: "Change/Set Column Titles",
            summary: "Set group/dataset titles, X/time title, factor titles, or row titles on a data table.",
            beginner: "Rename columns, X/time headers, or factor titles in a data table.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_data_sheet,
        },
        TableSetTitles => {
            id: "table.setTitles",
            params: table::SetTitlesParams,
            exec: table::exec_set_titles,
            path_access: none,
            label: "Set Column Titles",
            menu_path: "Change/Set Column Titles",
            summary: "Set dataset column titles, X/time title, factor titles, or row titles on a data table.",
            beginner: "Rename column headers, X/time title, or factor titles in a data table.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_data_sheet,
        },
        TableSetSubcolumnTitles => {
            id: "table.setSubcolumnTitles",
            params: table::SetSubcolumnTitlesParams,
            exec: table::exec_set_subcolumn_titles,
            path_access: none,
            label: "Set Subcolumn Titles",
            menu_path: "Change/Set Subcolumn Titles",
            summary: "Set explicit subcolumn titles on a Nested data table across one or all groups.",
            beginner: "Rename nested replicate subcolumns for a specific group or all groups.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_nested_sheet,
        },
        TableExcludeCells => {
            id: "table.excludeCells",
            params: table::ExcludeCellsParams,
            exec: table::exec_exclude_cells,
            path_access: none,
            label: "Exclude Cells",
            menu_path: "Edit/Exclusions/Exclude Cells",
            shortcut: "Cmd+E",
            summary: "Toggle the exclusion mask on single cells, cell lists, or ranges (including X/time cells).",
            beginner: "Exclude or include selected values so analyses ignore them without deleting data.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_data_sheet,
        },
        TableExcludeCellsWithReason => {
            id: "table.excludeCellsWithReason",
            params: table::ExcludeCellsWithReasonParams,
            exec: table::exec_exclude_cells_with_reason,
            path_access: none,
            label: "Exclude Cells with Reason",
            menu_path: "Edit/Exclusions/Exclude Cells with Reason",
            summary: "Exclude cells and attach a structured audit reason tag, note, and UTC timestamp.",
            beginner: "Exclude values while recording a reason tag and audit timestamp for review.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::REQUIRES_WAL_CHECKPOINT),
            enabled: helpers::has_data_sheet,
        },
        TableExclusionAuditReport => {
            id: "table.exclusionAuditReport",
            params: table::ExclusionAuditReportParams,
            exec: table::exec_exclusion_audit_report,
            path_access: none,
            label: "Exclusion Audit Report",
            menu_path: "Edit/Exclusions/Exclusion Audit Report",
            summary: "Generate a read-only audit report of excluded cells and their reason annotations.",
            beginner: "Inspect all excluded values and audit reasons across one sheet or the entire project.",
            effects: Effects::NONE.with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        TableClearCells => {
            id: "table.clearCells",
            params: table::ClearCellsParams,
            exec: table::exec_clear_cells,
            path_access: none,
            label: "Clear Cells",
            menu_path: "Edit/Clear Cells",
            summary: "Clear single cells, lists, ranges, or an entire table, optionally breaking live links.",
            beginner: "Erase values from selected cells or clear the entire data table.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::MAY_DISCARD_DATA).with(Effects::IDEMPOTENT),
            enabled: helpers::has_data_sheet,
        },
        TableInsertRows => {
            id: "table.insertRows",
            params: table::InsertRowsParams,
            exec: table::exec_insert_rows,
            path_access: none,
            label: "Insert Rows",
            menu_path: "Insert/Insert Column or Rows\u{2026}",
            summary: "Insert one or more blank rows at a specified row index or append at the end of a data table.",
            beginner: "Insert empty rows into any structured or multiple-variables data table.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_data_sheet,
        },
        TableInsertColumn => {
            id: "table.insertColumn",
            params: table::InsertColumnParams,
            exec: table::exec_insert_column,
            path_access: none,
            label: "Insert Column",
            menu_path: "Insert/Insert Column or Rows\u{2026}",
            summary: "Insert a new empty data set, cohort, group, or variable column into a data table.",
            beginner: "Add a new column at a chosen position or at the end of a data table.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_data_sheet,
        },
        TableDuplicateColumn => {
            id: "table.duplicateColumn",
            params: table::DuplicateColumnParams,
            exec: table::exec_duplicate_column,
            path_access: none,
            label: "Duplicate Column",
            menu_path: "Edit/Duplicate Column",
            summary: "Duplicate an existing data set, cohort, group, or variable column in-place without materializing per-cell payloads.",
            beginner: "Append a copy of an existing column, preserving values, exclusions, and subcolumn titles.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_data_sheet,
        },
        TablePaste => {
            id: "table.paste",
            params: table::PasteParams,
            exec: table::exec_paste,
            path_access: none,
            label: "Paste Special\u{2026}",
            menu_path: "Edit/Paste Special/Paste Special\u{2026}",
            shortcut: "Cmd+Shift+V",
            summary: "Paste delimited clipboard text or a 2D cell grid into a table with placement, transpose, and filter options.",
            beginner: "Paste tabular data into a table starting at an anchor cell, optionally transposing or filtering.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_data_sheet,
        },
        TablePasteTranspose => {
            id: "table.pasteTranspose",
            params: table::PasteTransposeParams,
            exec: table::exec_paste_transpose,
            path_access: none,
            label: "Paste Transpose",
            menu_path: "Edit/Paste Special/Paste Transpose",
            summary: "Paste delimited clipboard text or a 2D cell grid transposed (swapping rows and columns) into a table.",
            beginner: "Paste tabular data into a table with rows and columns swapped while preserving exclusions and filter options.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_data_sheet,
        },
        TableSortRows => {
            id: "table.sortRows",
            params: table::SortRowsParams,
            exec: table::exec_sort_rows,
            path_access: none,
            label: "Sort Rows",
            menu_path: "Edit/Sort Rows",
            summary: "Stably sort rows of a data table ascending or descending by a column, X/time column, or row titles.",
            beginner: "Reorder rows in a data table by a column, X/time values, or row titles while keeping exclusions, well origins, and graph overrides aligned.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_data_sheet,
        },
        TablePasteLink => {
            id: "table.pasteLink",
            params: table::PasteLinkParams,
            exec: table::import::exec_paste_link,
            path_access: custom,
            label: "Paste Link",
            menu_path: "Edit/Paste Special/Paste Link",
            summary: "Attach a live linked region from an internal sheet or external delimited file and sync immediately.",
            beginner: "Link a range from another sheet or CSV/TSV file so updates flow through automatically.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::READS_FILESYSTEM),
            enabled: helpers::has_data_sheet,
        },
        TableImportCsv => {
            id: "table.importCsv",
            params: table::ImportCsvParams,
            exec: table::import::exec_import_csv,
            path_access: opt(path),
            label: "Import CSV / TSV",
            menu_path: "File/Import/CSV or TSV",
            summary: "Import CSV or TSV data from a file path or inline text into a new or existing data table.",
            beginner: "Create a new data table or populate an existing one from a CSV or TSV file.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::READS_FILESYSTEM).with(Effects::MAY_DISCARD_DATA),
            enabled: helpers::always_enabled,
        },
        TableExportCsv => {
            id: "table.exportCsv",
            params: table::ExportCsvParams,
            exec: table::exec_export_csv,
            path_access: opt(path),
            label: "Export Table CSV / TSV",
            menu_path: "File/Export/Table CSV",
            summary: "Export a data or result sheet to CSV/TSV text and optionally write atomically to disk.",
            beginner: "Save a data or result table as CSV or TSV without changing the project.",
            effects: Effects::WRITES_FILESYSTEM.with(Effects::IDEMPOTENT),
            enabled: helpers::has_data_or_result_sheet,
        },
        TableImportPrism => {
            id: "table.importPrism",
            params: table::ImportPrismParams,
            exec: table::import::exec_import_prism,
            path_access: opt(path),
            label: "Import .prism files",
            menu_path: "File/Import/.prism files",
            summary: "Import .prism files from disk, base64, or raw byte array.",
            beginner: "Open or merge .prism files into the project.",
            effects: Effects::MUTATES_DOCUMENT
                .with(Effects::READS_FILESYSTEM)
                .with(Effects::MAY_DISCARD_DATA)
                .with(Effects::MODIFIES_CHECKPOINTS)
                .with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::always_enabled,
        },
        TableImportPzfx => {
            id: "table.importPzfx",
            params: table::ImportPzfxParams,
            exec: table::import::exec_import_pzfx,
            path_access: opt(path),
            label: "Import .pzfx files",
            menu_path: "File/Import/.pzfx files",
            summary: "Import .pzfx files from disk, inline XML string, or base64 payload.",
            beginner: "Open or merge .pzfx files into the project.",
            effects: Effects::MUTATES_DOCUMENT
                .with(Effects::READS_FILESYSTEM)
                .with(Effects::MAY_DISCARD_DATA)
                .with(Effects::MODIFIES_CHECKPOINTS)
                .with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::always_enabled,
        },
        TableImportXlsx => {
            id: "table.importXlsx",
            params: table::ImportXlsxParams,
            exec: table::import::exec_import_xlsx,
            path_access: opt(path),
            label: "Import XLSX Workbook",
            menu_path: "File/Import/XLSX Workbook",
            summary: "Import one or more worksheets (or list available sheets) from an .xlsx workbook file, base64, or byte array.",
            beginner: "Open or merge worksheets from a spreadsheet workbook (.xlsx) into the project.",
            effects: Effects::MUTATES_DOCUMENT
                .with(Effects::READS_FILESYSTEM)
                .with(Effects::MAY_DISCARD_DATA)
                .with(Effects::MODIFIES_CHECKPOINTS)
                .with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::always_enabled,
        },
        TableSetVariableRole => {
            id: "table.setVariableRole",
            params: table::SetVariableRoleParams,
            exec: table::exec_set_variable_role,
            path_access: none,
            label: "Set Variable Role",
            menu_path: "Change/Variable Properties",
            summary: "Lock or re-infer the analytical role of a column in a MultipleVariables table.",
            beginner: "Mark a variable column as continuous, categorical, label, calculated, or auto-inferred.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_multivar_sheet,
        },
        TableRecodeLevels => {
            id: "table.recodeLevels",
            params: table::RecodeLevelsParams,
            exec: table::exec_recode_levels,
            path_access: none,
            label: "Recode Categorical Levels",
            menu_path: "Change/Recode Levels",
            summary: "Map and rewrite categorical values in a MultipleVariables column.",
            beginner: "Rename or merge category labels within a MultipleVariables column.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_multivar_sheet,
        },
        TableSetCategoricalOrder => {
            id: "table.setCategoricalOrder",
            params: table::SetCategoricalOrderParams,
            exec: table::exec_set_categorical_order,
            path_access: none,
            label: "Set Categorical Order",
            menu_path: "Change/Set Categorical Order",
            summary: "Configure display/reference ordering of categorical levels in a MultipleVariables column.",
            beginner: "Choose how categories are ordered (explicit list, alphabetical, entry order, or frequency).",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_multivar_sheet,
        },
        TableSetCalculatedVariable => {
            id: "table.setCalculatedVariable",
            params: table::SetCalculatedVariableParams,
            exec: table::exec_set_calculated_variable,
            path_access: none,
            label: "Add / Update Calculated Variable",
            menu_path: "Insert/Calculated Variable",
            summary: "Create or update a formula-driven variable column in a MultipleVariables table and evaluate it.",
            beginner: "Add a computed column whose values update automatically from other variables via a formula.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_multivar_sheet,
        },
        TableUnlinkCalculatedVariable => {
            id: "table.unlinkCalculatedVariable",
            params: table::UnlinkCalculatedVariableParams,
            exec: table::exec_unlink_calculated_variable,
            path_access: none,
            label: "Unlink Calculated Variable",
            menu_path: "Change/Unlink Calculated Variable",
            summary: "Freeze evaluated values of a calculated variable into an editable entered column and remove its live formula.",
            beginner: "Converts a formula-driven column into static entered values while preserving its cells, exclusions, and role.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_multivar_sheet,
        },
        TableSetDisplayDecimals => {
            id: "table.setDisplayDecimals",
            params: table::SetDisplayDecimalsParams,
            exec: table::exec_set_display_decimals,
            path_access: none,
            label: "Set Display Decimals",
            menu_path: "Change/Display Decimals",
            summary: "Set fixed decimal places (or null for automatic) on one column, the XY X column, or all columns in a data table.",
            beginner: "Persist per-column fixed decimal formatting in the project document and exported .pzfx/.prism files.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::IDEMPOTENT),
            enabled: helpers::has_data_sheet,
        },
        TableSimulateXy => {
            id: "table.simulateXy",
            params: table::SimulateXyParams,
            exec: table::simulate::exec_simulate_xy,
            path_access: none,
            label: "Simulate XY Data",
            menu_path: "Insert/Simulate Data",
            summary: "Generate a synthetic XY data sheet from a built-in equation, parameter map, and noise model.",
            beginner: "Create synthetic XY curves with optional Gaussian, relative CV, or Poisson noise.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
        TableConvertArchetype => {
            id: "table.convertArchetype",
            params: table::ConvertArchetypeParams,
            exec: table::convert::exec_convert_archetype,
            path_access: none,
            label: "Convert Table Format",
            menu_path: "Change/Convert Table Structure",
            summary: "Preview or convert a data table between Column, Grouped, XY, and MultipleVariables archetypes.",
            beginner: "Reshape a data table into another structure, previewing any lossy changes before applying.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::MAY_DISCARD_DATA).with(Effects::IDEMPOTENT).with(Effects::SUPPORTS_PREVIEW_ONLY),
            enabled: helpers::has_data_sheet,
            preview_only: true,
        },
        TableSetSubcolumnMode => {
            id: "table.setSubcolumnMode",
            params: table::SetSubcolumnModeParams,
            exec: table::subcolumn_mode::exec_set_subcolumn_mode,
            path_access: none,
            label: "Set Subcolumn Mode",
            menu_path: "Change/Subcolumn Format",
            summary: "Preview or change the replicate or summary subcolumn layout of an XY, Column, or Grouped table in place.",
            beginner: "Adjust the number of replicate subcolumns or switch between summary subcolumn formats while previewing any lossy changes.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::MAY_DISCARD_DATA).with(Effects::SUPPORTS_PREVIEW_ONLY),
            enabled: helpers::has_data_sheet,
            preview_only: true,
        },
        TableImportPlateMap => {
            id: "table.importPlateMap",
            params: table::ImportPlateMapParams,
            exec: table::import::exec_import_plate_map,
            path_access: none,
            label: "Import Plate Map",
            menu_path: "File/Import/Plate Map",
            summary: "Map 96-well or 384-well microplate readings and well roles into a structured data sheet.",
            beginner: "Import 96-well or 384-well plate measurements using a plate template or role map.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
        TableImportTidyLong => {
            id: "table.importTidyLong",
            params: table::ImportTidyLongParams,
            exec: table::import::exec_import_tidy_long,
            path_access: opt(path),
            label: "Import Tidy Long Table",
            menu_path: "File/Import/Tidy Long Table",
            summary: "Pivot a long-format table (rows/headers or CSV/TSV file) into a Column, Grouped, XY, or MultipleVariables sheet.",
            beginner: "Reshape long/tidy tabular records into a grouped or XY data table using column mappings.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::READS_FILESYSTEM),
            enabled: helpers::always_enabled,
        },
        TableRandomizeGroups => {
            id: "table.randomizeGroups",
            params: table::RandomizeGroupsParams,
            exec: table::simulate::exec_randomize_groups,
            path_access: none,
            label: "Randomize Subjects to Groups",
            menu_path: "Change/Randomize Groups",
            summary: "Deterministically allocate subjects across treatment groups (complete-balanced or permuted-block) and upsert ARRIVE constants on an InfoSheet.",
            beginner: "Randomizes subjects into balanced or blocked treatment arms and stores reproducibility metadata on an Info sheet.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
        TableRandomSampleRows => {
            id: "table.randomSampleRows",
            params: table::RandomSampleRowsParams,
            exec: table::simulate::exec_random_sample_rows,
            path_access: none,
            label: "Random Sample Rows",
            menu_path: "Change/Random Sample Rows",
            summary: "Draw a reproducible Fisher-Yates random sample of rows (optional stratification) into a new data sheet.",
            beginner: "Creates a new table containing a seeded simple or stratified random subset of rows from a source sheet.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_data_or_result_sheet,
        },
        TableSimulateDistributions => {
            id: "table.simulateDistributions",
            params: table::SimulateDistributionsParams,
            exec: table::simulate::exec_simulate_distributions,
            path_access: none,
            label: "Simulate Distributions",
            menu_path: "Insert/Simulate Distributions",
            summary: "Generate a Column or MultipleVariables table with columns sampled from Uniform, Gaussian, LogNormal, Binomial, Poisson, or Exponential distributions.",
            beginner: "Creates a new table of seeded random variates drawn from parametric statistical distributions.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
    }
    group CommandGroup::Info => INFO_SPECS {
        InfoSetNote => {
            id: "info.setNote",
            params: info::SetNoteParams,
            exec: info::exec_info_set_note,
            path_access: none,
            label: "Set Info Note",
            menu_path: "Change/Edit Note",
            summary: "Set or append markdown notes on an InfoSheet.",
            beginner: "Updates experiment notes on an InfoSheet (or the InfoSheet linked to a given DataSheet ID).",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
        InfoSetConstant => {
            id: "info.setConstant",
            params: info::SetConstantParams,
            exec: info::exec_info_set_constant,
            path_access: none,
            label: "Set Info Constant",
            menu_path: "Change/Set Constant",
            summary: "Create or update a named InfoSheet constant and recalculate dependents.",
            beginner: "Sets a hookable constant (number, date, or text with optional units) used by formulas, fits, and graph titles.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
        InfoRemoveConstant => {
            id: "info.removeConstant",
            params: info::RemoveConstantParams,
            exec: info::exec_info_remove_constant,
            path_access: none,
            label: "Remove Info Constant",
            menu_path: "Change/Remove Constant",
            summary: "Remove a named constant from an InfoSheet and recalculate dependents.",
            beginner: "Deletes a constant from an InfoSheet and re-evaluates any sheets that depended on it.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
    }
    group CommandGroup::Analysis => ANALYSIS_SPECS {
        AnalyzeRun => {
            id: "analyze.run",
            params: analysis::AnalyzeRunParams,
            exec: analysis::exec_analyze_run,
            path_access: none,
            label: "Run Analyses",
            menu_path: "Analyze/Run Analyses",
            shortcut: "Cmd+Enter",
            summary: "Recalculate all dirty or upstream-dependent analysis result sheets across the project DAG.",
            beginner: "Refreshes every analysis sheet so all tables, stats, and curve fits match the latest data.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::always_enabled,
        },
        TransformRun => {
            id: "transform.run",
            params: analysis::RunAnalysisParams,
            exec: analysis::exec_transform_run,
            path_access: custom,
            label: "Run Transformation",
            menu_path: "Analyze/Transform",
            summary: "Create and execute a mathematical, normalization, baseline, transpose, prune, select, or simulation transformation sheet.",
            beginner: "Runs a reproducible data transformation pipeline on a data sheet and writes the output to a linked result sheet.",
            effects: Effects::MUTATES_DOCUMENT,
            input_schema: crate::cmd::params::command_schema::<analysis::TransformRunSchema>,
            enabled: helpers::has_analyzable_data_sheet,
        },
        StatsRun => {
            id: "stats.run",
            params: analysis::RunAnalysisParams,
            exec: analysis::exec_stats_run,
            path_access: custom,
            label: "Run Statistical Test",
            menu_path: "Analyze/Statistical Test",
            summary: "Create and execute a hypothesis test, ANOVA, contingency, survival, ROC, GLM, or multivariate analysis.",
            beginner: "Runs a statistical test on a compatible data sheet and stores tables, P values, and assumption checks.",
            effects: Effects::MUTATES_DOCUMENT,
            input_schema: crate::cmd::params::command_schema::<analysis::StatsRunSchema>,
            enabled: helpers::has_analyzable_data_sheet,
        },
        FitRun => {
            id: "fit.run",
            params: analysis::RunAnalysisParams,
            exec: analysis::exec_fit_run,
            path_access: custom,
            label: "Run Curve Fit / Regression",
            menu_path: "Analyze/Fit Curve",
            summary: "Create and execute linear, Deming, built-in nonlinear, global shared-parameter, or custom DSL regression.",
            beginner: "Fits a linear or nonlinear dose-response/kinetic curve with confidence bands and model comparisons.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::READS_FILESYSTEM),
            input_schema: crate::cmd::params::command_schema::<analysis::FitRunSchema>,
            enabled: helpers::has_analyzable_data_sheet,
        },
        AnalysisAdd => {
            id: "analysis.add",
            params: analysis::RunAnalysisParams,
            exec: analysis::exec_analysis_add,
            path_access: custom,
            label: "Add Analysis",
            menu_path: "Analyze/Add Analysis",
            summary: "Attach and compute a new analysis of any domain (transform, stats, or regression) for a data sheet.",
            beginner: "Adds a new live analysis sheet linked to an input table and computes its initial results.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::READS_FILESYSTEM),
            input_schema: crate::cmd::params::command_schema::<analysis::AnalysisRunSchema>,
            enabled: helpers::has_analyzable_data_sheet,
        },
        AnalysisRun => {
            id: "analysis.run",
            params: analysis::RunAnalysisParams,
            exec: analysis::exec_analysis_run,
            path_access: custom,
            label: "New / Run Analysis",
            menu_path: "Analyze/Analyze Data",
            summary: "Create and run a new analysis sheet, recalculate an existing result sheet by ID, or recalculate the project when empty.",
            beginner: "Runs a new analysis when source and kind are provided, or refreshes an existing analysis sheet.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::READS_FILESYSTEM),
            input_schema: crate::cmd::params::command_schema::<analysis::AnalysisRunSchema>,
            enabled: helpers::always_enabled,
        },
        AnalysisUpdateParams => {
            id: "analysis.updateParams",
            params: analysis::AnalysisUpdateParams,
            exec: analysis::exec_analysis_update_params,
            path_access: custom,
            label: "Change Analysis Parameters",
            menu_path: "Change/Analysis Parameters",
            summary: "Update analysis kind, confidence level, dataset selection, P-value formatting, or parameter rules and recalculate.",
            beginner: "Modifies settings on an existing result sheet without recreating it and refreshes downstream sheets.",
            effects: MUTATE_IDEMPOTENT.with(Effects::READS_FILESYSTEM),
            enabled: helpers::has_result_sheet,
        },
        AnalysisRetargetData => {
            id: "analysis.retargetData",
            params: analysis::RetargetDataParams,
            exec: analysis::exec_analysis_retarget_data,
            path_access: none,
            label: "Change Data Analyzed",
            menu_path: "Change/Data Analyzed",
            summary: "Rebind an existing analysis result sheet to a different compatible data sheet or subset of datasets.",
            beginner: "Points an existing analysis at a different data table and recalculates it immediately.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_result_sheet,
        },
        AnalysisExportJson => {
            id: "analysis.exportJson",
            params: analysis::ExportResultJsonParams,
            exec: analysis::exec_analysis_export_json,
            path_access: opt(path),
            label: "Export Results (JSON)",
            menu_path: "File/Export/Results (JSON)",
            summary: "Serialize a result sheet (tables, scalars, parameters, checklist) to JSON and optionally save it atomically.",
            beginner: "Exports an analysis result sheet as structured JSON text or saves it to a `.json` file.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_result_sheet,
        },
        AnalysisExportCsv => {
            id: "analysis.exportCsv",
            params: analysis::ExportResultCsvParams,
            exec: analysis::exec_analysis_export_csv,
            path_access: opt(path),
            label: "Export Results (CSV)",
            menu_path: "File/Export/Results (CSV)",
            summary: "Export a specific tab or tidy combined CSV representation of a result sheet and optionally save it atomically.",
            beginner: "Exports result tables to CSV/TSV text with configurable delimiter and decimal separator.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_result_sheet,
        },
        ResultGenerateReport => {
            id: "result.generateReport",
            params: analysis::GenerateReportParams,
            exec: analysis::exec_result_generate_report,
            path_access: opt(path),
            label: "Save Methods Report",
            menu_path: "File/Export/Methods Report",
            summary: "Generate a publication-ready statistical methods prose report in `plain`, `markdown`, or `latex`, optionally saving to disk.",
            beginner: "Creates a narrative methods paragraph describing the statistical test, sample sizes, and options used.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_result_sheet,
        },
        StatsPvalueStack => {
            id: "stats.pvalueStack",
            params: analysis::StatsPvalueStackParams,
            exec: analysis::exec_stats_pvalue_stack,
            path_access: none,
            label: "Multiple Testing p-Value Adjustment",
            menu_path: "Analyze/Multiple Testing p-Value Adjustment",
            summary: "Adjust a column stack of raw P values across 9 FWER/FDR multiplicity procedures and report discoveries.",
            beginner: "Adjusts a column of P values using Bonferroni, Holm, Hochberg, Hommel, Šídák, Holm-Šídák, Benjamini-Hochberg, BKY two-stage, or Benjamini-Yekutieli (short aliases: `bonferroni`, `holm`, `hochberg`, `hommel`, `BH`, `fdr`, `BY`).",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_analyzable_data_sheet,
        },
        FitListUserEquations => {
            id: "fit.listUserEquations",
            params: analysis::UserEquationListParams,
            exec: analysis::exec_fit_list_user_equations,
            path_access: opt(dir),
            label: "List User Equations",
            menu_path: "Analyze/User Equations/List",
            summary: "List saved custom DSL equations.",
            beginner: "Lists all custom curve-fitting equations saved in the local user equation library.",
            effects: Effects::READS_FILESYSTEM.with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        FitGetUserEquation => {
            id: "fit.getUserEquation",
            params: analysis::UserEquationIdParams,
            exec: analysis::exec_fit_get_user_equation,
            path_access: opt(dir),
            label: "Get User Equation",
            menu_path: "Analyze/User Equations/Get",
            summary: "Get a saved custom DSL equation by ID.",
            beginner: "Fetches the DSL source, parameter names, and metadata for one saved user equation.",
            effects: Effects::READS_FILESYSTEM.with(Effects::IDEMPOTENT),
            enabled: helpers::always_enabled,
        },
        FitSaveUserEquation => {
            id: "fit.saveUserEquation",
            params: analysis::UserEquationSaveParams,
            exec: analysis::exec_fit_save_user_equation,
            path_access: opt(dir),
            label: "Save User Equation",
            menu_path: "Analyze/User Equations/Save...",
            summary: "Validate and atomically save a custom DSL equation.",
            beginner: "Compiles and saves a custom curve-fitting equation for reuse across projects.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::always_enabled,
        },
        FitDeleteUserEquation => {
            id: "fit.deleteUserEquation",
            params: analysis::UserEquationIdParams,
            exec: analysis::exec_fit_delete_user_equation,
            path_access: opt(dir),
            label: "Delete User Equation",
            menu_path: "Analyze/User Equations/Delete",
            summary: "Delete a saved custom equation by ID.",
            beginner: "Deletes a custom equation from the local user equation library.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::always_enabled,
        },
        FitCloneBuiltinEquation => {
            id: "fit.cloneBuiltinEquation",
            params: analysis::UserEquationCloneBuiltinParams,
            exec: analysis::exec_fit_clone_builtin_equation,
            path_access: opt(dir),
            label: "Clone Built-in Equation",
            menu_path: "Analyze/User Equations/Clone Built-in...",
            summary: "Clone a built-in equation into an editable DSL template.",
            beginner: "Generates editable DSL source (with constraints and transforms) from any built-in curve-fitting equation.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::always_enabled,
        },
    }
    group CommandGroup::Graph => GRAPH_SPECS {
        GraphCreate => {
            id: "graph.create",
            params: graph::GraphCreateParams,
            exec: graph::exec_graph_create,
            path_access: none,
            label: "New Graph",
            menu_path: "Insert/New Graph",
            summary: "Create a new graph sheet bound to an input data sheet with optional kind, title, and initialization state.",
            beginner: "Creates a new graph linked to one of your data tables.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_analyzable_data_sheet,
        },
        GraphInitialize => {
            id: "graph.initialize",
            params: graph::GraphInitializeParams,
            exec: graph::exec_graph_initialize,
            path_access: none,
            label: "Initialize Graph",
            menu_path: "Change/Initialize",
            summary: "Initialize an uninitialized graph sheet, applying its graph kind and default series styling.",
            beginner: "Chooses an initial plot type for a newly created graph sheet.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphSetKind => {
            id: "graph.setKind",
            params: graph::GraphSetKindParams,
            exec: graph::exec_graph_set_kind,
            path_access: none,
            label: "Change Graph Type",
            menu_path: "Change/Graph Type",
            summary: "Switch a graph's visualization type (XY, column, grouped, survival, multivariate, diagnostic) with optional style reset.",
            beginner: "Changes the chart type of an existing graph without recreating the sheet.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphSetSpec => {
            id: "graph.setSpec",
            params: graph::GraphSetSpecParams,
            exec: graph::exec_graph_set_spec,
            path_access: none,
            label: "Update Graph Specification",
            menu_path: "Change/Format Graph",
            summary: "Patch a graph's full GraphSpec, palette, frame, legend, title, survival options, or multivariate encoding.",
            beginner: "Updates visual graph settings such as palette, frame style, legend, or multivariate channels.",
            effects: MUTATE_IDEMPOTENT,
            input_schema: crate::cmd::params::command_schema::<graph::GraphSetSpecSchema>,
            enabled: helpers::has_graph_sheet,
        },
        GraphSetAxes => {
            id: "graph.setAxes",
            params: graph::GraphSetAxesParams,
            exec: graph::exec_graph_set_axes,
            path_access: none,
            label: "Format Axes",
            menu_path: "Change/Format Axes",
            summary: "Configure X, Y, and right-hand Y2 axes including log/probit/logit scales, segmented breaks, thresholds, and frame presets.",
            beginner: "Adjusts axis limits, log scales, titles, broken-axis gaps, and frame styling.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphSetAdditionalTicks => {
            id: "graph.setAdditionalTicks",
            params: graph::GraphSetAdditionalTicksParams,
            exec: graph::exec_graph_set_additional_ticks,
            path_access: none,
            label: "Set Additional Axis Ticks",
            menu_path: "Change/Additional Ticks",
            summary: "Set custom callout ticks and optional gridlines along the `x`, `y`, or `y2` axis.",
            beginner: "Places custom reference ticks and gridlines at specific axis coordinates.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphSetSeries => {
            id: "graph.setSeries",
            params: graph::GraphSetSeriesParams,
            exec: graph::exec_graph_set_series,
            path_access: none,
            label: "Format Data Series",
            menu_path: "Change/Data on Graph",
            summary: "Style one or all data series: colors, markers, connecting lines, error bars, right-Y binding, or multivariate encoding.",
            beginner: "Customizes markers, connecting lines, error bars, and colors for curves or bars.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphSetRegressionOverlay => {
            id: "graph.setRegressionOverlay",
            params: graph::GraphSetRegressionOverlayParams,
            exec: graph::exec_graph_set_regression_overlay,
            path_access: none,
            label: "Overlay Regression Curve",
            menu_path: "Change/Regression Overlay",
            summary: "Bind or clear a fitted curve overlay with optional confidence/prediction bands on one or all graph series.",
            beginner: "Overlays a curve fit line and confidence ribbons from a result sheet onto your graph.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphAddComparisonBrackets => {
            id: "graph.addComparisonBrackets",
            params: graph::GraphAddComparisonBracketsParams,
            exec: graph::exec_graph_add_comparison_brackets,
            path_access: none,
            label: "Add Pairwise Significance Brackets",
            menu_path: "Insert/Pairwise Comparison Brackets",
            summary: "Add statistical comparison brackets (stars or numeric P/q values) driven by a result sheet's pairwise comparisons.",
            beginner: "Draws significance brackets above compared groups using P values from your statistical test.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphAddAnnotation => {
            id: "graph.addAnnotation",
            params: graph::GraphAddAnnotationParams,
            exec: graph::exec_graph_add_annotation,
            path_access: none,
            label: "Add Graph Annotation",
            menu_path: "Insert/Annotation",
            summary: "Add a text box, line/arrow, shape, live embedded result table, or live fitted model equation annotation to a graph.",
            beginner: "Places labels, arrows, geometric callouts, embedded result summaries, or model equations onto a graph.",
            effects: Effects::MUTATES_DOCUMENT,
            input_schema: crate::cmd::params::command_schema::<graph::GraphAddAnnotationSchema>,
            enabled: helpers::has_graph_sheet,
        },
        GraphApplyStyleFrom => {
            id: "graph.applyStyleFrom",
            params: graph::GraphApplyStyleFromParams,
            exec: graph::exec_graph_apply_style_from,
            path_access: none,
            label: "Apply Graph Style From",
            menu_path: "Change/Apply Style From",
            summary: "Copy visual styling (palette, frame, axis styling, legend, and series appearances) from a donor graph.",
            beginner: "Copies the visual style of another graph sheet onto this graph without changing its data.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphUpdateFigureStyle => {
            id: "graph.updateFigureStyle",
            params: graph::GraphUpdateFigureStyleParams,
            exec: graph::exec_graph_update_figure_style,
            path_access: none,
            label: "Update to Current Figure Style",
            menu_path: "Change/Update to Current Figure Style",
            summary: "Upgrade one or all LegacyV1 graph sheets to UnifiedV1 figure style while preserving explicit per-element overrides.",
            beginner: "Updates legacy figures to the current unified publication style without discarding your custom overrides.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphLinkAxes => {
            id: "graph.linkAxes",
            params: graph::GraphLinkAxesParams,
            exec: graph::exec_graph_link_axes,
            path_access: none,
            label: "Link Graph Axes",
            menu_path: "Change/Link Axes",
            summary: "Create or join a named axis link group sharing continuous X or Y axis ranges across graphs (`F5.3`).",
            beginner: "Links the X or Y axis ranges of multiple graphs so they always use the same scale.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphUnlinkAxes => {
            id: "graph.unlinkAxes",
            params: graph::GraphUnlinkAxesParams,
            exec: graph::exec_graph_unlink_axes,
            path_access: none,
            label: "Unlink Graph Axes",
            menu_path: "Change/Unlink Axes",
            summary: "Remove a graph from its axis link group(s) or dissolve an axis link group (`F5.3`).",
            beginner: "Unlinks a graph's axis from its shared range group so it scales independently again.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphDismissAdvisory => {
            id: "graph.dismissAdvisory",
            params: graph::GraphDismissAdvisoryParams,
            exec: graph::exec_graph_dismiss_advisory,
            path_access: none,
            label: "Dismiss Graph Advisory",
            menu_path: "Change/Dismiss Graph Advisory",
            summary: "Dismiss a figure-design advisory warning code on a single graph sheet.",
            beginner: "Hides a specific design suggestion on this graph without changing the graph itself.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphRestoreAdvisories => {
            id: "graph.restoreAdvisories",
            params: graph::GraphRestoreAdvisoriesParams,
            exec: graph::exec_graph_restore_advisories,
            path_access: none,
            label: "Restore Graph Advisories",
            menu_path: "Change/Restore Graph Advisories",
            summary: "Restore one or all previously dismissed figure-design advisory warnings on a graph sheet.",
            beginner: "Brings back dismissed design suggestions for this graph.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphSetDirectLabelOffset => {
            id: "graph.setDirectLabelOffset",
            params: graph::GraphSetDirectLabelOffsetParams,
            exec: graph::exec_graph_set_direct_label_offset,
            path_access: none,
            label: "Move Direct Series Label",
            menu_path: "Change/Move Direct Series Label",
            summary: "Set or reset the manual canvas offset for a direct line-end series label.",
            beginner: "Repositions a direct line-end series label on the figure canvas.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphApplyCanvasPreset => {
            id: "graph.applyCanvasPreset",
            params: graph::ApplyCanvasPresetParams,
            exec: graph::exec_graph_apply_canvas_preset,
            path_access: none,
            label: "Apply Graph Canvas Preset",
            menu_path: "Change/Canvas Size Preset",
            summary: "Resize a graph canvas to a journal column, slide, or poster preset (`KeepTypographyPt` or `ProportionalScale`).",
            beginner: "Resizes a graph to standard journal figure widths and runs a publication preflight check.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphPreflightCheck => {
            id: "graph.preflightCheck",
            params: graph::PreflightCheckParams,
            exec: graph::exec_graph_preflight_check,
            path_access: none,
            label: "Preflight Check Figure",
            menu_path: "File/Export/Check Before Export",
            summary: "Compile a graph or layout sheet and check typography, hairlines, clipping, and overlap readiness.",
            beginner: "Audits a graph or layout for publication print issues like tiny fonts or clipped labels.",
            effects: READ_ONLY_IDEMPOTENT,
            enabled: helpers::has_graph_or_layout,
        },
        GraphFormatSelectedPoints => {
            id: "graph.formatSelectedPoints",
            params: graph::GraphFormatSelectedPointsParams,
            exec: graph::exec_graph_format_selected_points,
            path_access: none,
            label: "Format Selected Points",
            menu_path: "Change/Selected Points",
            summary: "Apply, merge, replace, or clear per-point visual overrides across one or more selected graph points.",
            beginner: "Highlights or hides specific data points (changing color, symbol, size, border, or visibility) without modifying the whole series.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphSetCompactLetterDisplay => {
            id: "graph.setCompactLetterDisplay",
            params: graph::GraphSetCompactLetterDisplayParams,
            exec: graph::exec_graph_set_compact_letter_display,
            path_access: none,
            label: "Compact Letter Display",
            menu_path: "Insert/Compact Letter Display",
            summary: "Configure or toggle Piepho (2004) compact letter display significance grouping letters and pairwise display mode on a graph.",
            beginner: "Places shared grouping letters (a, b, ab) above graph groups to summarize all-pairwise statistical comparisons.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
        GraphInsertImage => {
            id: "graph.insertImage",
            params: graph::GraphInsertImageParams,
            exec: graph::exec_graph_insert_image,
            path_access: opt(path),
            label: "Insert Image on Graph",
            menu_path: "Insert/Image on Graph",
            summary: "Embed a PNG, JPEG, or TIFF raster image annotation onto a graph sheet.",
            beginner: "Inserts a microscopy micrograph, Western blot, or schematic photo onto a graph.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::READS_FILESYSTEM).with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::has_graph_sheet,
        },
        GraphUpdateImage => {
            id: "graph.updateImage",
            params: graph::GraphUpdateImageParams,
            exec: graph::exec_graph_update_image,
            path_access: none,
            label: "Format Embedded Graph Image",
            menu_path: "Change/Embedded Image",
            summary: "Update placement bounds, aspect-ratio lock, rotation, crop insets, or border on an embedded graph image.",
            beginner: "Crops, rotates, resizes, or frames an embedded image on a graph.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_graph_sheet,
        },
    }
    group CommandGroup::Layout => LAYOUT_SPECS {
        LayoutCreate => {
            id: "layout.create",
            params: layout::LayoutCreateParams,
            exec: layout::exec_layout_create,
            path_access: none,
            label: "New Layout",
            menu_path: "Insert/New Layout",
            summary: "Create a new publication layout sheet with a journal width preset, page orientation, and grid template.",
            beginner: "Creates a multi-panel figure page where you can arrange graphs, tables, and text callouts.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::always_enabled,
        },
        LayoutSetSpec => {
            id: "layout.setSpec",
            params: layout::LayoutSetSpecParams,
            exec: layout::exec_layout_set_spec,
            path_access: none,
            label: "Format Layout",
            menu_path: "Arrange/Page Layout Composer",
            summary: "Update a layout sheet's page dimensions, journal preset, grid template, origin alignment, badge style, or background.",
            beginner: "Changes the page setup, grid arrangement, or panel lettering of an existing figure layout.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_layout_sheet,
        },
        LayoutAddPanel => {
            id: "layout.addPanel",
            params: layout::LayoutAddPanelParams,
            exec: layout::exec_layout_add_panel,
            path_access: none,
            label: "Add Panel to Layout",
            menu_path: "Insert/Layout Panel",
            summary: "Place a live graph panel, live table panel, or markdown text callout onto a layout sheet.",
            beginner: "Adds a graph, data or result table, or label callout to an explicit rectangle or grid slot on a layout.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_layout_sheet,
        },
        LayoutAlignOrigins => {
            id: "layout.alignOrigins",
            params: layout::LayoutAlignOriginsParams,
            exec: layout::exec_layout_align_origins,
            path_access: none,
            label: "Align Plot Origins",
            menu_path: "Arrange/Align Plot Origins",
            summary: "Enable or disable plot-area origin alignment across layout panels and optionally normalize live graph bounds.",
            beginner: "Lines up the X and Y axis origins of neighboring panels so multi-panel figures align cleanly.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_layout_sheet,
        },
        LayoutApplyCanvasPreset => {
            id: "layout.applyCanvasPreset",
            params: layout::LayoutApplyCanvasPresetParams,
            exec: layout::exec_layout_apply_canvas_preset,
            path_access: none,
            label: "Apply Layout Canvas Preset",
            menu_path: "Change/Layout Canvas Size Preset",
            summary: "Resize a layout page to a standard publication canvas preset while optionally preserving typography sizes.",
            beginner: "Resizes a whole layout figure to a journal column width or slide preset and runs preflight checks.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_layout_sheet,
        },
        LayoutEqualizeScaling => {
            id: "layout.equalizeScaling",
            params: layout::LayoutEqualizeScalingParams,
            exec: layout::exec_layout_equalize_scaling,
            path_access: none,
            label: "Equalize Scaling",
            menu_path: "Arrange/Equalize Scaling",
            summary: "Equalize rendered inner plot scaling across live graph panels on a layout sheet.",
            beginner: "Resizes selected or all graph panels on a layout to match the smallest, largest, or an explicit scale percentage.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_layout_sheet,
        },
        LayoutReorderPanel => {
            id: "layout.reorderPanel",
            params: layout::LayoutReorderPanelParams,
            exec: layout::exec_layout_reorder_panel,
            path_access: none,
            label: "Reorder Panel",
            menu_path: "Arrange/Reorder Panel",
            summary: "Change the z-order stacking depth of a panel on a layout sheet.",
            beginner: "Moves a graph, table, or text panel forward or backward in the layout paint order.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_layout_sheet,
        },
        LayoutRemovePanel => {
            id: "layout.removePanel",
            params: layout::LayoutRemovePanelParams,
            exec: layout::exec_layout_remove_panel,
            path_access: none,
            label: "Remove Panel",
            menu_path: "Arrange/Remove Panel",
            summary: "Remove a graph, table, text callout, or image panel from a layout sheet.",
            beginner: "Deletes the selected panel from a multi-panel layout without deleting its source graph or table sheet.",
            effects: Effects::MUTATES_DOCUMENT,
            enabled: helpers::has_layout_sheet,
        },
        LayoutInsertImage => {
            id: "layout.insertImage",
            params: layout::LayoutInsertImageParams,
            exec: layout::exec_layout_insert_image,
            path_access: opt(path),
            label: "Insert Image on Layout",
            menu_path: "Insert/Image on Layout",
            summary: "Embed a PNG, JPEG, or TIFF raster image item onto a publication layout sheet.",
            beginner: "Places a microscopy image, gel photo, or schematic panel onto a layout page.",
            effects: Effects::MUTATES_DOCUMENT.with(Effects::READS_FILESYSTEM).with(Effects::MODIFIES_IMAGE_ASSETS),
            enabled: helpers::has_layout_sheet,
        },
        LayoutUpdateImage => {
            id: "layout.updateImage",
            params: layout::LayoutUpdateImageParams,
            exec: layout::exec_layout_update_image,
            path_access: none,
            label: "Format Embedded Layout Image",
            menu_path: "Change/Layout Image",
            summary: "Update placement bounds, aspect-ratio lock, rotation, crop insets, border, or badge override on a layout image.",
            beginner: "Crops, rotates, resizes, frames, or labels an embedded image panel on a layout sheet.",
            effects: MUTATE_IDEMPOTENT,
            enabled: helpers::has_layout_sheet,
        },
    }
    group CommandGroup::Export => EXPORT_SPECS {
        ExportSvg => {
            id: "export.svg",
            params: export::ExportSvgParams,
            exec: export::exec_export_svg,
            path_access: opt(path),
            label: "Export SVG",
            menu_path: "File/Export/SVG",
            summary: "Render a graph or layout sheet to scalable vector graphics (SVG) and optionally write it atomically to disk.",
            beginner: "Exports the selected graph or layout as crisp SVG text, optionally saving it to a file path.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_exportable_sheet,
        },
        ExportPdf => {
            id: "export.pdf",
            params: export::ExportPdfParams,
            exec: export::exec_export_pdf,
            path_access: opt(path),
            label: "Export PDF",
            menu_path: "File/Export/PDF",
            summary: "Render one or more graph or layout sheets to publication PDF (sRGB, print CMYK, or grayscale) and optionally write it atomically to disk.",
            beginner: "Creates a single-page or multi-page vector PDF from one or more graphs and layouts.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_exportable_sheet,
        },
        ExportPng => {
            id: "export.png",
            params: export::ExportPngParams,
            exec: export::exec_export_png,
            path_access: opt(path),
            label: "Export PNG",
            menu_path: "File/Export/PNG",
            summary: "Rasterize a graph or layout sheet to a PNG image at the requested pixel dimensions or DPI.",
            beginner: "Renders a graph or layout to a high-DPI PNG image, returning base64 bytes and optionally saving to disk.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_exportable_sheet,
        },
        ExportTiff => {
            id: "export.tiff",
            params: export::ExportTiffParams,
            exec: export::exec_export_tiff,
            path_access: opt(path),
            label: "Export TIFF",
            menu_path: "File/Export/TIFF",
            summary: "Rasterize a graph or layout sheet to a TIFF image with selectable compression (`none`, `lzw`, `deflate`).",
            beginner: "Renders a publication TIFF image at custom DPI or resolution with lossless compression.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_exportable_sheet,
        },
        ExportJpg => {
            id: "export.jpg",
            params: export::ExportJpgParams,
            exec: export::exec_export_jpg,
            path_access: opt(path),
            label: "Export JPG",
            menu_path: "File/Export/JPG",
            summary: "Rasterize a graph or layout sheet to a JPEG image at the requested pixel dimensions, DPI, quality, and color space.",
            beginner: "Renders a graph or layout to a JPEG image, returning base64 bytes and optionally saving to disk.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_exportable_sheet,
        },
        GraphExportSvg => {
            id: "graph.exportSvg",
            params: export::ExportSvgParams,
            exec: export::exec_graph_export_svg,
            path_access: opt(path),
            label: "Export Graph SVG",
            menu_path: "File/Export/SVG",
            summary: "Export a graph sheet to SVG using the unified SVG renderer.",
            beginner: "Exports the active graph to vector SVG format.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_exportable_sheet,
        },
        GraphExportPdf => {
            id: "graph.exportPdf",
            params: export::ExportPdfParams,
            exec: export::exec_graph_export_pdf,
            path_access: opt(path),
            label: "Export Graph PDF",
            menu_path: "File/Export/PDF",
            summary: "Export a graph sheet (or sheet list) to vector PDF.",
            beginner: "Exports the active graph to publication PDF format.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_exportable_sheet,
        },
        GraphExportPng => {
            id: "graph.exportPng",
            params: export::ExportPngParams,
            exec: export::exec_graph_export_png,
            path_access: opt(path),
            label: "Export Graph PNG",
            menu_path: "File/Export/PNG",
            summary: "Export a graph sheet to a raster PNG image.",
            beginner: "Exports the active graph to a PNG bitmap at configurable DPI and size.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_exportable_sheet,
        },
        GraphExportEmf => {
            id: "graph.exportEmf",
            params: export::ExportEmfParams,
            exec: export::exec_graph_export_emf,
            path_access: opt(path),
            label: "Export Graph EMF",
            menu_path: "File/Export/Graph EMF",
            summary: "Export a graph sheet as a Windows Enhanced Metafile (EMF) vector graphic.",
            beginner: "Exports a graph sheet to EMF for insertion into Office documents.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_graph_sheet,
        },
        LayoutExportEmf => {
            id: "layout.exportEmf",
            params: export::ExportEmfParams,
            exec: export::exec_layout_export_emf,
            path_access: opt(path),
            label: "Export Layout EMF",
            menu_path: "File/Export/Layout EMF",
            summary: "Export a multi-panel layout sheet as a Windows Enhanced Metafile (EMF) vector graphic.",
            beginner: "Exports a multi-panel layout sheet to EMF for insertion into Office documents.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_layout_sheet,
        },
        ExportPptx => {
            id: "export.pptx",
            params: export::ExportPptxParams,
            exec: export::exec_export_pptx,
            path_access: opt(path),
            label: "Export PowerPoint (.pptx)",
            menu_path: "File/Export/PowerPoint (.pptx)...",
            summary: "Export one or more graph or layout sheets to a PowerPoint (`.pptx`) presentation with high-resolution vector and PNG fallback graphics.",
            beginner: "Creates a PowerPoint slide deck with one slide per selected graph or layout sheet.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_exportable_sheet,
        },
        ExportDocx => {
            id: "export.docx",
            params: export::ExportDocxParams,
            exec: export::exec_export_docx,
            path_access: opt(path),
            label: "Export Word (.docx)",
            menu_path: "File/Export/Word (.docx)...",
            summary: "Export selected figures, native result tables, and/or a statistical methods report to a Word (`.docx`) document.",
            beginner: "Creates a Word document containing selected graphs, layouts, formatted result tables, and an optional methods section.",
            effects: EXPORT_EFFECTS,
            enabled: helpers::has_docx_exportable_sheet,
        },
    }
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
