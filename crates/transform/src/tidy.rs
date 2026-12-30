//! Tidy long-format table pivoting into wide CurveBook archetypes (`Xy`, `Column`, `Grouped`,
//! `MultipleVariables`).

use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{
    Cell, CellCoord, CellExclusionNote, CellValue, ColumnDesignHint, ColumnTable, DataSheet, DocError, FloatingNote, GroupedTable, MAX_DATA_SETS,
    MAX_ROWS, MAX_SUBCOLUMNS, MultipleVariablesTable, RectPt, SubcolumnMode, TableArchetype, TableKind, XColumnMode, XyTable, parse_import_number,
    validate_data_sets, validate_rows, validate_subcolumns, validate_title,
};
use curvebook_math::normalize_zero;
use serde::{Deserialize, Serialize};

use crate::archetype_convert::TargetArchetypeKind;
use crate::error::TransformError;
use crate::import::validate_cell_budget;

/// Column index mapping describing how a tidy long table should be pivoted into a wide [`DataSheet`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TidyColumnMapping {
    /// Optional zero-based column index supplying independent *X* values (producing an `XyTable`) or row-factor labels (producing a `GroupedTable`); `None` pivots into a `ColumnTable`.
    pub x_col: Option<usize>,
    /// Zero-based column index supplying treatment/data-set column names.
    pub group_col: usize,
    /// Optional zero-based column index identifying replicate/subject IDs within `(x_col, group_col)`; `None` assigns sequential replicate slots in row-appearance order.
    pub replicate_col: Option<usize>,
    /// Zero-based column index supplying the response *Y* measurement.
    pub value_col: usize,
    /// Optional zero-based boolean/flag/reason column index marking pivoted cells as `excluded = true` (and attaching [`curvebook_doc::CellExclusionNote`] text when non-boolean); `None` relies only on inline `*` tokens.
    pub excluded_col: Option<usize>,
}

#[derive(Debug, Clone)]
struct TidyRecord {
    x_token: Option<String>,
    x_num: Option<f64>,
    x_excluded: bool,
    group: String,
    replicate: String,
    value: Cell,
    exclusion_note: Option<(String, String)>,
}

#[derive(Debug, Clone, Copy, Default)]
struct TidySkippedCounts {
    blank_group: usize,
    missing_x: usize,
    empty_grouped_value: usize,
}

impl TidySkippedCounts {
    const fn total(self) -> usize {
        self.blank_group.saturating_add(self.missing_x).saturating_add(self.empty_grouped_value)
    }

    fn warnings(self) -> Vec<String> {
        let mut out = Vec::new();
        if self.blank_group > 0 {
            out.push(format!("skipped {} tidy row(s) with a blank group cell", self.blank_group));
        }
        if self.missing_x > 0 {
            out.push(format!("skipped {} tidy row(s) with empty or missing X value for XY import", self.missing_x));
        }
        if self.empty_grouped_value > 0 {
            out.push(format!("skipped {} tidy row(s) with blank X and empty value for Grouped import", self.empty_grouped_value));
        }
        out
    }
}

/// Pivot a long/tidy tabular dataset into a wide [`DataSheet`] (`Xy`, `Column`, `Grouped`, or `MultipleVariables`).
///
/// Handles `decimal_sep` (`'.'` or `','`), trailing `'*'` exclusion markers, optional
/// `excluded_col` flags/reasons, and ragged/short/missing rows without panicking. When rows are
/// dropped because of a blank group or missing *X*, a summary floating note is attached to the
/// resulting sheet.
pub fn pivot_tidy_long_to_datasheet(
    title: &str,
    headers: &[String],
    rows: &[Vec<String>],
    mapping: &TidyColumnMapping,
    target_kind: TargetArchetypeKind,
    decimal_sep: char,
) -> Result<DataSheet, TransformError> {
    pivot_tidy_long_to_datasheet_with_warnings(title, headers, rows, mapping, target_kind, decimal_sep).map(|(sheet, _)| sheet)
}

/// Pivot a long/tidy tabular dataset into a wide [`DataSheet`], returning any non-fatal row-skip
/// warnings alongside the sheet (also mirrored as a floating sheet note).
pub fn pivot_tidy_long_to_datasheet_with_warnings(
    title: &str,
    headers: &[String],
    rows: &[Vec<String>],
    mapping: &TidyColumnMapping,
    target_kind: TargetArchetypeKind,
    decimal_sep: char,
) -> Result<(DataSheet, Vec<String>), TransformError> {
    validate_title(title)?;
    if decimal_sep != '.' && decimal_sep != ',' {
        return Err(TransformError::InvalidSpec { message: format!("unsupported decimal separator `{decimal_sep}` (expected '.' or ',')") });
    }
    validate_tidy_mapping(headers, mapping, target_kind)?;
    let (records, skipped) = collect_tidy_records(rows, mapping, target_kind, decimal_sep)?;
    let mut warnings = skipped.warnings();
    if records.is_empty() {
        let message = if warnings.is_empty() {
            String::from("no valid non-empty tidy rows found to pivot")
        } else {
            format!("no valid non-empty tidy rows found to pivot ({})", warnings.join("; "))
        };
        return Err(TransformError::InvalidInput { message });
    }

    let mut sheet = match target_kind {
        TargetArchetypeKind::Column => pivot_tidy_to_column(title, headers, mapping, &records, &mut warnings),
        TargetArchetypeKind::Xy => pivot_tidy_to_xy(title, headers, mapping, &records, decimal_sep),
        TargetArchetypeKind::Grouped => pivot_tidy_to_grouped(title, headers, mapping, &records, decimal_sep),
        TargetArchetypeKind::MultipleVariables => pivot_tidy_to_mv(title, headers, mapping, &records, decimal_sep),
        TargetArchetypeKind::Contingency => {
            Err(TransformError::IncompatibleTable { operation: "pivot_tidy_long_to_datasheet", kind: TableKind::Contingency })
        }
    }?;
    if skipped.total() > 0 {
        let skipped_warnings = skipped.warnings();
        sheet.floating_notes.push(FloatingNote::new(
            format!("{}-tidy-skipped", sheet.id.as_str()),
            RectPt::new(12.0, 12.0, 280.0, 96.0),
            format!("Skipped {} row(s) during tidy import:\n{}", skipped.total(), skipped_warnings.join("\n")),
        ));
    }
    Ok((sheet, warnings))
}

fn validate_tidy_mapping(headers: &[String], mapping: &TidyColumnMapping, target_kind: TargetArchetypeKind) -> Result<(), TransformError> {
    if target_kind == TargetArchetypeKind::Xy && mapping.x_col.is_none() {
        return Err(TransformError::InvalidSpec { message: String::from("pivoting tidy data to Xy requires TidyColumnMapping.x_col") });
    }
    if !headers.is_empty() {
        let len = headers.len();
        check_col_idx("group_col", mapping.group_col, len)?;
        check_col_idx("value_col", mapping.value_col, len)?;
        if let Some(x) = mapping.x_col {
            check_col_idx("x_col", x, len)?;
        }
        if let Some(r) = mapping.replicate_col {
            check_col_idx("replicate_col", r, len)?;
        }
        if let Some(e) = mapping.excluded_col {
            check_col_idx("excluded_col", e, len)?;
        }
    }
    Ok(())
}

fn check_col_idx(name: &str, idx: usize, header_len: usize) -> Result<(), TransformError> {
    if idx >= header_len {
        return Err(TransformError::InvalidSpec { message: format!("tidy mapping `{name}` index {idx} out of bounds for {header_len} header(s)") });
    }
    Ok(())
}

fn collect_tidy_records(
    rows: &[Vec<String>],
    mapping: &TidyColumnMapping,
    target_kind: TargetArchetypeKind,
    decimal_sep: char,
) -> Result<(Vec<TidyRecord>, TidySkippedCounts), TransformError> {
    let mut records = Vec::new();
    let mut skipped = TidySkippedCounts::default();
    for (row_idx, row) in rows.iter().enumerate() {
        let group = row_cell_trimmed(row, mapping.group_col);
        if group.is_empty() {
            skipped.blank_group = skipped.blank_group.saturating_add(1);
            continue;
        }

        let (x_token, x_num, x_excluded) = match mapping.x_col {
            None => (None, None, false),
            Some(xc) => {
                let raw_x = row_cell_trimmed(row, xc);
                let (core_x, _) = strip_tidy_asterisk(raw_x);
                if core_x.is_empty() || is_missing_token(core_x) {
                    if target_kind == TargetArchetypeKind::Xy {
                        skipped.missing_x = skipped.missing_x.saturating_add(1);
                        continue;
                    }
                    (None, None, false)
                } else {
                    let parsed_x = parse_tidy_cell(raw_x, decimal_sep);
                    let num_x = parsed_x.active_number().or_else(|| match parsed_x.value {
                        CellValue::Number(n) if n.is_finite() => Some(normalize_zero(n)),
                        _ => None,
                    });
                    if target_kind == TargetArchetypeKind::Xy && num_x.is_none() {
                        return Err(TransformError::InvalidInput { message: format!("non-numeric X value `{raw_x}` at tidy row {}", row_idx + 1) });
                    }
                    (Some(core_x.to_owned()), num_x, parsed_x.excluded)
                }
            }
        };

        let raw_val = row_cell_trimmed(row, mapping.value_col);
        let mut cell = parse_tidy_cell(raw_val, decimal_sep);
        let mut exclusion_note =
            if cell.excluded { Some((String::from("asterisk-excluded"), format!("Tidy row {} marked with '*'", row_idx + 1))) } else { None };

        if let Some(ec) = mapping.excluded_col {
            let flag = row_cell_trimmed(row, ec);
            if let Some(note_text) = parse_exclusion_flag(flag, row_idx) {
                cell.excluded = true;
                exclusion_note = Some((String::from("excluded-column"), note_text));
            }
        }

        let replicate = mapping.replicate_col.map(|rc| row_cell_trimmed(row, rc).to_owned()).unwrap_or_default();

        if target_kind == TargetArchetypeKind::Grouped && mapping.x_col.is_some() && x_token.is_none() && cell.is_empty() && !cell.excluded {
            skipped.empty_grouped_value = skipped.empty_grouped_value.saturating_add(1);
            continue;
        }

        records.push(TidyRecord { x_token, x_num, x_excluded, group: group.to_owned(), replicate, value: cell, exclusion_note });
    }
    Ok((records, skipped))
}

fn row_cell_trimmed(row: &[String], col: usize) -> &str {
    row.get(col).map_or("", |s| s.trim())
}

fn is_missing_token(raw: &str) -> bool {
    raw.is_empty()
        || raw.eq_ignore_ascii_case("na")
        || raw.eq_ignore_ascii_case("n/a")
        || raw.eq_ignore_ascii_case("null")
        || raw.eq_ignore_ascii_case("nan")
}

fn strip_tidy_asterisk(raw: &str) -> (&str, bool) {
    let t = raw.trim();
    if let Some(rest) = t.strip_prefix('*') {
        (rest.strip_suffix('*').unwrap_or(rest).trim(), true)
    } else if let Some(rest) = t.strip_suffix('*') {
        (rest.trim(), true)
    } else {
        (t, false)
    }
}

fn parse_tidy_cell(raw: &str, decimal_sep: char) -> Cell {
    let (core, excluded) = strip_tidy_asterisk(raw);
    if is_missing_token(core) {
        return Cell { value: CellValue::Empty, excluded };
    }
    let mut cell = Cell::parse_import_token(core, decimal_sep, false);
    if excluded {
        cell.excluded = true;
    }
    cell
}

fn parse_exclusion_flag(flag: &str, row_idx: usize) -> Option<String> {
    let trimmed = flag.trim();
    if is_missing_token(trimmed)
        || trimmed == "-"
        || trimmed.eq_ignore_ascii_case("false")
        || trimmed.eq_ignore_ascii_case("no")
        || trimmed.eq_ignore_ascii_case("n")
        || trimmed.eq_ignore_ascii_case("f")
        || trimmed.eq_ignore_ascii_case("none")
        || trimmed.eq_ignore_ascii_case("nil")
    {
        return None;
    }
    if parse_import_number(trimmed, '.', None).is_some_and(|v| v == 0.0) || parse_import_number(trimmed, ',', None).is_some_and(|v| v == 0.0) {
        return None;
    }
    if trimmed == "1"
        || trimmed == "*"
        || trimmed.eq_ignore_ascii_case("true")
        || trimmed.eq_ignore_ascii_case("yes")
        || trimmed.eq_ignore_ascii_case("y")
        || trimmed.eq_ignore_ascii_case("t")
        || trimmed.eq_ignore_ascii_case("x")
        || trimmed.eq_ignore_ascii_case("excluded")
        || trimmed.eq_ignore_ascii_case("exclude")
    {
        return Some(format!("Tidy row {} flagged excluded ({trimmed})", row_idx + 1));
    }
    Some(trimmed.to_owned())
}

type ExclusionDetail = (String, String);
type PlacedCell = (Cell, Option<ExclusionDetail>);
type PlacedCellGrid = BTreeMap<(usize, usize, usize), PlacedCell>;

fn allocate_named_rep_slot(
    placed: &PlacedCellGrid,
    r: usize,
    g: usize,
    base: usize,
    overflow_start: usize,
    collisions: &mut usize,
) -> Result<usize, TransformError> {
    if !placed.contains_key(&(r, g, base)) {
        return Ok(base);
    }
    *collisions += 1;
    let mut s = overflow_start;
    loop {
        if s >= MAX_SUBCOLUMNS {
            return Err(DocError::TooManySubcolumns { count: s + 1, max: MAX_SUBCOLUMNS }.into());
        }
        if !placed.contains_key(&(r, g, s)) {
            return Ok(s);
        }
        s += 1;
    }
}

fn pivot_tidy_to_column(
    title: &str,
    headers: &[String],
    mapping: &TidyColumnMapping,
    records: &[TidyRecord],
    warnings: &mut Vec<String>,
) -> Result<DataSheet, TransformError> {
    let mut group_names: Vec<String> = Vec::new();
    let mut group_map: BTreeMap<String, usize> = BTreeMap::new();
    for rec in records {
        validate_title(&rec.group)?;
        ensure_group_slot(&rec.group, &mut group_names, &mut group_map)?;
    }

    let mut placed: PlacedCellGrid = BTreeMap::new();
    let mut collisions = 0_usize;
    let rows = if mapping.replicate_col.is_some() {
        let row_key = |rec: &TidyRecord| -> Option<(String, String)> {
            if rec.replicate.is_empty() {
                None
            } else if mapping.x_col.is_some() {
                Some((grouped_row_key(rec), rec.replicate.clone()))
            } else {
                Some((String::new(), rec.replicate.clone()))
            }
        };
        let mut base_row_map: BTreeMap<(String, String), usize> = BTreeMap::new();
        for rec in records {
            if let Some(key) = row_key(rec)
                && !base_row_map.contains_key(&key)
            {
                let idx = base_row_map.len();
                if idx >= MAX_ROWS {
                    return Err(DocError::TooManyRows { count: idx + 1, max: MAX_ROWS }.into());
                }
                base_row_map.insert(key, idx);
            }
        }
        let base_rows = base_row_map.len();
        let mut group_key_occ: BTreeMap<(usize, String, String), usize> = BTreeMap::new();
        let mut overflow_row_map: BTreeMap<(String, String, usize), usize> = BTreeMap::new();
        let mut next_overflow_row = base_rows;
        let mut empty_rep_next_row: BTreeMap<usize, usize> = BTreeMap::new();

        for rec in records {
            let Some(&g) = group_map.get(&rec.group) else { continue };
            let r = if let Some((xk, rk)) = row_key(rec) {
                let occ_slot = group_key_occ.entry((g, xk.clone(), rk.clone())).or_insert(0);
                let occ = *occ_slot;
                *occ_slot += 1;
                if occ == 0 {
                    *base_row_map.get(&(xk, rk)).unwrap_or(&0)
                } else {
                    collisions += 1;
                    if let Some(&ov_r) = overflow_row_map.get(&(xk.clone(), rk.clone(), occ)) {
                        ov_r
                    } else {
                        if next_overflow_row >= MAX_ROWS {
                            return Err(DocError::TooManyRows { count: next_overflow_row + 1, max: MAX_ROWS }.into());
                        }
                        let ov_r = next_overflow_row;
                        next_overflow_row += 1;
                        overflow_row_map.insert((xk, rk, occ), ov_r);
                        ov_r
                    }
                }
            } else {
                let cursor = empty_rep_next_row.entry(g).or_insert(next_overflow_row);
                if *cursor < next_overflow_row {
                    *cursor = next_overflow_row;
                }
                let r = *cursor;
                if r >= MAX_ROWS {
                    return Err(DocError::TooManyRows { count: r + 1, max: MAX_ROWS }.into());
                }
                *cursor += 1;
                next_overflow_row = next_overflow_row.max(r + 1);
                r
            };
            placed.insert((r, g, 0), apply_tidy_x_exclusion(rec));
        }
        let max_row = placed.keys().map(|(r, _, _)| r + 1).max().unwrap_or(0);
        max_row.max(1)
    } else {
        let mut col_counts: Vec<usize> = vec![0; group_names.len()];
        for rec in records {
            let Some(&g) = group_map.get(&rec.group) else { continue };
            let Some(count_slot) = col_counts.get_mut(g) else { continue };
            let r = *count_slot;
            if r >= MAX_ROWS {
                return Err(DocError::TooManyRows { count: r + 1, max: MAX_ROWS }.into());
            }
            *count_slot += 1;
            placed.insert((r, g, 0), apply_tidy_x_exclusion(rec));
        }
        col_counts.into_iter().max().unwrap_or(0).max(1)
    };

    validate_data_sets(group_names.len())?;
    validate_rows(rows)?;
    validate_cell_budget(rows, group_names.len(), 1, 0, "tidy Column pivot")?;
    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, group_names.len(), rows)?;
    for (ds, name) in col.data_sets.iter_mut().zip(group_names) {
        ds.title = name;
    }
    let notes = fill_y_cells_and_notes(&mut col.data_sets, placed);

    let mut sheet = DataSheet::new(make_sheet_id("tidy", title), title, TableArchetype::Column(col))?;
    sheet.exclusion_notes = notes;
    append_tidy_collision_note(&mut sheet, collisions, "overflow rows");
    if let Some(x_idx) = mapping.x_col
        && mapping.replicate_col.is_none()
    {
        let mut x_per_group: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for rec in records {
            if let Some(tok) = rec.x_token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                x_per_group.entry(rec.group.as_str()).or_default().insert(tok);
            }
        }
        let pooled_groups: Vec<&str> = x_per_group.iter().filter_map(|(&g, xs)| (xs.len() > 1).then_some(g)).collect();
        if !pooled_groups.is_empty() {
            let x_name = headers.get(x_idx).map(|s| s.trim()).filter(|s| !s.is_empty()).unwrap_or("X");
            let msg = format!(
                "Column table ignores mapped X column `{x_name}` without a replicate column; observations across multiple `{x_name}` values were pooled into replicates for group(s): {}. Use target_kind `Xy` or `Grouped` to preserve `{x_name}`.",
                pooled_groups.join(", ")
            );
            warnings.push(msg.clone());
            sheet.floating_notes.push(FloatingNote::new(format!("{}-tidy-x-pooled", sheet.id.as_str()), RectPt::new(12.0, 84.0, 320.0, 72.0), msg));
        }
    }
    Ok(sheet)
}

fn count_significant_digits(int_part: &str, frac_part: Option<&str>) -> usize {
    let int_trimmed = int_part.trim_start_matches('0');
    if !int_trimmed.is_empty() {
        int_trimmed.len().saturating_add(frac_part.map_or(0, str::len))
    } else {
        frac_part.map_or(0, |f| f.trim_start_matches('0').len())
    }
}

/// Parse a canonical, lossless finite replicate number under `decimal_sep`, leaving leading-zero
/// IDs (`"001"`), >15-significant-digit IDs (`"00012345678901234567"`), opposite-locale decimals
/// (`"1.2"` under `','`), ambiguous 3-digit comma tokens (`"1,000"` under `','`), and nonzero
/// underflow (`"1e-999"`) as `None` so callers keep verbatim text.
fn parse_replicate_number(s: &str, decimal_sep: char) -> Option<f64> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let body = trimmed.strip_prefix(['+', '-']).unwrap_or(trimmed);
    if body.is_empty() {
        return None;
    }
    let (mantissa, exp_part) = match body.find(['e', 'E']) {
        Some(pos) => (body.get(..pos)?, Some(body.get(pos + 1..)?)),
        None => (body, None),
    };
    if let Some(exp) = exp_part {
        let exp_digits = exp.strip_prefix(['+', '-']).unwrap_or(exp);
        if exp_digits.is_empty() || !exp_digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
    }
    let (int_part, frac_part) = match mantissa.split_once(decimal_sep) {
        Some((i, f)) => {
            if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            (i, Some(f))
        }
        None => (mantissa, None),
    };
    if int_part.is_empty() || !int_part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if int_part.len() > 1 && int_part.starts_with('0') {
        return None;
    }
    if decimal_sep == ','
        && let Some(frac) = frac_part
        && int_part.len() <= 3
        && !int_part.starts_with('0')
        && frac.len() == 3
    {
        return None;
    }
    if count_significant_digits(int_part, frac_part) > 15 {
        return None;
    }
    parse_import_number(trimmed, decimal_sep, None).map(normalize_zero)
}

fn append_tidy_collision_note(sheet: &mut DataSheet, collisions: usize, shift_target: &str) {
    if collisions > 0 {
        sheet.floating_notes.push(FloatingNote::new(
            format!("{}-tidy-qc", sheet.id.as_str()),
            RectPt::new(12.0, 12.0, 260.0, 64.0),
            format!("Warning: {collisions} replicate slot collision(s) shifted to {shift_target}"),
        ));
    }
}

fn pivot_tidy_to_xy(
    title: &str,
    headers: &[String],
    mapping: &TidyColumnMapping,
    records: &[TidyRecord],
    decimal_sep: char,
) -> Result<DataSheet, TransformError> {
    let mut group_names = Vec::new();
    let mut group_map = BTreeMap::new();
    let mut x_by_bits: BTreeMap<u64, f64> = BTreeMap::new();
    let mut x_any_active_bits: BTreeSet<u64> = BTreeSet::new();
    let mut x_any_excluded_bits: BTreeSet<u64> = BTreeSet::new();

    for rec in records {
        validate_title(&rec.group)?;
        ensure_group_slot(&rec.group, &mut group_names, &mut group_map)?;
        if let Some(x) = rec.x_num {
            let nx = normalize_zero(x);
            let bits = nx.to_bits();
            if !x_by_bits.contains_key(&bits) {
                if x_by_bits.len() >= MAX_ROWS {
                    return Err(DocError::TooManyRows { count: x_by_bits.len() + 1, max: MAX_ROWS }.into());
                }
                x_by_bits.insert(bits, nx);
            }
            if rec.x_excluded {
                x_any_excluded_bits.insert(bits);
            } else {
                x_any_active_bits.insert(bits);
            }
        }
    }
    if x_by_bits.is_empty() {
        return Err(TransformError::InvalidInput { message: String::from("no finite numeric X entries available for Xy pivot") });
    }
    let x_row_excluded = |bits: u64| x_any_excluded_bits.contains(&bits) && !x_any_active_bits.contains(&bits);

    let mut x_vals: Vec<f64> = x_by_bits.into_values().collect();
    x_vals.sort_unstable_by(f64::total_cmp);
    let x_row_by_bits: BTreeMap<u64, usize> = x_vals.iter().enumerate().map(|(r, &x)| (normalize_zero(x).to_bits(), r)).collect();

    let (use_named_reps, rep_slots) = build_replicate_slot_map(records, mapping.replicate_col.is_some(), decimal_sep)?;
    let mut placed: PlacedCellGrid = BTreeMap::new();
    let mut next_auto: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut max_sub = 0_usize;
    let mut collisions = 0_usize;

    for rec in records {
        let Some(&g) = group_map.get(&rec.group) else { continue };
        let Some(x) = rec.x_num else { continue };
        let bits = normalize_zero(x).to_bits();
        let Some(&r) = x_row_by_bits.get(&bits) else { continue };

        let slot = if use_named_reps {
            let base = *rep_slots.get(&rec.replicate).unwrap_or(&0);
            allocate_named_rep_slot(&placed, r, g, base, rep_slots.len(), &mut collisions)?
        } else {
            let cursor = next_auto.entry((r, g)).or_insert(0);
            let s = *cursor;
            if s >= MAX_SUBCOLUMNS {
                return Err(DocError::TooManySubcolumns { count: s + 1, max: MAX_SUBCOLUMNS }.into());
            }
            *cursor += 1;
            s
        };
        let mut cell = rec.value.clone();
        let mut note = rec.exclusion_note.clone();
        if rec.x_excluded && !x_row_excluded(bits) {
            cell.excluded = true;
            if note.is_none() {
                note = Some((String::from("asterisk-excluded"), String::from("X coordinate marked excluded")));
            }
        }
        placed.insert((r, g, slot), (cell, note));
        if slot > max_sub {
            max_sub = slot;
        }
    }

    let subcol_count = (max_sub + 1).max(rep_slots.len()).max(1);
    validate_data_sets(group_names.len())?;
    validate_rows(x_vals.len())?;
    validate_subcolumns(subcol_count)?;
    if let Some(xc) = mapping.x_col
        && let Some(h) = headers.get(xc)
    {
        validate_title(h.trim())?;
    }
    validate_cell_budget(x_vals.len(), group_names.len(), subcol_count, 1, "tidy XY pivot")?;

    let mut xy = XyTable::new_with_x_mode(
        XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
        SubcolumnMode::RawReplicates(subcol_count),
        group_names.len(),
        x_vals.len(),
    )?;
    if let Some(xc) = mapping.x_col
        && let Some(h) = headers.get(xc)
        && !h.trim().is_empty()
    {
        xy.x_title = h.trim().to_owned();
    }
    for (x_row, &x) in xy.x_cells.iter_mut().zip(x_vals.iter()) {
        if let Some(cell) = x_row.first_mut() {
            *cell = Cell { value: CellValue::Number(x), excluded: x_row_excluded(normalize_zero(x).to_bits()) };
        }
    }
    for (ds, name) in xy.data_sets.iter_mut().zip(group_names) {
        ds.title = name;
    }

    let notes = fill_y_cells_and_notes(&mut xy.data_sets, placed);
    let mut sheet = DataSheet::new(make_sheet_id("tidy", title), title, TableArchetype::Xy(xy))?;
    sheet.exclusion_notes = notes;
    append_tidy_collision_note(&mut sheet, collisions, "adjacent subcolumns");
    Ok(sheet)
}

fn apply_tidy_x_exclusion(rec: &TidyRecord) -> PlacedCell {
    let mut cell = rec.value.clone();
    let mut note = rec.exclusion_note.clone();
    if rec.x_excluded {
        cell.excluded = true;
        if note.is_none() {
            note = Some((String::from("asterisk-excluded"), String::from("X coordinate marked excluded")));
        }
    }
    (cell, note)
}

fn pivot_tidy_to_grouped(
    title: &str,
    headers: &[String],
    mapping: &TidyColumnMapping,
    records: &[TidyRecord],
    decimal_sep: char,
) -> Result<DataSheet, TransformError> {
    let mut group_names = Vec::new();
    let mut group_map = BTreeMap::new();
    for rec in records {
        validate_title(&rec.group)?;
        ensure_group_slot(&rec.group, &mut group_names, &mut group_map)?;
    }

    let (row_titles, row_lookup) = build_grouped_row_index(mapping.x_col.is_some(), records)?;
    let (use_named_reps, rep_slots) = build_replicate_slot_map(records, mapping.replicate_col.is_some(), decimal_sep)?;

    let mut placed: PlacedCellGrid = BTreeMap::new();
    let mut next_row_or_sub: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    let mut max_sub = 0_usize;
    let mut extra_rows = row_titles.len();
    let mut collisions = 0_usize;

    for rec in records {
        let Some(&g) = group_map.get(&rec.group) else { continue };
        let placed_cell = apply_tidy_x_exclusion(rec);
        if mapping.x_col.is_some() {
            let key = grouped_row_key(rec);
            let Some(&r) = row_lookup.get(&key) else { continue };
            let s = if use_named_reps {
                let base = *rep_slots.get(&rec.replicate).unwrap_or(&0);
                allocate_named_rep_slot(&placed, r, g, base, rep_slots.len(), &mut collisions)?
            } else {
                let cursor = next_row_or_sub.entry((r, g)).or_insert(0);
                let slot = *cursor;
                if slot >= MAX_SUBCOLUMNS {
                    return Err(DocError::TooManySubcolumns { count: slot + 1, max: MAX_SUBCOLUMNS }.into());
                }
                *cursor += 1;
                slot
            };
            placed.insert((r, g, s), placed_cell);
            if s > max_sub {
                max_sub = s;
            }
        } else {
            let s = if use_named_reps { *rep_slots.get(&rec.replicate).unwrap_or(&0) } else { 0 };
            let cursor = next_row_or_sub.entry((g, s)).or_insert(0);
            let r = *cursor;
            if r >= MAX_ROWS {
                return Err(DocError::TooManyRows { count: r + 1, max: MAX_ROWS }.into());
            }
            *cursor += 1;
            if r >= extra_rows {
                extra_rows = r + 1;
            }
            if s > max_sub {
                max_sub = s;
            }
            placed.insert((r, g, s), placed_cell);
        }
    }

    let row_count = extra_rows.max(1);
    validate_rows(row_count)?;
    let mut final_row_titles = row_titles;
    while final_row_titles.len() < row_count {
        final_row_titles.push(format!("Row {}", final_row_titles.len() + 1));
    }
    for rt in &final_row_titles {
        validate_title(rt)?;
    }

    let subcol_count = (max_sub + 1).max(rep_slots.len()).max(1);
    validate_data_sets(group_names.len())?;
    validate_rows(row_count)?;
    validate_subcolumns(subcol_count)?;
    if let Some(xc) = mapping.x_col
        && let Some(h) = headers.get(xc)
    {
        validate_title(h.trim())?;
    }
    if let Some(h) = headers.get(mapping.group_col) {
        validate_title(h.trim())?;
    }
    validate_cell_budget(row_count, group_names.len(), subcol_count, 0, "tidy Grouped pivot")?;

    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(subcol_count), group_names.len(), row_count)?;
    grouped.row_titles = final_row_titles;
    if let Some(xc) = mapping.x_col
        && let Some(h) = headers.get(xc)
        && !h.trim().is_empty()
    {
        grouped.row_factor_title = h.trim().to_owned();
    }
    if let Some(h) = headers.get(mapping.group_col)
        && !h.trim().is_empty()
    {
        grouped.column_factor_title = h.trim().to_owned();
    }
    for (ds, name) in grouped.data_sets.iter_mut().zip(group_names) {
        ds.title = name;
    }

    let notes = fill_y_cells_and_notes(&mut grouped.data_sets, placed);
    let mut sheet = DataSheet::new(make_sheet_id("tidy", title), title, TableArchetype::Grouped(grouped))?;
    sheet.exclusion_notes = notes;
    append_tidy_collision_note(&mut sheet, collisions, "adjacent subcolumns");
    Ok(sheet)
}

fn pivot_tidy_to_mv(
    title: &str,
    headers: &[String],
    mapping: &TidyColumnMapping,
    records: &[TidyRecord],
    decimal_sep: char,
) -> Result<DataSheet, TransformError> {
    let rows = records.len();
    validate_rows(rows)?;
    let has_x = mapping.x_col.is_some();
    let has_rep = mapping.replicate_col.is_some();
    let var_count = 2 + usize::from(has_x) + usize::from(has_rep);
    validate_data_sets(var_count)?;
    let x_title = header_or(headers, mapping.x_col, "X");
    let grp_title = header_or(headers, Some(mapping.group_col), "Group");
    let rep_title = header_or(headers, mapping.replicate_col, "Replicate");
    let val_title = header_or(headers, Some(mapping.value_col), "Value");
    validate_title(&x_title)?;
    validate_title(&grp_title)?;
    validate_title(&rep_title)?;
    validate_title(&val_title)?;
    validate_cell_budget(rows, var_count, 1, 0, "tidy MultipleVariables pivot")?;
    let mut mv = MultipleVariablesTable::new(var_count, rows)?;

    let mut next_idx = 0_usize;
    let x_var = has_x.then(|| {
        let i = next_idx;
        next_idx += 1;
        if let Some(v) = mv.variables.get_mut(i) {
            v.title = x_title;
        }
        i
    });
    let grp_var = next_idx;
    next_idx += 1;
    if let Some(v) = mv.variables.get_mut(grp_var) {
        v.title = grp_title;
    }
    let rep_var = has_rep.then(|| {
        let i = next_idx;
        next_idx += 1;
        if let Some(v) = mv.variables.get_mut(i) {
            v.title = rep_title;
        }
        i
    });
    let val_var = next_idx;
    if let Some(v) = mv.variables.get_mut(val_var) {
        v.title = val_title;
    }

    let mut notes = Vec::new();
    for (r, rec) in records.iter().enumerate() {
        if let Some(xi) = x_var {
            let x_cell = match (rec.x_num, rec.x_token.as_ref()) {
                (Some(n), _) => Cell { value: CellValue::Number(n), excluded: rec.x_excluded },
                (None, Some(tok)) => Cell { value: CellValue::Text(tok.clone()), excluded: rec.x_excluded },
                (None, None) => Cell::empty(),
            };
            let is_excl = x_cell.excluded;
            if let Some(slot) = mv.variables.get_mut(xi).and_then(|v| v.cells.get_mut(r)) {
                *slot = x_cell;
            }
            if is_excl {
                notes.push(CellExclusionNote {
                    coord: CellCoord::new(r, xi, 0),
                    reason_tag: String::from("asterisk-excluded"),
                    note: String::from("X coordinate marked with '*'"),
                    timestamp_utc: String::new(),
                });
            }
        }
        if let Some(slot) = mv.variables.get_mut(grp_var).and_then(|v| v.cells.get_mut(r)) {
            *slot = Cell::text(rec.group.clone());
        }
        if let Some(ri) = rep_var
            && !rec.replicate.is_empty()
            && let Some(slot) = mv.variables.get_mut(ri).and_then(|v| v.cells.get_mut(r))
        {
            *slot = match parse_replicate_number(&rec.replicate, decimal_sep) {
                Some(n) => Cell::number(n),
                None => Cell::text(rec.replicate.clone()),
            };
        }
        if let Some(slot) = mv.variables.get_mut(val_var).and_then(|v| v.cells.get_mut(r)) {
            *slot = rec.value.clone();
        }
        if rec.value.excluded {
            let (tag, note) = rec.exclusion_note.clone().unwrap_or_else(|| (String::from("excluded"), String::from("Excluded value")));
            notes.push(CellExclusionNote { coord: CellCoord::new(r, val_var, 0), reason_tag: tag, note, timestamp_utc: String::new() });
        }
    }
    for var in &mut mv.variables {
        var.refresh_inferred_role();
    }

    let mut sheet = DataSheet::new(make_sheet_id("tidy", title), title, TableArchetype::MultipleVariables(mv))?;
    notes.sort_by_key(|n| n.coord);
    sheet.exclusion_notes = notes;
    Ok(sheet)
}

fn header_or(headers: &[String], col: Option<usize>, fallback: &str) -> String {
    col.and_then(|c| headers.get(c)).map(|s| s.trim()).filter(|s| !s.is_empty()).map_or_else(|| String::from(fallback), str::to_owned)
}

fn fill_y_cells_and_notes(data_sets: &mut [curvebook_doc::DataSetColumn], placed: PlacedCellGrid) -> Vec<CellExclusionNote> {
    let mut notes = Vec::new();
    for ((r, c, s), (cell, maybe_note)) in placed {
        if let Some(slot) = data_sets.get_mut(c).and_then(|d| d.cells.get_mut(r)).and_then(|row| row.get_mut(s)) {
            *slot = cell.clone();
        }
        if cell.excluded {
            let (tag, note) = maybe_note.unwrap_or_else(|| (String::from("excluded"), String::from("Excluded value")));
            notes.push(CellExclusionNote { coord: CellCoord::new(r, c, s), reason_tag: tag, note, timestamp_utc: String::new() });
        }
    }
    notes.sort_by_key(|n| n.coord);
    notes
}

fn ensure_group_slot(name: &str, names: &mut Vec<String>, map: &mut BTreeMap<String, usize>) -> Result<usize, TransformError> {
    if let Some(&idx) = map.get(name) {
        Ok(idx)
    } else {
        if names.len() >= MAX_DATA_SETS {
            return Err(DocError::TooManyDataSets { count: names.len() + 1, max: MAX_DATA_SETS }.into());
        }
        let idx = names.len();
        names.push(name.to_owned());
        map.insert(name.to_owned(), idx);
        Ok(idx)
    }
}

fn build_replicate_slot_map(
    records: &[TidyRecord],
    has_replicate_col: bool,
    decimal_sep: char,
) -> Result<(bool, BTreeMap<String, usize>), TransformError> {
    if !has_replicate_col {
        return Ok((false, BTreeMap::new()));
    }
    let mut keys: BTreeSet<String> = BTreeSet::new();
    for r in records {
        if !keys.contains(&r.replicate) {
            if keys.len() >= MAX_SUBCOLUMNS {
                return Err(DocError::TooManySubcolumns { count: keys.len() + 1, max: MAX_SUBCOLUMNS }.into());
            }
            keys.insert(r.replicate.clone());
        }
    }
    if keys.is_empty() {
        return Ok((false, BTreeMap::new()));
    }
    let mut ordered: Vec<(Option<f64>, String)> = keys.into_iter().map(|k| (parse_replicate_number(&k, decimal_sep), k)).collect();
    // Strict total order: finite numeric keys precede non-numeric text keys.
    ordered.sort_by(|(na, a), (nb, b)| match (na, nb) {
        (Some(x), Some(y)) => x.total_cmp(y).then_with(|| a.cmp(b)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => a.cmp(b),
    });
    let map = ordered.into_iter().enumerate().map(|(idx, (_, k))| (k, idx)).collect();
    Ok((true, map))
}

fn grouped_row_key(rec: &TidyRecord) -> String {
    match (&rec.x_token, rec.x_num) {
        (Some(tok), _) => tok.clone(),
        (None, Some(n)) => format_compact_f64(n),
        (None, None) => String::from("(Missing)"),
    }
}

fn build_grouped_row_index(has_x_col: bool, records: &[TidyRecord]) -> Result<(Vec<String>, BTreeMap<String, usize>), TransformError> {
    if !has_x_col {
        return Ok((Vec::new(), BTreeMap::new()));
    }
    let all_numeric = records.iter().filter(|r| r.x_token.is_some()).all(|r| r.x_num.is_some());

    if all_numeric && records.iter().any(|r| r.x_num.is_some()) {
        let mut by_bits: BTreeMap<u64, String> = BTreeMap::new();
        for rec in records {
            if let Some(n) = rec.x_num {
                let norm = normalize_zero(n);
                let bits = norm.to_bits();
                if !by_bits.contains_key(&bits) {
                    if by_bits.len() >= MAX_ROWS {
                        return Err(DocError::TooManyRows { count: by_bits.len() + 1, max: MAX_ROWS }.into());
                    }
                    let label = rec.x_token.clone().unwrap_or_else(|| format_compact_f64(norm));
                    by_bits.insert(bits, label);
                }
            }
        }
        let mut pairs: Vec<(f64, String, Vec<String>)> = Vec::new();
        let mut num_by_key: BTreeMap<u64, Vec<String>> = BTreeMap::new();
        for rec in records {
            if let Some(n) = rec.x_num {
                let norm = normalize_zero(n);
                num_by_key.entry(norm.to_bits()).or_default().push(grouped_row_key(rec));
            }
        }
        for (bits, label) in by_bits {
            let n = f64::from_bits(bits);
            let keys = num_by_key.remove(&bits).unwrap_or_default();
            pairs.push((n, label, keys));
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut titles = Vec::with_capacity(pairs.len());
        let mut lookup = BTreeMap::new();
        for (idx, (_, label, raw_keys)) in pairs.into_iter().enumerate() {
            titles.push(label);
            for k in raw_keys {
                lookup.insert(k, idx);
            }
        }
        if records.iter().any(|r| r.x_token.is_none() && r.x_num.is_none()) {
            if titles.len() >= MAX_ROWS {
                return Err(DocError::TooManyRows { count: titles.len() + 1, max: MAX_ROWS }.into());
            }
            let idx = titles.len();
            titles.push(String::from("(Missing)"));
            lookup.insert(String::from("(Missing)"), idx);
        }
        return Ok((titles, lookup));
    }

    let mut titles = Vec::new();
    let mut lookup = BTreeMap::new();
    for rec in records {
        let key = grouped_row_key(rec);
        if let std::collections::btree_map::Entry::Vacant(slot) = lookup.entry(key) {
            if titles.len() >= MAX_ROWS {
                return Err(DocError::TooManyRows { count: titles.len() + 1, max: MAX_ROWS }.into());
            }
            let idx = titles.len();
            titles.push(slot.key().clone());
            slot.insert(idx);
        }
    }
    Ok((titles, lookup))
}

pub(crate) fn format_compact_f64(value: f64) -> String {
    curvebook_math::format_exact_float(value)
}

pub(crate) fn make_sheet_id(prefix: &str, title: &str) -> String {
    let mut slug = String::from(prefix);
    slug.push('-');
    let mut prev_dash = true;
    for ch in title.chars() {
        if slug.len() >= 48 {
            break;
        }
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash {
            slug.push('-');
            prev_dash = true;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() || slug == prefix { format!("{prefix}-sheet") } else { slug }
}

#[cfg(test)]
mod tidy_pivot_tests {
    use curvebook_doc::{DataSheet, DocError, MAX_SUBCOLUMNS};

    use super::{TidyColumnMapping, pivot_tidy_long_to_datasheet};
    use crate::archetype_convert::TargetArchetypeKind as K;
    use crate::error::TransformError;
    use crate::test_helpers as th;

    fn strs(xs: &[&str]) -> Vec<String> {
        xs.iter().map(|&s| s.to_owned()).collect()
    }

    fn pivot(hdrs: &[&str], rows: &[Vec<String>], rep: Option<usize>, kind: K) -> Result<DataSheet, TransformError> {
        let map =
            TidyColumnMapping { x_col: Some(0), group_col: 1, replicate_col: rep, value_col: if rep.is_some() { 3 } else { 2 }, excluded_col: None };
        pivot_tidy_long_to_datasheet("Tidy", &strs(hdrs), rows, &map, kind, '.')
    }

    #[test]
    fn aud_04_01_mixed_numeric_and_text_replicate_labels_never_panic() {
        let mut rows = Vec::new();
        for i in 1..=20 {
            rows.push(strs(&["1", "A", &format!("{i}"), &format!("{i}")]));
            rows.push(strs(&["1", "A", &format!("{i}a"), &format!("{}", i + 100)]));
            rows.push(strs(&["1", "A", &format!("-{i}"), &format!("{}", i + 200)]));
        }
        let h = ["X", "Group", "Rep", "Val"];
        assert_eq!(th::into_xy(pivot(&h, &rows, Some(2), K::Xy).unwrap()).y_subcolumn_mode.subcolumn_count(), 60);
        assert_eq!(th::into_grp(pivot(&h, &rows, Some(2), K::Grouped).unwrap()).subcolumn_mode.subcolumn_count(), 60);
    }

    #[test]
    fn aud_04_21_duplicate_replicate_collisions_fail_fast_at_max_subcolumns() {
        let rows = vec![strs(&["1", "A", "R1", "5"]); MAX_SUBCOLUMNS + 2000];
        for k in [K::Xy, K::Grouped] {
            assert!(matches!(pivot(&["X", "Group", "Rep", "Val"], &rows, Some(2), k), Err(TransformError::Doc(DocError::TooManySubcolumns { .. }))));
        }
    }

    #[test]
    fn aud_04_44_starred_missing_x_tokens_treated_as_missing_not_literal_text() {
        let rows: Vec<_> = [("1", "A", "10"), ("10", "A", "20"), ("2", "A", "30"), ("NA*", "A", "40"), ("*", "A", "50")]
            .into_iter()
            .map(|(x, g, v)| strs(&[x, g, v]))
            .collect();
        let h = ["X", "Group", "Val"];
        assert_eq!(th::into_grp(pivot(&h, &rows, None, K::Grouped).unwrap()).row_titles, vec!["1", "2", "10", "(Missing)"]);
        assert_eq!(th::into_xy(pivot(&h, &rows, None, K::Xy).unwrap()).row_count(), 3);
    }

    #[test]
    fn starred_missing_value_tokens_preserve_excluded_flag() {
        use curvebook_doc::{Cell, CellCoord, CellValue};

        let map = TidyColumnMapping { x_col: None, group_col: 0, replicate_col: None, value_col: 1, excluded_col: None };
        let rows: Vec<Vec<String>> =
            [("Ctrl", "10"), ("Ctrl", "NA*"), ("Ctrl", "*"), ("Ctrl", "N/A*"), ("Ctrl", "NULL*"), ("Ctrl", "NaN*"), ("Ctrl", "NA")]
                .into_iter()
                .map(|(g, v)| strs(&[g, v]))
                .collect();
        let sheet = pivot_tidy_long_to_datasheet("Tidy", &strs(&["Group", "Value"]), &rows, &map, K::Column, '.').unwrap();
        assert_eq!(sheet.cell(CellCoord::new(0, 0, 0)).unwrap(), &Cell::number(10.0));
        for (r, row) in rows.iter().enumerate().take(6).skip(1) {
            assert_eq!(sheet.cell(CellCoord::new(r, 0, 0)).unwrap(), &Cell { value: CellValue::Empty, excluded: true }, "row {r} ({})", row[1]);
            assert!(sheet.exclusion_note(CellCoord::new(r, 0, 0)).is_some(), "row {r} should have exclusion note");
        }
        assert_eq!(sheet.cell(CellCoord::new(6, 0, 0)).unwrap(), &Cell::empty());
        assert!(sheet.exclusion_note(CellCoord::new(6, 0, 0)).is_none());
    }

    #[test]
    fn replicate_ids_and_ambiguous_tokens_stay_verbatim_text() {
        use curvebook_doc::{Cell, TableArchetype, VariableRole};

        let h = ["X", "Group", "Rep", "Val"];
        let dot_cases: &[(&str, Cell)] = &[
            ("001", Cell::text("001")),
            ("007", Cell::text("007")),
            ("00", Cell::text("00")),
            ("-001", Cell::text("-001")),
            ("001.5", Cell::text("001.5")),
            ("00012345678901234567", Cell::text("00012345678901234567")),
            ("9007199254740993", Cell::text("9007199254740993")),
            ("1e-999", Cell::text("1e-999")),
            ("1,5", Cell::text("1,5")),
            ("1,000", Cell::text("1,000")),
            ("0", Cell::number(0.0)),
            ("1", Cell::number(1.0)),
            ("2", Cell::number(2.0)),
            ("1.5", Cell::number(1.5)),
            ("0.5", Cell::number(0.5)),
            ("-3", Cell::number(-3.0)),
            ("123456789012345", Cell::number(123456789012345.0)),
        ];
        let dot_rows: Vec<Vec<String>> = dot_cases.iter().map(|(r, _)| strs(&["1", "A", r, "10"])).collect();
        let dot_sheet = pivot(&h, &dot_rows, Some(2), K::MultipleVariables).unwrap();
        let TableArchetype::MultipleVariables(dot_mv) = &dot_sheet.archetype else { panic!("expected MV") };
        assert_eq!(dot_mv.variables[2].role, VariableRole::Categorical);
        for (idx, (raw, expected)) in dot_cases.iter().enumerate() {
            assert_eq!(&dot_mv.variables[2].cells[idx], expected, "dot locale replicate {raw:?}");
        }

        let comma_cases: &[(&str, Cell)] = &[
            ("1,000", Cell::text("1,000")),
            ("12,345", Cell::text("12,345")),
            ("1.2", Cell::text("1.2")),
            ("1.234,5", Cell::text("1.234,5")),
            ("001", Cell::text("001")),
            ("1,5e-999", Cell::text("1,5e-999")),
            ("1", Cell::number(1.0)),
            ("2", Cell::number(2.0)),
            ("1,5", Cell::number(1.5)),
            ("0,5", Cell::number(0.5)),
            ("2,0", Cell::number(2.0)),
            ("0,500", Cell::number(0.5)),
            ("1,2500", Cell::number(1.25)),
        ];
        let comma_rows: Vec<Vec<String>> = comma_cases.iter().map(|(r, _)| strs(&["1", "A", r, "10"])).collect();
        let map = TidyColumnMapping { x_col: Some(0), group_col: 1, replicate_col: Some(2), value_col: 3, excluded_col: None };
        let comma_sheet = pivot_tidy_long_to_datasheet("Tidy", &strs(&h), &comma_rows, &map, K::MultipleVariables, ',').unwrap();
        let TableArchetype::MultipleVariables(comma_mv) = &comma_sheet.archetype else { panic!("expected MV") };
        for (idx, (raw, expected)) in comma_cases.iter().enumerate() {
            assert_eq!(&comma_mv.variables[2].cells[idx], expected, "comma locale replicate {raw:?}");
        }

        // Slot ordering in XY puts canonical numeric keys first, then verbatim text keys lexicographically.
        let order_rows: Vec<Vec<String>> = [("1,000", "1"), ("1.2", "2"), ("001", "3"), ("10", "4"), ("2", "5"), ("1,5", "6")]
            .into_iter()
            .map(|(rep, val)| strs(&["1", "A", rep, val]))
            .collect();
        let xy = th::into_xy(pivot_tidy_long_to_datasheet("Order", &strs(&h), &order_rows, &map, K::Xy, ',').unwrap());
        let got: Vec<f64> = xy.data_sets[0].cells[0].iter().map(|c| c.active_number().unwrap()).collect();
        assert_eq!(got, vec![6.0, 5.0, 4.0, 3.0, 1.0, 2.0]);

        // Underflowing nonzero exclusion flag must not be silently treated as 0.0.
        let excl_map = TidyColumnMapping { x_col: None, group_col: 0, replicate_col: None, value_col: 1, excluded_col: Some(2) };
        let excl_rows = vec![strs(&["A", "10", "1e-999"]), strs(&["A", "20", "0,0"]), strs(&["A", "30", "0.0"])];
        let excl_sheet = pivot_tidy_long_to_datasheet("Excl", &strs(&["G", "V", "E"]), &excl_rows, &excl_map, K::Column, '.').unwrap();
        let col = th::into_col(excl_sheet);
        assert!(col.data_sets[0].cells[0][0].excluded);
        assert!(!col.data_sets[0].cells[1][0].excluded);
        assert!(!col.data_sets[0].cells[2][0].excluded);
    }
}
