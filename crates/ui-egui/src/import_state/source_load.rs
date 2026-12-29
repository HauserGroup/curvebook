//! Import source lifecycle, bounded file loading, workbook inspection, and worksheet selection.

use std::path::Path;

use curvebook_doc::SheetId;
use curvebook_engine::ExternalPathPolicy;
use curvebook_format::{CsvOptions, MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES, decode_delimited_text_bytes, inspect_xlsx_targets};

#[cfg(any(test, feature = "test-support"))]
use super::ImportWizardStage;
use super::preview_infer::{detect_delimited_header_rows, detect_xlsx_header_rows};
use super::{ImportOriginKind, ImportState, SpreadsheetFileKind, SpreadsheetImportDestination, XlsxSheetInfo};

impl ImportState {
    /// Bump revision after any state edit so cached preview snapshots refresh cleanly.
    pub fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    /// Load pasted delimited clipboard text into the wizard and auto-detect every delimiter,
    /// decimal separator, and header option the user (or an applied preset) has not chosen.
    pub fn apply_pasted_clipboard_text(&mut self, text: String) {
        self.raw_text = text;
        self.redetect_pasted_or_typed_format();
        self.touch();
    }

    /// Record an explicit delimiter choice, then re-detect the decimal separator (unless chosen)
    /// and the headers around it.
    pub fn choose_delimiter(&mut self, delim: char) {
        self.delimiter = delim;
        self.delimiter_chosen = true;
        self.redetect_pasted_or_typed_format();
    }

    /// Record an explicit decimal separator choice, then re-detect the delimiter (unless chosen)
    /// and the headers around it, so a decimal comma is not also the detected column delimiter.
    /// Automatically resets a conflicting explicit thousands separator to `None`.
    pub fn choose_decimal_separator(&mut self, sep: char) {
        self.decimal_separator = sep;
        self.decimal_separator_chosen = true;
        if self.thousands_separator.conflicts_with_decimal(sep) {
            self.thousands_separator = crate::dialogs_canvas::ImportThousandsSeparator::None;
        }
        self.redetect_pasted_or_typed_format();
    }

    /// Record an explicit thousands grouping separator choice (`R34.8`).
    ///
    /// Returns `false` and leaves the current selection unchanged if `sep` conflicts with
    /// [`Self::decimal_separator`].
    pub fn choose_thousands_separator(&mut self, sep: crate::dialogs_canvas::ImportThousandsSeparator) -> bool {
        if sep.conflicts_with_decimal(self.decimal_separator) {
            return false;
        }
        self.thousands_separator = sep;
        self.touch();
        true
    }

    /// Auto-detect the delimiter (when the text has a delimiter cue) and the decimal separator of the
    /// loaded text around the options already chosen, then refresh header detection.
    pub fn redetect_pasted_or_typed_format(&mut self) {
        if !self.raw_text.is_empty() {
            let has_delim_cue = self.raw_text.contains(['\t', ',', ';']) || self.raw_text.trim_start_matches('\u{FEFF}').starts_with("sep=");
            // A `.tsv` file is tab-delimited by definition.
            let detect_delimiter = has_delim_cue && !self.delimiter_chosen && self.file_kind != SpreadsheetFileKind::Tsv;
            match (detect_delimiter, self.decimal_separator_chosen) {
                (true, true) => self.delimiter = CsvOptions::detect_delimiter_for_decimal(&self.raw_text, self.decimal_separator),
                (true, false) => {
                    let detected = CsvOptions::detect(&self.raw_text);
                    self.delimiter = detected.delimiter;
                    self.decimal_separator = detected.decimal_separator;
                }
                (false, false) => self.decimal_separator = CsvOptions::detect_decimal_for_delimiter(&self.raw_text, self.delimiter),
                (false, true) => {}
            }
        }
        if self.thousands_separator.conflicts_with_decimal(self.decimal_separator) {
            self.thousands_separator = crate::dialogs_canvas::ImportThousandsSeparator::None;
        }
        self.redetect_header_rows();
    }

    /// Detect the header rows of the typed or pasted source text under the current delimiter and
    /// decimal separator, unless the user already chose them.
    pub fn redetect_header_rows(&mut self) {
        if self.header_rows_chosen {
            return;
        }
        let opts = CsvOptions { delimiter: self.delimiter, decimal_separator: self.decimal_separator, ..CsvOptions::csv() };
        let detected_hdr = detect_delimited_header_rows(&self.raw_text, &opts);
        self.set_header_rows(detected_hdr);
        self.detected_header_rows = detected_hdr;
    }

    /// Open the 5-stage Import & Paste Special / Paste Link wizard.
    pub fn open_wizard(&mut self, origin: ImportOriginKind, is_live_link: bool, target_sheet_id: Option<SheetId>, policy: ExternalPathPolicy) {
        let next_rev = self.revision.wrapping_add(1);
        let next_open_seq = self.open_seq.wrapping_add(1).max(1);
        *self = Self {
            open: true,
            origin_kind: origin,
            is_live_link,
            target_sheet_id,
            path_policy: policy,
            revision: next_rev,
            open_seq: next_open_seq,
            ..Self::default()
        };
    }

    /// Close the 5-stage Import & Paste Special / Paste Link wizard.
    pub fn close_wizard(&mut self) {
        self.open = false;
        self.release_raw_buffers();
    }

    /// Drop the (potentially multi-megabyte) raw file buffers once the wizard is committed or cancelled.
    pub fn release_raw_buffers(&mut self) {
        self.raw_text = String::new();
        self.raw_bytes_cache = std::sync::Arc::from([]);
    }

    /// Return `true` when spreadsheet bytes or delimited text are loaded and ready to preview.
    #[must_use]
    pub fn has_loaded_source(&self) -> bool {
        match self.file_kind {
            SpreadsheetFileKind::Xlsx => !self.raw_bytes_cache.is_empty(),
            SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => !self.raw_text.is_empty(),
        }
    }

    /// Reset to an empty file preview waiting for the user to choose or enter a spreadsheet path.
    pub fn open_empty(&mut self, policy: &ExternalPathPolicy, project_has_content: bool) {
        let next_rev = self.revision.wrapping_add(1);
        *self = Self {
            delimiter: ',',
            path_policy: policy.clone(),
            project_has_content,
            destination: SpreadsheetImportDestination::AddToCurrentProject,
            link_id: String::new(),
            revision: next_rev,
            ..Self::default()
        };
    }

    /// Load a `.xlsx`, `.csv`, or `.tsv` file from `path` under `policy`, auto-detecting format,
    /// worksheets, delimiter/decimal separators, and headers.
    ///
    /// # Errors
    /// Returns an error string when the extension is unsupported, the path violates `policy`,
    /// or the file cannot be read or decoded.
    pub fn load_from_path(&mut self, path: &str, policy: &ExternalPathPolicy, project_has_content: bool) -> Result<(), String> {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return Err(String::from("Enter or choose a .xlsx, .csv, or .tsv file path."));
        }
        let path_ref = Path::new(trimmed);
        let kind = SpreadsheetFileKind::from_path(path_ref)
            .ok_or_else(|| format!("Unsupported spreadsheet format for `{trimmed}` (expected .xlsx, .csv, or .tsv)."))?;
        let max_bytes = match kind {
            SpreadsheetFileKind::Xlsx => MAX_ARCHIVE_FILE_BYTES,
            SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => MAX_CSV_FILE_BYTES,
        };
        let bytes = read_file_bytes_with_policy(trimmed, policy, max_bytes, "spreadsheet")?;
        let file_name = path_ref.file_name().and_then(|n| n.to_str()).unwrap_or(trimmed).to_owned();

        let next_rev = self.revision.wrapping_add(1);
        let mut next = Self {
            origin_kind: if kind == SpreadsheetFileKind::Xlsx { ImportOriginKind::XlsxWorkbook } else { ImportOriginKind::ExternalDelimitedFile },
            file_path: trimmed.to_owned(),
            file_name,
            file_kind: kind,
            delimiter: ',',
            path_policy: policy.clone(),
            project_has_content,
            destination: SpreadsheetImportDestination::AddToCurrentProject,
            link_id: String::new(),
            revision: next_rev,
            ..Self::default()
        };

        match kind {
            SpreadsheetFileKind::Xlsx => {
                let targets = inspect_xlsx_targets(&bytes).map_err(|err| format!("Could not read workbook `{}`: {err}", next.file_name))?;
                let infos = targets.sheets;
                let any_visible = infos.iter().any(|s| !matches!(s.state.as_deref(), Some("hidden" | "veryHidden")));
                next.xlsx_sheets = infos
                    .into_iter()
                    .map(|s| {
                        let hidden = matches!(s.state.as_deref(), Some("hidden" | "veryHidden"));
                        XlsxSheetInfo { index: s.index, name: s.name, rows: 0, cols: 0, hidden, selected: if any_visible { !hidden } else { true } }
                    })
                    .collect();
                next.selected_xlsx_table = targets.tables.first().map(|t| t.display_name.clone());
                next.select_xlsx_defined_name(targets.defined_names.first());
                next.xlsx_tables = targets.tables;
                next.xlsx_defined_names = targets.defined_names;
                next.xlsx_target_mode = super::XlsxTargetMode::WorksheetRange;
                next.active_preview_sheet_index = next.xlsx_sheets.iter().position(|s| s.selected).unwrap_or(0);
                next.raw_bytes_cache = std::sync::Arc::from(bytes);
                next.xlsx_loaded_from_path = true;
                let detected_hdr = detect_xlsx_header_rows(&next.raw_bytes_cache, next.active_preview_sheet_index);
                next.set_header_rows(detected_hdr);
                next.detected_header_rows = detected_hdr;
            }
            SpreadsheetFileKind::Csv | SpreadsheetFileKind::Tsv => {
                let fmt_id = if kind == SpreadsheetFileKind::Tsv { "tsv" } else { "csv" };
                let text = decode_delimited_text_bytes(&bytes, fmt_id).map_err(|err| format!("Could not decode `{}`: {err}", next.file_name))?;
                let detected = if kind == SpreadsheetFileKind::Tsv { CsvOptions::detect_tsv(&text) } else { CsvOptions::detect(&text) };
                next.delimiter = detected.delimiter;
                next.decimal_separator = detected.decimal_separator;
                let detected_hdr = detect_delimited_header_rows(&text, &detected);
                next.set_header_rows(detected_hdr);
                next.detected_header_rows = detected_hdr;
                next.raw_text = text;
            }
        }

        *self = next;
        Ok(())
    }

    /// Load `.xlsx` workbook bytes into the state, enumerating worksheets and selecting visible
    /// sheets by default (`R17.1`).
    ///
    /// # Errors
    /// Returns a descriptive error string when the payload exceeds archive limits or fails to parse.
    pub fn load_xlsx_bytes(&mut self, bytes: &[u8]) -> Result<usize, String> {
        if bytes.len() > MAX_ARCHIVE_FILE_BYTES {
            let msg = format!("workbook payload ({} bytes) exceeds {MAX_ARCHIVE_FILE_BYTES} byte limit", bytes.len());
            self.load_error = Some(msg.clone());
            return Err(msg);
        }
        let targets = inspect_xlsx_targets(bytes).map_err(|err| {
            let msg = err.to_string();
            self.load_error = Some(msg.clone());
            msg
        })?;
        let infos = targets.sheets;
        let any_visible = infos.iter().any(|s| s.state.as_deref() != Some("hidden") && s.state.as_deref() != Some("veryHidden"));
        let sheets: Vec<XlsxSheetInfo> = infos
            .into_iter()
            .map(|info| {
                let hidden = matches!(info.state.as_deref(), Some("hidden" | "veryHidden"));
                XlsxSheetInfo { index: info.index, name: info.name, rows: 0, cols: 0, hidden, selected: !any_visible || !hidden }
            })
            .collect();
        let count = sheets.len();
        self.raw_bytes_cache = std::sync::Arc::from(bytes);
        self.xlsx_loaded_from_path = false;
        self.xlsx_sheets = sheets;
        self.selected_xlsx_table = targets.tables.first().map(|t| t.display_name.clone());
        self.select_xlsx_defined_name(targets.defined_names.first());
        self.xlsx_tables = targets.tables;
        self.xlsx_defined_names = targets.defined_names;
        self.xlsx_target_mode = super::XlsxTargetMode::WorksheetRange;
        self.active_preview_sheet_index = self.xlsx_sheets.iter().position(|s| s.selected).unwrap_or(0);
        let detected_hdrs = detect_xlsx_header_rows(&self.raw_bytes_cache, self.active_preview_sheet_index);
        self.detected_header_rows = detected_hdrs;
        self.set_header_rows(detected_hdrs);
        self.load_error = None;
        self.file_kind = SpreadsheetFileKind::Xlsx;
        self.origin_kind = ImportOriginKind::XlsxWorkbook;
        self.touch();
        Ok(count)
    }

    /// Read `.xlsx` workbook bytes from [`Self::file_path`] under an explicit [`ExternalPathPolicy`].
    ///
    /// # Errors
    /// Returns a descriptive error string when the path is empty, disallowed by `policy`,
    /// or unreadable.
    pub fn load_xlsx_from_path_str_with_policy(&mut self, policy: &ExternalPathPolicy) -> Result<usize, String> {
        let raw_path = self.file_path.trim().to_owned();
        if raw_path.is_empty() {
            let msg = String::from("enter an .xlsx file path first");
            self.load_error = Some(msg.clone());
            return Err(msg);
        }
        let bytes = read_file_bytes_with_policy(&raw_path, policy, MAX_ARCHIVE_FILE_BYTES, "workbook").inspect_err(|msg| {
            self.load_error = Some(msg.clone());
        })?;
        let count = self.load_xlsx_bytes(&bytes)?;
        self.xlsx_loaded_from_path = true;
        Ok(count)
    }

    /// Read `.xlsx` workbook bytes from [`Self::file_path`] under [`Self::path_policy`].
    ///
    /// # Errors
    /// Returns a descriptive error string when the path is empty, invalid, disallowed by
    /// [`Self::path_policy`], or unreadable.
    pub fn load_xlsx_from_path_str(&mut self) -> Result<usize, String> {
        let policy = self.path_policy.clone();
        self.load_xlsx_from_path_str_with_policy(&policy)
    }

    /// Return the list of currently selected `.xlsx` worksheet names.
    #[must_use]
    pub fn selected_xlsx_sheet_names(&self) -> Vec<String> {
        self.xlsx_sheets.iter().filter(|s| s.selected).map(|s| s.name.clone()).collect()
    }

    /// Return `true` when all eligible worksheets are selected (default for multi-sheet `.xlsx`).
    #[must_use]
    pub fn all_eligible_xlsx_sheets_selected(&self) -> bool {
        if self.xlsx_sheets.is_empty() {
            return false;
        }
        let any_visible = self.xlsx_sheets.iter().any(|s| !s.hidden);
        self.xlsx_sheets.iter().all(|s| {
            let eligible = self.include_hidden_sheets || !any_visible || !s.hidden;
            s.selected == eligible
        })
    }

    /// Select a single `.xlsx` worksheet and focus the live preview on it.
    pub fn select_single_worksheet(&mut self, idx: usize) {
        if idx >= self.xlsx_sheets.len() {
            return;
        }
        let was_auto_header = self.header_rows == self.detected_header_rows;
        for (i, sheet) in self.xlsx_sheets.iter_mut().enumerate() {
            sheet.selected = i == idx;
        }
        self.active_preview_sheet_index = idx;
        let next_detected = detect_xlsx_header_rows(&self.raw_bytes_cache, idx);
        self.detected_header_rows = next_detected;
        if was_auto_header {
            self.set_header_rows(next_detected);
        }
        self.touch();
    }

    /// Select all visible (or all, when `include_hidden_sheets`) `.xlsx` worksheets.
    pub fn select_all_eligible_worksheets(&mut self) {
        let was_auto_header = self.header_rows == self.detected_header_rows;
        let any_visible = self.xlsx_sheets.iter().any(|s| !s.hidden);
        for sheet in &mut self.xlsx_sheets {
            sheet.selected = self.include_hidden_sheets || !any_visible || !sheet.hidden;
        }
        if let Some(first_sel) = self.xlsx_sheets.iter().position(|s| s.selected) {
            self.active_preview_sheet_index = first_sel;
            let next_detected = detect_xlsx_header_rows(&self.raw_bytes_cache, first_sel);
            self.detected_header_rows = next_detected;
            if was_auto_header {
                self.header_rows = next_detected;
            }
        }
        self.touch();
    }

    /// Toggle one worksheet's inclusion in multi-sheet import, keeping the active preview valid.
    pub fn toggle_worksheet_selected(&mut self, idx: usize) {
        let was_auto_header = self.header_rows == self.detected_header_rows;
        let prev_preview = self.active_preview_sheet_index;
        if let Some(sheet) = self.xlsx_sheets.get_mut(idx) {
            sheet.selected = !sheet.selected;
            if sheet.selected {
                self.active_preview_sheet_index = idx;
            } else if self.active_preview_sheet_index == idx
                && let Some(first_sel) = self.xlsx_sheets.iter().position(|s| s.selected)
            {
                self.active_preview_sheet_index = first_sel;
            }
            if self.active_preview_sheet_index != prev_preview {
                let next_detected = detect_xlsx_header_rows(&self.raw_bytes_cache, self.active_preview_sheet_index);
                self.detected_header_rows = next_detected;
                if was_auto_header {
                    self.header_rows = next_detected;
                }
            }
            self.touch();
        }
    }

    /// Default title stem derived from `file_name` / `file_path`.
    #[must_use]
    pub fn default_title_stem(&self) -> String {
        let src = if !self.file_name.trim().is_empty() { self.file_name.as_str() } else { self.file_path.as_str() };
        Path::new(src).file_stem().and_then(|s| s.to_str()).map(str::trim).filter(|s| !s.is_empty()).unwrap_or("Imported Data").to_owned()
    }

    /// Advance to the next wizard stage (`Source -> Filter -> Placement -> Provenance`).
    #[cfg(any(test, feature = "test-support"))]
    pub fn next_stage(&mut self) {
        self.stage = match self.stage {
            ImportWizardStage::Source => ImportWizardStage::Filter,
            ImportWizardStage::Filter => ImportWizardStage::Placement,
            ImportWizardStage::Placement | ImportWizardStage::Provenance => ImportWizardStage::Provenance,
        };
    }
}

/// Shared bounded file reader enforcing [`ExternalPathPolicy`] across all import entrypoints.
pub(crate) fn read_file_bytes_with_policy(
    raw_path: &str,
    policy: &ExternalPathPolicy,
    max_bytes: usize,
    kind_label: &str,
) -> Result<Vec<u8>, String> {
    if raw_path.contains('\0') {
        return Err(format!("{kind_label} path contains an invalid NUL byte"));
    }
    match policy.guard_for_read(raw_path) {
        Ok(None) => curvebook_platform::fs::read_regular_file_bytes(std::path::Path::new(raw_path), max_bytes)
            .map_err(|err| format!("failed to read {kind_label} `{raw_path}`: {err}")),
        Ok(Some(guard)) => guard.read_regular_file_bytes(raw_path, max_bytes).map_err(|err| match err {
            curvebook_platform::PlatformError::PathEscape { .. } => {
                format!("{kind_label} `{raw_path}` blocked by workdir policy: {err}")
            }
            other => format!("failed to read {kind_label} `{raw_path}`: {other}"),
        }),
        Err(err) => Err(format!("external filesystem reads are disabled by path policy for `{raw_path}`: {err}")),
    }
}
