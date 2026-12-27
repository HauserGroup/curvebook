//! Two-frame [`egui::Plugin`] garbage collector for transient per-widget `egui` memory and textures.
//!
//! Widgets that allocate per-ID transient state (e.g. `ctx.data_mut`, cached textures, or hover
//! buffers) register a cleanup closure via [`EguiMemoryGc::keep_alive`] or [`keep_alive_in_ctx`]
//! each frame they are rendered. When an ID is seen on frame *N* and omitted on frame *N + 1*,
//! its cleanup closure runs automatically at the end of frame *N + 1* (`Plugin::on_end_pass`).
//! Re-registering the ID on frame *N + 1* cancels the pending cleanup from frame *N*.

use std::collections::HashMap;
use std::fmt;

type CleanupFn = Box<dyn FnOnce(&egui::Context) + Send + Sync + 'static>;

/// Two-frame `egui::Plugin` that sweeps cleanup callbacks for widget IDs not seen on the
/// current frame.
#[derive(Default)]
pub struct EguiMemoryGc {
    seen_this_frame: HashMap<egui::Id, CleanupFn>,
    pending_cleanup: HashMap<egui::Id, CleanupFn>,
}

impl fmt::Debug for EguiMemoryGc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EguiMemoryGc")
            .field("seen_this_frame_len", &self.seen_this_frame.len())
            .field("pending_cleanup_len", &self.pending_cleanup.len())
            .finish()
    }
}

impl EguiMemoryGc {
    /// Create an empty [`EguiMemoryGc`] plugin.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Idempotently register [`EguiMemoryGc`] on `ctx` if not already installed.
    pub fn ensure_registered(ctx: &egui::Context) {
        if ctx.plugin_opt::<Self>().is_none() {
            ctx.add_plugin(Self::default());
        }
    }

    /// Mark `id` as alive for the current frame and associate `cleanup` to run if `id` is
    /// omitted on the following frame.
    ///
    /// Cancels any pending cleanup queued for `id` from the previous frame.
    pub fn keep_alive(&mut self, id: egui::Id, cleanup: impl FnOnce(&egui::Context) + Send + Sync + 'static) {
        self.pending_cleanup.remove(&id);
        self.seen_this_frame.insert(id, Box::new(cleanup));
    }

    /// Number of IDs marked alive during the current frame.
    #[must_use]
    pub fn seen_count(&self) -> usize {
        self.seen_this_frame.len()
    }

    /// Number of IDs queued for cleanup if omitted on the current frame.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending_cleanup.len()
    }
}

impl egui::Plugin for EguiMemoryGc {
    fn debug_name(&self) -> &'static str {
        "curvebook_egui_memory_gc"
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let stale = std::mem::take(&mut self.pending_cleanup);
        self.pending_cleanup = std::mem::take(&mut self.seen_this_frame);
        let ctx = ui.ctx();
        for cleanup in stale.into_values() {
            cleanup(ctx);
        }
    }
}

/// Install [`EguiMemoryGc`] on `ctx` if absent and register `id` as alive for the current frame.
pub fn keep_alive_in_ctx(ctx: &egui::Context, id: egui::Id, cleanup: impl FnOnce(&egui::Context) + Send + Sync + 'static) {
    EguiMemoryGc::ensure_registered(ctx);
    let _ = ctx.with_plugin(|gc: &mut EguiMemoryGc| {
        gc.keep_alive(id, cleanup);
    });
}

/// Keep an existing temporary `T` entry in `ctx` alive for the current frame, scheduling
/// automatic removal via [`EguiMemoryGc`] if omitted on the following frame.
pub fn keep_alive_temp<T: Clone + Send + Sync + 'static>(ctx: &egui::Context, id: egui::Id) {
    keep_alive_in_ctx(ctx, id, move |c| {
        c.data_mut(|d| {
            d.remove::<T>(id);
        });
    });
}

/// Insert `val` into `ctx`'s temporary per-ID storage and register a [`EguiMemoryGc`] cleanup
/// closure that removes `id` if it is not kept alive on the next frame.
pub fn insert_temp_gc<T: Clone + Send + Sync + 'static>(ctx: &egui::Context, id: egui::Id, val: T) {
    ctx.data_mut(|d| d.insert_temp(id, val));
    keep_alive_temp::<T>(ctx, id);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::{EguiMemoryGc, insert_temp_gc, keep_alive_in_ctx, keep_alive_temp};
    use crate::tokens::Tokens;

    fn run_frame(ctx: &egui::Context, f: impl FnMut(&mut egui::Ui)) {
        let mut out = ctx.run_ui(egui::RawInput::default(), f);
        out.textures_delta.clear();
    }

    #[test]
    fn omitted_id_runs_cleanup_at_end_of_frame_two() {
        let ctx = egui::Context::default();
        EguiMemoryGc::ensure_registered(&ctx);
        let id = egui::Id::unique("gc_omitted_test");
        let calls = Arc::new(AtomicUsize::new(0));

        // Frame 1: register ID and store temp data in ctx.
        run_frame(&ctx, |ui| {
            let calls_f1 = Arc::clone(&calls);
            ui.ctx().data_mut(|d| d.insert_temp(id, 42u32));
            keep_alive_in_ctx(ui.ctx(), id, move |c| {
                calls_f1.fetch_add(1, Ordering::SeqCst);
                c.data_mut(|d| d.remove::<u32>(id));
            });
        });
        assert_eq!(calls.load(Ordering::SeqCst), 0, "cleanup must not run on frame 1");
        assert_eq!(ctx.data(|d| d.get_temp::<u32>(id)), Some(42));

        // Frame 2: omit ID -> cleanup runs at end of frame 2.
        run_frame(&ctx, |_ui| {});
        assert_eq!(calls.load(Ordering::SeqCst), 1, "cleanup must run at end of frame 2");
        assert_eq!(ctx.data(|d| d.get_temp::<u32>(id)), None);

        // Frame 3: cleanup must not run a second time.
        run_frame(&ctx, |_ui| {});
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn id_seen_on_frames_one_and_two_is_not_cleaned_up() {
        let ctx = egui::Context::default();
        EguiMemoryGc::ensure_registered(&ctx);
        let id = egui::Id::unique("gc_alive_test");
        let calls = Arc::new(AtomicUsize::new(0));

        run_frame(&ctx, |ui| {
            let calls_f1 = Arc::clone(&calls);
            keep_alive_in_ctx(ui.ctx(), id, move |_| {
                calls_f1.fetch_add(1, Ordering::SeqCst);
            });
        });
        assert_eq!(calls.load(Ordering::SeqCst), 0);

        run_frame(&ctx, |ui| {
            let calls_f2 = Arc::clone(&calls);
            keep_alive_in_ctx(ui.ctx(), id, move |_| {
                calls_f2.fetch_add(1, Ordering::SeqCst);
            });
        });
        assert_eq!(calls.load(Ordering::SeqCst), 0, "ID seen on frames 1 & 2 must not be cleaned up");
    }

    #[test]
    fn reregistering_on_frame_two_cancels_pending_cleanup_from_frame_one() {
        let ctx = egui::Context::default();
        EguiMemoryGc::ensure_registered(&ctx);
        let id = egui::Id::unique("gc_reregister_test");
        let f1_calls = Arc::new(AtomicUsize::new(0));
        let f2_calls = Arc::new(AtomicUsize::new(0));

        run_frame(&ctx, |ui| {
            let f1_clone = Arc::clone(&f1_calls);
            keep_alive_in_ctx(ui.ctx(), id, move |_| {
                f1_clone.fetch_add(1, Ordering::SeqCst);
            });
        });
        assert_eq!(f1_calls.load(Ordering::SeqCst), 0);

        // Re-register with a fresh cleanup closure on frame 2; frame 1's closure must be cancelled.
        run_frame(&ctx, |ui| {
            let f2_clone = Arc::clone(&f2_calls);
            keep_alive_in_ctx(ui.ctx(), id, move |_| {
                f2_clone.fetch_add(1, Ordering::SeqCst);
            });
        });
        assert_eq!(f1_calls.load(Ordering::SeqCst), 0, "frame 1 cleanup must be cancelled");
        assert_eq!(f2_calls.load(Ordering::SeqCst), 0, "frame 2 cleanup must not run until frame 3");

        // Omit on frame 3 -> only frame 2's cleanup runs.
        run_frame(&ctx, |_ui| {});
        assert_eq!(f1_calls.load(Ordering::SeqCst), 0, "cancelled frame 1 cleanup must never run");
        assert_eq!(f2_calls.load(Ordering::SeqCst), 1, "frame 2 cleanup must run when omitted on frame 3");
    }

    #[test]
    fn keep_alive_in_ctx_installs_plugin_on_demand() {
        let ctx = egui::Context::default();
        assert!(ctx.plugin_opt::<EguiMemoryGc>().is_none());
        let id = egui::Id::unique("gc_lazy_install");
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_c = Arc::clone(&calls);
        keep_alive_in_ctx(&ctx, id, move |_| {
            calls_c.fetch_add(1, Ordering::SeqCst);
        });
        assert!(ctx.plugin_opt::<EguiMemoryGc>().is_some());
        // Pass 1 moves `id` from `seen_this_frame` to `pending_cleanup`; pass 2 runs cleanup.
        run_frame(&ctx, |_ui| {});
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        run_frame(&ctx, |_ui| {});
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn apply_theme_to_ctx_registers_memory_gc_idempotently() {
        let ctx = egui::Context::default();
        assert!(ctx.plugin_opt::<EguiMemoryGc>().is_none());
        let tokens = Tokens::default();
        tokens.apply_theme_to_ctx(&ctx);
        assert!(ctx.plugin_opt::<EguiMemoryGc>().is_some());
        // Second call is idempotent and does not reset state.
        let id = egui::Id::unique("gc_idempotent_theme");
        let calls = Arc::new(AtomicUsize::new(0));
        run_frame(&ctx, |ui| {
            let calls_c = Arc::clone(&calls);
            tokens.apply_theme_to_ctx(ui.ctx());
            keep_alive_in_ctx(ui.ctx(), id, move |_| {
                calls_c.fetch_add(1, Ordering::SeqCst);
            });
        });
        run_frame(&ctx, |ui| {
            tokens.apply_theme_to_ctx(ui.ctx());
        });
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn insert_temp_gc_and_keep_alive_temp_evict_non_default_values_on_omission() {
        #[derive(Clone, Debug, PartialEq, Eq)]
        struct NonDefaultCache(u64);

        let ctx = egui::Context::default();
        let id = egui::Id::unique("gc_insert_temp_gc_test");

        // Frame 1: insert via insert_temp_gc (no Default impl required).
        run_frame(&ctx, |ui| {
            insert_temp_gc(ui.ctx(), id, NonDefaultCache(99));
        });
        assert_eq!(ctx.data(|d| d.get_temp::<NonDefaultCache>(id)), Some(NonDefaultCache(99)));

        // Frame 2: keep alive without reinserting -> value survives.
        run_frame(&ctx, |ui| {
            keep_alive_temp::<NonDefaultCache>(ui.ctx(), id);
        });
        assert_eq!(ctx.data(|d| d.get_temp::<NonDefaultCache>(id)), Some(NonDefaultCache(99)));

        // Frame 3: omit -> evicted at end of frame 3.
        run_frame(&ctx, |_ui| {});
        assert_eq!(ctx.data(|d| d.get_temp::<NonDefaultCache>(id)), None);
    }
}
