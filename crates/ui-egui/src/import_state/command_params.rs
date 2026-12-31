//! Engine command parameter builders and live-link specification synthesis for [`ImportState`].

use curvebook_doc::{
    CellCoord, ColumnEqualsFilter, ImportFilterSpec, ImportLinkSpec, InternalLinkKind, LinkBorderColor, LinkSource, PlacementMode, ProjectDocument,
    SheetId,
};
use curvebook_tools::ToolCommandIntent;
use serde_json::{Value, json};

use super::{ImportOriginKind, ImportState, SpreadsheetImportDestination};

/// Insert `start_row` / `start_col` / `start_subcol` placement anchor fields compatible with engine
/// `PlacementFields::to_placement_spec` (omitting `start_row` for `AppendRows` and `start_col` for
/// `AppendColumns`).
pub(crate) fn insert_placement_anchor_fields(map: &mut serde_json::Map<String, Value>, mode: PlacementMode, anchor: CellCoord) {
    if mode != PlacementMode::AppendRows {
        map.insert(String::from("start_row"), json!(anchor.row));
    }
    if mode != PlacementMode::AppendColumns {
        map.insert(String::from("start_col"), json!(anchor.col));
    }
    map.insert(String::from("start_subcol"), json!(anchor.subcol));
}

/// Return explicit user-visible warnings naming any non-live filter fields that engine commands
/// (`table.importCsv` / `table.paste`) cannot apply directly.
pub(super) fn ignored_non_live_filter_warnings(filter: &ImportFilterSpec) -> Vec<String> {
    let mut warnings = Vec::new();
    let sentinels: Vec<&str> = filter.missing_sentinels.iter().map(String::as_str).filter(|s| !s.trim().is_empty()).collect();
    if !sentinels.is_empty() {
        warnings.push(format!(
            "Non-live import command does not accept custom filter.missing_sentinels ({}); use a live link or pre-processed preview to apply them.",
            sentinels.join(", ")
        ));
    }
    if let Some(pat) = filter.filter_pattern.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        warnings.push(format!(
            "Non-live import command does not accept filter.filter_pattern (`{pat}`); use a live link or pre-processed preview to apply it."
        ));
    }
    warnings
}

impl ImportState {
    /// Build the [`LinkSource`] corresponding to Stage 1 settings.
    #[must_use]
    pub fn build_link_source(&self, doc: Option<&ProjectDocument>) -> LinkSource {
        match self.origin_kind {
            ImportOriginKind::Clipboard | ImportOriginKind::XlsxWorkbook | ImportOriginKind::Reshape => LinkSource::Clipboard,
            ImportOriginKind::InternalDataSheet => LinkSource::InternalSheet {
                sheet_id: self.source_sheet_id.clone().unwrap_or_else(|| SheetId::new("data-1")),
                kind: InternalLinkKind::DataSheet,
                tab_id: None,
                range: self.source_range,
            },
            ImportOriginKind::InternalResultSheet => {
                let sheet_id = self.source_sheet_id.clone().unwrap_or_else(|| SheetId::new("res-1"));
                let kind = doc.and_then(|d| d.result_sheet(&sheet_id)).map_or(InternalLinkKind::TerminalResultSheet, |rs| {
                    if rs.analyzable_data.is_some() { InternalLinkKind::AnalyzableResultSheet } else { InternalLinkKind::TerminalResultSheet }
                });
                LinkSource::InternalSheet { sheet_id, kind, tab_id: self.source_tab_id.clone(), range: self.source_range }
            }
            ImportOriginKind::ExternalDelimitedFile => LinkSource::ExternalDelimitedFile {
                path: self.file_path.clone(),
                relative_path: None,
                delimiter: self.delimiter,
                decimal_separator: self.decimal_separator,
            },
        }
    }

    /// Assemble the full [`ImportLinkSpec`] across Stages 1–3.
    #[must_use]
    pub fn to_link_spec(&self, doc: Option<&ProjectDocument>) -> ImportLinkSpec {
        let mut placement = self.placement.clone();
        placement.propagate_title_header = self.has_header_row();
        ImportLinkSpec { source: self.build_link_source(doc), filter: self.filter.clone(), placement }
    }

    /// Determine the provenance border badge color that will surround the placed region.
    #[must_use]
    pub fn preview_border_color(&self, doc: Option<&ProjectDocument>) -> Option<LinkBorderColor> {
        if !self.is_live_link {
            return None;
        }
        self.build_link_source(doc).border_color()
    }

    /// Effective discriminator column for split-by-column across both wizard and preview modes.
    #[must_use]
    pub fn effective_split_by_column(&self) -> Option<usize> {
        self.split_by_column.or_else(|| self.row_filter.split_by_column())
    }

    /// Effective column-equals row match filter across both wizard and preview modes.
    #[must_use]
    pub fn effective_row_match(&self) -> Option<ColumnEqualsFilter> {
        self.filter.row_match.clone().or_else(|| self.row_filter.row_match())
    }

    /// Select `info` (name and worksheet scope together), or clear the selection.
    pub(crate) fn select_xlsx_defined_name(&mut self, info: Option<&curvebook_format::XlsxDefinedNameInfo>) {
        self.selected_xlsx_defined_name = info.map(|d| d.name.clone());
        self.selected_xlsx_defined_name_scope = info.and_then(|d| d.scope_sheet.clone());
    }

    /// Build exact JSON parameters for `table.importXlsx`.
    #[must_use]
    pub fn build_xlsx_import_params(&self) -> Option<Value> {
        let mut obj = serde_json::Map::new();
        let trimmed_path = self.file_path.trim();
        if self.xlsx_loaded_from_path && !trimmed_path.is_empty() {
            obj.insert(String::from("path"), json!(trimmed_path));
        } else if !self.raw_bytes_cache.is_empty() {
            obj.insert(String::from("bytes_base64"), json!(curvebook_platform::base64::encode(&self.raw_bytes_cache)));
        } else if !trimmed_path.is_empty() {
            obj.insert(String::from("path"), json!(trimmed_path));
        } else {
            return None;
        }

        let selected = self.selected_xlsx_sheet_names();
        match self.xlsx_target_mode {
            super::XlsxTargetMode::Table => {
                if let Some(ref table_name) = self.selected_xlsx_table {
                    obj.insert(String::from("table_name"), json!(table_name));
                    if self.include_totals_row {
                        obj.insert(String::from("include_totals_row"), json!(true));
                    }
                }
            }
            super::XlsxTargetMode::DefinedName => {
                if let Some(ref name) = self.selected_xlsx_defined_name {
                    obj.insert(String::from("defined_name"), json!(name));
                    if let Some(ref scope) = self.selected_xlsx_defined_name_scope {
                        obj.insert(String::from("defined_name_scope"), json!(scope));
                    }
                }
            }
            super::XlsxTargetMode::WorksheetRange => {
                if self.open {
                    if !self.xlsx_sheets.is_empty() {
                        obj.insert(String::from("sheets"), json!(selected));
                    }
                } else {
                    let use_explicit_sheets = !self.xlsx_sheets.is_empty() && !self.all_eligible_xlsx_sheets_selected();
                    if use_explicit_sheets && !selected.is_empty() {
                        obj.insert(String::from("sheets"), json!(selected));
                    }
                }
                let range_trim = self.cell_range.trim();
                if !range_trim.is_empty() && (self.open || selected.len() <= 1) {
                    obj.insert(String::from("cell_range"), json!(range_trim));
                }
            }
        }

        let merge = self.destination == SpreadsheetImportDestination::AddToCurrentProject;
        obj.insert(String::from("merge"), json!(merge));
        obj.insert(String::from("has_header"), json!(self.has_header_row()));
        obj.insert(String::from("header_rows"), json!(self.header_rows));
        obj.insert(String::from("has_row_titles"), json!(self.has_row_titles));
        if self.xlsx_target_mode == super::XlsxTargetMode::WorksheetRange && !obj.contains_key("sheets") {
            obj.insert(String::from("include_hidden"), json!(if self.open { true } else { self.include_hidden_sheets }));
        }
        if let Some(kind) = self.target_kind {
            obj.insert(String::from("archetype"), json!(kind.as_wire_name()));
        }
        if self.skip_rows > 0 {
            obj.insert(String::from("skip_rows"), json!(self.skip_rows));
        }
        if self.reshape.fill_merged_cells {
            obj.insert(String::from("fill_merged_cells"), json!(true));
        }
        if let Some(col) = self.effective_split_by_column() {
            obj.insert(String::from("split_by_column"), json!(col));
        } else if let Some(rm) = self.effective_row_match() {
            obj.insert(String::from("row_match"), json!({ "column": rm.column, "equals": rm.equals, "drop_column": rm.drop_column }));
        }
        if self.extract_preamble_info && self.skip_rows > 0 {
            obj.insert(String::from("extract_preamble_info"), json!(true));
        }
        let use_live_link = self.is_live_link && self.supports_live_link();
        if use_live_link {
            obj.insert(String::from("link"), json!(true));
        }
        if (use_live_link || self.record_source_constants) && obj.contains_key("path") {
            obj.insert(String::from("record_source_constants"), json!(self.record_source_constants));
        }
        Some(Value::Object(obj))
    }

    /// Build `table.importCsv` engine parameters for multi-block `split_by_column` or new-sheet delimited imports.
    #[must_use]
    pub fn build_csv_import_params(&self, default_title: &str) -> Option<Value> {
        let mut map = serde_json::Map::new();
        if !self.raw_text.trim().is_empty() {
            map.insert(String::from("csv"), json!(self.raw_text));
        } else {
            let path = self.file_path.trim();
            if path.is_empty() {
                return None;
            }
            map.insert(String::from("path"), json!(path));
        }
        let delim = if self.delimiter == '\0' { String::from("\t") } else { self.delimiter.to_string() };
        let dec = if self.decimal_separator == ',' { "," } else { "." };
        let header_rows = self.header_rows;
        let split_col = self.effective_split_by_column();
        let mut filter = self.filter.clone();
        if split_col.is_none()
            && let Some(rm) = self.effective_row_match()
        {
            filter.row_match = Some(rm);
        }
        if self.skip_rows > 0 {
            filter.row_window = Some(match filter.row_window {
                Some((r0, r1)) => (r0.max(self.skip_rows), r1.max(self.skip_rows)),
                None => (self.skip_rows, usize::MAX / 2),
            });
        }
        map.insert(String::from("title"), json!(default_title));
        map.insert(String::from("delimiter"), json!(delim));
        map.insert(String::from("decimal_separator"), json!(dec));
        if !self.thousands_separator.conflicts_with_decimal(self.decimal_separator)
            && let Some(ts) = self.thousands_separator.wire_param()
        {
            map.insert(String::from("thousands_separator"), json!(ts));
        }
        map.insert(String::from("has_header"), json!(self.has_header_row()));
        map.insert(String::from("header_rows"), json!(header_rows));
        map.insert(String::from("has_row_titles"), json!(self.has_row_titles));
        if let Some(kind) = self.target_kind {
            map.insert(String::from("archetype"), json!(kind.as_wire_name()));
        }
        if !self.column_roles.is_empty() && matches!(self.target_kind, Some(curvebook_doc::TableKind::MultipleVariables)) {
            let mut roles_map = serde_json::Map::new();
            for (&col_idx, &role) in &self.column_roles {
                let role_str = match role {
                    curvebook_doc::VariableRole::Continuous => "continuous",
                    curvebook_doc::VariableRole::Categorical => "categorical",
                    curvebook_doc::VariableRole::Label => "label",
                    curvebook_doc::VariableRole::Calculated => continue,
                };
                roles_map.insert(col_idx.to_string(), json!(role_str));
            }
            if !roles_map.is_empty() {
                map.insert(String::from("column_roles"), Value::Object(roles_map));
            }
        }
        // `table.importCsv`'s engine wire schema (`ImportFilterSchema`) rejects `missing_sentinels`
        // and `filter_pattern`; strip them here (the wizard already applies them during preview/prep,
        // while live links pass the full `ImportFilterSpec` via `table.pasteLink`).
        filter.missing_sentinels.clear();
        filter.filter_pattern = None;
        map.insert(String::from("filter"), json!(filter));
        if let Some(col) = split_col {
            map.insert(String::from("split_by_column"), json!(col));
        }
        if self.extract_preamble_info {
            map.insert(String::from("extract_preamble_info"), json!(true));
        }
        Some(Value::Object(map))
    }

    /// Emit `"table.pasteLink"` (for live links) or `"table.paste"` (for static pastes).
    #[must_use]
    pub fn build_command_intent(&self, target_sheet_id: &SheetId, doc: Option<&ProjectDocument>) -> ToolCommandIntent {
        let spec = self.to_link_spec(doc);
        if self.is_live_link && !matches!(spec.source, LinkSource::Clipboard) {
            let link_id = (!self.link_id.trim().is_empty()).then_some(self.link_id.as_str());
            let provenance = (!self.provenance_note.trim().is_empty()).then_some(self.provenance_note.as_str());
            return ToolCommandIntent {
                command_id: String::from("table.pasteLink"),
                params: json!({
                    "target_sheet_id": target_sheet_id.as_str(),
                    "link_id": link_id,
                    "link_spec": spec,
                    "provenance": provenance,
                }),
            };
        }

        let delimiter = if self.delimiter == '\0' { String::from("\t") } else { self.delimiter.to_string() };
        let decimal_separator = if self.decimal_separator == ',' { "," } else { "." };
        let mut paste_filter = self.filter.clone();
        paste_filter.missing_sentinels.clear();
        paste_filter.filter_pattern = None;
        let mut params = serde_json::Map::new();
        params.insert(String::from("sheet_id"), json!(target_sheet_id.as_str()));
        params.insert(String::from("text"), json!(self.raw_text));
        params.insert(String::from("delimiter"), json!(delimiter));
        params.insert(String::from("decimal_separator"), json!(decimal_separator));
        if !self.thousands_separator.conflicts_with_decimal(self.decimal_separator)
            && let Some(ts) = self.thousands_separator.wire_param()
        {
            params.insert(String::from("thousands_separator"), json!(ts));
        }
        insert_placement_anchor_fields(&mut params, self.placement.mode, self.placement.anchor);
        params.insert(String::from("mode"), json!(self.placement.mode));
        params.insert(String::from("transpose"), json!(self.placement.transpose));
        params.insert(String::from("propagate_title_header"), json!(self.has_header_row()));
        params.insert(String::from("skip_contiguous_blanks"), json!(self.placement.skip_contiguous_blanks));
        params.insert(String::from("filter"), json!(paste_filter));
        ToolCommandIntent { command_id: String::from("table.paste"), params: Value::Object(params) }
    }
}
