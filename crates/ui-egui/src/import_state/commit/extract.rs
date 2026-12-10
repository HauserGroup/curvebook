//! DataSheet and ResultSheet grid extraction with bounded cell budgets.

use curvebook_doc::{Cell, CellValue, CiBound, DataSheet, ResultCell, TableArchetype};

use super::preview::ExtractedGrid;

fn check_extract_cell_budget(rows: usize, cols: usize, label: &str) -> Result<(), String> {
    let total = rows.checked_mul(cols).ok_or_else(|| format!("{label} dimensions ({rows}x{cols}) overflow cell limit"))?;
    if total > curvebook_doc::MAX_SHEET_CELLS {
        return Err(format!("{label} ({rows}x{cols} = {total} cells) exceeds maximum of {} cells", curvebook_doc::MAX_SHEET_CELLS));
    }
    Ok(())
}

pub(super) fn apply_missing_tokens_to_cell(cell: Cell, missing_tokens: &[&str]) -> Cell {
    if !missing_tokens.is_empty()
        && let CellValue::Text(ref s) = cell.value
        && missing_tokens.iter().any(|m| m.eq_ignore_ascii_case(s.trim()))
    {
        return Cell::empty();
    }
    cell
}

fn append_subcolumn_datasets_capped(
    data_sets: &[curvebook_doc::DataSetColumn],
    subs: usize,
    col_cap: Option<usize>,
    missing_tokens: &[&str],
    headers: &mut Vec<String>,
    grid: &mut [Vec<Cell>],
) {
    let subs = subs.max(1);
    let max_cols = col_cap.unwrap_or(usize::MAX);
    'hdr: for dcol in data_sets {
        for s in 0..subs {
            if headers.len() >= max_cols {
                break 'hdr;
            }
            headers.push(if subs == 1 { dcol.title.clone() } else { format!("{}:{}", dcol.title, s + 1) });
        }
    }
    for (r, row_slot) in grid.iter_mut().enumerate() {
        'row: for dcol in data_sets {
            for s in 0..subs {
                if row_slot.len() >= max_cols {
                    break 'row;
                }
                let cell = dcol.cells.get(r).and_then(|rc| rc.get(s)).cloned().unwrap_or_default();
                row_slot.push(apply_missing_tokens_to_cell(cell, missing_tokens));
            }
        }
    }
}

/// Canonical internal `DataSheet` grid extractor shared by `import_state` and `import_wizard`
/// (`CB-497`, `CB-424`), honoring all 8 archetypes, optional row/column preview caps, cell budgets,
/// and missing-value sentinels.
pub(crate) fn extract_datasheet_grid(
    ds: &DataSheet,
    row_cap: Option<usize>,
    col_cap: Option<usize>,
    missing_tokens: &[&str],
) -> Result<ExtractedGrid, String> {
    let full_rows = ds.archetype.row_count();
    let row_count = row_cap.map_or(full_rows, |cap| full_rows.min(cap));
    let full_flat_cols = match &ds.archetype {
        TableArchetype::Xy(xy) => {
            xy.x_mode.subcolumn_count().max(1).saturating_add(xy.data_sets.len().saturating_mul(xy.y_subcolumn_mode.subcolumn_count().max(1)))
        }
        TableArchetype::Column(col) => col.data_sets.len().saturating_mul(col.subcolumn_mode.subcolumn_count().max(1)),
        TableArchetype::Grouped(grp) => grp.data_sets.len().saturating_mul(grp.subcolumn_mode.subcolumn_count().max(1)),
        TableArchetype::MultipleVariables(mv) => mv.variables.len(),
        TableArchetype::Contingency(ct) => ct.data_sets.len(),
        TableArchetype::Survival(surv) => 1usize.saturating_add(surv.cohorts.len()),
        TableArchetype::PartsOfWhole(pow) => pow.data_sets.len(),
        TableArchetype::Nested(nst) => nst.groups.iter().map(|g| g.biological_unit_count().max(1)).sum(),
    };
    let flat_cols = col_cap.map_or(full_flat_cols, |cap| full_flat_cols.min(cap));
    check_extract_cell_budget(row_count, flat_cols, "internal data sheet extraction")?;
    let max_cols = col_cap.unwrap_or(usize::MAX);

    let mut headers = Vec::with_capacity(flat_cols);
    let mut grid = vec![Vec::with_capacity(flat_cols); row_count];
    let row_labels = match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let x_base = if xy.x_title.trim().is_empty() { String::from("X") } else { xy.x_title.clone() };
            let x_subs = xy.x_mode.subcolumn_count();
            if x_subs <= 1 {
                if headers.len() < max_cols {
                    headers.push(x_base);
                }
            } else {
                for s in 0..x_subs {
                    if headers.len() >= max_cols {
                        break;
                    }
                    headers.push(if s == 0 { x_base.clone() } else { format!("{x_base}:{}", s + 1) });
                }
            }
            for (r, row_slot) in grid.iter_mut().enumerate() {
                if x_subs == 0 {
                    if row_slot.len() < max_cols {
                        row_slot.push(apply_missing_tokens_to_cell(xy.materialized_x_cell_at(r), missing_tokens));
                    }
                } else {
                    for s in 0..x_subs {
                        if row_slot.len() >= max_cols {
                            break;
                        }
                        let cell = xy.x_cells.get(r).and_then(|x| x.get(s)).cloned().unwrap_or_default();
                        row_slot.push(apply_missing_tokens_to_cell(cell, missing_tokens));
                    }
                }
            }
            append_subcolumn_datasets_capped(&xy.data_sets, xy.y_subcolumn_mode.subcolumn_count(), col_cap, missing_tokens, &mut headers, &mut grid);
            xy.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Column(col) => {
            append_subcolumn_datasets_capped(&col.data_sets, col.subcolumn_mode.subcolumn_count(), col_cap, missing_tokens, &mut headers, &mut grid);
            col.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Grouped(grp) => {
            append_subcolumn_datasets_capped(&grp.data_sets, grp.subcolumn_mode.subcolumn_count(), col_cap, missing_tokens, &mut headers, &mut grid);
            grp.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::MultipleVariables(mv) => {
            headers.extend(mv.variables.iter().take(max_cols).map(|v| v.title.clone()));
            for (r, row_slot) in grid.iter_mut().enumerate() {
                row_slot.extend(
                    mv.variables
                        .iter()
                        .take(max_cols)
                        .map(|v| apply_missing_tokens_to_cell(v.cells.get(r).cloned().unwrap_or_default(), missing_tokens)),
                );
            }
            mv.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Contingency(ct) => {
            append_subcolumn_datasets_capped(&ct.data_sets, 1, col_cap, missing_tokens, &mut headers, &mut grid);
            ct.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Survival(surv) => {
            if headers.len() < max_cols {
                headers.push(if surv.time_title.trim().is_empty() { String::from("Elapsed Time") } else { surv.time_title.clone() });
            }
            for (r, row_slot) in grid.iter_mut().enumerate() {
                if row_slot.len() < max_cols {
                    let cell = surv.times.get(r).cloned().unwrap_or_default();
                    row_slot.push(apply_missing_tokens_to_cell(cell, missing_tokens));
                }
            }
            append_subcolumn_datasets_capped(&surv.cohorts, 1, col_cap, missing_tokens, &mut headers, &mut grid);
            surv.row_titles.iter().take(row_count).cloned().collect()
        }
        TableArchetype::PartsOfWhole(pow) => {
            append_subcolumn_datasets_capped(&pow.data_sets, 1, col_cap, missing_tokens, &mut headers, &mut grid);
            pow.slice_labels.iter().take(row_count).cloned().collect()
        }
        TableArchetype::Nested(nst) => {
            'hdr: for grp in &nst.groups {
                let units = grp.biological_unit_count().max(1);
                for u in 0..units {
                    if headers.len() >= max_cols {
                        break 'hdr;
                    }
                    let sub_title = grp.subcolumn_titles.get(u).map(String::as_str).unwrap_or("").trim();
                    headers.push(if sub_title.is_empty() { format!("{}:{}", grp.title, u + 1) } else { sub_title.to_owned() });
                }
            }
            for (r, row_slot) in grid.iter_mut().enumerate() {
                'row: for grp in &nst.groups {
                    let units = grp.biological_unit_count().max(1);
                    for u in 0..units {
                        if row_slot.len() >= max_cols {
                            break 'row;
                        }
                        let cell = grp.cells.get(r).and_then(|rc| rc.get(u)).cloned().unwrap_or_default();
                        row_slot.push(apply_missing_tokens_to_cell(cell, missing_tokens));
                    }
                }
            }
            nst.row_titles.iter().take(row_count).cloned().collect()
        }
    };
    Ok((headers, row_labels, grid))
}

/// Canonical internal `ResultSheet` grid extractor shared by `import_state` and `import_wizard`
/// (`CB-497`, `CB-424`), honoring `rs.analyzable_data`, `source_tab_id`, `active_tab_index`,
/// optional row/column preview caps, cell budgets, and missing-value sentinels.
pub(crate) fn extract_resultsheet_grid(
    rs: &curvebook_doc::ResultSheet,
    source_tab_id: Option<&str>,
    active_tab_index: Option<usize>,
    row_cap: Option<usize>,
    col_cap: Option<usize>,
    missing_tokens: &[&str],
) -> Result<ExtractedGrid, String> {
    if let Some(ds) = rs.analyzable_data.as_ref() {
        return extract_datasheet_grid(ds, row_cap, col_cap, missing_tokens);
    }
    let Some(tab) = source_tab_id
        .and_then(|tid| rs.tabs.iter().find(|t| t.id == tid))
        .or_else(|| active_tab_index.and_then(|idx| rs.tabs.get(idx)))
        .or_else(|| rs.tabs.first())
    else {
        return Ok((Vec::new(), Vec::new(), Vec::new()));
    };
    let row_count = row_cap.map_or(tab.rows.len(), |cap| tab.rows.len().min(cap));
    let raw_col_count = tab.column_headers.len().max(tab.rows.iter().take(row_count).map(Vec::len).max().unwrap_or(0));
    let col_count = col_cap.map_or(raw_col_count, |cap| raw_col_count.min(cap));
    check_extract_cell_budget(row_count, col_count, "internal result sheet extraction")?;
    let max_cols = col_cap.unwrap_or(usize::MAX);
    let headers: Vec<String> = tab.column_headers.iter().take(max_cols).cloned().collect();
    let row_labels: Vec<String> = tab.row_labels.iter().take(row_count).cloned().collect();
    let rows = tab
        .rows
        .iter()
        .take(row_count)
        .map(|r| {
            r.iter()
                .take(max_cols)
                .map(|rc| {
                    let cell = match rc {
                        ResultCell::Empty => Cell::empty(),
                        ResultCell::Number { value, .. } => Cell::number(*value),
                        ResultCell::Integer(n) => Cell::number(*n as f64),
                        ResultCell::PValue { raw, .. } => Cell::number(*raw),
                        ResultCell::Text(s) => Cell::text(s.clone()),
                        ResultCell::Boolean(b) => Cell::number(if *b { 1.0 } else { 0.0 }),
                        ResultCell::ConfidenceInterval { lower, upper } => {
                            if matches!(lower, CiBound::Unavailable) && matches!(upper, CiBound::Unavailable) {
                                Cell::text("Unavailable")
                            } else {
                                let lo = match lower {
                                    CiBound::Finite(v) => v.to_string(),
                                    CiBound::Open => String::from("-inf"),
                                    CiBound::Unavailable => String::from("Unavailable"),
                                };
                                let hi = match upper {
                                    CiBound::Finite(v) => v.to_string(),
                                    CiBound::Open => String::from("+inf"),
                                    CiBound::Unavailable => String::from("Unavailable"),
                                };
                                Cell::text(format!("[{lo}, {hi}]"))
                            }
                        }
                    };
                    apply_missing_tokens_to_cell(cell, missing_tokens)
                })
                .collect()
        })
        .collect();
    Ok((headers, row_labels, rows))
}
