//! `.xlsx` target picker (structured Tables, Defined Names, Worksheet + Cell Range), formula-cache
//! diagnostics badge, and unified source-linking controls for `import_preview`.

use egui::{RichText, Ui};

use crate::i18n::{tr, tr_or_fallback};
use crate::import_state::{SpreadsheetFileKind, XlsxTargetMode};
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::FormCtx;
use super::super::ui_kit::{TooltipMode, TooltipSpec, choice_pill, record_modal_input, record_modal_text, show_tooltip_with_mode};
use super::{FrameInspectMeta, PreviewModalShared, render_callout_box};

fn preview_role_label(role: curvebook_doc::VariableRole) -> &'static str {
    match role {
        curvebook_doc::VariableRole::Continuous => "Continuous",
        curvebook_doc::VariableRole::Categorical => "Categorical",
        curvebook_doc::VariableRole::Label => "Label",
        curvebook_doc::VariableRole::Calculated => "Calculated",
    }
}

fn next_preview_role(role: curvebook_doc::VariableRole) -> curvebook_doc::VariableRole {
    match role {
        curvebook_doc::VariableRole::Continuous => curvebook_doc::VariableRole::Categorical,
        curvebook_doc::VariableRole::Categorical => curvebook_doc::VariableRole::Label,
        curvebook_doc::VariableRole::Label | curvebook_doc::VariableRole::Calculated => curvebook_doc::VariableRole::Continuous,
    }
}

/// Render the per-column detected variable-type badge, inline override toggle, and parse-warning
/// counter directly beneath the header row of `render_live_table_preview` (`EW-A02`, `R39.1`).
pub(super) fn render_preview_role_strip(
    g: &mut Ui,
    meta: &mut FrameInspectMeta,
    sh: &mut PreviewModalShared<'_>,
    table: &crate::import_state::SpreadsheetPreviewTable,
) {
    let tokens = sh.tokens;
    let is_delimited = sh.st.file_kind.is_delimited();
    let use_live_link = sh.st.is_live_link && sh.st.supports_live_link();
    let is_mv = table.resolved_kind == Some(curvebook_doc::TableKind::MultipleVariables);
    let can_override_role = is_delimited && !use_live_link && is_mv;
    g.label(RichText::new("").small());
    for (c_idx, role_opt) in table.column_roles.iter().enumerate() {
        let Some(role) = *role_opt else {
            g.label(RichText::new("Row title").small().color(tokens.text_muted));
            continue;
        };
        let data_col = c_idx.saturating_sub(table.column_data_start);
        let inferred = table.column_role_inferred.get(c_idx).copied().unwrap_or(true);
        let role_lbl = preview_role_label(role);
        let bad_count = table.column_non_numeric_counts.get(c_idx).copied().unwrap_or(0);
        g.horizontal(|cell_ui| {
            let wid = format!("import_preview.col_role.{data_col}");
            let active = !inferred;
            let disabled_reason = if can_override_role {
                None
            } else if use_live_link {
                Some("Column type overrides are unavailable while Live Link is enabled; turn off Live Link to lock variable roles")
            } else {
                Some("Detected variable type (override available for non-linked Multiple Variables CSV/TSV imports)")
            };
            let resp = choice_pill(cell_ui, tokens, role_lbl, active, can_override_role);
            let ak = format!("Column {} type: {role_lbl}", table.headers.get(c_idx).map_or("", String::as_str));
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, can_override_role, ak.clone()));
            let entry = crate::egui_shell::FrameInspectEntryInput::modal(&wid, "button", role_lbl, Some(role_lbl.to_owned()), can_override_role);
            FormCtx::modal(cell_ui, tokens, meta).record_modal_entry(&resp, crate::egui_shell::FrameInspectEntryInput { disabled_reason, ..entry });
            let resp = if let Some(reason) = disabled_reason {
                show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(role_lbl).with_disabled_reason(reason), TooltipMode::ModalAlwaysOpen)
            } else {
                let summary = if active {
                    "Click to cycle type (sets Multiple Variables table); right-click to reset to Detected"
                } else {
                    "Click to override column type (sets Multiple Variables table)"
                };
                show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(role_lbl).with_summary(summary), TooltipMode::ModalAlwaysOpen)
            };
            if can_override_role && active && resp.secondary_clicked() {
                sh.st.to_mut().column_roles.remove(&data_col);
                sh.dirty = true;
            } else if can_override_role && resp.clicked() {
                let next_role = next_preview_role(role);
                let st_mut = sh.st.to_mut();
                st_mut.target_kind = Some(curvebook_doc::TableKind::MultipleVariables);
                st_mut.column_roles.insert(data_col, next_role);
                sh.dirty = true;
            }
            if bad_count > 0 {
                let badge = format!("! {bad_count}");
                let warn_wid = format!("import_preview.col_warn.{data_col}");
                let col_name = table.headers.get(c_idx).map_or("", String::as_str);
                let warn_resp =
                    cell_ui.add(egui::Label::new(RichText::new(&badge).small().strong().color(tokens.warning)).sense(egui::Sense::hover()));
                let summary = format!("{bad_count} non-numeric cell(s) in column `{col_name}`");
                let _ = super::ui_kit::show_tooltip_with_mode(
                    &warn_resp,
                    tokens,
                    super::ui_kit::TooltipSpec::new("Malformed numeric values").with_summary(&summary),
                    super::ui_kit::TooltipMode::ModalAlwaysOpen,
                );
                record_modal_text(cell_ui, &warn_resp, meta, &warn_wid, &badge);
            }
        });
    }
    g.end_row();
}

/// Render one preview body cell, flagging malformed non-numeric values inline (`EW-A02`, `R39.1`).
pub(super) fn render_preview_data_cell(
    g: &mut Ui,
    meta: &mut FrameInspectMeta,
    tokens: &super::Tokens,
    table: &crate::import_state::SpreadsheetPreviewTable,
    r_idx: usize,
    c_idx: usize,
    val: &str,
) {
    let malformed = table.malformed_cells.get(r_idx).and_then(|r| r.get(c_idx)).copied().unwrap_or(false);
    let shown;
    let resp = if malformed {
        shown = format!("! {val}");
        let r = g.add(egui::Label::new(RichText::new(&shown).small().strong().color(tokens.warning)).sense(egui::Sense::hover()));
        let _ = super::ui_kit::show_tooltip_with_mode(
            &r,
            tokens,
            super::ui_kit::TooltipSpec::new("Non-numeric value").with_summary("Non-numeric value in numeric column"),
            super::ui_kit::TooltipMode::ModalAlwaysOpen,
        );
        let ak = format!("{shown} (non-numeric value in numeric column)");
        r.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, ak.clone()));
        r
    } else {
        shown = val.to_owned();
        g.label(RichText::new(val).small().color(tokens.text_primary))
    };
    if r_idx < 8 && c_idx < 8 {
        let wid = format!("import_preview.cell.{r_idx}.{c_idx}");
        record_modal_text(g, &resp, meta, &wid, &shown);
    }
}

/// Render the `.xlsx` target picker (**Tables** first with a live-link recommendation, then
/// **Defined Names**, then **Worksheet + Cell Range**) whenever structured targets exist.
pub(super) fn render_xlsx_target_section(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let has_tables = !sh.st.xlsx_tables.is_empty();
    let has_names = !sh.st.xlsx_defined_names.is_empty();
    if !has_tables && !has_names {
        return;
    }

    let tokens = sh.tokens;
    let locale = sh.locale;

    ui.horizontal_wrapped(|row| {
        row.set_max_width(sh.body_w);
        let heading = tr_or_fallback(locale, "import_preview.xlsx_target.heading", "Excel target");
        row.label(RichText::new(heading).strong().color(tokens.text_primary));

        if has_tables {
            let lbl = format!("{} ({})", tr_or_fallback(locale, "import_preview.xlsx_target.tables", "Tables"), sh.st.xlsx_tables.len());
            let active = sh.st.xlsx_target_mode == XlsxTargetMode::Table;
            let resp = choice_pill(row, tokens, &lbl, active, true);
            FormCtx::modal(row, tokens, meta).record_modal(&resp, "import_preview.xlsx_mode.table", "radio", &lbl, Some(active.to_string()), true);
            if resp.clicked() && !active {
                let st = sh.st.to_mut();
                st.xlsx_target_mode = XlsxTargetMode::Table;
                if st.selected_xlsx_table.is_none() {
                    st.selected_xlsx_table = st.xlsx_tables.first().map(|t| t.display_name.clone());
                }
                sh.dirty = true;
            }
            let rec_hint = tr_or_fallback(locale, "import_preview.xlsx_target.recommended", "Recommended for live links");
            row.label(RichText::new(rec_hint).small().color(tokens.link_green));
        }

        if has_names {
            let lbl = format!(
                "{} ({})",
                tr_or_fallback(locale, "import_preview.xlsx_target.defined_names", "Defined Names"),
                sh.st.xlsx_defined_names.len()
            );
            let active = sh.st.xlsx_target_mode == XlsxTargetMode::DefinedName;
            let resp = choice_pill(row, tokens, &lbl, active, true);
            FormCtx::modal(row, tokens, meta).record_modal(
                &resp,
                "import_preview.xlsx_mode.defined_name",
                "radio",
                &lbl,
                Some(active.to_string()),
                true,
            );
            if resp.clicked() && !active {
                let st = sh.st.to_mut();
                st.xlsx_target_mode = XlsxTargetMode::DefinedName;
                if st.selected_xlsx_defined_name.is_none() {
                    let first = st.xlsx_defined_names.first().cloned();
                    st.select_xlsx_defined_name(first.as_ref());
                }
                sh.dirty = true;
            }
        }

        let ws_lbl = tr_or_fallback(locale, "import_preview.xlsx_target.worksheet_range", "Worksheet + Range");
        let ws_active = sh.st.xlsx_target_mode == XlsxTargetMode::WorksheetRange;
        let ws_resp = choice_pill(row, tokens, ws_lbl, ws_active, true);
        FormCtx::modal(row, tokens, meta).record_modal(
            &ws_resp,
            "import_preview.xlsx_mode.worksheet",
            "radio",
            ws_lbl,
            Some(ws_active.to_string()),
            true,
        );
        if ws_resp.clicked() && !ws_active {
            sh.st.to_mut().xlsx_target_mode = XlsxTargetMode::WorksheetRange;
            sh.dirty = true;
        }
    });

    match sh.st.xlsx_target_mode {
        XlsxTargetMode::Table => {
            ui.add_space(tokens.metrics.space_xs);
            let tables_snap = sh.st.xlsx_tables.clone();
            let current = sh.st.selected_xlsx_table.clone();
            let mut active_has_totals = false;
            ui.horizontal_wrapped(|row| {
                row.set_max_width(sh.body_w);
                for (idx, tbl) in tables_snap.iter().enumerate() {
                    let active = current.as_deref() == Some(tbl.display_name.as_str()) || current.as_deref() == Some(tbl.name.as_str());
                    if active && tbl.totals_row_count > 0 {
                        active_has_totals = true;
                    }
                    let pill_lbl = format!("{} ({}!{})", tbl.display_name, tbl.sheet_name, tbl.ref_range);
                    let wid = format!("import_preview.xlsx_table.{idx}");
                    let resp = choice_pill(row, tokens, &pill_lbl, active, true);
                    FormCtx::modal(row, tokens, meta).record_modal(&resp, &wid, "radio", &pill_lbl, Some(active.to_string()), true);
                    if resp.clicked() && !active {
                        sh.st.to_mut().selected_xlsx_table = Some(tbl.display_name.clone());
                        sh.dirty = true;
                    }
                }
            });
            if active_has_totals {
                let tot_lbl = tr_or_fallback(locale, "import_preview.xlsx_target.include_totals", "Include table totals row");
                if FormCtx::modal(ui, tokens, meta).modal_checkbox(
                    "import_preview.xlsx_target.include_totals",
                    tot_lbl,
                    sh.st.include_totals_row,
                    &ControlEnablement::enabled(),
                ) {
                    let next = !sh.st.include_totals_row;
                    sh.st.to_mut().include_totals_row = next;
                    sh.dirty = true;
                }
            }
        }
        XlsxTargetMode::DefinedName => {
            ui.add_space(tokens.metrics.space_xs);
            let names_snap = sh.st.xlsx_defined_names.clone();
            let current = (sh.st.selected_xlsx_defined_name.clone(), sh.st.selected_xlsx_defined_name_scope.clone());
            ui.horizontal_wrapped(|row| {
                row.set_max_width(sh.body_w);
                for (idx, dn) in names_snap.iter().enumerate() {
                    let active = current.0.as_deref() == Some(dn.name.as_str()) && current.1 == dn.scope_sheet;
                    let pill_lbl = format!("{} ({}!{})", dn.name, dn.sheet_name, dn.ref_range);
                    let wid = format!("import_preview.xlsx_name.{idx}");
                    let resp = choice_pill(row, tokens, &pill_lbl, active, true);
                    FormCtx::modal(row, tokens, meta).record_modal(&resp, &wid, "radio", &pill_lbl, Some(active.to_string()), true);
                    if resp.clicked() && !active {
                        sh.st.to_mut().select_xlsx_defined_name(Some(dn));
                        sh.dirty = true;
                    }
                }
            });
        }
        XlsxTargetMode::WorksheetRange => {}
    }
}

/// Render a subtle cached-formula badge or fail-closed uncached-formula warning banner.
pub(super) fn render_xlsx_formula_diagnostics(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &PreviewModalShared<'_>) {
    if sh.st.file_kind != SpreadsheetFileKind::Xlsx {
        return;
    }
    let tokens = sh.tokens;
    let locale = sh.locale;
    if sh.snapshot.uncached_formula_cells > 0 {
        let samples = if sh.snapshot.uncached_formula_examples.is_empty() {
            String::new()
        } else {
            format!(" ({})", sh.snapshot.uncached_formula_examples.join(", "))
        };
        let msg = tr_or_fallback(
            locale,
            "import_preview.xlsx_formula.uncached_warning",
            "Contains {n} uncached Excel formula cell(s){samples}. Open and save the workbook in Excel so cached values are written before live linking.",
        )
        .replace("{n}", &sh.snapshot.uncached_formula_cells.to_string())
        .replace("{samples}", &samples);
        render_callout_box(ui, meta, tokens, sh.body_w, "import_preview.xlsx_uncached_formulas", true, &msg);
        ui.add_space(tokens.metrics.space_xs);
    } else if sh.snapshot.cached_formula_cells > 0 {
        let badge = tr_or_fallback(locale, "import_preview.xlsx_formula.cached_badge", "Includes {n} cached Excel formula cell(s)")
            .replace("{n}", &sh.snapshot.cached_formula_cells.to_string());
        let resp = ui.label(RichText::new(&badge).small().color(tokens.text_muted));
        record_modal_text(ui, &resp, meta, "import_preview.xlsx_cached_formulas", &badge);
        ui.add_space(tokens.metrics.space_xs);
    }
}

/// Render the **Source linking & provenance** subsection under **More options** for both delimited
/// (`.csv`/`.tsv`) and `.xlsx` files.
pub(super) fn render_more_source_linking_unified(ui: &mut Ui, meta: &mut FrameInspectMeta, sh: &mut PreviewModalShared<'_>) {
    let tokens = sh.tokens;
    let locale = sh.locale;
    ui.label(RichText::new(tr(locale, "import_preview.section.source_linking")).strong().color(tokens.text_strong));
    ui.add_space(tokens.metrics.space_xs);

    let link_supported = sh.st.supports_live_link();
    let mut link_on = sh.st.is_live_link && link_supported;
    let link_lbl = tr(locale, "import_preview.opt.link_source");
    let link_en = if link_supported {
        ControlEnablement::enabled()
    } else {
        let disabled_msg = if sh.st.file_kind == SpreadsheetFileKind::Xlsx {
            tr_or_fallback(
                locale,
                "import_preview.link_xlsx_disabled",
                "Live linking requires a local .xlsx path and a single Table, Defined Name, or worksheet without column splitting.",
            )
        } else {
            tr(locale, "import_preview.link_source_disabled")
        };
        ControlEnablement::disabled(disabled_msg)
    };
    if FormCtx::modal(ui, tokens, meta).modal_checkbox("import_preview.opt.link_source", link_lbl, link_on, &link_en) {
        link_on = !link_on;
        let st = sh.st.to_mut();
        st.is_live_link = link_on;
        if link_on {
            st.column_roles.clear();
        }
        // Default-on for live links, default-off when toggling back to one-shot import.
        st.record_source_constants = link_on;
        sh.dirty = true;
    }

    if link_on && sh.st.file_kind.is_delimited() {
        ui.horizontal(|row| {
            let link_id_lbl = tr(locale, "import_preview.link_id");
            row.label(format!("{link_id_lbl}:"));
            let lr = crate::egui_shell::ui_kit::input_border_scope(row, tokens, |ui| {
                ui.add(
                    crate::egui_shell::ui_kit::singleline_text_edit(&mut sh.ui_state.link_id_draft)
                        .hint_text(tr(locale, "import_preview.hint.optional"))
                        .desired_width(140.0),
                )
            });
            record_modal_input(row, &lr, meta, "import_preview.input.link_id", link_id_lbl, &sh.ui_state.link_id_draft, true);
            if lr.changed() {
                sh.st.to_mut().link_id = sh.ui_state.link_id_draft.clone();
                sh.dirty = true;
            }
        });
    }

    let prov_lbl =
        tr_or_fallback(locale, "import_preview.opt.record_source_constants", "Record Source File & Location in paired InfoSheet (filename only)");
    let ext_lbl = tr(locale, "import_preview.opt.extract_preamble");
    ui.horizontal_wrapped(|row| {
        row.set_max_width(sh.body_w);
        if FormCtx::modal(row, tokens, meta).modal_checkbox(
            "import_preview.opt.record_source_constants",
            prov_lbl,
            sh.st.record_source_constants,
            &ControlEnablement::enabled(),
        ) {
            let next = !sh.st.record_source_constants;
            sh.st.to_mut().record_source_constants = next;
            sh.dirty = true;
        }
        if FormCtx::modal(row, tokens, meta).modal_checkbox(
            "import_preview.opt.extract_preamble",
            ext_lbl,
            sh.st.extract_preamble_info,
            &ControlEnablement::enabled(),
        ) {
            let next_extract = !sh.st.extract_preamble_info;
            sh.st.to_mut().extract_preamble_info = next_extract;
            sh.dirty = true;
        }
    });
}
