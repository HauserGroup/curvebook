//! Pinned outer-landmark Uniform 2×N Swiss Grid toolbar groups (`LeftGlobal`: `File`, `Undo`,
//! `Clipboard`; `RightGlobal`: `Export`, `Pane`, compact `Help`) and shared dropdown helpers
//! (`V4.8`, `V7.6`, `V7.7`, `R36.2`, `R36.3`).

use serde_json::json;

use crate::egui_shell::ActionRank;
use crate::egui_shell::icons::IconId;
use crate::egui_shell::top_bar_fit::CaptionedGroupId;
use crate::menus::command_disabled_reason_for_app;
use crate::tr;

use super::super::dropdowns::{make_engine_action, make_ui_action};
use super::super::menu_parity::{localized_submenu_variant_label, submenu_variants_for_command};
use super::super::tier2_ribbon::{BandItemSpec, CaptionedGroupDef};
use super::super::{Tier2ActionInput, Tier2SheetContext};
use super::{EngActOpts, GroupBuildCtx, UiActOpts};

/// Build the left-pinned global landmark groups (`File`, `Undo`, `Clipboard`; preceded by `Home`).
///
/// Present in identical order and identical 2×N geometry across all seven sheet contexts; actions
/// that do not apply on the active context disable in place with a localized `disabled_reason`
/// (`I4.7`, `V4.8`, `R36.2`, `R36.3`).
pub(super) fn build_left_global_groups(ctx: &GroupBuildCtx<'_>) -> Vec<CaptionedGroupDef> {
    vec![file_group(ctx), undo_group(ctx), clipboard_group(ctx)]
}

/// Build the right-pinned global landmark groups (`Export`, `Pane`, plus `Help` in compact mode;
/// followed by the trailing `Help`/`Search` utility block).
///
/// `Export` keeps an identical 2×2 paired-split footprint (`44 + 4 + 36 = 84 pt`) and localized
/// `"Export"` caption across every sheet context so `Export`, `Pane`, and `Help`/`Search` never
/// shift horizontally (`V4.8`, `R36.2`, `R36.3`).
pub(super) fn build_right_global_groups(ctx: &GroupBuildCtx<'_>, include_compact_help: bool) -> Vec<CaptionedGroupDef> {
    let mut groups = vec![export_group(ctx), pane_group(ctx)];
    if include_compact_help {
        groups.push(help_group(ctx));
    }
    groups
}

/// `File` (`2×2`, Col 0 paired splits):
/// - Row 0: `Save ▾` (Neutral), `Open`
/// - Row 1: `New ▾` (Cyan), `Examples ▾` (pure corner-pip picker)
fn file_group(ctx: &GroupBuildCtx<'_>) -> CaptionedGroupDef {
    let b = &ctx.b;
    let locale = ctx.locale;
    let save_options = b.ui_act("toolbar.save.options", IconId::FloppyDisk, tr(locale, "toolbar.save_options"), "", true, false).with_dropdown(vec![
        b.cmd_opt("toolbar.save.default", tr(locale, "toolbar.save"), "project.save", false, json!({}), None),
        b.cmd_opt("toolbar.save_as", tr(locale, "menu.file.save_as"), "file.save_as", false, json!({}), None),
        b.cmd_opt("toolbar.save_template", tr(locale, "menu.file.save_template"), "project.saveTemplate", false, json!({}), None),
    ]);
    let save_split = b.ui_act("toolbar.save", IconId::FloppyDisk, tr(locale, "toolbar.save"), "project.save", true, false).split_with(save_options);
    let open_btn = b.ui_act("toolbar.open", IconId::FolderOpen, tr(locale, "toolbar.open"), "project.open", true, false);

    let new_options = b.ui_act("toolbar.new.options", IconId::FilePlus, tr(locale, "toolbar.new_options"), "", true, false).with_dropdown(vec![
        b.cmd_opt("toolbar.new.project", tr(locale, "toolbar.new"), "file.new", true, json!({}), None),
        b.cmd_opt("toolbar.new.template", tr(locale, "menu.file.new_from_template"), "project.instantiateTemplate", true, json!({}), None),
    ]);
    let new_split = b
        .eng_act(
            "toolbar.new",
            IconId::FilePlus,
            tr(locale, "toolbar.new"),
            "file.new",
            EngActOpts::new(true, json!({})).primary(matches!(ctx.context, Tier2SheetContext::EmptyWorkspace)),
        )
        .split_with(new_options);

    let example_opts = curvebook_engine::EXAMPLE_PROJECTS
        .iter()
        .map(|spec| {
            b.cmd_opt(
                &format!("toolbar.open_example.{}", spec.slug),
                spec.title,
                "ui.project.openExample",
                false,
                json!({ "example_id": spec.slug }),
                None,
            )
        })
        .collect();
    let example_btn =
        b.ui_act("toolbar.open_example", IconId::BookOpen, tr(locale, "menu.file.open_example"), "", true, false).with_dropdown(example_opts);

    CaptionedGroupDef::grid(
        CaptionedGroupId::File,
        "toolbar.group.file",
        tr(locale, "menu.file").to_owned(),
        IconId::FolderOpen,
        [vec![save_split, open_btn], vec![new_split, example_btn]],
    )
}

/// `Undo` (`1×2`, Neutral):
/// - Row 0: `Undo`
/// - Row 1: `Redo`
fn undo_group(ctx: &GroupBuildCtx<'_>) -> CaptionedGroupDef {
    let locale = ctx.locale;
    let stage_visible = !ctx.live.is_stage_hidden(ctx.app);
    let undo_enabled = ctx.modal_enabled && stage_visible && ctx.can_undo;
    let redo_enabled = ctx.modal_enabled && stage_visible && ctx.can_redo;
    let mut undo_spec = make_engine_action(
        ctx.app,
        Tier2ActionInput::new("toolbar.undo", IconId::ArrowUUpLeft, tr(locale, "toolbar.undo"), "edit.undo", undo_enabled).disabled_reason(
            (!undo_enabled).then_some(if !ctx.modal_enabled {
                "modal dialog is active"
            } else if !stage_visible {
                tr(locale, "toolbar.command_unavailable")
            } else {
                tr(locale, "tooltip.disabled.nothing_undo")
            }),
        ),
        stage_visible && ctx.can_undo,
    );
    undo_spec.rank = ActionRank::Overflow;
    let mut redo_spec = make_engine_action(
        ctx.app,
        Tier2ActionInput::new("toolbar.redo", IconId::ArrowUUpRight, tr(locale, "toolbar.redo"), "edit.redo", redo_enabled).disabled_reason(
            (!redo_enabled).then_some(if !ctx.modal_enabled {
                "modal dialog is active"
            } else if !stage_visible {
                tr(locale, "toolbar.command_unavailable")
            } else {
                tr(locale, "tooltip.disabled.nothing_redo")
            }),
        ),
        stage_visible && ctx.can_redo,
    );
    redo_spec.rank = ActionRank::Overflow;
    CaptionedGroupDef::grid(
        CaptionedGroupId::Undo,
        "toolbar.group.undo",
        tr(locale, "menu.edit.undo").to_owned(),
        IconId::ArrowUUpLeft,
        [vec![BandItemSpec::flat(undo_spec)], vec![BandItemSpec::flat(redo_spec)]],
    )
}

/// `Clipboard` (`2×2`, Neutral, Col 0 paired splits):
/// - Row 0: `Paste ▾`, `Copy`
/// - Row 1: `Clear ▾`, `Cut`
fn clipboard_group(ctx: &GroupBuildCtx<'_>) -> CaptionedGroupDef {
    let b = &ctx.b;
    let locale = ctx.locale;
    let stage_visible = !ctx.live.is_stage_hidden(ctx.app);
    let has_sheet = !matches!(ctx.context, Tier2SheetContext::EmptyWorkspace);
    let copy_enabled = stage_visible && has_sheet;
    let need_sheet = (!copy_enabled).then_some(tr(locale, "tooltip.disabled.need_sheet"));
    let doc = ctx.app.document();
    let is_data_editable = stage_visible && doc.active_sheet_id.as_ref().and_then(|id| doc.data_sheet(id)).is_some_and(|ds| !ds.frozen);
    let clear_reason = (!is_data_editable).then(|| command_disabled_reason_for_app(ctx.app, "ui.table.clear"));

    let paste_enabled = stage_visible
        && doc.active_sheet_id.as_ref().is_some_and(|id| {
            (doc.data_sheet(id).is_some() || doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some()) && !doc.is_sheet_frozen(id)
        });
    let paste_reason = (!paste_enabled).then(|| command_disabled_reason_for_app(ctx.app, "edit.paste"));

    let paste_sp_btn = b
        .ui_act_with(
            "toolbar.paste_special",
            IconId::ClipboardText,
            tr(locale, "menu.edit.paste_special"),
            "",
            UiActOpts::enabled(paste_enabled).reason(paste_reason),
        )
        .with_dropdown(vec![
            b.cmd_opt("toolbar.paste_special.default", tr(locale, "menu.edit.paste"), "edit.paste", false, json!({}), None),
            b.cmd_opt("toolbar.paste_special.paste", tr(locale, "menu.edit.paste_with_options"), "table.paste", false, json!({}), None),
            b.cmd_opt("toolbar.paste_special.transpose", tr(locale, "menu.edit.paste_transpose"), "table.pasteTranspose", false, json!({}), None),
            b.cmd_opt("toolbar.paste_special.link", tr(locale, "menu.edit.paste_link"), "table.pasteLink", true, json!({}), None),
            b.cmd_opt("toolbar.paste_special.result", tr(locale, "cmd.edit.pasteResultTable"), "edit.pasteResultTable", true, json!({}), None),
            b.cmd_opt("toolbar.paste_special.image", tr(locale, "cmd.edit.pasteImage"), "edit.pasteImage", true, json!({}), None),
        ]);
    let paste_split = b
        .ui_act_with(
            "toolbar.paste",
            IconId::ClipboardText,
            tr(locale, "menu.edit.paste"),
            "edit.paste",
            UiActOpts::enabled(paste_enabled).reason(paste_reason),
        )
        .split_with(paste_sp_btn);
    let copy_btn =
        b.ui_act_with("toolbar.copy", IconId::Copy, tr(locale, "menu.edit.copy"), "edit.copy", UiActOpts::enabled(copy_enabled).reason(need_sheet));

    let clear_options = b
        .ui_act_with(
            "toolbar.table_clear.options",
            IconId::MinusCircle,
            tr(locale, "toolbar.clear_options"),
            "",
            UiActOpts::enabled(is_data_editable && !ctx.active_id_str.is_empty()).reason(clear_reason),
        )
        .with_dropdown(vec![
            b.cmd_opt("toolbar.table_clear.values", tr(locale, "toolbar.clear_cells"), "ui.table.clear", false, json!({}), None),
            b.cmd_opt(
                "toolbar.table_clear.exclude",
                tr(locale, "cmd.table.excludeCells"),
                "table.excludeCells",
                true,
                json!({ "sheet_id": ctx.active_id_str }),
                None,
            ),
            b.cmd_opt(
                "toolbar.table_clear.exclude_reason",
                tr(locale, "cmd.ui.grid.excludeWithReason"),
                "ui.grid.excludeWithReason",
                false,
                json!({}),
                None,
            ),
        ]);
    let clear_split = b
        .ui_act_with(
            "toolbar.table_clear",
            IconId::MinusCircle,
            tr(locale, "toolbar.clear_cells"),
            "ui.table.clear",
            UiActOpts::enabled(is_data_editable && !ctx.active_id_str.is_empty()).reason(clear_reason),
        )
        .split_with(clear_options);
    let cut_reason = (!is_data_editable).then(|| command_disabled_reason_for_app(ctx.app, "edit.cut"));
    let cut_btn = b.ui_act_with(
        "toolbar.cut",
        IconId::Scissors,
        tr(locale, "menu.edit.cut"),
        "edit.cut",
        UiActOpts::enabled(is_data_editable).reason(cut_reason),
    );

    CaptionedGroupDef::grid(
        CaptionedGroupId::Clipboard,
        "toolbar.group.clipboard",
        tr(locale, "toolbar.group.clipboard").to_owned(),
        IconId::ClipboardText,
        [vec![paste_split, copy_btn], vec![clear_split, cut_btn]],
    )
}

/// Uniform 2×2 `Export` landmark group across all sheet contexts (`V4.8`, `I4.7`, `R36.2`, `R36.3`).
///
/// Col 0 holds paired split buttons (`44 × 36 pt`) on every sheet kind so `RightGlobal` keeps an
/// exact pixel-identical width across all seven contexts:
/// - Row 0: `Export ▾` (Blue split: `toolbar.export_figure` on Graph/Layout, `toolbar.export` elsewhere), `Preflight`
/// - Row 1: `Print ▾` (Neutral split), `Vision ▾` (Neutral pure corner-pip picker)
fn export_group(ctx: &GroupBuildCtx<'_>) -> CaptionedGroupDef {
    let b = &ctx.b;
    let locale = ctx.locale;
    let is_canvas = matches!(ctx.context, Tier2SheetContext::GraphSheet | Tier2SheetContext::LayoutSheet);
    let need_canvas = (!is_canvas).then_some(tr(locale, "nav.disabled_need_graph_or_layout"));

    let primary_export = if is_canvas {
        let fig_opts =
            b.ui_act("toolbar.export_figure.options", IconId::Export, tr(locale, "toolbar.export_options"), "", true, false).with_dropdown(vec![
                b.cmd_opt(
                    "toolbar.export.figure",
                    tr(locale, "toolbar.export_svg"),
                    "ui.export.figure.open",
                    false,
                    json!({ "dpi": ctx.layout_dpi }),
                    None,
                ),
                b.cmd_opt("toolbar.export.pptx", tr(locale, "cmd.ui.export.pptx.open"), "ui.export.pptx.open", false, json!({}), None),
                b.cmd_opt("toolbar.export.docx", tr(locale, "cmd.ui.export.docx.open"), "ui.export.docx.open", false, json!({}), None),
                b.cmd_opt("toolbar.export.pzfx", tr(locale, "toolbar.export.pzfx_file"), "ui.export.pzfx.open", false, json!({}), None),
                b.cmd_opt("toolbar.export.prism", tr(locale, "toolbar.export.prism_file"), "ui.export.archive.open", false, json!({}), None),
            ]);
        BandItemSpec::flat(make_ui_action(
            ctx.app,
            Tier2ActionInput::new(
                "toolbar.export_figure",
                IconId::Export,
                tr(locale, "toolbar.export_svg"),
                "ui.export.figure.open",
                ctx.modal_enabled,
            )
            .params(json!({ "dpi": ctx.layout_dpi }))
            .primary(true),
        ))
        .split_with(fig_opts)
    } else {
        let mut opts = Vec::new();
        let default_cmd = if matches!(ctx.context, Tier2SheetContext::ResultSheet) {
            opts.push(b.cmd_opt(
                "toolbar.export.res_csv",
                tr(locale, "menu.file.export_results_csv"),
                "ui.export.resultsCsv.open",
                false,
                json!({}),
                None,
            ));
            opts.push(b.cmd_opt(
                "toolbar.export.res_json",
                tr(locale, "menu.file.export_results_json"),
                "analysis.exportJson",
                false,
                json!({}),
                None,
            ));
            opts.push(b.cmd_opt(
                "toolbar.export.report",
                tr(locale, "menu.file.save_methods_report"),
                "result.generateReport",
                false,
                json!({}),
                None,
            ));
            "ui.export.resultsCsv.open"
        } else {
            opts.push(b.cmd_opt(
                "toolbar.export.csv",
                tr(locale, "menu.file.export_data_table_csv"),
                "ui.export.tableCsv.open",
                false,
                json!({}),
                None,
            ));
            if matches!(ctx.context, Tier2SheetContext::DataStructured | Tier2SheetContext::DataMultipleVariables) {
                "ui.export.tableCsv.open"
            } else {
                ""
            }
        };
        opts.push(b.cmd_opt(
            "toolbar.export.all_csv",
            tr(locale, "menu.file.export_all_tables_csv"),
            "ui.export.allTablesCsv.open",
            false,
            json!({}),
            None,
        ));
        opts.push(b.cmd_opt("toolbar.export.pzfx", tr(locale, "toolbar.export.pzfx_file"), "ui.export.pzfx.open", false, json!({}), None));
        opts.push(b.cmd_opt("toolbar.export.prism", tr(locale, "toolbar.export.prism_file"), "ui.export.archive.open", false, json!({}), None));

        let (export_enabled, export_reason) = match ctx.context {
            Tier2SheetContext::EmptyWorkspace => (false, Some(tr(locale, "tooltip.disabled.need_sheet"))),
            Tier2SheetContext::InfoSheet => (false, Some(tr(locale, "tooltip.disabled.select_command_sheet"))),
            _ => (true, None),
        };
        let export_opts = b
            .ui_act_with(
                "toolbar.export.options",
                IconId::ExportTable,
                tr(locale, "toolbar.export_options"),
                "",
                UiActOpts::enabled(export_enabled).reason(export_reason),
            )
            .with_dropdown(opts);
        b.ui_act_with(
            "toolbar.export",
            IconId::ExportTable,
            tr(locale, "menu.file.export"),
            default_cmd,
            UiActOpts::enabled(export_enabled).reason(export_reason),
        )
        .split_with(export_opts)
    };

    let preflight = b.ui_act_with(
        "toolbar.preflight",
        IconId::SealCheck,
        tr(locale, "toolbar.preflight"),
        "ui.canvas.preflight",
        UiActOpts::enabled(is_canvas).reason(need_canvas),
    );
    let (print_enabled, print_reason) = match ctx.context {
        Tier2SheetContext::EmptyWorkspace => (false, Some(tr(locale, "tooltip.disabled.need_sheet"))),
        Tier2SheetContext::InfoSheet => (false, Some(tr(locale, "tooltip.disabled.select_command_sheet"))),
        _ => (true, None),
    };
    let mut print_opts = vec![b.cmd_opt("toolbar.print.dialog", tr(locale, "toolbar.print"), "ui.print.open", false, json!({}), None)];
    if is_canvas {
        print_opts.push(b.cmd_opt("toolbar.print.preflight", tr(locale, "toolbar.preflight"), "ui.canvas.preflight", false, json!({}), None));
        print_opts.push(b.cmd_opt(
            "toolbar.print.export_pdf",
            tr(locale, "toolbar.export_svg"),
            "ui.export.figure.open",
            false,
            json!({ "dpi": ctx.layout_dpi }),
            None,
        ));
    } else if matches!(ctx.context, Tier2SheetContext::ResultSheet) {
        print_opts.push(b.cmd_opt(
            "toolbar.print.report",
            tr(locale, "menu.file.save_methods_report"),
            "result.generateReport",
            false,
            json!({}),
            None,
        ));
    }
    let print_trigger = b
        .ui_act_with(
            "toolbar.print.options",
            IconId::Printer,
            tr(locale, "toolbar.print_options"),
            "",
            UiActOpts::enabled(print_enabled).reason(print_reason),
        )
        .with_dropdown(print_opts);
    let print_split = b
        .ui_act_with(
            "toolbar.print",
            IconId::Printer,
            tr(locale, "toolbar.print"),
            "ui.print.open",
            UiActOpts::enabled(print_enabled).reason(print_reason),
        )
        .split_with(print_trigger);

    let cvd_btn = b
        .ui_act_with(
            "toolbar.preview_filter",
            IconId::Eye,
            tr(locale, "toolbar.preview_filter"),
            "",
            UiActOpts::enabled(is_canvas).reason(need_canvas),
        )
        .with_dropdown(vec![
            b.cmd_opt(
                "toolbar.cvd.normal",
                tr(locale, "status.preview_filter.item.normal"),
                "ui.previewFilter.set",
                false,
                json!({ "filter": "normal" }),
                None,
            ),
            b.cmd_opt(
                "toolbar.cvd.deut",
                tr(locale, "status.preview_filter.item.deuteranopia"),
                "ui.previewFilter.set",
                false,
                json!({ "filter": "deuteranopia" }),
                None,
            ),
            b.cmd_opt(
                "toolbar.cvd.prot",
                tr(locale, "status.preview_filter.item.protanopia"),
                "ui.previewFilter.set",
                false,
                json!({ "filter": "protanopia" }),
                None,
            ),
            b.cmd_opt(
                "toolbar.cvd.trit",
                tr(locale, "status.preview_filter.item.tritanopia"),
                "ui.previewFilter.set",
                false,
                json!({ "filter": "tritanopia" }),
                None,
            ),
            b.cmd_opt(
                "toolbar.cvd.gray",
                tr(locale, "status.preview_filter.item.grayscale"),
                "ui.previewFilter.set",
                false,
                json!({ "filter": "grayscale" }),
                None,
            ),
        ]);
    let group_icon = if is_canvas { IconId::Export } else { IconId::ExportTable };
    CaptionedGroupDef::grid(
        CaptionedGroupId::Export,
        "toolbar.group.export",
        tr(locale, "menu.file.export").to_owned(),
        group_icon,
        [vec![primary_export, preflight], vec![print_split, cvd_btn]],
    )
}

/// `Pane` (`2×2`, Neutral):
/// - Row 0: `Navigator`, `Inspector`
/// - Row 1: `Family`, `Split ▾`
fn pane_group(ctx: &GroupBuildCtx<'_>) -> CaptionedGroupDef {
    let b = &ctx.b;
    let locale = ctx.locale;
    let app = ctx.app;
    let doc = app.document();
    let has_sheets = doc.total_sheet_count() > 0;
    let nav_open = has_sheets && app.nav.navigator_open && !ctx.live.leading_collapsed_rail;
    let insp_open = has_sheets && app.nav.inspector_open && !ctx.live.trailing_collapsed_rail;
    let family_open = has_sheets && app.family_open && !ctx.live.leading_collapsed_rail;
    let nav_btn = b
        .ui_act("toolbar.pane_navigator", IconId::SidebarSimple, tr(locale, "cmd.ui.navigator.toggle"), "ui.navigator.toggle", true, false)
        .with_active_fill(nav_open);
    let insp_btn = b
        .ui_act("toolbar.pane_inspector", IconId::SidebarRight, tr(locale, "cmd.ui.inspector.toggle"), "ui.inspector.toggle", true, false)
        .with_active_fill(insp_open);
    let family_btn = b
        .ui_act("toolbar.pane_family", IconId::TreeStructure, tr(locale, "cmd.ui.family.toggle"), "ui.family.toggle", true, false)
        .with_active_fill(family_open);
    let split_enabled = doc.total_sheet_count() > 0;
    let split_reason = (!split_enabled).then(|| tr(locale, "toolbar.split.empty_disabled_reason"));
    let mut split_btn = b
        .ui_act_with(
            "toolbar.split",
            IconId::SquareSplitHorizontal,
            tr(locale, "toolbar.split"),
            "ui.split.toggle",
            UiActOpts::enabled(split_enabled).reason(split_reason),
        )
        .with_active_fill(app.split.enabled);
    split_btn.opens_split_menu = true;
    CaptionedGroupDef::grid(
        CaptionedGroupId::Pane,
        "toolbar.group.pane",
        tr(locale, "toolbar.group.pane").to_owned(),
        IconId::SquareSplitHorizontal,
        [vec![nav_btn, insp_btn], vec![family_btn, split_btn]],
    )
}

fn help_group(ctx: &GroupBuildCtx<'_>) -> CaptionedGroupDef {
    let b = &ctx.b;
    let locale = ctx.locale;
    let mut feedback_opt = b.cmd_opt("toolbar.help.feedback", tr(locale, "menu.help.feedback"), "app.feedback", false, json!({}), None);
    feedback_opt.tooltip = crate::GITHUB_FEEDBACK_URL.to_owned();
    let mut help_opts = vec![
        b.cmd_opt("toolbar.help.cite", tr(locale, "menu.help.cite"), "app.cite", false, json!({}), None),
        b.cmd_opt("toolbar.help.manual", tr(locale, "cmd.app.manual"), "app.manual", false, json!({}), None),
        feedback_opt,
    ];
    if !ctx.host_draws_menu_bar {
        help_opts.push(b.cmd_opt("toolbar.help.about", tr(locale, "menu.help.about"), "app.about", false, json!({}), None));
    }
    let help_btn = b.ui_act("toolbar.help", IconId::Question, tr(locale, "menu.help"), "", true, false).with_dropdown(help_opts);
    CaptionedGroupDef::grid(
        CaptionedGroupId::Help,
        "toolbar.group.help",
        tr(locale, "menu.help").to_owned(),
        IconId::Question,
        [vec![help_btn], vec![]],
    )
}

pub(super) fn size_dropdown_btn(ctx: &GroupBuildCtx<'_>) -> BandItemSpec {
    let b = &ctx.b;
    let locale = ctx.locale;
    let stage_visible = !ctx.live.is_stage_hidden(ctx.app);
    let can_resize = stage_visible && ctx.live.ui_command_enabled(ctx.app, "ui.canvas.applyPreset");
    let preset_opts = submenu_variants_for_command("ui.canvas.applyPreset")
        .unwrap_or(&[])
        .iter()
        .map(|&(fallback, var)| {
            let lbl = localized_submenu_variant_label(locale, "ui.canvas.applyPreset", var, fallback);
            b.cmd_opt(&format!("toolbar.canvas_size.{var}"), lbl, "ui.canvas.applyPreset", false, json!({}), Some(var))
        })
        .collect();
    b.ui_act("toolbar.canvas_size", IconId::Ruler, tr(locale, "toolbar.size"), "", can_resize, false).with_dropdown(preset_opts)
}

pub(super) fn sort_dropdown_btn(ctx: &GroupBuildCtx<'_>) -> BandItemSpec {
    let b = &ctx.b;
    let locale = ctx.locale;
    let stage_visible = !ctx.live.is_stage_hidden(ctx.app);
    let sort_enabled = stage_visible && !ctx.active_frozen && crate::menus::tooltips::sort_rows_disabled_reason(ctx.app.document()).is_none();
    let reason = (!sort_enabled).then(|| {
        if !stage_visible { tr(locale, "toolbar.command_unavailable") } else { command_disabled_reason_for_app(ctx.app, "ui.table.sortRowsAsc") }
    });
    b.ui_act_with("toolbar.sort", IconId::SortAz, tr(locale, "toolbar.sort"), "", UiActOpts::enabled(sort_enabled).reason(reason)).with_dropdown(
        vec![
            b.cmd_opt("toolbar.sort.asc", tr(locale, "cmd.ui.table.sortRowsAsc"), "ui.table.sortRowsAsc", false, json!({}), None),
            b.cmd_opt("toolbar.sort.desc", tr(locale, "cmd.ui.table.sortRowsDesc"), "ui.table.sortRowsDesc", false, json!({}), None),
            b.cmd_opt("toolbar.sort.titles", tr(locale, "cmd.ui.table.sortByRowTitles"), "ui.table.sortByRowTitles", false, json!({}), None),
        ],
    )
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, GraphSheet, ProjectDocument, ResultSheet, SheetId,
        TableArchetype,
    };
    use curvebook_engine::Session;

    use crate::UiApp;
    use crate::egui_shell::top_chrome::TopChromeLiveViews;
    use crate::egui_shell::top_chrome::tier2_groups::{RibbonZonesInput, collect_ribbon_zones};

    fn toolbar_paste_enabled(app: &UiApp) -> bool {
        let zones = collect_ribbon_zones(RibbonZonesInput {
            app,
            modal_enabled: true,
            has_pending_edit: false,
            host_draws_menu_bar: false,
            layout_dpi: 300,
            live: TopChromeLiveViews::default(),
            include_compact_help: false,
        });
        for group in zones.iter_all() {
            for item in group.rows.iter().flatten() {
                if item.action.widget_id == "toolbar.paste" {
                    return item.action.enabled;
                }
            }
        }
        panic!("toolbar.paste button not found in tier2 groups");
    }

    #[test]
    fn toolbar_paste_matches_edit_paste_enablement_across_sheet_kinds_cb1963() {
        let mut doc = ProjectDocument::default();
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).expect("col");
        let ds = DataSheet::new("d1", "Data 1", TableArchetype::Column(col)).expect("ds");
        let gs = GraphSheet::new_uninitialized_for_data("g1", &ds).expect("gs");
        doc.add_data_sheet(ds).expect("add ds");
        let spec = AnalysisSpec::new("r1", "d1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
        let rs = ResultSheet::new(spec).expect("rs");
        doc.add_result_sheet(rs).expect("add rs");
        doc.add_graph_sheet(gs).expect("add gs");

        doc.select_in_navigator(&SheetId::new("d1")).expect("select d1");
        let mut app = UiApp::from_session(Session::from_document(doc));
        assert!(toolbar_paste_enabled(&app), "toolbar.paste must be enabled on unfrozen DataSheet");

        app.execute_command("sheet.select", serde_json::json!({ "sheet_id": "r1" })).expect("select r1");
        assert!(!toolbar_paste_enabled(&app), "toolbar.paste must be disabled on ResultSheet");

        app.execute_command("sheet.select", serde_json::json!({ "sheet_id": "g1" })).expect("select g1");
        assert!(toolbar_paste_enabled(&app), "toolbar.paste must be enabled on unfrozen GraphSheet");

        app.execute_command("sheet.select", serde_json::json!({ "sheet_id": "d1" })).expect("select d1");
        app.execute_command("sheet.freeze", serde_json::json!({ "sheet_id": "d1" })).expect("freeze d1");
        assert!(!toolbar_paste_enabled(&app), "toolbar.paste must be disabled on frozen DataSheet");
    }

    #[test]
    fn toolbar_help_feedback_tooltip_displays_allowlisted_github_url() {
        let app = UiApp::new();
        let zones = collect_ribbon_zones(RibbonZonesInput {
            app: &app,
            modal_enabled: true,
            has_pending_edit: false,
            host_draws_menu_bar: false,
            layout_dpi: 300,
            live: TopChromeLiveViews::default(),
            include_compact_help: true,
        });
        let feedback = zones
            .iter_all()
            .flat_map(|g| g.rows.iter().flatten())
            .flat_map(|item| item.dropdown_items.iter())
            .find(|opt| opt.widget_id == "toolbar.help.feedback")
            .expect("toolbar.help.feedback option in Help group");
        assert_eq!(feedback.tooltip, crate::GITHUB_FEEDBACK_URL);
    }
}
