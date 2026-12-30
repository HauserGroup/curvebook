//! Command palette search, sheet find, and active-sheet find-and-replace intent executors.

use curvebook_doc::{CellCoord, SheetId};
use curvebook_engine::EngineError;

use crate::UiApp;
use crate::egui_shell::intents::{UiIntent, UiIntentOutcome};

fn resolve_active_or_first_data_sheet_id(doc: &curvebook_doc::ProjectDocument) -> Option<SheetId> {
    if let Some(active) = doc.active_sheet_id.as_ref().filter(|id| doc.data_sheet(id).is_some()) {
        return Some(active.clone());
    }
    if let Some(active) = doc.active_sheet_id.as_ref() {
        if let Some(graph) = doc.graph_sheet(active)
            && doc.data_sheet(&graph.spec.primary_source_sheet_id).is_some()
        {
            return Some(graph.spec.primary_source_sheet_id.clone());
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

pub(super) fn apply_search_and_find_intent(app: &mut UiApp, intent: UiIntent) -> Result<UiIntentOutcome, EngineError> {
    match intent {
        UiIntent::OpenPaletteWithQuery { query } => {
            app.canvas_dialogs.open_command_palette();
            app.shell.canvas_dialogs.command_palette.sync_shortcuts(&app.shell.shortcuts);
            app.canvas_dialogs.command_palette.query = query;
            app.egui_views.command_palette.just_opened = true;
        }
        UiIntent::OpenAnalyzeWithCatalog { catalog_id } => {
            let doc = app.session.document();
            if let Some(source_id) = resolve_active_or_first_data_sheet_id(doc)
                && app.shell.canvas_dialogs.open_analyze_dialog(doc, &source_id)
            {
                app.canvas_dialogs.analyze.select_catalog_entry(&catalog_id);
            }
        }
        UiIntent::OpenFitWithEquation { equation_id } => {
            let doc = app.session.document();
            if let Some(source_id) = resolve_active_or_first_data_sheet_id(doc)
                && app.shell.canvas_dialogs.open_analyze_dialog(doc, &source_id)
            {
                app.canvas_dialogs.analyze.select_catalog_entry("fit.nonlinear");
                app.canvas_dialogs.analyze.set_equation_id(equation_id);
            }
        }
        UiIntent::JumpToDataColumn { sheet_id, col } => {
            if app.session.document().active_sheet_id.as_ref() != Some(&sheet_id) {
                let _ =
                    app.execute_session_typed_cmd(curvebook_engine::EngineCommand::SheetSelect(curvebook_engine::cmd::sheet::SelectSheetParams {
                        sheet_id: sheet_id.as_str().to_owned(),
                        mode: None,
                    }))?;
            }
            app.egui_views.launcher_open = false;
            app.nav.welcome.open = false;
            app.nav.gallery.open = false;
            app.egui_views.column_grid.scroll_to_column_title(col);
            let coord = curvebook_tools::GridCellCoord::new(0, col, 0);
            app.grid.select_single_for_sheet(&sheet_id, coord);
            app.focus_widget_id = Some(format!("grid.cell.0.{col}.0"));
        }
        UiIntent::OpenSheetFind => {
            if !crate::control_io::host_routing::is_stage_hidden_by_overlay(app) {
                let doc = app.session.document();
                let sec_focused = app.egui_views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
                let target =
                    app.split.focused_pane_sheet(doc, sec_focused).filter(|sid| doc.data_sheet(sid).is_some() || doc.result_sheet(sid).is_some());
                if target.is_some() {
                    app.egui_views.sheet_find.open_for_sheet(target);
                }
            }
        }
        UiIntent::CloseSheetFind => {
            app.egui_views.sheet_find.close();
            app.egui_views.column_grid.active_find_matches = None;
            app.egui_views.results_view.active_find_matches = None;
            app.egui_views.center_stage.secondary_column_grid.active_find_matches = None;
            app.egui_views.center_stage.secondary_results_view.active_find_matches = None;
        }
        UiIntent::RecordSearchRecent(item) => {
            app.egui_views.search_recents.record(&item);
        }
        _ => {}
    }
    Ok(UiIntentOutcome::ShellUpdated)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FindCellTarget {
    XCell { row: usize, subcol: usize },
    DataCell { coord: CellCoord },
}

struct FindCellMatch {
    pos_key: (usize, bool, usize, usize),
    target: FindCellTarget,
    next_value: Option<String>,
    excluded: bool,
}

fn replace_matched_cell_text(raw: &str, find_query: &str, query_cmp: &str, replace_with: &str, match_case: bool, match_entire_cell: bool) -> String {
    if match_entire_cell {
        replace_with.to_owned()
    } else if match_case {
        raw.replace(find_query, replace_with)
    } else if raw.is_ascii() && query_cmp.is_ascii() {
        let mut out = String::new();
        let lower_raw = raw.to_ascii_lowercase();
        let mut cursor = 0usize;
        while let Some(rel) = lower_raw.get(cursor..).and_then(|slice| slice.find(query_cmp)) {
            let start = cursor + rel;
            let end = start + query_cmp.len();
            if let Some(prefix) = raw.get(cursor..start) {
                out.push_str(prefix);
            }
            out.push_str(replace_with);
            cursor = end;
        }
        if let Some(tail) = raw.get(cursor..) {
            out.push_str(tail);
        }
        out
    } else {
        // Unicode-safe case-insensitive replacement without byte-offset drift.
        let mut out = String::with_capacity(raw.len());
        let starts: Vec<usize> = raw.char_indices().map(|(idx, _)| idx).chain(std::iter::once(raw.len())).collect();
        let mut ci = 0usize;
        while ci + 1 < starts.len() {
            let start_byte = starts[ci];
            let mut matched_end_ci: Option<usize> = None;
            let mut acc = String::new();
            for end_ci in (ci + 1)..starts.len() {
                let prev_byte = starts[end_ci - 1];
                let end_byte = starts[end_ci];
                if let Some(ch_slice) = raw.get(prev_byte..end_byte) {
                    acc.push_str(&ch_slice.to_lowercase());
                }
                if acc == query_cmp {
                    matched_end_ci = Some(end_ci);
                    break;
                }
                if !query_cmp.starts_with(&acc) {
                    break;
                }
            }
            if let Some(end_ci) = matched_end_ci {
                out.push_str(replace_with);
                ci = end_ci;
            } else {
                if let Some(ch_slice) = raw.get(start_byte..starts[ci + 1]) {
                    out.push_str(ch_slice);
                }
                ci += 1;
            }
        }
        out
    }
}

/// Return `true` when a lowercased find query can possibly match a formatted finite number.
#[must_use]
pub(crate) fn query_can_match_number(query_lower: &str, locale_preset: &crate::i18n::LocalePreset) -> bool {
    query_lower.chars().all(|ch| matches!(ch, '0'..='9' | '.' | ',' | '+' | '-' | 'e' | 'E') || ch == locale_preset.decimal_separator)
}

/// Format a data cell into its locale-consistent display/edit text for Find Next, Find Previous, and
/// Replace All (`CB-1564`).
#[must_use]
pub(crate) fn cell_localized_find_text(cell: &curvebook_doc::Cell, locale_preset: &crate::i18n::LocalePreset) -> Option<String> {
    match &cell.value {
        curvebook_doc::CellValue::Empty => None,
        curvebook_doc::CellValue::Number(v) => {
            if !v.is_finite() {
                return None;
            }
            let clean = if *v == 0.0 { 0.0 } else { *v };
            let mut text = clean.to_string();
            if locale_preset.decimal_separator != '.' {
                text = text.replace('.', &locale_preset.decimal_separator.to_string());
            }
            Some(text)
        }
        curvebook_doc::CellValue::Text(t) => Some(t.clone()),
    }
}

/// Shared cell matcher used by Find Next, Find Previous, and Replace All (`CB-1564`).
pub(crate) fn match_cell_for_find(
    cell: &curvebook_doc::Cell,
    query_cmp: &str,
    match_case: bool,
    match_entire_cell: bool,
    can_match_num: bool,
    locale_preset: &crate::i18n::LocalePreset,
) -> Option<String> {
    if matches!(cell.value, curvebook_doc::CellValue::Number(_)) && !can_match_num {
        return None;
    }
    let raw = cell_localized_find_text(cell, locale_preset)?;
    let matched = if match_case {
        if match_entire_cell { raw.as_str() == query_cmp } else { raw.contains(query_cmp) }
    } else {
        let hay = raw.to_lowercase();
        if match_entire_cell { hay.as_str() == query_cmp } else { hay.contains(query_cmp) }
    };
    matched.then_some(raw)
}

pub(super) fn apply_find_replace_on_active_sheet(
    app: &mut UiApp,
    replace_all: bool,
    find_query: &str,
    replace_with: &str,
    match_case: bool,
    match_entire_cell: bool,
) -> Result<UiIntentOutcome, EngineError> {
    if find_query.is_empty() || crate::control_io::host_routing::is_stage_hidden_by_overlay(app) {
        return Ok(UiIntentOutcome::ShellUpdated);
    }
    let sec_focused = app.egui_views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
    let Some(ds_id) = app
        .split
        .focused_pane_sheet(app.session.document(), sec_focused)
        .filter(|id| app.session.document().data_sheet(id).is_some_and(|ds| !replace_all || !ds.frozen))
    else {
        return Ok(UiIntentOutcome::ShellUpdated);
    };
    let query_lower = find_query.to_lowercase();
    let query_cmp: &str = if match_case { find_query } else { &query_lower };
    let locale_preset = app.locale_preset.clone();
    let can_match_num = query_can_match_number(&query_lower, &locale_preset);
    let mut matches: Vec<FindCellMatch> = Vec::new();
    {
        let Some(ds) = app.session.document().data_sheet(&ds_id) else {
            return Ok(UiIntentOutcome::ShellUpdated);
        };
        let rows = ds.archetype.row_count();
        let cols = ds.archetype.column_count();
        let x_is_generated_seq = matches!(
            &ds.archetype,
            curvebook_doc::TableArchetype::Xy(xy) if matches!(xy.x_mode, curvebook_doc::XColumnMode::GeneratedSequence { .. })
        );

        for r in 0..rows {
            if !x_is_generated_seq {
                for xs in 0usize.. {
                    let Some(cell) = ds.archetype.x_or_time_cell(r, xs) else {
                        break;
                    };
                    if let Some(raw) = match_cell_for_find(cell, query_cmp, match_case, match_entire_cell, can_match_num, &locale_preset) {
                        let next_value =
                            replace_all.then(|| replace_matched_cell_text(&raw, find_query, query_cmp, replace_with, match_case, match_entire_cell));
                        matches.push(FindCellMatch {
                            pos_key: (r, false, 0, xs),
                            target: FindCellTarget::XCell { row: r, subcol: xs },
                            next_value,
                            excluded: cell.excluded,
                        });
                    }
                }
            }
            for c in 0..cols {
                let subcols = crate::grid_view::data_set_subcolumn_count(&ds.archetype, c).max(1);
                for s in 0..subcols {
                    let coord = CellCoord::new(r, c, s);
                    let Some(cell) = ds.archetype.data_cell(coord) else {
                        continue;
                    };
                    if let Some(raw) = match_cell_for_find(cell, query_cmp, match_case, match_entire_cell, can_match_num, &locale_preset) {
                        let next_value =
                            replace_all.then(|| replace_matched_cell_text(&raw, find_query, query_cmp, replace_with, match_case, match_entire_cell));
                        matches.push(FindCellMatch {
                            pos_key: (r, true, c, s),
                            target: FindCellTarget::DataCell { coord },
                            next_value,
                            excluded: cell.excluded,
                        });
                    }
                }
            }
        }
    }

    app.egui_views.app_modals.find_replace.match_count = matches.len();
    let cur_pos_key = if let Some((xr, xs)) = app.grid.active_x_cell_for_sheet(&ds_id) {
        Some((xr, false, 0usize, xs))
    } else {
        app.grid.active_cell_for_sheet(&ds_id).map(|ac| (ac.row, true, ac.col, ac.subcol))
    };

    let selected_match = if replace_all {
        matches.first()
    } else if let Some(cur) = cur_pos_key {
        matches.iter().find(|m| m.pos_key > cur).or_else(|| matches.first())
    } else {
        matches.first()
    };

    if let Some(chosen) = selected_match {
        match chosen.target {
            FindCellTarget::XCell { row, subcol } => {
                app.grid.select_x_cell_for_sheet(&ds_id, row, subcol);
                app.focus_widget_id = Some(format!("grid.xcell.{row}.{subcol}"));
            }
            FindCellTarget::DataCell { coord } => {
                app.grid.select_single_for_sheet(&ds_id, curvebook_tools::GridCellCoord::new(coord.row, coord.col, coord.subcol));
                app.focus_widget_id = Some(format!("grid.cell.{}.{}.{}", coord.row, coord.col, coord.subcol));
            }
        }
    }

    if replace_all {
        let dec_sep = app.locale_preset.decimal_separator.to_string();
        let mut x_edits = Vec::new();
        let mut data_edits = Vec::new();
        for m in matches {
            let Some(val) = m.next_value else {
                continue;
            };
            match m.target {
                FindCellTarget::XCell { row, subcol } => {
                    x_edits.push(serde_json::json!({
                        "row": row,
                        "subcol": subcol,
                        "value": val,
                        "excluded": m.excluded,
                        "decimal_separator": &dec_sep,
                        "parse_asterisk_exclusion": false,
                    }));
                }
                FindCellTarget::DataCell { coord } => {
                    data_edits.push(serde_json::json!({
                        "row": coord.row,
                        "col": coord.col,
                        "subcol": coord.subcol,
                        "value": val,
                        "excluded": m.excluded,
                        "decimal_separator": &dec_sep,
                        "parse_asterisk_exclusion": false,
                    }));
                }
            }
        }
        let last_outcome = app.execute_atomic_group(|a| {
            let mut last: Option<(&'static str, curvebook_engine::CommandOutcome)> = None;
            if !x_edits.is_empty() {
                let outcome = a.execute_session_ui_cmd("table.setXCells", serde_json::json!({ "sheet_id": ds_id.as_str(), "edits": x_edits }))?;
                last = Some(("table.setXCells", outcome));
            }
            if !data_edits.is_empty() {
                let outcome = a.execute_session_ui_cmd("table.setCells", serde_json::json!({ "sheet_id": ds_id.as_str(), "edits": data_edits }))?;
                last = Some(("table.setCells", outcome));
            }
            Ok::<_, EngineError>(last)
        })?;
        if let Some((cmd_id, outcome)) = last_outcome {
            return Ok(UiIntentOutcome::Engine { command_id: String::from(cmd_id), outcome });
        }
    }
    Ok(UiIntentOutcome::ShellUpdated)
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{CellCoord, CellValue, SheetId};

    use super::{apply_find_replace_on_active_sheet, match_cell_for_find, query_can_match_number};
    use crate::UiApp;

    #[test]
    fn cb_1564_replace_all_preserves_numbers_under_decimal_comma_locale() {
        let mut app = UiApp::new();
        assert_eq!(app.set_locale("de"), "de");
        assert_eq!(app.locale_preset.decimal_separator, ',');
        app.execute_session_ui_cmd(
            "sheet.createData",
            serde_json::json!({ "sheet_id": "ds-fr", "title": "CommaFind", "kind": "column", "cols": 1, "rows": 3 }),
        )
        .expect("create sheet");
        app.execute_session_ui_cmd(
            "table.setCells",
            serde_json::json!({
                "sheet_id": "ds-fr",
                "edits": [
                    { "row": 0, "col": 0, "subcol": 0, "value": 1.5 },
                    { "row": 1, "col": 0, "subcol": 0, "value": 0.1 },
                    { "row": 2, "col": 0, "subcol": 0, "value": 1.234 },
                ]
            }),
        )
        .expect("seed cells");

        // Shared matcher finds locale-formatted "1,5" and "1,234" under decimal-comma locale.
        let ds_before = app.document().data_sheet(&SheetId::new("ds-fr")).expect("sheet");
        let can_num = query_can_match_number("1,5", &app.locale_preset);
        assert!(
            match_cell_for_find(ds_before.archetype.data_cell(CellCoord::new(0, 0, 0)).unwrap(), "1,5", false, false, can_num, &app.locale_preset)
                .is_some()
        );
        assert!(
            match_cell_for_find(ds_before.archetype.data_cell(CellCoord::new(0, 0, 0)).unwrap(), "1.5", false, false, true, &app.locale_preset)
                .is_none()
        );

        apply_find_replace_on_active_sheet(&mut app, true, "1", "2", false, false).expect("replace all");

        let ds_after = app.document().data_sheet(&SheetId::new("ds-fr")).expect("sheet");
        assert_eq!(ds_after.archetype.data_cell(CellCoord::new(0, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(2.5)));
        assert_eq!(ds_after.archetype.data_cell(CellCoord::new(1, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(0.2)));
        assert_eq!(ds_after.archetype.data_cell(CellCoord::new(2, 0, 0)).map(|c| &c.value), Some(&CellValue::Number(2.234)));
    }
}
