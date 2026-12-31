//! Spreadsheet and delimited preview evaluation, delimited import preparation, and plate extraction.

use curvebook_doc::{
    Cell, CellValue, ImportFilterSpec, ProjectDocument, SheetId, SubcolumnMode, XlsxLinkTarget, resolve_delimited_number_separators,
};
use curvebook_format::{
    CsvFilteredImportSpec, CsvOptions, FormulaCellCounts, XlsxImportOptions, collapse_merged_header_rows, import_csv_sheets_with_filter,
    import_csv_sheets_with_filter_and_roles, import_xlsx_bytes_preview_with_options, import_xlsx_bytes_with_options, parse_delimited_records,
    write_delimited_records,
};

use crate::grid_view::parse_localized_number_input;
use crate::i18n::LocalePreset;

use super::delimited::{MAX_PREVIEW_COLS, MAX_PREVIEW_PARSE_ROWS, MAX_PREVIEW_ROWS, parse_delimited_records_bounded};
use super::preview_infer::{
    append_column_issue_warnings, datasheet_to_preview_table, extract_xlsx_preview_grid_from_sheet, format_import_warning_line,
    infer_delimited_table_kind, transpose_string_matrix,
};
use super::{
    ImportOriginKind, ImportState, PreparedDelimitedImport, SpreadsheetFileKind, SpreadsheetPreviewSnapshot, SpreadsheetPreviewTable,
    SpreadsheetReshapeKind, SpreadsheetRowFilterMode,
};

impl ImportState {
    fn build_xlsx_preview_options(&self, preview_cap: bool) -> Option<XlsxImportOptions> {
        if self.raw_bytes_cache.is_empty() {
            return None;
        }
        let mut selected = (!self.xlsx_sheets.is_empty()).then(|| self.selected_xlsx_sheet_names());
        if selected.as_ref().is_some_and(Vec::is_empty) {
            return None;
        }
        let header_rows = self.header_rows;
        let cell_range = (!self.cell_range.trim().is_empty()).then(|| self.cell_range.trim().to_owned());
        let split_col = self.effective_split_by_column();
        let row_match = if split_col.is_some() { None } else { self.effective_row_match() };
        // In capped preview mode without split-by-column, only the first selected sheet is displayed,
        // so avoid inflating and parsing every other selected worksheet (`CB-1181`).
        if preview_cap
            && split_col.is_none()
            && let Some(names) = selected.as_mut()
            && names.len() > 1
        {
            names.truncate(1);
        }
        Some(XlsxImportOptions {
            sheet_names: selected,
            has_header: header_rows > 0,
            header_rows,
            has_row_titles: self.has_row_titles,
            include_hidden: true,
            cell_range,
            skip_rows: self.skip_rows,
            fill_merged_cells: self.reshape.fill_merged_cells,
            split_by_column: split_col,
            row_match,
            extract_preamble_info: self.extract_preamble_info,
            ..XlsxImportOptions::default()
        })
    }

    /// Parse the active `.xlsx` workbook preview once, returning `(grid, emitted_sheet_titles)` (`CB-326`, `CB-1181`).
    ///
    /// When `preview_cap` is `true`, uses [`import_xlsx_bytes_preview_with_options`] on the active
    /// preview worksheet and caps the extracted preview grid at [`MAX_PREVIEW_PARSE_ROWS`].
    ///
    /// # Errors
    /// Returns a descriptive error string when workbook parsing fails.
    pub fn preview_xlsx_grid_and_titles_capped(&self, preview_cap: bool) -> Result<(Vec<Vec<Cell>>, Vec<String>), String> {
        let Some(opts) = self.build_xlsx_preview_options(preview_cap) else {
            return Ok((Vec::new(), Vec::new()));
        };
        let report = if preview_cap {
            import_xlsx_bytes_preview_with_options(&self.raw_bytes_cache, &opts)
        } else {
            import_xlsx_bytes_with_options(&self.raw_bytes_cache, &opts)
        }
        .map_err(|e| e.to_string())?;
        let titles: Vec<String> = report.document.data_sheets.iter().map(|ds| ds.title.clone()).collect();
        let mut grid = report.document.data_sheets.first().map(extract_xlsx_preview_grid_from_sheet).unwrap_or_default();
        if self.placement.transpose {
            if preview_cap && grid.len() > MAX_PREVIEW_PARSE_ROWS {
                grid.truncate(MAX_PREVIEW_PARSE_ROWS);
            }
            grid = curvebook_doc::transpose_cell_grid(&grid);
        }
        if preview_cap && grid.len() > MAX_PREVIEW_PARSE_ROWS {
            grid.truncate(MAX_PREVIEW_PARSE_ROWS);
        }
        Ok((grid, titles))
    }

    /// Parse the active `.xlsx` workbook preview once, returning `(grid, emitted_sheet_titles)` (`CB-326`).
    ///
    /// Applies [`curvebook_doc::ImportPlacementSpec::transpose`] to the returned preview grid when requested.
    ///
    /// # Errors
    /// Returns a descriptive error string when workbook parsing fails.
    pub fn preview_xlsx_grid_and_titles(&self) -> Result<(Vec<Vec<Cell>>, Vec<String>), String> {
        self.preview_xlsx_grid_and_titles_capped(true)
    }

    /// Return emitted worksheet/block titles for `.xlsx` live preview feedback.
    ///
    /// # Errors
    /// Returns a descriptive error string when workbook parsing fails.
    pub fn preview_xlsx_sheet_titles(&self) -> Result<Vec<String>, String> {
        self.preview_xlsx_grid_and_titles().map(|(_, titles)| titles)
    }

    /// Preview Stage 1–3 cells with strict delimited/workbook error propagation (`CB-301`).
    ///
    /// # Errors
    /// Returns a descriptive error string when delimited parsing, budget limits, or workbook parsing fail.
    pub fn try_preview_grid(&self, doc: Option<&ProjectDocument>) -> Result<Vec<Vec<Cell>>, String> {
        let mut grid = match self.origin_kind {
            ImportOriginKind::Clipboard | ImportOriginKind::ExternalDelimitedFile | ImportOriginKind::Reshape => {
                let delim = if self.delimiter == '\0' { '\t' } else { self.delimiter };
                let explicit_thousands = match self.thousands_separator {
                    crate::dialogs_canvas::ImportThousandsSeparator::Auto => None,
                    other => Some(other.as_char().filter(|&c| c != self.decimal_separator)),
                };
                let opts = CsvOptions {
                    delimiter: delim,
                    quote_char: '"',
                    decimal_separator: self.decimal_separator,
                    thousands_separator: explicit_thousands.flatten(),
                    header_rows: self.header_rows,
                    has_row_titles: false,
                    parse_asterisk_exclusions: self.filter.parse_asterisk_exclusions,
                    missing_sentinels: self.filter.missing_sentinels.clone(),
                    excluded_sentinels: self.filter.excluded_sentinels.clone(),
                    ..CsvOptions::csv()
                };
                let row_start_margin = self.filter.row_window.map_or(0, |(r0, _)| r0.min(1024));
                let preview_rows = MAX_PREVIEW_PARSE_ROWS.saturating_add(self.header_rows.min(16)).saturating_add(row_start_margin);
                let mut records = parse_delimited_records_bounded(&self.raw_text, &self.encoding, &opts, Some(preview_rows))?;
                records.retain(|row| row.iter().any(|cell| !cell.trim().is_empty()));
                let hdr_n = if self.header_rows > 1 && records.len() >= self.header_rows { self.header_rows } else { 0 };
                let collapsed_header = records.get(..hdr_n).filter(|_| hdr_n > 1).map(collapse_merged_header_rows);
                let raw_body_rows = records.get(hdr_n..).unwrap_or(&[]);
                let body_rows =
                    if raw_body_rows.len() > preview_rows { raw_body_rows.get(..preview_rows).unwrap_or(raw_body_rows) } else { raw_body_rows };
                let (eff_dec, eff_thousands) = match explicit_thousands {
                    Some(ts) => (self.decimal_separator, ts),
                    None => {
                        let resolved_sep =
                            resolve_delimited_number_separators(body_rows.iter().flatten().map(String::as_str), delim, self.decimal_separator);
                        (resolved_sep.decimal_separator, resolved_sep.thousands_separator)
                    }
                };
                let mut out_rows = Vec::with_capacity(body_rows.len() + usize::from(collapsed_header.is_some()));
                if let Some(hdr) = collapsed_header {
                    out_rows.push(hdr.into_iter().map(Cell::text).collect());
                }
                for row in body_rows {
                    out_rows.push(
                        row.iter()
                            .map(|tok| {
                                parse_preview_cell_with_sentinels(
                                    tok,
                                    eff_dec,
                                    eff_thousands,
                                    self.filter.parse_asterisk_exclusions,
                                    curvebook_doc::SentinelMapping {
                                        missing: &self.filter.missing_sentinels,
                                        excluded: &self.filter.excluded_sentinels,
                                    },
                                    curvebook_doc::CellParseMode::Numeric,
                                )
                            })
                            .collect(),
                    );
                }
                out_rows
            }
            ImportOriginKind::XlsxWorkbook => {
                let (xgrid, _) = self.preview_xlsx_grid_and_titles()?;
                return Ok(xgrid);
            }
            ImportOriginKind::InternalDataSheet => doc
                .and_then(|d| self.source_sheet_id.as_ref().and_then(|id| d.data_sheet(id)))
                .map(|ds| ds.extract_cell_grid(self.source_range))
                .unwrap_or_default(),
            ImportOriginKind::InternalResultSheet => Vec::new(),
        };

        if let Some((r0, r1)) = self.filter.row_window {
            if r0 <= r1 && r0 < grid.len() {
                let end = r1.min(grid.len() - 1);
                grid = grid[r0..=end].to_vec();
            } else {
                grid.clear();
            }
        }
        if let Some(rm) = &self.filter.row_match {
            let target = rm.equals.trim();
            let header_n = self.header_rows.min(grid.len());
            let mut filtered = Vec::with_capacity(grid.len());
            for (r_idx, mut row) in grid.into_iter().enumerate() {
                if r_idx < header_n {
                    if rm.drop_column {
                        let _ = row.try_remove(rm.column);
                    }
                    filtered.push(row);
                    continue;
                }
                let matched = row.get(rm.column).is_some_and(|cell| {
                    let s = match &cell.value {
                        CellValue::Empty => String::new(),
                        CellValue::Number(v) => format!("{v}"),
                        CellValue::Text(t) => t.clone(),
                    };
                    s.trim() == target
                });
                if matched {
                    if rm.drop_column {
                        let _ = row.try_remove(rm.column);
                    }
                    filtered.push(row);
                }
            }
            grid = filtered;
        }
        if let Some((c0, c1)) = self.filter.col_window {
            for row in &mut grid {
                if c0 <= c1 && c0 < row.len() {
                    let end = c1.min(row.len() - 1);
                    *row = row[c0..=end].to_vec();
                } else {
                    row.clear();
                }
            }
        }
        if let Some(k) = self.filter.decimate_every_k
            && k >= 1
        {
            grid = grid.into_iter().step_by(k).collect();
        }
        if self.placement.transpose {
            grid = curvebook_doc::transpose_cell_grid(&grid);
        }
        Ok(grid)
    }

    /// Preview Stage 1–3 cells cleanly (honoring delimiter, decimal separator, `*` exclusion, and
    /// `transpose`) without mutating the document. Returns an empty grid on parse/budget failure.
    #[must_use]
    pub fn preview_grid(&self, doc: Option<&ProjectDocument>) -> Vec<Vec<Cell>> {
        self.try_preview_grid(doc).unwrap_or_default()
    }

    /// Evaluate the live preview table, warnings, and skipped-input summary using the exact same
    /// parsers that [`super::commit_spreadsheet_import_preview`] executes.
    #[must_use]
    pub fn compute_preview(&self) -> SpreadsheetPreviewSnapshot {
        if let Some(ref err) = self.load_error {
            return SpreadsheetPreviewSnapshot { error: Some(err.clone()), ..SpreadsheetPreviewSnapshot::default() };
        }
        if !self.has_loaded_source() {
            return SpreadsheetPreviewSnapshot::default();
        }
        match self.file_kind {
            SpreadsheetFileKind::Xlsx => self.compute_xlsx_preview(),
            SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => self.compute_delimited_preview(),
        }
    }

    fn active_xlsx_link_target(&self) -> Option<XlsxLinkTarget> {
        match self.xlsx_target_mode {
            super::XlsxTargetMode::Table => self
                .selected_xlsx_table
                .as_ref()
                .map(|name| XlsxLinkTarget::Table { table_name: name.clone(), include_totals_row: self.include_totals_row }),
            super::XlsxTargetMode::DefinedName => self
                .selected_xlsx_defined_name
                .as_ref()
                .map(|name| XlsxLinkTarget::DefinedName { name: name.clone(), scope_sheet: self.selected_xlsx_defined_name_scope.clone() }),
            super::XlsxTargetMode::WorksheetRange => {
                let selected = self.selected_xlsx_sheet_names();
                if selected.len() != 1 {
                    return None;
                }
                let sheet_name = selected.into_iter().next()?;
                let range = (!self.cell_range.trim().is_empty()).then(|| self.cell_range.trim().to_owned());
                Some(XlsxLinkTarget::WorksheetRange { sheet_name, cell_range: range })
            }
        }
    }

    fn compute_xlsx_preview(&self) -> SpreadsheetPreviewSnapshot {
        let selected_names = self.selected_xlsx_sheet_names();
        let is_named_target = matches!(self.xlsx_target_mode, super::XlsxTargetMode::Table | super::XlsxTargetMode::DefinedName);
        if !is_named_target && !self.xlsx_sheets.is_empty() && selected_names.is_empty() {
            return SpreadsheetPreviewSnapshot {
                error: Some(String::from("Select at least one worksheet to preview and import.")),
                ..SpreadsheetPreviewSnapshot::default()
            };
        }

        let trimmed_range = self.cell_range.trim();
        let single_sheet = selected_names.len() <= 1;
        let active_range = if !is_named_target && !trimmed_range.is_empty() && single_sheet { Some(trimmed_range.to_owned()) } else { None };
        let use_explicit_sheets = !is_named_target && !self.xlsx_sheets.is_empty() && !self.all_eligible_xlsx_sheets_selected();
        let table_name = (self.xlsx_target_mode == super::XlsxTargetMode::Table).then(|| self.selected_xlsx_table.clone()).flatten();
        let defined_name = (self.xlsx_target_mode == super::XlsxTargetMode::DefinedName).then(|| self.selected_xlsx_defined_name.clone()).flatten();
        let opts = XlsxImportOptions {
            sheet_names: use_explicit_sheets.then_some(selected_names.clone()),
            sheet_indices: None,
            has_header: self.header_rows > 0,
            header_rows: self.header_rows,
            has_row_titles: self.has_row_titles,
            table_kind: self.target_kind,
            subcolumn_mode: SubcolumnMode::Single,
            include_hidden: self.include_hidden_sheets,
            title: Some(self.default_title_stem()),
            cell_range: active_range.clone(),
            skip_rows: self.skip_rows,
            fill_merged_cells: self.reshape.fill_merged_cells,
            split_by_column: self.row_filter.split_by_column(),
            row_match: self.row_filter.row_match(),
            extract_preamble_info: self.extract_preamble_info,
            table_name,
            defined_name,
            defined_name_scope: self.selected_xlsx_defined_name_scope.clone(),
            include_totals_row: self.include_totals_row,
        };

        let report = match import_xlsx_bytes_with_options(&self.raw_bytes_cache, &opts) {
            Ok(rep) => rep,
            Err(err) => {
                return SpreadsheetPreviewSnapshot { error: Some(err.to_string()), ..SpreadsheetPreviewSnapshot::default() };
            }
        };

        // Formula counts only guide live linking, so they are reported for a single linkable target.
        let formula_cells = if self.active_xlsx_link_target().is_some() { report.formula_cells } else { FormulaCellCounts::default() };

        let mut skipped_notices = Vec::new();
        if self.skip_rows > 0 {
            skipped_notices.push(format!("Skipping {} leading row(s) before headers.", self.skip_rows));
        }
        if let Some(ref rng) = active_range {
            skipped_notices.push(format!("Source range cropped to {rng}."));
        } else if !is_named_target && !trimmed_range.is_empty() && !single_sheet {
            skipped_notices.push(String::from("Cell range applies only when one worksheet is selected."));
        }
        if !is_named_target && !self.include_hidden_sheets && !use_explicit_sheets {
            let hidden_count = self.xlsx_sheets.iter().filter(|s| s.hidden && !s.selected).count();
            if hidden_count > 0 {
                skipped_notices.push(format!("Skipping {hidden_count} hidden worksheet(s)."));
            }
        }
        if self.row_filter.mode == SpreadsheetRowFilterMode::MatchColumnValue && !self.row_filter.match_equals.trim().is_empty() {
            skipped_notices.push(format!(
                "Keeping rows where column {} equals \"{}\".",
                self.row_filter.column_index,
                self.row_filter.match_equals.trim()
            ));
        }

        let mut warnings: Vec<String> = report.warnings.iter().map(format_import_warning_line).collect();

        let active_sheet_name = self.xlsx_sheets.get(self.active_preview_sheet_index).map(|s| s.name.as_str());
        let preview_ds = if is_named_target {
            report.document.data_sheets.first()
        } else {
            active_sheet_name
                .and_then(|name| report.document.data_sheets.iter().find(|ds| ds.title == name || ds.title.starts_with(&format!("{name} —"))))
                .or_else(|| report.document.data_sheets.first())
        };

        let emitted_sheet_titles: Vec<String> = report.document.data_sheets.iter().map(|ds| ds.title.clone()).collect();
        let preamble_entry_count: usize = report.document.info_sheets.iter().map(|info| info.constants.len()).sum();

        let table = preview_ds.map(|ds| {
            let mut tbl = datasheet_to_preview_table(ds, MAX_PREVIEW_ROWS, MAX_PREVIEW_COLS);
            tbl.emitted_sheet_count = emitted_sheet_titles.len();
            tbl.emitted_sheet_titles = emitted_sheet_titles;
            tbl.preamble_entry_count = preamble_entry_count;
            append_column_issue_warnings(&tbl, &mut warnings);
            tbl
        });

        SpreadsheetPreviewSnapshot {
            table,
            warnings,
            skipped_notices,
            error: None,
            cached_formula_cells: formula_cells.cached,
            uncached_formula_cells: formula_cells.uncached,
            uncached_formula_examples: formula_cells.uncached_examples,
        }
    }

    fn compute_delimited_preview(&self) -> SpreadsheetPreviewSnapshot {
        let prepared = match self.prepare_delimited_for_import() {
            Ok(p) => p,
            Err(err) => return SpreadsheetPreviewSnapshot { error: Some(err), ..SpreadsheetPreviewSnapshot::default() },
        };

        let use_live_link = self.is_live_link && self.supports_live_link();
        let role_overrides =
            (!use_live_link && prepared.resolved_kind == curvebook_doc::TableKind::MultipleVariables && !self.column_roles.is_empty())
                .then_some(&self.column_roles);
        let multi = match import_csv_sheets_with_filter_and_roles(
            SheetId::new("preview"),
            self.default_title_stem(),
            &prepared.csv_text,
            &CsvFilteredImportSpec {
                target_kind: prepared.resolved_kind,
                subcolumn_mode: SubcolumnMode::Single,
                opts: &prepared.csv_opts,
                filter: &prepared.filter,
                split_by_column: prepared.split_by_column,
                extract_preamble_info: prepared.extract_preamble_info,
            },
            role_overrides,
        ) {
            Ok(res) => res,
            Err(err) => return SpreadsheetPreviewSnapshot { error: Some(err.to_string()), ..SpreadsheetPreviewSnapshot::default() },
        };

        let mut warnings: Vec<String> = multi.warnings.iter().map(format_import_warning_line).collect();
        let emitted_sheet_titles: Vec<String> = multi.sheets.iter().map(|ds| ds.title.clone()).collect();
        let preamble_entry_count = multi.info_sheet.as_ref().map_or(0, |info| info.constants.len());

        let mut skipped_notices = prepared.skipped_notices;
        if let Some(ds) = multi.sheets.first()
            && self.row_filter.mode == SpreadsheetRowFilterMode::MatchColumnValue
            && !self.row_filter.match_equals.trim().is_empty()
        {
            let kept = ds.archetype.row_count();
            skipped_notices.push(format!(
                "Keeping {kept} row(s) where column {} equals \"{}\".",
                self.row_filter.column_index,
                self.row_filter.match_equals.trim()
            ));
        }

        let table = multi.sheets.first().map(|ds| {
            let mut tbl = datasheet_to_preview_table(ds, MAX_PREVIEW_ROWS, MAX_PREVIEW_COLS);
            tbl.emitted_sheet_count = emitted_sheet_titles.len();
            tbl.emitted_sheet_titles = emitted_sheet_titles;
            tbl.preamble_entry_count = preamble_entry_count;
            append_column_issue_warnings(&tbl, &mut warnings);
            tbl
        });

        SpreadsheetPreviewSnapshot { table, warnings, skipped_notices, error: None, ..SpreadsheetPreviewSnapshot::default() }
    }

    /// Whether the current delimited or `.xlsx` configuration matches [`curvebook_doc::ImportLinkSpec`]
    /// semantics cleanly (preview == unlinked == live-linked without silent divergence).
    #[must_use]
    pub fn supports_live_link(&self) -> bool {
        if self.file_path.trim().is_empty() {
            return false;
        }
        if self.file_kind == SpreadsheetFileKind::Xlsx {
            let single_target = match self.xlsx_target_mode {
                super::XlsxTargetMode::Table => self.selected_xlsx_table.is_some(),
                super::XlsxTargetMode::DefinedName => self.selected_xlsx_defined_name.is_some(),
                super::XlsxTargetMode::WorksheetRange => self.selected_xlsx_sheet_names().len() == 1,
            };
            return single_target && self.effective_split_by_column().is_none();
        }
        let transpose_with_post_filter = self.reshape.kind == SpreadsheetReshapeKind::Transpose
            && (self.row_filter.col_start.is_some()
                || self.row_filter.col_end.is_some()
                || self.row_filter.row_match().is_some()
                || self.row_filter.decimate_every_k.is_some_and(|k| k > 1));
        let row_match_and_decimate = self.row_filter.row_match().is_some() && self.row_filter.decimate_every_k.is_some_and(|k| k > 1);
        matches!(self.file_kind, SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv)
            && self.row_filter.split_by_column().is_none()
            && self.reshape.kind != SpreadsheetReshapeKind::RowWrapBlock
            && !self.reshape.skip_blank_rows
            && !transpose_with_post_filter
            && !row_match_and_decimate
            && self.header_rows <= 1
            && !self.has_row_titles
            && !self.extract_preamble_info
    }

    /// Prepare delimited CSV/TSV text, filter spec, options, and resolved archetype used identically
    /// by both [`Self::compute_preview`] and [`super::commit_spreadsheet_import_preview`].
    ///
    /// # Errors
    /// Returns an error if options are contradictory (e.g. invalid row/column window or reshape).
    pub fn prepare_delimited_for_import(&self) -> Result<PreparedDelimitedImport, String> {
        let delim = if self.delimiter == '\0' { '\t' } else { self.delimiter };
        let dec = if self.decimal_separator == ',' { ',' } else { '.' };
        let mut csv_opts = match (delim, dec) {
            ('\t', _) => CsvOptions::tsv(),
            (';', ',') => CsvOptions::european_csv(),
            _ => CsvOptions::csv(),
        };
        csv_opts.delimiter = delim;
        csv_opts.decimal_separator = dec;
        if self.thousands_separator != crate::dialogs_canvas::ImportThousandsSeparator::Auto {
            csv_opts.thousands_separator = self.thousands_separator.as_char().filter(|&c| c != dec);
        }
        csv_opts.header_rows = self.header_rows;
        csv_opts.has_row_titles = self.has_row_titles;
        csv_opts.parse_asterisk_exclusions = self.row_filter.parse_asterisk_exclusions;

        let raw_row_window = match (self.skip_rows > 0, self.row_filter.row_end) {
            (false, None) => None,
            (true, None) => Some((self.skip_rows, usize::MAX / 2)),
            (_, Some(end)) => {
                if end < self.skip_rows {
                    return Err(format!("Last row ({end}) must be greater than or equal to skipped rows ({}).", self.skip_rows));
                }
                Some((self.skip_rows, end))
            }
        };

        let mut skipped_notices = Vec::new();
        let needs_text_transform = self.reshape.skip_blank_rows || self.reshape.kind != SpreadsheetReshapeKind::StandardGrid;

        let (effective_text, row_window) = if needs_text_transform {
            let mut records = parse_delimited_records(&self.raw_text, &csv_opts).map_err(|err| err.to_string())?;
            let total_before = records.len();
            if let Some(end) = self.row_filter.row_end {
                records.truncate(end.saturating_add(1));
            }
            let skipped_leading = self.skip_rows.min(records.len());
            if skipped_leading > 0 {
                records.drain(..skipped_leading);
                skipped_notices.push(format!("Skipping {skipped_leading} leading row(s) before headers."));
            }
            if self.reshape.skip_blank_rows {
                let before_blank = records.len();
                records.retain(|row| row.iter().any(|c| !c.trim().is_empty()));
                let blank_removed = before_blank.saturating_sub(records.len());
                if blank_removed > 0 {
                    skipped_notices.push(format!("Skipped {blank_removed} blank row(s)."));
                }
            }
            match self.reshape.kind {
                SpreadsheetReshapeKind::StandardGrid => {}
                SpreadsheetReshapeKind::Transpose => {
                    records = transpose_string_matrix(&records);
                    skipped_notices.push(String::from("Transposed rows and columns."));
                }
                SpreadsheetReshapeKind::RowWrapBlock => {
                    let per_row = self.reshape.values_per_row.max(1);
                    // Drop completely blank lines, but keep missing cells inside a line (`CB-1675`).
                    records = curvebook_transform::wrap_grid_rows_preserving_interior_blanks(records, per_row, |s| s.trim().is_empty());
                    skipped_notices.push(format!("Wrapped values into {per_row} column(s) per row (from {total_before} raw rows)."));
                }
            }
            (write_delimited_records(&records, &csv_opts), None)
        } else {
            if self.skip_rows > 0 {
                skipped_notices.push(format!("Skipping {} leading row(s) before headers.", self.skip_rows));
            }
            (self.raw_text.clone(), raw_row_window)
        };

        if let Some(end) = self.row_filter.row_end {
            skipped_notices.push(format!("Row range limited to rows {}..={}.", self.skip_rows + 1, end + 1));
        }

        let col_window = match (self.row_filter.col_start, self.row_filter.col_end) {
            (None, None) => None,
            (Some(s), Some(e)) => {
                if e < s {
                    return Err(format!("Last column ({e}) must be greater than or equal to first column ({s})."));
                }
                skipped_notices.push(format!("Column range limited to columns {s}..={e}."));
                Some((s, e))
            }
            (Some(s), None) => {
                skipped_notices.push(format!("Skipping first {s} column(s)."));
                Some((s, usize::MAX / 2))
            }
            (None, Some(e)) => {
                skipped_notices.push(format!("Column range limited to columns 0..={e}."));
                Some((0, e))
            }
        };

        let decimate_every_k = match self.row_filter.decimate_every_k {
            Some(0) => return Err(String::from("Decimate step must be at least 1.")),
            Some(1) | None => None,
            Some(k) => {
                skipped_notices.push(format!("Keeping every {k}th data row."));
                Some(k)
            }
        };

        let filter = ImportFilterSpec {
            row_window,
            col_window,
            decimate_every_k,
            unstack_group_column: None,
            parse_asterisk_exclusions: self.row_filter.parse_asterisk_exclusions,
            row_match: self.row_filter.row_match(),
            ..ImportFilterSpec::default()
        };
        let raw_filter = ImportFilterSpec { row_window: raw_row_window, ..filter.clone() };

        let resolved_kind = match self.target_kind {
            Some(explicit) => explicit,
            None => infer_delimited_table_kind(&effective_text, &csv_opts, &filter, self.row_filter.split_by_column()),
        };

        let can_use_disk_path = !needs_text_transform && !self.file_path.trim().is_empty();
        Ok(PreparedDelimitedImport {
            csv_text: effective_text,
            use_disk_path: can_use_disk_path,
            csv_opts,
            filter,
            raw_filter,
            resolved_kind,
            split_by_column: self.row_filter.split_by_column(),
            extract_preamble_info: self.extract_preamble_info && !needs_text_transform,
            skipped_notices,
        })
    }

    /// Extract a numeric plate matrix (up to 96 or 384 wells) from the un-truncated parsed
    /// source table so clicking **Open Plate Map Editor** under **More options** hands off
    /// exact well coordinates without `MAX_PREVIEW_COLS` truncation or left-shifting (`DELTA-UI-2`).
    #[must_use]
    pub fn extract_plate_values_for_editor(&self) -> Option<(Vec<Option<f64>>, bool)> {
        if !self.has_loaded_source() || self.load_error.is_some() {
            return None;
        }
        let table = match self.file_kind {
            SpreadsheetFileKind::Xlsx => {
                let selected_names = self.selected_xlsx_sheet_names();
                if !self.xlsx_sheets.is_empty() && selected_names.is_empty() {
                    return None;
                }
                let trimmed_range = self.cell_range.trim();
                let single_sheet = selected_names.len() <= 1;
                let active_range = if !trimmed_range.is_empty() && single_sheet { Some(trimmed_range.to_owned()) } else { None };
                let use_explicit_sheets = !self.xlsx_sheets.is_empty() && !self.all_eligible_xlsx_sheets_selected();
                let opts = XlsxImportOptions {
                    sheet_names: use_explicit_sheets.then_some(selected_names),
                    sheet_indices: None,
                    has_header: self.header_rows > 0,
                    header_rows: self.header_rows,
                    has_row_titles: self.has_row_titles,
                    table_kind: self.target_kind,
                    subcolumn_mode: SubcolumnMode::Single,
                    include_hidden: self.include_hidden_sheets,
                    title: Some(self.default_title_stem()),
                    cell_range: active_range,
                    skip_rows: self.skip_rows,
                    fill_merged_cells: self.reshape.fill_merged_cells,
                    split_by_column: self.row_filter.split_by_column(),
                    row_match: self.row_filter.row_match(),
                    extract_preamble_info: self.extract_preamble_info,
                    table_name: (self.xlsx_target_mode == super::XlsxTargetMode::Table).then(|| self.selected_xlsx_table.clone()).flatten(),
                    defined_name: (self.xlsx_target_mode == super::XlsxTargetMode::DefinedName)
                        .then(|| self.selected_xlsx_defined_name.clone())
                        .flatten(),
                    defined_name_scope: self.selected_xlsx_defined_name_scope.clone(),
                    include_totals_row: self.include_totals_row,
                };
                let report = import_xlsx_bytes_with_options(&self.raw_bytes_cache, &opts).ok()?;
                let active_sheet_name = self.xlsx_sheets.get(self.active_preview_sheet_index).map(|s| s.name.as_str());
                let ds = active_sheet_name
                    .and_then(|name| report.document.data_sheets.iter().find(|ds| ds.title == name || ds.title.starts_with(&format!("{name} —"))))
                    .or_else(|| report.document.data_sheets.first())?;
                datasheet_to_preview_table(ds, usize::MAX, usize::MAX)
            }
            SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => {
                let prepared = self.prepare_delimited_for_import().ok()?;
                let multi = import_csv_sheets_with_filter(
                    SheetId::new("plate-extract"),
                    self.default_title_stem(),
                    &prepared.csv_text,
                    &CsvFilteredImportSpec {
                        target_kind: prepared.resolved_kind,
                        subcolumn_mode: SubcolumnMode::Single,
                        opts: &prepared.csv_opts,
                        filter: &prepared.filter,
                        split_by_column: prepared.split_by_column,
                        extract_preamble_info: prepared.extract_preamble_info,
                    },
                )
                .ok()?;
                let ds = multi.sheets.first()?;
                datasheet_to_preview_table(ds, usize::MAX, usize::MAX)
            }
        };

        let preset = LocalePreset::for_locale("en");
        let has_rt_col = table.headers.first().is_some_and(|h| h == "Row Title");
        let start_col =
            if has_rt_col { 1 } else { usize::from(first_column_holds_row_labels_with_header_mode(&table, &preset, self.header_rows == 0)) };

        // Strip a leading plate column-number header row (e.g. `1, 2, ..., 12` or `1..=24`) when
        // present in `table.rows`, without dropping numeric row A of a headerless plate (`CB-1820`).
        let data_start_row = usize::from(is_leading_plate_col_number_row(&table.rows, start_col));
        let data_rows = table.rows.get(data_start_row..).unwrap_or(&[]);
        let n_rows = data_rows.len();
        let n_cols = data_rows.iter().map(|r| r.len().saturating_sub(start_col)).max().unwrap_or(0);
        if n_rows == 0 || n_cols == 0 {
            return None;
        }
        // Choose 96-well (8x12) vs 384-well (16x24) from matrix dimensions and refuse non-plate
        // shapes instead of flattening rows into wrong wells (`CB-1820`).
        let (is_384, plate_cols, target_len) = if n_rows <= 8 && n_cols <= 12 {
            (false, 12usize, 96usize)
        } else if n_rows <= 16 && n_cols <= 24 {
            (true, 24usize, 384usize)
        } else {
            return None;
        };

        let mut vals = vec![None; target_len];
        for (r, row) in data_rows.iter().enumerate() {
            for (c, cell) in row.get(start_col..).unwrap_or(&[]).iter().enumerate() {
                if let Some(slot) = vals.get_mut(r * plate_cols + c) {
                    *slot = parse_plate_cell_opt(cell, &preset);
                }
            }
        }
        if vals.iter().all(Option::is_none) {
            return None;
        }
        Some((vals, is_384))
    }
}

/// Check whether `headers` is an exact sequential plate column-number list (`1..=N`, `2 <= N <= 24`).
fn headers_are_sequential_1_to_n(headers: &[String]) -> bool {
    (2..=24).contains(&headers.len()) && headers.iter().enumerate().all(|(i, h)| h.trim().parse::<usize>().ok() == Some(i + 1))
}

/// Decide whether the first column of a plate block labels its rows (`A`..`H`) rather than holding
/// the wells of plate column 1, which may all be blank or hold reader messages such as `OVRFLW`.
#[cfg(test)]
pub(super) fn first_column_holds_row_labels(table: &SpreadsheetPreviewTable, preset: &LocalePreset) -> bool {
    first_column_holds_row_labels_with_header_mode(table, preset, false)
}

fn first_column_holds_row_labels_with_header_mode(table: &SpreadsheetPreviewTable, preset: &LocalePreset, headerless: bool) -> bool {
    let is_number = |cell: &String| parse_plate_cell_opt(cell, preset).is_some();
    if !table.rows.iter().any(|r| r.iter().skip(1).any(is_number)) {
        return false;
    }
    let width = table.rows.iter().map(Vec::len).max().unwrap_or(0);
    // Explicit column headers starting at index 1 (`["Row", "1", "2", ...]`) mark column 0 as
    // row labels when data rows include that leading label column (`width == headers.len()`),
    // even when those labels are numeric (`"1".."8"`). Conversely, when rows are one column
    // narrower (`width + 1 == headers.len()`), the label column is absent and col 0 is well 1.
    let header_has_label_col = table.headers.first().is_some_and(|h| h.trim().parse::<usize>().ok() != Some(1))
        && table.headers.get(1..).is_some_and(headers_are_sequential_1_to_n);
    if header_has_label_col {
        if width == table.headers.len() {
            return true;
        }
        if width + 1 == table.headers.len() {
            return false;
        }
    }
    // Explicit column headers starting at index 0 (`["1", "2", ...]`) mark column 0 as plate
    // column 1 when row width matches the header count — even when column 0 holds mixed reader
    // flags such as `OVRFLW`/`SAT`/`ND`. When rows are one column wider (`width == headers.len() + 1`),
    // an unlabelled leading row-label column is present even when those labels are numeric (`"1".."8"`).
    if headers_are_sequential_1_to_n(&table.headers) {
        if width == table.headers.len() {
            return false;
        }
        if width == table.headers.len() + 1 {
            return true;
        }
    }
    if table.rows.iter().any(|r| r.first().is_some_and(is_number)) {
        return false;
    }
    let mut labels = table.rows.iter().filter_map(|r| r.first()).map(|c| c.trim()).filter(|c| !c.is_empty());
    let Some(first) = labels.next() else {
        // A blank column is a label column when the column numbers start after it, or on a
        // full-width 384-well block (25 cols) / headerless 8x13 96-well block (`tests.rs:587`).
        let titled_from_second = table.headers.get(1).is_some_and(|h| h.trim() == "1") && table.headers.get(2).is_none_or(|h| h.trim() == "2");
        return titled_from_second
            || is_leading_plate_col_number_row(&table.rows, 1)
            || width == 25
            || (headerless && width == 13 && table.rows.len() == 8);
    };
    let is_row_letter = first.len() == 1 && first.bytes().all(|b| b.is_ascii_alphabetic());
    is_row_letter || table.rows.len() == 1 || labels.any(|label| label != first)
}

/// Detect a leading unstripped plate column-number header row (`1..=N`, `2 <= N <= 24`).
fn is_leading_plate_col_number_row(rows: &[Vec<String>], start_col: usize) -> bool {
    let Some(first) = rows.first() else {
        return false;
    };
    if rows.len() < 2 {
        return false;
    }
    let slice = first.get(start_col..).unwrap_or(&[]);
    if slice.len() < 2 || slice.len() > 24 {
        return false;
    }
    let sequential_1_to_n = slice.iter().enumerate().all(|(i, s)| s.trim().parse::<usize>().ok() == Some(i + 1));
    if !sequential_1_to_n {
        return false;
    }
    if start_col > 0 {
        let corner = first.first().map_or("", |s| s.trim());
        let is_plate_row_letter = corner.len() == 1 && corner.as_bytes()[0].is_ascii_alphabetic();
        return !is_plate_row_letter;
    }
    // Without a row-label column, only strip `1..=N` when the table has 9 rows (header + 8) or
    // 17 rows (header + 16), avoiding false positives on an 8-row numeric plate starting with 1..N.
    (rows.len() == 9 && slice.len() <= 12) || (rows.len() == 17 && slice.len() <= 24)
}

fn is_english_thousands_grouped(t: &str) -> bool {
    let s = t.trim_prefix(['+', '-']);
    let (mantissa, _exp) = s.split_once(['e', 'E']).unwrap_or((s, ""));
    let (int_part, frac_part) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if !frac_part.is_empty() && !frac_part.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut groups = int_part.split(',');
    let Some(first) = groups.next() else {
        return false;
    };
    if first.is_empty() || first.len() > 3 || !first.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut saw_group = false;
    for g in groups {
        if g.len() != 3 || !g.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        saw_group = true;
    }
    saw_group
}

pub(super) fn parse_preview_cell_with_sentinels(
    tok: &str,
    decimal_sep: char,
    thousands_sep: Option<char>,
    parse_asterisk: bool,
    sentinels: curvebook_doc::SentinelMapping<'_>,
    mode: curvebook_doc::CellParseMode,
) -> Cell {
    if mode == curvebook_doc::CellParseMode::Numeric {
        if !sentinels.excluded.is_empty() {
            let trimmed = tok.trim();
            if !trimmed.is_empty() && curvebook_doc::is_delimited_missing_sentinel(trimmed, sentinels.excluded) {
                return match curvebook_doc::parse_import_number(trimmed, decimal_sep, thousands_sep) {
                    Some(num) => Cell::excluded_number(num),
                    None => Cell::excluded_text(trimmed.to_owned()),
                };
            }
        }
        if !sentinels.missing.is_empty() {
            let trimmed = tok.trim();
            let (core, excluded) = if parse_asterisk { curvebook_doc::strip_asterisk_exclusion(trimmed) } else { (trimmed, false) };
            if curvebook_doc::is_delimited_missing_sentinel(trimmed, sentinels.missing) {
                return Cell::empty();
            }
            if !core.is_empty() && curvebook_doc::is_delimited_missing_sentinel(core, sentinels.missing) {
                return Cell { value: CellValue::Empty, excluded };
            }
        }
    }
    Cell::parse_import_token_with_mode(tok, decimal_sep, thousands_sep, parse_asterisk, mode)
}

pub(super) fn parse_plate_cell_opt(raw: &str, preset: &LocalePreset) -> Option<f64> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(v) = parse_localized_number_input(t, preset).filter(|v| v.is_finite()) {
        return Some(v);
    }
    if preset.decimal_separator == '.' && is_english_thousands_grouped(t) {
        return curvebook_doc::parse_import_number(t, '.', Some(','));
    }
    if preset.decimal_separator == ',' && !t.contains(',') {
        return curvebook_doc::parse_import_number(t, '.', None);
    }
    None
}
