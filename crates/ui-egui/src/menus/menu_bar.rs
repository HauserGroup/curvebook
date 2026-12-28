//! Declarative hierarchical 10-menu bar specification shared across `egui::MenuBar`
//! and native macOS `muda` (`docs/implementation/gui-layout-spec.md` §3.1, `R31.2`).

use std::borrow::Cow;

use crate::{UiApp, i18n};

use super::tooltips::{CommandTooltip, command_tooltip};

/// Single entry inside a hierarchical curated top-level menu or submenu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CuratedMenuNode {
    /// Executable command leaf carrying resolved localized label, shortcut, summary, beginner copy, and enablement.
    Action(CommandTooltip),
    /// Non-interactive localized heading introducing a semantic task group (`DP2.2`, `I4.3`, Decision #5).
    SectionHeader(&'static str),
    /// Visual divider between semantic action groups.
    Separator,
    /// Nested submenu (`File › Import ▸`, `File › Export ▸`, `File › Checkpoints ▸`, `Edit › Sort Rows ▸`).
    Submenu { id: &'static str, label_key: &'static str, title: String, children: Vec<Self> },
}

/// Top-level curated menu bar section (`File`, `Edit`, `View`, `Insert`, `Analyze`, `Change`,
/// `Arrange`, `Family`, `Window`, `Help`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CuratedMenuSection {
    pub menu_key: &'static str,
    pub title: &'static str,
    pub nodes: Vec<CuratedMenuNode>,
}

impl CuratedMenuSection {
    /// Collect all executable [`CommandTooltip`] action leaves recursively in menu order.
    #[must_use]
    pub fn flat_actions(&self) -> Vec<&CommandTooltip> {
        let mut out = Vec::new();
        collect_actions_from_nodes(&self.nodes, &mut out);
        out
    }

    /// Consume and flatten all executable [`CommandTooltip`] action leaves in menu order.
    #[must_use]
    pub fn into_flat_actions(self) -> Vec<CommandTooltip> {
        let mut out = Vec::new();
        drain_actions_from_nodes(self.nodes, &mut out);
        out
    }
}

fn collect_actions_from_nodes<'a>(nodes: &'a [CuratedMenuNode], out: &mut Vec<&'a CommandTooltip>) {
    for node in nodes {
        match node {
            CuratedMenuNode::Action(tip) => out.push(tip),
            CuratedMenuNode::SectionHeader(_) | CuratedMenuNode::Separator => {}
            CuratedMenuNode::Submenu { children, .. } => collect_actions_from_nodes(children, out),
        }
    }
}

fn drain_actions_from_nodes(nodes: Vec<CuratedMenuNode>, out: &mut Vec<CommandTooltip>) {
    for node in nodes {
        match node {
            CuratedMenuNode::Action(tip) => out.push(tip),
            CuratedMenuNode::SectionHeader(_) | CuratedMenuNode::Separator => {}
            CuratedMenuNode::Submenu { children, .. } => drain_actions_from_nodes(children, out),
        }
    }
}

/// OS-adaptive menu placement helper (`R20.22`): omit `app.about`, `app.preferences`, and
/// `app.quit` from top-level menus when the host OS menu bar (`CurveBook` app menu on macOS) owns
/// them, while surfacing `File › Quit`, `Edit › Settings`, and `Help › About CurveBook` in
/// in-window Windows/Linux menu bars.
#[must_use]
pub const fn include_app_menu_items_in_top_menus(host_draws_menu_bar: bool) -> bool {
    !host_draws_menu_bar
}

fn push_os_adaptive_app_item(
    nodes: &mut Vec<CuratedMenuNode>,
    app: &UiApp,
    command_id: &'static str,
    label_key: Option<&'static str>,
    with_leading_separator: bool,
) {
    if include_app_menu_items_in_top_menus(app.host_draws_menu_bar)
        && let Some(node) = action_node(app, command_id, label_key)
    {
        if with_leading_separator && !nodes.is_empty() && !matches!(nodes.last(), Some(CuratedMenuNode::Separator)) {
            nodes.push(CuratedMenuNode::Separator);
        }
        nodes.push(node);
    }
}

fn host_routed_tooltip(app: &UiApp, command_id: &'static str) -> Option<CommandTooltip> {
    let doc = app.document();
    let has_sheet = doc.total_sheet_count() > 0;
    let active_figure_editable =
        doc.active_sheet_id.as_ref().is_some_and(|id| (doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()) && !doc.is_sheet_frozen(id));
    let active_data_editable = doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| !ds.frozen);
    match command_id {
        "file.open_unpacked_dir" => Some(CommandTooltip {
            command_id: "file.open_unpacked_dir",
            label: i18n::tr("en", "menu.file.open_unpacked_dir"),
            localized_label: Cow::Borrowed(app.tr("menu.file.open_unpacked_dir")),
            shortcut: String::new(),
            summary: "Open an unpacked `.curvebook.d` directory project.",
            beginner: "Browse for a plain-text directory-backed CurveBook project.",
            menu_path: "File/Open Unpacked Folder",
            enabled: true,
            read_only: true,
            destructive: false,
            needs_consent: false,
        }),
        "file.save_as" => Some(CommandTooltip {
            command_id: "file.save_as",
            label: i18n::tr("en", "menu.file.save_as"),
            localized_label: Cow::Borrowed(app.tr("menu.file.save_as")),
            shortcut: app.shortcuts.active_combo("file.save_as").unwrap_or_default().to_owned(),
            summary: "Save a copy of the project to a new path or format.",
            beginner: "Choose a new file name or location for the active CurveBook project.",
            menu_path: "File/Save As",
            enabled: true,
            read_only: false,
            destructive: false,
            needs_consent: false,
        }),
        "edit.cut" => Some(CommandTooltip {
            command_id: "edit.cut",
            label: i18n::tr("en", "menu.edit.cut"),
            localized_label: Cow::Borrowed(app.tr("menu.edit.cut")),
            shortcut: app.shortcuts.active_combo("edit.cut").unwrap_or_default().to_owned(),
            summary: "Copy the selected table cells to the clipboard and clear them.",
            beginner: "Cut the current grid cell selection onto the clipboard.",
            menu_path: "Edit/Cut",
            enabled: active_data_editable,
            read_only: false,
            destructive: false,
            needs_consent: false,
        }),
        "edit.copy" => Some(CommandTooltip {
            command_id: "edit.copy",
            label: i18n::tr("en", "menu.edit.copy"),
            localized_label: Cow::Borrowed(app.tr("menu.edit.copy")),
            shortcut: app.shortcuts.active_combo("edit.copy").unwrap_or_default().to_owned(),
            #[cfg(all(unix, not(target_os = "macos")))]
            summary: "Copy the selected text, cells, result table, or slide-ready graph/layout figure (300 DPI PNG bitmap).",
            #[cfg(not(all(unix, not(target_os = "macos"))))]
            summary: "Copy the selected text, cells, result table, or slide-ready graph/layout figure (native vector + 300 DPI bitmap).",
            beginner: "Copy the active selection or figure to paste directly into spreadsheets, slides, or documents. Use Export Figure for explicit SVG files.",
            menu_path: "Edit/Copy",
            enabled: has_sheet,
            read_only: true,
            destructive: false,
            needs_consent: false,
        }),
        "edit.paste" => Some(CommandTooltip {
            command_id: "edit.paste",
            label: i18n::tr("en", "menu.edit.paste"),
            localized_label: Cow::Borrowed(app.tr("menu.edit.paste")),
            shortcut: app.shortcuts.active_combo("edit.paste").unwrap_or_default().to_owned(),
            summary: "Paste clipboard values into the active table, or an image or copied result table onto the active figure.",
            beginner: "On a table, paste rows starting at the selected cell. On a graph or layout, place a copied picture or result table.",
            menu_path: "Edit/Paste",
            enabled: active_data_editable || active_figure_editable,
            read_only: false,
            destructive: false,
            needs_consent: false,
        }),
        "app.preferences" => Some(CommandTooltip {
            command_id: "app.preferences",
            label: i18n::tr("en", "menu.edit.settings"),
            localized_label: Cow::Borrowed(app.tr("menu.edit.settings")),
            shortcut: app.shortcuts.active_combo("app.preferences").unwrap_or_default().to_owned(),
            summary: "Open application settings (appearance, language, defaults, shortcuts).",
            beginner: "Configure interface theme, language, figure defaults, and keyboard shortcuts.",
            menu_path: "Edit/Settings",
            enabled: true,
            read_only: true,
            destructive: false,
            needs_consent: false,
        }),
        "window.close" => Some(CommandTooltip {
            command_id: "window.close",
            label: i18n::tr("en", "menu.file.close_window"),
            localized_label: Cow::Borrowed(app.tr("menu.file.close_window")),
            shortcut: app.shortcuts.active_combo("window.close").unwrap_or_default().to_owned(),
            summary: "Close the active project window.",
            beginner: "Closes the active CurveBook window after prompting to save unsaved changes.",
            menu_path: "File/Close Window",
            enabled: true,
            read_only: false,
            destructive: false,
            needs_consent: false,
        }),
        "app.quit" => Some(CommandTooltip {
            command_id: "app.quit",
            label: i18n::tr("en", "menu.file.quit"),
            localized_label: Cow::Borrowed(app.tr("menu.file.quit")),
            shortcut: app.shortcuts.active_combo("app.quit").unwrap_or_default().to_owned(),
            summary: "Quit CurveBook.",
            beginner: "Closes all CurveBook windows after prompting to save unsaved changes.",
            menu_path: "File/Quit",
            enabled: true,
            read_only: false,
            destructive: false,
            needs_consent: false,
        }),
        _ => None,
    }
}

fn action_node(app: &UiApp, command_id: &'static str, label_override_key: Option<&'static str>) -> Option<CuratedMenuNode> {
    let mut tip = command_tooltip(app, command_id).or_else(|| host_routed_tooltip(app, command_id))?;
    if let Some(key) = label_override_key {
        tip.label = i18n::tr("en", key);
        tip.localized_label = Cow::Borrowed(app.tr(key));
    }
    Some(CuratedMenuNode::Action(tip))
}

fn push_action(nodes: &mut Vec<CuratedMenuNode>, app: &UiApp, command_id: &'static str, label_key: Option<&'static str>) {
    if let Some(node) = action_node(app, command_id, label_key) {
        nodes.push(node);
    }
}

fn submenu_node(id: &'static str, label_key: &'static str, app: &UiApp, children: Vec<CuratedMenuNode>) -> CuratedMenuNode {
    CuratedMenuNode::Submenu { id, label_key, title: app.tr(label_key).to_owned(), children }
}

fn build_file_menu(app: &UiApp) -> CuratedMenuSection {
    let mut nodes = Vec::new();
    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.project")));
    push_action(&mut nodes, app, "file.new", Some("menu.file.new_project"));
    push_action(&mut nodes, app, "project.open", Some("menu.file.open"));
    push_action(&mut nodes, app, "file.open_unpacked_dir", Some("menu.file.open_unpacked_dir"));
    push_action(&mut nodes, app, "ui.project.openExample", Some("menu.file.open_example"));
    push_action(&mut nodes, app, "project.merge", Some("menu.file.merge_project"));

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.save")));
    push_action(&mut nodes, app, "project.save", Some("menu.file.save"));
    push_action(&mut nodes, app, "file.save_as", Some("menu.file.save_as"));

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.import_export")));
    let mut import_children = Vec::new();
    push_action(&mut import_children, app, "ui.import.data.open", None);
    import_children.push(CuratedMenuNode::Separator);
    push_action(&mut import_children, app, "table.importPzfx", Some("menu.file.import_pzfx"));
    push_action(&mut import_children, app, "table.importPrism", Some("menu.file.import_archive"));
    import_children.push(CuratedMenuNode::Separator);
    push_action(&mut import_children, app, "ui.import.reshape.open", Some("menu.file.import_reshape"));
    import_children.push(CuratedMenuNode::Separator);
    push_action(&mut import_children, app, "ui.import.warnings.open", None);
    nodes.push(submenu_node("menu.file.import", "menu.file.import", app, import_children));

    let mut export_children = Vec::new();
    push_action(&mut export_children, app, "ui.export.figure.open", Some("menu.file.export_figure"));
    push_action(&mut export_children, app, "ui.export.pptx.open", None);
    push_action(&mut export_children, app, "ui.export.docx.open", None);
    push_action(&mut export_children, app, "ui.canvas.preflight", Some("menu.file.check_before_export"));
    export_children.push(CuratedMenuNode::Separator);
    push_action(&mut export_children, app, "ui.export.tableCsv.open", Some("menu.file.export_data_table_csv"));
    push_action(&mut export_children, app, "ui.export.allTablesCsv.open", Some("menu.file.export_all_tables_csv"));
    push_action(&mut export_children, app, "ui.export.resultsCsv.open", Some("menu.file.export_results_csv"));
    push_action(&mut export_children, app, "analysis.exportJson", Some("menu.file.export_results_json"));
    export_children.push(CuratedMenuNode::Separator);
    push_action(&mut export_children, app, "ui.export.pzfx.open", None);
    push_action(&mut export_children, app, "ui.export.archive.open", None);
    export_children.push(CuratedMenuNode::Separator);
    push_action(&mut export_children, app, "result.generateReport", Some("menu.file.save_methods_report"));
    nodes.push(submenu_node("menu.file.export", "menu.file.export", app, export_children));

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.templates_checkpoints")));
    let mut checkpoint_children = Vec::new();
    push_action(&mut checkpoint_children, app, "project.createCheckpoint", Some("menu.file.create_checkpoint"));
    push_action(&mut checkpoint_children, app, "project.listCheckpoints", Some("menu.file.list_checkpoints"));
    nodes.push(submenu_node("menu.file.checkpoints", "menu.file.checkpoints", app, checkpoint_children));
    push_action(&mut nodes, app, "project.saveTemplate", Some("menu.file.save_template"));
    push_action(&mut nodes, app, "project.instantiateTemplate", Some("menu.file.new_from_template"));

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.print")));
    push_action(&mut nodes, app, "ui.print.open", Some("menu.file.print"));

    nodes.push(CuratedMenuNode::Separator);
    push_action(&mut nodes, app, "window.close", Some("menu.file.close_window"));
    push_os_adaptive_app_item(&mut nodes, app, "app.quit", Some("menu.file.quit"), false);

    CuratedMenuSection { menu_key: "menu.file", title: app.tr("menu.file"), nodes }
}

fn format_history_menu_label(app: &UiApp, template_key: &'static str, meta: &curvebook_engine::UndoMetadata) -> Option<String> {
    if meta.action_label.is_empty() {
        return None;
    }
    let localized_action = i18n::command_label(&app.locale, &meta.command_id, &meta.action_label);
    Some(app.tr(template_key).replace("{action}", localized_action))
}

fn push_history_action(
    nodes: &mut Vec<CuratedMenuNode>,
    app: &UiApp,
    command_id: &'static str,
    base_key: &'static str,
    template_key: &'static str,
    meta: Option<&curvebook_engine::UndoMetadata>,
) {
    if let Some(mut node) = action_node(app, command_id, Some(base_key)) {
        if let CuratedMenuNode::Action(ref mut tip) = node
            && let Some(meta) = meta
            && let Some(formatted) = format_history_menu_label(app, template_key, meta)
        {
            tip.localized_label = Cow::Owned(formatted);
        }
        nodes.push(node);
    }
}

fn build_edit_menu(app: &UiApp) -> CuratedMenuSection {
    let mut nodes = Vec::new();
    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.history")));
    let has_pending_edit = app.egui_views.has_pending_edit(app.document());
    let undo_meta = (!has_pending_edit).then(|| app.session().undo_metadata()).flatten();
    let redo_meta = (!has_pending_edit).then(|| app.session().redo_metadata()).flatten();
    push_history_action(&mut nodes, app, "edit.undo", "menu.edit.undo", "menu.edit.undo_action", undo_meta);
    push_history_action(&mut nodes, app, "edit.redo", "menu.edit.redo", "menu.edit.redo_action", redo_meta);

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.clipboard")));
    push_action(&mut nodes, app, "edit.cut", Some("menu.edit.cut"));
    push_action(&mut nodes, app, "edit.copy", Some("menu.edit.copy"));
    push_action(&mut nodes, app, "edit.copyGraphStyle", None);
    push_action(&mut nodes, app, "edit.paste", Some("menu.edit.paste"));
    let mut paste_special_children = Vec::new();
    push_action(&mut paste_special_children, app, "table.paste", Some("menu.edit.paste_with_options"));
    push_action(&mut paste_special_children, app, "table.pasteTranspose", Some("menu.edit.paste_transpose"));
    paste_special_children.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.linked_data")));
    push_action(&mut paste_special_children, app, "table.pasteLink", Some("menu.edit.paste_link"));
    push_action(&mut paste_special_children, app, "ui.links.refreshExternal", Some("menu.edit.linked.refresh"));
    push_action(&mut paste_special_children, app, "ui.links.authorizeExternal", Some("menu.edit.linked.authorize"));
    push_action(&mut paste_special_children, app, "ui.links.relinkExternal", Some("menu.edit.linked.relink"));
    push_action(&mut paste_special_children, app, "ui.links.unlinkRegion", Some("menu.edit.linked.unlink"));
    push_action(&mut paste_special_children, app, "edit.pasteResultTable", None);
    push_action(&mut paste_special_children, app, "edit.pasteImage", None);
    paste_special_children.push(CuratedMenuNode::Separator);
    push_action(&mut paste_special_children, app, "edit.pasteGraphStyle", None);
    nodes.push(submenu_node("menu.edit.paste_special", "menu.edit.paste_special", app, paste_special_children));
    let mut clear_delete_children = Vec::new();
    push_action(&mut clear_delete_children, app, "ui.table.clear", None);
    push_action(&mut clear_delete_children, app, "ui.table.deleteRows", None);
    push_action(&mut clear_delete_children, app, "ui.table.deleteColumns", None);
    nodes.push(submenu_node("menu.edit.clear_delete", "menu.edit.clear_delete", app, clear_delete_children));

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.data_exclusions")));
    push_action(&mut nodes, app, "ui.sheet.find", Some("menu.edit.find_in_sheet"));
    let mut select_children = Vec::new();
    push_action(&mut select_children, app, "ui.select.all", None);
    push_action(&mut select_children, app, "ui.select.row", None);
    push_action(&mut select_children, app, "ui.select.column", None);
    select_children.push(CuratedMenuNode::Separator);
    push_action(&mut select_children, app, "ui.select.xColumn", None);
    push_action(&mut select_children, app, "ui.select.excludedCells", None);
    nodes.push(submenu_node("menu.edit.select", "menu.edit.select", app, select_children));
    let mut sort_children = Vec::new();
    push_action(&mut sort_children, app, "ui.table.sortRowsAsc", None);
    push_action(&mut sort_children, app, "ui.table.sortRowsDesc", None);
    push_action(&mut sort_children, app, "ui.table.sortByRowTitles", None);
    sort_children.push(CuratedMenuNode::Separator);
    push_action(&mut sort_children, app, "ui.table.reverseRows", None);
    nodes.push(submenu_node("menu.edit.sort_rows", "menu.data.sort_rows", app, sort_children));
    let mut exclusions_children = Vec::new();
    push_action(&mut exclusions_children, app, "table.excludeCells", None);
    push_action(&mut exclusions_children, app, "ui.grid.excludeWithReason", None);
    push_action(&mut exclusions_children, app, "table.exclusionAuditReport", None);
    nodes.push(submenu_node("menu.edit.exclusions", "menu.edit.exclusions", app, exclusions_children));

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.sheet")));
    let active_frozen = app.document().active_sheet_id.as_ref().is_some_and(|id| app.document().is_sheet_frozen(id));
    push_action(&mut nodes, app, if active_frozen { "sheet.unfreeze" } else { "sheet.freeze" }, None);
    push_action(&mut nodes, app, "ui.sheet.rename.open", None);
    push_action(&mut nodes, app, "sheet.delete", None);
    push_os_adaptive_app_item(&mut nodes, app, "app.preferences", Some("menu.edit.settings"), true);
    CuratedMenuSection { menu_key: "menu.edit", title: app.tr("menu.edit"), nodes }
}

fn build_view_menu(app: &UiApp) -> CuratedMenuSection {
    let mut nodes = Vec::new();
    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.panels")));
    push_action(&mut nodes, app, "ui.palette.open", Some("menu.view.command_palette"));
    push_action(&mut nodes, app, "ui.navigator.toggle", Some("menu.view.navigator"));
    push_action(&mut nodes, app, "ui.inspector.toggle", Some("menu.view.inspector"));
    push_action(&mut nodes, app, "ui.gallery.toggle", Some("w5.gallery.status_prefix"));
    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.canvas")));
    push_action(&mut nodes, app, "ui.rulers.toggle", None);
    push_action(&mut nodes, app, "ui.gridOverlay.toggle", None);
    push_action(&mut nodes, app, "ui.view.rowTitles.toggle", None);
    let mut zoom_children = Vec::new();
    push_action(&mut zoom_children, app, "ui.zoom.in", None);
    push_action(&mut zoom_children, app, "ui.zoom.out", None);
    zoom_children.push(CuratedMenuNode::Separator);
    push_action(&mut zoom_children, app, "ui.zoom.fitSheet", Some("menu.view.zoom_fit"));
    push_action(&mut zoom_children, app, "view.zoomActualSize", None);
    nodes.push(submenu_node("menu.view.zoom", "menu.view.zoom", app, zoom_children));
    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.appearance")));
    push_action(&mut nodes, app, "ui.theme.set", Some("menu.view.theme"));
    push_action(&mut nodes, app, "ui.previewFilter.set", None);
    push_action(&mut nodes, app, "ui.locale.set", Some("prefs.cat.language"));
    CuratedMenuSection { menu_key: "menu.view", title: app.tr("menu.view"), nodes }
}

fn build_insert_menu(app: &UiApp) -> CuratedMenuSection {
    let mut nodes = Vec::new();
    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.sheets")));
    push_action(&mut nodes, app, "sheet.createData", Some("menu.insert.new_data_table"));
    push_action(&mut nodes, app, "ui.info.create", Some("menu.insert.new_info_sheet"));
    push_action(&mut nodes, app, "analysis.add", Some("menu.insert.new_analysis"));
    push_action(&mut nodes, app, "ui.graph.create.open", None);
    push_action(&mut nodes, app, "layout.create", Some("menu.insert.new_layout"));

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.duplicate_reuse")));
    push_action(&mut nodes, app, "sheet.duplicate", None);
    push_action(&mut nodes, app, "sheet.duplicateFamily", None);
    push_action(&mut nodes, app, "ui.clonePipeline.open", Some("menu.data.clone_pipeline"));
    push_action(&mut nodes, app, "sheet.extractResultTab", None);

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.data_table")));
    push_action(&mut nodes, app, "ui.table.insertColumnOrRows.open", None);
    push_action(&mut nodes, app, "ui.table.fillSeries.open", None);
    push_action(&mut nodes, app, "ui.table.openFormulaBar", Some("menu.insert.calculated_variable"));
    push_action(&mut nodes, app, "ui.table.simulateDistributions", Some("menu.insert.simulate_distributions"));

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.graph_canvas")));
    let mut object_children = Vec::new();
    object_children.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.graph_annotations")));
    push_action(&mut object_children, app, "graph.addAnnotation", None);
    push_action(&mut object_children, app, "ui.graph.insertModelEquation", None);
    push_action(&mut object_children, app, "ui.graph.linkConstant.open", None);
    push_action(&mut object_children, app, "ui.graph.compactLetterDisplay", None);
    object_children.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.images")));
    push_action(&mut object_children, app, "graph.insertImage", Some("menu.insert.image_on_graph"));
    push_action(&mut object_children, app, "layout.insertImage", Some("menu.insert.image_on_layout"));
    object_children.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.notes")));
    push_action(&mut object_children, app, "sheet.addFloatingNote", Some("menu.insert.floating_note"));
    nodes.push(submenu_node("menu.insert.object", "menu.insert.object", app, object_children));
    push_action(&mut nodes, app, "ui.graph.pairwise.open", Some("menu.graph.pairwise_brackets"));
    CuratedMenuSection { menu_key: "menu.insert", title: app.tr("menu.insert"), nodes }
}

fn build_analyze_menu(app: &UiApp) -> CuratedMenuSection {
    let mut nodes = Vec::new();
    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.analysis")));
    push_action(&mut nodes, app, "ui.analyze.open", Some("menu.analyze.analyze"));
    push_action(&mut nodes, app, "ui.editParams.open", Some("menu.analyze.change_params"));
    push_action(&mut nodes, app, "analysis.retargetData", Some("menu.analyze.change_data"));
    push_action(&mut nodes, app, "ui.applyPipeline.open", Some("menu.analyze.apply_pipeline"));
    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.run_design")));
    push_action(&mut nodes, app, "project.recalculate", Some("menu.analyze.run_all"));
    push_action(&mut nodes, app, "ui.powerWizard.open", None);
    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.results")));
    push_action(&mut nodes, app, "ui.result.inspectDiagnostics", None);
    push_action(&mut nodes, app, "ui.result.copyMethodsReport", None);
    push_action(&mut nodes, app, "ui.result.appendClusterColumn", None);
    CuratedMenuSection { menu_key: "menu.analyze", title: app.tr("menu.analyze"), nodes }
}

fn build_change_menu(app: &UiApp) -> CuratedMenuSection {
    let mut nodes = Vec::new();
    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.data_table")));
    push_action(&mut nodes, app, "ui.table.convertArchetype.open", Some("menu.data.convert_table"));
    push_action(&mut nodes, app, "ui.table.randomizeGroups", Some("menu.data.randomize_groups"));
    push_action(&mut nodes, app, "ui.table.randomSampleRows", Some("menu.data.random_sample"));
    push_action(&mut nodes, app, "ui.table.decimalFormat.open", None);
    push_action(&mut nodes, app, "ui.table.recodeLevels.open", None);

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.graph")));
    push_action(&mut nodes, app, "ui.changeGraphType.open", Some("menu.graph.change_type"));
    push_action(&mut nodes, app, "ui.inspector.open", Some("menu.change.format_graph"));
    push_action(&mut nodes, app, "ui.inspector.openAxes", None);
    push_action(&mut nodes, app, "ui.graph.bubblePlot.open", None);
    push_action(&mut nodes, app, "ui.formatPoints.open", None);
    push_action(&mut nodes, app, "ui.applyStyleFrom.open", Some("menu.graph.apply_style_from"));
    push_action(&mut nodes, app, "ui.graph.updateFigureStyle", None);

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.layout_objects")));
    push_action(&mut nodes, app, "ui.canvas.applyPreset", None);
    let mut object_children = Vec::new();
    push_action(&mut object_children, app, "ui.embeddedTable.format.open", None);
    push_action(&mut object_children, app, "ui.image.format.open", None);
    nodes.push(submenu_node("menu.change.object", "menu.change.object", app, object_children));

    nodes.push(CuratedMenuNode::SectionHeader(app.tr("menu.section.info_sheet")));
    push_action(&mut nodes, app, "ui.info.removeConstant", None);
    CuratedMenuSection { menu_key: "menu.change", title: app.tr("menu.change"), nodes }
}

fn build_arrange_menu(app: &UiApp) -> CuratedMenuSection {
    let mut nodes = Vec::new();
    push_action(&mut nodes, app, "ui.layout.composer.open", None);
    push_action(&mut nodes, app, "ui.layout.equalizeScaling.open", None);
    push_action(&mut nodes, app, "layout.alignOrigins", None);
    push_action(&mut nodes, app, "ui.layout.distribute", None);
    let mut order_children = Vec::new();
    push_action(&mut order_children, app, "ui.layout.bringToFront", None);
    push_action(&mut order_children, app, "ui.layout.bringForward", None);
    push_action(&mut order_children, app, "ui.layout.sendBackward", None);
    push_action(&mut order_children, app, "ui.layout.sendToBack", None);
    nodes.push(submenu_node("menu.arrange.order", "menu.arrange.order", app, order_children));
    CuratedMenuSection { menu_key: "menu.arrange", title: app.tr("menu.arrange"), nodes }
}

fn build_family_menu(app: &UiApp) -> CuratedMenuSection {
    let mut nodes = Vec::new();
    push_action(&mut nodes, app, "ui.family.toggle", Some("menu.family.show_family_pane"));
    nodes.push(CuratedMenuNode::Separator);
    push_action(&mut nodes, app, "ui.family.selectInNavigator", None);
    nodes.push(CuratedMenuNode::Separator);
    push_action(&mut nodes, app, "ui.family.goToSource", None);
    push_action(&mut nodes, app, "ui.family.goToDownstream", None);
    nodes.push(CuratedMenuNode::Separator);
    push_action(&mut nodes, app, "sheet.setColorTag", None);
    push_action(&mut nodes, app, "ui.sheet.reorder.open", None);
    CuratedMenuSection { menu_key: "menu.family", title: app.tr("menu.family"), nodes }
}

fn build_window_menu(app: &UiApp) -> CuratedMenuSection {
    let mut nodes = Vec::new();
    push_action(&mut nodes, app, "ui.split.toggle", Some("menu.window.split_comparison"));
    nodes.push(CuratedMenuNode::Separator);
    push_action(&mut nodes, app, "ui.workspace.preset", None);
    push_action(&mut nodes, app, "ui.workspace.reset", None);
    nodes.push(CuratedMenuNode::Separator);
    push_action(&mut nodes, app, "ui.pane.cycle", Some("menu.window.cycle_pane"));
    CuratedMenuSection { menu_key: "menu.window", title: app.tr("menu.window"), nodes }
}

fn build_help_menu(app: &UiApp) -> CuratedMenuSection {
    let mut nodes = Vec::new();
    push_os_adaptive_app_item(&mut nodes, app, "app.about", Some("menu.help.about"), false);
    push_action(&mut nodes, app, "app.cite", Some("menu.help.cite"));
    push_action(&mut nodes, app, "app.manual", None);
    push_action(&mut nodes, app, "app.feedback", Some("menu.help.feedback"));
    nodes.push(CuratedMenuNode::Separator);
    push_action(&mut nodes, app, "help.copy_troubleshooting_info", None);
    CuratedMenuSection { menu_key: "menu.help", title: app.tr("menu.help"), nodes }
}

/// Build the single curated, hierarchical 10-menu bar (`File`, `Edit`, `View`, `Insert`,
/// `Analyze`, `Change`, `Arrange`, `Family`, `Window`, `Help`) shared across native and in-window
/// desktop menus.
#[must_use]
pub fn curated_menu_bar(app: &UiApp) -> Vec<CuratedMenuSection> {
    vec![
        build_file_menu(app),
        build_edit_menu(app),
        build_view_menu(app),
        build_insert_menu(app),
        build_analyze_menu(app),
        build_change_menu(app),
        build_arrange_menu(app),
        build_family_menu(app),
        build_window_menu(app),
        build_help_menu(app),
    ]
}
