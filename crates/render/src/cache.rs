//! Bounded byte-budget LRU frame cache for rasterized chart scenes.
//!
//! Entries are keyed by `(scene_fingerprint, width_px, height_px, dpi, preview_filter)`.
//! Inserting a new frame evicts the least-recently-used entries until the total pixel byte
//! usage fits within the configured budget; frames larger than the entire budget are never
//! retained.

use std::collections::HashMap;
use std::sync::Arc;

use curvebook_chart::ChartScene;
use curvebook_palette::CanvasPreviewFilter;

use crate::{RasterImage, RenderError, RenderOptions, RenderTargetSpec, apply_canvas_preview_filter, render_scene_with_options};

/// Default byte budget for [`FrameCache`] (`64 MiB`).
pub const DEFAULT_FRAME_CACHE_BUDGET_BYTES: usize = 64 << 20;

/// Cache key uniquely identifying a rasterized frame configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct FrameCacheKey {
    pub scene_fingerprint: u64,
    pub width_px: u32,
    pub height_px: u32,
    pub dpi: u16,
    pub preview_filter: CanvasPreviewFilter,
}

impl FrameCacheKey {
    /// Construct a cache key from a scene fingerprint, target specification, and preview filter.
    #[must_use]
    pub const fn new(scene_fingerprint: u64, target: RenderTargetSpec, preview_filter: CanvasPreviewFilter) -> Self {
        Self { scene_fingerprint, width_px: target.width_px, height_px: target.height_px, dpi: target.dpi, preview_filter }
    }
}

struct CacheEntry {
    image: Arc<RasterImage>,
    bytes: usize,
    last_used: u64,
}

/// Bounded byte-budget LRU cache storing rendered [`RasterImage`] frames.
pub struct FrameCache {
    entries: HashMap<FrameCacheKey, CacheEntry>,
    used_bytes: usize,
    budget_bytes: usize,
    clock: u64,
    evictions: u64,
}

impl Default for FrameCache {
    fn default() -> Self {
        Self::with_default_budget()
    }
}

impl FrameCache {
    /// Create a new frame cache holding at most `budget_bytes` of pixel buffer data.
    #[must_use]
    pub fn new(budget_bytes: usize) -> Self {
        Self { entries: HashMap::new(), used_bytes: 0, budget_bytes, clock: 0, evictions: 0 }
    }

    /// Create a new frame cache with [`DEFAULT_FRAME_CACHE_BUDGET_BYTES`] (`64 MiB`).
    #[must_use]
    pub fn with_default_budget() -> Self {
        Self::new(DEFAULT_FRAME_CACHE_BUDGET_BYTES)
    }

    /// Look up `key` and refresh its LRU recency stamp on hit.
    pub fn get(&mut self, key: &FrameCacheKey) -> Option<Arc<RasterImage>> {
        self.clock = self.clock.saturating_add(1);
        let entry = self.entries.get_mut(key)?;
        entry.last_used = self.clock;
        Some(Arc::clone(&entry.image))
    }

    /// Insert `image` under `key`, evicting least-recently-used entries as needed to stay within
    /// [`Self::budget_bytes`].
    ///
    /// Returns `true` if the entry was stored, or `false` if `image.rgba.len() > self.budget_bytes`
    /// (in which case existing entries are untouched and the oversized image is not cached).
    pub fn insert(&mut self, key: FrameCacheKey, image: impl Into<Arc<RasterImage>>) -> bool {
        let image = image.into();
        let bytes = image.rgba.len();
        if bytes > self.budget_bytes {
            return false;
        }
        self.clock = self.clock.saturating_add(1);
        if let Some(old) = self.entries.remove(&key) {
            self.used_bytes = self.used_bytes.saturating_sub(old.bytes);
        }
        if self.used_bytes.saturating_add(bytes) > self.budget_bytes {
            let mut victims: Vec<(u64, FrameCacheKey)> = self.entries.iter().map(|(&k, e)| (e.last_used, k)).collect();
            victims.sort_unstable_by_key(|(last_used, _)| *last_used);
            for (_, victim_key) in victims {
                if self.used_bytes.saturating_add(bytes) <= self.budget_bytes {
                    break;
                }
                if let Some(removed) = self.entries.remove(&victim_key) {
                    self.used_bytes = self.used_bytes.saturating_sub(removed.bytes);
                    self.evictions = self.evictions.saturating_add(1);
                }
            }
        }
        if self.used_bytes.saturating_add(bytes) > self.budget_bytes {
            return false;
        }
        self.used_bytes = self.used_bytes.saturating_add(bytes);
        self.entries.insert(key, CacheEntry { image, bytes, last_used: self.clock });
        true
    }

    /// Return the cached frame for `(scene_fingerprint, target, preview_filter)`, or rasterize
    /// `scene`, apply `preview_filter`, and cache it when it fits within [`Self::budget_bytes`].
    ///
    /// # Errors
    /// Propagates [`RenderError`] from [`render_scene_with_options`].
    pub fn get_or_render(
        &mut self,
        scene: &ChartScene,
        scene_fingerprint: u64,
        target: RenderTargetSpec,
        options: RenderOptions,
        preview_filter: CanvasPreviewFilter,
    ) -> Result<Arc<RasterImage>, RenderError> {
        let key = FrameCacheKey::new(scene_fingerprint, target, preview_filter);
        if let Some(hit) = self.get(&key) {
            return Ok(hit);
        }
        let mut rendered = render_scene_with_options(scene, target, options)?;
        if preview_filter != CanvasPreviewFilter::Normal {
            apply_canvas_preview_filter(&mut rendered, preview_filter);
        }
        let shared = Arc::new(rendered);
        let _ = self.insert(key, Arc::clone(&shared));
        Ok(shared)
    }

    /// Remove and return the cached frame for `key`, if present.
    pub fn remove(&mut self, key: &FrameCacheKey) -> Option<Arc<RasterImage>> {
        let removed = self.entries.remove(key)?;
        self.used_bytes = self.used_bytes.saturating_sub(removed.bytes);
        Some(removed.image)
    }

    /// Remove all entries and reset tracked byte usage to zero.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.used_bytes = 0;
    }

    /// Number of frames currently cached.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the cache holds zero frames.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Current total pixel buffer bytes stored in the cache.
    #[must_use]
    pub const fn used_bytes(&self) -> usize {
        self.used_bytes
    }

    /// Configured maximum pixel buffer byte budget.
    #[must_use]
    pub const fn budget_bytes(&self) -> usize {
        self.budget_bytes
    }

    /// Whether `key` is currently present in the cache (without updating recency).
    #[must_use]
    pub fn contains_key(&self, key: &FrameCacheKey) -> bool {
        self.entries.contains_key(key)
    }

    /// Cumulative number of entries evicted due to byte-budget pressure.
    #[must_use]
    pub const fn evictions(&self) -> u64 {
        self.evictions
    }
}

#[cfg(test)]
mod tests {
    use curvebook_chart::{ChartScene, FillPaint, Path2D, RectPt, ScenePrimitive};
    use curvebook_palette::{CanvasPreviewFilter, Rgba8};

    use super::{FrameCache, FrameCacheKey};
    use crate::{RasterImage, RenderOptions, RenderTargetSpec};

    fn make_frame(w: u32, h: u32, fill: Rgba8) -> RasterImage {
        RasterImage::new(w, h, 72, fill).expect("test raster")
    }

    #[test]
    fn lru_eviction_respects_byte_budget_and_recency_order() {
        // Each 10x10 frame is 400 bytes; budget holds exactly 3 frames (1200 bytes).
        let mut cache = FrameCache::new(1_200);
        let target = RenderTargetSpec { width_px: 10, height_px: 10, dpi: 72 };
        let k0 = FrameCacheKey::new(100, target, CanvasPreviewFilter::Normal);
        let k1 = FrameCacheKey::new(101, target, CanvasPreviewFilter::Normal);
        let k2 = FrameCacheKey::new(102, target, CanvasPreviewFilter::Normal);
        let k3 = FrameCacheKey::new(103, target, CanvasPreviewFilter::Normal);

        assert!(cache.insert(k0, make_frame(10, 10, Rgba8::WHITE)));
        assert!(cache.insert(k1, make_frame(10, 10, Rgba8::BLACK)));
        assert!(cache.insert(k2, make_frame(10, 10, Rgba8::rgb(10, 20, 30))));
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.used_bytes(), 1_200);
        assert_eq!(cache.evictions(), 0);

        // Touch k0 so k1 becomes the least recently used entry.
        assert!(cache.get(&k0).is_some());

        // Inserting k3 must evict k1 (LRU) while retaining k0 and k2.
        assert!(cache.insert(k3, make_frame(10, 10, Rgba8::rgb(40, 50, 60))));
        assert_eq!(cache.len(), 3);
        assert_eq!(cache.used_bytes(), 1_200);
        assert_eq!(cache.evictions(), 1);
        assert!(cache.contains_key(&k0), "recently touched k0 must stay");
        assert!(!cache.contains_key(&k1), "least recently used k1 must be evicted");
        assert!(cache.contains_key(&k2));
        assert!(cache.contains_key(&k3));
    }

    #[test]
    fn oversized_entry_is_rejected_without_evicting_existing_frames() {
        let mut cache = FrameCache::new(800);
        let small_target = RenderTargetSpec { width_px: 10, height_px: 10, dpi: 72 };
        let big_target = RenderTargetSpec { width_px: 20, height_px: 20, dpi: 72 };
        let k_small = FrameCacheKey::new(1, small_target, CanvasPreviewFilter::Normal);
        let k_big = FrameCacheKey::new(2, big_target, CanvasPreviewFilter::Normal);

        assert!(cache.insert(k_small, make_frame(10, 10, Rgba8::WHITE)));
        assert!(!cache.insert(k_big, make_frame(20, 20, Rgba8::BLACK)));
        assert_eq!(cache.len(), 1);
        assert_eq!(cache.used_bytes(), 400);
        assert!(cache.contains_key(&k_small));
        assert!(!cache.contains_key(&k_big));
    }

    #[test]
    fn preview_filter_and_dpi_partition_cache_keys_and_get_or_render_caches() {
        let mut scene = ChartScene::new("cache-scene", "Cache", 40.0, 40.0, Some(Rgba8::WHITE));
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(RectPt::new(5.0, 5.0, 30.0, 30.0)),
            fill: Some(FillPaint::solid(Rgba8::rgb(200, 40, 40))),
            stroke: None,
            clip: None,
        });

        let mut cache = FrameCache::new(64_000);
        let target_72 = RenderTargetSpec { width_px: 40, height_px: 40, dpi: 72 };
        let target_144 = RenderTargetSpec { width_px: 40, height_px: 40, dpi: 144 };

        let normal = cache.get_or_render(&scene, 42, target_72, RenderOptions::default(), CanvasPreviewFilter::Normal).expect("normal render");
        let gray = cache.get_or_render(&scene, 42, target_72, RenderOptions::default(), CanvasPreviewFilter::GrayscalePrint).expect("gray render");
        let hi_dpi = cache.get_or_render(&scene, 42, target_144, RenderOptions::default(), CanvasPreviewFilter::Normal).expect("144 dpi render");

        assert_eq!(cache.len(), 3);
        assert_ne!(normal.rgba, gray.rgba, "preview filter must alter cached pixels");
        assert_eq!(hi_dpi.dpi, 144);

        // Cache hit returns the exact same Arc allocation.
        let normal_hit = cache.get_or_render(&scene, 42, target_72, RenderOptions::default(), CanvasPreviewFilter::Normal).expect("cached hit");
        assert!(std::sync::Arc::ptr_eq(&normal, &normal_hit));

        let key = FrameCacheKey::new(42, target_72, CanvasPreviewFilter::Normal);
        assert!(cache.remove(&key).is_some());
        assert_eq!(cache.len(), 2);
        cache.clear();
        assert!(cache.is_empty());
        assert_eq!(cache.used_bytes(), 0);
    }
}
