#![forbid(unsafe_code)]

//! UI-thread live-control request polling, deferred settled-frame actions, screenshots, and gestures.

use std::sync::atomic::Ordering;

use curvebook_math::SafeClamp;
use curvebook_render::RenderTargetSpec;
use curvebook_ui_egui::egui_shell::{GeometryStamp, UiIntentOutcome, control_bridge};
use curvebook_ui_egui::{
    ControlAuth, ControlPostRequestContext, ControlRequest, MAX_CONTROL_LINE_BYTES, ScreenshotRegionTarget, parse_control_request,
};
use eframe::egui;

use super::{LiveControlPostHook, LiveControlRequest};
use crate::desktop_host::{ControlFrameKind, LiveControlFrameOutput, classify_control_frame};
use crate::gui_window::CurveBookNativeApp;

pub(crate) struct DeferredLiveRequest {
    req: LiveControlRequest,
    scroll_attempted: bool,
}

pub(crate) enum PendingLiveUiActionKind {
    PointerGesture {
        action: String,
        widget_id: Option<String>,
        pos: egui::Pos2,
        power_hover_meta: Option<(f64, Option<f64>, Option<f64>)>,
        is_right_click_coords: bool,
    },
    TypeText {
        text: String,
        widget_id: Option<String>,
        submit: bool,
    },
    PressKey {
        key_raw: String,
    },
    SwitchTab {
        response_payload: serde_json::Value,
    },
}

pub(crate) struct PendingLiveUiAction {
    req: LiveControlRequest,
    request_id: serde_json::Value,
    method: String,
    kind: PendingLiveUiActionKind,
    scroll_settle_budget: u8,
    prev_undo_depth: usize,
    prev_redo_depth: usize,
    prev_dirty: bool,
    prev_mutation_seq: u64,
}

enum LiveActionDispatch {
    ImmediateReply,
    EguiQueued,
    YieldFrame,
    NeedsScrollRetry(DeferredLiveRequest),
}

fn parse_control_request_from_bytes(raw_bytes: &[u8]) -> Option<ControlRequest> {
    let text = std::str::from_utf8(raw_bytes).ok()?;
    parse_control_request(text.trim()).ok()
}

fn is_request_authorized(req: &LiveControlRequest) -> bool {
    if req.conn_authenticated {
        return true;
    }
    let Ok(text) = std::str::from_utf8(&req.raw_bytes) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<serde_json::Value>(text.trim()) else {
        return false;
    };
    let Some(token) = val.get("token").and_then(serde_json::Value::as_str) else {
        return false;
    };
    req.auth.verify(token)
}

fn should_defer_to_settled_frame(req: &LiveControlRequest) -> bool {
    if !is_request_authorized(req) || classify_control_frame(&req.raw_bytes) != ControlFrameKind::Command {
        return false;
    }
    let Some(parsed) = parse_control_request_from_bytes(&req.raw_bytes) else {
        return false;
    };
    matches!(parsed.method.as_str(), "ui.inspect" | "ui.screenshot" | "ui.pointer_gesture" | "ui.type_text" | "ui.press_key" | "ui.switch_tab")
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn finalize_live_screenshot_payload_with_limit(
    request_id: &serde_json::Value,
    region_raw: &str,
    width_px: u32,
    height_px: u32,
    dpi: u16,
    png: &[u8],
    validated_path: Option<&str>,
    max_line_bytes: usize,
) -> Result<serde_json::Value, curvebook_engine::EngineError> {
    control_bridge::finalize_screenshot_payload_with_contract(
        region_raw,
        width_px,
        height_px,
        dpi,
        png,
        validated_path,
        max_line_bytes,
        control_bridge::ScreenshotWireContract::LiveReplyEnvelope { request_id },
        |_, _| Ok(()),
    )
}

fn ensure_params_object(params: &mut serde_json::Value) -> Option<&mut serde_json::Map<String, serde_json::Value>> {
    if params.is_null() {
        *params = serde_json::Value::Object(serde_json::Map::new());
    }
    params.as_object_mut()
}

impl CurveBookNativeApp {
    /// Drain and process all currently queued live-control requests without blocking rendering.
    pub fn poll_live_control(&mut self, ctx: &egui::Context) -> usize {
        let mut pending = Vec::new();
        if let Some(ref ctrl) = self.live_control {
            let _ = ctrl.egui_ctx_cell.set(ctx.clone());
            while let Ok(req) = ctrl.request_rx.try_recv() {
                if req.evicted.as_deref().is_some_and(|flag| flag.load(Ordering::Acquire)) {
                    continue;
                }
                pending.push(req);
            }
        }
        if pending.is_empty() {
            return 0;
        }
        let count = pending.len();
        let mut defer_subsequent_commands =
            !self.deferred_live_requests.is_empty() || !self.pending_synthetic_egui_batches.is_empty() || self.pending_live_action.is_some();
        let mut immediate = Vec::new();
        for req in pending {
            if should_defer_to_settled_frame(&req)
                || (defer_subsequent_commands && is_request_authorized(&req) && classify_control_frame(&req.raw_bytes) == ControlFrameKind::Command)
            {
                self.deferred_live_requests.push(DeferredLiveRequest { req, scroll_attempted: false });
                defer_subsequent_commands = true;
            } else {
                immediate.push(req);
            }
        }
        let quit_requested = self.dispatch_pending_live_requests(immediate);
        if quit_requested {
            self.finish_live_quit(ctx);
        } else if !self.deferred_live_requests.is_empty() || !self.pending_synthetic_egui_batches.is_empty() || self.pending_live_action.is_some() {
            ctx.request_repaint();
        }
        count
    }

    fn finish_live_quit(&mut self, ctx: &egui::Context) {
        self.fail_deferred_live_requests("desktop window is closing");
        self.close_confirmed = true;
        self.close_dialog_open = false;
        if let Some(ref ctrl) = self.live_control {
            ctrl.shutdown.store(true, Ordering::Release);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    fn dispatch_pending_live_requests(&mut self, pending: Vec<LiveControlRequest>) -> bool {
        let mut quit_requested = false;
        let mut post_hook = self.live_control.as_mut().and_then(|ctrl| ctrl.post_hook.take());
        for req in pending {
            if quit_requested {
                let _ = req.reply_tx.send(Err(String::from("desktop window is closing")));
                continue;
            }
            if self.close_dialog_open
                && is_request_authorized(&req)
                && let Some(parsed) = parse_control_request_from_bytes(&req.raw_bytes)
                && parsed.method == "ui.invoke_menu"
            {
                let _ = Self::send_live_engine_error(
                    req,
                    parsed.id,
                    curvebook_doc::ErrorCode::Conflict,
                    "cannot invoke menu command while unsaved changes dialog is open",
                );
                continue;
            }
            let res = self.dispatch_single_live_request(&req.raw_bytes, &req.auth, req.conn_authenticated, &mut post_hook);
            if res.as_ref().is_ok_and(|out| out.quit) {
                quit_requested = true;
            }
            let _ = req.reply_tx.send(res);
        }
        if let Some(ref mut ctrl) = self.live_control {
            ctrl.post_hook = post_hook;
        }
        quit_requested
    }

    fn dispatch_single_live_request(
        &mut self,
        raw_bytes: &[u8],
        auth: &ControlAuth,
        conn_authenticated: bool,
        post_hook: &mut Option<LiveControlPostHook>,
    ) -> Result<LiveControlFrameOutput, String> {
        let win_id = self.active_window_id();
        Ok(self.runtime.window_mut(win_id)?.dispatch_live_control_frame_with_hook(raw_bytes, auth, conn_authenticated, |app, hook_ctx| {
            if let Some(ref mut hook) = *post_hook {
                hook(app, hook_ctx)?;
            }
            Ok(())
        })?)
    }

    /// Pop the next queued synthetic `egui` event batch into `raw_input` for headless or live frame stepping.
    pub fn drain_synthetic_events_into(&mut self, raw_input: &mut egui::RawInput) {
        if let Some(batch) = self.pending_synthetic_egui_batches.pop_front() {
            raw_input.events.extend(batch);
        }
    }

    fn send_live_control_reply(req: LiveControlRequest, id: serde_json::Value, result: Result<serde_json::Value, curvebook_engine::EngineError>) {
        // Promote socket framing cap from 64 KiB to 16 MiB when a deferred GUI command authenticates
        // via per-request `"token"` (`AUD-13-21`).
        let auth_succeeded = (!req.conn_authenticated && is_request_authorized(&req)).then_some(true);
        let reply = curvebook_ui_egui::encode_egui_control_response(id, result);
        let bytes = serde_json::to_vec(&reply).map(|mut b| {
            b.push(b'\n');
            LiveControlFrameOutput { response_bytes: b, quit: false, close_connection: false, auth_succeeded }
        });
        let _ = req.reply_tx.send(bytes.map_err(|e| e.to_string()));
    }

    fn send_live_engine_error(
        req: LiveControlRequest,
        id: serde_json::Value,
        code: curvebook_doc::ErrorCode,
        msg: impl Into<String>,
    ) -> LiveActionDispatch {
        Self::send_live_control_reply(req, id, Err(curvebook_engine::EngineError::with_code(code, msg)));
        LiveActionDispatch::ImmediateReply
    }

    fn send_live_engine_err_val(req: LiveControlRequest, id: serde_json::Value, err: curvebook_engine::EngineError) -> LiveActionDispatch {
        Self::send_live_control_reply(req, id, Err(err));
        LiveActionDispatch::ImmediateReply
    }

    fn capture_mutation_baseline(&self) -> (usize, usize, bool, u64) {
        let win_id = self.active_window_id();
        self.runtime.window(win_id).ok().map_or((0, 0, false, 0), |w| {
            (w.app().session().undo_depth(), w.app().session().redo_depth(), w.app().session().is_dirty(), w.app().mutation_seq())
        })
    }

    fn invoke_live_post_hook(
        &self,
        post_hook: &mut Option<LiveControlPostHook>,
        method: &str,
        baseline: (usize, usize, bool, u64),
        request_ok: bool,
    ) {
        let Some(ref mut hook) = *post_hook else {
            return;
        };
        let win_id = self.active_window_id();
        let Ok(win) = self.runtime.window(win_id) else {
            return;
        };
        let (prev_undo_depth, prev_redo_depth, prev_dirty, prev_mutation_seq) = baseline;
        let mutated = win.app().mutation_seq() != prev_mutation_seq
            || win.app().session().undo_depth() != prev_undo_depth
            || win.app().session().redo_depth() != prev_redo_depth
            || (!prev_dirty && win.app().session().is_dirty());
        let steps = if mutated {
            vec![curvebook_ui_egui::ControlRecordedStep { command_id: method.to_owned(), params: serde_json::Value::Null, mutated: true }]
        } else {
            Vec::new()
        };
        let hook_ctx = ControlPostRequestContext {
            method,
            steps: &steps,
            prev_undo_depth,
            prev_redo_depth,
            prev_dirty,
            prev_mutation_seq,
            rolled_back: false,
            request_ok,
        };
        let _ = hook(win.app(), &hook_ctx);
    }

    fn begin_pending_live_action(
        &mut self,
        req: LiveControlRequest,
        request_id: serde_json::Value,
        method: &str,
        kind: PendingLiveUiActionKind,
        batches: Vec<Vec<egui::Event>>,
    ) -> LiveActionDispatch {
        let baseline = self.capture_mutation_baseline();
        self.pending_live_outcomes.clear();
        self.pending_live_error = None;
        self.pending_live_ever_wanted_kb = false;
        self.pending_synthetic_egui_batches.extend(batches);
        // Append one empty settle pass so post-event layout & `PendingUiIntents` commit before reply/inspect.
        self.pending_synthetic_egui_batches.push_back(Vec::new());
        let scroll_settle_budget = match &kind {
            PendingLiveUiActionKind::PointerGesture { action, .. } if action == "scroll" || action == "wheel" => 96,
            _ => 0,
        };
        self.pending_live_action = Some(PendingLiveUiAction {
            req,
            request_id,
            method: method.to_owned(),
            kind,
            scroll_settle_budget,
            prev_undo_depth: baseline.0,
            prev_redo_depth: baseline.1,
            prev_dirty: baseline.2,
            prev_mutation_seq: baseline.3,
        });
        LiveActionDispatch::EguiQueued
    }

    pub(crate) fn complete_pending_live_action(&mut self, ctx: &egui::Context, post_hook: &mut Option<LiveControlPostHook>) -> bool {
        let Some(pending) = self.pending_live_action.take() else {
            return false;
        };
        let outcomes = std::mem::take(&mut self.pending_live_outcomes);
        let pending_err = self.pending_live_error.take();
        let ever_wanted_kb = std::mem::take(&mut self.pending_live_ever_wanted_kb);
        let baseline = (pending.prev_undo_depth, pending.prev_redo_depth, pending.prev_dirty, pending.prev_mutation_seq);

        let win_id = self.active_window_id();
        if let Ok(win) = self.runtime.window_mut(win_id) {
            control_bridge::clear_stale_non_grid_textbox_focus(
                win.app_mut(),
                &self.inspect_meta,
                ever_wanted_kb || self.last_egui_wants_kb,
                ctx.egui_wants_keyboard_input(),
            );
            win.app_mut().sync_views();
        }

        if let Some(err) = pending_err {
            Self::send_live_control_reply(pending.req, pending.request_id, Err(err));
            self.invoke_live_post_hook(post_hook, &pending.method, baseline, false);
            return true;
        }

        let result_val = match pending.kind {
            PendingLiveUiActionKind::PointerGesture { action, widget_id, pos, power_hover_meta, is_right_click_coords } => {
                if is_right_click_coords
                    && !outcomes.iter().any(|o| !matches!(o, UiIntentOutcome::ShellUpdated))
                    && let Ok(win) = self.runtime.window_mut(win_id)
                {
                    control_bridge::clear_right_click_miss_context_menu(win.app_mut());
                }
                let mut payload = control_bridge::format_pointer_gesture_result(&action, widget_id.as_deref(), pos, &outcomes);
                if let Some(obj) = payload.as_object_mut() {
                    obj.insert(String::from("egui_dispatched"), serde_json::json!(true));
                    if let Some((frac, hn, hp)) = power_hover_meta {
                        obj.insert(String::from("hover_fraction_x"), serde_json::json!(frac));
                        obj.insert(String::from("hover_n"), serde_json::json!(hn));
                        obj.insert(String::from("hover_power"), serde_json::json!(hp));
                    }
                }
                payload
            }
            PendingLiveUiActionKind::TypeText { text, widget_id, submit } => {
                let Ok(win) = self.runtime.window(win_id) else {
                    Self::send_live_control_reply(
                        pending.req,
                        pending.request_id,
                        Err(curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::InternalError, "missing active window")),
                    );
                    return true;
                };
                control_bridge::format_type_text_result(win.app(), &text, widget_id.as_deref(), submit, &outcomes)
            }
            PendingLiveUiActionKind::PressKey { key_raw } => control_bridge::format_press_key_result(&key_raw, &outcomes),
            PendingLiveUiActionKind::SwitchTab { response_payload } => response_payload,
        };

        Self::send_live_control_reply(pending.req, pending.request_id, Ok(result_val));
        self.invoke_live_post_hook(post_hook, &pending.method, baseline, true);
        true
    }

    pub(crate) fn flush_deferred_live_requests(&mut self, ctx: &egui::Context, scroll_active_this_frame: bool) {
        if ctx.will_discard() {
            return;
        }
        let Some(stamp) = self.last_geometry_stamp.filter(|s| s.settled) else {
            return;
        };
        if !self.pending_synthetic_egui_batches.is_empty() {
            ctx.request_repaint();
            return;
        }
        if let Some(ref mut pending) = self.pending_live_action
            && pending.scroll_settle_budget > 0
            && scroll_active_this_frame
        {
            pending.scroll_settle_budget = pending.scroll_settle_budget.saturating_sub(1);
            ctx.request_repaint();
            return;
        }

        let mut post_hook = self.live_control.as_mut().and_then(|ctrl| ctrl.post_hook.take());
        let completed_pending = self.complete_pending_live_action(ctx, &mut post_hook);
        if completed_pending {
            ctx.request_repaint();
        }

        if self.deferred_live_requests.is_empty() {
            if let Some(ref mut ctrl) = self.live_control {
                ctrl.post_hook = post_hook;
            }
            return;
        }

        let queued = std::mem::take(&mut self.deferred_live_requests);
        let mut iter = queued.into_iter();
        let mut quit_requested = false;
        let mut needs_repaint = false;
        while let Some(deferred) = iter.next() {
            if deferred.req.evicted.as_deref().is_some_and(|flag| flag.load(Ordering::Acquire)) {
                continue;
            }
            if quit_requested {
                let _ = deferred.req.reply_tx.send(Err(String::from("desktop window is closing")));
                continue;
            }
            if !is_request_authorized(&deferred.req) {
                let res =
                    self.dispatch_single_live_request(&deferred.req.raw_bytes, &deferred.req.auth, deferred.req.conn_authenticated, &mut post_hook);
                let _ = deferred.req.reply_tx.send(res);
                continue;
            }
            let Some(parsed) = parse_control_request_from_bytes(&deferred.req.raw_bytes) else {
                let res =
                    self.dispatch_single_live_request(&deferred.req.raw_bytes, &deferred.req.auth, deferred.req.conn_authenticated, &mut post_hook);
                if res.as_ref().is_ok_and(|out| out.quit) {
                    quit_requested = true;
                }
                let _ = deferred.req.reply_tx.send(res);
                needs_repaint = true;
                continue;
            };

            if self.close_dialog_open && parsed.method == "ui.invoke_menu" {
                let _ = Self::send_live_engine_error(
                    deferred.req,
                    parsed.id,
                    curvebook_doc::ErrorCode::Conflict,
                    "cannot invoke menu command while unsaved changes dialog is open",
                );
                continue;
            }

            let dispatch = match parsed.method.as_str() {
                "ui.inspect" => {
                    let res = self.handle_live_ui_inspect(ctx, stamp, &parsed.params);
                    Self::send_live_control_reply(deferred.req, parsed.id, res);
                    LiveActionDispatch::ImmediateReply
                }
                "ui.screenshot" => {
                    let settled_bytes = self.prepare_settled_live_request_bytes(&deferred.req.raw_bytes, stamp);
                    let settled_params = parse_control_request_from_bytes(&settled_bytes).map_or(parsed.params, |req| req.params);
                    let res = self.handle_live_ui_screenshot(&parsed.id, stamp, &settled_params);
                    Self::send_live_control_reply(deferred.req, parsed.id, res);
                    LiveActionDispatch::ImmediateReply
                }
                "ui.pointer_gesture" => self.try_enqueue_live_pointer_gesture(ctx, deferred, parsed, &mut post_hook),
                "ui.type_text" => self.try_enqueue_live_type_text(ctx, deferred, parsed),
                "ui.press_key" => self.try_enqueue_live_press_key(ctx, deferred.req, parsed),
                "ui.switch_tab" => self.try_dispatch_live_switch_tab(deferred, parsed, &mut post_hook),
                _ => {
                    let res = self.dispatch_single_live_request(
                        &deferred.req.raw_bytes,
                        &deferred.req.auth,
                        deferred.req.conn_authenticated,
                        &mut post_hook,
                    );
                    if res.as_ref().is_ok_and(|out| out.quit) {
                        quit_requested = true;
                    }
                    let _ = deferred.req.reply_tx.send(res);
                    needs_repaint = true;
                    if !iter.as_slice().is_empty() { LiveActionDispatch::YieldFrame } else { LiveActionDispatch::ImmediateReply }
                }
            };

            match dispatch {
                LiveActionDispatch::ImmediateReply => {}
                LiveActionDispatch::EguiQueued | LiveActionDispatch::YieldFrame => {
                    self.deferred_live_requests.extend(iter);
                    ctx.request_repaint();
                    break;
                }
                LiveActionDispatch::NeedsScrollRetry(retry_req) => {
                    self.deferred_live_requests.push(retry_req);
                    self.deferred_live_requests.extend(iter);
                    ctx.request_repaint();
                    break;
                }
            }
        }
        if needs_repaint {
            ctx.request_repaint();
        }
        if let Some(ref mut ctrl) = self.live_control {
            ctrl.post_hook = post_hook;
        }
        if quit_requested {
            self.finish_live_quit(ctx);
        }
    }

    fn handle_live_ui_screenshot(
        &mut self,
        request_id: &serde_json::Value,
        stamp: GeometryStamp,
        params: &serde_json::Value,
    ) -> Result<serde_json::Value, curvebook_engine::EngineError> {
        use curvebook_doc::ErrorCode;
        use curvebook_engine::EngineError;

        let empty_map = serde_json::Map::new();
        let obj = match params {
            serde_json::Value::Null => &empty_map,
            serde_json::Value::Object(map) => map,
            _ => return Err(EngineError::with_code(ErrorCode::BadInput, "`ui.screenshot` params must be a JSON object")),
        };

        let region_raw = match obj.get("region").or_else(|| obj.get("target")) {
            None | Some(serde_json::Value::Null) => "full_window",
            Some(v) => v
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "`region`/`target` must be a non-empty string"))?,
        };
        let region = match region_raw.to_ascii_lowercase().as_str() {
            "full_window" | "full" | "window" | "workspace" | "viewport" => ScreenshotRegionTarget::FullWindow,
            "canvas" => ScreenshotRegionTarget::Canvas,
            "dialog" => ScreenshotRegionTarget::Dialog,
            other => {
                return Err(EngineError::with_code(ErrorCode::BadInput, format!("unsupported screenshot region `{other}`")));
            }
        };

        let parse_dim = |key: &str, default_val: u32| -> Result<u32, EngineError> {
            match obj.get(key) {
                None | Some(serde_json::Value::Null) => Ok(default_val),
                Some(v) => {
                    let n = v
                        .as_u64()
                        .and_then(|u| u32::try_from(u).ok())
                        .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, format!("`{key}` must be a positive integer")))?;
                    if !(64..=4096).contains(&n) {
                        return Err(EngineError::with_code(ErrorCode::BadInput, format!("`{key}` must be in 64..=4096 (got {n})")));
                    }
                    Ok(n)
                }
            }
        };
        let width_px = parse_dim("width_px", stamp.physical_width_px.clamp_or_lo(64, 4096))?;
        let height_px = parse_dim("height_px", stamp.physical_height_px.clamp_or_lo(64, 4096))?;
        let dpi = if let Some(v) = obj.get("dpi").filter(|v| !v.is_null()) {
            let n = v
                .as_u64()
                .and_then(|u| u16::try_from(u).ok())
                .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "`dpi` must be an integer in 72..=600"))?;
            if !(72..=600).contains(&n) {
                return Err(EngineError::with_code(ErrorCode::BadInput, format!("`dpi` must be in 72..=600 (got {n})")));
            }
            n
        } else if let Some(v) = obj.get("scale_factor").filter(|v| !v.is_null()) {
            let sf = v
                .as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "`scale_factor` must be a finite number"))?;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let computed = (96.0 * sf.clamp_or_lo(0.5, 6.0)).round().clamp_or_lo(72.0, 600.0) as u16;
            computed
        } else {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let computed = (96.0 * f64::from(stamp.scale_factor()).clamp_or_lo(0.5, 6.0)).round().clamp_or_lo(72.0, 600.0) as u16;
            computed
        };

        let raw_dest_path = match obj.get("path") {
            None | Some(serde_json::Value::Null) => None,
            Some(v) => {
                let s = v
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "`path` must be a non-empty string"))?;
                if s.contains('\0') {
                    return Err(EngineError::with_code(ErrorCode::BadInput, "`path` must not contain NUL bytes"));
                }
                Some(s.to_owned())
            }
        };

        let win_id = self.active_window_id();
        let win = self.runtime.window_mut(win_id).map_err(|e| EngineError::with_code(ErrorCode::InternalError, e))?;

        let validated_path = if let Some(raw) = raw_dest_path.as_deref() {
            let validated = win.app().session().validate_host_write_path(raw)?;
            if let Ok(meta) = std::fs::symlink_metadata(&validated)
                && (meta.file_type().is_symlink() || meta.is_dir())
            {
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    format!("refusing to write screenshot to symlink or directory `{validated}`"),
                ));
            }
            Some(validated)
        } else {
            None
        };

        let (png, actual_w, actual_h) =
            win.app_mut().render_egui_shell_screenshot_png(RenderTargetSpec { width_px, height_px, dpi }, region).map_err(|err| {
                let msg = err.to_string();
                if msg.contains("no modal dialog") || msg.contains("unavailable") {
                    EngineError::with_code(ErrorCode::Conflict, msg)
                } else {
                    EngineError::with_code(ErrorCode::BadInput, msg)
                }
            })?;

        let final_payload = finalize_live_screenshot_payload_with_limit(
            request_id,
            region_raw,
            actual_w,
            actual_h,
            dpi,
            &png,
            validated_path.as_deref(),
            MAX_CONTROL_LINE_BYTES,
        )?;

        if let Some(ref dest) = validated_path {
            win.app().session().write_host_file_atomic(dest, &png)?;
        }

        Ok(final_payload)
    }

    fn handle_live_ui_inspect(
        &self,
        ctx: &egui::Context,
        stamp: GeometryStamp,
        params: &serde_json::Value,
    ) -> Result<serde_json::Value, curvebook_engine::EngineError> {
        let mut parsed_params = control_bridge::parse_inspect_params(params)?;
        if params.get("metrics").is_none() && params.get("viewport").is_none() {
            let scale = f64::from(stamp.scale_factor());
            let logical_w = (f64::from(stamp.physical_width_px) / scale).max(160.0);
            let logical_h = (f64::from(stamp.physical_height_px) / scale).max(120.0);
            parsed_params.metrics = curvebook_ui_egui::interaction::ViewportMetrics::new(logical_w, logical_h, scale);
        }
        let win = self
            .runtime
            .window(self.active_window_id())
            .map_err(|e| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::InternalError, e))?;
        let focused_egui_id = ctx.memory(|m| m.focused());
        let snap = control_bridge::build_live_ui_tree_snapshot(control_bridge::LiveInspectSnapshotInput {
            app: win.app(),
            views: &win.app().egui_views,
            meta: &self.inspect_meta,
            focused_egui_id,
            host_close_dialog_open: self.close_dialog_open,
            scope: parsed_params.scope,
            include_bounds: parsed_params.include_bounds,
            metrics: parsed_params.metrics,
        });
        serde_json::to_value(snap).map_err(|e| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::InternalError, e.to_string()))
    }

    fn try_enqueue_live_pointer_gesture(
        &mut self,
        _ctx: &egui::Context,
        mut deferred: DeferredLiveRequest,
        parsed: ControlRequest,
        post_hook: &mut Option<LiveControlPostHook>,
    ) -> LiveActionDispatch {
        let params = &parsed.params;
        let target = match control_bridge::parse_pointer_gesture_params(params, if params.get("delta_x").is_none() { -120.0 } else { 0.0 }) {
            Ok(p) => p,
            Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
        };

        let win_id = self.active_window_id();
        let is_human_path_only = self.runtime.window(win_id).is_ok_and(|w| w.app().is_human_path_only());
        if is_human_path_only && (target.widget_id.is_some() || target.to_widget_id.is_some()) {
            return Self::send_live_engine_err_val(
                deferred.req,
                parsed.id,
                curvebook_engine::EngineError::with_code(
                    curvebook_doc::ErrorCode::Conflict,
                    "direct `ui.pointer_gesture(widget_id)` is blocked in human-path-only mode",
                )
                .with_details(serde_json::json!({ "code": "human_path_only_policy" })),
            );
        }

        if let Some(wid) = target.widget_id
            && target.explicit_xy.is_none()
            && !wid.starts_with("formula_bar.open_col.")
            && !wid.starts_with("canvas.point.")
            && control_bridge::resolve_widget_rect_in_meta(&self.inspect_meta, wid).is_none()
            && !deferred.scroll_attempted
            && let Ok(win) = self.runtime.window_mut(win_id)
            && control_bridge::ensure_widget_scrolled_into_view_state(win.app_mut(), target.metrics, wid)
        {
            deferred.scroll_attempted = true;
            return LiveActionDispatch::NeedsScrollRetry(deferred);
        }

        if let Some(wid) = target.widget_id
            && let Some(col_str) = wid.strip_prefix("formula_bar.open_col.")
            && let Ok(col) = col_str.parse::<usize>()
        {
            return self.try_open_live_formula_bar(deferred.req, parsed.id, wid, col, &target, post_hook);
        }

        let mut power_hover_meta: Option<(f64, Option<f64>, Option<f64>)> = None;
        let pos = if target.widget_id == Some("power.curve_hover") {
            let Ok(win) = self.runtime.window_mut(win_id) else {
                return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::InternalError, "missing active window");
            };
            match control_bridge::resolve_power_curve_hover_target(win.app_mut(), &self.inspect_meta, params) {
                Ok(hover) => {
                    power_hover_meta = Some((hover.fraction_x, hover.hovered_pair.map(|(n, _)| n), hover.hovered_pair.map(|(_, p)| p)));
                    hover.pos
                }
                Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
            }
        } else if let Some((x, y)) = target.explicit_xy {
            #[allow(clippy::cast_possible_truncation)]
            egui::pos2(x as f32, y as f32)
        } else if let Some(wid) = target.widget_id {
            let Ok(win) = self.runtime.window(win_id) else {
                return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::InternalError, "missing active window");
            };
            match control_bridge::resolve_widget_center_in_meta(win.app(), &self.inspect_meta, target.metrics, wid) {
                Ok((center, enabled, reason)) => {
                    if !enabled && !matches!(target.kind.as_str(), "hover" | "move") {
                        let msg = reason.unwrap_or_else(|| format!("widget `{wid}` is disabled"));
                        return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::Conflict, msg);
                    }
                    center
                }
                Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
            }
        } else {
            return Self::send_live_engine_error(
                deferred.req,
                parsed.id,
                curvebook_doc::ErrorCode::BadInput,
                "ui.pointer_gesture requires either `widget_id` or finite `x`/`y` coordinates",
            );
        };

        if !pos.x.is_finite() || !pos.y.is_finite() {
            return Self::send_live_engine_error(
                deferred.req,
                parsed.id,
                curvebook_doc::ErrorCode::BadInput,
                "resolved pointer coordinates must be finite",
            );
        }

        let end_pos = if target.kind == "drag" {
            if let Some((tx, ty)) = target.to_xy {
                #[allow(clippy::cast_possible_truncation)]
                Some(egui::pos2(tx as f32, ty as f32))
            } else if let Some(to_wid) = target.to_widget_id {
                let Ok(win) = self.runtime.window(win_id) else {
                    return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::InternalError, "missing active window");
                };
                match control_bridge::resolve_widget_center_in_meta(win.app(), &self.inspect_meta, target.metrics, to_wid) {
                    Ok((center, _, _)) => Some(center),
                    Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
                }
            } else {
                None
            }
        } else {
            None
        };

        if let Ok(win) = self.runtime.window_mut(win_id) {
            let tracked = end_pos.unwrap_or(pos);
            win.app_mut().interaction.last_logical_pos = Some([f64::from(tracked.x), f64::from(tracked.y)]);
        }

        let batches = control_bridge::build_pointer_gesture_batches(&target, pos, end_pos);
        let is_right_click_coords = target.kind == "right_click" && target.widget_id.is_none();
        let widget_id = target.widget_id.map(str::to_owned);
        let action = target.kind;
        self.begin_pending_live_action(
            deferred.req,
            parsed.id,
            &parsed.method,
            PendingLiveUiActionKind::PointerGesture { action, widget_id, pos, power_hover_meta, is_right_click_coords },
            batches,
        )
    }

    fn is_live_modal_backdrop_active(&self, win_id: crate::desktop_host::DesktopWindowId) -> bool {
        self.close_dialog_open
            || self.runtime.window(win_id).ok().is_some_and(|w| {
                control_bridge::HybridCoexistenceArbiter::evaluate_with_views(w.app(), &w.app().egui_views, self.close_dialog_open)
                    .modal_backdrop_active
            })
    }

    fn try_open_live_formula_bar(
        &mut self,
        req: LiveControlRequest,
        request_id: serde_json::Value,
        wid: &str,
        col: usize,
        target: &control_bridge::ParsedPointerGestureParams<'_>,
        post_hook: &mut Option<LiveControlPostHook>,
    ) -> LiveActionDispatch {
        let win_id = self.active_window_id();
        if self.is_live_modal_backdrop_active(win_id) {
            return Self::send_live_engine_error(
                req,
                request_id,
                curvebook_doc::ErrorCode::Conflict,
                format!("cannot interact with `{wid}` while a modal dialog is open"),
            );
        }
        let baseline = self.capture_mutation_baseline();
        let badge_wid = format!("mv_formula.role_badge.{col}");
        if let Some(entry) = control_bridge::resolve_widget_rect_in_meta(&self.inspect_meta, &badge_wid)
            && !entry.enabled
        {
            let msg = entry.disabled_reason.clone().unwrap_or_else(|| format!("widget `{wid}` is disabled"));
            return Self::send_live_engine_error(req, request_id, curvebook_doc::ErrorCode::Conflict, msg);
        }
        let Ok(win) = self.runtime.window_mut(win_id) else {
            return Self::send_live_engine_error(req, request_id, curvebook_doc::ErrorCode::InternalError, "missing active window");
        };
        let active = match win.run_direct_live_ui_action(|app| {
            if !app.grid.formula_bar.active {
                curvebook_ui_egui::dispatch_ui_command(app, "ui.table.openFormulaBar", &serde_json::json!({ "col": col }))
                    .map_err(|err| curvebook_engine::EngineError::with_code(curvebook_doc::ErrorCode::Conflict, err))?;
            }
            Ok(app.grid.formula_bar.active)
        }) {
            Ok(active) => active,
            Err(err) => {
                self.invoke_live_post_hook(post_hook, "ui.pointer_gesture", baseline, false);
                return Self::send_live_engine_err_val(req, request_id, err);
            }
        };
        Self::send_live_control_reply(
            req,
            request_id,
            Ok(serde_json::json!({
                "handled": true,
                "kind": target.kind,
                "action": target.kind,
                "widget_id": wid,
                "formula_bar_active": active,
                "egui_dispatched": true,
            })),
        );
        self.invoke_live_post_hook(post_hook, "ui.pointer_gesture", baseline, true);
        LiveActionDispatch::YieldFrame
    }

    fn try_enqueue_live_type_text(&mut self, ctx: &egui::Context, mut deferred: DeferredLiveRequest, parsed: ControlRequest) -> LiveActionDispatch {
        let type_params = match control_bridge::parse_type_text_params(&parsed.params) {
            Ok(p) => p,
            Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
        };
        let text = type_params.text.to_owned();
        let clear_param = type_params.clear_param;
        let submit = type_params.submit;
        let widget_id = type_params.widget_id.map(str::to_owned);
        let metrics = type_params.metrics;

        let win_id = self.active_window_id();
        let egui_wants_kb = ctx.egui_wants_keyboard_input();
        let focused_egui_id = ctx.memory(|m| m.focused());
        let live_focus_wid: Option<String> = focused_egui_id
            .and_then(|eid| self.inspect_meta.find_by_egui_id(eid))
            .map(|e| e.widget_id.clone())
            .or_else(|| self.runtime.window(win_id).ok().and_then(|w| w.app().focus_widget_id.clone()));

        let is_human_path_only = self.runtime.window(win_id).is_ok_and(|w| w.app().is_human_path_only());
        if is_human_path_only
            && let Some(ref wid) = widget_id
            && live_focus_wid.as_deref() != Some(wid.as_str())
        {
            return Self::send_live_engine_err_val(
                deferred.req,
                parsed.id,
                curvebook_engine::EngineError::with_code(
                    curvebook_doc::ErrorCode::Conflict,
                    format!("focus-jumping `ui.type_text(widget_id = {wid})` is blocked in human-path-only mode"),
                )
                .with_details(serde_json::json!({ "code": "human_path_only_policy" })),
            );
        }

        if let Some(ref wid) = widget_id
            && !is_human_path_only
            && control_bridge::resolve_widget_rect_in_meta(&self.inspect_meta, wid).is_none()
            && !deferred.scroll_attempted
            && let Ok(win) = self.runtime.window_mut(win_id)
            && control_bridge::ensure_widget_scrolled_into_view_state(win.app_mut(), metrics, wid)
        {
            deferred.scroll_attempted = true;
            return LiveActionDispatch::NeedsScrollRetry(deferred);
        }

        let modal_backdrop_active = self.runtime.window(win_id).ok().is_some_and(|w| {
            control_bridge::HybridCoexistenceArbiter::evaluate_with_views(w.app(), &w.app().egui_views, self.close_dialog_open).modal_backdrop_active
        });

        let mut click_prefix_batches: Vec<Vec<egui::Event>> = Vec::new();
        if let Some(ref wid) = widget_id {
            if is_human_path_only {
                if let Ok(win) = self.runtime.window(win_id)
                    && let Some(pos) = control_bridge::find_non_grid_textbox_focus_center(win.app(), &self.inspect_meta, metrics, egui_wants_kb)
                {
                    click_prefix_batches.extend(control_bridge::click_pos_batches(pos, egui::PointerButton::Primary, egui::Modifiers::NONE));
                    click_prefix_batches.push(Vec::new());
                }
            } else {
                let Ok(win) = self.runtime.window(win_id) else {
                    return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::InternalError, "missing active window");
                };
                let already_selected_grid_cell =
                    control_bridge::is_grid_cell_widget_selected_without_inline_edit(win.app(), wid) && !egui_wants_kb && !modal_backdrop_active;
                if !already_selected_grid_cell {
                    match control_bridge::resolve_widget_center_in_meta(win.app(), &self.inspect_meta, metrics, wid) {
                        Ok((pos, enabled, reason)) => {
                            if !enabled {
                                let msg = reason.unwrap_or_else(|| format!("widget `{wid}` is disabled"));
                                return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::Conflict, msg);
                            }
                            click_prefix_batches.extend(control_bridge::click_pos_batches(pos, egui::PointerButton::Primary, egui::Modifiers::NONE));
                            click_prefix_batches.push(Vec::new());
                        }
                        Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
                    }
                }
            }
        } else if let Ok(win) = self.runtime.window(win_id)
            && let Some(pos) = control_bridge::find_non_grid_textbox_focus_center(win.app(), &self.inspect_meta, metrics, egui_wants_kb)
        {
            click_prefix_batches.extend(control_bridge::click_pos_batches(pos, egui::PointerButton::Primary, egui::Modifiers::NONE));
            click_prefix_batches.push(Vec::new());
        }

        let Ok(win) = self.runtime.window_mut(win_id) else {
            return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::InternalError, "missing active window");
        };
        let (is_x_cell_target, is_y_cell_target) = match control_bridge::prepare_grid_type_text_target(
            win.app_mut(),
            widget_id.as_deref(),
            live_focus_wid.as_deref(),
            modal_backdrop_active,
            egui_wants_kb,
        ) {
            Ok(pair) => pair,
            Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
        };
        let clear_first = clear_param.unwrap_or_else(|| widget_id.is_some() && !(is_x_cell_target || is_y_cell_target));
        let inline_open = win.app().egui_views.column_grid.inline_edit.is_some();
        let mut batches = click_prefix_batches;
        batches.extend(control_bridge::build_type_text_batches(&text, clear_first, submit, is_x_cell_target, is_y_cell_target, inline_open));
        self.begin_pending_live_action(
            deferred.req,
            parsed.id,
            &parsed.method,
            PendingLiveUiActionKind::TypeText { text, widget_id, submit },
            batches,
        )
    }

    fn try_enqueue_live_press_key(&mut self, ctx: &egui::Context, req: LiveControlRequest, parsed: ControlRequest) -> LiveActionDispatch {
        let key_params = match control_bridge::parse_press_key_params(&parsed.params) {
            Ok(p) => p,
            Err(err) => return Self::send_live_engine_err_val(req, parsed.id, err),
        };
        let key_raw = key_params.key_raw.to_owned();
        let mut batches = Vec::new();
        let win_id = self.active_window_id();
        if let Ok(win) = self.runtime.window(win_id)
            && let Some(pos) =
                control_bridge::find_non_grid_textbox_focus_center(win.app(), &self.inspect_meta, key_params.metrics, ctx.egui_wants_keyboard_input())
        {
            batches.extend(control_bridge::click_pos_batches(pos, egui::PointerButton::Primary, egui::Modifiers::NONE));
            batches.push(Vec::new());
        }
        batches.extend(control_bridge::build_press_key_batches(key_params.key, key_params.modifiers, key_params.repeat));
        self.begin_pending_live_action(req, parsed.id, &parsed.method, PendingLiveUiActionKind::PressKey { key_raw }, batches)
    }

    fn try_dispatch_live_switch_tab(
        &mut self,
        deferred: DeferredLiveRequest,
        parsed: ControlRequest,
        post_hook: &mut Option<LiveControlPostHook>,
    ) -> LiveActionDispatch {
        let win_id = self.active_window_id();
        if self.runtime.window(win_id).is_ok_and(|w| w.app().is_human_path_only()) {
            return Self::send_live_engine_err_val(
                deferred.req,
                parsed.id,
                curvebook_engine::EngineError::with_code(
                    curvebook_doc::ErrorCode::Conflict,
                    "direct `ui.switch_tab` is blocked in human-path-only mode",
                )
                .with_details(serde_json::json!({ "code": "human_path_only_policy" })),
            );
        }
        let (normalized_params, numeric_tab_index) = match control_bridge::normalize_indexed_switch_tab_params(&parsed.params) {
            Ok(pair) => pair,
            Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
        };
        let tab_params = match control_bridge::parse_switch_tab_params(&normalized_params) {
            Ok(p) => p,
            Err(err) => return Self::send_live_engine_err_val(deferred.req, parsed.id, err),
        };
        if self.close_dialog_open {
            return Self::send_live_engine_error(
                deferred.req,
                parsed.id,
                curvebook_doc::ErrorCode::Conflict,
                "cannot switch tab while unsaved changes dialog is open",
            );
        }
        let modal_backdrop_active = self.is_live_modal_backdrop_active(win_id);
        if modal_backdrop_active && matches!(tab_params.target, control_bridge::ParsedSwitchTabTarget::Sheet(_)) {
            return Self::send_live_engine_error(
                deferred.req,
                parsed.id,
                curvebook_doc::ErrorCode::Conflict,
                "cannot switch sheet while a modal dialog is open",
            );
        }
        let baseline = self.capture_mutation_baseline();

        if matches!(tab_params.target, control_bridge::ParsedSwitchTabTarget::Sheet(_))
            && let Ok(win) = self.runtime.window_mut(win_id)
            && win.app().inline_editor.active
            && let Err(err) = win.run_direct_live_mutation("ui.switch_tab", |app| {
                control_bridge::commit_active_grid_inline_edit(app);
                Ok(())
            })
        {
            self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, false);
            return Self::send_live_engine_err_val(deferred.req, parsed.id, err);
        }

        if let control_bridge::ParsedSwitchTabTarget::Tab(tab_id) = tab_params.target {
            let pw_res = self
                .runtime
                .window_mut(win_id)
                .ok()
                .filter(|win| matches!(win.app().canvas_dialogs.active_dialog, curvebook_ui_egui::ActiveDialog::PowerAndSampleSize))
                .map(|win| win.run_direct_live_ui_action(|app| control_bridge::try_switch_power_wizard_stage(app, tab_id)));
            match pw_res {
                Some(Ok(Some(res_json))) => {
                    Self::send_live_control_reply(deferred.req, parsed.id, Ok(res_json));
                    self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, true);
                    return LiveActionDispatch::YieldFrame;
                }
                Some(Err(err)) => {
                    self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, false);
                    return Self::send_live_engine_err_val(deferred.req, parsed.id, err);
                }
                _ => {}
            }
        }

        if let Some(entry) = control_bridge::find_switch_tab_widget_in_meta(&self.inspect_meta, &tab_params.target)
            .or_else(|| numeric_tab_index.and_then(|idx| control_bridge::find_indexed_tab_widget_in_meta(&self.inspect_meta, idx)))
        {
            if !entry.enabled {
                let tab_label = match tab_params.target {
                    control_bridge::ParsedSwitchTabTarget::Sheet(s) => s,
                    control_bridge::ParsedSwitchTabTarget::Tab(t) => t,
                };
                let msg = entry.disabled_reason.clone().unwrap_or_else(|| format!("tab `{tab_label}` is disabled"));
                return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::Conflict, msg);
            }
            if modal_backdrop_active
                && (entry.widget_id.starts_with("result.tab.")
                    || entry.widget_id.starts_with("nav.sheet.")
                    || entry.widget_id.starts_with("studio.tab.")
                    || entry.widget_id.starts_with("inspector.tab."))
            {
                return Self::send_live_engine_error(
                    deferred.req,
                    parsed.id,
                    curvebook_doc::ErrorCode::Conflict,
                    format!("cannot switch background tab `{}` while a modal dialog is open", entry.widget_id),
                );
            }
            let pos = entry.clipped_rect.center();
            let wid = entry.widget_id.clone();
            let response_payload = match tab_params.target {
                control_bridge::ParsedSwitchTabTarget::Sheet(sheet_id) => {
                    serde_json::json!({ "switched": true, "sheet_id": sheet_id, "widget_id": wid })
                }
                control_bridge::ParsedSwitchTabTarget::Tab(tab_id) => {
                    let resolved_tab_id = wid
                        .strip_prefix("result.tab.")
                        .or_else(|| wid.strip_prefix("edit.tab."))
                        .or_else(|| wid.strip_prefix("fit.tab."))
                        .filter(|s| !s.is_empty())
                        .unwrap_or(tab_id);
                    serde_json::json!({ "switched": true, "tab_id": resolved_tab_id, "widget_id": wid })
                }
            };
            let batches = control_bridge::click_pos_batches(pos, egui::PointerButton::Primary, egui::Modifiers::NONE);
            return self.begin_pending_live_action(
                deferred.req,
                parsed.id,
                &parsed.method,
                PendingLiveUiActionKind::SwitchTab { response_payload },
                batches,
            );
        }

        if modal_backdrop_active {
            return Self::send_live_engine_error(
                deferred.req,
                parsed.id,
                curvebook_doc::ErrorCode::Conflict,
                "cannot switch tab while a modal dialog is open",
            );
        }

        let Ok(win) = self.runtime.window_mut(win_id) else {
            return Self::send_live_engine_error(deferred.req, parsed.id, curvebook_doc::ErrorCode::InternalError, "missing active window");
        };
        // Support 0-based numeric tab indices on active `ResultSheet` sub-tabs (`AUD-13-11`).
        if let Some(idx) = numeric_tab_index
            && let Some(rs_id) = win.app().document().active_sheet_id.clone()
            && let Some(tab_id) = win.app().document().result_sheet(&rs_id).and_then(|rs| rs.tabs.get(idx)).map(|t| t.id.clone())
        {
            match win.run_direct_live_ui_action(|app| {
                app.canvas_dialogs.result_view.active_tab_index = idx;
                Ok(())
            }) {
                Ok(()) => {
                    let out = serde_json::json!({
                        "switched": true,
                        "tab_id": tab_id,
                        "tab_index": idx,
                        "widget_id": format!("result.tab.{tab_id}"),
                    });
                    Self::send_live_control_reply(deferred.req, parsed.id, Ok(out));
                    self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, true);
                    return LiveActionDispatch::YieldFrame;
                }
                Err(err) => {
                    self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, false);
                    return Self::send_live_engine_err_val(deferred.req, parsed.id, err);
                }
            }
        }
        match win.run_direct_live_mutation("ui.switch_tab", |app| control_bridge::execute_switch_tab_fallback(app, &tab_params.target)) {
            Ok(out) => {
                Self::send_live_control_reply(deferred.req, parsed.id, Ok(out));
                self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, true);
                LiveActionDispatch::YieldFrame
            }
            Err(err) => {
                self.invoke_live_post_hook(post_hook, "ui.switch_tab", baseline, false);
                Self::send_live_engine_err_val(deferred.req, parsed.id, err)
            }
        }
    }

    fn prepare_settled_live_request_bytes(&self, raw_bytes: &[u8], stamp: GeometryStamp) -> Vec<u8> {
        // Mutate the raw JSON Value in place so per-request `"token"` and all top-level envelope
        // fields are preserved verbatim (`AUD-06-03`).
        let Ok(text) = std::str::from_utf8(raw_bytes) else {
            return raw_bytes.to_vec();
        };
        let Ok(mut val) = serde_json::from_str::<serde_json::Value>(text.trim()) else {
            return raw_bytes.to_vec();
        };
        let Some(obj) = val.as_object_mut() else {
            return raw_bytes.to_vec();
        };
        let method = obj.get("method").or_else(|| obj.get("op")).and_then(serde_json::Value::as_str).map(str::trim);
        if method != Some("ui.screenshot") {
            return raw_bytes.to_vec();
        }
        let scale = f64::from(stamp.scale_factor());
        let mut updated = false;
        let params_entry = obj.entry(String::from("params")).or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if let Some(map) = ensure_params_object(params_entry) {
            if !map.contains_key("width_px") {
                map.insert(String::from("width_px"), serde_json::json!(stamp.physical_width_px.clamp_or_lo(64, 4096)));
                updated = true;
            }
            if !map.contains_key("height_px") {
                map.insert(String::from("height_px"), serde_json::json!(stamp.physical_height_px.clamp_or_lo(64, 4096)));
                updated = true;
            }
            let has_dpi = map.get("dpi").is_some_and(|v| !v.is_null());
            let has_scale = map.get("scale_factor").is_some_and(|v| !v.is_null());
            if !has_dpi && !has_scale {
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let dpi = (scale * 96.0).round().clamp_or_lo(72.0, 600.0) as u16;
                map.insert(String::from("dpi"), serde_json::json!(dpi));
                updated = true;
            }
        }
        if !updated {
            return raw_bytes.to_vec();
        }
        serde_json::to_vec(&val).map_or_else(
            |_| raw_bytes.to_vec(),
            |mut bytes| {
                bytes.push(b'\n');
                bytes
            },
        )
    }

    pub(crate) fn fail_deferred_live_requests(&mut self, reason: &str) {
        if let Some(pending) = self.pending_live_action.take() {
            let _ = pending.req.reply_tx.send(Err(String::from(reason)));
        }
        for deferred in self.deferred_live_requests.drain(..) {
            let _ = deferred.req.reply_tx.send(Err(String::from(reason)));
        }
    }

    pub(crate) fn drain_pending_control_on_exit(&mut self) {
        self.fail_deferred_live_requests("desktop window is closing");
        let Some(ctrl) = self.live_control.take() else {
            return;
        };
        ctrl.shutdown.store(true, Ordering::Release);
        while let Ok(req) = ctrl.request_rx.try_recv() {
            let _ = req.reply_tx.send(Err(String::from("desktop window is closing")));
        }
    }
}
