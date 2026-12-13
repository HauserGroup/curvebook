//! Top-level `ProjectDocument` container: five-section sheet catalog (`Data`, `Info`, `Analyses`,
//! `Graphs`, `Layouts`), stable `family_anchor_sheet_id` navigation state, and canonical upstream
//! dependency extraction for `curvebook-engine`'s topological DAG.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::SheetSection;
use crate::analysis::{AnalysisKind, ParameterScope};
use crate::archetypes::{DataSetColumn, TableArchetype, XColumnMode};
use crate::cell::{Cell, CellValue};
use crate::error::{CURRENT_SCHEMA_VERSION, DocError, MAX_PROJECT_CELL_TEXT_BYTES, MAX_SHEETS_PER_PROJECT, validate_title};
use crate::figure_style::FigureStyle;
use crate::graph::{GraphAnnotation, GraphSheet};
use crate::ids::{FloatingNote, HookSource, SheetId};
use crate::image::{MAX_PROJECT_IMAGE_ASSET_BYTES, MAX_PROJECT_IMAGE_ASSETS, ProjectImageAsset};
use crate::info::{ConstantValue, InfoSheet};
use crate::layout::{LayoutItem, LayoutSheet};
use crate::links::DataSheet;
use crate::result::{CiBound, ResultCell, ResultSheet};

/// Navigator sheet folder targeted by sheet-ordering operations such as [`ProjectDocument::reorder_sheet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SheetFolderKind {
    /// [`ProjectDocument::data_sheets`] folder.
    Data,
    /// [`ProjectDocument::info_sheets`] folder.
    Info,
    /// [`ProjectDocument::result_sheets`] (`Analyses`) folder.
    Results,
    /// [`ProjectDocument::graph_sheets`] folder.
    Graphs,
    /// [`ProjectDocument::layout_sheets`] folder.
    Layouts,
}

impl SheetFolderKind {
    /// Map this folder kind to the corresponding [`SheetSection`] navigator section.
    #[must_use]
    pub const fn section(self) -> SheetSection {
        match self {
            Self::Data => SheetSection::Data,
            Self::Info => SheetSection::Info,
            Self::Results => SheetSection::Analyses,
            Self::Graphs => SheetSection::Graphs,
            Self::Layouts => SheetSection::Layouts,
        }
    }
}

/// Immutable named project milestone snapshot stored alongside the project (`QOL-11`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NamedCheckpoint {
    /// Unique checkpoint identifier within `ProjectDocument::checkpoints`.
    pub id: String,
    /// Short user-facing milestone label.
    pub name: String,
    /// Optional free-form rationale or audit comment recorded when the checkpoint was captured.
    pub note: String,
    /// Creation timestamp formatted as an UTC epoch or ISO-8601 string (caller-supplied for determinism).
    pub created_utc: String,
    /// Canonical JSON snapshot of `ProjectDocument` with `checkpoints` empty to prevent recursive nesting.
    pub snapshot_json: String,
}

/// Reference to a `(sheet_id, region_id)` [`crate::LinkedDataRegion`] migrated from schema `<= 10`
/// before exact `owned_cells` footprints existed (`CB-048`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LegacyLinkRef {
    /// Owning data sheet identifier.
    pub sheet_id: SheetId,
    /// Linked region identifier within `DataSheet::linked_regions`.
    pub region_id: String,
}

/// Maximum number of [`AxisLinkGroup`] entries allowed in a single [`ProjectDocument`].
pub const MAX_AXIS_LINK_GROUPS: usize = 256;

/// Continuous axis slot linked across multiple [`GraphSheet`]s (`F5.3`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum AxisSlot {
    /// Horizontal (*X*) continuous axis.
    #[serde(alias = "x", alias = "X")]
    X,
    /// Primary vertical (*Y*) continuous axis.
    #[serde(alias = "y", alias = "Y")]
    Y,
}

impl AxisSlot {
    /// Parse a case-insensitive axis slot name (`"x"`, `"x_axis"`, `"y"`, `"y_axis"`).
    #[must_use]
    pub fn from_name(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "x" | "x_axis" => Some(Self::X),
            "y" | "y_axis" => Some(Self::Y),
            _ => None,
        }
    }

    /// Canonical lowercase label for diagnostics and JSON payloads.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
        }
    }
}

/// Named group of graphs whose continuous *X* or *Y* axes share ranges (`F5.3`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AxisLinkGroup {
    /// Project-unique link group identifier (`<= MAX_TITLE_BYTES`).
    pub id: String,
    /// Human-readable group name (`<= MAX_TITLE_BYTES`).
    pub name: String,
    /// Continuous axis slot (`X` or `Y`) shared by all members of this group.
    pub axis_slot: AxisSlot,
    /// Ordered list of member [`GraphSheet`] identifiers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: Vec<SheetId>,
    /// Optional explicit manual `(min, max)` limits applied across every member's primary segment.
    /// `None` resolves the union autorange across all members.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_limits: Option<(f64, f64)>,
}

impl AxisLinkGroup {
    /// Validate identifier/name lengths, finite ordered manual limits, and member ID bounds.
    pub fn validate(&self) -> Result<(), DocError> {
        if self.id.trim().is_empty() {
            return Err(DocError::InvalidGraphSpec { field: "axis_link_groups.id", reason: "axis link group id must be non-empty" });
        }
        validate_title(&self.id)?;
        validate_title(&self.name)?;
        if self.members.len() > MAX_SHEETS_PER_PROJECT {
            return Err(DocError::TooManySheets { count: self.members.len(), max: MAX_SHEETS_PER_PROJECT });
        }
        let mut seen = HashSet::new();
        for member in &self.members {
            member.validate_non_empty_bounded()?;
            if !seen.insert(member) {
                return Err(DocError::InvalidGraphSpec {
                    field: "axis_link_groups.members",
                    reason: "axis link group contains duplicate member sheet_id",
                });
            }
        }
        if let Some((lo, hi)) = self.manual_limits
            && (!lo.is_finite() || !hi.is_finite() || lo >= hi)
        {
            return Err(DocError::InvalidGraphSpec {
                field: "axis_link_groups.manual_limits",
                reason: "axis link group manual_limits must be finite with min < max",
            });
        }
        Ok(())
    }
}

/// Complete serializable CurveBook project model (`L1`).
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ProjectDocument {
    /// Persisted `.curvebook` document schema version (defaults to [`CURRENT_SCHEMA_VERSION`]).
    pub schema_version: u32,
    /// Human-readable project title (`<= MAX_TITLE_BYTES` UTF-8 bytes).
    pub title: String,
    /// Ordered `Data` folder tables.
    pub data_sheets: Vec<DataSheet>,
    /// Ordered `Info` folder laboratory metadata sheets.
    pub info_sheets: Vec<InfoSheet>,
    /// Ordered `Analyses` folder [`ResultSheet`] nodes.
    pub result_sheets: Vec<ResultSheet>,
    /// Ordered `Graphs` folder scientific figures.
    pub graph_sheets: Vec<GraphSheet>,
    /// Ordered `Layouts` folder multi-panel publication canvases.
    pub layout_sheets: Vec<LayoutSheet>,
    /// Currently focused sheet in the workspace; `None` when the project contains zero sheets or nothing is selected.
    pub active_sheet_id: Option<SheetId>,
    /// Anchored root sheet for the Family dependency pane (updated when navigating in the Project
    /// Navigator, kept stable when inspecting sibling sheets inside the Family pane; `docs/evidence/user-interface.md`).
    pub family_anchor_sheet_id: Option<SheetId>,
    /// Named snapshots created via `project.createCheckpoint` (`QOL-11`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checkpoints: Vec<NamedCheckpoint>,
    /// Content-addressed PNG/JPEG/TIFF raster images referenced by `EmbeddedImage` items (`R13.7`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub image_assets: Vec<ProjectImageAsset>,
    /// Links migrated from schema `<= 10` without recorded `owned_cells` footprints (`CB-048`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub legacy_unverified_links: Vec<LegacyLinkRef>,
    /// Optional project-level figure-style defaults inherited by graphs (`F2.7`, `R24.4a`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub figure_style: Option<FigureStyle>,
    /// Named axis link groups sharing continuous *X* or *Y* ranges across graphs (`F5.3`, `R24.6b`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub axis_link_groups: Vec<AxisLinkGroup>,
}

impl Default for ProjectDocument {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            title: String::from("Untitled Project"),
            data_sheets: Vec::new(),
            info_sheets: Vec::new(),
            result_sheets: Vec::new(),
            graph_sheets: Vec::new(),
            layout_sheets: Vec::new(),
            active_sheet_id: None,
            family_anchor_sheet_id: None,
            checkpoints: Vec::new(),
            image_assets: Vec::new(),
            legacy_unverified_links: Vec::new(),
            figure_style: None,
            axis_link_groups: Vec::new(),
        }
    }
}

impl ProjectDocument {
    /// Construct an empty `ProjectDocument` at [`CURRENT_SCHEMA_VERSION`] with a validated `title`.
    pub fn new(title: impl Into<String>) -> Result<Self, DocError> {
        let title = title.into();
        validate_title(&title)?;
        Ok(Self { title, ..Self::default() })
    }

    /// Total sheet count across all five sections.
    #[must_use]
    pub fn total_sheet_count(&self) -> usize {
        self.data_sheets.len() + self.info_sheets.len() + self.result_sheets.len() + self.graph_sheets.len() + self.layout_sheets.len()
    }

    /// Determine which navigator section owns `id`, if present.
    #[must_use]
    pub fn sheet_section(&self, id: &SheetId) -> Option<SheetSection> {
        if self.data_sheets.iter().any(|s| &s.id == id) {
            Some(SheetSection::Data)
        } else if self.info_sheets.iter().any(|s| &s.id == id) {
            Some(SheetSection::Info)
        } else if self.result_sheets.iter().any(|s| &s.id == id) {
            Some(SheetSection::Analyses)
        } else if self.graph_sheets.iter().any(|s| &s.id == id) {
            Some(SheetSection::Graphs)
        } else if self.layout_sheets.iter().any(|s| &s.id == id) {
            Some(SheetSection::Layouts)
        } else {
            None
        }
    }

    /// Total allocated cell slots summed across all data sheets (and cached analyzable result tables),
    /// enforced against [`crate::MAX_PROJECT_CELLS`].
    pub fn total_allocated_cells(&self) -> Result<usize, DocError> {
        let mut total = 0usize;
        for ds in &self.data_sheets {
            total = crate::error::validate_project_cells(total, ds.archetype.allocated_cell_slots())?;
        }
        for rs in &self.result_sheets {
            if let Some(ds) = &rs.analyzable_data {
                total = crate::error::validate_project_cells(total, ds.archetype.allocated_cell_slots())?;
            }
        }
        Ok(total)
    }

    /// Total UTF-8 byte length of variable-size cell text summed across all `data_sheets` and
    /// `result_sheets`, enforced against [`MAX_PROJECT_CELL_TEXT_BYTES`].
    pub fn total_cell_text_bytes(&self) -> Result<usize, DocError> {
        let mut total = 0usize;
        for ds in &self.data_sheets {
            total = total.saturating_add(archetype_cell_text_bytes(&ds.archetype));
        }
        for rs in &self.result_sheets {
            total = total.saturating_add(result_sheet_cell_text_bytes(rs));
        }
        if total > MAX_PROJECT_CELL_TEXT_BYTES {
            return Err(DocError::ProjectCellTextTooLarge { total_bytes: total, max_bytes: MAX_PROJECT_CELL_TEXT_BYTES });
        }
        Ok(total)
    }

    /// Validate structural project limits during deserialization while permitting legacy `.prism`
    /// sheet IDs awaiting format-level sanitization before full [`Self::validate`].
    pub fn validate_structural_limits(&self) -> Result<(), DocError> {
        validate_title(&self.title)?;
        let total_sheets = self.total_sheet_count();
        if total_sheets > MAX_SHEETS_PER_PROJECT {
            return Err(DocError::TooManySheets { count: total_sheets, max: MAX_SHEETS_PER_PROJECT });
        }
        self.total_allocated_cells()?;
        let mut total_result_tab_cells = 0usize;
        for rs in &self.result_sheets {
            for tab in &rs.tabs {
                let tab_cells: usize = tab.rows.iter().try_fold(0usize, |acc, row| acc.checked_add(row.len())).unwrap_or(usize::MAX);
                total_result_tab_cells = crate::error::validate_project_cells(total_result_tab_cells, tab_cells)?;
            }
        }
        self.total_cell_text_bytes()?;
        if self.image_assets.len() > MAX_PROJECT_IMAGE_ASSETS {
            return Err(DocError::TooManyImageAssets { count: self.image_assets.len(), max: MAX_PROJECT_IMAGE_ASSETS });
        }
        let total_image_bytes = self.image_assets.iter().fold(0usize, |acc, a| acc.saturating_add(a.bytes.len()));
        if total_image_bytes > MAX_PROJECT_IMAGE_ASSET_BYTES {
            return Err(DocError::ImageAssetsTooLarge { total_bytes: total_image_bytes, max_bytes: MAX_PROJECT_IMAGE_ASSET_BYTES });
        }
        let mut seen = std::collections::BTreeSet::new();
        for id in self
            .data_sheets
            .iter()
            .map(|s| &s.id)
            .chain(self.info_sheets.iter().map(|s| &s.id))
            .chain(self.result_sheets.iter().map(|s| &s.id))
            .chain(self.graph_sheets.iter().map(|s| &s.id))
            .chain(self.layout_sheets.iter().map(|s| &s.id))
        {
            id.validate_non_empty_bounded()?;
            if !seen.insert(id.clone()) {
                return Err(DocError::DuplicateSheetId { sheet_id: id.clone() });
            }
        }
        Ok(())
    }

    /// Validate that `active_sheet_id` and `family_anchor_sheet_id`, when present, are well-formed
    /// and reference sheets that exist in this project.
    pub fn validate_selection_ids(&self) -> Result<(), DocError> {
        if let Some(active) = &self.active_sheet_id {
            active.validate()?;
            if self.sheet_section(active).is_none() {
                return Err(DocError::SheetNotFound { sheet_id: active.clone() });
            }
        }
        if let Some(anchor) = &self.family_anchor_sheet_id {
            anchor.validate()?;
            if self.sheet_section(anchor).is_none() {
                return Err(DocError::SheetNotFound { sheet_id: anchor.clone() });
            }
        }
        Ok(())
    }

    /// Clear any dangling `active_sheet_id` or `family_anchor_sheet_id` referencing a missing sheet,
    /// returning human-readable warning strings describing each cleared field.
    pub fn clear_dangling_selection_ids(&mut self) -> Vec<String> {
        let mut warnings = Vec::new();
        if let Some(active) = &self.active_sheet_id
            && self.sheet_section(active).is_none()
        {
            warnings.push(format!("cleared dangling active_sheet_id `{}` referencing missing sheet", active.as_str()));
            self.active_sheet_id = None;
        }
        if let Some(anchor) = &self.family_anchor_sheet_id
            && self.sheet_section(anchor).is_none()
        {
            warnings.push(format!("cleared dangling family_anchor_sheet_id `{}` referencing missing sheet", anchor.as_str()));
            self.family_anchor_sheet_id = None;
        }
        warnings
    }

    /// Perform full strict validation across sheet IDs, folder limits, project cell budget, image assets,
    /// selection pointers, and every child sheet specification.
    pub fn validate(&self) -> Result<(), DocError> {
        self.validate_structural_limits()?;
        self.validate_selection_ids()?;
        for ds in &self.data_sheets {
            ds.id.validate()?;
            ds.validate_strict()?;
            for region in &ds.linked_regions {
                if let Some(src_id) = region.spec.source.upstream_sheet_id() {
                    src_id.validate()?;
                }
            }
        }
        for info in &self.info_sheets {
            info.id.validate()?;
            for ds_id in &info.linked_data_sheets {
                ds_id.validate()?;
            }
            info.validate()?;
        }
        for rs in &self.result_sheets {
            rs.id.validate()?;
            if let Some(src) = &rs.analysis.source_sheet_id {
                src.validate()?;
            }
            for up in rs.analysis.kind.upstream_sheet_ids() {
                up.validate()?;
            }
            rs.validate()?;
        }
        for gs in &self.graph_sheets {
            gs.id.validate()?;
            gs.spec.primary_source_sheet_id.validate()?;
            gs.validate()?;
        }
        for ls in &self.layout_sheets {
            ls.id.validate()?;
            ls.validate()?;
        }
        for asset in &self.image_assets {
            asset.validate()?;
        }
        self.validate_axis_link_groups()?;
        Ok(())
    }

    /// Validate all [`AxisLinkGroup`] entries: count limit, unique group IDs, existing graph
    /// members, and at most one group per `(graph_id, axis_slot)`.
    pub fn validate_axis_link_groups(&self) -> Result<(), DocError> {
        if self.axis_link_groups.len() > MAX_AXIS_LINK_GROUPS {
            return Err(DocError::InvalidGraphSpec { field: "axis_link_groups", reason: "axis_link_groups count exceeds MAX_AXIS_LINK_GROUPS" });
        }
        let mut seen_ids = HashSet::new();
        let mut seen_member_slots: HashSet<(&SheetId, AxisSlot)> = HashSet::new();
        for group in &self.axis_link_groups {
            group.validate()?;
            if !seen_ids.insert(group.id.as_str()) {
                return Err(DocError::InvalidGraphSpec { field: "axis_link_groups.id", reason: "duplicate axis link group id" });
            }
            for member in &group.members {
                if self.graph_sheet(member).is_none() {
                    return Err(DocError::SheetNotFound { sheet_id: member.clone() });
                }
                if !seen_member_slots.insert((member, group.axis_slot)) {
                    return Err(DocError::InvalidGraphSpec {
                        field: "axis_link_groups.members",
                        reason: "graph belongs to more than one axis link group for the same axis slot",
                    });
                }
            }
        }
        Ok(())
    }

    /// Look up an [`AxisLinkGroup`] by `id`.
    #[must_use]
    pub fn axis_link_group(&self, id: &str) -> Option<&AxisLinkGroup> {
        self.axis_link_groups.iter().find(|g| g.id == id)
    }

    /// Mutably look up an [`AxisLinkGroup`] by `id`.
    #[must_use]
    pub fn axis_link_group_mut(&mut self, id: &str) -> Option<&mut AxisLinkGroup> {
        self.axis_link_groups.iter_mut().find(|g| g.id == id)
    }

    /// Find the [`AxisLinkGroup`] containing `graph_id` on `slot`, if any.
    #[must_use]
    pub fn axis_link_group_for_graph(&self, graph_id: &SheetId, slot: AxisSlot) -> Option<&AxisLinkGroup> {
        self.axis_link_groups.iter().find(|g| g.axis_slot == slot && g.members.iter().any(|m| m == graph_id))
    }

    /// Return `true` when `a` and `b` belong to the same [`AxisLinkGroup`] on `slot`.
    #[must_use]
    pub fn graphs_share_axis_link(&self, a: &SheetId, b: &SheetId, slot: AxisSlot) -> bool {
        self.axis_link_groups.iter().any(|g| g.axis_slot == slot && g.members.iter().any(|m| m == a) && g.members.iter().any(|m| m == b))
    }

    /// Remove any dangling member IDs from [`Self::axis_link_groups`] and drop empty groups.
    pub fn prune_dangling_axis_link_members(&mut self) {
        let valid_graphs: HashSet<SheetId> = self.graph_sheets.iter().map(|g| g.id.clone()).collect();
        for group in &mut self.axis_link_groups {
            group.members.retain(|m| valid_graphs.contains(m));
        }
        self.axis_link_groups.retain(|g| !g.members.is_empty());
    }

    /// Normalize recoverable metadata across the project and child sheets when `mode == ValidationMode::Normalize`,
    /// then run [`Self::validate`].
    pub fn validate_with_mode(&mut self, mode: crate::error::ValidationMode, warnings: &mut Vec<String>) -> Result<(), DocError> {
        if mode == crate::error::ValidationMode::Normalize {
            crate::error::validate_title_with_mode(&mut self.title, "project title", mode, warnings)?;
            warnings.extend(self.clear_dangling_selection_ids());
            self.prune_dangling_axis_link_members();
            for ds in &mut self.data_sheets {
                ds.validate_with_mode(mode, warnings)?;
                ds.validate_finite_metadata_with_mode(mode, warnings)?;
            }
            for info in &mut self.info_sheets {
                info.validate_with_mode(mode, warnings)?;
            }
            for rs in &mut self.result_sheets {
                rs.validate_with_mode(mode, warnings)?;
            }
            for gs in &mut self.graph_sheets {
                gs.validate_with_mode(mode, warnings)?;
            }
            for ls in &mut self.layout_sheets {
                ls.validate_with_mode(mode, warnings)?;
            }
        }
        self.validate()
    }

    fn ensure_can_insert(&self, id: &SheetId) -> Result<(), DocError> {
        id.validate_hook_safe_bounded()?;
        if self.sheet_section(id).is_some() {
            return Err(DocError::DuplicateSheetId { sheet_id: id.clone() });
        }
        let next = self.total_sheet_count() + 1;
        if next > MAX_SHEETS_PER_PROJECT {
            return Err(DocError::TooManySheets { count: next, max: MAX_SHEETS_PER_PROJECT });
        }
        Ok(())
    }

    /// Append a [`DataSheet`] to the `Data` folder, selecting it as active/family-anchor if none is set yet.
    pub fn add_data_sheet(&mut self, sheet: DataSheet) -> Result<(), DocError> {
        self.ensure_can_insert(&sheet.id)?;
        let existing_cells = self.total_allocated_cells()?;
        crate::error::validate_project_cells(existing_cells, sheet.archetype.allocated_cell_slots())?;
        let next_text = self.total_cell_text_bytes()?.saturating_add(archetype_cell_text_bytes(&sheet.archetype));
        if next_text > MAX_PROJECT_CELL_TEXT_BYTES {
            return Err(DocError::ProjectCellTextTooLarge { total_bytes: next_text, max_bytes: MAX_PROJECT_CELL_TEXT_BYTES });
        }
        if self.active_sheet_id.is_none() {
            self.active_sheet_id = Some(sheet.id.clone());
            self.family_anchor_sheet_id = Some(sheet.id.clone());
        }
        self.data_sheets.push(sheet);
        Ok(())
    }

    /// Append an [`InfoSheet`] to the `Info` folder after checking ID uniqueness and project sheet limits.
    pub fn add_info_sheet(&mut self, sheet: InfoSheet) -> Result<(), DocError> {
        self.ensure_can_insert(&sheet.id)?;
        self.info_sheets.push(sheet);
        Ok(())
    }

    /// Append a [`ResultSheet`] to the `Analyses` folder after checking ID uniqueness, project sheet limits,
    /// and cumulative cell budget when `analyzable_data` is attached.
    pub fn add_result_sheet(&mut self, sheet: ResultSheet) -> Result<(), DocError> {
        self.ensure_can_insert(&sheet.id)?;
        if let Some(ds) = &sheet.analyzable_data {
            let existing_cells = self.total_allocated_cells()?;
            crate::error::validate_project_cells(existing_cells, ds.archetype.allocated_cell_slots())?;
        }
        let next_text = self.total_cell_text_bytes()?.saturating_add(result_sheet_cell_text_bytes(&sheet));
        if next_text > MAX_PROJECT_CELL_TEXT_BYTES {
            return Err(DocError::ProjectCellTextTooLarge { total_bytes: next_text, max_bytes: MAX_PROJECT_CELL_TEXT_BYTES });
        }
        self.result_sheets.push(sheet);
        Ok(())
    }

    /// Append a [`GraphSheet`] to the `Graphs` folder after checking ID uniqueness and project sheet limits.
    pub fn add_graph_sheet(&mut self, sheet: GraphSheet) -> Result<(), DocError> {
        self.ensure_can_insert(&sheet.id)?;
        self.graph_sheets.push(sheet);
        Ok(())
    }

    /// Append a [`LayoutSheet`] to the `Layouts` folder after checking ID uniqueness and project sheet limits.
    pub fn add_layout_sheet(&mut self, sheet: LayoutSheet) -> Result<(), DocError> {
        self.ensure_can_insert(&sheet.id)?;
        self.layout_sheets.push(sheet);
        Ok(())
    }

    /// Move a sheet inside `folder` from `from_index` to `to_index`, preserving relative order of
    /// all other sheets in that folder.
    ///
    /// # Errors
    /// Returns [`DocError::SheetIndexOutOfBounds`] when either `from_index` or `to_index` is outside
    /// `0..len`.
    pub fn reorder_sheet(&mut self, folder: SheetFolderKind, from_index: usize, to_index: usize) -> Result<(), DocError> {
        match folder {
            SheetFolderKind::Data => reorder_vec(&mut self.data_sheets, folder, from_index, to_index),
            SheetFolderKind::Info => reorder_vec(&mut self.info_sheets, folder, from_index, to_index),
            SheetFolderKind::Results => reorder_vec(&mut self.result_sheets, folder, from_index, to_index),
            SheetFolderKind::Graphs => reorder_vec(&mut self.graph_sheets, folder, from_index, to_index),
            SheetFolderKind::Layouts => reorder_vec(&mut self.layout_sheets, folder, from_index, to_index),
        }
    }

    /// Select a sheet from the main Project Navigator, re-anchoring `family_anchor_sheet_id`.
    pub fn select_in_navigator(&mut self, id: &SheetId) -> Result<(), DocError> {
        if self.sheet_section(id).is_none() {
            return Err(DocError::SheetNotFound { sheet_id: id.clone() });
        }
        self.active_sheet_id = Some(id.clone());
        self.family_anchor_sheet_id = Some(id.clone());
        Ok(())
    }

    /// Select a sheet inside the Family pane without mutating `family_anchor_sheet_id`.
    pub fn select_in_family_pane(&mut self, id: &SheetId) -> Result<(), DocError> {
        if self.sheet_section(id).is_none() {
            return Err(DocError::SheetNotFound { sheet_id: id.clone() });
        }
        self.active_sheet_id = Some(id.clone());
        Ok(())
    }

    /// Look up an immutable [`DataSheet`] by [`SheetId`].
    #[must_use]
    pub fn data_sheet(&self, id: &SheetId) -> Option<&DataSheet> {
        self.data_sheets.iter().find(|s| &s.id == id)
    }

    /// Look up a mutable [`DataSheet`] by [`SheetId`].
    pub fn data_sheet_mut(&mut self, id: &SheetId) -> Option<&mut DataSheet> {
        self.data_sheets.iter_mut().find(|s| &s.id == id)
    }

    /// Look up an immutable [`InfoSheet`] by [`SheetId`].
    #[must_use]
    pub fn info_sheet(&self, id: &SheetId) -> Option<&InfoSheet> {
        self.info_sheets.iter().find(|s| &s.id == id)
    }

    /// Look up a mutable [`InfoSheet`] by [`SheetId`].
    pub fn info_sheet_mut(&mut self, id: &SheetId) -> Option<&mut InfoSheet> {
        self.info_sheets.iter_mut().find(|s| &s.id == id)
    }

    /// Look up an immutable [`ResultSheet`] by [`SheetId`].
    #[must_use]
    pub fn result_sheet(&self, id: &SheetId) -> Option<&ResultSheet> {
        self.result_sheets.iter().find(|s| &s.id == id)
    }

    /// Look up a mutable [`ResultSheet`] by [`SheetId`].
    pub fn result_sheet_mut(&mut self, id: &SheetId) -> Option<&mut ResultSheet> {
        self.result_sheets.iter_mut().find(|s| &s.id == id)
    }

    /// Look up an immutable [`GraphSheet`] by [`SheetId`].
    #[must_use]
    pub fn graph_sheet(&self, id: &SheetId) -> Option<&GraphSheet> {
        self.graph_sheets.iter().find(|s| &s.id == id)
    }

    /// Look up a mutable [`GraphSheet`] by [`SheetId`].
    pub fn graph_sheet_mut(&mut self, id: &SheetId) -> Option<&mut GraphSheet> {
        self.graph_sheets.iter_mut().find(|s| &s.id == id)
    }

    /// Look up an immutable [`LayoutSheet`] by [`SheetId`].
    #[must_use]
    pub fn layout_sheet(&self, id: &SheetId) -> Option<&LayoutSheet> {
        self.layout_sheets.iter().find(|s| &s.id == id)
    }

    /// Look up a mutable [`LayoutSheet`] by [`SheetId`].
    pub fn layout_sheet_mut(&mut self, id: &SheetId) -> Option<&mut LayoutSheet> {
        self.layout_sheets.iter_mut().find(|s| &s.id == id)
    }

    /// Look up a stored [`ProjectImageAsset`] by its content-addressed `asset_id`.
    #[must_use]
    pub fn image_asset(&self, asset_id: &str) -> Option<&ProjectImageAsset> {
        self.image_assets.iter().find(|a| a.asset_id == asset_id)
    }

    /// Insert `asset` if its content-addressed `asset_id` is not already registered, enforcing
    /// [`MAX_PROJECT_IMAGE_ASSETS`] and [`MAX_PROJECT_IMAGE_ASSET_BYTES`]. Returns the canonical `asset_id` on success.
    pub fn upsert_image_asset(&mut self, asset: ProjectImageAsset) -> Result<String, DocError> {
        if let Some(existing) = self.image_asset(&asset.asset_id) {
            if existing.media_type != asset.media_type || existing.pixel_size != asset.pixel_size || existing.bytes != asset.bytes {
                return Err(DocError::InvalidCellValue {
                    archetype: crate::TableKind::Xy,
                    row: 0,
                    col: 0,
                    reason: "image asset id collision with mismatched payload",
                });
            }
            return Ok(existing.asset_id.clone());
        }
        let next = self.image_assets.len().saturating_add(1);
        if next > MAX_PROJECT_IMAGE_ASSETS {
            return Err(DocError::TooManyImageAssets { count: next, max: MAX_PROJECT_IMAGE_ASSETS });
        }
        let existing_total = self.image_assets.iter().fold(0usize, |acc, a| acc.saturating_add(a.bytes.len()));
        let next_total = existing_total.saturating_add(asset.bytes.len());
        if next_total > MAX_PROJECT_IMAGE_ASSET_BYTES {
            return Err(DocError::ImageAssetsTooLarge { total_bytes: next_total, max_bytes: MAX_PROJECT_IMAGE_ASSET_BYTES });
        }
        let id = asset.asset_id.clone();
        self.image_assets.push(asset);
        Ok(id)
    }

    /// Build a borrowed single-pass [`SheetIndex`] for O(1) amortized `SheetId` resolution
    /// and linear-time dependency graph construction across all five sheet folders.
    #[must_use]
    pub fn sheet_index(&self) -> SheetIndex<'_> {
        SheetIndex::new(self)
    }

    /// Resolve the paired [`InfoSheet`] ID for a `DataSheet` or (chained) `ResultSheet` source,
    /// without falling back to the project's first info sheet.
    #[must_use]
    pub fn paired_info_sheet_id(&self, source_id: &SheetId) -> Option<&SheetId> {
        if let Some(ds) = self.data_sheet(source_id) {
            return ds.info_sheet_id.as_ref();
        }
        let mut cursor = source_id;
        let mut seen = Vec::new();
        while !seen.contains(&cursor) {
            seen.push(cursor);
            if let Some(ds) = self.data_sheet(cursor) {
                return ds.info_sheet_id.as_ref();
            }
            if let Some(res) = self.result_sheet(cursor) {
                if let Some(info_id) = res.analyzable_data.as_ref().and_then(|d| d.info_sheet_id.as_ref()) {
                    return Some(info_id);
                }
                let Some(next_src) = res.analysis.source_sheet_id.as_ref() else {
                    break;
                };
                cursor = next_src;
            } else {
                break;
            }
        }
        None
    }

    /// Return sorted, deduplicated direct upstream `SheetId` dependencies of `id` across data links,
    /// analyses, constant hooks, graph series/overlays/brackets, and layout placements.
    #[must_use]
    pub fn upstream_dependencies(&self, id: &SheetId) -> Vec<SheetId> {
        let mut deps = Vec::new();
        let default_info = self.info_sheets.first().map(|s| &s.id);

        if let Some(ds) = self.data_sheet(id) {
            collect_data_sheet_deps(ds, &mut deps);
        } else if let Some(rs) = self.result_sheet(id) {
            collect_result_sheet_deps(rs, default_info, |src| self.paired_info_sheet_id(src), &mut deps);
        } else if let Some(gs) = self.graph_sheet(id) {
            collect_graph_sheet_deps(gs, default_info, |src| self.paired_info_sheet_id(src), &mut deps);
        } else if let Some(ls) = self.layout_sheet(id) {
            collect_layout_sheet_deps(ls, default_info, &mut deps);
        }

        deps.sort();
        deps.dedup();
        deps
    }

    /// Detect circular `HookSource`, `ImportLinkSpec`, and analysis/graph/layout DAG dependencies
    /// across all sheets in this project (including self-referential loops).
    ///
    /// Returns `Some(cycle)` containing the closed cycle path (`[start, ..., start]`) on the first
    /// cycle encountered in deterministic `SheetId` order, or `None` when the project graph is acyclic.
    #[must_use]
    pub fn find_dependency_cycle(&self) -> Option<Vec<SheetId>> {
        let adj = self.sheet_index().all_upstream_dependencies();

        let mut state: HashMap<&SheetId, CycleVisitState> = HashMap::with_capacity(adj.len());
        let mut stack: Vec<&SheetId> = Vec::new();
        for node in adj.keys() {
            if !state.contains_key(node)
                && let Some(cycle) = dfs_find_cycle(node, &adj, &mut state, &mut stack)
            {
                return Some(cycle);
            }
        }
        None
    }

    /// Inspect a single [`DataSheet`] for any non-finite (`NaN` or `±Inf`) numeric cell, sequence
    /// parameter, numeric row spacing, or floating-note coordinate, returning its field path.
    #[must_use]
    pub fn first_non_finite_data_sheet_float(ds: &DataSheet) -> Option<String> {
        let ctx = ds.id.as_str();
        first_non_finite_archetype_float(&ds.archetype, ctx).or_else(|| first_non_finite_notes_float(&ds.floating_notes, ctx))
    }

    /// Inspect every sheet in this project for any non-finite (`NaN` or `±Inf`) floating-point
    /// value, returning the first offending field path if present.
    #[must_use]
    pub fn first_non_finite_float(&self) -> Option<String> {
        for ds in &self.data_sheets {
            if let Some(loc) = Self::first_non_finite_data_sheet_float(ds) {
                return Some(loc);
            }
        }
        for info in &self.info_sheets {
            if let Some(loc) = first_non_finite_info_float(info) {
                return Some(loc);
            }
        }
        for res in &self.result_sheets {
            if let Some(loc) = first_non_finite_result_float(res) {
                return Some(loc);
            }
        }
        for graph in &self.graph_sheets {
            if let Some(field) = graph.first_non_finite_float() {
                return Some(format!("{}.{field}", graph.id));
            }
        }
        for layout in &self.layout_sheets {
            if let Some(field) = layout.first_non_finite_float() {
                return Some(format!("{}.{field}", layout.id));
            }
        }
        None
    }
}

impl ProjectDocument {
    /// Deserialize a [`ProjectDocument`] using `mode` to either strictly reject or normalize recoverable anomalies.
    pub fn deserialize_with_mode<'de, D>(deserializer: D, mode: crate::error::ValidationMode, warnings: &mut Vec<String>) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(serde::Deserialize)]
        struct RawProjectDocument {
            schema_version: u32,
            title: String,
            data_sheets: Vec<crate::links::RawDataSheet>,
            info_sheets: Vec<crate::info::RawInfoSheet>,
            result_sheets: Vec<crate::result::RawResultSheet>,
            graph_sheets: Vec<crate::graph::RawGraphSheet>,
            layout_sheets: Vec<crate::layout::RawLayoutSheet>,
            active_sheet_id: Option<SheetId>,
            family_anchor_sheet_id: Option<SheetId>,
            #[serde(default)]
            checkpoints: Vec<NamedCheckpoint>,
            #[serde(default)]
            image_assets: Vec<ProjectImageAsset>,
            #[serde(default)]
            legacy_unverified_links: Vec<LegacyLinkRef>,
            #[serde(default)]
            figure_style: Option<FigureStyle>,
            #[serde(default)]
            axis_link_groups: Vec<AxisLinkGroup>,
        }

        let raw = <RawProjectDocument as serde::Deserialize>::deserialize(deserializer)?;
        let mut doc = Self {
            schema_version: raw.schema_version,
            title: raw.title,
            data_sheets: raw.data_sheets.into_iter().map(DataSheet::from_raw).collect(),
            info_sheets: raw.info_sheets.into_iter().map(InfoSheet::from_raw).collect(),
            result_sheets: raw.result_sheets.into_iter().map(ResultSheet::from_raw).collect(),
            graph_sheets: raw.graph_sheets.into_iter().map(GraphSheet::from_raw).collect(),
            layout_sheets: raw.layout_sheets.into_iter().map(LayoutSheet::from_raw).collect(),
            active_sheet_id: raw.active_sheet_id,
            family_anchor_sheet_id: raw.family_anchor_sheet_id,
            checkpoints: raw.checkpoints,
            image_assets: raw.image_assets,
            legacy_unverified_links: raw.legacy_unverified_links,
            figure_style: raw.figure_style,
            axis_link_groups: raw.axis_link_groups,
        };
        if let Some(style) = &doc.figure_style {
            style.validate().map_err(serde::de::Error::custom)?;
        }
        if mode == crate::error::ValidationMode::Normalize {
            crate::error::validate_title_with_mode(&mut doc.title, "project title", mode, warnings).map_err(serde::de::Error::custom)?;
        }
        for ds in &mut doc.data_sheets {
            ds.validate_with_mode(mode, warnings).map_err(serde::de::Error::custom)?;
            ds.validate_finite_metadata_with_mode(mode, warnings).map_err(serde::de::Error::custom)?;
        }
        for info in &mut doc.info_sheets {
            info.validate_with_mode(mode, warnings).map_err(serde::de::Error::custom)?;
        }
        for rs in &mut doc.result_sheets {
            rs.validate_with_mode(mode, warnings).map_err(serde::de::Error::custom)?;
        }
        for gs in &mut doc.graph_sheets {
            gs.validate_with_mode(mode, warnings).map_err(serde::de::Error::custom)?;
        }
        for ls in &mut doc.layout_sheets {
            ls.validate_with_mode(mode, warnings).map_err(serde::de::Error::custom)?;
        }
        doc.validate_structural_limits().map_err(serde::de::Error::custom)?;
        Ok(doc)
    }
}

impl<'de> serde::Deserialize<'de> for ProjectDocument {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Self::deserialize_with_mode(deserializer, crate::error::ValidationMode::Strict, &mut Vec::new())
    }
}

fn reorder_vec<T>(items: &mut [T], folder: SheetFolderKind, from_index: usize, to_index: usize) -> Result<(), DocError> {
    let len = items.len();
    if from_index >= len {
        return Err(DocError::SheetIndexOutOfBounds { folder, index: from_index, len });
    }
    if to_index >= len {
        return Err(DocError::SheetIndexOutOfBounds { folder, index: to_index, len });
    }
    if from_index < to_index {
        if let Some(window) = items.get_mut(from_index..=to_index) {
            window.rotate_left(1);
        }
    } else if from_index > to_index
        && let Some(window) = items.get_mut(to_index..=from_index)
    {
        window.rotate_right(1);
    }
    Ok(())
}

#[derive(Debug, Clone, Copy)]
enum IndexedSheet<'a> {
    Data(&'a DataSheet),
    Info(&'a InfoSheet),
    Result(&'a ResultSheet),
    Graph(&'a GraphSheet),
    Layout(&'a LayoutSheet),
}

/// Borrowed single-pass [`SheetId`] lookup index over a [`ProjectDocument`].
///
/// Built once per dependency-graph construction or cycle-validation pass so sheet lookups,
/// paired-`InfoSheet` chain walks, and full-project upstream adjacency extraction avoid quadratic
/// vector rescans.
#[derive(Debug)]
pub struct SheetIndex<'a> {
    by_id: HashMap<&'a SheetId, IndexedSheet<'a>>,
    default_info_id: Option<&'a SheetId>,
}

impl<'a> SheetIndex<'a> {
    /// Construct a [`SheetIndex`] by indexing every sheet folder of `doc` in a single pass.
    #[must_use]
    pub fn new(doc: &'a ProjectDocument) -> Self {
        let mut by_id = HashMap::with_capacity(doc.total_sheet_count());
        // Insert in `upstream_dependencies` resolution precedence (`Data` > `Result` > `Graph` > `Layout` > `Info`)
        // using `entry().or_insert(...)` so first-match semantics stay identical even on unvalidated documents.
        for s in &doc.data_sheets {
            by_id.entry(&s.id).or_insert(IndexedSheet::Data(s));
        }
        for s in &doc.result_sheets {
            by_id.entry(&s.id).or_insert(IndexedSheet::Result(s));
        }
        for s in &doc.graph_sheets {
            by_id.entry(&s.id).or_insert(IndexedSheet::Graph(s));
        }
        for s in &doc.layout_sheets {
            by_id.entry(&s.id).or_insert(IndexedSheet::Layout(s));
        }
        for s in &doc.info_sheets {
            by_id.entry(&s.id).or_insert(IndexedSheet::Info(s));
        }
        Self { by_id, default_info_id: doc.info_sheets.first().map(|s| &s.id) }
    }

    /// Look up an indexed [`DataSheet`] by [`SheetId`] in O(1) amortized time.
    #[must_use]
    pub fn data_sheet(&self, id: &SheetId) -> Option<&'a DataSheet> {
        match self.by_id.get(id) {
            Some(IndexedSheet::Data(s)) => Some(s),
            _ => None,
        }
    }

    /// Look up an indexed [`InfoSheet`] by [`SheetId`] in O(1) amortized time.
    #[must_use]
    pub fn info_sheet(&self, id: &SheetId) -> Option<&'a InfoSheet> {
        match self.by_id.get(id) {
            Some(IndexedSheet::Info(s)) => Some(s),
            _ => None,
        }
    }

    /// Look up an indexed [`ResultSheet`] by [`SheetId`] in O(1) amortized time.
    #[must_use]
    pub fn result_sheet(&self, id: &SheetId) -> Option<&'a ResultSheet> {
        match self.by_id.get(id) {
            Some(IndexedSheet::Result(s)) => Some(s),
            _ => None,
        }
    }

    /// Look up an indexed [`GraphSheet`] by [`SheetId`] in O(1) amortized time.
    #[must_use]
    pub fn graph_sheet(&self, id: &SheetId) -> Option<&'a GraphSheet> {
        match self.by_id.get(id) {
            Some(IndexedSheet::Graph(s)) => Some(s),
            _ => None,
        }
    }

    /// Look up an indexed [`LayoutSheet`] by [`SheetId`] in O(1) amortized time.
    #[must_use]
    pub fn layout_sheet(&self, id: &SheetId) -> Option<&'a LayoutSheet> {
        match self.by_id.get(id) {
            Some(IndexedSheet::Layout(s)) => Some(s),
            _ => None,
        }
    }

    /// Return the project's default (first) [`InfoSheet`] ID, if any.
    #[must_use]
    pub const fn default_info_sheet_id(&self) -> Option<&'a SheetId> {
        self.default_info_id
    }

    /// Resolve the paired [`InfoSheet`] ID for a `DataSheet` or (chained) `ResultSheet` source
    /// using O(1) indexed lookups.
    #[must_use]
    pub fn paired_info_sheet_id(&self, source_id: &SheetId) -> Option<&'a SheetId> {
        let mut cursor = source_id;
        let mut seen: HashSet<&SheetId> = HashSet::new();
        while seen.insert(cursor) {
            match self.by_id.get(cursor) {
                Some(IndexedSheet::Data(ds)) => return ds.info_sheet_id.as_ref(),
                Some(IndexedSheet::Result(res)) => {
                    if let Some(info_id) = res.analyzable_data.as_ref().and_then(|d| d.info_sheet_id.as_ref()) {
                        return Some(info_id);
                    }
                    let Some(next_src) = res.analysis.source_sheet_id.as_ref() else {
                        break;
                    };
                    cursor = next_src;
                }
                _ => break,
            }
        }
        None
    }

    fn paired_info_sheet_id_cached(&self, source_id: &'a SheetId, cache: &mut HashMap<&'a SheetId, Option<&'a SheetId>>) -> Option<&'a SheetId> {
        if let Some(&cached) = cache.get(source_id) {
            return cached;
        }
        let mut cursor = source_id;
        let mut trail: Vec<&'a SheetId> = Vec::new();
        let mut seen: HashSet<&'a SheetId> = HashSet::new();
        let mut resolved = None;
        while seen.insert(cursor) {
            if let Some(&cached) = cache.get(cursor) {
                resolved = cached;
                break;
            }
            match self.by_id.get(cursor) {
                Some(IndexedSheet::Data(ds)) => {
                    trail.push(cursor);
                    resolved = ds.info_sheet_id.as_ref();
                    break;
                }
                Some(IndexedSheet::Result(res)) => {
                    trail.push(cursor);
                    if let Some(info_id) = res.analyzable_data.as_ref().and_then(|d| d.info_sheet_id.as_ref()) {
                        resolved = Some(info_id);
                        break;
                    }
                    let Some(next_src) = res.analysis.source_sheet_id.as_ref() else {
                        break;
                    };
                    cursor = next_src;
                }
                _ => break,
            }
        }
        for id in trail {
            cache.insert(id, resolved);
        }
        resolved
    }

    fn upstream_deps_for_indexed_sheet(&self, sheet: IndexedSheet<'a>, paired_cache: &mut HashMap<&'a SheetId, Option<&'a SheetId>>) -> Vec<SheetId> {
        let mut deps = Vec::new();
        match sheet {
            IndexedSheet::Data(ds) => collect_data_sheet_deps(ds, &mut deps),
            IndexedSheet::Info(_) => {}
            IndexedSheet::Result(rs) => {
                collect_result_sheet_deps(rs, self.default_info_id, |src| self.paired_info_sheet_id_cached(src, paired_cache), &mut deps);
            }
            IndexedSheet::Graph(gs) => {
                collect_graph_sheet_deps(gs, self.default_info_id, |src| self.paired_info_sheet_id_cached(src, paired_cache), &mut deps);
            }
            IndexedSheet::Layout(ls) => collect_layout_sheet_deps(ls, self.default_info_id, &mut deps),
        }
        deps.sort();
        deps.dedup();
        deps
    }

    /// Return sorted, deduplicated direct upstream [`SheetId`] dependencies of `id` using this index.
    #[must_use]
    pub fn upstream_dependencies(&self, id: &SheetId) -> Vec<SheetId> {
        let Some(&sheet) = self.by_id.get(id) else {
            return Vec::new();
        };
        let mut cache = HashMap::new();
        self.upstream_deps_for_indexed_sheet(sheet, &mut cache)
    }

    /// Compute sorted, deduplicated upstream dependencies for every sheet in deterministic
    /// [`SheetId`] order using memoized paired-`InfoSheet` resolution.
    #[must_use]
    pub fn all_upstream_dependencies(&self) -> BTreeMap<SheetId, Vec<SheetId>> {
        let mut adj = BTreeMap::new();
        let mut paired_cache: HashMap<&'a SheetId, Option<&'a SheetId>> = HashMap::new();
        for (&id, &sheet) in &self.by_id {
            let deps = self.upstream_deps_for_indexed_sheet(sheet, &mut paired_cache);
            adj.insert(id.clone(), deps);
        }
        adj
    }
}

fn collect_data_sheet_deps(ds: &DataSheet, deps: &mut Vec<SheetId>) {
    if let Some(info_id) = &ds.info_sheet_id {
        deps.push(info_id.clone());
    }
    for region in &ds.linked_regions {
        if let Some(up) = region.spec.source.upstream_sheet_id() {
            deps.push(up.clone());
        }
    }
}

fn collect_result_sheet_deps<'a, F>(rs: &'a ResultSheet, default_info: Option<&'a SheetId>, resolve_paired: F, deps: &mut Vec<SheetId>)
where
    F: FnMut(&'a SheetId) -> Option<&'a SheetId>,
{
    if let Some(src) = &rs.analysis.source_sheet_id {
        deps.push(src.clone());
    }
    let hooks = rs.analysis.kind.hooked_sources();
    if !hooks.is_empty() {
        let needs_fallback = hooks.iter().any(|h| matches!(h, HookSource::InfoConstant { info_sheet_id: None, .. }));
        let paired_info = if needs_fallback { rs.analysis.source_sheet_id.as_ref().and_then(resolve_paired).or(default_info) } else { None };
        for hook in &hooks {
            push_hook_dep(deps, hook, paired_info);
        }
    }
    if let crate::AnalysisKind::PowerAnalysis(p) = &rs.analysis.kind
        && let Some(info_id) = &p.info_sheet_id
    {
        deps.push(info_id.clone());
    }
    if let crate::AnalysisKind::MonteCarloSimulation(mc) = &rs.analysis.kind {
        if let Some(down_id) = &mc.downstream_result_sheet_id {
            deps.push(down_id.clone());
        }
        for scalar in &mc.tracked_scalars {
            if let Some(res_id) = &scalar.result_sheet_id {
                deps.push(res_id.clone());
            }
        }
    }
}

fn collect_graph_sheet_deps<'a, F>(gs: &'a GraphSheet, default_info: Option<&'a SheetId>, mut resolve_paired: F, deps: &mut Vec<SheetId>)
where
    F: FnMut(&'a SheetId) -> Option<&'a SheetId>,
{
    deps.push(gs.spec.primary_source_sheet_id.clone());
    for series in &gs.spec.series {
        deps.push(series.source_sheet_id.clone());
        if let Some(ov) = &series.regression_overlay {
            deps.push(ov.result_sheet_id.clone());
        }
    }
    for cmp in &gs.spec.comparisons {
        deps.push(cmp.result_sheet_id.clone());
    }
    if let Some(cld) = &gs.spec.compact_letter_display {
        deps.push(cld.result_sheet_id.clone());
    }
    for ann in &gs.spec.annotations {
        match ann {
            GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. } | GraphAnnotation::ModelEquation { result_sheet_id, .. } => {
                deps.push(result_sheet_id.clone());
            }
            GraphAnnotation::TextBox { .. }
            | GraphAnnotation::LineOrArrow { .. }
            | GraphAnnotation::Shape { .. }
            | GraphAnnotation::EmbeddedImage { .. } => {}
        }
    }
    let hooks = gs.spec.inline_hooks();
    if !hooks.is_empty() {
        let needs_fallback = hooks.iter().any(|h| matches!(h, HookSource::InfoConstant { info_sheet_id: None, .. }));
        let paired_info = if needs_fallback { resolve_paired(&gs.spec.primary_source_sheet_id).or(default_info) } else { None };
        for hook in &hooks {
            push_hook_dep(deps, hook, paired_info);
        }
    }
}

fn collect_layout_sheet_deps(ls: &LayoutSheet, default_info: Option<&SheetId>, deps: &mut Vec<SheetId>) {
    for item in &ls.spec.items {
        match item {
            LayoutItem::LiveGraph { graph_sheet_id, .. } => deps.push(graph_sheet_id.clone()),
            LayoutItem::LiveTable { source_sheet_id, .. } => deps.push(source_sheet_id.clone()),
            LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => {}
        }
    }
    for hook in ls.spec.inline_hooks() {
        push_hook_dep(deps, &hook, default_info);
    }
}

fn push_hook_dep(deps: &mut Vec<SheetId>, hook: &HookSource, fallback_info: Option<&SheetId>) {
    match hook {
        HookSource::InfoConstant { info_sheet_id: Some(id), .. } => deps.push(id.clone()),
        HookSource::InfoConstant { info_sheet_id: None, .. } => {
            if let Some(id) = fallback_info {
                deps.push(id.clone());
            }
        }
        HookSource::ResultScalar { result_sheet_id, .. } => deps.push(result_sheet_id.clone()),
        HookSource::ColumnTitleValue { data_sheet_id, .. } => deps.push(data_sheet_id.clone()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CycleVisitState {
    Visiting,
    Done,
}

fn dfs_find_cycle<'a>(
    node: &'a SheetId,
    adj: &'a BTreeMap<SheetId, Vec<SheetId>>,
    state: &mut HashMap<&'a SheetId, CycleVisitState>,
    stack: &mut Vec<&'a SheetId>,
) -> Option<Vec<SheetId>> {
    state.insert(node, CycleVisitState::Visiting);
    stack.push(node);
    if let Some(neighbors) = adj.get(node) {
        for next in neighbors {
            match state.get(next).copied() {
                Some(CycleVisitState::Visiting) => {
                    let start = stack.iter().position(|&id| id == next).unwrap_or(0);
                    let mut cycle: Vec<SheetId> = stack.get(start..).unwrap_or(&[]).iter().map(|&id| id.clone()).collect();
                    cycle.push(next.clone());
                    return Some(cycle);
                }
                Some(CycleVisitState::Done) => {}
                None => {
                    if let Some((canonical_next, _)) = adj.get_key_value(next)
                        && let Some(cycle) = dfs_find_cycle(canonical_next, adj, state, stack)
                    {
                        return Some(cycle);
                    }
                }
            }
        }
    }
    let _ = stack.pop();
    state.insert(node, CycleVisitState::Done);
    None
}

fn first_non_finite_notes_float(notes: &[FloatingNote], sheet_id: &str) -> Option<String> {
    for (idx, note) in notes.iter().enumerate() {
        let b = note.bounds_pt;
        if !b.x.is_finite() || !b.y.is_finite() || !b.width.is_finite() || !b.height.is_finite() {
            return Some(format!("{sheet_id}.floating_notes[{idx}].bounds_pt"));
        }
    }
    None
}

fn first_non_finite_cell_rows(rows: &[Vec<Cell>], ctx: &str) -> Option<String> {
    for (r, row) in rows.iter().enumerate() {
        for (s, cell) in row.iter().enumerate() {
            if let CellValue::Number(v) = cell.value
                && !v.is_finite()
            {
                return Some(format!("{ctx}[{r}][{s}]"));
            }
        }
    }
    None
}

fn first_non_finite_dataset_columns(cols: &[DataSetColumn], ctx: &str) -> Option<String> {
    for (c, col) in cols.iter().enumerate() {
        if let Some(loc) = first_non_finite_cell_rows(&col.cells, &format!("{ctx}.col[{c}]")) {
            return Some(loc);
        }
    }
    None
}

fn first_non_finite_archetype_float(arch: &TableArchetype, ctx: &str) -> Option<String> {
    match arch {
        TableArchetype::Xy(t) => {
            if let XColumnMode::GeneratedSequence { start, step, .. } = t.x_mode
                && (!start.is_finite() || !step.is_finite())
            {
                return Some(format!("{ctx}.x_mode"));
            }
            first_non_finite_cell_rows(&t.x_cells, &format!("{ctx}.x_cells")).or_else(|| first_non_finite_dataset_columns(&t.data_sets, ctx))
        }
        TableArchetype::Column(t) => first_non_finite_dataset_columns(&t.data_sets, ctx),
        TableArchetype::Grouped(t) => {
            if let Some(loc) = first_non_finite_dataset_columns(&t.data_sets, ctx) {
                return Some(loc);
            }
            if let Some(spacing) = &t.row_numeric_spacing {
                for (row, maybe_v) in spacing.iter().enumerate() {
                    if maybe_v.is_some_and(|v| !v.is_finite()) {
                        return Some(format!("{ctx}.row_numeric_spacing[{row}]"));
                    }
                }
            }
            None
        }
        TableArchetype::Contingency(t) => first_non_finite_dataset_columns(&t.data_sets, ctx),
        TableArchetype::Survival(t) => {
            for (r, cell) in t.times.iter().enumerate() {
                if let CellValue::Number(v) = cell.value
                    && !v.is_finite()
                {
                    return Some(format!("{ctx}.times[{r}]"));
                }
            }
            first_non_finite_dataset_columns(&t.cohorts, ctx)
        }
        TableArchetype::PartsOfWhole(t) => first_non_finite_dataset_columns(&t.data_sets, ctx),
        TableArchetype::MultipleVariables(t) => {
            for (c, var) in t.variables.iter().enumerate() {
                for (r, cell) in var.cells.iter().enumerate() {
                    if let CellValue::Number(v) = cell.value
                        && !v.is_finite()
                    {
                        return Some(format!("{ctx}.var[{c}][{r}]"));
                    }
                }
            }
            None
        }
        TableArchetype::Nested(t) => {
            for (g_idx, grp) in t.groups.iter().enumerate() {
                if let Some(loc) = first_non_finite_cell_rows(&grp.cells, &format!("{ctx}.group[{g_idx}]")) {
                    return Some(loc);
                }
            }
            None
        }
    }
}

fn first_non_finite_info_float(info: &InfoSheet) -> Option<String> {
    for (idx, c) in info.constants.iter().enumerate() {
        if let ConstantValue::Number(v) = c.value
            && !v.is_finite()
        {
            return Some(format!("{}.constants[{idx}]", info.id));
        }
    }
    first_non_finite_notes_float(&info.floating_notes, info.id.as_str())
}

fn result_cell_is_finite(cell: &ResultCell) -> bool {
    match cell {
        ResultCell::Number { value, .. } => value.is_finite(),
        ResultCell::PValue { raw, .. } => raw.is_finite(),
        ResultCell::ConfidenceInterval { lower, upper } => {
            let bound_ok = |b: CiBound| match b {
                CiBound::Open | CiBound::Unavailable => true,
                CiBound::Finite(v) => v.is_finite(),
            };
            bound_ok(*lower) && bound_ok(*upper)
        }
        ResultCell::Empty | ResultCell::Integer(_) | ResultCell::Text(_) | ResultCell::Boolean(_) => true,
    }
}

fn first_non_finite_result_tabs_and_curves(res: &ResultSheet) -> Option<String> {
    for (tab_idx, tab) in res.tabs.iter().enumerate() {
        for (r, row) in tab.rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                if !result_cell_is_finite(cell) {
                    return Some(format!("{}.tabs[{tab_idx}].rows[{r}][{c}]", res.id));
                }
            }
        }
    }
    for (idx, cmp) in res.pairwise_comparisons.iter().enumerate() {
        if cmp.estimate_diff.is_some_and(|v| !v.is_finite()) || !cmp.raw_p_or_q.is_finite() {
            return Some(format!("{}.pairwise_comparisons[{idx}]", res.id));
        }
    }
    for (c_idx, curve) in res.fitted_curves.iter().enumerate() {
        for (p_idx, pt) in curve.points.iter().enumerate() {
            if [Some(pt.x), Some(pt.y), pt.ci_lower, pt.ci_upper, pt.pred_lower, pt.pred_upper].into_iter().flatten().any(|v| !v.is_finite()) {
                return Some(format!("{}.fitted_curves[{c_idx}].points[{p_idx}]", res.id));
            }
        }
    }
    for (idx, detail) in res.cell_details.iter().enumerate() {
        if detail.raw_value.is_some_and(|v| !v.is_finite()) {
            return Some(format!("{}.cell_details[{idx}].raw_value", res.id));
        }
    }
    for (idx, dist) in res.bootstrap_distributions.iter().enumerate() {
        if [dist.estimate, dist.lower, dist.upper, dist.bootstrap_se, dist.confidence_percent, dist.support_min, dist.support_max]
            .into_iter()
            .any(|v| !v.is_finite())
        {
            return Some(format!("{}.bootstrap_distributions[{idx}]", res.id));
        }
        for (p_idx, &(x, d)) in dist.density_points.iter().enumerate() {
            if !x.is_finite() || !d.is_finite() {
                return Some(format!("{}.bootstrap_distributions[{idx}].density_points[{p_idx}]", res.id));
            }
        }
    }
    None
}

fn first_non_finite_nonlinear_bounds(kind: &AnalysisKind, sheet_id: &SheetId) -> Option<String> {
    let AnalysisKind::NonlinearRegression(fit) = kind else {
        return None;
    };
    for (idx, rule) in fit.parameter_rules.iter().enumerate() {
        if let ParameterScope::PerDatasetConstant(pairs) = &rule.scope {
            for (ds_idx, val) in pairs {
                if !val.is_finite() {
                    return Some(format!("{sheet_id}.parameter_rules[{idx}].per_dataset[{ds_idx}]"));
                }
            }
        }
    }
    let bounds = [fit.plot_x_min, fit.plot_x_max]
        .into_iter()
        .chain(fit.x_range_filter.into_iter().flat_map(|(a, b)| [a, b]))
        .chain(fit.y_range_filter.into_iter().flat_map(|(a, b)| [a, b]))
        .flatten();
    bounds.into_iter().any(|v| !v.is_finite()).then(|| format!("{sheet_id}.nonlinear_fit_bounds"))
}

fn first_non_finite_result_float(res: &ResultSheet) -> Option<String> {
    for (idx, s) in res.scalars.iter().enumerate() {
        if !s.value.is_finite() {
            return Some(format!("{}.scalars[{idx}]", res.id));
        }
    }
    if let Some(loc) = first_non_finite_result_tabs_and_curves(res) {
        return Some(loc);
    }
    if let Some(data) = &res.analyzable_data
        && let Some(loc) = first_non_finite_archetype_float(&data.archetype, res.id.as_str())
            .or_else(|| first_non_finite_notes_float(&data.floating_notes, res.id.as_str()))
    {
        return Some(loc);
    }
    if let Some(field) = res.analysis.first_non_finite_float() {
        return Some(format!("{}.{field}", res.id.as_str()));
    }
    first_non_finite_nonlinear_bounds(&res.analysis.kind, &res.id).or_else(|| first_non_finite_notes_float(&res.floating_notes, res.id.as_str()))
}

fn cell_text_len(cell: &Cell) -> usize {
    match &cell.value {
        CellValue::Text(s) => s.len(),
        CellValue::Empty | CellValue::Number(_) => 0,
    }
}

fn cell_rows_text_bytes(rows: &[Vec<Cell>]) -> usize {
    rows.iter().fold(0usize, |acc, row| row.iter().fold(acc, |inner, cell| inner.saturating_add(cell_text_len(cell))))
}

fn dataset_columns_text_bytes(cols: &[DataSetColumn]) -> usize {
    cols.iter().fold(0usize, |acc, col| acc.saturating_add(cell_rows_text_bytes(&col.cells)))
}

fn archetype_cell_text_bytes(arch: &TableArchetype) -> usize {
    match arch {
        TableArchetype::Xy(t) => cell_rows_text_bytes(&t.x_cells).saturating_add(dataset_columns_text_bytes(&t.data_sets)),
        TableArchetype::Column(t) => dataset_columns_text_bytes(&t.data_sets),
        TableArchetype::Grouped(t) => dataset_columns_text_bytes(&t.data_sets),
        TableArchetype::Contingency(t) => dataset_columns_text_bytes(&t.data_sets),
        TableArchetype::Survival(t) => {
            let time_bytes = t.times.iter().fold(0usize, |acc, cell| acc.saturating_add(cell_text_len(cell)));
            time_bytes.saturating_add(dataset_columns_text_bytes(&t.cohorts))
        }
        TableArchetype::PartsOfWhole(t) => dataset_columns_text_bytes(&t.data_sets),
        TableArchetype::MultipleVariables(t) => {
            t.variables.iter().fold(0usize, |acc, var| var.cells.iter().fold(acc, |inner, cell| inner.saturating_add(cell_text_len(cell))))
        }
        TableArchetype::Nested(t) => t.groups.iter().fold(0usize, |acc, grp| acc.saturating_add(cell_rows_text_bytes(&grp.cells))),
    }
}

fn result_cell_text_len(cell: &ResultCell) -> usize {
    match cell {
        ResultCell::Text(s) => s.len(),
        ResultCell::Number { prefix, units, .. } => prefix.as_deref().map_or(0, str::len).saturating_add(units.as_deref().map_or(0, str::len)),
        ResultCell::PValue { formatted, stars, .. } => formatted.len().saturating_add(stars.len()),
        ResultCell::Empty | ResultCell::Integer(_) | ResultCell::ConfidenceInterval { .. } | ResultCell::Boolean(_) => 0,
    }
}

fn result_sheet_cell_text_bytes(rs: &ResultSheet) -> usize {
    let mut total = rs.analyzable_data.as_ref().map_or(0usize, |ds| archetype_cell_text_bytes(&ds.archetype));
    for tab in &rs.tabs {
        for row in &tab.rows {
            for cell in row {
                total = total.saturating_add(result_cell_text_len(cell));
            }
        }
    }
    total
}
