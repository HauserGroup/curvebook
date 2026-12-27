//! Project Navigator tree state, anchored Family dependency pane model, and Welcome / New Table
//! + Clone Pipeline wizard state (`docs/evidence/user-interface.md`).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use curvebook_doc::{
    Cell, ChecklistStatus, CloneDataSheetOptions, ColumnDesignHint, ColumnTable, ConstantValue, ContingencyTable, DataSheet, DiagnosticPlotKind,
    DocError, GraphKind, GraphSheet, GraphSpec, GraphicalDataObject, GroupedTable, LayoutItem, LinkBorderColor, LinkSource, MultipleVariablesTable,
    NestedTable, PartsOfWholeTable, ProjectDocument, ResultSheet, ResultStatus, SheetFolderKind, SheetId, SheetOrigin, SheetSection, SubcolumnMode,
    SurvivalTable, TableArchetype, TableKind, XColumnMode, XyTable,
};
use curvebook_palette::Rgba8;
use curvebook_tools::{NavigatorDragState, ToolCommandIntent};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod fixtures;
#[cfg(test)]
mod tests;
mod tree_builder;
mod welcome;

pub use fixtures::{SAMPLE_FIXTURES, SampleFixtureDescriptor, instantiate_sample_fixture, sample_fixture_instructional_note};
pub use tree_builder::compute_sheet_disambiguation;
#[cfg(test)]
use tree_builder::graph_is_warning_or_stale;
pub use tree_builder::{collect_downstream_dependents, full_section_reorder_index, graph_kind_label};
pub use welcome::{ClonePipelineDraft, TableCreationDraft, WelcomeMode, WelcomeWizardState};

use tree_builder::{
    bfs_distances, build_downstream_map, build_folders, build_raw_entries, build_upstream_map, collect_current_family_ids_with_index,
    collect_transitive, default_empty_folders, graph_is_warning_or_stale_indexed, layout_is_warning_or_stale_indexed, matches_search,
    order_entries_by_nesting, result_is_warning_or_stale, sort_portfolio_cards,
};

/// Display mode for the five-folder Project Navigator tree (`docs/evidence/user-interface.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum NavigatorNestingMode {
    /// Five independent top-level folders (`Data Tables`, `Info`, `Results`, `Graphs`, `Layouts`).
    #[default]
    SeparateFolders,
    /// Nests derived `Results` sheets directly underneath their upstream `Data Tables` entry.
    NestedResultsUnderData,
}

/// Logical badge hue rendered in the Project Navigator (`Blue`, `Green`, `Red`, `Charcoal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NavigatorBadgeColor {
    Blue,
    Green,
    Red,
    Charcoal,
}

impl NavigatorBadgeColor {
    /// Convert to a high-contrast sRGB color swatch.
    #[must_use]
    pub const fn rgba(self) -> Rgba8 {
        match self {
            Self::Blue => Rgba8::rgb(59, 130, 246),
            Self::Green => Rgba8::rgb(22, 163, 74),
            Self::Red => Rgba8::rgb(220, 38, 38),
            Self::Charcoal => Rgba8::rgb(55, 65, 81),
        }
    }
}

/// Semantic category for a navigator status or linked-region pill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NavigatorBadgeKind {
    /// Live link to an external delimited (`CSV` / `TSV`) file.
    LiveFileLink,
    /// Live link to an internal `DataSheet` or `ResultSheet`.
    InternalTableLink,
    /// Live link to an analyzable `ResultSheet` (`Transform`, `Normalize`, `Transpose`).
    AnalyzableResultLink,
    /// Live link to a terminal statistical or regression `ResultSheet`.
    TerminalResultLink,
    /// Sheet requires recalculation in the reactive DAG.
    Dirty,
    /// Analysis or calculation failed with a diagnostic error.
    Failed,
    /// Sheet is an imported external result snapshot (not dirty/stale).
    Imported,
    /// Data table or result sheet is locked against edits (`frozen == true`).
    Frozen,
}

/// Visual status or provenance badge attached to a [`NavigatorEntry`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavigatorBadge {
    pub kind: NavigatorBadgeKind,
    pub color: NavigatorBadgeColor,
    pub rgba: Rgba8,
    pub label: String,
}

impl NavigatorBadge {
    #[must_use]
    fn new(kind: NavigatorBadgeKind, color: NavigatorBadgeColor, label: impl Into<String>) -> Self {
        Self { kind, color, rgba: color.rgba(), label: label.into() }
    }
}

/// Disambiguation metadata for one sheet in Navigator, Family lineage, and Split View selectors (`R20.12`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SheetDisambiguation {
    pub subtitle: Option<String>,
    pub has_duplicate_title: bool,
}

/// Navigator entry summarizing one sheet in one of the five project sections.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavigatorEntry {
    pub sheet_id: SheetId,
    pub section: SheetSection,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub has_duplicate_title: bool,
    pub is_active: bool,
    pub is_bold: bool,
    pub is_upstream_dependency: bool,
    pub is_downstream_dependent: bool,
    pub is_frozen: bool,
    pub is_dirty: bool,
    pub archetype_label: Option<String>,
    pub parent_sheet_id: Option<SheetId>,
    pub nesting_depth: usize,
    pub color_tag: Option<Rgba8>,
    pub link_colors: Vec<LinkBorderColor>,
    pub badges: Vec<NavigatorBadge>,
    pub floating_note_count: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<SheetOrigin>,
}

/// One of the five canonical folders in the Project Navigator (`Data Tables`, `Info`, `Results`,
/// `Graphs`, `Layouts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavigatorFolder {
    pub section: SheetSection,
    pub label: String,
    pub collapsed: bool,
    pub entries: Vec<NavigatorEntry>,
}

/// Relationship of a sheet inside the anchored Family pane relative to `family_anchor_sheet_id`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FamilyRelation {
    Anchor,
    Upstream,
    Downstream,
}

/// Node displayed in the live Family dependency pane (`Data -> Transform -> Stats/Fit -> Graph -> Layout`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FamilyPaneNode {
    pub sheet_id: SheetId,
    pub section: SheetSection,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    #[serde(default)]
    pub has_duplicate_title: bool,
    pub relation: FamilyRelation,
    pub hop_distance: usize,
    pub is_active: bool,
    pub is_anchor: bool,
    pub is_frozen: bool,
    pub is_dirty: bool,
    #[serde(default)]
    pub color_tag: Option<Rgba8>,
    #[serde(default)]
    pub link_colors: Vec<LinkBorderColor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<SheetOrigin>,
}

/// Active keyboard focus pane cycled with `F6` / `Shift+F6`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ActiveWorkspacePane {
    Navigator,
    FamilyStrip,
    #[default]
    MainCanvasOrGrid,
    Inspector,
    FloatingNotes,
}

impl ActiveWorkspacePane {
    /// Canonical pane focus cycle order (`F6` forward, `Shift+F6` reverse).
    pub const CYCLE_ORDER: [Self; 5] = [Self::Navigator, Self::FamilyStrip, Self::MainCanvasOrGrid, Self::Inspector, Self::FloatingNotes];

    /// Step one pane forward (`reverse = false`) or backward (`reverse = true`).
    #[must_use]
    pub const fn cycle(self, reverse: bool) -> Self {
        let idx = match self {
            Self::Navigator => 0,
            Self::FamilyStrip => 1,
            Self::MainCanvasOrGrid => 2,
            Self::Inspector => 3,
            Self::FloatingNotes => 4,
        };
        let len = Self::CYCLE_ORDER.len();
        let next = if reverse { (idx + len - 1) % len } else { (idx + 1) % len };
        match next {
            0 => Self::Navigator,
            1 => Self::FamilyStrip,
            2 => Self::MainCanvasOrGrid,
            3 => Self::Inspector,
            _ => Self::FloatingNotes,
        }
    }
}

/// Sort order options inside Portfolio Gallery (`R10.35`, Locked Decision #1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum GallerySortOrder {
    /// Follow Navigator folder sequence (`Data -> Info -> Results -> Graphs -> Layouts`) with collapsible sections in `All`.
    #[default]
    NavigatorOrder,
    /// Alphabetical by sheet title (`A–Z`), flattened across folders.
    NameAsc,
    /// Grouped by sheet type (`Graphs -> Layouts -> Data -> Results -> Info`) with collapsible sections in `All`.
    Type,
    /// Descending by series, panels, rows, tabs, or constants count, flattened across folders.
    SeriesOrRows,
}

impl GallerySortOrder {
    /// Ordered list of all supported Portfolio Gallery sort options.
    pub const ALL: [Self; 4] = [Self::NavigatorOrder, Self::NameAsc, Self::Type, Self::SeriesOrRows];

    /// Stable machine slug for inspection metadata and widget IDs.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::NavigatorOrder => "navigator_order",
            Self::NameAsc => "name_az",
            Self::Type => "type",
            Self::SeriesOrRows => "series_or_rows",
        }
    }

    /// Localization catalog key for this sort option.
    #[must_use]
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::NavigatorOrder => "gallery.sort.navigator",
            Self::NameAsc => "gallery.sort.name_az",
            Self::Type => "gallery.sort.type",
            Self::SeriesOrRows => "gallery.sort.series_rows",
        }
    }

    /// Locked Decision #1: collapsible section headers appear in `All` view only for `NavigatorOrder` and `Type`.
    #[must_use]
    pub const fn uses_collapsible_sections(self) -> bool {
        matches!(self, Self::NavigatorOrder | Self::Type)
    }
}

/// Per-folder sheet counts displayed on Portfolio Gallery filter pills (`R10.35`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GalleryFolderCounts {
    pub total: usize,
    pub data: usize,
    pub info: usize,
    pub results: usize,
    pub graphs: usize,
    pub layouts: usize,
}

impl GalleryFolderCounts {
    /// Compute sheet counts per folder from `doc`.
    #[must_use]
    pub fn from_document(doc: &ProjectDocument) -> Self {
        let data = doc.data_sheets.len();
        let info = doc.info_sheets.len();
        let results = doc.result_sheets.len();
        let graphs = doc.graph_sheets.len();
        let layouts = doc.layout_sheets.len();
        Self { total: data + info + results + graphs + layouts, data, info, results, graphs, layouts }
    }

    /// Count matching an optional folder filter (`None` = `All`).
    #[must_use]
    pub const fn for_filter(self, filter: Option<SheetFolderKind>) -> usize {
        match filter {
            None => self.total,
            Some(SheetFolderKind::Data) => self.data,
            Some(SheetFolderKind::Info) => self.info,
            Some(SheetFolderKind::Results) => self.results,
            Some(SheetFolderKind::Graphs) => self.graphs,
            Some(SheetFolderKind::Layouts) => self.layouts,
        }
    }
}

/// Visual summary card rendered in the Portfolio Gallery overview and batch-export view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortfolioCard {
    pub sheet_id: SheetId,
    pub title: String,
    pub folder: SheetFolderKind,
    pub badge_label: String,
    pub subtitle: String,
    pub color_tag: Option<Rgba8>,
    pub active: bool,
    pub selected: bool,
    #[serde(default)]
    pub is_frozen: bool,
    #[serde(default)]
    pub is_uninitialized: bool,
    #[serde(default)]
    pub is_warning_or_stale: bool,
    #[serde(default)]
    pub metric_count: usize,
    #[serde(default)]
    pub navigator_index: usize,
}

/// State for the Project Portfolio Gallery overlay supporting folder filters, sorting, and multi-select batch workflows.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PortfolioGalleryState {
    pub open: bool,
    pub filter_folder: Option<SheetFolderKind>,
    pub selected_ids: BTreeSet<SheetId>,
    pub cards: Vec<PortfolioCard>,
    #[serde(default)]
    pub search_query: String,
    #[serde(default)]
    pub sort_order: GallerySortOrder,
    #[serde(default)]
    pub current_family_only: bool,
}

/// Build an `"info.setConstant"` [`ToolCommandIntent`] for updating or creating an [`curvebook_doc::InfoSheet`] constant.
#[must_use]
pub fn build_set_info_constant_command(sheet_id: &SheetId, name: &str, value: &ConstantValue, units: Option<&str>) -> ToolCommandIntent {
    let mut obj = serde_json::Map::new();
    obj.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
    obj.insert(String::from("name"), json!(name));
    match value {
        ConstantValue::Empty => {
            obj.insert(String::from("value"), Value::Null);
        }
        ConstantValue::Number(v) => {
            obj.insert(String::from("value"), if v.is_finite() { json!(v) } else { Value::Null });
        }
        ConstantValue::Text(s) => {
            obj.insert(String::from("value"), json!(s));
        }
        ConstantValue::Date(s) => {
            obj.insert(String::from("value"), json!(s));
            obj.insert(String::from("kind"), json!("date"));
        }
    }
    if let Some(u) = units {
        obj.insert(String::from("units"), json!(u));
    }
    ToolCommandIntent::new("info.setConstant", Value::Object(obj))
}

/// Build an `"info.setNote"` [`ToolCommandIntent`] for updating or appending structured notes on an [`curvebook_doc::InfoSheet`].
#[must_use]
pub fn build_set_info_notes_command(sheet_id: &SheetId, markdown: &str, append: bool) -> ToolCommandIntent {
    ToolCommandIntent::new(
        "info.setNote",
        json!({
            "sheet_id": sheet_id.as_str(),
            "text": markdown,
            "append": append,
        }),
    )
}

/// Front-end drawer state for the Project Navigator, Family dependency pane, and Welcome wizard.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WorkspaceNavState {
    pub navigator_open: bool,
    pub inspector_open: bool,
    pub active_pane: ActiveWorkspacePane,
    pub navigator_drag: NavigatorDragState,
    pub gallery: PortfolioGalleryState,
    pub floating_notes_collapsed: BTreeMap<(SheetId, String), bool>,
    pub entries: Vec<NavigatorEntry>,
    pub family_related_ids: Vec<SheetId>,
    pub nesting_mode: NavigatorNestingMode,
    pub search_query: String,
    pub folders: Vec<NavigatorFolder>,
    pub all_entries: Vec<NavigatorEntry>,
    pub collapsed_sections: Vec<SheetSection>,
    #[serde(default)]
    pub nested_collapsed_parents: BTreeSet<SheetId>,
    pub family_anchor_sheet_id: Option<SheetId>,
    pub family_nodes: Vec<FamilyPaneNode>,
    pub transitive_upstream_ids: Vec<SheetId>,
    pub transitive_downstream_ids: Vec<SheetId>,
    pub welcome: WelcomeWizardState,
    pub pending_intents: Vec<ToolCommandIntent>,
}

impl Default for WorkspaceNavState {
    fn default() -> Self {
        Self {
            navigator_open: true,
            inspector_open: true,
            active_pane: ActiveWorkspacePane::default(),
            navigator_drag: NavigatorDragState::default(),
            gallery: PortfolioGalleryState::default(),
            floating_notes_collapsed: BTreeMap::new(),
            entries: Vec::new(),
            family_related_ids: Vec::new(),
            nesting_mode: NavigatorNestingMode::SeparateFolders,
            search_query: String::new(),
            folders: default_empty_folders(),
            all_entries: Vec::new(),
            collapsed_sections: Vec::new(),
            nested_collapsed_parents: BTreeSet::new(),
            family_anchor_sheet_id: None,
            family_nodes: Vec::new(),
            transitive_upstream_ids: Vec::new(),
            transitive_downstream_ids: Vec::new(),
            welcome: WelcomeWizardState::default(),
            pending_intents: Vec::new(),
        }
    }
}

/// Resolve the live zero-based index of `sheet_id` inside `folder` of `doc`, if still present.
#[cfg(any(test, feature = "test-support"))]
#[must_use]
pub fn live_sheet_index_in_folder(doc: &ProjectDocument, folder: SheetFolderKind, sheet_id: &str) -> Option<usize> {
    match folder {
        SheetFolderKind::Data => doc.data_sheets.iter().position(|s| s.id.as_str() == sheet_id),
        SheetFolderKind::Info => doc.info_sheets.iter().position(|s| s.id.as_str() == sheet_id),
        SheetFolderKind::Results => doc.result_sheets.iter().position(|s| s.id.as_str() == sheet_id),
        SheetFolderKind::Graphs => doc.graph_sheets.iter().position(|s| s.id.as_str() == sheet_id),
        SheetFolderKind::Layouts => doc.layout_sheets.iter().position(|s| s.id.as_str() == sheet_id),
    }
}

#[cfg(any(test, feature = "test-support"))]
fn folder_len(doc: &ProjectDocument, folder: SheetFolderKind) -> usize {
    match folder {
        SheetFolderKind::Data => doc.data_sheets.len(),
        SheetFolderKind::Info => doc.info_sheets.len(),
        SheetFolderKind::Results => doc.result_sheets.len(),
        SheetFolderKind::Graphs => doc.graph_sheets.len(),
        SheetFolderKind::Layouts => doc.layout_sheets.len(),
    }
}

impl WorkspaceNavState {
    /// Cycle active workspace pane focus forward (`reverse = false`, `F6`) or backward (`reverse = true`, `Shift+F6`).
    pub fn cycle_focus_pane(&mut self, reverse: bool) -> ActiveWorkspacePane {
        self.active_pane = self.active_pane.cycle(reverse);
        self.active_pane
    }

    /// Begin dragging a navigator sheet within `folder` starting at `from_index`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn begin_sheet_drag(&mut self, folder: SheetFolderKind, sheet_id: impl Into<String>, from_index: usize) {
        self.navigator_drag.begin_drag(folder, sheet_id, from_index);
    }

    /// Update the live drop slot index during an active navigator sheet drag.
    #[cfg(any(test, feature = "test-support"))]
    pub fn update_sheet_hover(&mut self, to_index: usize) {
        self.navigator_drag.update_hover(to_index);
    }

    /// Update the live drop slot index only when `folder` matches the dragged sheet's folder.
    #[cfg(any(test, feature = "test-support"))]
    pub fn update_sheet_hover_in_folder(&mut self, folder: SheetFolderKind, to_index: usize) {
        self.navigator_drag.update_hover_in_folder(folder, to_index);
    }

    /// Cancel an in-progress navigator sheet drag without emitting a reorder command.
    pub fn cancel_sheet_drag(&mut self) {
        self.navigator_drag.cancel();
    }

    /// Commit an active navigator drag-reorder as an engine `("sheet.reorder", payload)` command pair.
    #[cfg(any(test, feature = "test-support"))]
    pub fn commit_sheet_drop_command(&mut self) -> Option<(&'static str, Value)> {
        let (folder, from_index, to_index) = self.navigator_drag.commit_drop()?;
        if from_index == to_index {
            return None;
        }
        Some(("sheet.reorder", json!({ "folder": folder, "from_index": from_index, "to_index": to_index })))
    }

    /// Commit an active navigator drag-reorder by resolving the dragged `sheet_id` against the
    /// live `ProjectDocument` (`R1-S11-11`) rather than relying on the start index captured before
    /// mid-drag edits.
    #[cfg(any(test, feature = "test-support"))]
    pub fn commit_sheet_drop_command_for_doc(&mut self, doc: &ProjectDocument) -> Option<(&'static str, Value)> {
        let (folder, sheet_id, _captured_from_index, raw_to_index) = self.navigator_drag.commit_drop_with_sheet()?;
        let live_from_index = live_sheet_index_in_folder(doc, folder, &sheet_id)?;
        let count = folder_len(doc, folder);
        let to_index = raw_to_index.min(count.saturating_sub(1));
        if live_from_index == to_index {
            return None;
        }
        Some(("sheet.reorder", json!({ "sheet_id": sheet_id, "folder": folder, "index": to_index, "to_index": to_index })))
    }

    /// Toggle visibility of the Project Portfolio Gallery overview.
    pub fn toggle_gallery(&mut self) -> bool {
        self.gallery.open = !self.gallery.open;
        self.gallery.open
    }

    /// Update the active folder filter and refresh gallery cards from `doc`.
    pub fn set_gallery_filter(&mut self, folder: Option<SheetFolderKind>, doc: &ProjectDocument) {
        self.gallery.filter_folder = folder;
        self.sync_gallery(doc);
    }

    /// Select a gallery card (single-select when `additive = false`, toggle membership when `additive = true`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn select_gallery_card(&mut self, sheet_id: &SheetId, additive: bool) {
        if additive {
            if !self.gallery.selected_ids.remove(sheet_id) {
                self.gallery.selected_ids.insert(sheet_id.clone());
            }
        } else {
            self.gallery.selected_ids.clear();
            self.gallery.selected_ids.insert(sheet_id.clone());
        }
        for card in &mut self.gallery.cards {
            card.selected = self.gallery.selected_ids.contains(&card.sheet_id);
        }
    }

    /// Clear all multi-selected Portfolio Gallery sheet IDs.
    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_gallery_selection(&mut self) {
        self.gallery.selected_ids.clear();
        for card in &mut self.gallery.cards {
            card.selected = false;
        }
    }

    /// Return selected sheet IDs ordered consistently with visible gallery cards (for batch figure export).
    #[must_use]
    pub fn selected_gallery_ids(&self) -> Vec<SheetId> {
        let mut out: Vec<SheetId> = self.gallery.cards.iter().filter(|c| c.selected).map(|c| c.sheet_id.clone()).collect();
        for id in &self.gallery.selected_ids {
            if !out.contains(id) {
                out.push(id.clone());
            }
        }
        out
    }

    /// Collect every sheet ID belonging to the active Navigator/Family lineage (`R10.35`).
    #[must_use]
    pub fn collect_current_family_ids(&self, doc: &ProjectDocument) -> BTreeSet<SheetId> {
        let mut out = BTreeSet::new();
        for node in &self.family_nodes {
            out.insert(node.sheet_id.clone());
        }
        for id in &self.family_related_ids {
            out.insert(id.clone());
        }
        for id in &self.transitive_upstream_ids {
            out.insert(id.clone());
        }
        for id in &self.transitive_downstream_ids {
            out.insert(id.clone());
        }
        if let Some(anchor) = self.family_anchor_sheet_id.as_ref().or(doc.family_anchor_sheet_id.as_ref()).or(doc.active_sheet_id.as_ref()) {
            out.insert(anchor.clone());
            if self.family_nodes.is_empty() {
                let upstream_map = build_upstream_map(doc);
                let downstream_map = build_downstream_map(&upstream_map);
                out.extend(collect_transitive(anchor, &upstream_map));
                out.extend(collect_transitive(anchor, &downstream_map));
            }
        }
        out
    }

    /// Update Portfolio Gallery view options (search, sort order, Current Family filter) and resync cards.
    pub fn set_gallery_view_options(
        &mut self,
        doc: &ProjectDocument,
        search_query: Option<String>,
        sort_order: Option<GallerySortOrder>,
        current_family_only: Option<bool>,
    ) {
        if let Some(q) = search_query {
            self.gallery.search_query = q;
        }
        if let Some(s) = sort_order {
            self.gallery.sort_order = s;
        }
        if let Some(f) = current_family_only {
            self.gallery.current_family_only = f;
        }
        self.sync_gallery(doc);
    }

    /// Build ordered, filtered [`PortfolioCard`] entries using explicit search/sort/family overrides so
    /// [`Self::sync_gallery`] and `center_stage` always share the exact same ordering (`R10.35`).
    #[must_use]
    pub fn build_gallery_cards_with(
        &self,
        doc: &ProjectDocument,
        search_query: &str,
        sort_order: GallerySortOrder,
        current_family_only: bool,
    ) -> Vec<PortfolioCard> {
        let index = doc.sheet_index();
        let active = doc.active_sheet_id.as_ref();
        let selected = &self.gallery.selected_ids;
        let filter = self.gallery.filter_folder;
        let query = search_query.trim();
        let family_ids = current_family_only.then(|| collect_current_family_ids_with_index(doc, &index));
        let mut cards = Vec::new();
        let mut nav_idx = 0usize;

        let matches_query = |card: &PortfolioCard| {
            if let Some(ref fam) = family_ids
                && !fam.contains(&card.sheet_id)
            {
                return false;
            }
            if query.is_empty() {
                return true;
            }
            crate::search_match::matches_filter(query, &[card.title.as_str(), card.badge_label.as_str(), card.subtitle.as_str()])
        };

        for s in &doc.data_sheets {
            let idx = nav_idx;
            nav_idx += 1;
            if !filter.is_none_or(|f| f == SheetFolderKind::Data) {
                continue;
            }
            let rows = s.archetype.row_count();
            let cols = s.archetype.column_count();
            let card = PortfolioCard {
                sheet_id: s.id.clone(),
                title: s.title.clone(),
                folder: SheetFolderKind::Data,
                badge_label: s.kind().label().to_owned(),
                subtitle: format!("{rows} × {cols}"),
                color_tag: s.color_tag,
                active: active == Some(&s.id),
                selected: selected.contains(&s.id),
                is_frozen: s.frozen,
                is_uninitialized: false,
                is_warning_or_stale: false,
                metric_count: rows,
                navigator_index: idx,
            };
            if matches_query(&card) {
                cards.push(card);
            }
        }
        for s in &doc.info_sheets {
            let idx = nav_idx;
            nav_idx += 1;
            if !filter.is_none_or(|f| f == SheetFolderKind::Info) {
                continue;
            }
            let constants_len = s.constants.len();
            let card = PortfolioCard {
                sheet_id: s.id.clone(),
                title: s.title.clone(),
                folder: SheetFolderKind::Info,
                badge_label: String::from("Info"),
                subtitle: format!("{constants_len} constants"),
                color_tag: s.color_tag,
                active: active == Some(&s.id),
                selected: selected.contains(&s.id),
                is_frozen: false,
                is_uninitialized: false,
                is_warning_or_stale: false,
                metric_count: constants_len,
                navigator_index: idx,
            };
            if matches_query(&card) {
                cards.push(card);
            }
        }
        for s in &doc.result_sheets {
            let idx = nav_idx;
            nav_idx += 1;
            if !filter.is_none_or(|f| f == SheetFolderKind::Results) {
                continue;
            }
            let tabs_len = s.tabs.len();
            let card = PortfolioCard {
                sheet_id: s.id.clone(),
                title: s.title().to_owned(),
                folder: SheetFolderKind::Results,
                badge_label: String::from("Result"),
                subtitle: format!("{tabs_len} tabs"),
                color_tag: s.color_tag,
                active: active == Some(&s.id),
                selected: selected.contains(&s.id),
                is_frozen: s.frozen || s.analyzable_data.as_ref().is_some_and(|ds| ds.frozen),
                is_uninitialized: false,
                is_warning_or_stale: result_is_warning_or_stale(s),
                metric_count: tabs_len,
                navigator_index: idx,
            };
            if matches_query(&card) {
                cards.push(card);
            }
        }
        for s in &doc.graph_sheets {
            let idx = nav_idx;
            nav_idx += 1;
            if !filter.is_none_or(|f| f == SheetFolderKind::Graphs) {
                continue;
            }
            let series_len = s.spec.series.len();
            let card = PortfolioCard {
                sheet_id: s.id.clone(),
                title: s.title.clone(),
                folder: SheetFolderKind::Graphs,
                badge_label: graph_kind_label(&s.spec).to_owned(),
                subtitle: if s.initialized { format!("{series_len} series") } else { String::from("Uninitialized") },
                color_tag: s.color_tag,
                active: active == Some(&s.id),
                selected: selected.contains(&s.id),
                is_frozen: false,
                is_uninitialized: !s.initialized,
                is_warning_or_stale: graph_is_warning_or_stale_indexed(&index, s),
                metric_count: series_len,
                navigator_index: idx,
            };
            if matches_query(&card) {
                cards.push(card);
            }
        }
        for s in &doc.layout_sheets {
            let idx = nav_idx;
            nav_idx += 1;
            if !filter.is_none_or(|f| f == SheetFolderKind::Layouts) {
                continue;
            }
            let items_len = s.spec.items.len();
            let card = PortfolioCard {
                sheet_id: s.id.clone(),
                title: s.title.clone(),
                folder: SheetFolderKind::Layouts,
                badge_label: String::from("Layout"),
                subtitle: format!("{items_len} items"),
                color_tag: s.color_tag,
                active: active == Some(&s.id),
                selected: selected.contains(&s.id),
                is_frozen: false,
                is_uninitialized: false,
                is_warning_or_stale: layout_is_warning_or_stale_indexed(&index, s),
                metric_count: items_len,
                navigator_index: idx,
            };
            if matches_query(&card) {
                cards.push(card);
            }
        }

        sort_portfolio_cards(&mut cards, sort_order);
        cards
    }

    /// Rebuild Portfolio Gallery cards from `doc`, pruning deleted sheet IDs from `selected_ids`.
    pub fn sync_gallery(&mut self, doc: &ProjectDocument) {
        let valid_ids: BTreeSet<SheetId> = doc
            .data_sheets
            .iter()
            .map(|s| s.id.clone())
            .chain(doc.info_sheets.iter().map(|s| s.id.clone()))
            .chain(doc.result_sheets.iter().map(|s| s.id.clone()))
            .chain(doc.graph_sheets.iter().map(|s| s.id.clone()))
            .chain(doc.layout_sheets.iter().map(|s| s.id.clone()))
            .collect();
        self.gallery.selected_ids.retain(|id| valid_ids.contains(id));

        self.gallery.cards =
            self.build_gallery_cards_with(doc, &self.gallery.search_query, self.gallery.sort_order, self.gallery.current_family_only);
    }

    /// Toggle collapsed state for a [`curvebook_doc::FloatingNote`] identifier and return the new collapsed flag.
    #[cfg(any(test, feature = "test-support"))]
    pub fn toggle_floating_note(&mut self, note_id: &str) -> bool {
        let collapsed = self.floating_notes_collapsed.entry((SheetId::new("_global"), note_id.to_owned())).or_insert(false);
        *collapsed = !*collapsed;
        *collapsed
    }

    /// Return whether a [`curvebook_doc::FloatingNote`] is currently collapsed in the UI.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn is_floating_note_collapsed(&self, note_id: &str) -> bool {
        self.floating_notes_collapsed.get(&(SheetId::new("_global"), note_id.to_owned())).copied().unwrap_or(false)
    }
}

impl WorkspaceNavState {
    /// Switch between [`NavigatorNestingMode::SeparateFolders`] and
    /// [`NavigatorNestingMode::NestedResultsUnderData`] and refresh from `doc`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nesting_mode(&mut self, mode: NavigatorNestingMode, doc: &ProjectDocument) {
        self.nesting_mode = mode;
        self.sync_from_document(doc);
    }

    /// Update the live navigator search filter and refresh entries from `doc`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_search_query(&mut self, query: impl Into<String>, doc: &ProjectDocument) {
        self.search_query = query.into();
        self.sync_from_document(doc);
    }

    /// Enqueue a `sheet.select` intent for a click in the main Project Navigator without mutating `doc`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn click_navigator_entry(&mut self, doc: &ProjectDocument, sheet_id: &SheetId) -> Result<(), DocError> {
        if doc.sheet_section(sheet_id).is_none() {
            return Err(DocError::SheetNotFound { sheet_id: sheet_id.clone() });
        }
        self.pending_intents.push(ToolCommandIntent {
            command_id: String::from("sheet.select"),
            params: json!({ "sheet_id": sheet_id.as_str(), "mode": "navigator" }),
        });
        Ok(())
    }

    /// Enqueue `sheet.select` intent(s) for clicking a row inside the Linked sheets pane without mutating `doc`:
    /// - Clicking any row (including `Data` sheets, single- or double-click) keeps `family_anchor_sheet_id` stable
    ///   by emitting `mode: "family"`.
    /// - When `family_anchor_sheet_id` is unset/missing while a valid `active_sheet_id` exists, stores that open
    ///   sheet as the scope first (`mode: "navigator"`) before opening the clicked row (`mode: "family"`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn click_family_entry(&mut self, doc: &ProjectDocument, sheet_id: &SheetId, _double_click: bool) -> Result<(), DocError> {
        if doc.sheet_section(sheet_id).is_none() {
            return Err(DocError::SheetNotFound { sheet_id: sheet_id.clone() });
        }
        if doc.family_anchor_sheet_id.as_ref().is_none_or(|id| doc.sheet_section(id).is_none())
            && let Some(open_id) = doc.active_sheet_id.as_ref().filter(|id| doc.sheet_section(id).is_some())
            && open_id != sheet_id
        {
            self.pending_intents.push(ToolCommandIntent {
                command_id: String::from("sheet.select"),
                params: json!({ "sheet_id": open_id.as_str(), "mode": "navigator" }),
            });
        }
        self.pending_intents
            .push(ToolCommandIntent { command_id: String::from("sheet.select"), params: json!({ "sheet_id": sheet_id.as_str(), "mode": "family" }) });
        Ok(())
    }

    /// Borrow all matching entries for the active search filter.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn filtered_entries(&self) -> Vec<&NavigatorEntry> {
        self.entries.iter().collect()
    }

    /// Whether a Project Navigator folder section is currently collapsed.
    #[must_use]
    pub fn is_section_collapsed(&self, section: SheetSection) -> bool {
        self.collapsed_sections.contains(&section)
    }

    /// Expand or collapse a Project Navigator folder section, keeping `folders` in sync.
    pub fn set_section_collapsed(&mut self, section: SheetSection, collapsed: bool) {
        if collapsed {
            if !self.collapsed_sections.contains(&section) {
                self.collapsed_sections.push(section);
            }
        } else {
            self.collapsed_sections.retain(|s| *s != section);
        }
        for folder in &mut self.folders {
            if folder.section == section {
                folder.collapsed = collapsed;
            }
        }
    }

    /// Toggle a Project Navigator folder section and return its new collapsed state.
    pub fn toggle_section(&mut self, section: SheetSection) -> bool {
        let next = !self.is_section_collapsed(section);
        self.set_section_collapsed(section, next);
        next
    }

    /// Whether a nested parent sheet in `NestedResultsUnderData` mode is currently collapsed.
    #[must_use]
    pub fn is_nested_parent_collapsed(&self, sheet_id: &SheetId) -> bool {
        self.nested_collapsed_parents.contains(sheet_id)
    }

    /// Expand or collapse a nested parent sheet in `NestedResultsUnderData` mode.
    pub fn set_nested_parent_collapsed(&mut self, sheet_id: SheetId, collapsed: bool) {
        if collapsed {
            self.nested_collapsed_parents.insert(sheet_id);
        } else {
            self.nested_collapsed_parents.remove(&sheet_id);
        }
    }

    /// Expand the folder section and any collapsed nested parents that could hide `sheet_id`.
    pub fn expand_ancestors_for_sheet(&mut self, sheet_id: &SheetId) {
        let sections: Vec<SheetSection> =
            self.folders.iter().filter(|f| f.entries.iter().any(|e| &e.sheet_id == sheet_id)).map(|f| f.section).collect();
        for section in sections {
            self.set_section_collapsed(section, false);
        }
        let mut cursor = sheet_id.clone();
        let max_hops = self.all_entries.len();
        for _ in 0..max_hops {
            let Some(parent) = self.all_entries.iter().find(|e| e.sheet_id == cursor).and_then(|e| e.parent_sheet_id.clone()) else {
                break;
            };
            self.nested_collapsed_parents.remove(&parent);
            if parent == cursor {
                break;
            }
            cursor = parent;
        }
    }

    /// Synchronize navigator folders, search results, transitive dependency highlighting, badges,
    /// and anchored Family-pane nodes from `doc`.
    pub fn sync_from_document(&mut self, doc: &ProjectDocument) {
        self.nested_collapsed_parents.retain(|id| doc.sheet_section(id).is_some());
        let upstream_map = build_upstream_map(doc);
        let downstream_map = build_downstream_map(&upstream_map);

        let (up_set, down_set) = match &doc.active_sheet_id {
            Some(active_id) => (collect_transitive(active_id, &upstream_map), collect_transitive(active_id, &downstream_map)),
            None => (BTreeSet::new(), BTreeSet::new()),
        };

        self.transitive_upstream_ids = up_set.iter().cloned().collect();
        self.transitive_downstream_ids = down_set.iter().cloned().collect();

        let raw_entries = build_raw_entries(doc, &up_set, &down_set);
        let ordered_all = order_entries_by_nesting(doc, raw_entries, self.nesting_mode);

        let query = self.search_query.trim();
        self.all_entries = ordered_all;
        self.entries = self.all_entries.iter().filter(|e| matches_search(e, query)).cloned().collect();
        self.folders = build_folders(&self.entries, self.nesting_mode, &self.collapsed_sections);

        self.family_anchor_sheet_id = doc
            .family_anchor_sheet_id
            .as_ref()
            .filter(|id| doc.sheet_section(id).is_some())
            .or_else(|| doc.active_sheet_id.as_ref().filter(|id| doc.sheet_section(id).is_some()))
            .cloned();
        self.sync_family_pane(doc, &upstream_map);
        self.sync_gallery(doc);
    }

    fn sync_family_pane(&mut self, doc: &ProjectDocument, upstream_map: &BTreeMap<SheetId, Vec<SheetId>>) {
        self.family_nodes.clear();
        self.family_related_ids.clear();

        let Some(scope_id) = self.family_anchor_sheet_id.clone() else {
            return;
        };
        if doc.sheet_section(&scope_id).is_none() {
            return;
        }

        // Locally enrich the adjacency graph with `info.linked_data_sheets` so paired Info sheets
        // appear symmetrically under Sources of their data tables / downstream sheets and those
        // sheets appear under Used by of the Info sheet, without mutating `ProjectDocument::upstream_dependencies`.
        let mut local_upstream = upstream_map.clone();
        for info in &doc.info_sheets {
            for data_id in &info.linked_data_sheets {
                if data_id != &info.id && doc.sheet_section(data_id).is_some() {
                    let deps = local_upstream.entry(data_id.clone()).or_default();
                    if !deps.contains(&info.id) {
                        deps.push(info.id.clone());
                    }
                }
            }
        }
        let local_downstream = build_downstream_map(&local_upstream);

        let up_dist = bfs_distances(&scope_id, &local_upstream);
        let down_dist = bfs_distances(&scope_id, &local_downstream);

        for entry in &self.all_entries {
            if entry.sheet_id == scope_id {
                continue;
            }
            let relation_and_dist = if let Some(&d) = up_dist.get(&entry.sheet_id) {
                Some((FamilyRelation::Upstream, d))
            } else {
                down_dist.get(&entry.sheet_id).map(|&d| (FamilyRelation::Downstream, d))
            };

            if let Some((relation, hop_distance)) = relation_and_dist {
                self.family_related_ids.push(entry.sheet_id.clone());
                self.family_nodes.push(FamilyPaneNode {
                    sheet_id: entry.sheet_id.clone(),
                    section: entry.section,
                    title: entry.title.clone(),
                    subtitle: entry.subtitle.clone(),
                    has_duplicate_title: entry.has_duplicate_title,
                    relation,
                    hop_distance,
                    is_active: entry.is_active,
                    is_anchor: false,
                    is_frozen: entry.is_frozen,
                    is_dirty: entry.is_dirty,
                    color_tag: entry.color_tag,
                    link_colors: entry.link_colors.clone(),
                    origin: entry.origin.clone(),
                });
            }
        }
    }
}

/// Return all [`FloatingNote`](curvebook_doc::FloatingNote) overlays attached to sheet `id`.
#[must_use]
pub fn sheet_floating_notes<'a>(doc: &'a ProjectDocument, id: &SheetId) -> &'a [curvebook_doc::FloatingNote] {
    if let Some(ds) = doc.data_sheet(id) {
        &ds.floating_notes
    } else if let Some(info) = doc.info_sheet(id) {
        &info.floating_notes
    } else if let Some(rs) = doc.result_sheet(id) {
        &rs.floating_notes
    } else if let Some(gs) = doc.graph_sheet(id) {
        &gs.floating_notes
    } else if let Some(ls) = doc.layout_sheet(id) {
        &ls.floating_notes
    } else {
        &[]
    }
}
