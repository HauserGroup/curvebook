//! Reusable `vello_cpu` rasterization session (`SceneRenderer`) and thread-count policy.
//!
//! Holding a [`SceneRenderer`] across frames avoids reallocating `vello_cpu`'s `RenderContext`,
//! `Resources`, `Pixmap`, and scratch `BezPath` on every canvas frame or pure-pan strip render.

use curvebook_chart::ChartScene;
use curvebook_math::SafeClamp;
use curvebook_palette::{CanvasPreviewFilter, apply_preview_filter_rgba};
use curvebook_text::{ExportFallbackEvent, ExportTypography, TextLayoutContext};
use vello_cpu::kurbo::BezPath;
use vello_cpu::{Level, Pixmap, RenderContext, RenderSettings, ResetOptions, Resources};

use crate::RenderTargetSpec;

use super::supersample::{SUPERSAMPLE_ALIASING_THRESHOLD, downsample_2x_premul_to_rgba, supersampled_dims};
use super::vello_backend::{AffineRenderSpec, render_scene_pixmap_with_affine, render_scene_with_affine, unpremultiply_pixel};
use super::{RasterImage, RasterWords, RenderError, RenderOptions, apply_canvas_preview_filter, validate_raster_target_dims};

/// Maximum automatic worker threads for `vello_cpu` multi-threaded rasterization.
const MAX_AUTO_RENDER_THREADS: usize = 8;

/// Recommended `vello_cpu` worker thread count for a host with `usable_cores` logical CPUs.
///
/// Returns `0` (single-threaded on the calling thread) when `usable_cores <= 1`, because
/// `vello_cpu`'s multithreaded dispatcher spins during flush and stalls on single-core hosts.
/// Otherwise leaves one core free and caps at 8 workers, which balances throughput and overhead.
#[must_use]
pub const fn recommended_render_threads(usable_cores: usize) -> u16 {
    if usable_cores <= 1 {
        return 0;
    }
    let workers = usable_cores.saturating_sub(1);
    #[allow(clippy::cast_possible_truncation)]
    let capped = if workers > MAX_AUTO_RENDER_THREADS { MAX_AUTO_RENDER_THREADS } else { workers } as u16;
    capped
}

/// Borrowed reusable buffers returned by [`SceneRenderer::prepare`].
pub(super) struct PreparedSession<'a> {
    pub(super) ctx: &'a mut RenderContext,
    pub(super) resources: &'a mut Resources,
    pub(super) pixmap: &'a mut Pixmap,
    pub(super) scratch_bez: &'a mut BezPath,
    pub(super) scratch_flat_bez: &'a mut BezPath,
    pub(super) text_ctx: &'a mut TextLayoutContext,
}

/// Persistent `vello_cpu` rasterizer state reusable across frames and viewport strips.
pub struct SceneRenderer {
    ctx: Option<RenderContext>,
    resources: Resources,
    pixmap: Option<Pixmap>,
    pub(super) scratch_bez: BezPath,
    pub(super) scratch_flat_bez: BezPath,
    pub(super) text_ctx: TextLayoutContext,
    num_threads: u16,
}

impl Default for SceneRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl SceneRenderer {
    /// Create a single-threaded (`num_threads = 0`) reusable rasterizer.
    #[must_use]
    pub fn new() -> Self {
        Self::with_threads(0)
    }

    /// Create a reusable rasterizer configured with `num_threads` `vello_cpu` worker threads
    /// (`0` renders synchronously on the calling thread).
    #[must_use]
    pub fn with_threads(num_threads: u16) -> Self {
        Self {
            ctx: None,
            resources: Resources::new(),
            pixmap: None,
            scratch_bez: BezPath::new(),
            scratch_flat_bez: BezPath::new(),
            text_ctx: TextLayoutContext::new(),
            num_threads,
        }
    }

    /// Configured `vello_cpu` worker thread count (`0` = single-threaded).
    #[must_use]
    pub const fn num_threads(&self) -> u16 {
        self.num_threads
    }

    /// Prepare and return reusable [`PreparedSession`] buffers sized to `(width, height)`.
    pub(super) fn prepare(&mut self, width: u16, height: u16) -> PreparedSession<'_> {
        let num_threads = self.num_threads;
        if let Some(existing) = self.ctx.as_mut() {
            if existing.width() == width && existing.height() == height {
                existing.reset();
            } else {
                existing.reset_with(ResetOptions { size: Some((width, height)), shrink: false });
            }
        }
        let ctx = self.ctx.get_or_insert_with(|| {
            let settings = RenderSettings { level: Level::try_detect().unwrap_or(Level::baseline()), num_threads };
            RenderContext::new_with(width, height, settings)
        });
        let needs_alloc = self.pixmap.as_ref().is_none_or(|pm| pm.width() != width || pm.height() != height);
        if needs_alloc {
            self.pixmap = Some(Pixmap::new(width, height));
        }
        let pixmap = self.pixmap.get_or_insert_with(|| Pixmap::new(width, height));
        PreparedSession {
            ctx,
            resources: &mut self.resources,
            pixmap,
            scratch_bez: &mut self.scratch_bez,
            scratch_flat_bez: &mut self.scratch_flat_bez,
            text_ctx: &mut self.text_ctx,
        }
    }

    /// Rasterize `scene` onto `target` using `options` and `typography`, reusing internal buffers.
    ///
    /// # Errors
    /// Returns [`RenderError::InvalidTarget`] when `target` or scene bounds are invalid or exceed
    /// resource budgets.
    pub fn render_scene(
        &mut self,
        scene: &ChartScene,
        target: RenderTargetSpec,
        options: RenderOptions,
        typography: &ExportTypography,
        fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    ) -> Result<RasterImage, RenderError> {
        if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
            return Err(RenderError::InvalidTarget { message: String::from("scene dimensions must be finite and positive") });
        }
        let sx = f64::from(target.width_px) / scene.width_pt;
        let sy = f64::from(target.height_px) / scene.height_pt;
        if !sx.is_finite() || !sy.is_finite() || sx <= 0.0 || sy <= 0.0 {
            return Err(RenderError::InvalidTarget { message: String::from("scene scale factors must be finite and positive") });
        }
        let affine = [sx, 0.0, 0.0, sy, 0.0, 0.0];
        if options.supersample
            && let Some((ss_w, ss_h)) = supersampled_dims(target.width_px, target.height_px)
        {
            let _ = validate_raster_target_dims(target.width_px, target.height_px, target.dpi, "raster")?;
            let ss_affine = affine.map(|c| c * 2.0);
            let pixmap = render_scene_pixmap_with_affine(
                self,
                scene,
                AffineRenderSpec {
                    width_px: ss_w,
                    height_px: ss_h,
                    dpi: target.dpi,
                    view_affine: ss_affine,
                    options,
                    aliasing_threshold: Some(SUPERSAMPLE_ALIASING_THRESHOLD),
                    typography,
                },
                fallbacks,
            )?;
            let rgba = downsample_2x_premul_to_rgba(pixmap.data(), target.width_px, target.height_px)?;
            return Ok(RasterImage { width_px: target.width_px, height_px: target.height_px, dpi: target.dpi, rgba });
        }
        render_scene_with_affine(
            self,
            scene,
            AffineRenderSpec {
                width_px: target.width_px,
                height_px: target.height_px,
                dpi: target.dpi,
                view_affine: affine,
                options,
                aliasing_threshold: None,
                typography,
            },
            fallbacks,
        )
    }

    /// Rasterize only the visible viewport `(width_px x height_px)` of `scene` mapped through
    /// `view_affine`, applying `filter`, reusing internal buffers.
    ///
    /// # Errors
    /// Returns [`RenderError::InvalidTarget`] when scene dimensions, `view_affine`, or viewport
    /// pixel dimensions are invalid or exceed resource budgets.
    pub fn render_scene_viewport(
        &mut self,
        scene: &ChartScene,
        width_px: u32,
        height_px: u32,
        view_affine: [f64; 6],
        filter: CanvasPreviewFilter,
    ) -> Result<RasterImage, RenderError> {
        if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
            return Err(RenderError::InvalidTarget { message: String::from("scene dimensions must be finite and positive") });
        }
        if view_affine.iter().any(|c| !c.is_finite()) {
            return Err(RenderError::InvalidTarget { message: String::from("viewport affine transform must contain only finite coefficients") });
        }
        let det = (view_affine[0] * view_affine[3] - view_affine[1] * view_affine[2]).abs();
        if !det.is_finite() || det <= 0.0 {
            return Err(RenderError::InvalidTarget { message: String::from("viewport affine transform must be invertible") });
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let dpi = (det.sqrt() * 72.0).round().clamp_or_lo(1.0, f64::from(u16::MAX)) as u16;
        let mut img = render_scene_with_affine(
            self,
            scene,
            AffineRenderSpec {
                width_px,
                height_px,
                dpi,
                view_affine,
                options: RenderOptions { image_mips: true, snap_small_text: true, ..RenderOptions::default() },
                aliasing_threshold: None,
                typography: ExportTypography::global_default(),
            },
            None,
        )?;
        if filter != CanvasPreviewFilter::Normal {
            apply_canvas_preview_filter(&mut img, filter);
        }
        Ok(img)
    }

    /// Rasterize only the visible viewport `(width_px x height_px)` of `scene` mapped through
    /// `view_affine` into premultiplied 4-byte-aligned [`RasterWords`], applying `filter` and
    /// reusing internal buffers.
    ///
    /// # Errors
    /// Returns [`RenderError::InvalidTarget`] when scene dimensions, `view_affine`, or viewport
    /// pixel dimensions are invalid or exceed resource budgets.
    pub fn render_viewport_words(
        &mut self,
        scene: &ChartScene,
        width_px: u32,
        height_px: u32,
        view_affine: [f64; 6],
        filter: CanvasPreviewFilter,
    ) -> Result<RasterWords, RenderError> {
        let dpi = validate_viewport_request(scene, view_affine)?;
        let total_pixels = validate_raster_target_dims(width_px, height_px, dpi, "raster")?;
        let pixel_count = usize::try_from(total_pixels)
            .map_err(|_| RenderError::InvalidTarget { message: String::from("raster dimensions overflow addressable pixel count") })?;
        let pixmap = render_scene_pixmap_with_affine(
            self,
            scene,
            AffineRenderSpec {
                width_px,
                height_px,
                dpi,
                view_affine,
                options: RenderOptions { image_mips: true, snap_small_text: true, ..RenderOptions::default() },
                aliasing_threshold: None,
                typography: ExportTypography::global_default(),
            },
            None,
        )?;
        pixmap_to_raster_words(pixmap, width_px, height_px, dpi, pixel_count, filter)
    }

    /// Rasterize the full `scene` onto `target` into premultiplied 4-byte-aligned [`RasterWords`],
    /// applying `filter` and reusing internal buffers.
    ///
    /// # Errors
    /// Returns [`RenderError::InvalidTarget`] when `target` or scene bounds are invalid or exceed
    /// resource budgets.
    pub fn render_scene_words(
        &mut self,
        scene: &ChartScene,
        target: RenderTargetSpec,
        filter: CanvasPreviewFilter,
    ) -> Result<RasterWords, RenderError> {
        if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
            return Err(RenderError::InvalidTarget { message: String::from("scene dimensions must be finite and positive") });
        }
        let sx = f64::from(target.width_px) / scene.width_pt;
        let sy = f64::from(target.height_px) / scene.height_pt;
        if !sx.is_finite() || !sy.is_finite() || sx <= 0.0 || sy <= 0.0 {
            return Err(RenderError::InvalidTarget { message: String::from("scene scale factors must be finite and positive") });
        }
        let total_pixels = validate_raster_target_dims(target.width_px, target.height_px, target.dpi, "raster")?;
        let pixel_count = usize::try_from(total_pixels)
            .map_err(|_| RenderError::InvalidTarget { message: String::from("raster dimensions overflow addressable pixel count") })?;
        let affine = [sx, 0.0, 0.0, sy, 0.0, 0.0];
        let pixmap = render_scene_pixmap_with_affine(
            self,
            scene,
            AffineRenderSpec {
                width_px: target.width_px,
                height_px: target.height_px,
                dpi: target.dpi,
                view_affine: affine,
                options: RenderOptions::default(),
                aliasing_threshold: None,
                typography: ExportTypography::global_default(),
            },
            None,
        )?;
        pixmap_to_raster_words(pixmap, target.width_px, target.height_px, target.dpi, pixel_count, filter)
    }
}

fn validate_viewport_request(scene: &ChartScene, view_affine: [f64; 6]) -> Result<u16, RenderError> {
    if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
        return Err(RenderError::InvalidTarget { message: String::from("scene dimensions must be finite and positive") });
    }
    if view_affine.iter().any(|c| !c.is_finite()) {
        return Err(RenderError::InvalidTarget { message: String::from("viewport affine transform must contain only finite coefficients") });
    }
    let det = (view_affine[0] * view_affine[3] - view_affine[1] * view_affine[2]).abs();
    if !det.is_finite() || det <= 0.0 {
        return Err(RenderError::InvalidTarget { message: String::from("viewport affine transform must be invertible") });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let dpi = (det.sqrt() * 72.0).round().clamp_or_lo(1.0, f64::from(u16::MAX)) as u16;
    Ok(dpi)
}

#[inline]
#[allow(clippy::cast_possible_truncation)]
fn premultiply_rgba_bytes(px: &mut [u8; 4]) {
    let a = px[3];
    match a {
        0 => *px = [0, 0, 0, 0],
        255 => {}
        a => {
            let a32 = u32::from(a);
            px[0] = ((u32::from(px[0]) * a32 + 127) / 255) as u8;
            px[1] = ((u32::from(px[1]) * a32 + 127) / 255) as u8;
            px[2] = ((u32::from(px[2]) * a32 + 127) / 255) as u8;
        }
    }
}

fn pixmap_to_raster_words(
    pixmap: &Pixmap,
    width_px: u32,
    height_px: u32,
    dpi: u16,
    pixel_count: usize,
    filter: CanvasPreviewFilter,
) -> Result<RasterWords, RenderError> {
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(pixel_count).map_err(|err| RenderError::InvalidTarget {
        message: format!("failed to reserve {pixel_count} pixel words for raster image ({width_px}x{height_px}): {err}"),
    })?;
    if filter == CanvasPreviewFilter::Normal {
        pixels.extend(pixmap.data().iter().map(|px| u32::from_ne_bytes([px.r, px.g, px.b, px.a])));
    } else {
        let mut has_translucent = false;
        for &px in pixmap.data() {
            if px.a > 0 && px.a < u8::MAX {
                has_translucent = true;
            }
            pixels.push(u32::from_ne_bytes(unpremultiply_pixel(px)));
        }
        apply_preview_filter_rgba(bytemuck::cast_slice_mut(&mut pixels), filter);
        if has_translucent {
            for px in bytemuck::cast_slice_mut::<u32, u8>(&mut pixels).as_chunks_mut::<4>().0 {
                premultiply_rgba_bytes(px);
            }
        }
    }
    Ok(RasterWords { width_px, height_px, dpi, premultiplied: true, pixels })
}

/// Rasterize only the visible viewport `(width_px x height_px)` of `scene` mapped through
/// `view_affine` (`[a, b, c, d, tx, ty]`, document points -> viewport pixels), applying `filter`.
///
/// Enforces [`super::MAX_RASTER_DIM_PX`] and [`super::MAX_RASTER_PIXELS`] on the viewport target
/// so high-zoom views (400%–3200%) rasterize only visible pixels within bounded memory.
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] when scene dimensions, `view_affine`, or viewport pixel
/// dimensions are invalid or exceed resource budgets.
pub fn render_scene_viewport(
    scene: &ChartScene,
    width_px: u32,
    height_px: u32,
    view_affine: [f64; 6],
    filter: CanvasPreviewFilter,
) -> Result<RasterImage, RenderError> {
    SceneRenderer::new().render_scene_viewport(scene, width_px, height_px, view_affine, filter)
}

/// Rasterize only the visible viewport `(width_px x height_px)` of `scene` mapped through
/// `view_affine` into premultiplied 4-byte-aligned [`RasterWords`], applying `filter`.
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] when scene dimensions, `view_affine`, or viewport pixel
/// dimensions are invalid or exceed resource budgets.
pub fn render_viewport_words(
    scene: &ChartScene,
    width_px: u32,
    height_px: u32,
    view_affine: [f64; 6],
    filter: CanvasPreviewFilter,
) -> Result<RasterWords, RenderError> {
    SceneRenderer::new().render_viewport_words(scene, width_px, height_px, view_affine, filter)
}

/// Rasterize the full `scene` onto `target` into premultiplied 4-byte-aligned [`RasterWords`],
/// applying `filter`.
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] when `target` or scene bounds are invalid or exceed
/// resource budgets.
pub fn render_scene_words(scene: &ChartScene, target: RenderTargetSpec, filter: CanvasPreviewFilter) -> Result<RasterWords, RenderError> {
    SceneRenderer::new().render_scene_words(scene, target, filter)
}
