//! Active and fallback sheet ID resolution across project sections.

use curvebook_doc::{ProjectDocument, SheetId, SheetSection, TableArchetype};
use serde_json::{Value, json};

/// Resolve any active or first sheet ID in `doc`.
#[must_use]
pub fn resolve_any_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id
        .clone()
        .or_else(|| doc.data_sheets.first().map(|s| s.id.clone()))
        .or_else(|| doc.graph_sheets.first().map(|s| s.id.clone()))
        .or_else(|| doc.result_sheets.first().map(|s| s.id.clone()))
        .or_else(|| doc.layout_sheets.first().map(|s| s.id.clone()))
        .or_else(|| doc.info_sheets.first().map(|s| s.id.clone()))
}

/// Resolve the active sheet ID only when it is a `DataSheet`.
#[must_use]
pub fn active_data_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id.as_ref().filter(|id| doc.data_sheet(id).is_some()).cloned()
}

/// Resolve the active `DataSheet` ID or fall back to the first `DataSheet` in `doc`.
#[must_use]
pub fn first_data_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    active_data_sheet_id(doc).or_else(|| doc.data_sheets.first().map(|s| s.id.clone()))
}

/// Resolve the most relevant `DataSheet` ID, following the active graph/result's source table before falling back to the first `DataSheet`.
#[must_use]
pub fn resolve_data_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    if let Some(active) = active_data_sheet_id(doc) {
        return Some(active);
    }
    if let Some(active) = doc.active_sheet_id.as_ref() {
        if let Some(graph) = doc.graph_sheet(active) {
            let src = &graph.spec.primary_source_sheet_id;
            if doc.data_sheet(src).is_some() {
                return Some(src.clone());
            }
        }
        if let Some(res) = doc.result_sheet(active)
            && let Some(src) = res.analysis.source_sheet_id.as_ref()
            && doc.data_sheet(src).is_some()
        {
            return Some(src.clone());
        }
    }
    doc.data_sheets.first().map(|s| s.id.clone())
}

/// Resolve the active sheet ID only when it is a `MultipleVariables` `DataSheet`.
#[must_use]
pub fn active_mv_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id
        .as_ref()
        .filter(|id| doc.data_sheet(id).is_some_and(|ds| matches!(ds.archetype, TableArchetype::MultipleVariables(_))))
        .cloned()
}

/// Return `true` when a full-stage overlay (`Welcome Hub`, `Launcher`, or `Portfolio Gallery`)
/// currently covers the active sheet so sheet-mutating actions cannot target a hidden sheet.
#[must_use]
pub fn is_stage_hidden_by_overlay(app: &crate::UiApp) -> bool {
    app.nav.welcome.open || app.egui_views.launcher_open || app.nav.gallery.open
}

/// Return `true` when a blocking modal (other than the Command Palette itself) is open.
#[must_use]
pub(crate) fn has_blocking_stage_modal(app: &crate::UiApp) -> bool {
    match app.active_modal_kind() {
        None => false,
        Some(crate::ActiveModalKind::CanvasDialog) => {
            !matches!(app.canvas_dialogs.active_dialog, crate::dialogs_canvas::ActiveDialog::CommandPalette)
        }
        Some(_) => true,
    }
}

/// Return `true` when a blocking modal other than Command Palette or Import Wizard is open.
#[must_use]
pub(crate) fn has_blocking_stage_modal_except_import_wizard(app: &crate::UiApp) -> bool {
    match app.active_modal_kind() {
        None | Some(crate::ActiveModalKind::ImportWizard) => false,
        Some(crate::ActiveModalKind::CanvasDialog) => {
            !matches!(app.canvas_dialogs.active_dialog, crate::dialogs_canvas::ActiveDialog::CommandPalette)
        }
        Some(_) => true,
    }
}

/// Return `true` when the active sheet stage is visible and not obscured by a full-stage overlay
/// or blocking modal dialog.
#[must_use]
pub(crate) fn is_sheet_stage_interactive(app: &crate::UiApp) -> bool {
    !is_stage_hidden_by_overlay(app) && !has_blocking_stage_modal(app)
}

/// Resolve the active sheet ID only when it is a `GraphSheet`.
#[must_use]
pub fn active_graph_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id.as_ref().filter(|id| doc.graph_sheet(id).is_some()).cloned()
}

/// Resolve the active sheet ID only when it is a `LayoutSheet`.
#[must_use]
pub fn active_layout_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id.as_ref().filter(|id| doc.layout_sheet(id).is_some()).cloned()
}

/// Resolve the active sheet ID only when it is a `GraphSheet` or `LayoutSheet`.
#[must_use]
pub fn active_renderable_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id.as_ref().filter(|id| is_renderable_sheet(doc, id)).cloned()
}

/// Resolve the active sheet ID only when it is a `ResultSheet`.
#[must_use]
pub fn active_result_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id.as_ref().filter(|id| doc.result_sheet(id).is_some()).cloned()
}

/// Resolve the active or first `MultipleVariables` `DataSheet` ID.
#[must_use]
pub fn resolve_mv_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    if let Some(active) = doc.active_sheet_id.as_ref()
        && let Some(ds) = doc.data_sheet(active)
        && matches!(ds.archetype, TableArchetype::MultipleVariables(_))
    {
        return Some(ds.id.clone());
    }
    doc.data_sheets.iter().find(|ds| matches!(ds.archetype, TableArchetype::MultipleVariables(_))).map(|ds| ds.id.clone())
}

/// Resolve the active or first `ResultSheet` ID.
#[must_use]
pub fn resolve_result_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id.as_ref().filter(|id| doc.result_sheet(id).is_some()).cloned().or_else(|| doc.result_sheets.first().map(|r| r.id.clone()))
}

/// Resolve the active or first `GraphSheet` ID.
#[must_use]
pub fn resolve_graph_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id.as_ref().filter(|id| doc.graph_sheet(id).is_some()).cloned().or_else(|| doc.graph_sheets.first().map(|g| g.id.clone()))
}

/// Resolve the active `GraphSheet`, first uninitialized `GraphSheet`, or first `GraphSheet`.
#[must_use]
pub fn resolve_uninit_or_graph_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id
        .as_ref()
        .filter(|id| doc.graph_sheet(id).is_some())
        .cloned()
        .or_else(|| doc.graph_sheets.iter().find(|g| !g.initialized).map(|g| g.id.clone()))
        .or_else(|| doc.graph_sheets.first().map(|g| g.id.clone()))
}

/// Resolve the active or first `LayoutSheet` ID.
#[must_use]
pub fn resolve_layout_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    doc.active_sheet_id.as_ref().filter(|id| doc.layout_sheet(id).is_some()).cloned().or_else(|| doc.layout_sheets.first().map(|l| l.id.clone()))
}

/// Whether `id` names a renderable sheet (`GraphSheet` or `LayoutSheet`) in `doc`.
#[must_use]
pub fn is_renderable_sheet(doc: &ProjectDocument, id: &SheetId) -> bool {
    matches!(doc.sheet_section(id), Some(SheetSection::Graphs | SheetSection::Layouts))
}

/// Resolve the active `GraphSheet`/`LayoutSheet`, or fall back to the first graph or layout sheet.
#[must_use]
pub fn resolve_renderable_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    if let Some(active) = doc.active_sheet_id.as_ref()
        && is_renderable_sheet(doc, active)
    {
        return Some(active.clone());
    }
    doc.graph_sheets.first().map(|g| g.id.clone()).or_else(|| doc.layout_sheets.first().map(|l| l.id.clone()))
}

/// Resolve the active `InfoSheet`, the active `DataSheet`'s paired `InfoSheet`, or the first `InfoSheet`.
#[must_use]
pub fn resolve_info_sheet_id(doc: &ProjectDocument) -> Option<SheetId> {
    if let Some(active) = doc.active_sheet_id.as_ref() {
        if doc.info_sheet(active).is_some() {
            return Some(active.clone());
        }
        if let Some(ds) = doc.data_sheet(active)
            && let Some(linked) = &ds.info_sheet_id
            && doc.info_sheet(linked).is_some()
        {
            return Some(linked.clone());
        }
    }
    doc.info_sheets.first().map(|i| i.id.clone())
}

/// Wrap an optional [`SheetId`] into `{ "sheet_id": "..." }` or `{}`.
#[must_use]
pub fn sheet_id_obj_or_empty(sheet_id: Option<SheetId>) -> Value {
    match sheet_id {
        Some(id) => json!({ "sheet_id": id.as_str() }),
        None => json!({}),
    }
}

/// Canonical sheet-target resolution classes shared across host routing, the Command Palette,
/// and default-parameter synthesis (`CB-361`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SheetTargetKind {
    Any,
    Data,
    /// Only a data table that is on screen as the active sheet, with no fallback.
    ActiveData,
    /// Only a Multiple Variables data table that is on screen as the active sheet, with no fallback.
    ActiveMv,
    Graph,
    /// Only a graph sheet that is on screen as the active sheet, with no fallback.
    ActiveGraph,
    UninitOrGraph,
    Layout,
    /// Only a layout sheet that is on screen as the active sheet, with no fallback.
    ActiveLayout,
    Renderable,
    /// Only a graph or layout sheet that is on screen as the active sheet, with no fallback.
    ActiveRenderable,
    Result,
    /// Only a result sheet that is on screen as the active sheet, with no fallback.
    ActiveResult,
    ResultOrData,
    DataOrResultActiveFirst,
}

impl SheetTargetKind {
    #[must_use]
    pub(crate) const fn is_active_only(self) -> bool {
        matches!(self, Self::ActiveData | Self::ActiveMv | Self::ActiveGraph | Self::ActiveLayout | Self::ActiveRenderable | Self::ActiveResult)
    }
}

/// Resolve a sheet target in `doc` according to `kind`.
#[must_use]
pub(crate) fn resolve_sheet_target(doc: &ProjectDocument, kind: SheetTargetKind) -> Option<SheetId> {
    match kind {
        SheetTargetKind::Any => resolve_any_sheet_id(doc),
        SheetTargetKind::Data => resolve_data_sheet_id(doc),
        SheetTargetKind::ActiveData => active_data_sheet_id(doc),
        SheetTargetKind::ActiveMv => active_mv_sheet_id(doc),
        SheetTargetKind::Graph => resolve_graph_sheet_id(doc),
        SheetTargetKind::ActiveGraph => active_graph_sheet_id(doc),
        SheetTargetKind::UninitOrGraph => resolve_uninit_or_graph_sheet_id(doc),
        SheetTargetKind::Layout => resolve_layout_sheet_id(doc),
        SheetTargetKind::ActiveLayout => active_layout_sheet_id(doc),
        SheetTargetKind::Renderable => resolve_renderable_sheet_id(doc),
        SheetTargetKind::ActiveRenderable => active_renderable_sheet_id(doc),
        SheetTargetKind::Result => resolve_result_sheet_id(doc),
        SheetTargetKind::ActiveResult => active_result_sheet_id(doc),
        SheetTargetKind::ResultOrData => resolve_result_sheet_id(doc).or_else(|| resolve_data_sheet_id(doc)),
        SheetTargetKind::DataOrResultActiveFirst => doc
            .active_sheet_id
            .as_ref()
            .filter(|id| doc.data_sheet(id).is_some() || doc.result_sheet(id).is_some())
            .cloned()
            .or_else(|| resolve_data_sheet_id(doc))
            .or_else(|| resolve_result_sheet_id(doc)),
    }
}
