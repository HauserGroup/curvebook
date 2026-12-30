//! `UiApp`-coupled result-table clipboard serialization (`copy_result_table_to_clipboard`).

use curvebook_doc::{CiBound, DataSheet, PValueFormat, ResultCell, ResultTab, TableArchetype};
use serde_json::json;

/// Format a finite `f64` at lossless full precision for clipboard TSV export (`CB-1868`).
///
/// When `sig_figs` is set and its formatted text round-trips to the exact `f64` (zero lost
/// digits, e.g. `12.0` -> `"12.0"`), keeps that representation; otherwise emits exact `f64`.
fn format_clipboard_f64(value: f64, sig_figs: Option<u8>) -> String {
    if !value.is_finite() {
        return String::from("—");
    }
    if value == 0.0 {
        return String::from("0");
    }
    if let Some(d) = sig_figs {
        let s = curvebook_doc::format_significant_digits(value, d);
        if s.parse::<f64>().ok() == Some(value) {
            return s;
        }
    }
    if !(5e-5..1e15).contains(&value.abs()) { format!("{value:e}") } else { value.to_string() }
}

fn format_clipboard_ci_bound(bound: CiBound, is_survival_summary: bool, sig_figs: Option<u8>) -> String {
    match bound {
        CiBound::Finite(v) if v.is_finite() => format_clipboard_f64(v, sig_figs),
        CiBound::Finite(_) | CiBound::Open => String::from(if is_survival_summary { "Not reached" } else { "unbounded" }),
        CiBound::Unavailable => String::from("Unavailable"),
    }
}

/// Format a [`ResultCell`] at full `f64` precision for clipboard TSV copy (`CB-1868`,
/// matching `crates/doc/src/result/rounding.rs` contract).
fn format_result_cell_for_clipboard(cell: &ResultCell, p_format: PValueFormat, is_survival_summary: bool, sig_figs: Option<u8>) -> String {
    match cell {
        ResultCell::Empty => String::new(),
        ResultCell::Number { value, prefix, units } => {
            let num = format_clipboard_f64(*value, sig_figs);
            let pfx = prefix.as_deref().unwrap_or("");
            match units.as_deref() {
                Some(u) if !u.is_empty() => format!("{pfx}{num} {u}"),
                _ => format!("{pfx}{num}"),
            }
        }
        ResultCell::Integer(n) => n.to_string(),
        ResultCell::ConfidenceInterval { lower, upper } => {
            if matches!(lower, CiBound::Unavailable) && matches!(upper, CiBound::Unavailable) {
                String::from("Unavailable")
            } else if matches!(lower, CiBound::Open) && matches!(upper, CiBound::Open) {
                String::from(if is_survival_summary { "Not reached" } else { "Not bounded" })
            } else {
                let lo = format_clipboard_ci_bound(*lower, is_survival_summary, sig_figs);
                let hi = format_clipboard_ci_bound(*upper, is_survival_summary, sig_figs);
                format!("[{lo}, {hi}]")
            }
        }
        ResultCell::PValue { raw, formatted, stars } => {
            let p_text = if raw.is_finite() {
                format_clipboard_f64(*raw, None)
            } else if !formatted.is_empty() {
                formatted.clone()
            } else {
                p_format.format_p(*raw)
            };
            if stars.is_empty() { p_text } else { format!("{p_text} {stars}") }
        }
        ResultCell::Text(s) => {
            if s.contains("???") {
                String::from("Unstable")
            } else {
                s.clone()
            }
        }
        ResultCell::Boolean(b) => String::from(if *b { "Yes" } else { "No" }),
    }
}

/// Serialize a [`ResultSheet`](curvebook_doc::ResultSheet) selection (or full active tab when `force_full` is true) into TSV
/// and publish it to `app`'s internal and OS clipboard state.
///
/// Copies in visible-row terms (`R10.56`): rows hidden inside collapsed sections are omitted so
/// the clipboard matches what is shown on screen.
pub fn copy_result_table_to_clipboard(app: &mut crate::UiApp, sheet_id: &str, force_full: bool) -> crate::interaction::UiEventOutcome {
    let (source_sheet_id, tab_id, tsv, sel_rows, sel_cols, has_unselected_cells) = {
        let Some(rs) = app.document().result_sheets.iter().find(|r| r.id.as_str() == sheet_id) else {
            return crate::interaction::UiEventOutcome::default();
        };
        let rv = &app.canvas_dialogs.result_view;
        let (primary_pane, secondary_pane) = app.split.resolve_pane_sheets(app.document());
        let in_primary = app.split.enabled && primary_pane.as_ref() == Some(&rs.id);
        let in_secondary = app.split.enabled && secondary_pane.as_ref() == Some(&rs.id);
        let use_secondary = in_secondary
            && (!in_primary || app.egui_views.center_stage.focused_split_pane == crate::egui_shell::center_stage::SplitPaneSlot::Secondary);
        let pane_rv = if use_secondary { &app.egui_views.center_stage.secondary_results_view } else { &app.egui_views.results_view };
        let other_rv = if use_secondary { &app.egui_views.results_view } else { &app.egui_views.center_stage.secondary_results_view };
        let bound_tab = (!force_full && rv.bound_sheet_id.as_deref() == Some(sheet_id)).then_some(rv.bound_tab_idx).flatten();
        let requested_idx = if use_secondary {
            pane_rv
                .per_sheet_active_tab
                .get(&rs.id)
                .copied()
                .or_else(|| (app.document().active_sheet_id.as_ref() == Some(&rs.id)).then(|| bound_tab.unwrap_or(rv.active_tab_index)))
                .unwrap_or(0)
        } else {
            pane_rv.per_sheet_active_tab.get(&rs.id).copied().or(bound_tab).unwrap_or(rv.active_tab_index)
        };
        let fallback_tab = rs.tabs.is_empty().then(|| rs.analyzable_data.as_ref().map(|ds| datasheet_to_copy_tab(ds, &app.locale_preset))).flatten();
        let (resolved_idx, tab_ref) = if let Some(tab) = rs.tabs.get(requested_idx) {
            (requested_idx, Some(tab))
        } else if let Some(tab) = rs.tabs.first() {
            (0, Some(tab))
        } else {
            (0, fallback_tab.as_ref())
        };
        let Some(tab) = tab_ref else {
            return crate::interaction::UiEventOutcome::default();
        };
        let discontiguous = if force_full { None } else { pane_rv.discontiguous_cells_for(&rs.id, resolved_idx) };
        let pane_sel = pane_rv.selected_range(&rs.id, resolved_idx);
        let rv_sel = (!(bound_tab.is_some() && bound_tab != Some(resolved_idx)))
            .then(|| rv.selection_bounds(sheet_id, resolved_idx))
            .flatten()
            .filter(|sel| !(app.split.enabled && pane_sel.is_none() && other_rv.selected_range(&rs.id, resolved_idx) == Some(*sel)));
        let sel = if force_full || discontiguous.is_some() { None } else { pane_sel.or(rv_sel) };
        let collapsed = &pane_rv.collapsed_sections;
        let visible_rows = crate::egui_shell::results_view::ResultVisibleRows::build(&rs.id, tab, collapsed);
        let is_survival_summary =
            matches!(rs.analysis.kind, curvebook_doc::AnalysisKind::Survival(_)) && matches!(tab.kind, curvebook_doc::ResultTabKind::MainSummary);
        let sig_figs = rs.analysis.kind.output_significant_digits();
        let (tsv, copied_rows, copied_cols, has_unselected_cells) = if let Some(cells) = discontiguous {
            let (text, rows, cols, has_unselected_cells) =
                format_tab_discontiguous_tsv(tab, &visible_rows, rs.analysis.p_value_format, is_survival_summary, sig_figs, cells);
            (text, rows, Some(cols), has_unselected_cells)
        } else {
            let (text, rows) = format_tab_selection_tsv(tab, &visible_rows, rs.analysis.p_value_format, is_survival_summary, sig_figs, sel);
            (text, rows, sel.map(|(_, _, c0, c1)| (c0..=c1).collect()), false)
        };
        let has_selection = discontiguous.is_some() || sel.is_some();
        let has_hidden_rows = copied_rows.len() < tab.rows.len();
        (rs.id.clone(), tab.id.clone(), tsv, (has_selection || has_hidden_rows).then_some(copied_rows), copied_cols, has_unselected_cells)
    };
    app.canvas_dialogs.result_view.last_copied_tsv = Some(tsv.clone());
    app.interaction.last_clipboard_bundle = None;
    app.interaction.last_clipboard_image_png = None;
    app.interaction.last_clipboard_text = Some(tsv.clone());
    app.interaction.last_copied_result_table = Some(crate::interaction::ResultTableClipboard {
        source_sheet_id,
        tab_id: Some(tab_id),
        selected_rows: sel_rows,
        selected_cols: sel_cols,
        has_unselected_cells,
        copied_tsv: tsv.clone(),
    });
    if let Err(err) = app.write_clipboard_text(&tsv) {
        app.canvas_dialogs.publish_notice(
            crate::dialogs_canvas::NoticeSeverity::Warning,
            format!("Copied table in-app, but writing to OS clipboard failed: {err}"),
            Some(String::from("Retry copying or check OS clipboard permissions.")),
            Some(crate::dialogs_canvas::NoticeKey::Operation(String::from("clipboard"))),
        );
    }

    crate::interaction::UiEventOutcome {
        handled: true,
        action: if force_full { String::from("results.copy_table") } else { String::from("results.copy_selection") },
        command_id: None,
        command_result: Some(json!({ "sheet_id": sheet_id, "copied_text": tsv, "chars": tsv.len() })),
    }
}

/// Format a visible-row selection (or full visible tab when `sel` is `None`) as TSV (`R10.56`).
///
/// Hidden rows inside collapsed sections are excluded so copied cells match what is shown.
fn format_tab_selection_tsv(
    tab: &ResultTab,
    visible_rows: &crate::egui_shell::results_view::ResultVisibleRows,
    p_fmt: curvebook_doc::PValueFormat,
    is_survival_summary: bool,
    sig_figs: Option<u8>,
    sel: Option<(usize, usize, usize, usize)>,
) -> (String, Vec<usize>) {
    let num_cols = tab_column_count(tab);
    if tab.rows.is_empty() || num_cols == 0 || visible_rows.is_empty() {
        return (String::new(), Vec::new());
    }
    let max_r = tab.rows.len().saturating_sub(1);
    let max_c = num_cols.saturating_sub(1);
    let (r0, r1, c0, c1) = sel.map_or((0, max_r, 0, max_c), |(a, b, c, d)| (a.min(max_r), b.min(max_r), c.min(max_c), d.min(max_c)));

    let copied_rows: Vec<usize> = visible_rows
        .rows()
        .iter()
        .filter(|vr| vr.raw_row >= r0 && vr.raw_row <= r1 && (sel.is_none() || !vr.is_section))
        .map(|vr| vr.raw_row)
        .collect();
    if copied_rows.is_empty() {
        return (String::new(), Vec::new());
    }

    if copied_rows.len() == 1 && c0 == c1 {
        let r = copied_rows[0];
        let cell = tab.rows.get(r).and_then(|row| row.get(c0)).unwrap_or(&ResultCell::Empty);
        return (format_result_cell_for_clipboard(cell, p_fmt, is_survival_summary, sig_figs), copied_rows);
    }

    // #27: Copy Selection (sel.is_some()) copies strictly the selected cells with no silently prepended
    // headers or synthetic "Row" columns; keep headers and row labels only for Copy Table (sel.is_none()).
    let include_headers = sel.is_none();
    let include_row_labels = sel.is_none();
    let mut lines = Vec::new();
    if include_headers {
        let mut hdr_parts = Vec::new();
        if include_row_labels {
            hdr_parts.push(String::from("Row"));
        }
        for c in c0..=c1 {
            hdr_parts.push(tab_column_header(tab, c));
        }
        lines.push(hdr_parts.join("\t"));
    }

    for &r in &copied_rows {
        let mut parts = Vec::new();
        if include_row_labels {
            parts.push(tab.row_labels.get(r).cloned().unwrap_or_else(|| format!("Row {}", r + 1)));
        }
        for c in c0..=c1 {
            let cell = tab.rows.get(r).and_then(|row| row.get(c)).unwrap_or(&ResultCell::Empty);
            parts.push(format_result_cell_for_clipboard(cell, p_fmt, is_survival_summary, sig_figs));
        }
        lines.push(parts.join("\t"));
    }
    (lines.join("\n"), copied_rows)
}

/// Format a discontiguous multi-cell selection (`Cmd/Ctrl+Click`, `#29`) as TSV with no headers.
fn format_tab_discontiguous_tsv(
    tab: &ResultTab,
    visible_rows: &crate::egui_shell::results_view::ResultVisibleRows,
    p_fmt: curvebook_doc::PValueFormat,
    is_survival_summary: bool,
    sig_figs: Option<u8>,
    selected_cells: &std::collections::BTreeSet<(usize, usize)>,
) -> (String, Vec<usize>, Vec<usize>, bool) {
    let num_cols = tab_column_count(tab);
    if tab.rows.is_empty() || num_cols == 0 || visible_rows.is_empty() || selected_cells.is_empty() {
        return (String::new(), Vec::new(), Vec::new(), true);
    }
    let copied_rows: Vec<usize> = visible_rows
        .rows()
        .iter()
        .filter(|vr| !vr.is_section && selected_cells.range((vr.raw_row, 0)..(vr.raw_row, num_cols)).next().is_some())
        .map(|vr| vr.raw_row)
        .collect();
    if copied_rows.is_empty() {
        return (String::new(), Vec::new(), Vec::new(), true);
    }
    let mut cols: Vec<usize> =
        selected_cells.iter().filter(|&&(r, c)| c < num_cols && copied_rows.binary_search(&r).is_ok()).map(|&(_, c)| c).collect();
    cols.sort_unstable();
    cols.dedup();
    if cols.is_empty() {
        return (String::new(), Vec::new(), Vec::new(), true);
    }
    let mut lines = Vec::with_capacity(copied_rows.len());
    let mut has_unselected_cells = false;
    for &r in &copied_rows {
        let mut parts = Vec::with_capacity(cols.len());
        for &c in &cols {
            if selected_cells.contains(&(r, c)) {
                let cell = tab.rows.get(r).and_then(|row| row.get(c)).unwrap_or(&ResultCell::Empty);
                parts.push(format_result_cell_for_clipboard(cell, p_fmt, is_survival_summary, sig_figs));
            } else {
                has_unselected_cells = true;
                parts.push(String::new());
            }
        }
        lines.push(parts.join("\t"));
    }
    (lines.join("\n"), copied_rows, cols, has_unselected_cells)
}

fn cell_to_result_cell(cell: Option<&curvebook_doc::Cell>, preset: &crate::i18n::LocalePreset) -> ResultCell {
    let txt = cell.map(|c| crate::grid_view::format_cell_display(c, preset)).unwrap_or_default();
    if txt.is_empty() { ResultCell::Empty } else { ResultCell::Text(txt) }
}

fn subcol_header(title: &str, col_idx: usize, subcol_idx: usize, subcol_count: usize) -> String {
    let base = if title.trim().is_empty() { format!("Col {}", col_idx + 1) } else { title.to_owned() };
    if subcol_count > 1 { format!("{base}:{}", subcol_idx + 1) } else { base }
}

fn row_label_from_titles(titles: &[String], row: usize) -> String {
    titles.get(row).map(String::as_str).map(str::trim).filter(|s| !s.is_empty()).map_or_else(|| format!("Row {}", row + 1), str::to_owned)
}

type CopyTabParts = (Vec<String>, Vec<String>, Vec<Vec<ResultCell>>);

fn xy_to_copy_rows(t: &curvebook_doc::XyTable, preset: &crate::i18n::LocalePreset) -> CopyTabParts {
    let row_count = t.row_count();
    let mut headers = Vec::new();
    let x_title = if t.x_title.trim().is_empty() { "X" } else { t.x_title.as_str() };
    let x_subs = t.x_mode.subcolumn_count();
    if x_subs == 0 {
        headers.push(x_title.to_owned());
    } else {
        for s in 0..x_subs {
            headers.push(if x_subs > 1 { format!("{x_title}:{}", s + 1) } else { x_title.to_owned() });
        }
    }
    let y_subs = t.y_subcolumn_mode.subcolumn_count().max(1);
    for (c, col) in t.data_sets.iter().enumerate() {
        for s in 0..y_subs {
            headers.push(subcol_header(&col.title, c, s, y_subs));
        }
    }
    let mut row_labels = Vec::with_capacity(row_count);
    let mut rows = Vec::with_capacity(row_count);
    for r in 0..row_count {
        row_labels.push(row_label_from_titles(&t.row_titles, r));
        let mut row = Vec::with_capacity(headers.len());
        if x_subs == 0 {
            let mat = t.materialized_x_cell_at(r);
            row.push(cell_to_result_cell(Some(&mat), preset));
        } else {
            for s in 0..x_subs {
                let cell = t.x_cells.get(r).and_then(|subs| subs.get(s));
                row.push(cell_to_result_cell(cell, preset));
            }
        }
        for col in &t.data_sets {
            for s in 0..y_subs {
                row.push(cell_to_result_cell(col.cell(r, s), preset));
            }
        }
        rows.push(row);
    }
    (headers, row_labels, rows)
}

fn datasets_to_copy_rows(
    data_sets: &[curvebook_doc::DataSetColumn],
    row_titles: &[String],
    row_count: usize,
    fixed_subs: Option<usize>,
    preset: &crate::i18n::LocalePreset,
) -> CopyTabParts {
    let mut headers = Vec::new();
    for (c, col) in data_sets.iter().enumerate() {
        let subs = fixed_subs.unwrap_or_else(|| col.subcolumn_count()).max(1);
        for s in 0..subs {
            headers.push(subcol_header(&col.title, c, s, subs));
        }
    }
    let mut row_labels = Vec::with_capacity(row_count);
    let mut rows = Vec::with_capacity(row_count);
    for r in 0..row_count {
        row_labels.push(row_label_from_titles(row_titles, r));
        let mut row = Vec::with_capacity(headers.len());
        for col in data_sets {
            let subs = fixed_subs.unwrap_or_else(|| col.subcolumn_count()).max(1);
            for s in 0..subs {
                row.push(cell_to_result_cell(col.cell(r, s), preset));
            }
        }
        rows.push(row);
    }
    (headers, row_labels, rows)
}

fn nested_to_copy_rows(t: &curvebook_doc::NestedTable, row_count: usize, preset: &crate::i18n::LocalePreset) -> CopyTabParts {
    let mut headers = Vec::new();
    for (c, group) in t.groups.iter().enumerate() {
        let subs = group.biological_unit_count().max(1);
        for s in 0..subs {
            let hdr = group
                .subcolumn_titles
                .get(s)
                .map(String::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map_or_else(|| subcol_header(&group.title, c, s, subs), str::to_owned);
            headers.push(hdr);
        }
    }
    let mut row_labels = Vec::with_capacity(row_count);
    let mut rows = Vec::with_capacity(row_count);
    for r in 0..row_count {
        row_labels.push(row_label_from_titles(&t.row_titles, r));
        let mut row = Vec::with_capacity(headers.len());
        for group in &t.groups {
            let subs = group.biological_unit_count().max(1);
            for s in 0..subs {
                let cell = group.cells.get(r).and_then(|cells| cells.get(s));
                row.push(cell_to_result_cell(cell, preset));
            }
        }
        rows.push(row);
    }
    (headers, row_labels, rows)
}

fn datasheet_to_copy_tab(ds: &DataSheet, preset: &crate::i18n::LocalePreset) -> ResultTab {
    let row_count = ds.archetype.row_count();
    let (headers, row_labels, rows) = match &ds.archetype {
        TableArchetype::Xy(t) => xy_to_copy_rows(t, preset),
        TableArchetype::Column(t) => datasets_to_copy_rows(&t.data_sets, &t.row_titles, row_count, None, preset),
        TableArchetype::Grouped(t) => datasets_to_copy_rows(&t.data_sets, &t.row_titles, row_count, Some(t.subcolumn_mode.subcolumn_count()), preset),
        TableArchetype::Contingency(t) => datasets_to_copy_rows(&t.data_sets, &t.row_titles, row_count, Some(1), preset),
        TableArchetype::PartsOfWhole(t) => datasets_to_copy_rows(&t.data_sets, &t.slice_labels, row_count, Some(1), preset),
        TableArchetype::Survival(t) => {
            let time_title = if t.time_title.trim().is_empty() { "Elapsed Time" } else { t.time_title.as_str() };
            let mut headers = vec![time_title.to_owned()];
            for (c, cohort) in t.cohorts.iter().enumerate() {
                headers.push(subcol_header(&cohort.title, c, 0, 1));
            }
            let row_labels = (0..row_count).map(|r| row_label_from_titles(&t.row_titles, r)).collect();
            let rows = (0..row_count)
                .map(|r| {
                    let mut row = Vec::with_capacity(headers.len());
                    row.push(cell_to_result_cell(t.times.get(r), preset));
                    for cohort in &t.cohorts {
                        row.push(cell_to_result_cell(cohort.cell(r, 0), preset));
                    }
                    row
                })
                .collect();
            (headers, row_labels, rows)
        }
        TableArchetype::MultipleVariables(t) => {
            let headers = t.variables.iter().enumerate().map(|(c, var)| subcol_header(&var.title, c, 0, 1)).collect();
            let row_labels = (0..row_count).map(|r| row_label_from_titles(&t.row_titles, r)).collect();
            let rows = (0..row_count).map(|r| t.variables.iter().map(|var| cell_to_result_cell(var.cells.get(r), preset)).collect()).collect();
            (headers, row_labels, rows)
        }
        TableArchetype::Nested(t) => nested_to_copy_rows(t, row_count, preset),
    };

    ResultTab {
        id: String::from("analyzable-data"),
        title: ds.title.clone(),
        kind: curvebook_doc::ResultTabKind::MainSummary,
        column_headers: headers,
        row_labels,
        rows,
        footnotes: Vec::new(),
    }
}

fn tab_column_count(tab: &ResultTab) -> usize {
    tab.column_headers.len().max(tab.rows.iter().map(Vec::len).max().unwrap_or(0))
}

fn tab_column_header(tab: &ResultTab, c_idx: usize) -> String {
    tab.column_headers.get(c_idx).cloned().filter(|s| !s.is_empty()).unwrap_or_else(|| format!("Col {}", c_idx + 1))
}

#[cfg(test)]
mod cb1868_tests {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, CiBound, DescriptiveSpec, ProjectDocument, ResultCell, ResultSheet, ResultTab, ResultTabKind};

    use crate::UiApp;

    #[test]
    fn cb_1868_copied_results_preserve_full_f64_precision() {
        let mut doc = ProjectDocument::new("CB1868").unwrap();
        let mut rs =
            ResultSheet::new(AnalysisSpec::new("res-1", "ds-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
        rs.tabs = vec![ResultTab {
            id: String::from("summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Value")],
            row_labels: vec![String::from("Mean"), String::from("CI"), String::from("P")],
            rows: vec![
                vec![ResultCell::Number { value: 1_523_456.1, prefix: None, units: None }],
                vec![ResultCell::ConfidenceInterval { lower: CiBound::Finite(1_523_456.125), upper: CiBound::Finite(1_523_459.875) }],
                vec![ResultCell::PValue { raw: 0.000_012_345_678_9, formatted: String::from("<0.0001"), stars: String::from("****") }],
            ],
            footnotes: Vec::new(),
        }]
        .into();
        doc.result_sheets.push(rs);
        doc.active_sheet_id = Some(curvebook_doc::SheetId::new("res-1"));
        let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
        let out = super::copy_result_table_to_clipboard(&mut app, "res-1", false);
        assert!(out.handled, "copy must succeed: {out:?}");
        let tsv = app.interaction.last_copied_result_table.as_ref().expect("copied TSV").copied_tsv.as_str();
        assert!(tsv.contains("1523456.1"), "CB-1868: expected full-precision 1523456.1 in copied TSV, got:\n{tsv}");
        assert!(!tsv.contains("1.523e6"), "CB-1868: must not truncate to 4-digit scientific notation:\n{tsv}");
        assert!(tsv.contains("1523456.125") && tsv.contains("1523459.875"), "CI bounds must keep full precision:\n{tsv}");
        assert!(tsv.contains("0.0000123456789") || tsv.contains("1.23456789e-5"), "P value must keep full precision:\n{tsv}");
    }

    #[test]
    fn f24_split_same_result_sheet_copy_uses_focused_pane_tab_and_selection() {
        let mut doc = ProjectDocument::new("F24").unwrap();
        let mut rs =
            ResultSheet::new(AnalysisSpec::new("res-1", "ds-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
        rs.tabs = vec![
            ResultTab {
                id: String::from("tab-0"),
                title: String::from("Primary Tab"),
                kind: ResultTabKind::MainSummary,
                column_headers: vec![String::from("Val")],
                row_labels: vec![String::from("P0"), String::from("P1")],
                rows: vec![vec![ResultCell::Integer(111)], vec![ResultCell::Integer(222)]],
                footnotes: Vec::new(),
            },
            ResultTab {
                id: String::from("tab-1"),
                title: String::from("Secondary Tab"),
                kind: ResultTabKind::Diagnostics,
                column_headers: vec![String::from("Val")],
                row_labels: vec![String::from("S0"), String::from("S1")],
                rows: vec![vec![ResultCell::Integer(777)], vec![ResultCell::Integer(888)]],
                footnotes: Vec::new(),
            },
        ]
        .into();
        let rsid = curvebook_doc::SheetId::new("res-1");
        doc.result_sheets.push(rs);
        doc.active_sheet_id = Some(rsid.clone());
        let mut app = UiApp::from_session(curvebook_engine::Session::from_document(doc));
        app.split.enabled = true;
        app.split.primary_sheet_id = Some(rsid.clone());
        app.split.secondary_sheet_id = Some(rsid.clone());

        // Primary pane shows Tab 0 with discontiguous cell (0,0) = 111.
        app.egui_views.results_view.per_sheet_active_tab.insert(rsid.clone(), 0);
        app.egui_views.results_view.discontiguous_cells = Some((rsid.clone(), 0, std::collections::BTreeSet::from([(0, 0)])));
        // Secondary pane shows Tab 1 with discontiguous cell (1,0) = 888.
        app.egui_views.center_stage.secondary_results_view.per_sheet_active_tab.insert(rsid.clone(), 1);
        app.egui_views.center_stage.secondary_results_view.discontiguous_cells = Some((rsid.clone(), 1, std::collections::BTreeSet::from([(1, 0)])));

        // Focus Primary -> MUST copy Tab 0's 111, never Secondary's 888.
        app.egui_views.center_stage.focused_split_pane = crate::egui_shell::center_stage::SplitPaneSlot::Primary;
        super::copy_result_table_to_clipboard(&mut app, "res-1", false);
        let prim_tsv = app.interaction.last_copied_result_table.as_ref().expect("prim copy").copied_tsv.clone();
        assert!(prim_tsv.contains("111") && !prim_tsv.contains("888"), "F24 Primary copy leaked Secondary: {prim_tsv:?}");

        // Focus Secondary -> MUST copy Tab 1's 888, never Primary's 111.
        app.egui_views.center_stage.focused_split_pane = crate::egui_shell::center_stage::SplitPaneSlot::Secondary;
        super::copy_result_table_to_clipboard(&mut app, "res-1", false);
        let sec_tsv = app.interaction.last_copied_result_table.as_ref().expect("sec copy").copied_tsv.clone();
        assert!(sec_tsv.contains("888") && !sec_tsv.contains("111"), "F24 Secondary copy leaked Primary: {sec_tsv:?}");

        // Close split -> MUST ignore stale secondary_results_view and copy Primary's 111.
        app.split.enabled = false;
        app.egui_views.center_stage.focused_split_pane = crate::egui_shell::center_stage::SplitPaneSlot::Primary;
        super::copy_result_table_to_clipboard(&mut app, "res-1", false);
        let single_tsv = app.interaction.last_copied_result_table.as_ref().expect("single copy").copied_tsv.clone();
        assert!(single_tsv.contains("111") && !single_tsv.contains("888"), "F24 single-pane copy leaked stale Secondary: {single_tsv:?}");
    }
}
