//! Welcome / New Table + Clone Pipeline wizard state.

use super::{
    CloneDataSheetOptions, ColumnDesignHint, ColumnTable, ContingencyTable, Deserialize, DocError, GroupedTable, MultipleVariablesTable, NestedTable,
    PartsOfWholeTable, SAMPLE_FIXTURES, Serialize, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, TableKind, XColumnMode, XyTable,
};
#[cfg(any(test, feature = "test-support"))]
use super::{ToolCommandIntent, json};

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
        ToolCommandIntent {
            command_id: String::from("sheet.createData"),
            params: json!({
                "sheet_id": self.sheet_id,
                "title": self.title,
                "kind": self.kind,
                "cols": self.data_set_count,
                "rows": self.row_count,
                "replicates": self.replicates,
                "subcolumn_mode": self.subcolumn_mode,
                "design_hint": self.column_design,
                "x_mode": self.x_mode,
                "auto_graph": self.create_default_graph,
                "auto_info": self.create_paired_info,
            }),
        }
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
    /// Emit a `"sheet.clonePipeline"` command intent when `source_sheet_id` is configured.
    #[must_use]
    pub fn to_command_intent(&self) -> Option<ToolCommandIntent> {
        let source = self.source_sheet_id.as_ref()?;
        Some(ToolCommandIntent {
            command_id: String::from("sheet.clonePipeline"),
            params: json!({
                "sheet_id": source.as_str(),
                "new_sheet_id": self.new_sheet_id,
                "title": self.options.title,
                "keep_x_values": self.options.keep_x_values,
                "clear_y_values": self.options.clear_y_values,
                "clear_column_titles": self.options.clear_column_titles,
                "clear_row_titles": self.options.clear_row_titles,
                "override_replicates": self.options.override_replicates,
                "override_subcolumn_mode": self.options.override_subcolumn_mode,
                "clone_analyses": self.clone_downstream_analyses,
                "clone_graphs": self.clone_downstream_graphs,
                "clone_layouts": self.clone_downstream_layouts,
            }),
        })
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
