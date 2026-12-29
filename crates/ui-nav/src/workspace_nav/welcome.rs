//! Welcome / New Table + Clone Pipeline wizard state.

use super::{
    CloneDataSheetOptions, ColumnDesignHint, ColumnTable, ContingencyTable, Deserialize, DocError, GroupedTable, MultipleVariablesTable, NestedTable,
    PartsOfWholeTable, SAMPLE_FIXTURES, Serialize, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, TableKind, XColumnMode, XyTable,
};
#[cfg(any(test, feature = "test-support"))]
use super::{ToolCommandIntent, Value, json};

/// Active tab inside the Welcome / Project Initialization dialog (`docs/evidence/user-interface.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum WelcomeMode {
    #[default]
    EmptyTypedTable,
    TutorialSample,
    FromTemplate,
    ClonePipeline,
}

/// Draft configuration for creating a new typed data table across the 8 archetypes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TableCreationDraft {
    pub kind: TableKind,
    pub sheet_id: String,
    pub title: String,
    pub data_set_count: usize,
    pub row_count: usize,
    pub replicates: usize,
    pub subcolumn_mode: SubcolumnMode,
    pub column_design: ColumnDesignHint,
    pub x_mode: XColumnMode,
    pub create_default_graph: bool,
    pub create_paired_info: bool,
}

impl Default for TableCreationDraft {
    fn default() -> Self {
        Self::for_kind(TableKind::Xy)
    }
}

impl TableCreationDraft {
    /// Construct sensible scientific defaults for one of the eight [`TableKind`] archetypes.
    #[must_use]
    pub fn for_kind(kind: TableKind) -> Self {
        let (replicates, subcolumn_mode, data_set_count, row_count) = match kind {
            TableKind::Xy => (1, SubcolumnMode::Single, 2, 12),
            TableKind::Column => (1, SubcolumnMode::Single, 3, 12),
            TableKind::Grouped => (3, SubcolumnMode::RawReplicates(3), 2, 6),
            TableKind::Contingency => (1, SubcolumnMode::Single, 2, 2),
            TableKind::Survival => (1, SubcolumnMode::Single, 2, 16),
            TableKind::PartsOfWhole => (1, SubcolumnMode::Single, 1, 5),
            TableKind::MultipleVariables => (1, SubcolumnMode::Single, 4, 20),
            TableKind::Nested => (3, SubcolumnMode::RawReplicates(3), 2, 6),
        };
        Self {
            kind,
            sheet_id: String::from("data-1"),
            title: format!("{} Data", kind.label()),
            data_set_count,
            row_count,
            replicates,
            subcolumn_mode,
            column_design: ColumnDesignHint::UnpairedReplicates,
            x_mode: XColumnMode::default(),
            create_default_graph: true,
            create_paired_info: true,
        }
    }

    /// Update replicate count `k` (`1..=MAX_SUBCOLUMNS`) and keep `subcolumn_mode` synchronized
    /// for archetypes that support raw replicate subcolumns (`Xy`, `Grouped`, `Nested`).
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn with_replicates(mut self, k: usize) -> Self {
        let clamped = k.max(1);
        self.replicates = clamped;
        match self.kind {
            TableKind::Xy | TableKind::Grouped | TableKind::Nested => {
                self.subcolumn_mode =
                    if clamped == 1 && matches!(self.kind, TableKind::Xy) { SubcolumnMode::Single } else { SubcolumnMode::RawReplicates(clamped) };
            }
            TableKind::Column | TableKind::Contingency | TableKind::Survival | TableKind::PartsOfWhole | TableKind::MultipleVariables => {}
        }
        self
    }

    /// Update the `Column` design hint (`UnpairedReplicates`, `PairedRepeatedMeasures`, `PrecomputedError`).
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn with_column_design(mut self, design: ColumnDesignHint) -> Self {
        self.column_design = design;
        if self.kind == TableKind::Column {
            self.subcolumn_mode = match design {
                ColumnDesignHint::UnpairedReplicates | ColumnDesignHint::PairedRepeatedMeasures => SubcolumnMode::Single,
                ColumnDesignHint::PrecomputedError => SubcolumnMode::MeanSdN,
            };
        }
        self
    }

    /// Build a validated [`TableArchetype`] matching the draft settings.
    pub fn build_archetype(&self) -> Result<TableArchetype, DocError> {
        match self.kind {
            TableKind::Xy => {
                let mode = if self.replicates > 1 && matches!(self.subcolumn_mode, SubcolumnMode::Single) {
                    SubcolumnMode::RawReplicates(self.replicates)
                } else {
                    self.subcolumn_mode
                };
                Ok(TableArchetype::Xy(XyTable::new_with_x_mode(self.x_mode.clone(), mode, self.data_set_count, self.row_count)?))
            }
            TableKind::Column => Ok(TableArchetype::Column(ColumnTable::new_with_subcolumns(
                self.column_design,
                self.subcolumn_mode,
                self.data_set_count,
                self.row_count,
            )?)),
            TableKind::Grouped => {
                let mode = if matches!(self.subcolumn_mode, SubcolumnMode::Single) {
                    SubcolumnMode::RawReplicates(self.replicates.max(1))
                } else {
                    self.subcolumn_mode
                };
                Ok(TableArchetype::Grouped(GroupedTable::new(mode, self.data_set_count, self.row_count)?))
            }
            TableKind::Contingency => Ok(TableArchetype::Contingency(ContingencyTable::new(self.data_set_count, self.row_count)?)),
            TableKind::Survival => Ok(TableArchetype::Survival(SurvivalTable::new(self.data_set_count, self.row_count)?)),
            TableKind::PartsOfWhole => Ok(TableArchetype::PartsOfWhole(PartsOfWholeTable::new(self.data_set_count, self.row_count)?)),
            TableKind::MultipleVariables => Ok(TableArchetype::MultipleVariables(MultipleVariablesTable::new(self.data_set_count, self.row_count)?)),
            TableKind::Nested => Ok(TableArchetype::Nested(NestedTable::new(self.data_set_count, self.replicates, self.row_count)?)),
        }
    }

    /// Emit a canonical `"sheet.createData"` command intent for the headless engine.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn to_command_intent(&self) -> ToolCommandIntent {
        let mut params = serde_json::Map::new();
        params.insert(String::from("sheet_id"), json!(self.sheet_id));
        params.insert(String::from("title"), json!(self.title));
        params.insert(String::from("kind"), json!(self.kind));
        params.insert(String::from("cols"), json!(self.data_set_count));
        params.insert(String::from("rows"), json!(self.row_count));
        params.insert(String::from("auto_graph"), json!(self.create_default_graph));
        params.insert(String::from("auto_info"), json!(self.create_paired_info));
        match self.kind {
            TableKind::Xy => {
                let mode = if self.replicates > 1 && matches!(self.subcolumn_mode, SubcolumnMode::Single) {
                    SubcolumnMode::RawReplicates(self.replicates)
                } else {
                    self.subcolumn_mode
                };
                params.insert(String::from("subcolumn_mode"), json!(mode));
                params.insert(String::from("x_mode"), json!(self.x_mode));
            }
            TableKind::Column => {
                params.insert(String::from("subcolumn_mode"), json!(self.subcolumn_mode));
                let effective_design = if self.subcolumn_mode.is_pre_summarized() {
                    ColumnDesignHint::PrecomputedError
                } else if self.column_design == ColumnDesignHint::PrecomputedError {
                    ColumnDesignHint::UnpairedReplicates
                } else {
                    self.column_design
                };
                params.insert(String::from("design_hint"), json!(effective_design));
            }
            TableKind::Grouped => {
                let mode = if matches!(self.subcolumn_mode, SubcolumnMode::Single) {
                    SubcolumnMode::RawReplicates(self.replicates.max(1))
                } else {
                    self.subcolumn_mode
                };
                params.insert(String::from("subcolumn_mode"), json!(mode));
            }
            TableKind::Nested => {
                params.insert(String::from("replicates"), json!(self.replicates.max(1)));
            }
            TableKind::Contingency | TableKind::Survival | TableKind::PartsOfWhole | TableKind::MultipleVariables => {}
        }
        ToolCommandIntent { command_id: String::from("sheet.createData"), params: Value::Object(params) }
    }
}

/// Configuration draft for `sheet.clonePipeline` ("Clone a Graph / Pipeline"; `docs/evidence/user-interface.md`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClonePipelineDraft {
    pub source_sheet_id: Option<SheetId>,
    pub new_sheet_id: String,
    pub options: CloneDataSheetOptions,
    pub clone_downstream_analyses: bool,
    pub clone_downstream_graphs: bool,
    pub clone_downstream_layouts: bool,
}

impl Default for ClonePipelineDraft {
    fn default() -> Self {
        Self {
            source_sheet_id: None,
            new_sheet_id: String::from("data-clone-1"),
            options: CloneDataSheetOptions {
                title: String::from("Cloned Pipeline"),
                keep_x_values: true,
                clear_y_values: true,
                clear_column_titles: false,
                clear_row_titles: false,
                override_replicates: None,
                override_subcolumn_mode: None,
            },
            clone_downstream_analyses: true,
            clone_downstream_graphs: true,
            clone_downstream_layouts: false,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ClonePipelineDraft {
    fn build_command_intent(&self, include_keep_x: bool) -> Option<ToolCommandIntent> {
        let source = self.source_sheet_id.as_ref()?;
        let mut params = serde_json::Map::new();
        params.insert(String::from("sheet_id"), json!(source.as_str()));
        params.insert(String::from("new_sheet_id"), json!(self.new_sheet_id));
        params.insert(String::from("title"), json!(self.options.title));
        if include_keep_x {
            params.insert(String::from("keep_x_values"), json!(self.options.keep_x_values));
        }
        params.insert(String::from("clear_y_values"), json!(self.options.clear_y_values));
        params.insert(String::from("clear_column_titles"), json!(self.options.clear_column_titles));
        params.insert(String::from("clear_row_titles"), json!(self.options.clear_row_titles));
        if let Some(reps) = self.options.override_replicates {
            params.insert(String::from("override_replicates"), json!(reps));
        }
        if let Some(mode) = self.options.override_subcolumn_mode {
            params.insert(String::from("override_subcolumn_mode"), json!(mode));
        }
        params.insert(String::from("clone_analyses"), json!(self.clone_downstream_analyses));
        params.insert(String::from("clone_graphs"), json!(self.clone_downstream_graphs));
        params.insert(String::from("clone_layouts"), json!(self.clone_downstream_layouts));
        Some(ToolCommandIntent { command_id: String::from("sheet.clonePipeline"), params: Value::Object(params) })
    }

    /// Emit a `"sheet.clonePipeline"` command intent when `source_sheet_id` is configured,
    /// gating `"keep_x_values"` strictly on `Xy | Survival` (matching `sheet.clonePipeline`
    /// and desktop `welcome_hub/gallery/clone_pipeline.rs`).
    #[must_use]
    pub fn to_command_intent_for_kind(&self, source_kind: TableKind) -> Option<ToolCommandIntent> {
        let supports_keep_x = matches!(source_kind, TableKind::Xy | TableKind::Survival);
        self.build_command_intent(supports_keep_x)
    }

    /// Emit a `"sheet.clonePipeline"` command intent using the source table's archetype in `doc`
    /// to gate `"keep_x_values"` strictly on `Xy | Survival`.
    #[must_use]
    pub fn to_command_intent_for_doc(&self, doc: &super::ProjectDocument) -> Option<ToolCommandIntent> {
        let source = self.source_sheet_id.as_ref()?;
        match doc.data_sheet(source).map(super::DataSheet::kind) {
            Some(kind) => self.to_command_intent_for_kind(kind),
            None => self.to_command_intent(),
        }
    }

    /// Emit a `"sheet.clonePipeline"` command intent when `source_sheet_id` is configured.
    /// Omits `"keep_x_values"` when equal to the engine default (`true`) so non-XY/Survival
    /// tables are never rejected by `sheet.clonePipeline` when archetype is not provided.
    #[must_use]
    pub fn to_command_intent(&self) -> Option<ToolCommandIntent> {
        self.build_command_intent(!self.options.keep_x_values)
    }
}

/// Keyboard-navigable Welcome / New Table / Clone Pipeline initialization wizard model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WelcomeWizardState {
    pub open: bool,
    pub mode: WelcomeMode,
    pub focused_archetype_index: usize,
    pub selected_fixture_id: Option<String>,
    pub template_path: Option<String>,
    pub table_draft: TableCreationDraft,
    pub clone_draft: ClonePipelineDraft,
}

impl Default for WelcomeWizardState {
    fn default() -> Self {
        Self {
            open: false,
            mode: WelcomeMode::EmptyTypedTable,
            focused_archetype_index: 0,
            selected_fixture_id: SAMPLE_FIXTURES.first().map(|f| String::from(f.id)),
            template_path: None,
            table_draft: TableCreationDraft::default(),
            clone_draft: ClonePipelineDraft::default(),
        }
    }
}

impl WelcomeWizardState {
    /// Move keyboard focus ring forward across the 8 table archetypes.
    #[cfg(any(test, feature = "test-support"))]
    pub fn focus_next_archetype(&mut self) {
        let idx = (self.focused_archetype_index + 1) % TableKind::ALL.len();
        if let Some(&kind) = TableKind::ALL.get(idx) {
            self.select_archetype(kind);
        }
    }

    /// Select `kind` and update `focused_archetype_index` + `table_draft`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn select_archetype(&mut self, kind: TableKind) {
        if let Some(pos) = TableKind::ALL.iter().position(|&k| k == kind) {
            self.focused_archetype_index = pos;
        }
        let id = self.table_draft.sheet_id.clone();
        self.table_draft = TableCreationDraft::for_kind(kind);
        self.table_draft.sheet_id = id;
    }

    /// Update replicate count `k` on the current table creation draft.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_replicates(&mut self, k: usize) {
        self.table_draft = self.table_draft.clone().with_replicates(k);
    }

    /// Open the wizard directly into `ClonePipeline` mode anchored on `source_sheet_id`.
    pub fn trigger_clone_pipeline(&mut self, source_sheet_id: SheetId, title: impl Into<String>) {
        self.open = true;
        self.mode = WelcomeMode::ClonePipeline;
        self.clone_draft.source_sheet_id = Some(source_sheet_id);
        self.clone_draft.options.title = title.into();
    }
}
