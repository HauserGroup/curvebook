//! Box-filtered premultiplied RGBA8 mipmap pyramid and bounded LRU cache for raster images.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use curvebook_chart::SceneRasterImage;
use curvebook_math::SafeClamp;
use vello_cpu::Pixmap;
use vello_cpu::color::PremulRgba8;
use vello_cpu::kurbo::Affine;

/// Maximum total pixel bytes retained across all cached mipmap levels (`32 MiB`).
pub(super) const MAX_MIP_CACHE_BYTES: usize = 32 << 20;

/// Maximum number of cached mipmap entries retained simultaneously.
pub(super) const MAX_MIP_CACHE_ENTRIES: usize = 128;

/// Maximum mipmap halving level (`2^12 = 4096x` reduction).
pub(super) const MAX_MIP_LEVEL: u8 = 12;

/// Cache key uniquely identifying one mipmap level of a source raster image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct MipKey {
    pub(super) asset_hash: u64,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) level: u8,
}

#[derive(Debug, Clone)]
struct CacheEntry {
    pixmap: Arc<Pixmap>,
    bytes: usize,
    last_used: u64,
}

/// Bounded LRU cache of premultiplied RGBA8 mipmap levels.
#[derive(Debug, Default)]
pub(super) struct MipCache {
    entries: HashMap<MipKey, CacheEntry>,
    total_bytes: usize,
    access_tick: u64,
}

thread_local! {
    static THREAD_MIP_CACHE: RefCell<MipCache> = RefCell::new(MipCache::new());
}

/// Compute the mipmap level for drawing a `(src_w x src_h)` image through `world_from_src_px`.
///
/// Extracts the linear 2×2 matrix `[a, b, c, d]` from `world_from_src_px`, computes the maximum
/// column norm `px_scale = hypot(a, b).max(hypot(c, d))`, and returns `0` when
/// `!px_scale.is_finite() || px_scale <= 0.0 || px_scale > 0.5 || src_w <= 1 || src_h <= 1`.
/// Otherwise returns `(-px_scale.log2()).floor()` clamped to the maximum halving count that keeps
/// dimensions `>= 1` and `<= 12`.
#[must_use]
pub(super) fn mip_level_for_transform(world_from_src_px: Affine, src_w: u32, src_h: u32) -> u8 {
    if src_w <= 1 || src_h <= 1 {
        return 0;
    }
    let [a, b, c, d, _, _] = world_from_src_px.as_coeffs();
    let px_scale = a.hypot(b).max(c.hypot(d));
    if !px_scale.is_finite() || px_scale <= 0.0 || px_scale > 0.5 {
        return 0;
    }
    let max_level = max_mip_level(src_w, src_h);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let level = (-px_scale.log2()).floor().clamp_or_lo(0.0, f64::from(max_level)) as u8;
    level
}

/// Maximum number of `div_ceil(2)` halvings for `(src_w, src_h)` capped at [`MAX_MIP_LEVEL`].
#[must_use]
pub(super) fn max_mip_level(src_w: u32, src_h: u32) -> u8 {
    let mut w = src_w;
    let mut h = src_h;
    let mut level: u8 = 0;
    while level < MAX_MIP_LEVEL && (w > 1 || h > 1) {
        w = w.div_ceil(2);
        h = h.div_ceil(2);
        level += 1;
    }
    level
}

/// Downsample a premultiplied RGBA8 [`Pixmap`] from `(w, h)` to `(w.div_ceil(2), h.div_ceil(2))`
/// using a 2×2 box filter with edge clamping for odd dimensions.
#[must_use]
pub(super) fn halve_premul_pixmap(src: &Pixmap) -> Option<Pixmap> {
    let src_w = usize::from(src.width());
    let src_h = usize::from(src.height());
    if src_w == 0 || src_h == 0 {
        return None;
    }
    let dst_w = src_w.div_ceil(2);
    let dst_h = src_h.div_ceil(2);
    let dst_w_u16 = u16::try_from(dst_w).ok()?;
    let dst_h_u16 = u16::try_from(dst_h).ok()?;

    let mut dst = Pixmap::new(dst_w_u16, dst_h_u16);
    let src_data = src.data();
    let dst_data = dst.data_mut();

    for dy in 0..dst_h {
        let sy0 = dy * 2;
        let sy1 = (sy0 + 1).min(src_h - 1);
        let row0 = sy0 * src_w;
        let row1 = sy1 * src_w;
        let dst_row = dy * dst_w;
        for dx in 0..dst_w {
            let sx0 = dx * 2;
            let sx1 = (sx0 + 1).min(src_w - 1);
            let p00 = src_data.get(row0 + sx0).copied()?;
            let p10 = src_data.get(row0 + sx1).copied()?;
            let p01 = src_data.get(row1 + sx0).copied()?;
            let p11 = src_data.get(row1 + sx1).copied()?;
            if let Some(cell) = dst_data.get_mut(dst_row + dx) {
                *cell = PremulRgba8 {
                    r: box_avg_u8(p00.r, p10.r, p01.r, p11.r),
                    g: box_avg_u8(p00.g, p10.g, p01.g, p11.g),
                    b: box_avg_u8(p00.b, p10.b, p01.b, p11.b),
                    a: box_avg_u8(p00.a, p10.a, p01.a, p11.a),
                };
            }
        }
    }
    Some(dst)
}

#[inline]
#[allow(clippy::cast_possible_truncation)]
fn box_avg_u8(a: u8, b: u8, c: u8, d: u8) -> u8 {
    ((u16::from(a) + u16::from(b) + u16::from(c) + u16::from(d) + 2) >> 2) as u8
}

/// Convert straight-alpha RGBA8 bytes into a premultiplied [`Pixmap`] (mip level 0).
fn build_premul_level0(rgba: &[u8], width: u16, height: u16) -> Option<Pixmap> {
    let pixel_count = usize::from(width).checked_mul(usize::from(height))?;
    let expected_len = pixel_count.checked_mul(4)?;
    if width == 0 || height == 0 || rgba.len() != expected_len {
        return None;
    }
    let mut pixmap = Pixmap::new(width, height);
    for (dst, &[r, g, b, a]) in pixmap.data_mut().iter_mut().zip(rgba.as_chunks::<4>().0) {
        *dst = premultiply_rgba8(r, g, b, a);
    }
    Some(pixmap)
}

#[inline]
#[allow(clippy::cast_possible_truncation)]
fn premultiply_rgba8(r: u8, g: u8, b: u8, a: u8) -> PremulRgba8 {
    match a {
        0 => PremulRgba8 { r: 0, g: 0, b: 0, a: 0 },
        u8::MAX => PremulRgba8 { r, g, b, a: u8::MAX },
        alpha => {
            let af = u16::from(alpha);
            PremulRgba8 {
                r: ((u16::from(r) * af + 127) / 255) as u8,
                g: ((u16::from(g) * af + 127) / 255) as u8,
                b: ((u16::from(b) * af + 127) / 255) as u8,
                a: alpha,
            }
        }
    }
}

/// Deterministic 64-bit content hash over asset metadata and raw RGBA bytes.
#[must_use]
pub(super) fn hash_raster_image(prim: &SceneRasterImage) -> u64 {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

    let mut hash = FNV_OFFSET;
    let mix = |h: &mut u64, word: u64| {
        *h ^= word;
        *h = h.wrapping_mul(FNV_PRIME);
    };

    mix(&mut hash, u64::from(prim.pixel_size.0));
    mix(&mut hash, u64::from(prim.pixel_size.1));
    mix(&mut hash, prim.asset_id.len() as u64);
    for &byte in prim.asset_id.as_bytes() {
        mix(&mut hash, u64::from(byte));
    }
    let (chunks, remainder) = prim.rgba.as_chunks::<8>();
    for &chunk in chunks {
        mix(&mut hash, u64::from_le_bytes(chunk));
    }
    for &byte in remainder {
        mix(&mut hash, u64::from(byte));
    }
    hash
}

fn pixmap_byte_len(pixmap: &Pixmap) -> usize {
    usize::from(pixmap.width()).saturating_mul(usize::from(pixmap.height())).saturating_mul(4)
}

impl MipCache {
    /// Create an empty bounded LRU mipmap cache.
    #[must_use]
    pub(super) fn new() -> Self {
        Self::default()
    }

    /// Resolve mip level `level` for `prim`, building level 0 once and deriving intermediate
    /// levels from the finest cached level.
    ///
    /// Evicts least-recently-used entries when inserting would exceed [`MAX_MIP_CACHE_BYTES`] or
    /// [`MAX_MIP_CACHE_ENTRIES`]. If a single pixmap exceeds [`MAX_MIP_CACHE_BYTES`], it is
    /// returned uncached without disturbing existing entries.
    pub(super) fn resolve(&mut self, prim: &SceneRasterImage, level: u8) -> Option<Arc<Pixmap>> {
        let (src_w, src_h) = prim.pixel_size;
        let w_u16 = u16::try_from(src_w).ok()?;
        let h_u16 = u16::try_from(src_h).ok()?;
        let expected_len = (src_w as usize).checked_mul(src_h as usize).and_then(|p| p.checked_mul(4))?;
        if src_w == 0 || src_h == 0 || prim.rgba.len() != expected_len {
            return None;
        }

        let target_level = level.min(max_mip_level(src_w, src_h));
        let asset_hash = hash_raster_image(prim);
        let target_key = MipKey { asset_hash, width: src_w, height: src_h, level: target_level };
        if let Some(hit) = self.get_and_touch(&target_key) {
            return Some(hit);
        }

        // Find the finest already-cached level below `target_level` to avoid rebuilding from 0.
        let mut base: Option<(u8, Arc<Pixmap>)> = None;
        for candidate in (0..target_level).rev() {
            let key = MipKey { asset_hash, width: src_w, height: src_h, level: candidate };
            if let Some(hit) = self.get_and_touch(&key) {
                base = Some((candidate, hit));
                break;
            }
        }

        let (mut cur_level, mut cur_pixmap) = match base {
            Some(found) => found,
            None => {
                let level0 = Arc::new(build_premul_level0(&prim.rgba, w_u16, h_u16)?);
                let key0 = MipKey { asset_hash, width: src_w, height: src_h, level: 0 };
                self.insert(key0, Arc::clone(&level0));
                (0u8, level0)
            }
        };

        while cur_level < target_level {
            let next = Arc::new(halve_premul_pixmap(&cur_pixmap)?);
            cur_level += 1;
            let key = MipKey { asset_hash, width: src_w, height: src_h, level: cur_level };
            self.insert(key, Arc::clone(&next));
            cur_pixmap = next;
        }

        Some(cur_pixmap)
    }

    fn next_tick(&mut self) -> u64 {
        self.access_tick = self.access_tick.wrapping_add(1);
        self.access_tick
    }

    fn get_and_touch(&mut self, key: &MipKey) -> Option<Arc<Pixmap>> {
        if !self.entries.contains_key(key) {
            return None;
        }
        let tick = self.next_tick();
        let entry = self.entries.get_mut(key)?;
        entry.last_used = tick;
        Some(Arc::clone(&entry.pixmap))
    }

    fn insert(&mut self, key: MipKey, pixmap: Arc<Pixmap>) {
        let bytes = pixmap_byte_len(&pixmap);
        if bytes > MAX_MIP_CACHE_BYTES {
            return;
        }
        if let Some(existing) = self.entries.remove(&key) {
            self.total_bytes = self.total_bytes.saturating_sub(existing.bytes);
        }
        while self.entries.len() >= MAX_MIP_CACHE_ENTRIES || self.total_bytes.saturating_add(bytes) > MAX_MIP_CACHE_BYTES {
            let Some(lru_key) = self.entries.iter().min_by_key(|(_, entry)| entry.last_used).map(|(&k, _)| k) else {
                break;
            };
            if let Some(evicted) = self.entries.remove(&lru_key) {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.bytes);
            }
        }
        let tick = self.next_tick();
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        let _ = self.entries.insert(key, CacheEntry { pixmap, bytes, last_used: tick });
    }

    #[cfg(test)]
    pub(super) fn entry_count(&self) -> usize {
        self.entries.len()
    }

    #[cfg(test)]
    pub(super) fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    #[cfg(test)]
    pub(super) fn contains_key(&self, key: &MipKey) -> bool {
        self.entries.contains_key(key)
    }
}

/// Resolve a cached mipmap level using the thread-local bounded LRU [`MipCache`].
pub(super) fn resolve_cached_mip(prim: &SceneRasterImage, level: u8) -> Option<Arc<Pixmap>> {
    THREAD_MIP_CACHE.with(
        |cell| {
            if let Ok(mut cache) = cell.try_borrow_mut() { cache.resolve(prim, level) } else { MipCache::new().resolve(prim, level) }
        },
    )
}
