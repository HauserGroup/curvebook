//! HiDPI viewport coordinate metrics, keyboard/shortcut/inline-edit dispatch,
//! inertial pan/zoom state, and in-memory [`VirtualWorkspaceFolder`] (`G6`, `M7`, `QOL-4`, `QOL-5`, `QOL-10`).

mod editors;
mod keyboard;
mod text_fields;
mod types;

use curvebook_chart::PointPt;
pub use curvebook_format::VirtualWorkspaceFolder;
use curvebook_math::SafeClamp;
use serde_json::{Value, json};

use crate::UiApp;
use crate::dialogs_canvas::ActiveDialog;
use crate::error::UiError;

pub use editors::{InlineEditorState, InlineEditorTarget, TextFieldBufferMap, TextFieldEditState};
pub use keyboard::build_shortcut_candidates;
#[cfg(test)]
use keyboard::secondary_ctrl_y_redo_allowed_for_os;
pub(crate) use keyboard::{copy_figure_sheet_bundle_dpi, handle_key_down, resolve_figure_sheet_for_shortcut, resolve_result_sheet_for_shortcut};
pub(crate) use text_fields::{clear_inspector_axis_buffers, flush_pending_info_notes};
pub use text_fields::{clear_modal_text_buffers, sync_edit_params_text_buffers};
pub use types::{
    ActiveDragHandle, CANVAS_ZOOM_PRESETS, CanvasDragTarget, GridDividerDragKind, InteractionControllerState, KeyModifiers, LayoutResizeHandle,
    PointerButton, ResultTableClipboard, UiEventOutcome, UiInputEvent, ViewportMetrics, next_zoom_preset,
};

fn dispatch_ui_event_inner(app: &mut UiApp, event: UiInputEvent, metrics: ViewportMetrics) -> Result<UiEventOutcome, UiError> {
    flush_pending_info_notes(app, true);
    let outcome = match event {
        UiInputEvent::PointerDown { x, y, button, .. } => {
            app.interaction.last_logical_pos = Some([x, y]);
            if button == PointerButton::Primary {
                app.interaction.pointer_down = true;
                UiEventOutcome { handled: true, action: String::from("pointer_down"), ..Default::default() }
            } else if button == PointerButton::Secondary {
                clear_context_menu_state(app);
                UiEventOutcome { handled: false, action: String::from("secondary_click_ignored"), ..Default::default() }
            } else {
                UiEventOutcome { handled: false, action: String::from("pointer_down_ignored"), ..Default::default() }
            }
        }
        UiInputEvent::PointerMove { x, y, .. } => {
            app.interaction.last_logical_pos = Some([x, y]);
            UiEventOutcome { handled: false, action: String::from("pointer_move"), ..Default::default() }
        }
        UiInputEvent::PointerUp { x, y, button, .. } => {
            app.interaction.last_logical_pos = Some([x, y]);
            if button == PointerButton::Primary {
                app.interaction.pointer_down = false;
            }
            UiEventOutcome { handled: true, action: String::from("pointer_up"), ..Default::default() }
        }
        UiInputEvent::DoubleClick { x, y, .. } => {
            app.interaction.last_logical_pos = Some([x, y]);
            UiEventOutcome { handled: false, action: String::from("double_click"), ..Default::default() }
        }
        UiInputEvent::WheelZoom { x, y, delta_y, modifiers } => dispatch_mouse_wheel(app, metrics, x, y, 0.0, delta_y, modifiers)?,
        UiInputEvent::PinchZoom { x, y, scale_delta } => handle_pinch_zoom(app, metrics, [x, y], scale_delta),
        UiInputEvent::InertialPan { delta_x, delta_y, dt_sec, step_coast } => {
            handle_inertial_pan(app, metrics, [delta_x, delta_y], dt_sec, step_coast)
        }
        UiInputEvent::KeyDown { key, modifiers } => handle_key_down(app, metrics, &key, modifiers)?,
        UiInputEvent::TextInput { text } => text_fields::handle_text_input(app, metrics, &text),
        UiInputEvent::CommitInlineEdit => commit_inline_edit(app)?,
        UiInputEvent::CancelInlineEdit => cancel_inline_edit(app),
    };
    app.sync_views();
    Ok(outcome)
}

/// Dispatch an interactive [`UiInputEvent`] against `app` under `metrics` (`G6`, `M7`).
///
/// # Errors
/// Returns [`UiError`] if a triggered engine or UI command fails.
pub fn dispatch_ui_event(app: &mut UiApp, event: UiInputEvent, metrics: ViewportMetrics) -> Result<UiEventOutcome, UiError> {
    dispatch_ui_event_inner(app, event, metrics)
}

pub(crate) fn close_active_modal(app: &mut UiApp) {
    if matches!(app.canvas_dialogs.active_dialog, ActiveDialog::EditAnalysisParameters { .. }) {
        crate::dialogs_canvas::clear_fit_parameter_inputs(app);
        app.canvas_dialogs.edit_params.clear_session();
    }
    app.egui_views.command_palette.just_opened = false;
    app.egui_views.command_palette.hovered_index = None;
    app.canvas_dialogs.close_dialog();
}

pub(super) fn clear_context_menu_state(app: &mut UiApp) {
    app.interaction.context_menu_target = None;
}

/// Dispatch a mouse-wheel or trackpad scroll event across data sheets and graph/layout canvases.
///
/// # Errors
/// Returns [`UiError`] only if a triggered state refresh fails.
pub fn dispatch_mouse_wheel(
    app: &mut UiApp,
    metrics: ViewportMetrics,
    x: f64,
    y: f64,
    delta_x: f64,
    delta_y: f64,
    modifiers: KeyModifiers,
) -> Result<UiEventOutcome, UiError> {
    if !delta_x.is_finite() || !delta_y.is_finite() {
        return Ok(UiEventOutcome { handled: false, action: String::from("mouse_wheel_invalid"), ..Default::default() });
    }
    if app.has_open_modal() {
        return Ok(UiEventOutcome { handled: false, action: String::from("wheel.dialog_open_ignored"), ..Default::default() });
    }
    if modifiers.ctrl || modifiers.meta {
        return Ok(handle_wheel_zoom(app, metrics, [x, y], delta_y));
    }
    if let Some(active_id) = app.document().active_sheet_id.clone() {
        let doc = app.document();
        if let Some(ds) = doc.data_sheet(&active_id).cloned() {
            app.grid.tool.scroll_for_sheet(&ds, -delta_x, -delta_y);
            app.sync_views();
            return Ok(UiEventOutcome { handled: true, action: String::from("grid.scroll"), ..Default::default() });
        }
        if doc.graph_sheet(&active_id).is_some() || doc.layout_sheet(&active_id).is_some() {
            return Ok(handle_inertial_pan(app, metrics, [delta_x, delta_y], 0.016, false));
        }
    }
    Ok(UiEventOutcome { handled: false, action: String::from("mouse_wheel_ignored"), ..Default::default() })
}

pub(super) fn execute_engine_value(app: &mut UiApp, command_id: &str, params: Value) -> Result<Value, UiError> {
    let outcome = app.execute_command(command_id, params)?;
    Ok(serde_json::to_value(outcome)?)
}

fn handle_wheel_zoom(app: &mut UiApp, metrics: ViewportMetrics, logical_pos: [f64; 2], delta_y: f64) -> UiEventOutcome {
    if !delta_y.is_finite() {
        return UiEventOutcome { handled: false, action: String::from("wheel_zoom_invalid"), ..Default::default() };
    }
    let scale_delta = (-delta_y * 0.002).exp().clamp_or_lo(0.5, 2.0);
    handle_pinch_zoom(app, metrics, logical_pos, scale_delta)
}

fn handle_pinch_zoom(app: &mut UiApp, metrics: ViewportMetrics, logical_pos: [f64; 2], scale_delta: f64) -> UiEventOutcome {
    if !scale_delta.is_finite() || scale_delta <= 0.0 {
        return UiEventOutcome { handled: false, action: String::from("pinch_zoom_invalid"), ..Default::default() };
    }
    let _ = metrics;
    let anchor_pt = [logical_pos[0], logical_pos[1]];

    crate::egui_shell::canvas_view::apply_focused_pinch_zoom(app, scale_delta, anchor_pt);
    let (zoom, pan_pt) = if app.split.enabled {
        let view = crate::egui_shell::canvas_view::focused_canvas_view(app, &app.egui_views);
        (view.manual_zoom, view.pan_pt.map(f64::from))
    } else {
        (app.canvas_dialogs.pan_zoom.zoom, app.canvas_dialogs.pan_zoom.pan_pt)
    };
    UiEventOutcome {
        handled: true,
        action: String::from("canvas.pinch_zoom"),
        command_result: Some(json!({ "zoom": zoom, "pan_pt": pan_pt })),
        ..Default::default()
    }
}

fn handle_inertial_pan(app: &mut UiApp, metrics: ViewportMetrics, delta: [f64; 2], dt_sec: f64, step_coast: bool) -> UiEventOutcome {
    let _ = metrics;
    if step_coast {
        let still_moving = crate::egui_shell::canvas_view::apply_focused_pan(app, |camera| camera.step_inertia(dt_sec));
        sync_canvas_camera_from_inertia(app);
        return UiEventOutcome {
            handled: true,
            action: String::from("canvas.inertial_coast"),
            command_result: Some(json!({ "moving": still_moving, "pan_pt": app.canvas_dialogs.pan_zoom.pan_pt })),
            ..Default::default()
        };
    }
    crate::egui_shell::canvas_view::apply_focused_pan(app, |camera| camera.apply_pan_delta(delta, dt_sec));
    sync_canvas_camera_from_inertia(app);
    UiEventOutcome {
        handled: true,
        action: String::from("canvas.pan_delta"),
        command_result: Some(json!({ "pan_pt": app.canvas_dialogs.pan_zoom.pan_pt, "vel_pt_per_sec": app.canvas_dialogs.pan_zoom.vel_pt_per_sec })),
        ..Default::default()
    }
}

fn sync_canvas_camera_from_inertia(app: &mut UiApp) {
    app.canvas_dialogs.canvas.zoom = app.canvas_dialogs.pan_zoom.zoom;
    app.canvas_dialogs.canvas.pan_pt = PointPt::new(app.canvas_dialogs.pan_zoom.pan_pt[0], app.canvas_dialogs.pan_zoom.pan_pt[1]);
}

impl UiApp {
    /// Advance active inertial pan coasting by `dt_sec` and synchronize canvas camera offsets.
    pub fn tick_inertial_pan(&mut self, dt_sec: f64) -> bool {
        let moving = crate::egui_shell::canvas_view::apply_focused_pan(self, |camera| camera.step_inertia(dt_sec));
        sync_canvas_camera_from_inertia(self);
        moving
    }
}

pub(crate) fn commit_inline_edit_if_active(app: &mut UiApp) -> Result<bool, UiError> {
    if !app.inline_editor.active {
        return Ok(false);
    }
    let _ = commit_inline_edit(app)?;
    Ok(true)
}

pub(super) fn commit_inline_edit(app: &mut UiApp) -> Result<UiEventOutcome, UiError> {
    let mut editor = std::mem::take(&mut app.inline_editor);
    let intent = editor.take_commit_intent(app);
    app.inline_editor = editor;
    let Some(intent) = intent else {
        return Ok(UiEventOutcome { handled: false, action: String::from("inline_edit_not_active"), ..Default::default() });
    };
    app.grid.tool.editing_buffer = None;
    let res = execute_engine_value(app, &intent.command_id, intent.params)?;
    app.shell.grid.refresh_selection_stats(app.session.document());
    Ok(UiEventOutcome {
        handled: true,
        action: String::from("inline_edit.committed"),
        command_id: Some(intent.command_id),
        command_result: Some(res),
    })
}

pub(super) fn cancel_inline_edit(app: &mut UiApp) -> UiEventOutcome {
    if !app.inline_editor.active {
        return UiEventOutcome { handled: false, action: String::from("inline_edit_not_active"), ..Default::default() };
    }
    app.inline_editor.cancel();
    app.grid.tool.editing_buffer = None;
    UiEventOutcome { handled: true, action: String::from("inline_edit.cancelled"), ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::{KeyModifiers, build_shortcut_candidates};

    #[test]
    fn build_shortcut_candidates_preserves_order_ctrl_to_cmd_fallback_and_combined_ctrl_cmd() {
        assert!(build_shortcut_candidates("", KeyModifiers::default()).is_empty());
        assert_eq!(build_shortcut_candidates("Escape", KeyModifiers::default()), vec!["Escape"]);
        assert_eq!(build_shortcut_candidates("s", KeyModifiers { meta: true, ..Default::default() }), vec!["Cmd+s"]);
        assert_eq!(build_shortcut_candidates("s", KeyModifiers { ctrl: true, ..Default::default() }), vec!["Ctrl+s", "Cmd+s"]);
        assert_eq!(
            build_shortcut_candidates("k", KeyModifiers { ctrl: true, alt: true, shift: true, meta: false }),
            vec!["Ctrl+Alt+Shift+k", "Cmd+Alt+Shift+k"]
        );
        assert_eq!(build_shortcut_candidates("k", KeyModifiers { ctrl: true, meta: true, alt: true, shift: true }), vec!["Cmd+Ctrl+Alt+Shift+k"]);
    }

    #[test]
    fn r20_22_shortcuts_and_non_macos_ctrl_y_redo_dispatch() -> Result<(), String> {
        use serde_json::json;

        let mut app = crate::UiApp::new();
        app.execute_command("sheet.createData", json!({ "sheet_id": "ds-1", "kind": "xy", "cols": 1, "rows": 2 })).map_err(|e| e.to_string())?;
        app.execute_command("sheet.select", json!({ "sheet_id": "ds-1" })).map_err(|e| e.to_string())?;

        // Cmd+, -> app.preferences; Cmd+B -> Navigator; Cmd+Shift+L -> Family Strip; Cmd+=/- -> Zoom; Cmd+Shift+T -> New Data Table.
        let m = crate::interaction::ViewportMetrics::default();
        let out_prefs = crate::interaction::dispatch_ui_event(
            &mut app,
            crate::interaction::UiInputEvent::KeyDown { key: String::from(","), modifiers: KeyModifiers { meta: true, ..Default::default() } },
            m,
        )?;
        assert_eq!(out_prefs.command_id.as_deref(), Some("app.preferences"));
        assert!(app.egui_views.app_modals.preferences_open);
        app.egui_views.app_modals.close_all();

        let nav0 = app.nav.navigator_open;
        let out_b = crate::interaction::dispatch_ui_event(
            &mut app,
            crate::interaction::UiInputEvent::KeyDown { key: String::from("b"), modifiers: KeyModifiers { meta: true, ..Default::default() } },
            m,
        )?;
        assert_eq!(out_b.command_id.as_deref(), Some("ui.navigator.toggle"));
        assert_ne!(app.nav.navigator_open, nav0);

        // I2.2: Cmd+B must NOT toggle Navigator while a text field has focus.
        let nav_before_focus = app.nav.navigator_open;
        app.focus_widget_id = Some(String::from("info.notes_editor"));
        let out_b_focused = crate::interaction::dispatch_ui_event(
            &mut app,
            crate::interaction::UiInputEvent::KeyDown { key: String::from("b"), modifiers: KeyModifiers { meta: true, ..Default::default() } },
            m,
        )?;
        assert_ne!(out_b_focused.command_id.as_deref(), Some("ui.navigator.toggle"));
        assert_eq!(app.nav.navigator_open, nav_before_focus);
        app.focus_widget_id = None;

        let fam0 = app.family_open;
        let out_l = crate::interaction::dispatch_ui_event(
            &mut app,
            crate::interaction::UiInputEvent::KeyDown {
                key: String::from("l"),
                modifiers: KeyModifiers { meta: true, shift: true, ..Default::default() },
            },
            m,
        )?;
        assert_eq!(out_l.command_id.as_deref(), Some("ui.family.toggle"));
        assert_ne!(app.family_open, fam0);

        let z0 = app.canvas_dialogs.canvas.zoom;
        let out_zin = crate::interaction::dispatch_ui_event(
            &mut app,
            crate::interaction::UiInputEvent::KeyDown { key: String::from("="), modifiers: KeyModifiers { meta: true, ..Default::default() } },
            m,
        )?;
        assert_eq!(out_zin.command_id.as_deref(), Some("ui.zoom.in"));
        assert!(app.canvas_dialogs.canvas.zoom > z0);
        let out_zout = crate::interaction::dispatch_ui_event(
            &mut app,
            crate::interaction::UiInputEvent::KeyDown { key: String::from("-"), modifiers: KeyModifiers { meta: true, ..Default::default() } },
            m,
        )?;
        assert_eq!(out_zout.command_id.as_deref(), Some("ui.zoom.out"));
        assert!((app.canvas_dialogs.canvas.zoom - z0).abs() < 1e-6);

        let ctrl = KeyModifiers { ctrl: true, ..Default::default() };
        assert!(super::secondary_ctrl_y_redo_allowed_for_os(false, &app, false, ctrl, "y"));
        assert!(!super::secondary_ctrl_y_redo_allowed_for_os(true, &app, false, ctrl, "y"));
        Ok(())
    }
}
