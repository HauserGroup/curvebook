//! Shared per-frame render context (`ShellRenderCtx<'a>`) for `egui_shell` surfaces.
//!
//! Bundles the five parameters threaded through nearly every `egui_shell` render function
//! (`app`, `tokens`, `meta`, `intents`, `z_layer`) while keeping `ui: &mut egui::Ui` outside
//! so nested `egui` closures require zero reborrow boilerplate.

use egui::Ui;

use crate::UiApp;
use crate::inspect::ZLayer;

use super::form_ctx::FormCtx;
use super::{FrameInspectMeta, PendingUiIntents, Tokens};

/// Shared per-frame render context for `egui_shell` panes, inspectors, and modals.
pub(in crate::egui_shell) struct ShellRenderCtx<'a> {
    pub app: &'a UiApp,
    pub tokens: &'a Tokens,
    pub meta: &'a mut FrameInspectMeta,
    pub intents: &'a mut PendingUiIntents,
    pub z_layer: ZLayer,
}

impl<'a> ShellRenderCtx<'a> {
    /// Construct a new [`ShellRenderCtx`] for a given [`ZLayer`].
    #[must_use]
    pub(in crate::egui_shell) fn new(
        app: &'a UiApp,
        tokens: &'a Tokens,
        meta: &'a mut FrameInspectMeta,
        intents: &'a mut PendingUiIntents,
        z_layer: ZLayer,
    ) -> Self {
        Self { app, tokens, meta, intents, z_layer }
    }

    /// Reborrow this context with a shorter lifetime for passing into helper calls.
    #[allow(dead_code)]
    #[must_use]
    pub(in crate::egui_shell) fn reborrow(&mut self) -> ShellRenderCtx<'_> {
        ShellRenderCtx { app: self.app, tokens: self.tokens, meta: self.meta, intents: self.intents, z_layer: self.z_layer }
    }

    /// Open a scoped [`FormCtx`] bound to `ui` using this context's tokens, inspection metadata, and z-layer.
    #[allow(dead_code)]
    #[must_use]
    pub(in crate::egui_shell) fn form<'u>(&'u mut self, ui: &'u mut Ui) -> FormCtx<'u> {
        FormCtx::new(ui, self.tokens, self.meta, self.z_layer)
    }

    /// Open a scoped [`FormCtx`] alongside a disjoint mutable borrow of `self.intents`.
    #[must_use]
    pub(in crate::egui_shell) fn split_form<'u>(&'u mut self, ui: &'u mut Ui) -> (FormCtx<'u>, &'u mut PendingUiIntents) {
        (FormCtx::new(ui, self.tokens, self.meta, self.z_layer), self.intents)
    }
}
