//! Shared headless `egui` unit-test harness for `egui_shell` tests.

use std::time::Duration;

use super::{FrameInspectMeta, PendingUiIntents, Tokens};

/// Result of a single headless `egui` frame executed through [`EguiUnitHarness`].
pub(crate) struct FrameResult<R> {
    pub value: R,
    pub meta: FrameInspectMeta,
    pub intents: PendingUiIntents,
    pub shapes: Vec<egui::epaint::ClippedShape>,
    pub repaint_delay: Option<Duration>,
    pub accesskit_update: Option<egui::accesskit::TreeUpdate>,
}

impl<R> FrameResult<R> {
    /// Collect all painted text strings from [`Self::shapes`].
    #[must_use]
    pub(crate) fn texts(&self) -> Vec<String> {
        collect_shape_texts(&self.shapes)
    }

    /// Count how many painted text shapes contain `needle`.
    #[must_use]
    pub(crate) fn count_text(&self, needle: &str) -> usize {
        count_shape_text(&self.shapes, needle)
    }
}

/// Lightweight headless `egui::Context` wrapper for unit-testing `egui_shell` views and modals.
pub(crate) struct EguiUnitHarness {
    pub ctx: egui::Context,
    pub tokens: Tokens,
    pub viewport: egui::Vec2,
}

impl EguiUnitHarness {
    /// Create a harness with default [`Tokens`] and a `(width, height)` logical-point viewport.
    #[must_use]
    pub(crate) fn new(width: f32, height: f32) -> Self {
        Self::with_tokens(width, height, Tokens::default())
    }

    /// Create a harness with explicit [`Tokens`] and a `(width, height)` logical-point viewport.
    #[must_use]
    pub(crate) fn with_tokens(width: f32, height: f32, tokens: Tokens) -> Self {
        Self { ctx: egui::Context::default(), tokens, viewport: egui::vec2(width, height) }
    }

    /// Apply [`Self::tokens`] to the `egui` style and install the cached default test fonts.
    #[must_use]
    pub(crate) fn with_fonts(self) -> Self {
        self.ctx.all_styles_mut(|s| self.tokens.configure_style(s));
        crate::egui_shell::fonts::install_default_egui_fonts_cached(&self.ctx);
        self
    }

    /// Build a default [`egui::RawInput`] sized to [`Self::viewport`].
    #[must_use]
    pub(crate) fn raw_input(&self) -> egui::RawInput {
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.viewport)), ..Default::default() }
    }

    /// Build an [`egui::RawInput`] sized to [`Self::viewport`] with explicit `time` and `events`.
    #[must_use]
    pub(crate) fn raw_input_at(&self, time: f64, events: Vec<egui::Event>) -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.viewport)),
            time: Some(time),
            events,
            ..Default::default()
        }
    }

    /// Build an [`egui::RawInput`] delivering a primary pointer move and press/release at `pos`.
    #[must_use]
    pub(crate) fn pointer_button_input(&self, pos: egui::Pos2, pressed: bool, time: f64) -> egui::RawInput {
        self.raw_input_at(
            time,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE },
            ],
        )
    }

    /// Execute one frame with [`Self::raw_input`], clearing `textures_delta`.
    pub(crate) fn run<R>(&self, f: impl FnMut(&mut egui::Ui, &Tokens, &mut FrameInspectMeta, &mut PendingUiIntents) -> R) -> FrameResult<R> {
        self.run_with_input(self.raw_input(), f)
    }

    /// Execute one frame with custom `input`, clearing `textures_delta`.
    pub(crate) fn run_with_input<R>(
        &self,
        input: egui::RawInput,
        mut f: impl FnMut(&mut egui::Ui, &Tokens, &mut FrameInspectMeta, &mut PendingUiIntents) -> R,
    ) -> FrameResult<R> {
        let mut meta = FrameInspectMeta::new();
        let mut intents = PendingUiIntents::new();
        let mut value: Option<R> = None;
        let mut out = self.ctx.run_ui(input, |ui| {
            meta.begin_pass(ui.ctx());
            value = Some(f(ui, &self.tokens, &mut meta, &mut intents));
        });
        let repaint_delay = out.viewport_output.get(&egui::ViewportId::ROOT).map(|v| v.repaint_delay);
        let accesskit_update = out.platform_output.accesskit_update.take();
        out.textures_delta.clear();
        FrameResult {
            value: value.expect("egui::Context::run_ui executes its closure at least once"),
            meta,
            intents,
            shapes: out.shapes,
            repaint_delay,
            accesskit_update,
        }
    }

    /// Focus `id` and seed its temporary `String` text buffer in `egui` memory.
    pub(crate) fn set_temp_text(&self, id: egui::Id, text: impl Into<String>) {
        self.ctx.memory_mut(|m| m.request_focus(id));
        self.ctx.data_mut(|d| d.insert_temp(id, text.into()));
    }
}

/// Collect all painted text strings from a slice of clipped shapes.
#[must_use]
pub(crate) fn collect_shape_texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<String> {
    fn collect_rec(shape: &egui::epaint::Shape, out: &mut Vec<String>) {
        match shape {
            egui::epaint::Shape::Text(t) => out.push(t.galley.text().to_owned()),
            egui::epaint::Shape::Vec(v) => {
                for child in v {
                    collect_rec(child, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for cs in shapes {
        collect_rec(&cs.shape, &mut out);
    }
    out
}

/// Count how many painted text shapes in `shapes` contain `needle`.
#[must_use]
pub(crate) fn count_shape_text(shapes: &[egui::epaint::ClippedShape], needle: &str) -> usize {
    fn count_rec(shape: &egui::epaint::Shape, needle: &str) -> usize {
        match shape {
            egui::epaint::Shape::Text(t) => usize::from(t.galley.text().contains(needle)),
            egui::epaint::Shape::Vec(v) => v.iter().map(|child| count_rec(child, needle)).sum(),
            _ => 0,
        }
    }
    shapes.iter().map(|cs| count_rec(&cs.shape, needle)).sum()
}
