//! Reusable [`TextLayoutContext`] scratch arena following Parley's `FontContext` / `LayoutContext` split.
//!
//! Holding a [`TextLayoutContext`] across shaping, measurement, or rasterization calls eliminates
//! per-call `harfrust::Buffer` and run-itemization heap allocations and replaces shared
//! thread-local `RefCell` outline cache contention with a context-owned bounded cache.

use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use harfrust::{Buffer, Direction, Language, Script, ShapePlan};

use crate::glyph_paths::{GlyphOutlineCmd, outline_ttf_glyph_unit_em_by_gid};

use super::ot_shape::{ExportFaceTier, OtShapedGlyph};
use super::{LoadedFontFace, MAX_OUTLINE_CACHE_ENTRIES, OutlineCacheKey};

/// Maximum number of compiled `harfrust::ShapePlan` entries retained per [`TextLayoutContext`].
pub(crate) const MAX_SHAPE_PLANS: usize = 64;

/// Cache key identifying a compiled [`harfrust::ShapePlan`] for a loaded SFNT face and run properties.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct ShapePlanCacheKey {
    pub(crate) face_uid: u64,
    pub(crate) script: Option<Script>,
    pub(crate) direction: Direction,
    pub(crate) language: Option<Language>,
    pub(crate) tabular_nums: bool,
    pub(crate) kerning: bool,
}

pub(crate) type ShapePlanCache = BoundedFifoCache<ShapePlanCacheKey, ShapePlan, MAX_SHAPE_PLANS>;

#[derive(Debug)]
pub(crate) struct BoundedFifoCache<K, V, const CAP: usize> {
    entries: HashMap<K, V>,
    order: VecDeque<K>,
}

impl<K, V, const CAP: usize> Default for BoundedFifoCache<K, V, CAP> {
    fn default() -> Self {
        Self { entries: HashMap::new(), order: VecDeque::new() }
    }
}

impl<K: Eq + std::hash::Hash + Clone, V, const CAP: usize> BoundedFifoCache<K, V, CAP> {
    pub(super) fn get_ref(&self, key: &K) -> Option<&V> {
        self.entries.get(key)
    }

    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.order.clear();
    }

    #[cfg(test)]
    pub(super) fn contains_key(&self, key: &K) -> bool {
        self.entries.contains_key(key)
    }

    pub(super) fn insert(&mut self, key: K, value: V) {
        if let Entry::Occupied(mut occupied) = self.entries.entry(key.clone()) {
            occupied.insert(value);
            return;
        }
        if self.entries.len() >= CAP
            && let Some(evicted) = self.order.pop_front()
        {
            self.entries.remove(&evicted);
        }
        self.order.push_back(key.clone());
        self.entries.insert(key, value);
    }

    pub(super) fn insert_and_get(&mut self, key: K, value: V) -> Option<&V> {
        if !self.entries.contains_key(&key) {
            if self.entries.len() >= CAP
                && let Some(evicted) = self.order.pop_front()
            {
                self.entries.remove(&evicted);
            }
            self.order.push_back(key.clone());
        }
        self.entries.insert(key.clone(), value);
        self.entries.get(&key)
    }
}

impl<K: Eq + std::hash::Hash + Copy, V: Clone, const CAP: usize> BoundedFifoCache<K, V, CAP> {
    pub(super) fn get(&self, key: K) -> Option<V> {
        self.entries.get(&key).cloned()
    }
}

/// Reusable scratch arena and bounded glyph-outline / shape-plan caches for text shaping and outlining.
///
/// Embed one `TextLayoutContext` per render session, export worker, or UI layout pass and pass
/// `&mut ctx` to [`crate::SystemFontSet::measure_with_ctx`],
/// [`crate::SystemFontSet::shape_line_with_ctx`], or
/// [`crate::outline_rich_text_rotated_with_typography_and_ctx`].
pub struct TextLayoutContext {
    pub(crate) harf_buf: Buffer,
    pub(crate) run_scratch: Vec<(usize, usize, Option<usize>)>,
    pub(crate) export_run_scratch: Vec<(usize, usize, Option<ExportFaceTier>)>,
    pub(crate) ot_glyph_scratch: Vec<OtShapedGlyph>,
    pub(crate) outline_cache: BoundedFifoCache<OutlineCacheKey, Option<Arc<[GlyphOutlineCmd]>>, MAX_OUTLINE_CACHE_ENTRIES>,
    pub(crate) shape_plans: ShapePlanCache,
}

impl std::fmt::Debug for TextLayoutContext {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextLayoutContext")
            .field("run_scratch_cap", &self.run_scratch.capacity())
            .field("export_run_scratch_cap", &self.export_run_scratch.capacity())
            .field("ot_glyph_scratch_cap", &self.ot_glyph_scratch.capacity())
            .field("outline_cache_len", &self.outline_cache.len())
            .field("shape_plan_cache_len", &self.shape_plans.len())
            .finish_non_exhaustive()
    }
}

impl Default for TextLayoutContext {
    fn default() -> Self {
        Self::new()
    }
}

impl TextLayoutContext {
    /// Create a fresh [`TextLayoutContext`] with empty reusable scratch buffers and caches.
    #[must_use]
    pub fn new() -> Self {
        Self {
            harf_buf: Buffer::new(),
            run_scratch: Vec::new(),
            export_run_scratch: Vec::new(),
            ot_glyph_scratch: Vec::new(),
            outline_cache: BoundedFifoCache::default(),
            shape_plans: BoundedFifoCache::default(),
        }
    }

    /// Clear transient scratch buffers while retaining their allocated heap capacities.
    pub fn clear_scratch(&mut self) {
        self.harf_buf.clear();
        self.run_scratch.clear();
        self.export_run_scratch.clear();
        self.ot_glyph_scratch.clear();
    }

    /// Clear all cached unit-em glyph outlines owned by this context.
    pub fn clear_outline_cache(&mut self) {
        self.outline_cache.clear();
    }

    /// Number of unit-em glyph outlines currently cached in this context.
    #[must_use]
    pub fn outline_cache_len(&self) -> usize {
        self.outline_cache.len()
    }

    /// Clear all cached compiled `harfrust::ShapePlan` entries owned by this context.
    pub fn clear_shape_plan_cache(&mut self) {
        self.shape_plans.clear();
    }

    /// Number of compiled `harfrust::ShapePlan` entries currently cached in this context.
    #[must_use]
    pub fn shape_plan_cache_len(&self) -> usize {
        self.shape_plans.len()
    }

    /// Look up or decode the unit-em outline for `(face.face_uid, gid)` in `cache`.
    pub(crate) fn cached_unit_em_outline_in(
        cache: &mut BoundedFifoCache<OutlineCacheKey, Option<Arc<[GlyphOutlineCmd]>>, MAX_OUTLINE_CACHE_ENTRIES>,
        gid: u16,
        face: &LoadedFontFace,
    ) -> Option<Arc<[GlyphOutlineCmd]>> {
        if face.face_uid != 0 {
            let key = (face.face_uid, gid);
            if let Some(hit) = cache.get(key) {
                return hit;
            }
            let unit = face.parsed().and_then(|ttf| outline_ttf_glyph_unit_em_by_gid(&ttf, gid));
            cache.insert(key, unit.clone());
            return unit;
        }
        face.parsed().and_then(|ttf| outline_ttf_glyph_unit_em_by_gid(&ttf, gid))
    }
}

thread_local! {
    static THREAD_LAYOUT_CTX: RefCell<TextLayoutContext> = RefCell::new(TextLayoutContext::new());
}

/// Borrow the thread-local [`TextLayoutContext`] for stateless [`crate::TextMeasurer`] calls,
/// falling back to a fresh context if re-entrantly borrowed.
pub(crate) fn with_thread_layout_ctx<R>(f: impl FnOnce(&mut TextLayoutContext) -> R) -> R {
    THREAD_LAYOUT_CTX.with(|cell| {
        if let Ok(mut guard) = cell.try_borrow_mut() {
            f(&mut guard)
        } else {
            let mut fallback = TextLayoutContext::new();
            f(&mut fallback)
        }
    })
}
