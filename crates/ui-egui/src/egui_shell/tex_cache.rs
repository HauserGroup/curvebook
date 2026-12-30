//! Context-scoped bounded `egui::TextureHandle` cache.
//!
//! Each `egui::Context` is assigned a unique monotonic `u64` tag stored in its temporary data map
//! (`Id::new("cb.tex_cache.ctx_tag")`). Whenever a [`TexCache`] is accessed from a different
//! `egui::Context`, any handles allocated for the previous context are automatically evicted so
//! stale texture IDs can never be drawn into a new context (e.g., across multi-window or test
//! harness rebuilds).

use std::sync::atomic::{AtomicU64, Ordering};

use egui::{Context, Id, TextureHandle};

const CTX_TAG_ID_KEY: &str = "cb.tex_cache.ctx_tag";

static NEXT_CTX_TAG: AtomicU64 = AtomicU64::new(1);

/// Return the stable, process-unique tag for `ctx`, assigning one on first access.
#[must_use]
pub fn context_tag(ctx: &Context) -> u64 {
    let id = Id::unique(CTX_TAG_ID_KEY);
    ctx.data_mut(|d| {
        if let Some(tag) = d.get_temp::<u64>(id) {
            tag
        } else {
            let tag = NEXT_CTX_TAG.fetch_add(1, Ordering::Relaxed);
            d.insert_temp(id, tag);
            tag
        }
    })
}

/// Bounded texture cache scoped to a single `egui::Context`.
///
/// Accessing the cache with a different `egui::Context` automatically clears all previously
/// cached [`TextureHandle`]s before looking up or inserting.
#[derive(Clone)]
pub struct TexCache<K: Eq + PartialEq> {
    owner_tag: Option<u64>,
    capacity: usize,
    entries: Vec<(K, TextureHandle)>,
}

impl<K: Eq + PartialEq> Default for TexCache<K> {
    fn default() -> Self {
        Self::new(1)
    }
}

impl<K: Eq + PartialEq> TexCache<K> {
    /// Create an empty cache retaining at most `capacity` entries (clamped to at least `1`).
    #[must_use]
    pub fn new(capacity: usize) -> Self {
        Self { owner_tag: None, capacity: capacity.max(1), entries: Vec::new() }
    }

    fn sync_context(&mut self, ctx: &Context) {
        self.sync_context_tag(context_tag(ctx));
    }

    fn sync_context_tag(&mut self, tag: u64) {
        if self.owner_tag != Some(tag) {
            self.entries.clear();
            self.owner_tag = Some(tag);
        }
    }

    /// Look up `key` in `ctx`, evicting stale handles first if `ctx` differs from the owner.
    #[must_use]
    pub fn get(&mut self, ctx: &Context, key: &K) -> Option<TextureHandle> {
        self.sync_context(ctx);
        self.entries.iter().find(|(k, _)| k == key).map(|(_, tex)| tex.clone())
    }

    /// Look up `key` using a precomputed [`context_tag`] so callers can mutate the cache inside
    /// `ctx.data_mut` without nested context borrows.
    #[must_use]
    pub fn get_with_tag(&mut self, ctx_tag: u64, key: &K) -> Option<TextureHandle> {
        self.sync_context_tag(ctx_tag);
        self.entries.iter().find(|(k, _)| k == key).map(|(_, tex)| tex.clone())
    }

    /// Insert `(key, handle)` for `ctx`, replacing any existing entry for `key` and evicting the
    /// oldest entry when at capacity.
    pub fn insert(&mut self, ctx: &Context, key: K, handle: TextureHandle) {
        self.insert_with_tag(context_tag(ctx), key, handle);
    }

    /// Insert `(key, handle)` using a precomputed [`context_tag`] inside `ctx.data_mut`.
    pub fn insert_with_tag(&mut self, ctx_tag: u64, key: K, handle: TextureHandle) {
        self.sync_context_tag(ctx_tag);
        if let Some(pos) = self.entries.iter().position(|(k, _)| *k == key) {
            let _ = self.entries.try_remove(pos);
        } else {
            while self.entries.len() >= self.capacity {
                let _ = self.entries.try_remove(0);
            }
        }
        self.entries.push((key, handle));
    }

    /// Return the cached handle for `key` in `ctx`, or build and cache one via `make`.
    pub fn get_or_insert_with(&mut self, ctx: &Context, key: K, make: impl FnOnce() -> TextureHandle) -> TextureHandle {
        self.sync_context(ctx);
        if let Some((_, tex)) = self.entries.iter().find(|(k, _)| *k == key) {
            return tex.clone();
        }
        let tex = make();
        self.insert(ctx, key, tex.clone());
        tex
    }

    /// Number of currently cached handles.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Return `true` when no handles are currently cached.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Tag of the `egui::Context` that currently owns the cached handles, if any.
    #[must_use]
    pub fn owner_tag(&self) -> Option<u64> {
        self.owner_tag
    }

    /// Drop all cached handles while preserving the configured capacity.
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

#[cfg(test)]
mod tests {
    use egui::{Color32, ColorImage, TextureOptions};

    use super::*;

    fn load_solid(ctx: &Context, name: &str, color: Color32) -> TextureHandle {
        ctx.load_texture(name, ColorImage::filled([2, 2], color), TextureOptions::NEAREST)
    }

    #[test]
    fn context_tag_is_stable_per_context_and_distinct_across_contexts() {
        let ctx_a = Context::default();
        let ctx_b = Context::default();

        let tag_a1 = context_tag(&ctx_a);
        let tag_a2 = context_tag(&ctx_a);
        let tag_b = context_tag(&ctx_b);

        assert_eq!(tag_a1, tag_a2);
        assert_ne!(tag_a1, tag_b);
    }

    #[test]
    fn tex_cache_evicts_automatically_on_context_switch() {
        let ctx_a = Context::default();
        let ctx_b = Context::default();

        let mut cache: TexCache<&'static str> = TexCache::new(4);
        let tex_a = cache.get_or_insert_with(&ctx_a, "logo", || load_solid(&ctx_a, "logo_a", Color32::RED));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.owner_tag(), Some(context_tag(&ctx_a)));
        assert_eq!(cache.get(&ctx_a, &"logo").map(|h| h.id()), Some(tex_a.id()));

        // Switching to a distinct egui::Context must evict ctx_a's handles immediately.
        assert!(cache.get(&ctx_b, &"logo").is_none());
        assert!(cache.is_empty());
        assert_eq!(cache.owner_tag(), Some(context_tag(&ctx_b)));

        let mut rebuilt = false;
        let tex_b = cache.get_or_insert_with(&ctx_b, "logo", || {
            rebuilt = true;
            load_solid(&ctx_b, "logo_b", Color32::BLUE)
        });
        assert!(rebuilt);
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.get(&ctx_b, &"logo").map(|h| h.id()), Some(tex_b.id()));

        // Switching back to ctx_a evicts ctx_b's entry as well.
        assert!(cache.get(&ctx_a, &"logo").is_none());
        assert!(cache.is_empty());
        assert_eq!(cache.owner_tag(), Some(context_tag(&ctx_a)));
    }

    #[test]
    fn tex_cache_enforces_bounded_capacity() {
        let ctx = Context::default();
        let mut cache: TexCache<usize> = TexCache::new(2);

        cache.insert(&ctx, 1, load_solid(&ctx, "t1", Color32::RED));
        cache.insert(&ctx, 2, load_solid(&ctx, "t2", Color32::GREEN));
        cache.insert(&ctx, 3, load_solid(&ctx, "t3", Color32::BLUE));

        assert_eq!(cache.len(), 2);
        assert!(cache.get(&ctx, &1).is_none());
        assert!(cache.get(&ctx, &2).is_some());
        assert!(cache.get(&ctx, &3).is_some());
    }

    #[test]
    fn cb_1329_in_place_tag_lookup_and_insert_avoid_reentrancy_and_evict_across_contexts() {
        let ctx_a = Context::default();
        let ctx_b = Context::default();
        let cache_id = egui::Id::unique("cb_1329_tex_cache_test");

        let tex_a = load_solid(&ctx_a, "in_place_a", Color32::RED);
        let tag_a = context_tag(&ctx_a);
        ctx_a.data_mut(|d| {
            d.get_temp_mut_or_insert_with(cache_id, || TexCache::new(4)).insert_with_tag(tag_a, "logo", tex_a.clone());
        });
        let hit = ctx_a.data_mut(|d| d.get_temp_mut_or_insert_with(cache_id, || TexCache::<&'static str>::new(4)).get_with_tag(tag_a, &"logo"));
        assert_eq!(hit.map(|h| h.id()), Some(tex_a.id()));

        let tag_b = context_tag(&ctx_b);
        let miss = ctx_a.data_mut(|d| d.get_temp_mut_or_insert_with(cache_id, || TexCache::<&'static str>::new(4)).get_with_tag(tag_b, &"logo"));
        assert!(miss.is_none(), "different context tag must evict stale handles in-place");
    }
}
