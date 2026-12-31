//! Two-frame [`egui::Plugin`] garbage collector for transient per-widget `egui` memory and textures.
//!
//! Widgets that allocate per-ID transient state (e.g. `ctx.data_mut`, cached textures, or hover
//! buffers) register a cleanup closure via [`EguiMemoryGc::keep_alive`] or [`keep_alive_in_ctx`]
//! each frame they are rendered. When an ID is seen on frame *N* and omitted on frame *N + 1*,
//! its cleanup closure runs automatically at the end of frame *N + 1* (`Plugin::on_end_pass`).
//! Re-registering the ID on frame *N + 1* cancels the pending cleanup from frame *N*.

use std::any::TypeId;
use std::collections::HashMap;
use std::fmt;

type CleanupFn = Box<dyn FnOnce(&egui::Context) + Send + Sync + 'static>;
type GcKey = (egui::Id, TypeId);

/// Two-frame `egui::Plugin` that sweeps cleanup callbacks for widget `(Id, TypeId)` entries not
/// seen on the current committed (non-discarded) frame.
#[derive(Default)]
pub struct EguiMemoryGc {
    seen_this_frame: HashMap<GcKey, CleanupFn>,
    pending_cleanup: HashMap<GcKey, CleanupFn>,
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

    /// Mark `(id, TypeId::of::<T>())` as alive for the current frame and associate `cleanup` to run
    /// if omitted on the following committed frame.
    ///
    /// Cancels any pending cleanup queued for the same `(id, TypeId::of::<T>())` from the previous
    /// frame without colliding with other types stored under the same `egui::Id`.
    pub fn keep_alive_typed<T: 'static>(&mut self, id: egui::Id, cleanup: impl FnOnce(&egui::Context) + Send + Sync + 'static) {
        let key = (id, TypeId::of::<T>());
        self.pending_cleanup.remove(&key);
        self.seen_this_frame.insert(key, Box::new(cleanup));
    }

    /// Mark `id` (under the untyped `()` key bucket) as alive for the current frame and associate
    /// `cleanup` to run if `id` is omitted on the following frame.
    ///
    /// Cancels any pending cleanup queued for `id` from the previous frame.
    pub fn keep_alive(&mut self, id: egui::Id, cleanup: impl FnOnce(&egui::Context) + Send + Sync + 'static) {
        self.keep_alive_typed::<()>(id, cleanup);
    }

    /// Number of entries marked alive during the current frame.
    #[must_use]
    pub fn seen_count(&self) -> usize {
        self.seen_this_frame.len()
    }

    /// Number of entries queued for cleanup if omitted on the current frame.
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
        let ctx = ui.ctx();
        if ctx.will_discard() {
            return;
        }
        let stale = std::mem::take(&mut self.pending_cleanup);
        self.pending_cleanup = std::mem::take(&mut self.seen_this_frame);
        for cleanup in stale.into_values() {
            cleanup(ctx);
        }
    }
}

/// Install [`EguiMemoryGc`] on `ctx` if absent and register `(id, TypeId::of::<T>())` as alive for
/// the current frame.
pub fn keep_alive_in_ctx_typed<T: 'static>(ctx: &egui::Context, id: egui::Id, cleanup: impl FnOnce(&egui::Context) + Send + Sync + 'static) {
    EguiMemoryGc::ensure_registered(ctx);
    let _ = ctx.with_plugin(|gc: &mut EguiMemoryGc| {
        gc.keep_alive_typed::<T>(id, cleanup);
    });
}

/// Install [`EguiMemoryGc`] on `ctx` if absent and register `id` as alive for the current frame.
pub fn keep_alive_in_ctx(ctx: &egui::Context, id: egui::Id, cleanup: impl FnOnce(&egui::Context) + Send + Sync + 'static) {
    keep_alive_in_ctx_typed::<()>(ctx, id, cleanup);
}

/// Keep an existing temporary `T` entry in `ctx` alive for the current frame, scheduling
/// automatic removal via [`EguiMemoryGc`] if omitted on the following frame.
pub fn keep_alive_temp<T: Clone + Send + Sync + 'static>(ctx: &egui::Context, id: egui::Id) {
    keep_alive_in_ctx_typed::<T>(ctx, id, move |c| {
        c.data_mut(|d| {
            d.remove::<T>(id);
        });
    });
}

/// Insert `val` into `ctx`'s temporary per-ID storage and register a [`EguiMemoryGc`] cleanup
/// closure that removes `(id, TypeId::of::<T>())` if it is not kept alive on the next frame.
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

    #[test]
    fn same_id_different_types_do_not_collide_and_evict_independently() {
        #[derive(Clone, Debug, PartialEq, Eq)]
        struct CacheA(u32);
        #[derive(Clone, Debug, PartialEq, Eq)]
        struct CacheB(String);

        let ctx = egui::Context::default();
        EguiMemoryGc::ensure_registered(&ctx);
        let shared_id = egui::Id::unique("gc_shared_id_multi_type");

        // Frame 1: insert two distinct types under the exact same egui::Id.
        run_frame(&ctx, |ui| {
            insert_temp_gc(ui.ctx(), shared_id, CacheA(7));
            insert_temp_gc(ui.ctx(), shared_id, CacheB(String::from("hello")));
        });
        assert_eq!(ctx.data(|d| d.get_temp::<CacheA>(shared_id)), Some(CacheA(7)));
        assert_eq!(ctx.data(|d| d.get_temp::<CacheB>(shared_id)), Some(CacheB(String::from("hello"))));

        // Frame 2: keep only CacheA alive -> CacheB must be evicted while CacheA survives.
        run_frame(&ctx, |ui| {
            keep_alive_temp::<CacheA>(ui.ctx(), shared_id);
        });
        assert_eq!(ctx.data(|d| d.get_temp::<CacheA>(shared_id)), Some(CacheA(7)));
        assert_eq!(ctx.data(|d| d.get_temp::<CacheB>(shared_id)), None);

        // Frame 3: omit both -> CacheA is also evicted (neither type leaks).
        run_frame(&ctx, |_ui| {});
        assert_eq!(ctx.data(|d| d.get_temp::<CacheA>(shared_id)), None);
        assert_eq!(ctx.data(|d| d.get_temp::<CacheB>(shared_id)), None);
    }

    #[test]
    fn discarded_sizing_pass_preserves_pending_entries_until_committed_pass() {
        let ctx = egui::Context::default();
        EguiMemoryGc::ensure_registered(&ctx);
        let id = egui::Id::unique("gc_discarded_pass_test");

        // Frame 1: insert entry on a normal committed pass.
        run_frame(&ctx, |ui| {
            insert_temp_gc(ui.ctx(), id, 123u64);
        });
        assert_eq!(ctx.data(|d| d.get_temp::<u64>(id)), Some(123));

        // Frame 2: multi-pass frame where pass 0 is discarded without rendering the widget, and
        // pass 1 (the committed pass) renders and keeps `id` alive. Pass 0 must NOT evict `id`.
        let mut pass = 0usize;
        run_frame(&ctx, |ui| {
            if pass == 0 {
                ui.ctx().request_discard("simulated sizing pass");
            } else {
                assert_eq!(ui.ctx().data(|d| d.get_temp::<u64>(id)), Some(123), "discarded pass must not evict entry before real pass");
                keep_alive_temp::<u64>(ui.ctx(), id);
            }
            pass += 1;
        });
        assert!(pass >= 2, "expected multi-pass frame");
        assert_eq!(ctx.data(|d| d.get_temp::<u64>(id)), Some(123));

        // Frame 3: omitted on both a discarded pass and the committed pass -> evicted cleanly.
        let mut pass3 = 0usize;
        run_frame(&ctx, |ui| {
            if pass3 == 0 {
                ui.ctx().request_discard("simulated sizing pass");
            }
            pass3 += 1;
        });
        assert_eq!(ctx.data(|d| d.get_temp::<u64>(id)), None);
    }
}
