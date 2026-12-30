//! Row and column-header context menus and clipboard/exclusion actions for the multi-archetype data grid.

use curvebook_doc::{DataSheet, LinkedDataRegion, TableArchetype, VariableSource};
use curvebook_tools::GridCellCoord;
use egui::{Id, Ui};
use serde_json::json;

use crate::UiApp;
use crate::grid_view::linked_region_for_cell_subcol;
use crate::i18n::tr;

use super::super::super::ui_kit::{ActionMenuEntry, ActionMenuItem, ActionMenuSpec, action_menu_popup};
use super::super::super::{PendingUiIntents, UiIntent};
use super::super::headers::row_title_at;
use super::super::linked_regions::open_link_popover;
use super::super::shared::{ColHeaderSortTarget, ContextCellTarget, GridContextMenuKind, MultiGridCtx, MultiGridFrameState};
use super::super::shortcuts::{
    clear_x_clipboard_cache, copy_x_range_to_clipboard, first_linked_region_in_selection, push_exclude_selection_intent,
    push_x_cell_text_paste_intents, push_x_range_clear_intents, push_x_range_exclude_intent, read_clipboard_text_for_x_paste, resolve_grid_selection,
};

fn find_linked_graph_for_data_sheet<'a>(app: &'a UiApp, ds_id: &curvebook_doc::SheetId) -> Option<&'a curvebook_doc::GraphSheet> {
    let doc = app.document();
    if let Some(active) = doc.active_sheet_id.as_ref().and_then(|id| doc.graph_sheet(id))
        && (active.spec.primary_source_sheet_id == *ds_id
            || doc.result_sheet(&active.spec.primary_source_sheet_id).is_some_and(|r| r.analysis.source_sheet_id.as_ref() == Some(ds_id)))
    {
        return Some(active);
    }
    doc.graph_sheets.iter().find(|g| g.spec.primary_source_sheet_id == *ds_id).or_else(|| {
        doc.graph_sheets
            .iter()
            .find(|g| doc.result_sheet(&g.spec.primary_source_sheet_id).is_some_and(|r| r.analysis.source_sheet_id.as_ref() == Some(ds_id)))
    })
}

fn row_title_or_default(ds: &DataSheet, row: usize) -> String {
    let raw = row_title_at(&ds.archetype, row);
    if raw.trim().is_empty() { format!("Row {}", row + 1) } else { raw }
}

pub(super) fn render_row_context_menu_popup(ui: &mut Ui, mctx: &MultiGridCtx<'_>, fstate: &mut MultiGridFrameState<'_>) {
    let app = mctx.app;
    let ds = mctx.ds;
    let tokens = mctx.tokens;
    let Some(ctx_menu) = fstate.state.context_menu.clone() else { return };
    if mctx.blocked {
        fstate.state.context_menu = None;
        return;
    }
    let (pos, row, cell_ctx) = match ctx_menu.kind {
        GridContextMenuKind::RowCell { row, cell } => (ctx_menu.pos, row, cell),
        GridContextMenuKind::ColumnHeader { target, header_label } => {
            render_col_header_context_menu_popup(ui, mctx, fstate, ctx_menu.pos, target, &header_label);
            return;
        }
    };
    let selected_x_bounds = fstate.aux.selected_x_bounds();
    let record_inspect_meta = fstate.state.record_inspect_meta;
    let mut close_menu = false;
    let mut linked_guard_to_open: Option<LinkedDataRegion> = None;
    let meta = &mut *fstate.meta;
    let intents = &mut *fstate.intents;

    let linked_graph = find_linked_graph_for_data_sheet(app, &ds.id);
    let has_graph = linked_graph.is_some();
    let row_override_points: Vec<serde_json::Value> = linked_graph
        .map(|g| {
            g.spec
                .point_overrides
                .iter()
                .filter(|ov| ov.point_index == row)
                .map(|ov| match ov.subcol {
                    Some(sc) => json!({ "series_index": ov.series_index, "point_index": ov.point_index, "subcol": sc }),
                    None => json!({ "series_index": ov.series_index, "point_index": ov.point_index }),
                })
                .collect()
        })
        .unwrap_or_default();

    let is_parts_of_whole = matches!(ds.archetype, TableArchetype::PartsOfWhole(_));
    let at_col_cap = ds.archetype.column_count() >= curvebook_doc::MAX_DATA_SETS;
    let right_clicked_x = cell_ctx.is_some_and(|t| t.is_x);
    let target_dup_col = cell_ctx
        .filter(|t| !t.is_x)
        .map(|t| t.col)
        .or_else(|| app.grid.active_cell_for_sheet(&ds.id).map(|c| c.col))
        .unwrap_or(0)
        .min(ds.archetype.column_count().saturating_sub(1));
    let unequal_nested_units = nested_group_has_unequal_units(ds, target_dup_col);
    let dup_enabled = !ds.frozen && !right_clicked_x && ds.archetype.column_count() > 0 && !is_parts_of_whole && !at_col_cap && !unequal_nested_units;
    let dup_disabled_reason = if ds.frozen {
        Some("Data sheet is frozen (read-only).")
    } else if right_clicked_x {
        Some("Right-click a data column cell (not X/Time) to duplicate.")
    } else if is_parts_of_whole {
        Some("Parts-of-Whole tables contain a single column.")
    } else if at_col_cap {
        Some("Maximum data column limit reached.")
    } else if ds.archetype.column_count() == 0 {
        Some("No data columns available to duplicate.")
    } else if unequal_nested_units {
        Some("Nested group biological unit count differs from Group 1 and cannot be duplicated.")
    } else {
        None
    };

    let mv_calc_target = cell_ctx.filter(|t| !t.is_x).and_then(|t| match &ds.archetype {
        TableArchetype::MultipleVariables(mv) => {
            mv.variables.get(t.col).filter(|v| matches!(v.source, VariableSource::Calculated { .. })).map(|v| (t.col, v.title.as_str()))
        }
        _ => None,
    });
    let mv_calc_target_col = mv_calc_target.map(|(col, _)| col);
    let mv_unlink_label = mv_calc_target.map(|(_, title)| format!("{} ({title})", tr(mctx.locale, "cmd.table.unlinkCalculatedVariable")));

    let paste_transpose_on_x = right_clicked_x || (cell_ctx.is_none() && selected_x_bounds.is_some());
    let paste_transpose_reason = if ds.frozen {
        Some("Data sheet is frozen (read-only).")
    } else if paste_transpose_on_x {
        Some("Paste Transpose is not supported on X/Time columns.")
    } else {
        None
    };

    let header_title = match cell_ctx {
        Some(c) if c.is_x => format!("Row {} · X", row + 1),
        Some(c) => {
            let col_lbl = u32::try_from(c.col)
                .ok()
                .filter(|&i| i < 26)
                .and_then(|i| char::from_u32(u32::from(b'A') + i))
                .map_or_else(|| format!("Col {}", c.col + 1), |ch| format!("Col {ch}"));
            format!("Row {} · {col_lbl}", row + 1)
        }
        None => format!("Row {} Actions", row + 1),
    };
    let paste_transpose_lbl = tr(mctx.locale, "grid.ctx.paste_transpose");
    let shortcut_hint = |cmd_id: &str| -> Option<String> {
        mctx.app.shortcuts.active_combo(cmd_id).filter(|s| !s.is_empty()).map(crate::menus::format_shortcut_for_platform)
    };
    let exclude_sc = shortcut_hint("table.excludeCells");
    let cut_sc = shortcut_hint("edit.cut");
    let copy_sc = shortcut_hint("edit.copy");
    let paste_sc = shortcut_hint("edit.paste");

    let mut entries: Vec<ActionMenuEntry<'_>> = Vec::with_capacity(18);
    let mut entry_wids: Vec<Option<(&'static str, bool)>> = Vec::with_capacity(18);
    let push_sep = |entries: &mut Vec<ActionMenuEntry<'_>>, wids: &mut Vec<Option<(&'static str, bool)>>| {
        entries.push(ActionMenuEntry::Separator);
        wids.push(None);
    };
    fn push_item<'a>(
        entries: &mut Vec<ActionMenuEntry<'a>>,
        wids: &mut Vec<Option<(&'static str, bool)>>,
        wid: &'static str,
        item: ActionMenuItem<'a>,
    ) {
        wids.push(Some((wid, item.enabled)));
        entries.push(ActionMenuEntry::Item(item));
    }

    entries.push(ActionMenuEntry::Header(&header_title));
    entry_wids.push(None);
    push_sep(&mut entries, &mut entry_wids);

    // Group 1: Graph point styling
    let style_points_available = linked_graph.is_some_and(|g| !resolve_style_points_for_graph(ds, g, row, cell_ctx).is_empty());
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.style_points",
        ActionMenuItem::menu_item("grid.ctx.style_points", "Style Selected Points on Graph")
            .command_id(Some("ui.formatPoints.open"))
            .enabled(style_points_available)
            .disabled_reason(if !has_graph {
                Some("No graph linked to this data table yet.")
            } else if !style_points_available {
                Some("This column is not plotted on the linked graph.")
            } else {
                None
            }),
    );
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.show_row_titles",
        ActionMenuItem::menu_item("grid.ctx.show_row_titles", "Show Row Titles on Graph")
            .command_id(Some("graph.addAnnotation"))
            .enabled(has_graph)
            .disabled_reason((!has_graph).then_some("No graph linked to this data table yet.")),
    );
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.reset_style",
        ActionMenuItem::menu_item("grid.ctx.reset_style", "Reset to Dataset Style")
            .command_id(Some("graph.formatSelectedPoints"))
            .enabled(has_graph && !row_override_points.is_empty())
            .disabled_reason(if !has_graph {
                Some("No graph linked to this data table yet.")
            } else if row_override_points.is_empty() {
                Some("No per-point style overrides exist on this row.")
            } else {
                None
            }),
    );

    // Group 2: Exclusions
    push_sep(&mut entries, &mut entry_wids);
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.exclude",
        ActionMenuItem::menu_item("grid.ctx.exclude", "Exclude Selected")
            .command_id(Some("table.excludeCells"))
            .shortcut(exclude_sc.as_deref())
            .enabled(!ds.frozen)
            .disabled_reason(ds.frozen.then_some("Data sheet is frozen (read-only).")),
    );
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.exclude_reason",
        ActionMenuItem::menu_item("grid.ctx.exclude_reason", "Exclude with Reason")
            .command_id(Some("ui.grid.excludeWithReason"))
            .enabled(!ds.frozen)
            .disabled_reason(ds.frozen.then_some("Data sheet is frozen (read-only).")),
    );

    // Group 3: Clipboard
    push_sep(&mut entries, &mut entry_wids);
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.cut",
        ActionMenuItem::menu_item("grid.ctx.cut", "Cut Selection")
            .command_id(Some("edit.cut"))
            .shortcut(cut_sc.as_deref())
            .enabled(!ds.frozen)
            .disabled_reason(ds.frozen.then_some("Data sheet is frozen (read-only).")),
    );
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.copy",
        ActionMenuItem::menu_item("grid.ctx.copy", "Copy Selection").command_id(Some("edit.copy")).shortcut(copy_sc.as_deref()),
    );
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.paste",
        ActionMenuItem::menu_item("grid.ctx.paste", "Paste Here")
            .command_id(Some("edit.paste"))
            .shortcut(paste_sc.as_deref())
            .enabled(!ds.frozen)
            .disabled_reason(ds.frozen.then_some("Data sheet is frozen (read-only).")),
    );
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.paste_transpose",
        ActionMenuItem::menu_item("grid.ctx.paste_transpose", paste_transpose_lbl)
            .command_id(Some("table.pasteTranspose"))
            .enabled(!ds.frozen && !paste_transpose_on_x)
            .disabled_reason(paste_transpose_reason),
    );

    // Group 4: Row & column structure
    push_sep(&mut entries, &mut entry_wids);
    let reverse_disabled_reason = crate::menus::tooltips::sort_rows_disabled_reason_for_sheet(ds);
    let can_delete_rows = !ds.frozen && ds.archetype.row_count() >= 1;
    let delete_rows_disabled_reason = if ds.frozen {
        Some("Data sheet is frozen (read-only).")
    } else if ds.archetype.row_count() == 0 {
        Some("No rows available to delete.")
    } else {
        None
    };
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.insert_rows",
        ActionMenuItem::menu_item("grid.ctx.insert_rows", tr(mctx.locale, "grid.ctx.insert_rows"))
            .command_id(Some("table.insertRows"))
            .enabled(!ds.frozen)
            .disabled_reason(ds.frozen.then_some("Data sheet is frozen (read-only).")),
    );
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.delete_rows",
        ActionMenuItem::menu_item("grid.ctx.delete_rows", tr(mctx.locale, "grid.ctx.delete_rows"))
            .command_id(Some("table.deleteRows"))
            .enabled(can_delete_rows)
            .disabled_reason(delete_rows_disabled_reason),
    );
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.reverse_rows",
        ActionMenuItem::menu_item("grid.ctx.reverse_rows", tr(mctx.locale, "cmd.ui.table.reverseRows"))
            .command_id(Some("table.reverseRows"))
            .enabled(reverse_disabled_reason.is_none())
            .disabled_reason(reverse_disabled_reason),
    );
    push_item(
        &mut entries,
        &mut entry_wids,
        "grid.ctx.fill_series",
        ActionMenuItem::menu_item("grid.ctx.fill_series", tr(mctx.locale, "cmd.ui.table.fillSeries.open"))
            .command_id(Some("ui.table.fillSeries.open"))
            .enabled(!ds.frozen)
            .disabled_reason(ds.frozen.then_some("Data sheet is frozen (read-only).")),
    );
    if cell_ctx.is_some() || mv_unlink_label.is_some() {
        push_sep(&mut entries, &mut entry_wids);
        if cell_ctx.is_some() {
            let del_col_enabled = !ds.frozen && !right_clicked_x && ds.archetype.column_count() >= 2 && !is_parts_of_whole;
            let del_col_disabled_reason = if ds.frozen {
                Some("Data sheet is frozen (read-only).")
            } else if right_clicked_x {
                Some("Right-click a data column cell (not X/Time) to delete a column.")
            } else if is_parts_of_whole {
                Some("Parts-of-Whole tables require at least one column.")
            } else if ds.archetype.column_count() < 2 {
                Some("A data table must retain at least one column.")
            } else {
                None
            };
            push_item(
                &mut entries,
                &mut entry_wids,
                "grid.ctx.duplicate_column",
                ActionMenuItem::menu_item("grid.ctx.duplicate_column", tr(mctx.locale, "cmd.table.duplicateColumn"))
                    .command_id(Some("table.duplicateColumn"))
                    .enabled(dup_enabled)
                    .disabled_reason(dup_disabled_reason),
            );
            push_item(
                &mut entries,
                &mut entry_wids,
                "grid.ctx.delete_column",
                ActionMenuItem::menu_item("grid.ctx.delete_column", tr(mctx.locale, "grid.ctx.delete_column"))
                    .command_id(Some("table.deleteColumns"))
                    .enabled(del_col_enabled)
                    .disabled_reason(del_col_disabled_reason),
            );
        }
        if let Some(ref unlink_lbl) = mv_unlink_label {
            push_item(
                &mut entries,
                &mut entry_wids,
                "grid.ctx.unlink_calculated",
                ActionMenuItem::menu_item("grid.ctx.unlink_calculated", unlink_lbl.as_str())
                    .command_id(Some("table.unlinkCalculatedVariable"))
                    .enabled(!ds.frozen)
                    .disabled_reason(ds.frozen.then_some("Data sheet is frozen (read-only).")),
            );
        }
    }

    let out = action_menu_popup(
        ui.ctx(),
        tokens,
        record_inspect_meta.then_some(meta),
        ActionMenuSpec::context(Id::unique(("grid_ctx_menu", ds.id.as_str())), "popup.grid.ctx", "Row Actions", pos),
        &entries,
    );

    if let Some(hit) = out.clicked_entry
        && let Some(Some((wid, enabled))) = entry_wids.get(hit)
        && *enabled
    {
        linked_guard_to_open = dispatch_row_context_menu_click(
            ui,
            wid,
            &RowCtxDispatch {
                app,
                ds,
                row,
                cell_ctx,
                selected_x_bounds,
                linked_graph,
                row_override_points: &row_override_points,
                mv_calc_target_col,
            },
            intents,
        );
        close_menu = true;
    }

    if close_menu || out.dismissed {
        fstate.state.context_menu = None;
    }
    if let Some(reg) = linked_guard_to_open {
        open_link_popover(fstate.state, &reg, mctx.locale);
        ui.ctx().request_repaint();
    }
}

struct RowCtxDispatch<'a> {
    app: &'a UiApp,
    ds: &'a DataSheet,
    row: usize,
    cell_ctx: Option<ContextCellTarget>,
    selected_x_bounds: Option<(usize, usize, usize, usize)>,
    linked_graph: Option<&'a curvebook_doc::GraphSheet>,
    row_override_points: &'a [serde_json::Value],
    mv_calc_target_col: Option<usize>,
}

fn resolve_style_points_for_graph(
    ds: &DataSheet,
    graph: &curvebook_doc::GraphSheet,
    row: usize,
    cell_ctx: Option<ContextCellTarget>,
) -> Vec<serde_json::Value> {
    if let Some(tgt) = cell_ctx
        && !tgt.is_x
    {
        let Some(series_index) = crate::modal_predicates::resolve_graph_series_index_for_column(graph, &ds.id, tgt.col) else {
            return Vec::new();
        };
        let subcol_count = crate::grid_view::data_set_subcolumn_count(&ds.archetype, tgt.col);
        let mut pt = json!({ "series_index": series_index, "point_index": row });
        if subcol_count > 1
            && let Some(map) = pt.as_object_mut()
        {
            map.insert(String::from("subcol"), json!(tgt.subcol));
        }
        return vec![pt];
    }
    if let Some(series_index) = graph.spec.series.iter().position(|s| s.source_sheet_id == ds.id) {
        vec![json!({ "series_index": series_index, "point_index": row })]
    } else if !graph.spec.series.is_empty() {
        vec![json!({ "series_index": 0, "point_index": row })]
    } else {
        Vec::new()
    }
}

fn dispatch_row_context_menu_click(ui: &Ui, wid: &str, d: &RowCtxDispatch<'_>, intents: &mut PendingUiIntents) -> Option<LinkedDataRegion> {
    let &RowCtxDispatch { app, ds, row, cell_ctx, selected_x_bounds, linked_graph, row_override_points, mv_calc_target_col } = d;
    match wid {
        "grid.ctx.style_points" => {
            if let Some(g) = linked_graph {
                let points = resolve_style_points_for_graph(ds, g, row, cell_ctx);
                if !points.is_empty() {
                    intents.push_ui("ui.formatPoints.open", json!({ "sheet_id": g.id.as_str(), "points": points }));
                }
            }
        }
        "grid.ctx.show_row_titles" => {
            if let Some(g) = linked_graph {
                let text = row_title_or_default(ds, row);
                #[allow(clippy::cast_precision_loss)]
                let x_pt = 72.0 + f64::from((row % 3) as u32) * 124.0;
                #[allow(clippy::cast_precision_loss)]
                let y_pt = 48.0 + f64::from((row / 3) as u32) * 30.0;
                intents.push_engine(
                    "graph.addAnnotation",
                    json!({
                        "sheet_id": g.id.as_str(),
                        "kind": "text",
                        "text": text,
                        "x_pt": x_pt,
                        "y_pt": y_pt,
                    }),
                );
            }
        }
        "grid.ctx.reset_style" => {
            if let Some(g) = linked_graph
                && !row_override_points.is_empty()
            {
                intents.push_engine(
                    "graph.formatSelectedPoints",
                    json!({
                        "sheet_id": g.id.as_str(),
                        "mode": "clear",
                        "points": row_override_points,
                    }),
                );
            }
        }
        "grid.ctx.exclude" => {
            return handle_grid_ctx_exclude(app, ds, row, cell_ctx, selected_x_bounds, intents);
        }
        "grid.ctx.exclude_reason" => intents.push_ui("ui.grid.excludeWithReason", json!({ "sheet_id": ds.id.as_str() })),
        "grid.ctx.cut" => {
            return handle_grid_ctx_cut(ui, app, ds, cell_ctx, selected_x_bounds, intents);
        }
        "grid.ctx.copy" => {
            if let Some(tgt) = cell_ctx
                && tgt.is_x
            {
                if let Some((r0, r1, s0, s1)) = selected_x_bounds
                    && (r0..=r1).contains(&tgt.row)
                    && (s0..=s1).contains(&tgt.subcol)
                {
                    let _ = copy_x_range_to_clipboard(ui, app, ds, r0, r1, s0, s1);
                } else {
                    let _ = copy_x_range_to_clipboard(ui, app, ds, tgt.row, tgt.row, tgt.subcol, tgt.subcol);
                }
            } else if cell_ctx.is_none()
                && let Some((xr0, xr1, xs0, xs1)) = selected_x_bounds
            {
                let _ = copy_x_range_to_clipboard(ui, app, ds, xr0, xr1, xs0, xs1);
            } else {
                ensure_sheet_selected_for_ctx(app, ds, intents);
                ensure_data_ctx_cell_selected(app, ds, cell_ctx, intents);
                clear_x_clipboard_cache(ui);
                intents.push(UiIntent::GridCopySelection);
            }
        }
        "grid.ctx.paste" => {
            if let Some(tgt) = cell_ctx
                && tgt.is_x
            {
                let (xr, xs) = match selected_x_bounds {
                    Some((r0, r1, s0, s1)) if (r0..=r1).contains(&tgt.row) && (s0..=s1).contains(&tgt.subcol) => (r0, s0),
                    _ => (tgt.row, tgt.subcol),
                };
                if let Some(clip) = read_clipboard_text_for_x_paste(ui, app) {
                    push_x_cell_text_paste_intents(app, ds, xr, xs, &clip, intents);
                } else {
                    ensure_sheet_selected_for_ctx(app, ds, intents);
                    intents.push(UiIntent::GridPasteFromClipboard { start_coord: None });
                }
            } else if cell_ctx.is_none()
                && let Some((xr0, _, xs0, _)) = selected_x_bounds
            {
                if let Some(clip) = read_clipboard_text_for_x_paste(ui, app) {
                    push_x_cell_text_paste_intents(app, ds, xr0, xs0, &clip, intents);
                } else {
                    ensure_sheet_selected_for_ctx(app, ds, intents);
                    intents.push(UiIntent::GridPasteFromClipboard { start_coord: None });
                }
            } else {
                ensure_sheet_selected_for_ctx(app, ds, intents);
                let (linked_coord, start_coord) = resolve_ctx_data_paste_anchor(app, ds, cell_ctx, None);
                if let Some(c) = linked_coord
                    && let Some(reg) = linked_region_for_cell_subcol(ds, c.row, c.col, c.subcol)
                {
                    return Some(reg.clone());
                }
                intents.push(UiIntent::GridPasteFromClipboard { start_coord });
            }
        }
        "grid.ctx.paste_transpose" => {
            let on_x = cell_ctx.is_some_and(|t| t.is_x) || (cell_ctx.is_none() && selected_x_bounds.is_some());
            if !on_x {
                ensure_sheet_selected_for_ctx(app, ds, intents);
                let (linked_coord, start_coord) = resolve_ctx_data_paste_anchor(app, ds, cell_ctx, Some(GridCellCoord::new(row, 0, 0)));
                if let Some(c) = linked_coord
                    && let Some(reg) = linked_region_for_cell_subcol(ds, c.row, c.col, c.subcol)
                {
                    return Some(reg.clone());
                }
                intents.push(UiIntent::GridPasteTransposeFromClipboard { start_coord });
            }
        }
        "grid.ctx.insert_rows" => {
            intents.push_engine("table.insertRows", json!({ "sheet_id": ds.id.as_str(), "at_row": row, "count": 1 }));
        }
        "grid.ctx.delete_rows" => {
            let mut rows_to_delete: Vec<usize> = if let Some(tgt) = cell_ctx.filter(|t| t.is_x)
                && let Some((r0, r1, s0, s1)) = selected_x_bounds
                && (r0..=r1).contains(&tgt.row)
                && (s0..=s1).contains(&tgt.subcol)
            {
                (r0..=r1).collect()
            } else if let Some(sel) = resolve_grid_selection(app, ds)
                && cell_ctx.is_none_or(|t| !t.is_x && sel.contains_coord(GridCellCoord::new(t.row, t.col, t.subcol)))
            {
                let mut rows: Vec<usize> = app.grid.all_selected_coords(ds).into_iter().map(|c| c.row).collect();
                rows.sort_unstable();
                rows.dedup();
                rows
            } else {
                vec![row]
            };
            if rows_to_delete.is_empty() {
                rows_to_delete.push(row);
            }
            intents.push_engine("table.deleteRows", json!({ "sheet_id": ds.id.as_str(), "rows": rows_to_delete }));
        }
        "grid.ctx.reverse_rows" => {
            intents.push_engine("table.reverseRows", json!({ "sheet_id": ds.id.as_str() }));
        }
        "grid.ctx.fill_series" => {
            let mut params = serde_json::Map::new();
            params.insert(String::from("sheet_id"), json!(ds.id.as_str()));
            params.insert(String::from("start_row"), json!(row));
            match cell_ctx {
                Some(t) if t.is_x => {
                    params.insert(String::from("target"), json!("x_column"));
                    params.insert(String::from("subcol"), json!(t.subcol));
                }
                Some(t) => {
                    params.insert(String::from("target"), json!("data_column"));
                    params.insert(String::from("col"), json!(t.col));
                    params.insert(String::from("subcol"), json!(t.subcol));
                }
                None => {
                    params.insert(String::from("target"), json!("row_titles"));
                }
            }
            intents.push_ui("ui.table.fillSeries.open", serde_json::Value::Object(params));
        }
        "grid.ctx.duplicate_column" => {
            if let Some(intent) = build_duplicate_column_intent(app, ds, cell_ctx) {
                intents.push(intent);
            }
        }
        "grid.ctx.delete_column" => {
            if let Some(tgt) = cell_ctx.filter(|t| !t.is_x) {
                intents.push_engine("table.deleteColumns", json!({ "sheet_id": ds.id.as_str(), "col": tgt.col }));
            }
        }
        "grid.ctx.unlink_calculated" => {
            if let Some(col) = mv_calc_target_col {
                intents.push_engine("table.unlinkCalculatedVariable", json!({ "sheet_id": ds.id.as_str(), "col": col }));
            }
        }
        _ => {}
    }
    None
}

pub(super) fn render_col_header_context_menu_popup(
    ui: &mut Ui,
    mctx: &MultiGridCtx<'_>,
    fstate: &mut MultiGridFrameState<'_>,
    pos: egui::Pos2,
    target: ColHeaderSortTarget,
    header_label: &str,
) {
    let ds = mctx.ds;
    let tokens = mctx.tokens;
    let record_inspect_meta = fstate.state.record_inspect_meta;
    let meta = &mut *fstate.meta;
    let intents = &mut *fstate.intents;

    let disabled_reason = crate::menus::tooltips::sort_rows_disabled_reason_for_sheet(ds);
    let sort_enabled = disabled_reason.is_none();
    let sort_asc_lbl = tr(mctx.locale, "grid.col_hdr.sort_asc");
    let sort_desc_lbl = tr(mctx.locale, "grid.col_hdr.sort_desc");
    let reverse_lbl = tr(mctx.locale, "cmd.ui.table.reverseRows");
    let insert_col_lbl = tr(mctx.locale, "cmd.table.insertColumn");
    let dup_col_lbl = tr(mctx.locale, "cmd.table.duplicateColumn");
    let del_col_lbl = tr(mctx.locale, "grid.ctx.delete_column");
    let fill_series_lbl = tr(mctx.locale, "cmd.ui.table.fillSeries.open");
    let row_titles_lbl = tr(mctx.locale, "cmd.ui.view.rowTitles.toggle");
    let row_titles_shown = !mctx.geom.row_titles_collapsed;

    let is_parts_of_whole = matches!(ds.archetype, TableArchetype::PartsOfWhole(_));
    let col_count = ds.archetype.column_count();
    let at_col_cap = col_count >= curvebook_doc::MAX_DATA_SETS;
    let data_col = match target {
        ColHeaderSortTarget::Column { col, .. } => Some(col),
        ColHeaderSortTarget::X { .. } | ColHeaderSortTarget::RowTitle => None,
    };

    let insert_col_enabled = !ds.frozen && !is_parts_of_whole && !at_col_cap;
    let insert_col_reason = if ds.frozen {
        Some("Data sheet is frozen (read-only).")
    } else if is_parts_of_whole {
        Some("Parts-of-Whole tables contain a single column.")
    } else if at_col_cap {
        Some("Maximum data column limit reached.")
    } else {
        None
    };

    let unequal_nested = data_col.is_some_and(|c| nested_group_has_unequal_units(ds, c));
    let dup_col_enabled = !ds.frozen && data_col.is_some() && !is_parts_of_whole && !at_col_cap && !unequal_nested;
    let dup_col_reason = if ds.frozen {
        Some("Data sheet is frozen (read-only).")
    } else if data_col.is_none() {
        Some("Right-click a data column header to duplicate it.")
    } else if is_parts_of_whole {
        Some("Parts-of-Whole tables contain a single column.")
    } else if at_col_cap {
        Some("Maximum data column limit reached.")
    } else if unequal_nested {
        Some("Nested group biological unit count differs from Group 1 and cannot be duplicated.")
    } else {
        None
    };

    let del_col_enabled = !ds.frozen && data_col.is_some() && col_count >= 2 && !is_parts_of_whole;
    let del_col_reason = if ds.frozen {
        Some("Data sheet is frozen (read-only).")
    } else if data_col.is_none() {
        Some("Right-click a data column header to delete it.")
    } else if is_parts_of_whole || col_count < 2 {
        Some("A data table must retain at least one column.")
    } else {
        None
    };

    let mut entries: Vec<ActionMenuEntry<'_>> = Vec::with_capacity(14);
    let mut entry_wids: Vec<Option<(&'static str, bool)>> = Vec::with_capacity(14);
    fn push_col_item<'a>(
        entries: &mut Vec<ActionMenuEntry<'a>>,
        wids: &mut Vec<Option<(&'static str, bool)>>,
        wid: &'static str,
        item: ActionMenuItem<'a>,
    ) {
        wids.push(Some((wid, item.enabled)));
        entries.push(ActionMenuEntry::Item(item));
    }

    entries.push(ActionMenuEntry::Header(header_label));
    entry_wids.push(None);
    entries.push(ActionMenuEntry::Separator);
    entry_wids.push(None);
    push_col_item(
        &mut entries,
        &mut entry_wids,
        "grid.col_hdr.sort_asc",
        ActionMenuItem::menu_item("grid.col_hdr.sort_asc", sort_asc_lbl)
            .command_id(Some("table.sortRows"))
            .enabled(sort_enabled)
            .disabled_reason(disabled_reason),
    );
    push_col_item(
        &mut entries,
        &mut entry_wids,
        "grid.col_hdr.sort_desc",
        ActionMenuItem::menu_item("grid.col_hdr.sort_desc", sort_desc_lbl)
            .command_id(Some("table.sortRows"))
            .enabled(sort_enabled)
            .disabled_reason(disabled_reason),
    );
    push_col_item(
        &mut entries,
        &mut entry_wids,
        "grid.col_hdr.reverse_rows",
        ActionMenuItem::menu_item("grid.col_hdr.reverse_rows", reverse_lbl)
            .command_id(Some("table.reverseRows"))
            .enabled(sort_enabled)
            .disabled_reason(disabled_reason),
    );
    entries.push(ActionMenuEntry::Separator);
    entry_wids.push(None);
    push_col_item(
        &mut entries,
        &mut entry_wids,
        "grid.col_hdr.insert_column",
        ActionMenuItem::menu_item("grid.col_hdr.insert_column", insert_col_lbl)
            .command_id(Some("table.insertColumn"))
            .enabled(insert_col_enabled)
            .disabled_reason(insert_col_reason),
    );
    push_col_item(
        &mut entries,
        &mut entry_wids,
        "grid.col_hdr.duplicate_column",
        ActionMenuItem::menu_item("grid.col_hdr.duplicate_column", dup_col_lbl)
            .command_id(Some("table.duplicateColumn"))
            .enabled(dup_col_enabled)
            .disabled_reason(dup_col_reason),
    );
    push_col_item(
        &mut entries,
        &mut entry_wids,
        "grid.col_hdr.delete_column",
        ActionMenuItem::menu_item("grid.col_hdr.delete_column", del_col_lbl)
            .command_id(Some("table.deleteColumns"))
            .enabled(del_col_enabled)
            .disabled_reason(del_col_reason),
    );
    push_col_item(
        &mut entries,
        &mut entry_wids,
        "grid.col_hdr.fill_series",
        ActionMenuItem::menu_item("grid.col_hdr.fill_series", fill_series_lbl)
            .command_id(Some("ui.table.fillSeries.open"))
            .enabled(!ds.frozen)
            .disabled_reason(ds.frozen.then_some("Data sheet is frozen (read-only).")),
    );
    entries.push(ActionMenuEntry::Separator);
    entry_wids.push(None);
    push_col_item(
        &mut entries,
        &mut entry_wids,
        "grid.col_hdr.toggle_row_titles",
        ActionMenuItem::menu_item("grid.col_hdr.toggle_row_titles", row_titles_lbl)
            .command_id(Some("ui.view.rowTitles.toggle"))
            .icon(Some(super::super::super::ui_kit::ActionMenuIcon::Check(row_titles_shown))),
    );

    let out = action_menu_popup(
        ui.ctx(),
        tokens,
        record_inspect_meta.then_some(meta),
        ActionMenuSpec::context(Id::unique(("grid_col_hdr_ctx_menu", ds.id.as_str())), "popup.grid.col_hdr_ctx", header_label, pos),
        &entries,
    );

    let mut close_menu = false;
    if let Some(hit) = out.clicked_entry
        && let Some(Some((wid, enabled))) = entry_wids.get(hit)
        && *enabled
    {
        match *wid {
            "grid.col_hdr.toggle_row_titles" => {
                let next = !mctx.geom.row_titles_collapsed;
                fstate.state.row_titles_collapsed = next;
                intents.push(UiIntent::SetRowTitlesCollapsed { collapsed: next });
            }
            "grid.col_hdr.sort_asc" | "grid.col_hdr.sort_desc" => {
                let direction = if *wid == "grid.col_hdr.sort_asc" { "asc" } else { "desc" };
                let mut params = serde_json::Map::new();
                params.insert(String::from("sheet_id"), json!(ds.id.as_str()));
                match target {
                    ColHeaderSortTarget::X { subcol } => {
                        params.insert(String::from("by"), json!("x"));
                        if let Some(sc) = subcol {
                            params.insert(String::from("subcol"), json!(sc));
                        }
                    }
                    ColHeaderSortTarget::RowTitle => {
                        params.insert(String::from("by"), json!("row_title"));
                    }
                    ColHeaderSortTarget::Column { col, subcol } => {
                        params.insert(String::from("by"), json!("column"));
                        params.insert(String::from("col"), json!(col));
                        if let Some(sc) = subcol {
                            params.insert(String::from("subcol"), json!(sc));
                        }
                    }
                }
                params.insert(String::from("direction"), json!(direction));
                intents.push_engine("table.sortRows", serde_json::Value::Object(params));
            }
            "grid.col_hdr.reverse_rows" => {
                intents.push_engine("table.reverseRows", json!({ "sheet_id": ds.id.as_str() }));
            }
            "grid.col_hdr.insert_column" => {
                let mut params = serde_json::Map::new();
                params.insert(String::from("sheet_id"), json!(ds.id.as_str()));
                if let Some(col) = data_col {
                    params.insert(String::from("at_col"), json!(col));
                }
                intents.push_engine("table.insertColumn", serde_json::Value::Object(params));
            }
            "grid.col_hdr.duplicate_column" => {
                if let Some(col) = data_col
                    && let Some(intent) = build_duplicate_column_intent_for_col(ds, col)
                {
                    intents.push(intent);
                }
            }
            "grid.col_hdr.delete_column" => {
                if let Some(col) = data_col {
                    intents.push_engine("table.deleteColumns", json!({ "sheet_id": ds.id.as_str(), "col": col }));
                }
            }
            "grid.col_hdr.fill_series" => {
                let mut params = serde_json::Map::new();
                params.insert(String::from("sheet_id"), json!(ds.id.as_str()));
                match target {
                    ColHeaderSortTarget::X { subcol } => {
                        params.insert(String::from("target"), json!("x_column"));
                        if let Some(sc) = subcol {
                            params.insert(String::from("subcol"), json!(sc));
                        }
                    }
                    ColHeaderSortTarget::RowTitle => {
                        params.insert(String::from("target"), json!("row_titles"));
                    }
                    ColHeaderSortTarget::Column { col, subcol } => {
                        params.insert(String::from("target"), json!("data_column"));
                        params.insert(String::from("col"), json!(col));
                        if let Some(sc) = subcol {
                            params.insert(String::from("subcol"), json!(sc));
                        }
                    }
                }
                intents.push_ui("ui.table.fillSeries.open", serde_json::Value::Object(params));
            }
            _ => {}
        }
        close_menu = true;
    }

    if close_menu || out.dismissed {
        fstate.state.context_menu = None;
    }
}

fn nested_group_has_unequal_units(ds: &DataSheet, src_col: usize) -> bool {
    let TableArchetype::Nested(nt) = &ds.archetype else {
        return false;
    };
    let default_units = nt.groups.first().map_or(1, curvebook_doc::NestedGroupColumn::biological_unit_count).max(1);
    let src_units = nt.groups.get(src_col).map_or(default_units, curvebook_doc::NestedGroupColumn::biological_unit_count).max(1);
    src_units != default_units
}

fn build_duplicate_column_intent(app: &UiApp, ds: &DataSheet, cell_ctx: Option<ContextCellTarget>) -> Option<UiIntent> {
    let col_count = ds.archetype.column_count();
    if col_count == 0 {
        return None;
    }
    let src_col = cell_ctx
        .filter(|t| !t.is_x)
        .map(|t| t.col)
        .or_else(|| app.grid.active_cell_for_sheet(&ds.id).map(|c| c.col))
        .unwrap_or(0)
        .min(col_count.saturating_sub(1));
    build_duplicate_column_intent_for_col(ds, src_col)
}

/// Build an atomic `UiIntent` duplicating `src_col` in `ds` (preserving exclusions, Nested
/// subcolumn titles, and MV calculated/categorical roles in a single Undo step, and refusing
/// unequal-unit Nested groups that `table.paste` cannot append without splitting).
#[must_use]
pub fn build_duplicate_column_intent_for_col(ds: &DataSheet, src_col: usize) -> Option<UiIntent> {
    let col_count = ds.archetype.column_count();
    if ds.frozen
        || col_count == 0
        || src_col >= col_count
        || col_count >= curvebook_doc::MAX_DATA_SETS
        || matches!(ds.archetype, TableArchetype::PartsOfWhole(_))
        || nested_group_has_unequal_units(ds, src_col)
    {
        return None;
    }
    let src_title = crate::dialogs_canvas::data_column_title(ds, src_col)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(|| curvebook_doc::default_column_label(src_col), str::to_owned);
    let max_base_len = curvebook_doc::MAX_TITLE_BYTES.saturating_sub(" (Copy)".len());
    let truncated_base: String = src_title.char_indices().take_while(|(idx, ch)| idx + ch.len_utf8() <= max_base_len).map(|(_, ch)| ch).collect();
    let new_title = format!("{truncated_base} (Copy)");

    if let TableArchetype::MultipleVariables(mv) = &ds.archetype
        && let Some(var) = mv.variables.get(src_col)
        && let VariableSource::Calculated { formula } = &var.source
    {
        let unique_title = crate::egui_shell::trailing_studio::mv_formula::unique_new_calc_title(mv, &new_title);
        return Some(UiIntent::EngineCommand {
            command_id: String::from("table.setCalculatedVariable"),
            params: json!({
                "sheet_id": ds.id.as_str(),
                "title": unique_title,
                "formula": formula,
            }),
        });
    }

    Some(UiIntent::EngineCommand {
        command_id: String::from("table.duplicateColumn"),
        params: json!({
            "sheet_id": ds.id.as_str(),
            "col": src_col,
            "title": new_title,
        }),
    })
}

fn handle_grid_ctx_exclude(
    app: &UiApp,
    ds: &DataSheet,
    row: usize,
    cell_ctx: Option<ContextCellTarget>,
    selected_x_bounds: Option<(usize, usize, usize, usize)>,
    intents: &mut PendingUiIntents,
) -> Option<LinkedDataRegion> {
    if let Some(tgt) = cell_ctx
        && tgt.is_x
    {
        if let Some((r0, r1, s0, s1)) = selected_x_bounds
            && (r0..=r1).contains(&tgt.row)
            && (s0..=s1).contains(&tgt.subcol)
        {
            push_x_range_exclude_intent(ds, r0, r1, s0, s1, intents);
        } else {
            push_x_range_exclude_intent(ds, tgt.row, tgt.row, tgt.subcol, tgt.subcol, intents);
        }
        return None;
    }
    if cell_ctx.is_none()
        && let Some((xr0, xr1, xs0, xs1)) = selected_x_bounds
    {
        push_x_range_exclude_intent(ds, xr0, xr1, xs0, xs1, intents);
        return None;
    }
    if let Some(sel) =
        resolve_grid_selection(app, ds).filter(|sel| cell_ctx.is_none_or(|t| sel.contains_coord(GridCellCoord::new(t.row, t.col, t.subcol))))
    {
        if let Some(reg) = first_linked_region_in_selection(ds, &sel) {
            return Some(reg.clone());
        }
        let target_excluded = !sel.first_coord().and_then(|c| ds.archetype.data_cell(c)).is_some_and(|c| c.excluded);
        push_exclude_selection_intent(ds, &sel, target_excluded, intents);
        return None;
    }
    let c = cell_ctx
        .filter(|t| !t.is_x)
        .map(|t| GridCellCoord::new(t.row, t.col, t.subcol))
        .or_else(|| app.grid.active_cell_for_sheet(&ds.id))
        .unwrap_or(GridCellCoord::new(row, 0, 0));
    if let Some(reg) = linked_region_for_cell_subcol(ds, c.row, c.col, c.subcol) {
        return Some(reg.clone());
    }
    let was_ex = ds.archetype.data_cell(c.into()).is_some_and(|cell| cell.excluded);
    intents.push_engine(
        "table.excludeCells",
        json!({ "sheet_id": ds.id.as_str(), "row": c.row, "col": c.col, "subcol": c.subcol, "excluded": !was_ex }),
    );
    None
}

fn ensure_sheet_selected_for_ctx(app: &UiApp, ds: &DataSheet, intents: &mut PendingUiIntents) {
    if app.document().active_sheet_id.as_ref() != Some(&ds.id) {
        intents.push_engine("sheet.select", json!({ "sheet_id": ds.id.as_str(), "mode": "family" }));
    }
}

fn ensure_data_ctx_cell_selected(app: &UiApp, ds: &DataSheet, cell_ctx: Option<ContextCellTarget>, intents: &mut PendingUiIntents) {
    if let Some(tgt) = cell_ctx.filter(|t| !t.is_x) {
        let coord = GridCellCoord::new(tgt.row, tgt.col, tgt.subcol);
        let inside = resolve_grid_selection(app, ds).is_some_and(|sel| sel.contains_coord(coord));
        if !inside {
            intents.push(UiIntent::SelectGridCell { sheet_id: Some(ds.id.clone()), coord });
        }
    }
}

/// Resolve `(linked_region_check_coord, intent_start_coord)` for context-menu data paste:
/// when the right-clicked cell is inside the active selection on `ds`, pass `start_coord: None`
/// so the executor honors the visible top-left anchor (`F13`) and rejects discontiguous selections
/// (`F12`); when right-clicked outside the active selection, pass `Some(clicked)` (`CB-1877`).
fn resolve_ctx_data_paste_anchor(
    app: &UiApp,
    ds: &DataSheet,
    cell_ctx: Option<ContextCellTarget>,
    fallback: Option<GridCellCoord>,
) -> (Option<GridCellCoord>, Option<GridCellCoord>) {
    let clicked = cell_ctx.filter(|t| !t.is_x).map(|t| GridCellCoord::new(t.row, t.col, t.subcol));
    let clicked_inside = clicked.is_some_and(|c| resolve_grid_selection(app, ds).is_some_and(|sel| sel.contains_coord(c)));
    if clicked_inside || clicked.is_none() {
        let anchor = app.grid.paste_anchor_for_sheet(&ds.id).or(fallback);
        (anchor, if app.grid.selection_belongs_to(&ds.id) { None } else { anchor })
    } else {
        (clicked, clicked)
    }
}

fn handle_grid_ctx_cut(
    ui: &Ui,
    app: &UiApp,
    ds: &DataSheet,
    cell_ctx: Option<ContextCellTarget>,
    selected_x_bounds: Option<(usize, usize, usize, usize)>,
    intents: &mut PendingUiIntents,
) -> Option<LinkedDataRegion> {
    let x_target_bounds = if let Some(tgt) = cell_ctx.filter(|t| t.is_x) {
        if let Some((r0, r1, s0, s1)) = selected_x_bounds
            && (r0..=r1).contains(&tgt.row)
            && (s0..=s1).contains(&tgt.subcol)
        {
            Some((r0, r1, s0, s1))
        } else {
            Some((tgt.row, tgt.row, tgt.subcol, tgt.subcol))
        }
    } else if cell_ctx.is_none() {
        selected_x_bounds
    } else {
        None
    };
    if let Some((xr0, xr1, xs0, xs1)) = x_target_bounds {
        if copy_x_range_to_clipboard(ui, app, ds, xr0, xr1, xs0, xs1).is_ok() {
            push_x_range_clear_intents(ds, xr0, xr1, xs0, xs1, intents);
        }
        return None;
    }
    if ds.frozen {
        return None;
    }
    let linked = resolve_grid_selection(app, ds).and_then(|sel| first_linked_region_in_selection(ds, &sel)).or_else(|| {
        app.grid.active_cell_for_sheet(&ds.id).and_then(|active| linked_region_for_cell_subcol(ds, active.row, active.col, active.subcol))
    });
    if let Some(reg) = linked {
        return Some(reg.clone());
    }
    ensure_sheet_selected_for_ctx(app, ds, intents);
    ensure_data_ctx_cell_selected(app, ds, cell_ctx, intents);
    clear_x_clipboard_cache(ui);
    intents.push(UiIntent::GridCutSelection);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn style_points_resolves_series_by_source_and_dataset_and_preserves_subcol() {
        let mut app = UiApp::new();
        app.execute_command("sheet.createData", json!({ "sheet_id": "ds-other", "kind": "xy", "cols": 1, "rows": 2, "subcolumn_mode": "single" }))
            .expect("create other");
        app.execute_command(
            "sheet.createData",
            json!({ "sheet_id": "ds-main", "kind": "xy", "cols": 3, "rows": 3, "subcolumn_mode": "raw_replicates", "replicates": 2 }),
        )
        .expect("create main");
        app.execute_command("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "ds-main", "initialized": true })).expect("create graph");

        let ds_main = app.document().data_sheet(&curvebook_doc::SheetId::new("ds-main")).expect("ds-main").clone();
        let mut graph = app.document().graph_sheet(&curvebook_doc::SheetId::new("g-1")).expect("g-1").clone();
        assert!(graph.spec.series.len() >= 3);
        // Reorder and mix another source table:
        // series[0]: ds-other col 0, series[1]: ds-main col 2, series[2]: ds-main col 0 (col 1 omitted).
        let mut s_other = graph.spec.series[0].clone();
        s_other.source_sheet_id = curvebook_doc::SheetId::new("ds-other");
        s_other.data_set_index = 0;
        let s_col2 = graph.spec.series[2].clone();
        let s_col0 = graph.spec.series[0].clone();
        graph.spec.series = vec![s_other, s_col2, s_col0];

        let pts = resolve_style_points_for_graph(&ds_main, &graph, 1, Some(ContextCellTarget { row: 1, col: 2, subcol: 1, is_x: false }));
        assert_eq!(pts, vec![json!({ "series_index": 1, "point_index": 1, "subcol": 1 })]);

        // Unplotted column (col 1) must not silently fall back to series 0 (ds-other).
        let unplotted = resolve_style_points_for_graph(&ds_main, &graph, 1, Some(ContextCellTarget { row: 1, col: 1, subcol: 0, is_x: false }));
        assert!(unplotted.is_empty());
    }
}
