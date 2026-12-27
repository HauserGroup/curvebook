//! Native `egui` human-path driver (`EguiHumanPathDriver`), IME preedit/commit checks,
//! AccessKit/`Role::ScrollBar` parity verification, and all-Beta-locale ellipsis verification (`R15.1`).
#![cfg(any(test, feature = "test-support"))]

pub mod parity_checks;

use std::ops::Range;
use std::time::Duration;

use egui::accesskit::TreeUpdate as AccessKitTreeUpdate;
use egui::epaint::ClippedShape;
use egui::output::IMEOutput;
use egui::{
    Context, Event, FontDefinitions, FullOutput, ImeEvent, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton as EguiPointerButton,
    Pos2, RawInput, Rect, TouchPhase, Ui, Vec2, ViewportId,
};

pub use super::inspect_bridge::{parse_egui_key, to_egui_modifiers, to_egui_pointer_button};
use super::{FrameInspectMeta, GeometryStamp, Tokens};
use crate::inspect::{ParityReport, ParityViolation, ZLayer};
use crate::interaction::{KeyModifiers, PointerButton, ViewportMetrics};

pub use parity_checks::*;

/// All 14 Beta-active non-RTL BCP-47 locale identifiers (`docs/planning/gui-layout-spec.md` §1.1, §9.4).
pub const BETA_LOCALE_CODES: [&str; 15] = ["en", "de", "es", "fr", "ja", "ko", "pt-BR", "zh-CN", "zh-TW", "it", "nl", "pl", "ru", "tr", "da"];

const MAX_SETTLE_FRAMES: usize = 12;

/// Build [`egui::FontDefinitions`] from host OS fonts, `CURVEBOOK_FONTS_DIR`, and CurveBook's
/// deterministic SFNT sans + symbol fallback via [`super::fonts::build_egui_font_definitions`].
#[must_use]
pub fn build_driver_font_definitions() -> FontDefinitions {
    super::fonts::default_egui_font_definitions_cached()
}

type DriverUiFn<'a, State> = Box<dyn FnMut(&mut Ui, &mut FrameInspectMeta, &mut State) + 'a>;
type PostFrameHook<'a, State> = Box<dyn FnMut(&mut State, bool) + 'a>;

/// Human-path test and QA driver over real `egui 0.37` frames, raw [`egui::Event`] injection,
/// AccessKit tree snapshots, and [`FrameInspectMeta`].
pub struct EguiHumanPathDriver<'a, State = ()> {
    ctx: Context,
    metrics: ViewportMetrics,
    tokens: Tokens,
    bleed_policy: TextBleedPolicy,
    state: State,
    ui_fn: DriverUiFn<'a, State>,
    post_frame_hook: Option<PostFrameHook<'a, State>>,
    meta: FrameInspectMeta,
    last_dispatch_menu_rects: Vec<std::collections::BTreeMap<String, Rect>>,
    last_accesskit: Option<AccessKitTreeUpdate>,
    last_shapes: Vec<ClippedShape>,
    last_ime_output: Option<IMEOutput>,
    last_copied_text: Option<String>,
    last_immediate_repaint: bool,
    stamp: GeometryStamp,
    frame_seq: u64,
    sim_time_sec: f64,
    pointer_pos: Option<Pos2>,
    last_input_to_paint_ms: f64,
    max_input_to_paint_ms: f64,
}

impl<'a, State> EguiHumanPathDriver<'a, State> {
    /// Construct a new [`EguiHumanPathDriver`] with default [`Tokens`] and immediately settle frame 0.
    #[must_use]
    pub fn new(state: State, metrics: ViewportMetrics, ui_fn: impl FnMut(&mut Ui, &mut FrameInspectMeta, &mut State) + 'a) -> Self {
        Self::with_tokens_and_fonts(state, metrics, Tokens::default(), build_driver_font_definitions(), ui_fn)
    }

    /// Construct a driver with explicit [`Tokens`] (theme, locale, `ui_scale`) and custom [`FontDefinitions`].
    #[must_use]
    pub fn with_tokens_and_fonts(
        state: State,
        metrics: ViewportMetrics,
        tokens: Tokens,
        fonts: FontDefinitions,
        ui_fn: impl FnMut(&mut Ui, &mut FrameInspectMeta, &mut State) + 'a,
    ) -> Self {
        let ctx = Context::default();
        curvebook_ui_kit::frame_meta::register_command_action_rank_resolver(crate::menus::default_command_action_rank);
        ctx.enable_accesskit();
        super::fonts::install_font_definitions(&ctx, fonts);
        apply_driver_tokens(&ctx, &tokens);

        let mut driver = Self {
            ctx,
            metrics,
            tokens,
            bleed_policy: TextBleedPolicy::StrictAllEdges,
            state,
            ui_fn: Box::new(ui_fn),
            post_frame_hook: None,
            meta: FrameInspectMeta::new(),
            last_dispatch_menu_rects: Vec::new(),
            last_accesskit: None,
            last_shapes: Vec::new(),
            last_ime_output: None,
            last_copied_text: None,
            last_immediate_repaint: false,
            stamp: GeometryStamp::default(),
            frame_seq: 0,
            sim_time_sec: 0.0,
            pointer_pos: None,
            last_input_to_paint_ms: 0.0,
            max_input_to_paint_ms: 0.0,
        };
        driver.run_settled();
        driver
    }

    /// Borrow the underlying [`egui::Context`].
    #[must_use]
    pub const fn ctx(&self) -> &Context {
        &self.ctx
    }

    /// Borrow user state owned by the driver.
    #[must_use]
    pub const fn state(&self) -> &State {
        &self.state
    }

    /// Mutably borrow user state owned by the driver.
    pub const fn state_mut(&mut self) -> &mut State {
        &mut self.state
    }

    /// Install a callback invoked after each frame pass with `(&mut state, settled)`, allowing
    /// `PendingUiIntents::commit_if_settled` to run outside discardable `ctx.run_ui` layout passes.
    pub fn set_post_frame_hook(&mut self, hook: impl FnMut(&mut State, bool) + 'a) {
        self.post_frame_hook = Some(Box::new(hook));
    }

    /// Current viewport metrics.
    #[must_use]
    pub const fn metrics(&self) -> ViewportMetrics {
        self.metrics
    }

    /// Update viewport dimensions/scale factor and settle a fresh frame.
    pub fn set_viewport(&mut self, metrics: ViewportMetrics) {
        self.metrics = metrics;
        self.run_settled();
    }

    /// Borrow active [`Tokens`].
    #[must_use]
    pub const fn tokens(&self) -> &Tokens {
        &self.tokens
    }

    /// Update [`Tokens`] (theme, locale, `ui_scale`) and settle a fresh frame.
    pub fn set_tokens(&mut self, tokens: Tokens) {
        self.tokens = tokens;
        apply_driver_tokens(&self.ctx, &self.tokens);
        self.run_settled();
    }

    /// Configure text-bleed checking policy (`StrictAllEdges` vs `AllowVerticalScrollClip`).
    pub const fn set_bleed_policy(&mut self, policy: TextBleedPolicy) {
        self.bleed_policy = policy;
    }

    /// Borrow settled [`FrameInspectMeta`] from the most recent settled frame.
    #[must_use]
    pub const fn frame_meta(&self) -> &FrameInspectMeta {
        &self.meta
    }

    /// Borrow settled AccessKit [`AccessKitTreeUpdate`] from the most recent settled frame.
    #[must_use]
    pub const fn accesskit_tree(&self) -> Option<&AccessKitTreeUpdate> {
        self.last_accesskit.as_ref()
    }

    /// Latest settled [`GeometryStamp`].
    #[must_use]
    pub const fn geometry_stamp(&self) -> GeometryStamp {
        self.stamp
    }

    /// Latest `PlatformOutput::ime` emitted by `egui`.
    #[must_use]
    pub const fn last_ime_output(&self) -> Option<IMEOutput> {
        self.last_ime_output
    }

    /// Most recent text emitted via `egui::OutputCommand::CopyText`.
    #[must_use]
    pub fn last_copied_text(&self) -> Option<&str> {
        self.last_copied_text.as_deref()
    }

    /// Clear any previously recorded [`Self::last_copied_text`].
    pub fn clear_last_copied_text(&mut self) {
        self.last_copied_text = None;
    }

    /// Last measured input-to-paint latency in milliseconds.
    #[must_use]
    pub const fn last_input_to_paint_ms(&self) -> f64 {
        self.last_input_to_paint_ms
    }

    /// Maximum measured input-to-paint latency in milliseconds.
    #[must_use]
    pub const fn max_input_to_paint_ms(&self) -> f64 {
        self.max_input_to_paint_ms
    }

    /// Logical viewport rectangle derived from [`Self::metrics`].
    #[must_use]
    pub fn viewport_rect(&self) -> Rect {
        #[allow(clippy::cast_possible_truncation)]
        let w = self.metrics.logical_width.max(0.0) as f32;
        #[allow(clippy::cast_possible_truncation)]
        let h = self.metrics.logical_height.max(0.0) as f32;
        Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h))
    }

    /// Return all [`EllipsisRecord`] items observed in the most recent settled frame.
    #[must_use]
    pub fn ellipsis_records(&self) -> Vec<EllipsisRecord> {
        let nodes = self.last_accesskit.as_ref().map_or(&[][..], |u| u.nodes.as_slice());
        collect_ellipsis_records(&self.last_shapes, &self.meta, nodes)
    }

    /// Return whether `widget_id` was recorded as `ellipsized = true` in the settled frame.
    #[must_use]
    pub fn is_widget_ellipsized(&self, widget_id: &str) -> bool {
        self.meta.find_by_widget_id(widget_id).is_some_and(|e| e.ellipsized)
            || self.ellipsis_records().iter().any(|r| r.widget_id.as_deref() == Some(widget_id) && r.ellipsized)
    }

    /// Collect all tooltip label strings currently visible in the AccessKit tree.
    #[must_use]
    pub fn visible_tooltip_texts(&self) -> Vec<String> {
        self.last_accesskit.as_ref().map_or_else(Vec::new, |u| collect_tooltip_texts_from_accesskit(&u.nodes))
    }

    /// Borrow all tessellated [`ClippedShape`] primitives from the most recent settled frame.
    #[must_use]
    pub fn clipped_shapes(&self) -> &[ClippedShape] {
        &self.last_shapes
    }

    /// Advance the UI without new events until immediate repaint requests settle (up to `MAX_SETTLE_FRAMES` passes).
    pub fn run_settled(&mut self) {
        self.last_dispatch_menu_rects.clear();
        self.step_events(Vec::new(), 1.0 / 60.0);
        for _ in 0..MAX_SETTLE_FRAMES {
            if !self.last_immediate_repaint {
                break;
            }
            self.step_events(Vec::new(), 1.0 / 60.0);
        }
    }

    /// Run a single `1/60s` frame pass without looping to settle, appending observed menu rects.
    pub fn step_single_frame(&mut self) {
        self.step_events(Vec::new(), 1.0 / 60.0);
    }

    /// Return the first `unclipped_rect` recorded for `role == "menu"` `widget_id` across the most
    /// recent `dispatch_events`/`run_settled` sequence (Frame 1 when opened), along with the latest.
    #[must_use]
    pub fn observed_menu_rects(&self, widget_id: &str) -> Vec<Rect> {
        self.last_dispatch_menu_rects.iter().filter_map(|frame| frame.get(widget_id).copied()).collect()
    }

    /// Advance simulated time by `dt_sec` seconds and settle any follow-up repaint frames (`R17.10`).
    pub fn advance_time(&mut self, dt_sec: f64) {
        self.last_dispatch_menu_rects.clear();
        self.step_events(Vec::new(), dt_sec.max(0.0));
        for _ in 0..MAX_SETTLE_FRAMES {
            if !self.last_immediate_repaint {
                break;
            }
            self.step_events(Vec::new(), 1.0 / 60.0);
        }
    }

    /// Run a single `egui` frame with `events`, advancing simulation time by `1/60s`, and settle follow-ups.
    pub fn dispatch_events(&mut self, events: Vec<Event>) {
        let t0 = std::time::Instant::now();
        self.last_dispatch_menu_rects.clear();
        self.step_events(events, 1.0 / 60.0);
        for _ in 0..MAX_SETTLE_FRAMES {
            if !self.last_immediate_repaint {
                break;
            }
            self.step_events(Vec::new(), 1.0 / 60.0);
        }
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
        self.last_input_to_paint_ms = elapsed_ms;
        if elapsed_ms > self.max_input_to_paint_ms {
            self.max_input_to_paint_ms = elapsed_ms;
        }
    }

    fn step_events(&mut self, events: Vec<Event>, dt_sec: f64) {
        self.sim_time_sec += dt_sec.max(0.0);
        let screen_rect = self.viewport_rect();
        #[allow(clippy::cast_possible_truncation)]
        let ppp = self.metrics.clamped_scale_factor() as f32;

        let mut raw_input = RawInput {
            screen_rect: Some(screen_rect),
            time: Some(self.sim_time_sec),
            predicted_dt: dt_sec as f32,
            focused: true,
            events,
            ..Default::default()
        };
        if let Some(vp) = raw_input.viewports.get_mut(&ViewportId::ROOT) {
            vp.native_pixels_per_point = Some(ppp);
        }

        let mut pass_meta = FrameInspectMeta::new();
        let mut last_discarded = false;
        let output: FullOutput = self.ctx.run_ui(raw_input, |ui| {
            pass_meta.begin_pass(ui.ctx());
            (self.ui_fn)(ui, &mut pass_meta, &mut self.state);
            last_discarded = ui.ctx().will_discard();
        });

        self.frame_seq = self.frame_seq.saturating_add(1);
        let menu_rects: std::collections::BTreeMap<String, Rect> = pass_meta
            .entries
            .iter()
            .filter(|e| e.role == "menu" && matches!(e.z_layer, ZLayer::DropdownMenu | ZLayer::ContextMenu) && e.unclipped_rect.is_positive())
            .map(|e| (e.widget_id.clone(), e.unclipped_rect))
            .collect();
        self.last_dispatch_menu_rects.push(menu_rects);
        self.meta = pass_meta;
        self.last_accesskit = output.platform_output.accesskit_update.clone();
        self.last_ime_output = output.platform_output.ime;
        for cmd in &output.platform_output.commands {
            if let egui::OutputCommand::CopyText(text) = cmd {
                self.last_copied_text = Some(text.clone());
            }
        }
        self.last_immediate_repaint = output.viewport_output.get(&ViewportId::ROOT).is_some_and(|v| v.repaint_delay == Duration::ZERO);
        self.last_shapes = output.shapes.clone();

        let settled = !last_discarded && !output.platform_output.requested_discard();
        let phys_size = [self.metrics.physical_width_px(), self.metrics.physical_height_px()];
        self.stamp = GeometryStamp::from_context(self.frame_seq, &self.ctx, phys_size, settled);
        output.drop_without_applying_deltas();
        if let Some(hook) = self.post_frame_hook.as_mut() {
            hook(&mut self.state, settled);
        }
    }

    /// Move pointer to logical `(pos.x, pos.y)` and dwell long enough for hover tooltips to open.
    ///
    /// # Errors
    /// Returns an error if `pos` is non-finite.
    pub fn hover_at(&mut self, pos: Pos2) -> Result<(), String> {
        validate_finite_pos(pos)?;
        self.pointer_pos = Some(pos);
        self.dispatch_events(vec![Event::PointerMoved(pos)]);
        let delay = f64::from(self.ctx.global_style().interaction.tooltip_delay) + 0.08;
        self.step_events(Vec::new(), delay);
        self.step_events(Vec::new(), 1.0 / 60.0);
        Ok(())
    }

    /// Move pointer onto drawn widget `widget_id` and dwell until hover tooltips open.
    ///
    /// # Errors
    /// Returns an error if `widget_id` is absent or has empty clipped bounds.
    pub fn hover_widget_id(&mut self, widget_id: &str) -> Result<(), String> {
        let center = self.widget_center(widget_id, false)?;
        self.hover_at(center)
    }

    /// Click at logical `pos` using the primary mouse button via raw `PointerMoved` + `PointerButton` events.
    ///
    /// # Errors
    /// Returns an error if `pos` is non-finite.
    pub fn click_at(&mut self, pos: Pos2) -> Result<(), String> {
        self.click_at_button(pos, PointerButton::Primary, KeyModifiers::default())
    }

    /// Click at logical `pos` with explicit `button` and `modifiers`.
    ///
    /// # Errors
    /// Returns an error if `pos` is non-finite.
    pub fn click_at_button(&mut self, pos: Pos2, button: PointerButton, modifiers: KeyModifiers) -> Result<(), String> {
        validate_finite_pos(pos)?;
        self.pointer_pos = Some(pos);
        let egui_btn = to_egui_pointer_button(button);
        let egui_mods = to_egui_modifiers(modifiers);
        self.dispatch_events(vec![Event::ModifiersChanged(egui_mods), Event::PointerMoved(pos)]);
        self.dispatch_events(vec![
            Event::ModifiersChanged(egui_mods),
            Event::PointerButton { pos, button: egui_btn, pressed: true, modifiers: egui_mods },
        ]);
        self.dispatch_events(vec![
            Event::ModifiersChanged(egui_mods),
            Event::PointerButton { pos, button: egui_btn, pressed: false, modifiers: egui_mods },
        ]);
        if !egui_mods.is_none() {
            self.dispatch_events(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        }
        Ok(())
    }

    /// Click drawn widget `widget_id` strictly at its settled [`FrameInspectMeta`] / AccessKit center.
    ///
    /// # Errors
    /// Returns an error if `widget_id` is missing, disabled, hidden in AccessKit, or has empty clipped bounds.
    pub fn click_widget_id(&mut self, widget_id: &str) -> Result<(), String> {
        let center = self.widget_center(widget_id, true)?;
        self.click_at(center)
    }

    /// Drag primary pointer from `from` to `to` in logical coordinates via raw `PointerMoved` + `PointerButton` events.
    ///
    /// # Errors
    /// Returns an error if either coordinate is non-finite.
    pub fn drag(&mut self, from: Pos2, to: Pos2) -> Result<(), String> {
        self.drag_with_modifiers(from, to, KeyModifiers::default())
    }

    /// Drag primary pointer from `from` to `to` while holding `modifiers` (`Shift`, `Ctrl`, etc.).
    ///
    /// # Errors
    /// Returns an error if either coordinate is non-finite.
    pub fn drag_with_modifiers(&mut self, from: Pos2, to: Pos2, modifiers: KeyModifiers) -> Result<(), String> {
        validate_finite_pos(from)?;
        validate_finite_pos(to)?;
        let egui_mods = to_egui_modifiers(modifiers);
        let mid = Pos2::new((from.x + to.x) * 0.5, (from.y + to.y) * 0.5);
        self.pointer_pos = Some(to);
        self.dispatch_events(vec![Event::ModifiersChanged(egui_mods), Event::PointerMoved(from)]);
        self.dispatch_events(vec![
            Event::ModifiersChanged(egui_mods),
            Event::PointerButton { pos: from, button: EguiPointerButton::Primary, pressed: true, modifiers: egui_mods },
        ]);
        self.dispatch_events(vec![Event::ModifiersChanged(egui_mods), Event::PointerMoved(mid)]);
        self.dispatch_events(vec![Event::ModifiersChanged(egui_mods), Event::PointerMoved(to)]);
        self.dispatch_events(vec![
            Event::ModifiersChanged(egui_mods),
            Event::PointerButton { pos: to, button: EguiPointerButton::Primary, pressed: false, modifiers: egui_mods },
        ]);
        if !egui_mods.is_none() {
            self.dispatch_events(vec![Event::ModifiersChanged(Modifiers::NONE)]);
        }
        Ok(())
    }

    /// Move pointer to `pos` and emit a raw [`Event::MouseWheel`] scroll delta (in logical points).
    ///
    /// # Errors
    /// Returns an error if `pos` or `delta` contains non-finite coordinates.
    pub fn wheel_at(&mut self, pos: Pos2, delta: Vec2) -> Result<(), String> {
        validate_finite_pos(pos)?;
        if !delta.x.is_finite() || !delta.y.is_finite() {
            return Err(format!("non-finite wheel delta: {delta:?}"));
        }
        let moved = self.pointer_pos != Some(pos);
        self.pointer_pos = Some(pos);
        if moved {
            self.dispatch_events(vec![Event::PointerMoved(pos)]);
        }
        // Start + Move with MouseWheelSource::Wheel delivers the full logical scroll delta in a
        // single frame without egui's multi-frame discrete-wheel smoothing tail or trackpad
        // overscroll holding, then End resets the scroll gesture state.
        self.dispatch_events(vec![
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: Vec2::ZERO,
                phase: TouchPhase::Start,
                source: MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            },
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta,
                phase: TouchPhase::Move,
                source: MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            },
        ]);
        self.step_events(
            vec![Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: Vec2::ZERO,
                phase: TouchPhase::End,
                source: MouseWheelSource::Wheel,
                modifiers: Modifiers::NONE,
            }],
            1.0 / 60.0,
        );
        Ok(())
    }

    /// Emit raw [`Event::Text`] input into the currently focused `egui` widget.
    ///
    /// # Errors
    /// Returns an error when `text` is empty.
    pub fn type_text(&mut self, text: &str) -> Result<(), String> {
        if text.is_empty() {
            return Err(String::from("type_text requires non-empty text"));
        }
        self.dispatch_events(vec![Event::Text(text.to_owned())]);
        Ok(())
    }

    /// Press and release key `key` with `modifiers` via raw [`Event::Key`] events.
    ///
    /// # Errors
    /// Returns an error if `key` cannot be mapped to [`egui::Key`].
    pub fn press_key(&mut self, key: &str, modifiers: KeyModifiers) -> Result<(), String> {
        let egui_key = parse_egui_key(key).ok_or_else(|| format!("unknown key `{key}`"))?;
        self.press_egui_key(egui_key, to_egui_modifiers(modifiers));
        Ok(())
    }

    /// Press and release an [`egui::Key`] with [`egui::Modifiers`].
    pub fn press_egui_key(&mut self, key: Key, modifiers: Modifiers) {
        self.dispatch_events(vec![
            Event::ModifiersChanged(modifiers),
            Event::Key { key, physical_key: Some(key), pressed: true, repeat: false, modifiers },
            Event::Key { key, physical_key: Some(key), pressed: false, repeat: false, modifiers },
            Event::ModifiersChanged(Modifiers::NONE),
        ]);
    }

    /// Emit a raw [`Event::Ime`] [`ImeEvent::Preedit`] into the currently focused `egui` text field.
    pub fn ime_preedit(&mut self, text: &str, active_range_chars: Option<Range<usize>>) {
        self.dispatch_events(vec![Event::Ime(ImeEvent::Preedit { text: text.to_owned(), active_range_chars })]);
    }

    /// Emit a raw [`Event::Ime`] [`ImeEvent::Commit`] into the currently focused `egui` text field.
    pub fn ime_commit(&mut self, text: &str) {
        self.dispatch_events(vec![Event::Ime(ImeEvent::Commit(text.to_owned()))]);
    }

    /// Run settled-frame pixel-to-hit-box, AccessKit, [`AccessKitRole::ScrollBar`] non-overlap,
    /// and text-bleed verification on the latest frame.
    #[must_use]
    pub fn verify_pixel_to_hit_box_parity(&self) -> ParityReport {
        verify_egui_frame_parity(self.last_accesskit.as_ref(), &self.meta, &self.last_shapes, self.viewport_rect(), self.bleed_policy)
    }

    /// Check AccessKit [`AccessKitRole::ScrollBar`] non-overlap on the latest frame.
    #[must_use]
    pub fn check_scrollbar_non_overlap(&self) -> Vec<ParityViolation> {
        self.last_accesskit.as_ref().map_or_else(Vec::new, |u| check_accesskit_scrollbar_non_overlap_with_meta(&u.nodes, &self.meta))
    }

    /// Verify that an ellipsized widget sets `ellipsized == true`, exposes `expected_full_label`
    /// in AccessKit, and surfaces `expected_full_label` in its hover tooltip when hovered.
    ///
    /// # Errors
    /// Returns an error if `widget_id` is not ellipsized or lacks full-label AccessKit/tooltip exposure.
    pub fn verify_ellipsis_tooltip_and_accesskit(&mut self, widget_id: &str, expected_full_label: &str) -> Result<(), String> {
        if !self.is_widget_ellipsized(widget_id) {
            return Err(format!("widget `{widget_id}` was expected to have `ellipsized == true`"));
        }
        let meta_entry = self.meta.find_by_widget_id(widget_id).ok_or_else(|| format!("widget `{widget_id}` missing from FrameInspectMeta"))?;
        let ak_node = self
            .last_accesskit
            .as_ref()
            .and_then(|u| u.nodes.iter().find(|(id, _)| *id == meta_entry.accesskit_id))
            .map(|(_, node)| node)
            .ok_or_else(|| format!("widget `{widget_id}` missing from AccessKit tree"))?;
        let ak_name = accesskit_accessible_name(ak_node).unwrap_or("");
        if ak_name != expected_full_label {
            return Err(format!("AccessKit name for `{widget_id}` was `{ak_name}`, expected `{expected_full_label}`"));
        }
        let ak_desc = ak_node.description().map(str::to_owned);

        self.hover_widget_id(widget_id)?;
        let tooltips = self.visible_tooltip_texts();
        let has_tooltip = tooltips.iter().any(|t| t == expected_full_label) || ak_desc.as_deref() == Some(expected_full_label);
        if !has_tooltip {
            return Err(format!(
                "hovering ellipsized widget `{widget_id}` did not expose `{expected_full_label}` (visible tooltips: {tooltips:?}, description: {ak_desc:?})",
            ));
        }
        Ok(())
    }

    fn widget_center(&self, widget_id: &str, require_enabled: bool) -> Result<Pos2, String> {
        let entry = self.meta.find_by_widget_id(widget_id).ok_or_else(|| format!("widget `{widget_id}` not found in settled FrameInspectMeta"))?;
        if require_enabled && !entry.enabled {
            let reason = entry.disabled_reason.as_deref().unwrap_or("disabled");
            return Err(format!("widget `{widget_id}` is disabled: {reason}"));
        }
        if entry.clipped_rect.width() <= 0.0 || entry.clipped_rect.height() <= 0.0 {
            return Err(format!("widget `{widget_id}` has empty clipped interaction rect {:?}", entry.clipped_rect));
        }
        if let Some(tree) = &self.last_accesskit
            && let Some((_, ak_node)) = tree.nodes.iter().find(|(id, _)| *id == entry.accesskit_id)
        {
            if ak_node.is_hidden() {
                return Err(format!("widget `{widget_id}` is hidden in AccessKit"));
            }
            if require_enabled && ak_node.is_disabled() {
                return Err(format!("widget `{widget_id}` is disabled in AccessKit"));
            }
        }
        Ok(entry.clipped_rect.center())
    }
}

fn validate_finite_pos(pos: Pos2) -> Result<(), String> {
    if pos.x.is_finite() && pos.y.is_finite() { Ok(()) } else { Err(format!("non-finite pointer coordinate: {pos:?}")) }
}

fn apply_driver_tokens(ctx: &Context, tokens: &Tokens) {
    tokens.apply_to_ctx(ctx);
    ctx.all_styles_mut(|style| {
        style.visuals.text_cursor.blink = false;
        style.scroll_animation = egui::style::ScrollAnimation::none();
        style.animation_time = 0.0;
    });
}

#[cfg(test)]
mod tests {
    use super::{
        AccessKitRoleBounds, BETA_LOCALE_CODES, EguiHumanPathDriver, EllipsisLabelInput, build_driver_font_definitions,
        check_role_bounds_scrollbar_non_overlap, parse_egui_key, render_tracked_label,
    };
    use crate::egui_shell::{ActionRank, FrameInspectEntryInput, FrameInspectNodeMeta, Tokens};
    use crate::inspect::ZLayer;
    use crate::interaction::{KeyModifiers, ViewportMetrics};
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT as _, Queryable as _};

    #[test]
    fn key_parser_and_beta_locale_list_cover_expected_entries() {
        assert_eq!(BETA_LOCALE_CODES.len(), 15);
        assert_eq!(BETA_LOCALE_CODES.as_slice(), crate::i18n::BETA_ACTIVE_LOCALES);
        assert!(BETA_LOCALE_CODES.contains(&"pt-BR"));
        assert!(BETA_LOCALE_CODES.contains(&"zh-CN"));
        assert!(BETA_LOCALE_CODES.contains(&"zh-TW"));
        assert!(BETA_LOCALE_CODES.contains(&"ru"));
        assert!(BETA_LOCALE_CODES.contains(&"tr"));
        assert_eq!(parse_egui_key("Enter"), Some(egui::Key::Enter));
        assert_eq!(parse_egui_key("esc"), Some(egui::Key::Escape));
        assert_eq!(parse_egui_key("ArrowDown"), Some(egui::Key::ArrowDown));
        assert_eq!(parse_egui_key("k"), Some(egui::Key::K));
        assert_eq!(parse_egui_key(""), None);
    }

    #[test]
    fn driver_clicks_widgets_and_checks_kittest_scrollbar_non_overlap() -> Result<(), String> {
        #[derive(Default)]
        struct ShellState {
            clicks: usize,
            text: String,
        }

        let mut driver = EguiHumanPathDriver::new(ShellState::default(), ViewportMetrics::new(640.0, 420.0, 1.0), |ui, meta, state| {
            egui::CentralPanel::default().show(ui, |ui| {
                let btn = ui.button("Apply Fit");
                if btn.clicked() {
                    state.clicks += 1;
                }
                meta.record_response(
                    ui,
                    &btn,
                    FrameInspectEntryInput {
                        widget_id: "btn.apply",
                        role: "Button",
                        label: "Apply Fit",
                        command_id: Some("fit.apply"),
                        value: None,
                        enabled: true,
                        disabled_reason: None,
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );

                let edit = ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut state.text).hint_text("Search"));
                meta.record_response(
                    ui,
                    &edit,
                    FrameInspectEntryInput {
                        widget_id: "input.search",
                        role: "TextBox",
                        label: "Search",
                        command_id: None,
                        value: Some(serde_json::json!(state.text)),
                        enabled: true,
                        disabled_reason: None,
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );

                ui.allocate_ui(egui::vec2(80.0, 24.0), |ui| {
                    let _ = render_tracked_label(
                        ui,
                        meta,
                        EllipsisLabelInput {
                            widget_id: "lbl.long",
                            text: "Very long localized experimental condition title",
                            truncate: true,
                            z_layer: ZLayer::Workspace,
                        },
                    );
                });
            });
        });

        let parity = driver.verify_pixel_to_hit_box_parity();
        assert!(parity.is_clean(), "unexpected parity violations: {:?}", parity.violations);
        driver.click_widget_id("btn.apply")?;
        assert_eq!(driver.state().clicks, 1);

        driver.click_widget_id("input.search")?;
        driver.ime_preedit("にほん", Some(0..3));
        assert_eq!(driver.state().text, "にほん");
        driver.ime_commit("日本");
        assert_eq!(driver.state().text, "日本");
        driver.press_key("Backspace", KeyModifiers::default())?;
        assert_eq!(driver.state().text, "日");

        driver.verify_ellipsis_tooltip_and_accesskit("lbl.long", "Very long localized experimental condition title")?;

        // Also validate via egui_kittest::Harness + ScrollBar non-overlap
        let fonts = build_driver_font_definitions();
        let mut harness = Harness::builder().with_size(egui::vec2(640.0, 420.0)).allow_missing_glyphs().build_ui(|ui| {
            Tokens::default().apply_to_ctx(ui.ctx());
            egui::CentralPanel::default().show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                    for idx in 0..24 {
                        let _ = ui.button(format!("Item {idx}"));
                    }
                });
            });
        });
        harness.ctx.set_fonts(fonts);
        harness.run();
        harness.get_by_label("Item 0").click();
        harness.run();
        let bounds: Vec<AccessKitRoleBounds> = harness
            .root()
            .children_recursive()
            .filter_map(|n| {
                let ak = n.accesskit_node();
                if ak.is_hidden() || ak.bounding_box().is_none() {
                    return None;
                }
                Some(AccessKitRoleBounds {
                    id: ak.locate().0,
                    role: ak.role(),
                    label: ak.label().or_else(|| ak.value()).unwrap_or_else(|| String::from("<unnamed>")),
                    rect: n.rect(),
                })
            })
            .collect();
        let sb_violations = check_role_bounds_scrollbar_non_overlap(&bounds);
        assert!(sb_violations.is_empty(), "scrollbar overlapped controls: {sb_violations:?}");
        Ok(())
    }

    #[test]
    fn overlap_target_size_primary_rank_and_budget_gates_fail_closed_on_violations() {
        use super::{
            FrameInspectMeta, RegionBudgets, check_clickable_partial_non_overlap, check_region_control_budgets, check_single_primary_per_region,
            check_wcag_258_target_size,
        };
        use egui::{Pos2, Rect, Vec2};

        let mk = |id: &str, role: &str, rect: Rect, rank: Option<ActionRank>| FrameInspectNodeMeta {
            egui_id: egui::Id::unique(id),
            accesskit_id: egui::Id::unique(id).accesskit_id(),
            widget_id: String::from(id),
            role: String::from(role),
            label: String::from(id),
            command_id: None,
            value: None,
            enabled: true,
            disabled_reason: None,
            unclipped_rect: rect,
            clipped_rect: rect,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
            action_rank: rank,
        };

        // 1. Partial overlap catches two colliding buttons while permitting nested containers.
        let mut meta_ov = FrameInspectMeta::new();
        meta_ov.record(mk("toolbar.a", "button", Rect::from_min_size(Pos2::new(40.0, 40.0), Vec2::new(60.0, 24.0)), Some(ActionRank::Primary)));
        meta_ov.record(mk("toolbar.b", "button", Rect::from_min_size(Pos2::new(88.0, 40.0), Vec2::new(60.0, 24.0)), Some(ActionRank::Primary)));
        assert_eq!(check_clickable_partial_non_overlap(&meta_ov).len(), 1);
        assert_eq!(check_single_primary_per_region(&meta_ov).len(), 1);

        // 2. WCAG 2.5.8 catches undersized stacked 20pt controls with 0pt vertical gap, while
        // passing spaced 20pt controls and scroll-clipped 24pt list slices.
        let mut meta_sz = FrameInspectMeta::new();
        meta_sz.record(mk("grid.super", "button", Rect::from_min_size(Pos2::new(100.0, 40.0), Vec2::new(120.0, 20.0)), None));
        meta_sz.record(mk("grid.title", "button", Rect::from_min_size(Pos2::new(100.0, 60.0), Vec2::new(120.0, 24.0)), None));
        assert_eq!(check_wcag_258_target_size(&meta_sz).len(), 1);

        let mut meta_ok = FrameInspectMeta::new();
        meta_ok.record(mk("status.a", "button", Rect::from_min_size(Pos2::new(10.0, 390.0), Vec2::new(22.0, 20.0)), None));
        meta_ok.record(mk("status.b", "button", Rect::from_min_size(Pos2::new(36.0, 390.0), Vec2::new(22.0, 20.0)), None));
        let mut clipped_row = mk("list.row", "option", Rect::from_min_size(Pos2::new(10.0, 200.0), Vec2::new(200.0, 12.0)), None);
        clipped_row.unclipped_rect = Rect::from_min_size(Pos2::new(10.0, 200.0), Vec2::new(200.0, 28.0));
        meta_ok.record(clipped_row);
        assert!(check_wcag_258_target_size(&meta_ok).is_empty());

        let tight_budget = RegionBudgets { status_footer: 1, ..RegionBudgets::CANONICAL };
        assert_eq!(check_region_control_budgets(&meta_ok, &tight_budget).len(), 1);
    }

    #[test]
    fn r20_16_popup_geometry_invariants_catch_all_five_defect_classes_and_pass_clean_menus() {
        use super::{FrameInspectMeta, RenderedTextRun, check_popup_geometry_invariants, check_popup_two_frame_stability};
        use egui::{Pos2, Rect, Vec2};
        use serde_json::json;

        let vp = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let mk_node = |id: &str, role: &str, rect: Rect, z: ZLayer, ellip: bool, val: Option<serde_json::Value>| FrameInspectNodeMeta {
            egui_id: egui::Id::unique(id),
            accesskit_id: egui::Id::unique(id).accesskit_id(),
            widget_id: String::from(id),
            role: String::from(role),
            label: String::from(id),
            command_id: None,
            value: val,
            enabled: true,
            disabled_reason: None,
            unclipped_rect: rect,
            clipped_rect: rect.intersect(vp),
            z_layer: z,
            ellipsized: ellip,
            full_label: ellip.then(|| String::from(id)),
            action_rank: None,
        };
        let mk_run =
            |text: &str, rect: Rect| RenderedTextRun { full_text: String::from(text), ellipsized: false, rows: 1, text_rect: rect, clip_rect: rect };

        // Clean baseline dropdown attached 4pt below trigger with uniform rows, tight width, no ellipsis.
        let trigger_r = Rect::from_min_size(Pos2::new(620.0, 12.0), Vec2::new(60.0, 24.0));
        let popup_r = Rect::from_min_size(Pos2::new(520.0, 40.0), Vec2::new(160.0, 62.0));
        let row0 = Rect::from_min_size(Pos2::new(526.0, 46.0), Vec2::new(148.0, 24.0));
        let row1 = Rect::from_min_size(Pos2::new(526.0, 72.0), Vec2::new(148.0, 24.0));
        let mut clean_meta = FrameInspectMeta::new();
        clean_meta.record(mk_node("toolbar.split", "button", trigger_r, ZLayer::Workspace, false, None));
        clean_meta.record(mk_node(
            "popup.toolbar.split",
            "menu",
            popup_r,
            ZLayer::DropdownMenu,
            false,
            Some(json!({ "open": true, "anchor_rect": [trigger_r.min.x, trigger_r.min.y, trigger_r.max.x, trigger_r.max.y] })),
        ));
        clean_meta.record(mk_node("toolbar.split.preset.a", "button", row0, ZLayer::DropdownMenu, false, None));
        clean_meta.record(mk_node("toolbar.split.preset.b", "button", row1, ZLayer::DropdownMenu, false, None));
        let clean_runs = vec![
            mk_run("Single Pane", Rect::from_min_size(Pos2::new(534.0, 52.0), Vec2::new(82.0, 12.0))),
            mk_run("Data + Graph", Rect::from_min_size(Pos2::new(534.0, 78.0), Vec2::new(92.0, 12.0))),
        ];
        assert!(check_popup_geometry_invariants(&clean_meta, &clean_runs, vp).is_empty());
        assert!(check_popup_two_frame_stability("popup.toolbar.split", popup_r, popup_r).is_none());

        // Invariant 1a + 1b: runaway width bloat (> max(60 + 96, 180) = 180) and bottom dead space (> 24 pt).
        let bloated_r = Rect::from_min_size(Pos2::new(100.0, 40.0), Vec2::new(420.0, 140.0));
        let mut bloat_meta = FrameInspectMeta::new();
        bloat_meta.record(mk_node("popup.bloated", "menu", bloated_r, ZLayer::ContextMenu, false, None));
        bloat_meta.record(mk_node(
            "ctx.short",
            "menuitem",
            Rect::from_min_size(Pos2::new(106.0, 46.0), Vec2::new(408.0, 24.0)),
            ZLayer::ContextMenu,
            false,
            None,
        ));
        let bloat_runs = vec![mk_run("Copy", Rect::from_min_size(Pos2::new(114.0, 52.0), Vec2::new(40.0, 12.0)))];
        let v1 = check_popup_geometry_invariants(&bloat_meta, &bloat_runs, vp);
        assert!(v1.iter().any(|v| v.check == "popup_width_bloat"), "expected width bloat: {v1:?}");
        assert!(v1.iter().any(|v| v.check == "popup_bottom_dead_space"), "expected dead space: {v1:?}");

        // Invariant 2: needless ellipsization while popup_w < viewport_w - 48.
        let mut ellip_meta = FrameInspectMeta::new();
        ellip_meta.record(mk_node(
            "popup.ellip",
            "menu",
            Rect::from_min_size(Pos2::new(40.0, 40.0), Vec2::new(140.0, 36.0)),
            ZLayer::ContextMenu,
            false,
            None,
        ));
        ellip_meta.record(mk_node(
            "ctx.trunc",
            "menuitem",
            Rect::from_min_size(Pos2::new(46.0, 46.0), Vec2::new(128.0, 24.0)),
            ZLayer::ContextMenu,
            true,
            None,
        ));
        let v2 = check_popup_geometry_invariants(&ellip_meta, &[], vp);
        assert!(v2.iter().any(|v| v.check == "popup_needless_ellipsis"), "expected needless ellipsis: {v2:?}");

        // Invariant 3: child overflow + mismatched row widths (> 2 pt).
        let mut bad_rows = FrameInspectMeta::new();
        bad_rows.record(mk_node(
            "popup.rows",
            "menu",
            Rect::from_min_size(Pos2::new(40.0, 40.0), Vec2::new(150.0, 62.0)),
            ZLayer::ContextMenu,
            false,
            None,
        ));
        bad_rows.record(mk_node(
            "ctx.r0",
            "menuitem",
            Rect::from_min_size(Pos2::new(46.0, 46.0), Vec2::new(120.0, 24.0)),
            ZLayer::ContextMenu,
            false,
            None,
        ));
        bad_rows.record(mk_node(
            "ctx.r1",
            "menuitem",
            Rect::from_min_size(Pos2::new(46.0, 72.0), Vec2::new(170.0, 24.0)),
            ZLayer::ContextMenu,
            false,
            None,
        ));
        let v3 = check_popup_geometry_invariants(&bad_rows, &[], vp);
        assert!(v3.iter().any(|v| v.check == "popup_child_containment"), "expected containment violation: {v3:?}");
        assert!(v3.iter().any(|v| v.check == "popup_uniform_row_width"), "expected uniform row width violation: {v3:?}");

        // Invariant 4: off-viewport popup + detached trigger anchor (vertical gap > 12 pt & no horizontal overlap).
        let detached_r = Rect::from_min_size(Pos2::new(720.0, 120.0), Vec2::new(140.0, 36.0));
        let mut bad_anchor = FrameInspectMeta::new();
        bad_anchor.record(mk_node(
            "toolbar.trig",
            "button",
            Rect::from_min_size(Pos2::new(100.0, 10.0), Vec2::new(60.0, 24.0)),
            ZLayer::Workspace,
            false,
            None,
        ));
        bad_anchor.record(mk_node("popup.toolbar.trig", "menu", detached_r, ZLayer::DropdownMenu, false, None));
        let v4 = check_popup_geometry_invariants(&bad_anchor, &[], vp);
        assert!(v4.iter().any(|v| v.check == "popup_viewport_containment"), "expected viewport violation: {v4:?}");
        assert!(v4.iter().any(|v| v.check == "popup_anchor_vertical_attachment"), "expected vertical gap violation: {v4:?}");
        assert!(v4.iter().any(|v| v.check == "popup_anchor_horizontal_overlap"), "expected horizontal overlap violation: {v4:?}");

        // Invariant 5: two-frame size jump > 0.5 pt.
        let jumped = Rect::from_min_size(popup_r.min, popup_r.size() + Vec2::new(8.0, 0.0));
        let v5 = check_popup_two_frame_stability("popup.toolbar.split", popup_r, jumped);
        assert!(v5.is_some_and(|v| v.check == "popup_two_frame_stability"));
    }

    #[test]
    fn r20_15_button_trailing_ellipsis_guardrail_rejects_dots_and_allows_truncation_overflow_and_progress() {
        use super::{FrameInspectMeta, check_button_no_trailing_ellipsis};
        use egui::{Pos2, Rect, Vec2};

        let r = Rect::from_min_size(Pos2::new(10.0, 10.0), Vec2::new(120.0, 28.0));
        let mk_entry = |id: &str, role: &str, label: &str, command_id: Option<&str>, ellipsized: bool| FrameInspectNodeMeta {
            egui_id: egui::Id::unique(id),
            accesskit_id: egui::Id::unique(id).accesskit_id(),
            widget_id: String::from(id),
            role: String::from(role),
            label: String::from(label),
            command_id: command_id.map(String::from),
            value: None,
            enabled: true,
            disabled_reason: None,
            unclipped_rect: r,
            clipped_rect: r,
            z_layer: ZLayer::Workspace,
            ellipsized,
            full_label: ellipsized.then(|| String::from(label)),
            action_rank: None,
        };

        // Positive cases: clean action labels, dialog-opening commands with Unicode `…`,
        // runtime truncation, overflow indicators, and active progress copy.
        let mut clean = FrameInspectMeta::new();
        clean.record(mk_entry("btn.format", "button", "Format Graph", None, false));
        clean.record(mk_entry("menu.open", "menuitem", "Open…", Some("project.open"), false));
        clean.record(mk_entry("btn.export", "button", "Export Figure…", Some("ui.export.figure.open"), false));
        clean.record(mk_entry("menu.save_as", "menuitem", "Save As…", Some("file.save_as"), false));
        clean.record(mk_entry("btn.trunc", "button", "Long Sheet Name…", None, true));
        clean.record(mk_entry("toolbar.overflow", "button", "⋯", None, false));
        clean.record(mk_entry("results.overflow", "button", "⋯ +4", None, false));
        clean.record(mk_entry("prefs.shortcuts.capture", "button", "Listening…", None, false));
        clean.record(mk_entry("pw.solve", "button", "Solving…", None, false));
        clean.record(mk_entry("input.search", "textbox", "Search...", None, false));
        assert!(check_button_no_trailing_ellipsis(&clean).is_empty());

        // Negative cases: spurious Unicode `…` on non-dialog controls, or ASCII `...` anywhere (even on dialog commands).
        let mut bad = FrameInspectMeta::new();
        bad.record(mk_entry("btn.bad_unicode", "button", "Format Graph…", None, false));
        bad.record(mk_entry("menu.bad_immediate", "menuitem", "Save…", Some("project.save"), false));
        bad.record(mk_entry("btn.bad_ascii", "Button", "Analyze...", Some("ui.analyze.open"), false));
        bad.record(mk_entry("menu.bad_ascii", "menuitem", "Save As...", Some("file.save_as"), false));
        let violations = check_button_no_trailing_ellipsis(&bad);
        assert_eq!(violations.len(), 4);
        assert!(violations.iter().all(|v| v.check == "button_trailing_ellipsis"));

        // Integrated driver pass: verify_egui_frame_parity catches a spurious `…` on a non-dialog button
        // while allowing `…` on a dialog-opening button.
        let driver = EguiHumanPathDriver::new((), ViewportMetrics::new(640.0, 420.0, 1.0), |ui, meta, _| {
            egui::CentralPanel::default().show(ui, |ui| {
                let good_btn = ui.button("Export Figure…");
                meta.record_response(
                    ui,
                    &good_btn,
                    FrameInspectEntryInput {
                        widget_id: "btn.good_dialog",
                        role: "button",
                        label: "Export Figure…",
                        command_id: Some("ui.export.figure.open"),
                        value: None,
                        enabled: true,
                        disabled_reason: None,
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                let bad_btn = ui.button("Format Graph…");
                meta.record_response(
                    ui,
                    &bad_btn,
                    FrameInspectEntryInput {
                        widget_id: "btn.bad_rendered",
                        role: "button",
                        label: "Format Graph…",
                        command_id: Some("ui.inspector.open"),
                        value: None,
                        enabled: true,
                        disabled_reason: None,
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
            });
        });
        let report = driver.verify_pixel_to_hit_box_parity();
        assert!(
            !report.violations.iter().any(|v| v.widget_id == "btn.good_dialog"),
            "dialog-opening button ending in `…` must be allowed: {:?}",
            report.violations
        );
        assert!(
            report.violations.iter().any(|v| v.check == "button_trailing_ellipsis" && v.widget_id == "btn.bad_rendered"),
            "verify_egui_frame_parity must fail on spurious trailing `…`: {:?}",
            report.violations
        );
    }

    #[test]
    fn v5_7_toolbar_ellipsis_gate_rejects_truncated_toolbar_label_and_accepts_wrapped_label() {
        use super::{FrameInspectMeta, check_toolbar_labels_never_truncate};

        let mut clean = FrameInspectMeta::default();
        let rect = egui::Rect::from_min_size(egui::Pos2::new(12.0, 32.0), egui::Vec2::new(72.0, 54.0));
        clean.record(FrameInspectNodeMeta {
            egui_id: egui::Id::unique("tb.clean"),
            accesskit_id: egui::accesskit::NodeId(10),
            widget_id: String::from("toolbar.export_figure"),
            role: String::from("button"),
            label: String::from("Export Figure…"),
            command_id: Some(String::from("ui.export.figure.open")),
            value: None,
            enabled: true,
            disabled_reason: None,
            unclipped_rect: rect,
            clipped_rect: rect,
            z_layer: ZLayer::Workspace,
            ellipsized: false,
            full_label: None,
            action_rank: None,
        });
        use crate::egui_shell::driver::RenderedTextRun;
        let wrapped = RenderedTextRun {
            full_text: String::from("Export Figure…"),
            ellipsized: false,
            rows: 2,
            text_rect: egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 22.0), egui::vec2(60.0, 32.0)),
            clip_rect: rect,
        };
        assert!(check_toolbar_labels_never_truncate(&clean, std::slice::from_ref(&wrapped)).is_empty());
        let overlong = RenderedTextRun { rows: 3, ..wrapped.clone() };
        assert_eq!(check_toolbar_labels_never_truncate(&clean, &[overlong]).len(), 1);
        let clipped = RenderedTextRun { clip_rect: rect.shrink(5.0), ..wrapped.clone() };
        assert_eq!(check_toolbar_labels_never_truncate(&clean, &[clipped]).len(), 1);
        let menu_overlay =
            RenderedTextRun { text_rect: wrapped.text_rect.translate(egui::vec2(12.0, 0.0)), clip_rect: rect.expand(12.0), ..wrapped.clone() };
        assert!(check_toolbar_labels_never_truncate(&clean, &[wrapped, menu_overlay]).is_empty());

        let mut bad = FrameInspectMeta::default();
        bad.record(FrameInspectNodeMeta {
            egui_id: egui::Id::unique("tb.bad"),
            accesskit_id: egui::accesskit::NodeId(11),
            widget_id: String::from("toolbar.export_figure"),
            role: String::from("button"),
            label: String::from("Export Figure…"),
            command_id: Some(String::from("ui.export.figure.open")),
            value: None,
            enabled: true,
            disabled_reason: None,
            unclipped_rect: rect,
            clipped_rect: rect,
            z_layer: ZLayer::Workspace,
            ellipsized: true,
            full_label: Some(String::from("Export Figure…")),
            action_rank: None,
        });
        let v = check_toolbar_labels_never_truncate(&bad, &[]);
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].check, "toolbar_label_truncated");
    }
}
