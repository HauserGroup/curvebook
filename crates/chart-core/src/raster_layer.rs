//! Selective rasterizable-layer descriptors for [`ChartScene`] (`Package E`).
//!
//! Marks contiguous scatter/point-cloud primitive ranges inside [`ChartScene::primitives`] so
//! vector backends (`curvebook-svg`, `curvebook-pdf`) can selectively rasterize dense point
//! clouds via `curvebook-render` while keeping axes, ticks, text, error bars, and fitted curves
//! pure vector. Full-scene rasterizers (`curvebook-render`) render all primitives directly.

use std::ops::Range;

use curvebook_doc::GraphSpec;
use serde::{Deserialize, Serialize};

use crate::scene::{ChartScene, RectPt};

/// Default resolution in dots per inch used when rasterizing a [`RasterLayer`] for vector export.
pub const DEFAULT_RASTER_LAYER_DPI: u16 = 300;

/// Automatic dense-scatter threshold (`UnifiedV1` default when `rasterize_dense_scatter_threshold` is `None`).
pub const DEFAULT_DENSE_SCATTER_RASTER_THRESHOLD: usize = 5_000;

const fn default_raster_layer_dpi() -> u16 {
    DEFAULT_RASTER_LAYER_DPI
}

/// Contiguous [`ChartScene::primitives`] range marked for selective rasterization in vector
/// outputs (`PDF` / `SVG`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RasterLayer {
    /// Deterministic identifier for the layer (used as image asset prefix in SVG/PDF).
    pub id: String,
    /// Inclusive start index into [`ChartScene::primitives`].
    pub primitive_start: usize,
    /// Exclusive end index into [`ChartScene::primitives`].
    pub primitive_end: usize,
    /// Bounding box in scene points (`pt`) enclosing this layer (typically `plot_rect_pt`).
    pub bounds_pt: RectPt,
    /// Optional clip rectangle in scene points (`pt`) applied when compositing the rasterized layer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<RectPt>,
    /// Target rasterization resolution in dots per inch (defaults to `300`).
    #[serde(default = "default_raster_layer_dpi")]
    pub dpi: u16,
}

impl RasterLayer {
    /// Construct a new [`RasterLayer`] descriptor covering `[primitive_start..primitive_end)`.
    #[must_use]
    pub fn new(id: impl Into<String>, primitive_start: usize, primitive_end: usize, bounds_pt: RectPt, clip: Option<RectPt>, dpi: u16) -> Self {
        Self { id: id.into(), primitive_start, primitive_end, bounds_pt, clip, dpi: if dpi == 0 { DEFAULT_RASTER_LAYER_DPI } else { dpi } }
    }

    /// Half-open index range into [`ChartScene::primitives`].
    #[must_use]
    pub const fn primitive_range(&self) -> Range<usize> {
        self.primitive_start..self.primitive_end
    }

    /// Number of primitives covered by this layer.
    #[must_use]
    pub const fn primitive_len(&self) -> usize {
        self.primitive_end.saturating_sub(self.primitive_start)
    }
}

impl ChartScene {
    /// Record a contiguous `[start..end)` range of `self.primitives` as a selective
    /// [`RasterLayer`] when non-empty and bounded by positive finite dimensions.
    #[doc(hidden)]
    pub fn push_raster_layer(&mut self, id: impl Into<String>, start: usize, end: usize, bounds_pt: RectPt, clip: Option<RectPt>, dpi: u16) {
        if start >= end || end > self.primitives.len() {
            return;
        }
        if !bounds_pt.x.is_finite()
            || !bounds_pt.y.is_finite()
            || !bounds_pt.width.is_finite()
            || !bounds_pt.height.is_finite()
            || bounds_pt.width <= 0.0
            || bounds_pt.height <= 0.0
        {
            return;
        }
        self.raster_layers.push(RasterLayer::new(id, start, end, bounds_pt, clip, dpi));
    }

    /// Record `[start..self.primitives.len())` as a selective [`RasterLayer`] when `point_count`
    /// reaches the configured threshold (`Some(0)` disables; `None` defaults to
    /// [`DEFAULT_DENSE_SCATTER_RASTER_THRESHOLD`] under `UnifiedV1` and stays off under `LegacyV1`).
    #[doc(hidden)]
    pub fn record_scatter_layer_if_dense(
        &mut self,
        spec: &GraphSpec,
        id: impl Into<String>,
        start: usize,
        point_count: usize,
        bounds_pt: RectPt,
        clip: Option<RectPt>,
    ) {
        let threshold = match spec.rasterize_dense_scatter_threshold {
            Some(0) => return,
            Some(t) => t,
            None => {
                if matches!(spec.figure_style.profile, curvebook_doc::FigureStyleProfile::LegacyV1) {
                    return;
                }
                DEFAULT_DENSE_SCATTER_RASTER_THRESHOLD
            }
        };
        if point_count == 0 || point_count < threshold {
            return;
        }
        let end = self.primitives.len();
        self.push_raster_layer(id, start, end, bounds_pt, clip, DEFAULT_RASTER_LAYER_DPI);
    }
}
