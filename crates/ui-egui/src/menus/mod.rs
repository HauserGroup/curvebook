//! Menu definitions, customizable shortcuts, and desktop UI command metadata.

pub mod command_aliases;
pub mod menu_bar;
pub mod shortcuts;
pub mod tooltips;
mod ui_command_spec;
pub mod ui_commands;

pub use command_aliases::{COMMAND_ALIASES, CommandAliasSpec, command_aliases, localized_command_synonyms};
pub use menu_bar::{CuratedMenuNode, CuratedMenuSection, curated_menu_bar};
pub use shortcuts::{
    ShortcutBinding, ShortcutExecution, ShortcutMatch, ShortcutRegistry, ShortcutScope, format_shortcut_for_os, format_shortcut_for_platform,
    format_shortcut_for_platform_locale, normalize_shortcut_combo,
};
pub(crate) use tooltips::command_disabled_reason_for_app;
pub use tooltips::{
    CommandTooltip, MenuSectionTooltips, TOOLBAR_BUTTONS, ToolbarButtonSpec, ToolbarButtonTooltip, command_tooltip, default_command_action_rank,
    menu_bar_tooltips, toolbar_caption_command_id, toolbar_tooltips,
};
pub(crate) use tooltips::{layout_panel_reorder_enabled_with_views, ui_command_enabled, ui_command_enabled_for_doc, ui_command_menu_info};
pub use ui_commands::{ActionRank, HeadlessReach, UI_COMMANDS, UiCommandSpec};

/// Returns `true` when `command_id` opens a dialog, wizard, or file picker to collect more input
/// before running (`docs/interface-design.md` I6.3).
///
/// Commands matching this predicate carry a trailing Unicode ellipsis (`…`, U+2026) on menu items
/// and buttons. Commands that act immediately or merely show/hide a view or panel return `false`.
#[must_use]
pub fn command_needs_more_input(command_id: &str) -> bool {
    matches!(
        command_id,
        "project.open"
            | "file.open"
            | "file.open_unpacked_dir"
            | "file.openUnpackedDir"
            | "ui.links.authorizeExternal"
            | "ui.links.relinkExternal"
            | "project.merge"
            | "project.saveAs"
            | "file.save_as"
            | "file.saveAs"
            | "project.saveTemplate"
            | "project.instantiateTemplate"
            | "project.createCheckpoint"
            | "project.listCheckpoints"
            | "ui.import.data.open"
            | "table.importPzfx"
            | "table.importPrism"
            | "table.importCsv"
            | "table.importXlsx"
            | "ui.import.reshape.open"
            | "sheet.createData"
            | "table.paste"
            | "table.pasteLink"
            | "ui.export.figure.open"
            | "ui.export.pptx.open"
            | "ui.export.docx.open"
            | "ui.export.tableCsv.open"
            | "ui.export.allTablesCsv.open"
            | "ui.export.resultsCsv.open"
            | "analysis.exportJson"
            | "ui.export.pzfx.open"
            | "ui.export.archive.open"
            | "result.generateReport"
            | "ui.print.open"
            | "ui.sheet.find"
            | "ui.grid.excludeWithReason"
            | "app.preferences"
            | "ui.graph.create.open"
            | "ui.graph.insertModelEquation"
            | "graph.insertImage"
            | "layout.insertImage"
            | "ui.table.simulateDistributions"
            | "ui.table.convertArchetype.open"
            | "ui.table.randomizeGroups"
            | "ui.table.randomSampleRows"
            | "ui.clonePipeline.open"
            | "ui.applyPipeline.open"
            | "ui.analyze.open"
            | "analysis.add"
            | "ui.editParams.open"
            | "analysis.retargetData"
            | "ui.powerWizard.open"
            | "ui.changeGraphType.open"
            | "ui.formatPoints.open"
            | "ui.sheet.reorder.open"
            | "ui.sheet.rename.open"
            | "ui.table.decimalFormat.open"
            | "ui.table.recodeLevels.open"
            | "ui.table.insertColumnOrRows.open"
            | "ui.graph.linkConstant.open"
            | "ui.graph.pairwise.open"
            | "ui.applyStyleFrom.open"
            | "ui.layout.equalizeScaling.open"
            | "ui.embeddedTable.format.open"
            | "ui.image.format.open"
    )
}

/// Canonical list of desktop host-routed commands intercepted by the native desktop host
/// (`CurveBookNativeApp` / `DesktopHostRuntime`) rather than executed directly in the shell
/// without OS file dialogs, native EMF/figure save dialogs, multi-window orchestration, or
/// OS pasteboard access (`R15-GUI-07`, `R15-GUI-13`, `R15-GUI-23`).
pub const DESKTOP_HOST_ROUTED_COMMANDS: &[&str] = &[
    "project.open",
    "project.merge",
    "project.save",
    "project.saveAs",
    "project.saveTemplate",
    "project.instantiateTemplate",
    "file.open",
    "file.open_unpacked_dir",
    "file.openUnpackedDir",
    "file.save",
    "file.save_as",
    "file.saveAs",
    "ui.import.data.open",
    "table.importCsv",
    "table.importPrism",
    "table.importPzfx",
    "table.importXlsx",
    "export.svg",
    "file.export_svg",
    "graph.exportSvg",
    "export.pdf",
    "file.export_pdf",
    "graph.exportPdf",
    "export.png",
    "file.export_png",
    "graph.exportPng",
    "export.tiff",
    "export.jpg",
    "export.pptx",
    "export.docx",
    "graph.exportEmf",
    "layout.exportEmf",
    "table.exportCsv",
    "analysis.exportJson",
    "analysis.exportCsv",
    "ui.export.allTablesCsv",
    "ui.export.pzfx.open",
    "project.exportPzfx",
    "ui.export.archive.open",
    "project.exportPrism",
    "result.generateReport",
    "graph.insertImage",
    "layout.insertImage",
    "window.new",
    "file.newWindow",
    "window.close",
    "file.close",
    "file.quit",
    "app.quit",
    "edit.cut",
    "edit.copy",
    "ui.clipboard.copyForSlides",
    "edit.paste",
];

/// Returns `true` when `command_id` must be routed through the native desktop host shell.
#[must_use]
pub fn is_desktop_host_routed_command(command_id: &str) -> bool {
    DESKTOP_HOST_ROUTED_COMMANDS.contains(&command_id)
}
