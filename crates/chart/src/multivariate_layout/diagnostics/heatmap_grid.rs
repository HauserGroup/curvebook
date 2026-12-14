//! Shared heatmap grid dimension capping, label measurement, tile/annotation rendering,
//! outer border, and colorbar helpers for [`super::heatmap`] and [`super::param_corr_heatmap`].

use curvebook_doc::{ColorChannelMapping, GraphSheet, HeatmapColumnLabelAngle, HeatmapColumnLabelMode, HeatmapLabelSpec, HeatmapRowLabelMode};
use curvebook_math::SafeClamp;
use curvebook_palette::{ColorRamp, LineDashStyle, Rgba8};
use curvebook_text::RichText;

use crate::scales::draw_colorbar;
use crate::scene::{ChartScene, ChartWarning, FillPaint, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, TextAnchor};
use crate::survival_cat::{normalize_domain_fraction, path_line, path_move, sanitize_range, solid_stroke, text_metrics};

/// Maximum vector heatmap tiles emitted per compiled scene (`GAP-02-13` OOM DoS guard).
const MAX_HEATMAP_RENDER_CELLS: usize = 25_000;
const MAX_HEATMAP_RENDER_ROWS: usize = 1_000;
const MAX_HEATMAP_RENDER_COLS: usize = 250;

pub(super) fn cap_heatmap_dimensions(orig_rows: usize, orig_cols: usize, warnings: &mut Vec<ChartWarning>) -> (usize, usize, bool) {
    if orig_rows == 0 || orig_cols == 0 {
        return (orig_rows, orig_cols, false);
    }
    let mut rows = orig_rows.min(MAX_HEATMAP_RENDER_ROWS);
    let mut cols = orig_cols.min(MAX_HEATMAP_RENDER_COLS);
    if rows.saturating_mul(cols) > MAX_HEATMAP_RENDER_CELLS {
        if orig_cols <= MAX_HEATMAP_RENDER_COLS && MAX_HEATMAP_RENDER_CELLS / cols >= 1 {
            rows = (MAX_HEATMAP_RENDER_CELLS / cols).clamp_or_lo(1, MAX_HEATMAP_RENDER_ROWS);
        } else if orig_rows <= MAX_HEATMAP_RENDER_ROWS && MAX_HEATMAP_RENDER_CELLS / rows >= 1 {
            cols = (MAX_HEATMAP_RENDER_CELLS / rows).clamp_or_lo(1, MAX_HEATMAP_RENDER_COLS);
        } else {
            let scale = ((MAX_HEATMAP_RENDER_CELLS as f64) / ((rows as f64) * (cols as f64))).sqrt();
            rows = ((rows as f64) * scale).floor().max(1.0) as usize;
            cols = (MAX_HEATMAP_RENDER_CELLS / rows).max(1).min(cols);
            while rows.saturating_mul(cols) > MAX_HEATMAP_RENDER_CELLS && rows > 1 {
                rows -= 1;
            }
        }
    }
    let truncated = rows < orig_rows || cols < orig_cols;
    if truncated {
        warnings.push(ChartWarning::new(
            "heatmap_cell_budget_exceeded",
            format!(
                "heatmap matrix ({orig_rows}x{orig_cols} = {} cells) exceeded rendering budget ({MAX_HEATMAP_RENDER_CELLS} cells); truncated to {rows}x{cols}",
                orig_rows.saturating_mul(orig_cols),
            ),
        ));
    }
    (rows, cols, truncated)
}

/// Largest `k` with `k * k <= MAX_HEATMAP_RENDER_CELLS` and `k <= MAX_HEATMAP_RENDER_COLS` (158 for the current budget).
fn max_square_heatmap_side() -> usize {
    let mut k = MAX_HEATMAP_RENDER_COLS.min(MAX_HEATMAP_RENDER_ROWS);
    while k > 1 && k.saturating_mul(k) > MAX_HEATMAP_RENDER_CELLS {
        k -= 1;
    }
    k
}

/// Caps a symmetric `n x n` matrix (correlation matrix) to its leading `k x k` principal submatrix.
///
/// Unlike [`cap_heatmap_dimensions`], rows and columns are truncated together so cell `(i, j)`
/// keeps meaning `r(variable i, variable j)` and the unit diagonal stays on the diagonal.
pub(super) fn cap_symmetric_heatmap_dimension(n: usize, warnings: &mut Vec<ChartWarning>) -> (usize, bool) {
    let k = n.min(max_square_heatmap_side());
    let truncated = k < n;
    if truncated {
        warnings.push(ChartWarning::new(
            "heatmap_cell_budget_exceeded",
            format!(
                "symmetric heatmap matrix ({n}x{n} = {} cells) exceeded rendering budget ({MAX_HEATMAP_RENDER_CELLS} cells); truncated to the leading {k}x{k} submatrix",
                n.saturating_mul(n),
            ),
        ));
    }
    (k, truncated)
}

/// Cap a matrix that may be square/symmetric, preserving squareness when `orig_rows == orig_cols > 0`.
pub(super) fn cap_matrix_dimensions(orig_rows: usize, orig_cols: usize, warnings: &mut Vec<ChartWarning>) -> (usize, usize, bool, bool) {
    let symmetric = orig_rows > 0 && orig_rows == orig_cols;
    let (n_rows, n_cols, truncated) = if symmetric {
        let (k, truncated) = cap_symmetric_heatmap_dimension(orig_rows, warnings);
        (k, k, truncated)
    } else {
        cap_heatmap_dimensions(orig_rows, orig_cols, warnings)
    };
    (n_rows, n_cols, truncated, symmetric)
}

pub(super) fn spreadsheet_column_letters(mut index: usize) -> String {
    let mut chars = Vec::new();
    loop {
        chars.push((b'A' + (index % 26) as u8) as char);
        if index < 26 {
            break;
        }
        index = index / 26 - 1;
    }
    chars.into_iter().rev().collect()
}

pub(super) fn resolve_heatmap_ramp(
    graph: &GraphSheet,
    clamp_fallback: (f64, f64),
    default_ramp: impl FnOnce() -> (ColorRamp, f64, f64),
) -> (ColorRamp, f64, f64) {
    match graph.spec.multivariate.as_ref().map(|m| &m.color) {
        Some(ColorChannelMapping::Continuous { ramp, domain_clamp, .. }) => {
            let (lo, hi) = domain_clamp.map_or(clamp_fallback, |(a, b)| sanitize_range(a, b, clamp_fallback));
            (ramp.clone(), lo, hi)
        }
        _ => default_ramp(),
    }
}

pub(super) struct HeatmapLabelMetrics {
    pub(super) max_row_lbl_w: f64,
    pub(super) resolved_col_labels: Vec<String>,
    pub(super) col_lbl_proj_h: f64,
}

pub(super) struct HeatmapLabelInputs<'a> {
    pub spec: HeatmapLabelSpec,
    pub row_labels: &'a [String],
    pub col_labels: &'a [String],
    pub n_rows: usize,
    pub n_cols: usize,
    pub horiz_h: f64,
    pub min_rot_h: f64,
}

pub(super) fn measure_heatmap_labels(inputs: &HeatmapLabelInputs<'_>, typography: &curvebook_text::ExportTypography) -> HeatmapLabelMetrics {
    let HeatmapLabelInputs { spec: lbl_spec, row_labels, col_labels, n_rows, n_cols, horiz_h, min_rot_h } = *inputs;
    let max_row_lbl_w = match lbl_spec.row_labels {
        HeatmapRowLabelMode::RowTitles => row_labels.iter().map(|l| text_metrics(l, 7.5, typography).width_pt).fold(0.0_f64, f64::max),
        HeatmapRowLabelMode::RowNumbers => text_metrics(&format!("{n_rows}"), 7.5, typography).width_pt,
        HeatmapRowLabelMode::None => 0.0,
    };
    let resolved_col_labels: Vec<String> = match lbl_spec.column_labels {
        HeatmapColumnLabelMode::ColumnTitles => col_labels.to_vec(),
        HeatmapColumnLabelMode::ColumnLetters => (0..n_cols).map(spreadsheet_column_letters).collect(),
        HeatmapColumnLabelMode::None => Vec::new(),
    };
    let max_col_lbl_w = resolved_col_labels.iter().map(|l| text_metrics(l, 7.5, typography).width_pt).fold(0.0_f64, f64::max);
    let col_lbl_proj_h = if lbl_spec.column_labels == HeatmapColumnLabelMode::None || resolved_col_labels.is_empty() {
        0.0
    } else {
        match lbl_spec.column_angle {
            HeatmapColumnLabelAngle::Horizontal0 => horiz_h,
            HeatmapColumnLabelAngle::Angled45 => (max_col_lbl_w * std::f64::consts::FRAC_1_SQRT_2 + 10.0).max(min_rot_h),
            HeatmapColumnLabelAngle::Vertical90 => (max_col_lbl_w + 10.0).max(min_rot_h),
        }
    };
    HeatmapLabelMetrics { max_row_lbl_w, resolved_col_labels, col_lbl_proj_h }
}

pub(super) struct HeatmapCellTextStyle {
    pub(super) enabled: bool,
    pub(super) min_tile_size: Option<(f64, f64)>,
    pub(super) font_scale: f64,
    pub(super) format_val: fn(f64) -> String,
}

pub(super) struct HeatmapGridSpec<'a> {
    pub(super) grid: RectPt,
    pub(super) row_label_x: f64,
    pub(super) values: &'a [Vec<Option<f64>>],
    pub(super) row_labels: &'a [String],
    pub(super) resolved_col_labels: &'a [String],
    pub(super) row_order: &'a [usize],
    pub(super) col_order: &'a [usize],
    pub(super) ramp: &'a ColorRamp,
    pub(super) dom_lo: f64,
    pub(super) dom_hi: f64,
    pub(super) lbl_spec: HeatmapLabelSpec,
    pub(super) max_gap_frac: f64,
    pub(super) cell_border_alpha: u8,
    pub(super) cell_text: HeatmapCellTextStyle,
}

pub(super) struct HeatmapColorbarSpec<'a> {
    pub(super) ramp: &'a ColorRamp,
    pub(super) dom_lo: f64,
    pub(super) dom_hi: f64,
    pub(super) title: &'a str,
    pub(super) y_inset_pt: f64,
    pub(super) height_inset_pt: f64,
}

fn draw_heatmap_tile(scene: &mut ChartScene, tile_rect: RectPt, val_opt: Option<f64>, spec: &HeatmapGridSpec<'_>, show_cell_values: bool) {
    let cell_border = solid_stroke(Rgba8::rgba(255, 255, 255, spec.cell_border_alpha), 0.5, LineDashStyle::Solid);
    if let Some(val) = val_opt {
        let t = normalize_domain_fraction(val, spec.dom_lo, spec.dom_hi);
        let fill_color = spec.ramp.sample(t);
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(tile_rect),
            fill: Some(FillPaint::solid(fill_color)),
            stroke: Some(cell_border),
            clip: None,
        });
        if show_cell_values {
            let font_pt = crate::clamp_f64_safe(tile_rect.width.min(tile_rect.height) * spec.cell_text.font_scale, 5.5, 9.0);
            let ink = if Rgba8::WHITE.contrast_ratio(fill_color) >= Rgba8::BLACK.contrast_ratio(fill_color) { Rgba8::WHITE } else { Rgba8::BLACK };
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: RichText::plain((spec.cell_text.format_val)(val)),
                anchor_pt: PointPt::new(tile_rect.x + tile_rect.width * 0.5, tile_rect.y + tile_rect.height * 0.5 + font_pt * 0.35),
                anchor: TextAnchor::Middle,
                font_size_pt: font_pt,
                rotation_deg: 0.0,
                color: ink,
            }));
        }
    } else {
        let missing_border = solid_stroke(Rgba8::rgba(170, 176, 186, 180), 0.5, LineDashStyle::Solid);
        let missing_hatch = solid_stroke(Rgba8::rgba(150, 156, 166, 175), 0.65, LineDashStyle::Solid);
        scene.primitives.push(ScenePrimitive::Path { path: Path2D::rect(tile_rect), fill: None, stroke: Some(missing_border), clip: None });
        let mut slash = Path2D::new();
        path_move(&mut slash, PointPt::new(tile_rect.x, tile_rect.y + tile_rect.height));
        path_line(&mut slash, PointPt::new(tile_rect.x + tile_rect.width, tile_rect.y));
        scene.primitives.push(ScenePrimitive::Path { path: slash, fill: None, stroke: Some(missing_hatch), clip: None });
    }
}

/// Render heatmap tiles, missing-value hatching, centered value annotations, row labels, and
/// rotated column labels. Returns the computed row cell height (`cell_h`) for optional dendrograms.
pub(super) fn draw_heatmap_tiles_and_labels(scene: &mut ChartScene, spec: &HeatmapGridSpec<'_>) -> f64 {
    let n_rows = spec.row_order.len();
    let n_cols = spec.col_order.len();
    let grid = spec.grid;
    let cell_w = grid.width / (n_cols as f64);
    let cell_h = grid.height / (n_rows as f64);
    let gap = if spec.lbl_spec.cell_gap_pt.is_finite() {
        spec.lbl_spec.cell_gap_pt.clamp_or_lo(0.0, (cell_w.min(cell_h) * spec.max_gap_frac).max(0.0))
    } else {
        0.0
    };
    let half_gap = gap * 0.5;
    let show_cell_values =
        spec.cell_text.enabled && spec.cell_text.min_tile_size.is_none_or(|(min_w, min_h)| (cell_w - gap) >= min_w && (cell_h - gap) >= min_h);

    for (vis_row, &orig_row) in spec.row_order.iter().enumerate() {
        let Some(row_vals) = spec.values.get(orig_row) else { continue };
        let y = grid.y + (vis_row as f64) * cell_h;
        for (vis_col, &orig_col) in spec.col_order.iter().enumerate() {
            let x = grid.x + (vis_col as f64) * cell_w;
            let tile_rect = RectPt::new(x + half_gap, y + half_gap, (cell_w - gap).max(1.0), (cell_h - gap).max(1.0));
            let val_opt = row_vals.get(orig_col).copied().flatten().filter(|v| v.is_finite());
            draw_heatmap_tile(scene, tile_rect, val_opt, spec, show_cell_values);
        }

        let row_rich = match spec.lbl_spec.row_labels {
            HeatmapRowLabelMode::RowTitles => Some(RichText::plain(spec.row_labels.get(orig_row).map(String::as_str).unwrap_or(""))),
            HeatmapRowLabelMode::RowNumbers => Some(RichText::plain(format!("{}", orig_row + 1))),
            HeatmapRowLabelMode::None => None,
        };
        if let Some(rich) = row_rich {
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich,
                anchor_pt: PointPt::new(spec.row_label_x, y + cell_h * 0.5 + 3.0),
                anchor: TextAnchor::End,
                font_size_pt: 7.5,
                rotation_deg: 0.0,
                color: Rgba8::BLACK,
            }));
        }
    }

    for (vis_col, lbl) in spec.col_order.iter().filter_map(|&c| spec.resolved_col_labels.get(c)).enumerate() {
        let cx = grid.x + ((vis_col as f64) + 0.5) * cell_w;
        let (anchor_pt, anchor, rotation_deg) = match spec.lbl_spec.column_angle {
            HeatmapColumnLabelAngle::Horizontal0 => (PointPt::new(cx, grid.bottom() + 11.0), TextAnchor::Middle, 0.0),
            HeatmapColumnLabelAngle::Angled45 => (PointPt::new(cx + 2.0, grid.bottom() + 6.0), TextAnchor::End, -45.0),
            HeatmapColumnLabelAngle::Vertical90 => (PointPt::new(cx + 2.5, grid.bottom() + 6.0), TextAnchor::End, -90.0),
        };
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(lbl),
            anchor_pt,
            anchor,
            font_size_pt: 7.5,
            rotation_deg,
            color: Rgba8::BLACK,
        }));
    }

    cell_h
}

pub(super) fn draw_heatmap_border_and_colorbar(
    scene: &mut ChartScene,
    grid: RectPt,
    cb: &HeatmapColorbarSpec<'_>,
    style: &crate::ResolvedFigureStyle,
) {
    scene.primitives.push(ScenePrimitive::Path {
        path: Path2D::rect(grid),
        fill: None,
        stroke: Some(solid_stroke(Rgba8::BLACK, 0.85, LineDashStyle::Solid)),
        clip: None,
    });
    draw_colorbar(
        scene,
        cb.ramp,
        cb.dom_lo,
        cb.dom_hi,
        cb.title,
        RectPt::new(grid.right() + 10.0, grid.y + cb.y_inset_pt, 12.0, (grid.height - cb.height_inset_pt).max(24.0)),
        style,
    );
}

#[cfg(test)]
mod tests {
    use super::{cap_heatmap_dimensions, cap_symmetric_heatmap_dimension};

    #[test]
    fn cap_dimensions_cover_every_budget_branch() {
        let cap = |rows: usize, cols: usize| {
            let mut warnings = Vec::new();
            let out = cap_heatmap_dimensions(rows, cols, &mut warnings);
            assert_eq!(out.2, !warnings.is_empty(), "truncation must warn exactly when it truncates ({rows}x{cols})");
            out
        };
        // Exactly on the 25_000-cell budget with 250 columns: untouched, no warning.
        assert_eq!(cap(100, 250), (100, 250, false));
        // Columns over the 250 limit only: 10 x 250 = 2_500 cells fits, so only columns shrink.
        assert_eq!(cap(10, 300), (10, 250, true));
        // Columns over the limit and the capped 200 x 250 = 50_000 still over budget: rows kept,
        // columns = floor(25_000 / 200) = 125.
        assert_eq!(cap(200, 300), (200, 125, true));
        // Rows within limit, columns within limit, product over budget: 130 x 200 -> rows = 25_000 / 200 = 125.
        assert_eq!(cap(130, 200), (125, 200, true));
        // Both axes over their limits: 1_000 x 250 = 250_000 cells, scale = sqrt(25_000 / 250_000) = 0.3162,
        // rows = floor(1_000 * 0.3162) = 316, cols = floor(25_000 / 316) = 79 (316 * 79 = 24_964).
        assert_eq!(cap(2_000, 400), (316, 79, true));

        // Symmetric matrices keep a square leading block: floor(sqrt(25_000)) = 158 (158^2 = 24_964, 159^2 = 25_281).
        let sym = |n: usize| {
            let mut warnings = Vec::new();
            let out = cap_symmetric_heatmap_dimension(n, &mut warnings);
            assert_eq!(out.1, !warnings.is_empty());
            out
        };
        assert_eq!(sym(158), (158, false));
        assert_eq!(sym(159), (158, true));
        assert_eq!(sym(300), (158, true));
        assert_eq!(sym(4), (4, false));
    }
}
