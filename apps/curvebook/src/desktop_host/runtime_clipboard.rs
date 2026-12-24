#![forbid(unsafe_code)]

//! Desktop host clipboard cut/copy/paste and figure pasteboard integration.

use curvebook_doc::{SheetId, SheetSection};
use curvebook_ui_egui::control_io::host_routing::resolve_renderable_sheet_id;
use curvebook_ui_egui::egui_shell::PendingUiIntents;
use curvebook_ui_egui::interaction::InlineEditorTarget;
use curvebook_ui_egui::{ClipboardBundle, FIGURE_CLIPBOARD_DPI, OsAdapterStatus, UiOsError};
use serde_json::{Value, json};

use super::DesktopHostError;
use super::runtime::DesktopHostRuntime;
use super::types::{DesktopEventOutcome, DesktopWindowId};

fn isolated_clipboard_status() -> Result<OsAdapterStatus, UiOsError> {
    Ok(OsAdapterStatus::unavailable("os-pasteboard", "OS clipboard access is isolated in human-path-only mode"))
}

fn clipboard_bundle_meta_json(sheet_id: &SheetId, bundle: &ClipboardBundle) -> serde_json::Map<String, Value> {
    let mut meta = serde_json::Map::new();
    meta.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
    meta.insert(String::from("dpi"), json!(bundle.dpi));
    meta.insert(String::from("width_px"), json!(bundle.width_px));
    meta.insert(String::from("height_px"), json!(bundle.height_px));
    meta.insert(String::from("flavors"), json!(bundle.available_flavors()));
    meta.insert(String::from("pdf_bytes"), json!(bundle.pdf_bytes.len()));
    meta.insert(String::from("svg_bytes"), json!(bundle.svg.len()));
    meta.insert(String::from("png_bytes"), json!(bundle.png_bytes.len()));
    meta.insert(String::from("tiff_bytes"), json!(bundle.tiff_bytes.as_ref().map_or(0, Vec::len)));
    meta.insert(String::from("emf_bytes"), json!(bundle.emf_bytes.as_ref().map_or(0, Vec::len)));
    meta.insert(String::from("omits_plain_text_svg"), json!(true));
    meta
}

impl DesktopHostRuntime {
    /// Open the native file dialog for selecting an external `.curvebook` / `.cbtemplate` donor file
    /// and load its read-only donor metadata into the target modal (`R34.3`).
    ///
    /// Open the native file picker for an external donor project and return the validated path,
    /// without blocking to parse the donor document synchronously (`CB-1524`).
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if the window is unknown, the file picker fails, or the chosen path violates host confinement.
    pub fn pick_donor_file_path(&self, window_id: DesktopWindowId) -> Result<Option<String>, DesktopHostError> {
        let Some(adapter) = self.file_dialog_adapter.as_ref().map(std::sync::Arc::clone) else {
            return Ok(None);
        };
        let req = super::file_ops::file_dialog_req(
            "ui.donor.browse",
            super::NativeFileDialogKind::OpenFile,
            "CurveBook Projects & Templates (.curvebook, .cbtemplate)",
            &["curvebook", "cbtemplate"],
            None,
        );
        let Some(chosen) = adapter.pick(&req).map_err(DesktopHostError::InvalidInput)? else {
            return Ok(None);
        };
        let validated = self.validate_host_path_for_window(Some(window_id), &chosen)?;
        Ok(Some(validated.to_string_lossy().into_owned()))
    }

    /// Open the native file picker for an external donor project and synchronously commit the load.
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if the window is unknown, the file picker fails, or the chosen path violates host confinement.
    pub fn handle_donor_browse_request(
        &mut self,
        window_id: DesktopWindowId,
        target: curvebook_ui_egui::egui_shell::DonorPickerTarget,
    ) -> Result<(), DesktopHostError> {
        let Some(path) = self.pick_donor_file_path(window_id)? else {
            return Ok(());
        };
        let win = self.window_mut(window_id)?;
        let mut batch = curvebook_ui_egui::egui_shell::PendingUiIntents::default();
        batch.push(curvebook_ui_egui::egui_shell::UiIntent::LoadDonorProjectFile { target, path });
        let _ = win.commit_ui_intent_batch(&mut batch);
        Ok(())
    }

    /// Copy from the active inline editor, selected table cells, or active graph/layout into both
    /// the OS pasteboard and the host's fallback clipboard state.
    ///
    /// # Errors
    /// Returns [`DesktopHostError`] if `window_id` is unknown or clipboard serialization fails.
    pub fn cut_selection(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, DesktopHostError> {
        let copy_out = self.handle_clipboard_copy(window_id)?;
        if !copy_out.handled {
            return Ok(copy_out);
        }
        let win = self.window_mut(window_id)?;
        if win.app.inline_editor.active {
            win.app.inline_editor.buffer.clear();
            win.app.inline_editor.caret_byte = 0;
            if matches!(win.app.inline_editor.target, Some(InlineEditorTarget::GridCell { .. } | InlineEditorTarget::GridXCell { .. })) {
                win.app.grid.tool.editing_buffer = Some(win.app.inline_editor.buffer.clone());
            }
        } else if let Some(sheet_id) = win.app.document().active_sheet_id.clone()
            && let Some(ds) = win.app.document().data_sheet(&sheet_id).cloned()
            && !ds.frozen
        {
            for params in win.app.grid.clipboard_target(&ds).clear_cells_requests(&ds) {
                let _ = win.execute_and_journal("table.clearCells", params)?;
            }
        }
        Ok(DesktopEventOutcome { action: copy_out.action.replacen("copied", "cut", 1), ..copy_out })
    }

    fn format_os_clipboard_write(base_action: &str, write_res: Result<OsAdapterStatus, UiOsError>) -> Result<(String, Value), DesktopHostError> {
        match write_res {
            Ok(status) => {
                let action = if status.available { base_action.to_owned() } else { format!("{base_action}_os_unavailable") };
                let payload = serde_json::to_value(&status)
                    .map_err(|err| DesktopHostError::InvalidInput(format!("failed to serialize clipboard status: {err}")))?;
                Ok((action, json!({ "os_clipboard": payload })))
            }
            Err(err) => {
                Ok((format!("{base_action}_os_failed"), json!({ "os_clipboard": { "available": false, "synced": false, "error": err.to_string() } })))
            }
        }
    }

    fn read_paste_text_from_os_or_cache(
        &mut self,
        window_id: DesktopWindowId,
        inline_active: bool,
    ) -> Result<Result<(String, Option<Value>), DesktopEventOutcome>, DesktopHostError> {
        let os_read = if self.is_os_clipboard_isolated(window_id) { isolated_clipboard_status() } else { self.clipboard_adapter.read_text() };
        let fallback_or_err = |this: &Self, fallback_action: &str, note: Option<Value>, err_payload: Value| {
            if let Some(cached) = this.clipboard_text.clone() {
                return Ok(Ok((cached, note)));
            }
            let action = if this.clipboard_bundle.is_some() { "clipboard.paste_bundle_not_tabular" } else { fallback_action };
            Ok(Err(DesktopEventOutcome {
                command_result: Some(json!({ "os_clipboard": err_payload })),
                ..DesktopEventOutcome::window_action(false, window_id, action)
            }))
        };
        match os_read {
            Ok(status) if status.available => {
                let Some(os_text) = status.text.clone().filter(|t| !t.is_empty()) else {
                    let action = if !inline_active && self.clipboard_bundle.is_some() {
                        String::from("clipboard.paste_bundle_not_tabular")
                    } else {
                        String::from("clipboard.paste_empty")
                    };
                    return Ok(Err(DesktopEventOutcome {
                        command_result: Some(json!({ "os_clipboard": status })),
                        ..DesktopEventOutcome::window_action(false, window_id, action)
                    }));
                };
                let is_own_bundle_markup = !inline_active
                    && self
                        .clipboard_bundle
                        .as_ref()
                        .is_some_and(|b| (!b.svg.is_empty() && os_text == b.svg) || (!b.html.is_empty() && os_text == b.html));
                if is_own_bundle_markup {
                    return Ok(Err(DesktopEventOutcome::window_action(false, window_id, "clipboard.paste_bundle_not_tabular")));
                }
                Ok(Ok((os_text, None)))
            }
            Ok(status) => {
                let status_val = serde_json::to_value(&status).ok();
                let payload = status_val.clone().unwrap_or_else(|| json!(status));
                fallback_or_err(self, "clipboard.paste_os_unavailable", status_val, payload)
            }
            Err(err) => {
                let err_val = json!({ "available": false, "synced": false, "error": err.to_string() });
                fallback_or_err(self, "clipboard.paste_os_failed", Some(err_val.clone()), err_val)
            }
        }
    }

    pub(super) fn handle_clipboard_copy(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, DesktopHostError> {
        enum CopyTarget {
            InlineText(String),
            TableTsv(String),
            Bundle { sheet_id: SheetId, bundle: Box<ClipboardBundle> },
            NothingSelected,
        }

        let flavors = self.clipboard_adapter.preferred_flavors();
        let target = {
            let win = self.window_mut(window_id)?;
            if win.app.inline_editor.active {
                CopyTarget::InlineText(win.app.inline_editor.buffer.clone())
            } else if let Some(tsv) = win.app.prepare_active_data_sheet_clipboard_tsv()? {
                CopyTarget::TableTsv(tsv)
            } else if win.app.document().active_sheet_id.as_ref().is_some_and(|id| win.app.document().result_sheet(id).is_some()) {
                win.app.copy_active_result_selection_tsv().map_or(CopyTarget::NothingSelected, CopyTarget::TableTsv)
            } else if let Some(sheet_id) = win
                .app
                .document()
                .active_sheet_id
                .as_ref()
                .filter(|id| matches!(win.app.document().sheet_section(id), Some(SheetSection::Graphs | SheetSection::Layouts)))
                .cloned()
            {
                CopyTarget::Bundle {
                    sheet_id: sheet_id.clone(),
                    bundle: Box::new(
                        ClipboardBundle::from_sheet_with_flavors(win.app.session(), &sheet_id, FIGURE_CLIPBOARD_DPI, flavors)
                            .map_err(DesktopHostError::InvalidInput)?,
                    ),
                }
            } else {
                CopyTarget::NothingSelected
            }
        };

        let isolated = self.is_os_clipboard_isolated(window_id);
        let mut bundle_meta: Option<serde_json::Map<String, Value>> = None;
        let (copied_text, copied_bundle, base_action, write_res) = match target {
            CopyTarget::InlineText(text) => {
                let res = if isolated { isolated_clipboard_status() } else { self.clipboard_adapter.write_text(&text) };
                (Some(text), None, "clipboard.copied_inline_text", res)
            }
            CopyTarget::TableTsv(tsv) => {
                let res = if isolated { isolated_clipboard_status() } else { self.clipboard_adapter.write_text(&tsv) };
                (Some(tsv), None, "clipboard.copied_tsv", res)
            }
            CopyTarget::Bundle { sheet_id, bundle } => {
                bundle_meta = Some(clipboard_bundle_meta_json(&sheet_id, &bundle));
                let res = if isolated { isolated_clipboard_status() } else { self.clipboard_adapter.write_bundle(&bundle) };
                (None, Some(*bundle), "clipboard.copied_bundle", res)
            }
            CopyTarget::NothingSelected => {
                return Ok(DesktopEventOutcome::window_action(false, window_id, "clipboard.copy_nothing_selected"));
            }
        };

        self.clipboard_text = copied_text;
        self.clipboard_bundle = copied_bundle;
        let (action, mut result_json) = Self::format_os_clipboard_write(base_action, write_res)?;
        if let (Some(obj), Some(meta)) = (result_json.as_object_mut(), bundle_meta) {
            for (k, v) in meta {
                obj.insert(k, v);
            }
        }
        Ok(DesktopEventOutcome::command(window_id, action, "edit.copy", Some(result_json)))
    }

    /// Deprecated compatibility alias for ordinary figure Copy (`ui.clipboard.copyForSlides`, `PR121-01`).
    ///
    /// # Errors
    /// Returns an error if the window does not exist or vector/raster clipboard generation fails.
    pub fn handle_clipboard_copy_for_slides(&mut self, window_id: DesktopWindowId, dpi: u16) -> Result<DesktopEventOutcome, DesktopHostError> {
        let sheet_id = {
            let doc = self.window(window_id)?.app.document();
            doc.active_sheet_id
                .as_ref()
                .filter(|id| matches!(doc.sheet_section(id), Some(SheetSection::Graphs | SheetSection::Layouts)))
                .cloned()
                .or_else(|| resolve_renderable_sheet_id(doc))
        };
        let Some(sheet_id) = sheet_id else {
            return Ok(DesktopEventOutcome::window_action(false, window_id, "clipboard.copy_nothing_selected"));
        };
        let flavors = self.clipboard_adapter.preferred_flavors();
        let bundle = ClipboardBundle::from_sheet_with_flavors(self.window(window_id)?.app.session(), &sheet_id, dpi, flavors)
            .map_err(DesktopHostError::InvalidInput)?;
        let write_res =
            if self.is_os_clipboard_isolated(window_id) { isolated_clipboard_status() } else { self.clipboard_adapter.write_bundle(&bundle) };
        let mut meta = clipboard_bundle_meta_json(&sheet_id, &bundle);
        meta.insert(String::from("deprecated_alias_for"), json!("edit.copy"));
        self.clipboard_text = None;
        self.clipboard_bundle = Some(bundle);
        let (action, mut result_json) = Self::format_os_clipboard_write("clipboard.copied_bundle", write_res)?;
        if let Some(obj) = result_json.as_object_mut() {
            for (k, v) in meta {
                obj.insert(k, v);
            }
        }
        Ok(DesktopEventOutcome::command(window_id, action, "ui.clipboard.copyForSlides", Some(result_json)))
    }

    /// Copy plain text (for example an error or warning banner message) into both the internal
    /// clipboard mirror and the configured OS clipboard adapter.
    ///
    /// # Errors
    /// Returns an error if `window_id` is unknown or the clipboard adapter fails unexpectedly.
    pub fn copy_plain_text(&mut self, window_id: DesktopWindowId, text: &str) -> Result<DesktopEventOutcome, DesktopHostError> {
        let _ = self.window(window_id)?;
        let write_res = if self.is_os_clipboard_isolated(window_id) { isolated_clipboard_status() } else { self.clipboard_adapter.write_text(text) };
        self.clipboard_text = Some(text.to_owned());
        self.clipboard_bundle = None;
        let (action, result_json) = Self::format_os_clipboard_write("clipboard.copied_notice_text", write_res)?;
        Ok(DesktopEventOutcome { command_result: Some(result_json), ..DesktopEventOutcome::window_action(true, window_id, action) })
    }

    fn attach_os_clipboard_note(command_result: &mut Option<Value>, note: Value) {
        match command_result {
            Some(Value::Object(map)) => {
                map.insert(String::from("os_clipboard"), note);
            }
            _ => {
                *command_result = Some(json!({ "os_clipboard": note }));
            }
        }
    }

    /// Edit › Paste: place an image or copied result table on an active graph or layout (the same
    /// path as Cmd/Ctrl+V there), and paste tabular text into a data table otherwise.
    pub(super) fn handle_menu_paste(&mut self, window_id: DesktopWindowId) -> Result<DesktopEventOutcome, DesktopHostError> {
        let win = self.window_mut(window_id)?;
        let doc = win.app.document();
        let on_figure = !win.app.inline_editor.active
            && doc.active_sheet_id.as_ref().is_some_and(|id| doc.graph_sheet(id).is_some() || doc.layout_sheet(id).is_some());
        if !on_figure {
            return self.handle_clipboard_paste(window_id, None);
        }
        let seq_before = win.app.mutation_seq();
        let mut intents = PendingUiIntents::default();
        intents.push_ui("edit.paste", json!({}));
        win.commit_ui_intent_batch(&mut intents)?
            .into_first_error_result()
            .map_err(|err| DesktopHostError::InvalidInput(err.message().to_owned()))?;
        let pasted = win.app.mutation_seq() != seq_before;
        let action = if pasted { "clipboard.pasted_figure_object" } else { "clipboard.paste_nothing_for_figure" };
        Ok(DesktopEventOutcome { handled: pasted, ..DesktopEventOutcome::command(window_id, action, "edit.paste", None) })
    }

    pub(super) fn handle_clipboard_paste(
        &mut self,
        window_id: DesktopWindowId,
        text_override: Option<String>,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        self.handle_clipboard_paste_with_transpose(window_id, text_override, false)
    }

    pub(super) fn handle_clipboard_paste_with_transpose(
        &mut self,
        window_id: DesktopWindowId,
        text_override: Option<String>,
        transpose: bool,
    ) -> Result<DesktopEventOutcome, DesktopHostError> {
        let inline_active = !transpose && self.window(window_id)?.app.inline_editor.active;
        let (paste_text, os_note) = match text_override {
            Some(explicit) => (explicit, None),
            None => match self.read_paste_text_from_os_or_cache(window_id, inline_active)? {
                Ok(pair) => pair,
                Err(outcome) => return Ok(outcome),
            },
        };

        if inline_active {
            let win = self.window_mut(window_id)?;
            win.app.inline_editor.insert_text(&paste_text);
            if matches!(win.app.inline_editor.target, Some(InlineEditorTarget::GridCell { .. } | InlineEditorTarget::GridXCell { .. })) {
                win.app.grid.tool.editing_buffer = Some(win.app.inline_editor.buffer.clone());
            }
            let mut command_result = Some(json!({ "text": win.app.inline_editor.buffer }));
            if let Some(note) = os_note {
                Self::attach_os_clipboard_note(&mut command_result, note);
            }
            return Ok(DesktopEventOutcome {
                handled: true,
                action: String::from("inline_edit.text_input"),
                window_id: Some(window_id),
                command_result,
                ..Default::default()
            });
        }

        let win = self.window_mut(window_id)?;
        let target_sheet_id = win
            .app
            .document()
            .active_sheet_id
            .as_ref()
            .filter(|id| win.app.document().data_sheet(id).is_some())
            .cloned()
            .or_else(|| win.app.document().data_sheets.first().map(|ds| ds.id.clone()));

        let Some(sheet_id) = target_sheet_id else {
            return Ok(DesktopEventOutcome {
                handled: false,
                action: String::from("clipboard.paste_no_datasheet"),
                window_id: Some(window_id),
                ..Default::default()
            });
        };

        let anchor = win
            .app
            .grid
            .paste_anchor_for_sheet(&sheet_id)
            .or(win.app.grid.tool.active)
            .map_or_else(|| json!({ "row": 0, "col": 0, "subcol": 0 }), |c| json!({ "row": c.row, "col": c.col, "subcol": c.subcol }));
        let dec_char = win.app.locale_preset.decimal_separator;
        let clean_paste = paste_text.strip_prefix('\u{FEFF}').unwrap_or(&paste_text).replace('\0', "");
        let mut params = json!({
            "sheet_id": sheet_id.as_str(),
            "text": clean_paste,
            "decimal_separator": if dec_char == ',' { "," } else { "auto" },
            "anchor": anchor,
        });
        if dec_char == ','
            && !clean_paste.contains(';')
            && (clean_paste.contains('\t') || clean_paste.lines().all(|line| line.matches(',').count() <= 1))
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert(String::from("delimiter"), json!("\t"));
        }
        let cmd_id = if transpose { "table.pasteTranspose" } else { "table.paste" };
        let outcome = win.execute_and_journal(cmd_id, params)?;
        let mut command_result = Some(outcome.payload);
        if let Some(note) = os_note {
            Self::attach_os_clipboard_note(&mut command_result, note);
        }
        Ok(DesktopEventOutcome {
            handled: true,
            action: String::from(if transpose { "clipboard.pasted_table_transpose" } else { "clipboard.pasted_table" }),
            window_id: Some(window_id),
            command_id: Some(String::from(cmd_id)),
            command_result,
            ..Default::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_host::DesktopHostConfig;
    use curvebook_ui_egui::{StubPlatformClipboardAdapter, ViewportMetrics};
    use std::sync::Arc;

    #[test]
    fn cut_selection_syncs_grid_tool_editing_buffer() -> Result<(), Box<dyn std::error::Error>> {
        let vp = ViewportMetrics::new(960.0, 640.0, 1.0);
        let mut rt = DesktopHostRuntime::new(DesktopHostConfig {
            clipboard_adapter: Some(Arc::new(StubPlatformClipboardAdapter::new())),
            initial_viewport: vp,
            ..DesktopHostConfig::default()
        });
        let win_id = rt.open_window(None, vp)?;
        {
            let win = rt.window_mut(win_id)?;
            win.app.inline_editor.active = true;
            win.app.inline_editor.buffer = String::from("42.5");
            win.app.inline_editor.caret_byte = 4;
            win.app.inline_editor.target =
                Some(InlineEditorTarget::GridCell { sheet_id: SheetId::from("ds-1"), coord: curvebook_ui_egui::GridCellCoord::new(0, 0, 0) });
            win.app.grid.tool.editing_buffer = Some(String::from("42.5"));
        }
        let outcome = rt.cut_selection(win_id)?;
        assert!(outcome.handled);
        let win = rt.window(win_id)?;
        assert!(win.app.inline_editor.buffer.is_empty());
        assert_eq!(win.app.grid.tool.editing_buffer.as_deref(), Some(""), "cut_selection must clear grid.tool.editing_buffer");
        Ok(())
    }
}
