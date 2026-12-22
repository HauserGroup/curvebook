//! Shell workspace layout, navigation history, subcolumn mode, and gallery layout intent handlers.

use curvebook_doc::{ErrorCode, SheetId};
use curvebook_engine::EngineError;
use curvebook_math::SafeClamp;

use crate::UiApp;
use crate::dialogs_canvas::{ActiveDialog, sheet_subcolumn_mode, subcolumn_mode_wire_params};
use crate::egui_shell::intents::{UiIntent, UiIntentOutcome};
use crate::egui_shell::layout::{SidePaneId, pane_spec};

use super::modals;

pub(super) fn apply_shell_workspace_intent(app: &mut UiApp, intent: UiIntent) -> Result<UiIntentOutcome, EngineError> {
    match intent {
        UiIntent::SelectResultTab { index, sheet_id } => {
            let target_id = sheet_id.or_else(|| app.session.document().active_sheet_id.clone());
            if let Some(id) = target_id {
                let max_idx = app.session.document().result_sheet(&id).map_or(0, |rs| rs.tabs.len().saturating_sub(1));
                let clamped = index.min(max_idx);
                app.egui_views.results_view.per_sheet_active_tab.insert(id.clone(), clamped);
                if app.session.document().active_sheet_id.as_ref() == Some(&id) {
                    app.canvas_dialogs.result_view.active_tab_index = clamped;
                }
            }
        }
        UiIntent::SetResultReportOptions { format, scope } => {
            app.canvas_dialogs.result_view.report_format = format;
            app.canvas_dialogs.result_view.report_scope = scope;
        }
        UiIntent::OpenGraphInspector { sheet_id, tab, axis, series_index } => {
            crate::control_io::open_graph_inspector_direct(app, sheet_id.as_ref(), tab, axis, series_index)?;
        }
        UiIntent::SetFocusPane { pane } => {
            app.nav.active_pane = pane;
        }
        UiIntent::SetCanvasZoom { zoom } => {
            crate::egui_shell::canvas_view::apply_focused_manual_zoom(app, zoom);
        }
        UiIntent::CanvasPinchZoom { secondary, scale_delta, anchor_pt } => {
            crate::egui_shell::canvas_view::apply_pane_pinch_zoom(app, secondary, scale_delta, anchor_pt);
        }
        UiIntent::CanvasPanDelta { secondary, delta_x, delta_y } => {
            if app.split.enabled {
                let view = if secondary { &mut app.egui_views.center_stage.secondary_canvas_view } else { &mut app.egui_views.canvas_view };
                if let Some([mx, my]) = view.last_max_pan_pt {
                    view.pan_pt[0] = view.pan_pt[0].clamp_or_lo(-mx, mx);
                    view.pan_pt[1] = view.pan_pt[1].clamp_or_lo(-my, my);
                }
                let mut pan = [view.pan_pt[0] + delta_x, view.pan_pt[1] + delta_y];
                if pan.iter().all(|v| v.is_finite()) {
                    if let Some([mx, my]) = view.last_max_pan_pt {
                        pan[0] = pan[0].clamp_or_lo(-mx, mx);
                        pan[1] = pan[1].clamp_or_lo(-my, my);
                    }
                    view.pan_pt = pan;
                }
            } else {
                let clamp_single_pane_pan = |pan: &mut [f64; 2], base: [f32; 2], max_pan: Option<[f32; 2]>| {
                    if let Some([mx, my]) = max_pan {
                        let base_x = f64::from(base[0]);
                        let base_y = f64::from(base[1]);
                        let mx64 = f64::from(mx);
                        let my64 = f64::from(my);
                        pan[0] = (base_x + pan[0]).clamp_or_lo(-mx64, mx64) - base_x;
                        pan[1] = (base_y + pan[1]).clamp_or_lo(-my64, my64) - base_y;
                    }
                };
                let base = app.egui_views.canvas_view.pan_pt;
                let max_pan = app.egui_views.canvas_view.last_max_pan_pt;
                clamp_single_pane_pan(&mut app.canvas_dialogs.pan_zoom.pan_pt, base, max_pan);
                app.canvas_dialogs.pan_zoom.apply_pan_delta([f64::from(delta_x), f64::from(delta_y)], 0.016);
                clamp_single_pane_pan(&mut app.canvas_dialogs.pan_zoom.pan_pt, base, max_pan);
                app.canvas_dialogs.canvas.zoom = app.canvas_dialogs.pan_zoom.zoom;
                app.canvas_dialogs.canvas.pan_pt =
                    curvebook_chart::PointPt::new(app.canvas_dialogs.pan_zoom.pan_pt[0], app.canvas_dialogs.pan_zoom.pan_pt[1]);
            }
        }
        UiIntent::SetFormulaBarInput { text } => {
            let doc = app.session.document();
            app.shell.grid.formula_bar.set_input(text, None, doc);
            app.focus_widget_id = Some(String::from("formula_bar.input"));
        }
        UiIntent::CommitFormulaBar => {
            let res = crate::grid_view::commit_formula_bar(app)?;
            return Ok(UiIntentOutcome::Ui { command_id: String::from("table.setCalculatedVariable"), result: Some(res) });
        }
        UiIntent::CancelFormulaBar => {
            crate::grid_view::cancel_formula_bar(app);
        }
        UiIntent::AcceptFormulaBarCompletion => {
            let doc = app.session.document();
            if app.shell.grid.formula_bar.accept_completion(doc) {
                app.focus_widget_id = Some(String::from("formula_bar.input"));
            }
        }
        UiIntent::ToggleNavigatorSection { section } => {
            app.nav.toggle_section(section);
        }
        UiIntent::SetNavigatorSectionCollapsed { section, collapsed } => {
            app.nav.set_section_collapsed(section, collapsed);
        }
        UiIntent::SetNavigatorNestedParentCollapsed { sheet_id, collapsed } => {
            app.nav.set_nested_parent_collapsed(sheet_id, collapsed);
        }
        UiIntent::SetNavigatorSearch { query } => {
            app.nav.search_query = query;
        }
        UiIntent::SetNavigatorNesting { mode } => {
            app.nav.nesting_mode = mode;
        }
        UiIntent::SetSplitRatio { ratio } => {
            app.split.set_ratio(ratio);
        }
        UiIntent::ToggleInspectorPin => {
            let doc = app.session.document();
            if app.split.enabled {
                if app.split.inspector_pinned {
                    app.shell.split.inspector_pinned = false;
                    app.split.inspector_target_sheet_id = doc.active_sheet_id.clone();
                } else {
                    let target = app.split.effective_inspector_target(doc).cloned();
                    app.split.inspector_target_sheet_id = target;
                    app.split.inspector_pinned = app.split.inspector_target_sheet_id.is_some();
                    if app.split.inspector_pinned {
                        app.nav.inspector_open = true;
                        app.egui_views.trailing_collapsed_rail = false;
                    }
                }
            } else {
                app.shell.split.inspector_pinned = false;
                app.split.inspector_target_sheet_id = doc.active_sheet_id.clone();
            }
        }
        UiIntent::SwitchInspectorTarget { sheet_id } => {
            let doc = app.session.document();
            if doc.sheet_section(&sheet_id).is_some() {
                app.shell.split.inspector_target_sheet_id = Some(sheet_id);
                if app.split.enabled {
                    app.shell.split.sync_pin_invariants(doc);
                }
            }
        }
        UiIntent::SetPreviewFilter { filter } => {
            super::shell_commands::apply_preview_filter(app, filter);
        }
        UiIntent::SetCompactToolbar { compact } => {
            app.compact_toolbar = compact;
        }
        UiIntent::SetAltSelectsMenuBar { enabled } => {
            app.alt_selects_menu_bar = enabled;
        }
        UiIntent::SetPaletteOpen { open } => {
            if open {
                app.canvas_dialogs.open_command_palette();
                app.shell.canvas_dialogs.command_palette.sync_shortcuts(&app.shell.shortcuts);
                app.egui_views.command_palette.just_opened = true;
            } else if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::CommandPalette) {
                app.canvas_dialogs.active_dialog = ActiveDialog::None;
            }
        }
        UiIntent::OpenCheckpointsDialog => {
            let doc = app.session.document();
            app.shell.canvas_dialogs.open_checkpoints(doc);
        }
        UiIntent::SetLauncherOpen { open } => {
            app.egui_views.launcher_open = open;
            app.nav.welcome.open = open;
        }
        UiIntent::SyncLeadingWidth { width_pt } => {
            let clamped = pane_spec(SidePaneId::Navigator).clamp_width(width_pt);
            app.egui_views.leading_width_pt = Some(clamped);
        }
        UiIntent::SyncTrailingWidth { width_pt } => {
            let clamped = pane_spec(SidePaneId::Inspector).clamp_width(width_pt);
            app.egui_views.trailing_width_pt = Some(clamped);
        }
        UiIntent::ToggleLeadingCollapsedRail => {
            if !app.nav.navigator_open {
                app.nav.navigator_open = true;
                app.egui_views.leading_collapsed_rail = false;
            } else {
                app.egui_views.leading_collapsed_rail = !app.egui_views.leading_collapsed_rail;
            }
            app.reconcile_focus_after_pane_visibility_change();
        }
        UiIntent::ToggleTrailingCollapsedRail => {
            if !app.nav.inspector_open {
                app.nav.inspector_open = true;
                app.egui_views.trailing_collapsed_rail = false;
            } else {
                app.egui_views.trailing_collapsed_rail = !app.egui_views.trailing_collapsed_rail;
            }
            app.reconcile_focus_after_pane_visibility_change();
        }
        UiIntent::OpenInspector => {
            app.nav.inspector_open = true;
            app.egui_views.trailing_collapsed_rail = false;
        }
        UiIntent::HistoryBack => return step_history_intent(app, false),
        UiIntent::HistoryForward => return step_history_intent(app, true),
        UiIntent::DismissDiagnosticBanner { sheet_id } => {
            if !app.egui_views.center_stage.dismissed_banner_sheets.contains(&sheet_id) {
                app.egui_views.center_stage.dismissed_banner_sheets.push(sheet_id);
            }
        }
        UiIntent::DismissReopenRollup => {
            app.egui_views.center_stage.reopen_rollup_dismissed = true;
        }
        UiIntent::DismissExternalFileChanged => {
            app.dismiss_external_file_changed_banner();
        }
        UiIntent::DismissFigureExportWarning => {
            app.canvas_dialogs.figure_export_warning = None;
            app.canvas_dialogs.clear_notice_if_key(&crate::dialogs_canvas::NoticeKey::FigureExport);
        }
        UiIntent::DismissStatusBanner => {
            app.canvas_dialogs.clear_notice();
        }
        UiIntent::TriggerEasterEgg(egg) => {
            app.egui_views.active_easter_egg = Some(egg);
            app.canvas_dialogs.publish_notice(crate::dialogs_canvas::NoticeSeverity::Info, String::from(egg.toast_message()), None, None);
        }
        UiIntent::OpenCitationUrl => {
            app.open_citation_url().map_err(EngineError::new)?;
        }
        UiIntent::OpenRepositoryUrl => {
            app.open_repository_url().map_err(EngineError::new)?;
        }
        UiIntent::OpenHelpEmail => {
            app.open_help_email().map_err(EngineError::new)?;
        }
        UiIntent::OpenManualWebsite => {
            app.open_manual_website().map_err(EngineError::new)?;
        }
        UiIntent::OpenReleasesWebsite => {
            app.open_releases_website().map_err(EngineError::new)?;
        }
        UiIntent::OpenGitHubIssues => {
            app.open_github_issues().map_err(EngineError::new)?;
        }
        UiIntent::OpenHelpLinksModal => {
            app.egui_views.app_modals.shell_action = Some(crate::egui_shell::app_modals::ShellActionModal::HelpLinks);
        }
        UiIntent::OpenRetargetDialog { result_sheet_id, target_data_sheet_id } => {
            let doc = app.session.document();
            if let Some(rs) = doc.result_sheet(&result_sheet_id) {
                app.shell.canvas_dialogs.change_data.open_for_result(rs, doc);
                if let Some(target) = target_data_sheet_id {
                    app.canvas_dialogs.change_data.selected_target_id = Some(target);
                }
                app.canvas_dialogs.active_dialog = ActiveDialog::ChangeDataAnalyzed { result_sheet_id };
            }
        }
        UiIntent::BrushPoint { sheet_id, coord } => {
            super::shell_commands::apply_brush_point(app, &sheet_id, coord);
        }
        UiIntent::AddBrushedPoint { sheet_id, coord } => {
            let source = curvebook_chart::SourceCellId { sheet_id, row: coord.row, col: coord.col, subcol: coord.subcol };
            if !app.brushed_points.contains(&source) {
                app.brushed_points.push(source.clone());
            }
            if app.brushed_cell.is_none() {
                app.brushed_cell = Some(source);
            }
        }
        UiIntent::ClearBrush => {
            super::shell_commands::apply_clear_brush(app);
        }
        other => return modals::apply_modal_and_wizard_intent(app, other),
    }
    Ok(UiIntentOutcome::ShellUpdated)
}

fn step_history_intent(app: &mut UiApp, forward: bool) -> Result<UiIntentOutcome, EngineError> {
    let next_cursor = if forward {
        app.egui_views.can_go_forward().then(|| app.egui_views.history_cursor + 1)
    } else {
        app.egui_views.can_go_back().then(|| app.egui_views.history_cursor - 1)
    };
    let Some(cursor) = next_cursor else {
        return Ok(UiIntentOutcome::ShellUpdated);
    };
    let Some(sheet_id) = app.egui_views.active_sheet_history.get(cursor).cloned() else {
        return Ok(UiIntentOutcome::ShellUpdated);
    };
    let prev_active = app.session.document().active_sheet_id.clone();
    let outcome = app.execute_session_typed_cmd(curvebook_engine::EngineCommand::SheetSelect(curvebook_engine::cmd::sheet::SelectSheetParams {
        sheet_id: sheet_id.as_str().to_owned(),
        mode: None,
    }))?;
    app.egui_views.history_cursor = cursor;
    app.nav.gallery.open = false;
    app.nav.welcome.open = false;
    app.egui_views.launcher_open = false;
    super::finish_engine_intent_side_effects(app, "sheet.select", &outcome, prev_active.as_ref());
    Ok(UiIntentOutcome::Engine { command_id: String::from("sheet.select"), outcome })
}

fn batch_layout_grid_dims(count: usize) -> (u8, u8) {
    match count {
        0 | 1 => (1, 1),
        2 => (1, 2),
        3 | 4 => (2, 2),
        5 | 6 => (2, 3),
        7..=9 => (3, 3),
        _ => {
            let cols = (count as f64).sqrt().ceil().clamp_or_lo(1.0, 8.0) as u8;
            let rows = count.div_ceil(usize::from(cols)).clamp_or_lo(1, 8) as u8;
            (rows, cols)
        }
    }
}

pub(super) fn apply_place_selected_onto_new_layout(app: &mut UiApp, graph_ids: &[SheetId]) -> Result<UiIntentOutcome, EngineError> {
    let valid: Vec<SheetId> = {
        let doc = app.session.document();
        graph_ids.iter().filter(|id| doc.graph_sheet(id).is_some()).cloned().collect()
    };
    if valid.is_empty() {
        return Ok(UiIntentOutcome::ShellUpdated);
    }
    let (rows, cols) = batch_layout_grid_dims(valid.len());
    let placed = valid.len().min(usize::from(rows) * usize::from(cols));
    let skipped = valid.len().saturating_sub(placed);
    let placed_ids = &valid[..placed];
    let layout_id = app.execute_atomic_group(|a| {
        let create_out = a.execute_session_ui_cmd(
            "layout.create",
            serde_json::json!({
                "grid_template": [rows, cols],
                "title": format!("Layout ({placed})"),
            }),
        )?;
        let Some(created_raw) = create_out.payload.get("sheet_id").and_then(|v| v.as_str()) else {
            return Ok::<_, EngineError>(None);
        };
        let layout_id = SheetId::new(created_raw);
        let mut composer = crate::dialogs_canvas::PageLayoutComposerState { rows, cols, ..Default::default() };
        composer.layout_sheet_id = Some(layout_id.clone());
        composer.arrange_grid(placed_ids, 14.0, 10.0);
        let _ = a.execute_session_ui_cmd(
            "layout.setSpec",
            serde_json::json!({
                "sheet_id": layout_id.as_str(),
                "spec": composer.to_layout_spec(),
            }),
        )?;
        let _ = a.execute_session_typed_cmd(curvebook_engine::EngineCommand::SheetSelect(curvebook_engine::cmd::sheet::SelectSheetParams {
            sheet_id: layout_id.as_str().to_owned(),
            mode: None,
        }))?;
        Ok(Some(layout_id))
    })?;
    let Some(layout_id) = layout_id else {
        return Ok(UiIntentOutcome::ShellUpdated);
    };
    app.nav.gallery.open = false;
    app.sync_views();
    if skipped > 0 {
        let placed_lbl = crate::i18n::tr(&app.locale, "gallery.layout_limit_placed");
        let skipped_lbl = crate::i18n::tr(&app.locale, "gallery.layout_limit_skipped");
        app.canvas_dialogs.publish_notice(
            crate::dialogs_canvas::NoticeSeverity::Warning,
            format!("{placed_lbl} {placed}/{} — {skipped} {skipped_lbl}", valid.len()),
            None,
            Some(crate::dialogs_canvas::NoticeKey::Operation(String::from("ui.gallery.placeOnNewLayout"))),
        );
    }
    Ok(UiIntentOutcome::Ui {
        command_id: String::from("ui.gallery.placeOnNewLayout"),
        result: Some(serde_json::json!({ "sheet_id": layout_id.as_str(), "panel_count": placed, "skipped_count": skipped })),
    })
}

pub(super) fn request_table_subcolumn_mode(
    app: &mut UiApp,
    sheet_id: SheetId,
    target_mode: curvebook_doc::SubcolumnMode,
) -> Result<UiIntentOutcome, EngineError> {
    let Some(ds) = app.document().data_sheet(&sheet_id) else {
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", sheet_id.as_str())));
    };
    if ds.frozen {
        return Err(EngineError::from(curvebook_doc::DocError::SheetFrozen { sheet_id }));
    }
    let Some(source_mode) = sheet_subcolumn_mode(ds) else {
        return Err(EngineError::with_code(ErrorCode::BadInput, "table does not support subcolumn mode editing"));
    };
    let preview_params = subcolumn_mode_wire_params(&sheet_id, target_mode, false, true);
    let out = app.execute_session_ui_cmd("table.setSubcolumnMode", preview_params)?;
    let p = out.payload.get("preview").unwrap_or(&out.payload);
    let no_op = p.get("no_op").and_then(serde_json::Value::as_bool).unwrap_or(false);
    if no_op {
        app.egui_views.trailing_studio.pending_subcolumn_confirm = None;
        return Ok(UiIntentOutcome::ShellUpdated);
    }
    let lossy = p.get("lossy").and_then(serde_json::Value::as_bool).unwrap_or(false);
    if !lossy {
        app.egui_views.trailing_studio.pending_subcolumn_confirm = None;
        let commit_params = subcolumn_mode_wire_params(&sheet_id, target_mode, false, false);
        let outcome = app.execute_command("table.setSubcolumnMode", commit_params)?;
        return Ok(UiIntentOutcome::Engine { command_id: String::from("table.setSubcolumnMode"), outcome });
    }
    let usize_field = |k: &str| p.get(k).and_then(serde_json::Value::as_u64).and_then(|v| usize::try_from(v).ok()).unwrap_or(0);
    let bool_field = |k: &str| p.get(k).and_then(serde_json::Value::as_bool).unwrap_or(false);
    let warnings = p
        .get("warnings")
        .and_then(serde_json::Value::as_array)
        .map(|items| items.iter().filter_map(|w| w.as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    let mutation_seq = app.mutation_seq();
    app.egui_views.trailing_studio.pending_subcolumn_confirm = Some(crate::egui_shell::trailing_studio::PendingSubcolumnModeConfirm {
        sheet_id,
        source_mode,
        target_mode,
        dropped_cells: usize_field("dropped_cells"),
        dropped_exclusions: usize_field("dropped_exclusions"),
        truncated_subcolumn_titles: usize_field("truncated_subcolumn_titles"),
        semantic_reinterpretation: bool_field("semantic_reinterpretation"),
        has_linked_regions: bool_field("has_linked_regions"),
        affected_point_overrides: usize_field("affected_point_overrides"),
        warnings,
        mutation_seq,
    });
    Ok(UiIntentOutcome::ShellUpdated)
}
