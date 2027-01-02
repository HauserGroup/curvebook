//! Menu and toolbar tooltips resolved from engine [`CommandSpec`](curvebook_engine::cmd::CommandSpec) and front-end [`UiCommandSpec`](crate::menus::ui_commands::UiCommandSpec).

use std::borrow::Cow;

use curvebook_engine::cmd;

use crate::UiApp;
use crate::i18n;
use crate::menus::ui_commands::{ActionRank, UI_COMMANDS};

/// Rich menu/toolbar hover tooltip metadata surfacing `summary`, `beginner`, status, and effects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandTooltip {
    pub command_id: &'static str,
    pub label: &'static str,
    pub localized_label: Cow<'static, str>,
    pub shortcut: String,
    pub summary: &'static str,
    pub beginner: &'static str,
    pub menu_path: &'static str,
    pub enabled: bool,
    pub read_only: bool,
    pub destructive: bool,
    pub needs_consent: bool,
}

impl CommandTooltip {
    /// Format multi-line hover tooltip copy surfacing localized label, shortcut, `summary`, and `beginner`.
    #[must_use]
    pub fn format_tooltip(&self) -> String {
        let disp_shortcut = super::shortcuts::format_shortcut_for_platform(&self.shortcut);
        let mut header =
            if disp_shortcut.is_empty() { self.localized_label.clone().into_owned() } else { format!("{} ({disp_shortcut})", self.localized_label) };
        if !self.enabled {
            header.push_str(" [unavailable]");
        }
        format!("{header}\n{}\nTip: {}", self.summary, self.beginner)
    }

    /// Format compact single-line status/banner tooltip surfacing `summary` and `beginner`.
    #[must_use]
    pub fn format_inline_tooltip(&self) -> String {
        let mut prefix = self.localized_label.clone().into_owned();
        if !self.enabled {
            prefix.push_str(" [unavailable]");
        }
        format!("{prefix}: {} | Tip: {}", self.summary, self.beginner)
    }
}

/// Declarative desktop toolbar button wired to an i18n label key, command ID, and default [`ActionRank`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct ToolbarButtonSpec {
    pub id: &'static str,
    pub label_key: &'static str,
    pub command_id: &'static str,
    pub rank: ActionRank,
}

/// Primary desktop toolbar actions exposing rich `summary` + `beginner` tooltips.
pub const TOOLBAR_BUTTONS: &[ToolbarButtonSpec] = &[
    ToolbarButtonSpec { id: "toolbar.new", label_key: "menu.file.new_project", command_id: "file.new", rank: ActionRank::Secondary },
    ToolbarButtonSpec { id: "toolbar.open", label_key: "menu.file.open", command_id: "project.open", rank: ActionRank::Secondary },
    ToolbarButtonSpec { id: "toolbar.save", label_key: "menu.file.save", command_id: "project.save", rank: ActionRank::Secondary },
    ToolbarButtonSpec { id: "toolbar.undo", label_key: "menu.edit.undo", command_id: "edit.undo", rank: ActionRank::Overflow },
    ToolbarButtonSpec { id: "toolbar.redo", label_key: "menu.edit.redo", command_id: "edit.redo", rank: ActionRank::Overflow },
    ToolbarButtonSpec { id: "toolbar.analyze", label_key: "btn.analyze", command_id: "ui.analyze.open", rank: ActionRank::Primary },
    ToolbarButtonSpec { id: "toolbar.format", label_key: "toolbar.format", command_id: "ui.inspector.open", rank: ActionRank::Secondary },
    ToolbarButtonSpec { id: "toolbar.palette", label_key: "menu.view.command_palette", command_id: "ui.palette.open", rank: ActionRank::Secondary },
    ToolbarButtonSpec {
        id: "toolbar.export_figure",
        label_key: "cmd.ui.export.figure.open",
        command_id: "ui.export.figure.open",
        rank: ActionRank::Primary,
    },
];

/// Resolve the default [`ActionRank`] for any UI (`UI_COMMANDS`) or engine (`cmd::registry()`) command ID.
#[must_use]
pub fn default_command_action_rank(command_id: &str) -> ActionRank {
    if let Some(ui_spec) = UI_COMMANDS.iter().find(|s| s.id == command_id) {
        return ui_spec.rank;
    }
    match command_id {
        "analysis.run" | "fit.run" | "stats.run" | "transform.run" => ActionRank::Primary,
        "sheet.createData" | "graph.create" | "layout.create" | "info.setConstant" | "project.open" | "project.save" | "export.svg"
        | "export.pdf" | "export.png" => ActionRank::Secondary,
        _ => ActionRank::Overflow,
    }
}

/// Map a compact top-bar button caption rendered by the compositor to its underlying command ID.
#[must_use]
pub fn toolbar_caption_command_id(caption: &str) -> Option<&'static str> {
    match caption {
        "Analyze" => Some("ui.analyze.open"),
        "Format" => Some("ui.inspector.open"),
        "Commands" | "Cmd+K" => Some("ui.palette.open"),
        _ => None,
    }
}

/// Return an actionable disabled reason if `ds` cannot currently be sorted via `table.sortRows`.
#[must_use]
pub(crate) fn sort_rows_disabled_reason_for_sheet(ds: &curvebook_doc::DataSheet) -> Option<&'static str> {
    if ds.frozen {
        return Some("Data sheet is frozen (read-only).");
    }
    let row_count = ds.archetype.row_count();
    if row_count < 2 {
        return Some("At least 2 rows are required to sort.");
    }
    if ds.linked_regions.iter().any(|r| {
        let r_lo = r.target_range.start.row.min(r.target_range.end.row);
        r_lo < row_count
    }) {
        return Some("Cannot sort rows overlapping a linked data region.");
    }
    None
}

/// Return an actionable disabled reason if the active sheet cannot currently be sorted via `table.sortRows`.
#[must_use]
pub(crate) fn sort_rows_disabled_reason(doc: &curvebook_doc::ProjectDocument) -> Option<&'static str> {
    let Some(active_id) = doc.active_sheet_id.as_ref() else {
        return Some("Select a Data table first");
    };
    let Some(ds) = doc.data_sheet(active_id) else {
        return Some("Select a Data table first");
    };
    sort_rows_disabled_reason_for_sheet(ds)
}

/// Whether `sheet.addFloatingNote` is enabled on the current document (any active sheet except a frozen `DataSheet`).
#[must_use]
pub(crate) fn can_add_floating_note(doc: &curvebook_doc::ProjectDocument) -> bool {
    let Some(active_id) = doc.active_sheet_id.as_ref() else {
        return false;
    };
    if doc.sheet_section(active_id).is_none() {
        return false;
    }
    !doc.data_sheet(active_id).is_some_and(|ds| ds.frozen)
}

/// Whether `command_id` targets the active sheet on the main stage and must be disabled while
/// Welcome Hub, Launcher, or Portfolio Gallery hides the stage.
#[must_use]
pub(crate) fn command_requires_visible_stage(command_id: &str) -> bool {
    matches!(
        command_id,
        "edit.undo"
            | "edit.redo"
            | "edit.cut"
            | "edit.copy"
            | "edit.paste"
            | "edit.pasteGraphStyle"
            | "edit.pasteResultTable"
            | "edit.pasteImage"
            | "ui.clipboard.copyForSlides"
            | "table.paste"
            | "table.pasteTranspose"
            | "table.pasteLink"
            | "table.setCell"
            | "table.setCells"
            | "table.setXCells"
            | "table.clearCells"
            | "table.excludeCells"
            | "table.excludeCellsWithReason"
            | "table.duplicateColumn"
            | "table.insertRows"
            | "table.insertColumn"
            | "table.deleteRows"
            | "table.deleteColumns"
            | "table.fillSeries"
            | "table.sortRows"
            | "table.reverseRows"
            | "table.setDisplayDecimals"
            | "table.convertArchetype"
            | "table.setSubcolumnMode"
            | "table.randomSampleRows"
            | "table.setVariableRole"
            | "table.recodeLevels"
            | "table.setCategoricalOrder"
            | "table.setCalculatedVariable"
            | "table.unlinkCalculatedVariable"
            | "transform.run"
            | "sheet.delete"
            | "sheet.freeze"
            | "sheet.unfreeze"
            | "sheet.duplicate"
            | "sheet.duplicateFamily"
            | "sheet.addFloatingNote"
            | "graph.updateFigureStyle"
            | "graph.restoreAdvisories"
            | "graph.dismissAdvisory"
            | "graph.setDirectLabelOffset"
            | "graph.linkAxes"
            | "graph.unlinkAxes"
            | "graph.applyStyle"
            | "graph.applyCanvasPreset"
            | "graph.addAnnotation"
            | "graph.insertImage"
            | "layout.alignOrigins"
            | "layout.removePanel"
            | "layout.reorderPanel"
            | "layout.distribute"
            | "layout.equalizeScaling"
            | "layout.applyCanvasPreset"
            | "layout.addPanel"
            | "layout.insertImage"
            | "ui.table.clear"
            | "ui.table.deleteRows"
            | "ui.table.deleteColumns"
            | "ui.table.reverseRows"
            | "ui.table.sortRowsAsc"
            | "ui.table.sortRowsDesc"
            | "ui.table.sortByRowTitles"
            | "ui.grid.excludeWithReason"
            | "ui.table.insertColumnOrRows.open"
            | "ui.table.fillSeries.open"
            | "ui.table.decimalFormat.open"
            | "ui.table.convertArchetype.open"
            | "ui.table.randomSampleRows"
            | "ui.table.recodeLevels.open"
            | "ui.table.openFormulaBar"
            | "ui.sheet.rename.open"
            | "ui.canvas.applyPreset"
            | "ui.graph.updateFigureStyle"
            | "ui.graph.compactLetterDisplay"
            | "ui.layout.distribute"
            | "ui.layout.bringToFront"
            | "ui.layout.bringForward"
            | "ui.layout.sendBackward"
            | "ui.layout.sendToBack"
            | "ui.result.appendClusterColumn"
            | "ui.info.removeConstant"
            | "ui.analyze.quick"
            | "ui.select.all"
            | "ui.select.row"
            | "ui.select.column"
            | "ui.select.xColumn"
            | "ui.select.excludedCells"
            | "ui.links.unlinkRegion"
    )
}

/// Enablement for host-routed clipboard actions (`edit.cut`, `edit.copy`, `edit.paste`), shared
/// across the menu bar and top-chrome toolbar/dropdowns.
#[must_use]
pub(crate) fn host_clipboard_command_enabled(app: &UiApp, command_id: &str, stage_visible: bool) -> Option<bool> {
    let doc = app.document();
    let has_sheet = doc.total_sheet_count() > 0;
    let active_figure_editable =
        doc.active_sheet_id.as_ref().is_some_and(|id| (doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()) && !doc.is_sheet_frozen(id));
    let active_data_editable = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| !ds.frozen);
    match command_id {
        "edit.cut" => Some(stage_visible && active_data_editable),
        "edit.copy" => Some(stage_visible && has_sheet),
        "edit.paste" => Some(stage_visible && (active_data_editable || active_figure_editable)),
        _ => None,
    }
}

pub(crate) fn engine_command_ui_enabled(doc: &curvebook_doc::ProjectDocument, command_id: &str) -> bool {
    match command_id {
        "table.paste"
        | "table.pasteTranspose"
        | "table.pasteLink"
        | "table.insertRows"
        | "table.insertColumn"
        | "table.setCell"
        | "table.setCells"
        | "table.setXCells"
        | "table.clearCells"
        | "table.excludeCells"
        | "table.excludeCellsWithReason"
        | "table.duplicateColumn"
        | "table.fillSeries"
        | "table.convertArchetype"
        | "table.setSubcolumnMode" => doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| !ds.frozen),
        "table.randomSampleRows" => doc.active_sheet_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some()),
        "graph.restoreAdvisories"
        | "graph.dismissAdvisory"
        | "graph.setDirectLabelOffset"
        | "graph.linkAxes"
        | "graph.unlinkAxes"
        | "graph.applyStyle"
        | "graph.applyCanvasPreset"
        | "graph.addAnnotation"
        | "graph.insertImage" => doc.active_sheet_id.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some() && !doc.is_sheet_frozen(id)),
        "graph.updateFigureStyle" => doc
            .active_sheet_id
            .as_ref()
            .is_some_and(|id| (doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()) && !doc.is_sheet_frozen(id)),
        "layout.alignOrigins"
        | "layout.removePanel"
        | "layout.reorderPanel"
        | "layout.distribute"
        | "layout.equalizeScaling"
        | "layout.applyCanvasPreset"
        | "layout.addPanel"
        | "layout.insertImage" => doc.active_sheet_id.as_ref().is_some_and(|id| doc.layout_sheet(id).is_some() && !doc.is_sheet_frozen(id)),
        "table.setDisplayDecimals" => doc
            .active_sheet_id
            .as_ref()
            .and_then(|id| doc.data_sheet(id))
            .is_some_and(|ds| !ds.frozen && !matches!(ds.archetype, curvebook_doc::TableArchetype::Nested(_))),
        "table.setVariableRole"
        | "table.recodeLevels"
        | "table.setCategoricalOrder"
        | "table.setCalculatedVariable"
        | "table.unlinkCalculatedVariable" => doc
            .active_sheet_id
            .as_ref()
            .and_then(|id| doc.data_sheet(id))
            .is_some_and(|ds| !ds.frozen && matches!(ds.archetype, curvebook_doc::TableArchetype::MultipleVariables(_))),
        "edit.pasteResultTable" => {
            !doc.result_sheets.is_empty()
                && doc
                    .active_sheet_id
                    .as_ref()
                    .is_some_and(|id| (doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()) && !doc.is_sheet_frozen(id))
        }
        "edit.pasteImage" => doc
            .active_sheet_id
            .as_ref()
            .is_some_and(|id| (doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()) && !doc.is_sheet_frozen(id)),
        "table.deleteRows" => {
            doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| !ds.frozen && ds.archetype.row_count() >= 1)
        }
        "table.deleteColumns" => {
            doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| !ds.frozen && ds.archetype.column_count() >= 2)
        }
        "sheet.freeze" => doc
            .active_sheet_id
            .as_ref()
            .is_some_and(|id| doc.data_sheet(id).is_some_and(|ds| !ds.frozen) || doc.result_sheet(id).is_some_and(|rs| !rs.frozen)),
        "sheet.unfreeze" => doc.active_sheet_id.as_ref().is_some_and(|id| doc.is_sheet_frozen(id)),
        "sheet.setColorTag" => doc.active_sheet_id.as_ref().is_some_and(|id| doc.sheet_section(id).is_some()),
        "table.sortRows" | "table.reverseRows" => {
            doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| sort_rows_disabled_reason_for_sheet(ds).is_none())
        }
        "sheet.addFloatingNote" => can_add_floating_note(doc),
        "sheet.delete" => doc.active_sheet_id.as_ref().is_some_and(|id| doc.sheet_section(id).is_some() && !doc.is_sheet_frozen(id)),
        _ => true,
    }
}

/// Look up rich tooltip metadata for `command_id` against the current `app` session, shortcuts, and locale.
#[must_use]
pub fn command_tooltip(app: &UiApp, command_id: &str) -> Option<CommandTooltip> {
    let stage_visible = !crate::control_io::host_routing::is_stage_hidden_by_overlay(app);
    if let Some(spec) = cmd::registry().get(command_id) {
        let shortcut = app.shortcuts.active_combo(spec.id).unwrap_or(spec.shortcut).to_owned();
        let has_pending_edit = app.egui_views.has_pending_edit(app.document());
        let stage_ok = stage_visible || !command_requires_visible_stage(spec.id);
        let enabled = stage_ok
            && match spec.id {
                "edit.undo" => (app.session().undo_depth() > 0 || has_pending_edit) && engine_command_ui_enabled(app.document(), spec.id),
                "edit.redo" => !has_pending_edit && app.session().redo_depth() > 0 && engine_command_ui_enabled(app.document(), spec.id),
                _ => (spec.enabled)(&app.session) && engine_command_ui_enabled(app.document(), spec.id),
            };
        return Some(CommandTooltip {
            command_id: spec.id,
            label: spec.label,
            localized_label: Cow::Borrowed(i18n::command_label(&app.locale, spec.id, spec.label)),
            shortcut,
            summary: spec.summary,
            beginner: spec.beginner,
            menu_path: spec.menu_path,
            enabled,
            read_only: spec.effects.read_only_hint(),
            destructive: spec.effects.destructive_hint(),
            needs_consent: spec.effects.needs_consent(),
        });
    }
    UI_COMMANDS.iter().find(|spec| spec.id == command_id).map(|spec| {
        let shortcut = app
            .shortcuts
            .active_combo(spec.id)
            .filter(|s| !s.is_empty())
            .or_else(|| match spec.id {
                "ui.select.row" => app.shortcuts.active_combo("table.selectRow"),
                "ui.select.column" => app.shortcuts.active_combo("table.selectCol"),
                _ => None,
            })
            .unwrap_or(spec.shortcut)
            .to_owned();
        let (_bucket, menu_path) = ui_command_menu_info(spec.id);
        CommandTooltip {
            command_id: spec.id,
            label: spec.label,
            localized_label: Cow::Borrowed(i18n::command_label(&app.locale, spec.id, spec.label)),
            shortcut,
            summary: spec.summary,
            beginner: spec.beginner,
            menu_path,
            enabled: ui_command_enabled(app, spec.id),
            read_only: crate::control_io::host_routing::is_read_only_ui_command(spec.id),
            destructive: false,
            needs_consent: false,
        }
    })
}

pub(crate) fn ui_command_menu_info(id: &str) -> (&'static str, &'static str) {
    match id {
        "app.about" => ("menu.help", "Help/About"),
        "app.cite" => ("menu.help", "Help/Cite CurveBook"),
        "app.manual" => ("menu.help", "Help/User Manual"),
        "app.feedback" => ("menu.help", "Help/Send Feedback"),
        "app.preferences" => ("menu.edit", "Edit/Settings"),
        "app.quit" => ("menu.file", "File/Quit"),
        "file.open" => ("menu.file", "File/Open"),
        "file.save_as" => ("menu.file", "File/Save As"),
        "file.open_unpacked_dir" => ("menu.file", "File/Open Unpacked Folder"),
        "help.copy_troubleshooting_info" => ("menu.help", "Help/Copy Troubleshooting Info"),
        "ui.navigator.toggle" => ("menu.view", "View/Project Navigator"),
        "ui.inspector.toggle" => ("menu.view", "View/Inspector"),
        "ui.inspector.open" => ("menu.change", "Change/Format Graph"),
        "ui.inspector.openAxes" => ("menu.change", "Change/Format Axes"),
        "ui.family.toggle" => ("menu.family", "Linked Sheets/Show Linked Sheets"),
        "ui.family.selectInNavigator" => ("menu.family", "Linked Sheets/Select Linked Sheets in Navigator"),
        "ui.family.goToSource" => ("menu.family", "Linked Sheets/Go to Source Data"),
        "ui.family.goToDownstream" => ("menu.family", "Linked Sheets/Go to Downstream"),
        "ui.palette.open" => ("menu.view", "View/Command Palette"),
        "ui.sheet.find" => ("menu.edit", "Edit/Find in Sheet"),
        "ui.zoom.in" => ("menu.view", "View/Zoom/Zoom In"),
        "ui.zoom.out" => ("menu.view", "View/Zoom/Zoom Out"),
        "ui.zoom.fitSheet" => ("menu.view", "View/Zoom/Zoom to Fit"),
        "view.zoomActualSize" => ("menu.view", "View/Zoom/Actual Print Size"),
        "ui.gallery.toggle" => ("menu.view", "View/Gallery"),
        "ui.rulers.toggle" => ("menu.view", "View/Canvas Rulers"),
        "ui.pane.cycle" => ("menu.window", "Window/Cycle Pane"),
        "ui.shortcut.set" => ("menu.edit", "Edit/Settings/Keyboard Shortcuts"),
        "ui.shortcut.reset" => ("menu.edit", "Edit/Settings/Reset Shortcuts"),
        "ui.locale.set" => ("menu.view", "View/Language"),
        "ui.theme.set" => ("menu.view", "View/Theme"),
        "ui.previewFilter.set" => ("menu.view", "View/Color Vision Preview"),
        "ui.workspace.preset" => ("menu.window", "Window/Workspace Presets"),
        "ui.workspace.reset" => ("menu.window", "Window/Reset Workspace"),
        "ui.split.toggle" => ("menu.window", "Window/Split Comparison"),
        "ui.screenshot" => ("menu.view", "View/Capture Screenshot"),
        "ui.event.dispatch" => ("menu.view", "Tools/Dispatch UI Event"),
        "ui.powerWizard.open" => ("menu.analyze", "Analyze/Power and Sample Size"),
        "ui.analyze.open" => ("menu.analyze", "Analyze/Analyze"),
        "ui.editParams.open" => ("menu.analyze", "Analyze/Change Analysis Parameters"),
        "ui.result.copyMethodsReport" => ("menu.analyze", "Analyze/Copy Methods Report"),
        "ui.result.applyRemediation" => ("menu.analyze", "Analyze/Diagnostic Remediation (Disabled)"),
        "ui.result.copyAiBundle" => ("menu.analyze", "Analyze/Copy for AI"),
        "ui.result.inspectDiagnostics" => ("menu.analyze", "Analyze/Inspect Diagnostics"),
        "ui.result.appendClusterColumn" => ("menu.analyze", "Analyze/Append Cluster Column"),
        "ui.formatPoints.open" => ("menu.change", "Change/Format Selected Points"),
        "ui.graph.insertModelEquation" => ("menu.insert", "Insert/Insert Object/Insert Fitted Model Equation"),
        "ui.graph.bubblePlot.open" => ("menu.change", "Change/Bubble Plot Channels"),
        "ui.graph.pairwise.open" => ("menu.insert", "Insert/Pairwise Comparisons"),
        "ui.applyStyleFrom.open" => ("menu.change", "Change/Apply Style From"),
        "edit.copyGraphStyle" => ("menu.edit", "Edit/Copy Graph Style"),
        "edit.pasteGraphStyle" => ("menu.edit", "Edit/Paste Graph Style"),
        "ui.graph.updateFigureStyle" => ("menu.change", "Change/Update to Current Figure Style"),
        "ui.layout.composer.open" => ("menu.arrange", "Arrange/Page Layout Composer"),
        "ui.changeGraphType.open" => ("menu.change", "Change/Change Graph Type"),
        "ui.canvas.applyPreset" => ("menu.change", "Change/Canvas Preset"),
        "ui.canvas.preflight" => ("menu.file", "File/Export/Check Before Export"),
        "ui.brush.point" => ("menu.change", "Change/Brush Point"),
        "ui.project.openExample" => ("menu.file", "File/Open Example"),
        "ui.print.open" => ("menu.file", "File/Print"),
        "ui.export.figure.open" => ("menu.file", "File/Export/Figure"),
        "ui.export.pptx.open" => ("menu.file", "File/Export/PowerPoint (.pptx)"),
        "ui.export.docx.open" => ("menu.file", "File/Export/Word (.docx)"),
        "ui.export.tableCsv.open" => ("menu.file", "File/Export/Data Table (CSV)"),
        "ui.export.resultsCsv.open" => ("menu.file", "File/Export/Results (CSV)"),
        "ui.export.allTablesCsv.open" => ("menu.file", "File/Export/All Data Tables (CSV)"),
        "ui.export.allTablesCsv" => ("menu.file", "File/Export/All Data Tables (CSV)"),
        "ui.export.pzfx.open" => ("menu.file", "File/Export/.pzfx file"),
        "ui.export.archive.open" => ("menu.file", "File/Export/.prism file"),
        "ui.import.data.open" => ("menu.file", "File/Import/Import Data"),
        "ui.import.warnings.open" => ("menu.file", "File/Import/Import Warnings"),
        "ui.import.reshape.open" => ("menu.file", "File/Import/Plate Map Editor"),
        "ui.clonePipeline.open" => ("menu.insert", "Insert/Clone Analysis Pipeline"),
        "ui.applyPipeline.open" => ("menu.analyze", "Analyze/Apply Pipeline From"),
        "ui.table.convertArchetype.open" => ("menu.change", "Change/Convert Table Format"),
        "ui.table.randomizeGroups" => ("menu.change", "Change/Randomize Groups"),
        "ui.table.randomSampleRows" => ("menu.change", "Change/Sample Rows"),
        "ui.table.sortRowsAsc" => ("menu.edit", "Edit/Sort Rows/Sort Rows Ascending"),
        "ui.table.sortRowsDesc" => ("menu.edit", "Edit/Sort Rows/Sort Rows Descending"),
        "ui.table.sortByRowTitles" => ("menu.edit", "Edit/Sort Rows/Sort by Row Titles"),
        "ui.table.reverseRows" => ("menu.edit", "Edit/Sort Rows/Reverse Row Order"),
        "ui.table.deleteRows" => ("menu.edit", "Edit/Delete Rows"),
        "ui.table.deleteColumns" => ("menu.edit", "Edit/Delete Column(s)"),
        "ui.table.simulateDistributions" => ("menu.insert", "Insert/Simulate Distributions"),
        "ui.table.openFormulaBar" => ("menu.insert", "Insert/Calculated Variable"),
        "ui.grid.excludeWithReason" => ("menu.edit", "Edit/Exclusions/Exclude with Reason"),
        "ui.view.rowTitles.toggle" => ("menu.view", "View/Row Titles"),
        "ui.gridOverlay.toggle" => ("menu.view", "View/Canvas Grid"),
        "ui.graph.create.open" => ("menu.insert", "Insert/New Graph"),
        "ui.layout.equalizeScaling.open" => ("menu.arrange", "Arrange/Equalize Scaling"),
        "ui.layout.distribute" => ("menu.arrange", "Arrange/Equalize Gaps"),
        "ui.embeddedTable.format.open" => ("menu.change", "Change/Format Embedded Table"),
        "ui.image.format.open" => ("menu.change", "Change/Format Image"),
        "ui.clipboard.copyForSlides" => ("menu.edit", "Edit/Copy for Slides & Documents"),
        "ui.table.clear" => ("menu.edit", "Edit/Clear"),
        "ui.select.all" => ("menu.edit", "Edit/Select/Select All"),
        "ui.select.row" => ("menu.edit", "Edit/Select/Select Row"),
        "ui.select.column" => ("menu.edit", "Edit/Select/Select Column"),
        "ui.select.xColumn" => ("menu.edit", "Edit/Select/Select X Column"),
        "ui.select.excludedCells" => ("menu.edit", "Edit/Select/Select Excluded Cells"),
        "ui.links.refreshExternal" => ("menu.edit", "Edit/Linked Data/Refresh External Links"),
        "ui.links.authorizeExternal" => ("menu.edit", "Edit/Linked Data/Authorize External Links"),
        "ui.links.relinkExternal" => ("menu.edit", "Edit/Linked Data/Relink External Source"),
        "ui.links.unlinkRegion" => ("menu.edit", "Edit/Linked Data/Unlink Region"),
        "ui.sheet.rename.open" => ("menu.edit", "Edit/Rename Sheet"),
        "ui.sheet.reorder.open" => ("menu.family", "Linked Sheets/Reorder Sheets"),
        "ui.table.insertColumnOrRows.open" => ("menu.insert", "Insert/Insert Column or Rows"),
        "ui.table.fillSeries.open" => ("menu.insert", "Insert/Data Table/Fill Series"),
        "ui.graph.linkConstant.open" => ("menu.insert", "Insert/Insert Object/Link Constant"),
        "ui.graph.compactLetterDisplay" => ("menu.insert", "Insert/Compact Letter Display"),
        "ui.table.decimalFormat.open" => ("menu.change", "Change/Decimal Format"),
        "ui.table.recodeLevels.open" => ("menu.change", "Change/Recode Levels"),
        "ui.info.create" => ("menu.insert", "Insert/New Info Sheet"),
        "ui.info.removeConstant" => ("menu.change", "Change/Remove Constant"),
        "ui.graph.goToSourceData" => ("menu.change", "Change/Go to Source Data"),
        "ui.layout.bringToFront" => ("menu.arrange", "Arrange/Order/Bring to Front"),
        "ui.layout.bringForward" => ("menu.arrange", "Arrange/Order/Bring Forward"),
        "ui.layout.sendBackward" => ("menu.arrange", "Arrange/Order/Send Backward"),
        "ui.layout.sendToBack" => ("menu.arrange", "Arrange/Order/Send to Back"),
        "ui.analyze.quick" => ("menu.analyze", "Analyze/Quick Analysis"),
        "ui.text.setFont"
        | "ui.text.setSize"
        | "ui.text.larger"
        | "ui.text.smaller"
        | "ui.text.toggleBold"
        | "ui.text.toggleItalic"
        | "ui.text.toggleUnderline"
        | "ui.text.setColor"
        | "ui.text.setAlign" => ("menu.change", "Change/Format Text"),
        _ => ("menu.view", "UI"),
    }
}

pub(crate) fn ui_command_enabled_for_doc(doc: &curvebook_doc::ProjectDocument, id: &str) -> bool {
    match id {
        "ui.analyze.open" => {
            let active_analyzable = doc.active_sheet_id.as_ref().is_some_and(|sid| {
                doc.data_sheet(sid).is_some()
                    || doc
                        .result_sheet(sid)
                        .is_some_and(|rs| rs.analyzable_data.is_some() || rs.tabs.iter().any(|t| !t.column_headers.is_empty() && !t.rows.is_empty()))
            });
            active_analyzable || !doc.data_sheets.is_empty()
        }
        "ui.formatPoints.open" => {
            if doc.graph_sheets.is_empty() {
                false
            } else if let Some(ds) = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)) {
                doc.graph_sheets.iter().any(|g| g.spec.primary_source_sheet_id == ds.id || g.spec.series.iter().any(|s| s.source_sheet_id == ds.id))
            } else {
                true
            }
        }
        "ui.changeGraphType.open"
        | "ui.inspector.open"
        | "ui.inspector.openAxes"
        | "ui.graph.insertModelEquation"
        | "ui.graph.bubblePlot.open"
        | "ui.graph.pairwise.open"
        | "ui.applyStyleFrom.open"
        | "edit.copyGraphStyle" => !doc.graph_sheets.is_empty(),
        "edit.pasteGraphStyle" => doc.active_sheet_id.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some() && !doc.is_sheet_frozen(id)),
        "ui.graph.updateFigureStyle" | "ui.canvas.applyPreset" => doc
            .active_sheet_id
            .as_ref()
            .is_some_and(|id| (doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()) && !doc.is_sheet_frozen(id)),
        "ui.applyPipeline.open" => !doc.data_sheets.is_empty(),
        "ui.graph.goToSourceData" => !doc.graph_sheets.is_empty() && (!doc.data_sheets.is_empty() || !doc.result_sheets.is_empty()),
        "ui.graph.compactLetterDisplay" => doc.active_sheet_id.as_ref().and_then(|id| doc.graph_sheet(id)).is_some_and(|g| {
            !doc.is_sheet_frozen(&g.id)
                && matches!(
                    g.spec.kind,
                    curvebook_doc::GraphKind::Column | curvebook_doc::GraphKind::Grouped | curvebook_doc::GraphKind::MultipleVariables
                )
        }),
        "ui.graph.linkConstant.open" => !doc.graph_sheets.is_empty() || !doc.layout_sheets.is_empty(),
        "ui.family.selectInNavigator" => doc.total_sheet_count() > 0,
        "ui.family.goToSource" => {
            doc.active_sheet_id.as_ref().is_some_and(|id| crate::control_io::ui_commands::resolve_source_sheet_for(doc, id).is_some())
        }
        "ui.family.goToDownstream" => {
            doc.active_sheet_id.as_ref().is_some_and(|id| !crate::control_io::ui_commands::collect_downstream_sheets_in_nav_order(doc, id).is_empty())
        }
        "ui.editParams.open" => {
            let target_rs = doc.active_sheet_id.as_ref().and_then(|id| doc.result_sheet(id)).or_else(|| doc.result_sheets.first());
            target_rs.is_some_and(|rs| !rs.frozen && !rs.is_imported())
        }
        "ui.result.copyMethodsReport"
        | "ui.result.applyRemediation"
        | "ui.result.copyAiBundle"
        | "ui.result.inspectDiagnostics"
        | "ui.export.resultsCsv.open" => !doc.result_sheets.is_empty(),
        "ui.result.appendClusterColumn" => doc.active_sheet_id.as_ref().and_then(|id| doc.result_sheet(id)).is_some_and(|rs| {
            matches!(rs.analysis.kind, curvebook_doc::AnalysisKind::Multivariate(curvebook_doc::MultivariateSpec::Clustering { .. }))
                && rs.analysis.source_sheet_id.as_ref().is_none_or(|src| !doc.is_sheet_frozen(src))
        }),
        "ui.links.refreshExternal" | "ui.links.authorizeExternal" | "ui.links.relinkExternal" => {
            doc.data_sheets.iter().any(|ds| ds.linked_regions.iter().any(|r| r.spec.source.is_external()))
        }
        "ui.links.unlinkRegion" => {
            doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| !ds.frozen && !ds.linked_regions.is_empty())
        }
        "ui.table.openFormulaBar" | "ui.table.recodeLevels.open" => doc
            .active_sheet_id
            .as_ref()
            .and_then(|id| doc.data_sheet(id))
            .is_some_and(|ds| !ds.frozen && matches!(ds.archetype, curvebook_doc::TableArchetype::MultipleVariables(_))),
        "ui.table.sortRowsAsc" | "ui.table.sortRowsDesc" | "ui.table.sortByRowTitles" | "ui.table.reverseRows" => {
            doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| sort_rows_disabled_reason_for_sheet(ds).is_none())
        }
        "ui.table.deleteRows" => {
            doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| !ds.frozen && ds.archetype.row_count() >= 1)
        }
        "ui.table.deleteColumns" => {
            doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| !ds.frozen && ds.archetype.column_count() >= 2)
        }
        "ui.table.convertArchetype.open" => doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| !ds.frozen),
        "ui.table.randomSampleRows" => doc.active_sheet_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some()),
        "ui.graph.create.open"
        | "ui.brush.point"
        | "ui.view.rowTitles.toggle"
        | "ui.export.tableCsv.open"
        | "ui.export.allTablesCsv.open"
        | "ui.export.allTablesCsv" => !doc.data_sheets.is_empty(),
        "ui.sheet.find" => !doc.data_sheets.is_empty() || !doc.result_sheets.is_empty(),
        "ui.zoom.in" | "ui.zoom.out" | "ui.zoom.fitSheet" | "view.zoomActualSize" => doc.total_sheet_count() > 0,
        "ui.layout.composer.open" | "ui.layout.equalizeScaling.open" => !doc.layout_sheets.is_empty(),
        "ui.layout.distribute" => doc.active_sheet_id.as_ref().is_some_and(|id| doc.layout_sheet(id).is_some() && !doc.is_sheet_frozen(id)),
        "ui.layout.bringToFront" | "ui.layout.bringForward" | "ui.layout.sendBackward" | "ui.layout.sendToBack" => {
            doc.active_sheet_id.as_ref().and_then(|id| doc.layout_sheet(id)).is_some_and(|ls| ls.spec.items.len() >= 2)
        }
        "ui.table.clear" | "ui.grid.excludeWithReason" | "ui.table.insertColumnOrRows.open" | "ui.table.fillSeries.open" => {
            doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| !ds.frozen)
        }
        "ui.select.all" | "ui.select.row" | "ui.select.column" => doc
            .active_sheet_id
            .as_ref()
            .and_then(|id| doc.data_sheet(id))
            .is_some_and(|ds| ds.archetype.row_count() > 0 && ds.archetype.column_count() > 0),
        "ui.select.xColumn" => doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| {
            matches!(ds.archetype, curvebook_doc::TableArchetype::Xy(_) | curvebook_doc::TableArchetype::Survival(_)) && ds.archetype.row_count() > 0
        }),
        "ui.select.excludedCells" => {
            doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| ds.archetype.excluded_cell_count() > 0)
        }
        "ui.table.decimalFormat.open" => doc.active_sheet_id.as_ref().is_some_and(|id| {
            doc.data_sheet(id).is_some_and(|ds| !ds.frozen && !matches!(ds.archetype, curvebook_doc::TableArchetype::Nested(_)))
                || doc.result_sheet(id).is_some_and(|rs| !rs.is_imported())
        }),
        "ui.sheet.rename.open" => doc.active_sheet_id.is_some(),
        "ui.sheet.reorder.open" => {
            doc.data_sheets.len() >= 2
                || doc.info_sheets.len() >= 2
                || doc.result_sheets.len() >= 2
                || doc.graph_sheets.len() >= 2
                || doc.layout_sheets.len() >= 2
        }
        "ui.info.create" => true,
        "ui.info.removeConstant" => doc.active_sheet_id.as_ref().and_then(|id| doc.info_sheet(id)).is_some_and(|info| !info.constants.is_empty()),
        "ui.analyze.quick" => doc.active_sheet_id.as_ref().is_some_and(|id| doc.data_sheet(id).is_some()),
        "ui.text.setFont"
        | "ui.text.setSize"
        | "ui.text.larger"
        | "ui.text.smaller"
        | "ui.text.toggleBold"
        | "ui.text.toggleItalic"
        | "ui.text.toggleUnderline"
        | "ui.text.setColor"
        | "ui.text.setAlign" => {
            doc.graph_sheets.iter().any(|g| g.spec.annotations.iter().any(|a| matches!(a, curvebook_doc::GraphAnnotation::TextBox { .. })))
                || doc.layout_sheets.iter().any(|l| l.spec.items.iter().any(|it| matches!(it, curvebook_doc::LayoutItem::TextCallout { .. })))
        }
        "ui.embeddedTable.format.open" => {
            doc.graph_sheets
                .iter()
                .any(|g| g.spec.annotations.iter().any(|a| matches!(a, curvebook_doc::GraphAnnotation::EmbeddedResultTable { .. })))
                || doc.layout_sheets.iter().any(|l| l.spec.items.iter().any(|it| matches!(it, curvebook_doc::LayoutItem::LiveTable { .. })))
        }
        "ui.image.format.open" => {
            doc.graph_sheets.iter().any(|g| g.spec.annotations.iter().any(|a| matches!(a, curvebook_doc::GraphAnnotation::EmbeddedImage { .. })))
                || doc.layout_sheets.iter().any(|l| l.spec.items.iter().any(|it| matches!(it, curvebook_doc::LayoutItem::EmbeddedImage { .. })))
        }
        "ui.canvas.preflight" | "ui.export.figure.open" | "ui.export.pptx.open" | "ui.clipboard.copyForSlides" => {
            !doc.graph_sheets.is_empty() || !doc.layout_sheets.is_empty()
        }
        "ui.export.docx.open" => !doc.graph_sheets.is_empty() || !doc.layout_sheets.is_empty() || !doc.result_sheets.is_empty(),
        _ => true,
    }
}

/// Return whether a layout panel is selected on a layout sheet with at least two panels so
/// panel z-order commands (`bringToFront` / `bringForward` / `sendBackward` / `sendToBack`)
/// can apply.
#[must_use]
pub(crate) fn layout_panel_reorder_enabled_with_views(
    doc: &curvebook_doc::ProjectDocument,
    split: &crate::dialogs_canvas::SplitWorkspaceState,
    primary_canvas: &crate::egui_shell::canvas_view::CanvasViewEguiState,
    secondary_canvas: &crate::egui_shell::canvas_view::CanvasViewEguiState,
    focused_secondary: bool,
) -> bool {
    let use_secondary = split.enabled && focused_secondary;
    let focused_sheet =
        if use_secondary { split.focused_pane_sheet(doc, true).or_else(|| doc.active_sheet_id.clone()) } else { doc.active_sheet_id.clone() };
    let Some(layout_id) = focused_sheet else {
        return false;
    };
    let Some(ls) = doc.layout_sheet(&layout_id) else {
        return false;
    };
    if ls.spec.items.len() < 2 {
        return false;
    }
    let focused_view = if use_secondary { secondary_canvas } else { primary_canvas };
    focused_view.selection_for_sheet(Some(&layout_id)).0.is_some_and(|idx| idx < ls.spec.items.len())
}

/// Return whether the focused pane is showing an `InfoSheet` with a visibly selected valid
/// constant row so `ui.info.removeConstant` removes only that selected constant (`F26b`).
#[must_use]
pub(crate) fn info_remove_constant_enabled_with_views(
    doc: &curvebook_doc::ProjectDocument,
    split: &crate::dialogs_canvas::SplitWorkspaceState,
    primary_info: &crate::egui_shell::info_view::InfoViewEguiState,
    secondary_info: &crate::egui_shell::info_view::InfoViewEguiState,
    focused_secondary: bool,
) -> bool {
    let use_secondary = split.enabled && focused_secondary;
    let focused_sheet =
        if use_secondary { split.focused_pane_sheet(doc, true).or_else(|| doc.active_sheet_id.clone()) } else { doc.active_sheet_id.clone() };
    let Some(info_id) = focused_sheet else {
        return false;
    };
    let Some(info) = doc.info_sheet(&info_id) else {
        return false;
    };
    let focused_view = if use_secondary { secondary_info } else { primary_info };
    focused_view.selected_row_for_sheet(&info_id).and_then(|r| info.constants.get(r)).is_some()
}

pub(crate) fn ui_command_enabled(app: &UiApp, id: &str) -> bool {
    if crate::control_io::host_routing::is_stage_hidden_by_overlay(app) && command_requires_visible_stage(id) {
        return false;
    }
    match id {
        "edit.pasteGraphStyle" => {
            let doc = app.document();
            app.copied_graph_style.is_some()
                && doc.active_sheet_id.as_ref().is_some_and(|sid| doc.graph_sheet(sid).is_some() && !doc.is_sheet_frozen(sid))
        }
        "ui.editParams.open" => {
            let doc = app.document();
            let target_rs = crate::interaction::resolve_result_sheet_for_shortcut(app, true)
                .and_then(|sid| doc.result_sheet(&sid))
                .or_else(|| doc.result_sheets.first());
            target_rs.is_some_and(|rs| !rs.frozen && !rs.is_imported())
        }
        "ui.text.setFont"
        | "ui.text.setSize"
        | "ui.text.larger"
        | "ui.text.smaller"
        | "ui.text.toggleBold"
        | "ui.text.toggleItalic"
        | "ui.text.toggleUnderline"
        | "ui.text.setColor" => crate::control_io::ui_commands::selected_text_toolbar_state(app).enabled,
        "ui.text.setAlign" => crate::control_io::ui_commands::selected_text_toolbar_state(app).align_enabled,
        "ui.layout.bringToFront" | "ui.layout.bringForward" | "ui.layout.sendBackward" | "ui.layout.sendToBack" => {
            let focused_secondary = app.egui_views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
            layout_panel_reorder_enabled_with_views(
                app.document(),
                &app.split,
                &app.egui_views.canvas_view,
                &app.egui_views.center_stage.secondary_canvas_view,
                focused_secondary,
            )
        }
        "ui.info.removeConstant" => {
            let focused_secondary = app.egui_views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
            info_remove_constant_enabled_with_views(
                app.document(),
                &app.split,
                &app.egui_views.info_view,
                &app.egui_views.center_stage.secondary_info_view,
                focused_secondary,
            )
        }
        _ => ui_command_enabled_for_doc(app.document(), id),
    }
}

fn sort_rows_disabled_reason_tr(doc: &curvebook_doc::ProjectDocument, locale: &str) -> &'static str {
    let Some(active_id) = doc.active_sheet_id.as_ref() else {
        return i18n::tr(locale, "tooltip.disabled.need_data_table");
    };
    let Some(ds) = doc.data_sheet(active_id) else {
        return i18n::tr(locale, "tooltip.disabled.need_data_table");
    };
    if ds.frozen {
        return i18n::tr(locale, "tooltip.disabled.sheet_frozen");
    }
    let row_count = ds.archetype.row_count();
    if row_count < 2 {
        return i18n::tr(locale, "tooltip.disabled.need_two_rows");
    }
    if ds.linked_regions.iter().any(|r| {
        let r_lo = r.target_range.start.row.min(r.target_range.end.row);
        r_lo < row_count
    }) {
        return i18n::tr(locale, "tooltip.disabled.sort_linked_region");
    }
    i18n::tr(locale, "tooltip.disabled.need_two_rows")
}

/// Resolve an actionable localized unlock explanation when `command_id` is currently disabled.
pub(crate) fn command_disabled_reason_for_app(app: &UiApp, command_id: &str) -> &'static str {
    let doc = app.document();
    let loc = app.locale.as_str();
    match command_id {
        "edit.undo" => i18n::tr(loc, "tooltip.disabled.nothing_undo"),
        "edit.redo" => i18n::tr(loc, "tooltip.disabled.nothing_redo"),
        "ui.editParams.open" => {
            let target_rs = crate::interaction::resolve_result_sheet_for_shortcut(app, true)
                .and_then(|sid| doc.result_sheet(&sid))
                .or_else(|| doc.result_sheets.first());
            match target_rs {
                None => i18n::tr(loc, "tooltip.disabled.need_result"),
                Some(rs) if rs.is_imported() => i18n::tr(loc, "toolbar.result.imported_readonly"),
                Some(rs) if rs.frozen => i18n::tr(loc, "toolbar.result.frozen_readonly"),
                Some(_) => i18n::tr(loc, "tooltip.disabled.select_command_sheet"),
            }
        }
        "analysis.updateParams"
        | "analysis.retargetData"
        | "analysis.exportCsv"
        | "analysis.exportJson"
        | "result.generateReport"
        | "ui.result.copyMethodsReport"
        | "ui.result.applyRemediation"
        | "ui.result.copyAiBundle"
        | "ui.result.inspectDiagnostics"
        | "ui.export.resultsCsv.open" => {
            if doc.result_sheets.is_empty() {
                i18n::tr(loc, "tooltip.disabled.need_result")
            } else {
                i18n::tr(loc, "tooltip.disabled.select_command_sheet")
            }
        }
        "ui.result.appendClusterColumn" => i18n::tr(loc, "tooltip.disabled.need_clustering"),
        "ui.table.openFormulaBar"
        | "ui.table.recodeLevels.open"
        | "table.setVariableRole"
        | "table.recodeLevels"
        | "table.setCategoricalOrder"
        | "table.setCalculatedVariable"
        | "table.unlinkCalculatedVariable" => {
            if doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| ds.frozen) {
                i18n::tr(loc, "tooltip.disabled.sheet_frozen")
            } else {
                i18n::tr(loc, "tooltip.disabled.need_mv")
            }
        }
        "edit.paste" => {
            if doc.active_sheet_id.as_ref().is_some_and(|id| doc.is_sheet_frozen(id)) {
                i18n::tr(loc, "tooltip.disabled.sheet_frozen")
            } else {
                i18n::tr(loc, "tooltip.disabled.need_paste_target")
            }
        }
        "edit.cut"
        | "table.paste"
        | "table.pasteTranspose"
        | "table.pasteLink"
        | "table.insertRows"
        | "table.insertColumn"
        | "table.setDisplayDecimals"
        | "table.setCell"
        | "table.setCells"
        | "table.setXCells"
        | "table.clearCells"
        | "table.excludeCells"
        | "table.excludeCellsWithReason"
        | "table.duplicateColumn"
        | "table.fillSeries"
        | "ui.grid.excludeWithReason"
        | "ui.table.clear"
        | "ui.table.insertColumnOrRows.open"
        | "ui.table.fillSeries.open"
        | "table.convertArchetype"
        | "table.setSubcolumnMode"
        | "ui.table.convertArchetype.open" => {
            if doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| ds.frozen) {
                i18n::tr(loc, "tooltip.disabled.sheet_frozen")
            } else {
                i18n::tr(loc, "tooltip.disabled.need_unfrozen_data")
            }
        }
        "table.randomSampleRows" | "ui.table.randomSampleRows" => i18n::tr(loc, "tooltip.disabled.need_data_table"),
        "ui.info.removeConstant" => "Select a constant row to remove.",
        "table.deleteRows" | "ui.table.deleteRows" => match doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)) {
            Some(ds) if ds.frozen => i18n::tr(loc, "tooltip.disabled.sheet_frozen"),
            Some(_) => i18n::tr(loc, "tooltip.disabled.need_rows"),
            None => i18n::tr(loc, "tooltip.disabled.need_unfrozen_data"),
        },
        "table.deleteColumns" | "ui.table.deleteColumns" => match doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)) {
            Some(ds) if ds.frozen => i18n::tr(loc, "tooltip.disabled.sheet_frozen"),
            Some(_) => i18n::tr(loc, "tooltip.disabled.need_multiple_cols"),
            None => i18n::tr(loc, "tooltip.disabled.need_unfrozen_data"),
        },
        "sheet.addFloatingNote" => {
            if doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| ds.frozen) {
                i18n::tr(loc, "tooltip.disabled.sheet_frozen")
            } else {
                i18n::tr(loc, "tooltip.disabled.need_sheet")
            }
        }
        "sheet.delete" => {
            if doc.active_sheet_id.as_ref().is_some_and(|id| doc.is_sheet_frozen(id)) {
                i18n::tr(loc, "tooltip.disabled.sheet_frozen")
            } else {
                i18n::tr(loc, "tooltip.disabled.need_sheet")
            }
        }
        "sheet.freeze" => match doc.active_sheet_id.as_ref() {
            Some(id) if doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some() => "Graph and layout sheets cannot be frozen",
            Some(id) if doc.info_sheet(id).is_some() => "Info sheets cannot be frozen",
            Some(id) if doc.is_sheet_frozen(id) => i18n::tr(loc, "tooltip.disabled.sheet_frozen"),
            _ => "Select a data or result sheet to freeze",
        },
        "sheet.unfreeze" => "Active sheet is not frozen",
        "sheet.setColorTag" => i18n::tr(loc, "tooltip.disabled.need_sheet"),
        "table.sortRows"
        | "table.reverseRows"
        | "ui.table.sortRowsAsc"
        | "ui.table.sortRowsDesc"
        | "ui.table.sortByRowTitles"
        | "ui.table.reverseRows" => sort_rows_disabled_reason_tr(doc, loc),
        "ui.select.all" | "ui.select.row" | "ui.select.column" => match doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)) {
            None => i18n::tr(loc, "tooltip.disabled.need_data_table"),
            Some(_) => i18n::tr(loc, "tooltip.disabled.table_empty"),
        },
        "ui.select.xColumn" => match doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)) {
            None => i18n::tr(loc, "tooltip.disabled.need_data_table"),
            Some(ds) if !matches!(ds.archetype, curvebook_doc::TableArchetype::Xy(_) | curvebook_doc::TableArchetype::Survival(_)) => {
                i18n::tr(loc, "tooltip.disabled.need_xy_or_survival")
            }
            Some(_) => i18n::tr(loc, "tooltip.disabled.table_empty"),
        },
        "ui.select.excludedCells" => match doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)) {
            None => i18n::tr(loc, "tooltip.disabled.need_data_table"),
            Some(_) => i18n::tr(loc, "tooltip.disabled.no_excluded_cells"),
        },
        "ui.analyze.open" | "ui.analyze.quick" => i18n::tr(loc, "nav.disabled_need_data"),
        "ui.embeddedTable.format.open" => i18n::tr(loc, "tooltip.disabled.need_embedded_table"),
        "ui.image.format.open" => i18n::tr(loc, "tooltip.disabled.need_embedded_image"),
        "ui.formatPoints.open" => {
            if doc.graph_sheets.is_empty() {
                i18n::tr(loc, "tooltip.disabled.need_graph")
            } else {
                i18n::tr(loc, "tooltip.disabled.need_linked_graph_for_table")
            }
        }
        "ui.graph.compactLetterDisplay" => {
            if doc.graph_sheets.is_empty() {
                i18n::tr(loc, "tooltip.disabled.need_graph")
            } else {
                i18n::tr(loc, "tooltip.disabled.need_categorical_graph")
            }
        }
        "edit.pasteGraphStyle" => {
            if doc.graph_sheets.is_empty() {
                i18n::tr(loc, "tooltip.disabled.need_graph")
            } else {
                i18n::tr(loc, "tooltip.disabled.need_copied_graph_style")
            }
        }
        "ui.graph.updateFigureStyle" => i18n::tr(loc, "nav.disabled_need_graph_or_layout"),
        "ui.changeGraphType.open"
        | "ui.inspector.open"
        | "ui.inspector.openAxes"
        | "ui.graph.insertModelEquation"
        | "ui.graph.bubblePlot.open"
        | "ui.graph.pairwise.open"
        | "ui.graph.goToSourceData"
        | "ui.applyStyleFrom.open"
        | "edit.copyGraphStyle"
        | "graph.updateFigureStyle"
        | "graph.setAxes"
        | "graph.setKind"
        | "graph.setSeries"
        | "graph.setSpec"
        | "graph.addAnnotation"
        | "graph.applyCanvasPreset"
        | "graph.insertImage"
        | "graph.addComparisonBrackets"
        | "graph.setCompactLetterDisplay"
        | "graph.applyStyle"
        | "graph.applyStyleFrom"
        | "graph.formatSelectedPoints"
        | "graph.setRegressionOverlay" => i18n::tr(loc, "tooltip.disabled.need_graph"),
        "ui.applyPipeline.open" => i18n::tr(loc, "tooltip.disabled.need_data_table"),
        "ui.layout.bringToFront" | "ui.layout.bringForward" | "ui.layout.sendBackward" | "ui.layout.sendToBack" => {
            match doc.active_sheet_id.as_ref().and_then(|id| doc.layout_sheet(id)) {
                None => i18n::tr(loc, "tooltip.disabled.need_layout"),
                Some(ls) if ls.spec.items.len() < 2 => i18n::tr(loc, "tooltip.disabled.need_two_layout_panels"),
                Some(_) => i18n::tr(loc, "tooltip.disabled.select_layout_panel"),
            }
        }
        "ui.layout.composer.open"
        | "ui.layout.equalizeScaling.open"
        | "ui.layout.distribute"
        | "layout.setSpec"
        | "layout.addPanel"
        | "layout.applyCanvasPreset"
        | "layout.insertImage"
        | "layout.alignOrigins"
        | "layout.equalizeScaling"
        | "layout.distribute"
        | "layout.removePanel" => i18n::tr(loc, "tooltip.disabled.need_layout"),
        "ui.text.setFont"
        | "ui.text.setSize"
        | "ui.text.larger"
        | "ui.text.smaller"
        | "ui.text.toggleBold"
        | "ui.text.toggleItalic"
        | "ui.text.toggleUnderline"
        | "ui.text.setColor"
        | "ui.text.setAlign" => i18n::tr(loc, "tooltip.disabled.need_text_selection"),
        "ui.canvas.applyPreset" | "ui.canvas.preflight" | "ui.export.figure.open" | "ui.export.pptx.open" | "ui.clipboard.copyForSlides" => {
            i18n::tr(loc, "nav.disabled_need_graph_or_layout")
        }
        "ui.export.docx.open" => i18n::tr(loc, "tooltip.disabled.need_graph_layout_or_result"),
        _ => {
            if !doc.data_sheets.is_empty() {
                i18n::tr(loc, "tooltip.disabled.select_command_sheet")
            } else {
                i18n::tr(loc, "nav.disabled_need_data_or_graph")
            }
        }
    }
}

/// Resolved localized toolbar button entry paired with its hover [`CommandTooltip`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolbarButtonTooltip {
    pub button: ToolbarButtonSpec,
    pub caption: &'static str,
    pub tooltip: CommandTooltip,
}

/// Build localized toolbar items and hover tooltips for `app`.
#[must_use]
pub fn toolbar_tooltips(app: &UiApp) -> Vec<ToolbarButtonTooltip> {
    let mut out = Vec::with_capacity(TOOLBAR_BUTTONS.len());
    for &button in TOOLBAR_BUTTONS {
        if let Some(tooltip) = command_tooltip(app, button.command_id) {
            out.push(ToolbarButtonTooltip { button, caption: app.tr(button.label_key), tooltip });
        }
    }
    out
}

/// Top-level menu category paired with resolved [`CommandTooltip`] entries for its commands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuSectionTooltips {
    pub menu_key: &'static str,
    pub title: &'static str,
    pub items: Vec<CommandTooltip>,
}

/// Collect all menu sections with localized section titles and per-item [`CommandTooltip`] metadata
/// derived directly from the curated 10-menu hierarchy ([`super::menu_bar::curated_menu_bar`]).
#[must_use]
pub fn menu_bar_tooltips(app: &UiApp) -> Vec<MenuSectionTooltips> {
    super::menu_bar::curated_menu_bar(app)
        .into_iter()
        .map(|sec| MenuSectionTooltips { menu_key: sec.menu_key, title: sec.title, items: sec.into_flat_actions() })
        .collect()
}

#[cfg(test)]
#[path = "tooltips_tests.rs"]
mod tests;
