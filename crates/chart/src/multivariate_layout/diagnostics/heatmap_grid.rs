//! Shared heatmap grid dimension capping, label measurement, tile/annotation rendering,
//! outer border, and colorbar helpers for [`super::heatmap`] and [`super::param_corr_heatmap`].

use curvebook_doc::{
    ColorChannelMapping, ColorScale, FigureStyleProfile, GraphSheet, HeatmapColumnLabelAngle, HeatmapColumnLabelMode, HeatmapLabelSpec,
    HeatmapRowLabelMode,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{ColorRamp, LineDashStyle, Rgba8};
use curvebook_text::RichText;

use crate::scales::{
    ContinuousColorSpec, apply_diverging_center_domain, draw_colorbar, emit_non_positive_log_color_warning, evaluate_continuous_color,
    is_diverging_ramp, sanitize_color_domain,
};
use crate::scene::{ChartScene, ChartWarning, FillPaint, Path2D, PointPt, PositionedText, RectPt, ScenePrimitive, TextAnchor};
use crate::survival_cat::{path_line, path_move, solid_stroke, text_metrics};

/// Type size of row and column names.
const HEATMAP_LABEL_PT: f64 = 7.5;
/// Names get smaller type down to this print minimum before some of them are left out.
const MIN_HEATMAP_LABEL_PT: f64 = 5.0;
/// Distance between lines of names, as a share of their type size, at which they stay apart.
const NAME_LINE_EM: f64 = 0.85;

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

pub(super) fn resolve_heatmap_color_spec(
    graph: &GraphSheet,
    clamp_fallback: impl FnOnce(ColorScale) -> (f64, f64),
    default_ramp: impl FnOnce() -> (ColorRamp, f64, f64),
    warnings: &mut Vec<ChartWarning>,
) -> ContinuousColorSpec {
    match graph.spec.multivariate.as_ref().map(|m| &m.color) {
        Some(ColorChannelMapping::Continuous { ramp, domain_clamp, scale, color_bins, lowclip, highclip, nan_color, center, .. }) => {
            let fallback = clamp_fallback(*scale);
            let (lo, hi) = match domain_clamp {
                Some((a, b)) => {
                    let (ca, cb) = apply_diverging_center_domain(ramp, *scale, *center, *a, *b);
                    sanitize_color_domain(*scale, ca, cb, fallback, warnings)
                }
                None => {
                    let (ca, cb) = apply_diverging_center_domain(ramp, *scale, *center, fallback.0, fallback.1);
                    let default_fb = if matches!(scale, ColorScale::Log10) { (1.0, 100.0) } else { (0.0, 1.0) };
                    sanitize_color_domain(*scale, ca, cb, default_fb, warnings)
                }
            };
            ContinuousColorSpec {
                ramp: ramp.clone(),
                dom_lo: lo,
                dom_hi: hi,
                scale: *scale,
                color_bins: *color_bins,
                lowclip: *lowclip,
                highclip: *highclip,
                nan_color: *nan_color,
                center: *center,
            }
        }
        _ => {
            let (ramp, lo, hi) = default_ramp();
            let center = (is_diverging_ramp(&ramp) && !matches!(graph.spec.figure_style.profile, FigureStyleProfile::LegacyV1)).then_some(0.0);
            let (lo, hi) = apply_diverging_center_domain(&ramp, ColorScale::Linear, center, lo, hi);
            ContinuousColorSpec::linear_default(ramp, lo, hi).with_center(center)
        }
    }
}

pub(super) struct HeatmapLabelMetrics {
    pub(super) max_row_lbl_w: f64,
    pub(super) resolved_col_labels: Vec<String>,
    pub(super) col_lbl_proj_h: f64,
    pub(super) col0_left_overhang_pt: f64,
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
    let col0_left_overhang_pt = if lbl_spec.column_angle == HeatmapColumnLabelAngle::Angled45
        && let Some(first_lbl) = resolved_col_labels.first()
    {
        text_metrics(first_lbl, 7.5, typography).width_pt * std::f64::consts::FRAC_1_SQRT_2
    } else {
        0.0
    };
    HeatmapLabelMetrics { max_row_lbl_w, resolved_col_labels, col_lbl_proj_h, col0_left_overhang_pt }
}

/// The angle that column names need when they run into each other on cells of this width.
pub(super) fn slant_for_colliding_names(
    lbl_spec: HeatmapLabelSpec,
    col_labels: &[String],
    cell_w: f64,
    typography: &curvebook_text::ExportTypography,
) -> Option<HeatmapColumnLabelAngle> {
    if lbl_spec.column_angle == HeatmapColumnLabelAngle::Angled45 {
        // Slanted names need more width than upright ones.
        let crowded = NameFit::lines(cell_w * std::f64::consts::FRAC_1_SQRT_2).step > 1;
        return crowded.then_some(HeatmapColumnLabelAngle::Vertical90);
    }
    let widths: Vec<f64> = col_labels.iter().map(|l| text_metrics(l, HEATMAP_LABEL_PT, typography).width_pt).collect();
    let collide = widths.windows(2).any(|w| w.iter().sum::<f64>() * 0.5 + 2.0 > cell_w);
    let slant =
        if cell_w >= HEATMAP_LABEL_PT * std::f64::consts::SQRT_2 { HeatmapColumnLabelAngle::Angled45 } else { HeatmapColumnLabelAngle::Vertical90 };
    (collide && lbl_spec.column_angle == HeatmapColumnLabelAngle::Horizontal0).then_some(slant)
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
    pub(super) color: &'a ContinuousColorSpec,
    pub(super) lbl_spec: HeatmapLabelSpec,
    /// Older figures keep every name, also where names run into each other.
    pub(super) keep_all_names: bool,
    pub(super) max_gap_frac: f64,
    pub(super) cell_border_alpha: u8,
    pub(super) cell_text: HeatmapCellTextStyle,
}

pub(super) struct HeatmapColorbarSpec<'a> {
    pub(super) color: &'a ContinuousColorSpec,
    pub(super) title: &'a str,
    pub(super) y_inset_pt: f64,
    pub(super) height_inset_pt: f64,
}

/// Every how many rows or columns a name is drawn, and in which type size.
#[derive(Clone, Copy)]
struct NameFit {
    step: usize,
    font_pt: f64,
}

impl NameFit {
    const ALL: Self = Self { step: 1, font_pt: HEATMAP_LABEL_PT };

    /// The least step with which names of `needed_pt` clear each other when they stand `pitch_pt` apart.
    fn thinned(pitch_pt: f64, needed_pt: f64) -> Self {
        Self { step: (1..1000).find(|k| (*k as f64) * pitch_pt >= needed_pt).unwrap_or(1000), ..Self::ALL }
    }

    /// Lines of text `pitch_pt` apart: smaller type first, and only then fewer names.
    fn lines(pitch_pt: f64) -> Self {
        let font_pt = HEATMAP_LABEL_PT.min(pitch_pt / NAME_LINE_EM);
        if font_pt >= MIN_HEATMAP_LABEL_PT { Self { step: 1, font_pt } } else { Self::thinned(pitch_pt, NAME_LINE_EM * HEATMAP_LABEL_PT) }
    }
}

/// How the names of rows and columns are drawn. A warning counts the names that are left out.
fn fit_heatmap_names(
    scene: &mut ChartScene,
    spec: &HeatmapGridSpec<'_>,
    cell_w: f64,
    cell_h: f64,
    typography: &curvebook_text::ExportTypography,
) -> (NameFit, NameFit) {
    if spec.keep_all_names {
        return (NameFit::ALL, NameFit::ALL);
    }
    let rows = if spec.lbl_spec.row_labels == HeatmapRowLabelMode::None { NameFit::ALL } else { NameFit::lines(cell_h) };
    let widest = || spec.resolved_col_labels.iter().map(|l| text_metrics(l, HEATMAP_LABEL_PT, typography).width_pt).fold(0.0_f64, f64::max);
    let cols = match spec.lbl_spec.column_angle {
        _ if spec.resolved_col_labels.is_empty() => NameFit::ALL,
        HeatmapColumnLabelAngle::Horizontal0 => NameFit::thinned(cell_w, widest() + 2.0),
        HeatmapColumnLabelAngle::Angled45 => NameFit::lines(cell_w * std::f64::consts::FRAC_1_SQRT_2),
        HeatmapColumnLabelAngle::Vertical90 => NameFit::lines(cell_w),
    };
    for (n, step, what, remedy) in [(spec.row_order.len(), rows.step, "row", "taller"), (spec.col_order.len(), cols.step, "column", "wider")] {
        let missing = n - n.div_ceil(step);
        if missing > 0 {
            scene.warnings.push(ChartWarning::new(
                "heatmap_names_omitted",
                format!("{missing} of {n} {what} names are left out because there is no room for them; make the figure {remedy} to show all"),
            ));
        }
    }
    (rows, cols)
}

fn draw_heatmap_tile(
    scene: &mut ChartScene,
    tile_rect: RectPt,
    val_opt: Option<f64>,
    spec: &HeatmapGridSpec<'_>,
    show_cell_values: bool,
    non_positive_log_count: &mut usize,
) {
    let cell_border = solid_stroke(Rgba8::rgba(255, 255, 255, spec.cell_border_alpha), 0.5, LineDashStyle::Solid);
    let eval = val_opt.map(|val| (val, evaluate_continuous_color(val, spec.color)));
    if let Some((_, res)) = &eval
        && res.non_positive_log
    {
        *non_positive_log_count += 1;
    }
    let fill_opt = match &eval {
        Some((_, res)) => res.color,
        None => spec.color.nan_color,
    };
    if let Some(fill_color) = fill_opt {
        scene.primitives.push(ScenePrimitive::Path {
            path: Path2D::rect(tile_rect),
            fill: Some(FillPaint::solid(fill_color)),
            stroke: Some(cell_border),
            clip: None,
        });
        if show_cell_values
            && let Some((val, res)) = eval
            && !res.non_positive_log
        {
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
pub(super) fn draw_heatmap_tiles_and_labels(
    scene: &mut ChartScene,
    spec: &HeatmapGridSpec<'_>,
    typography: &curvebook_text::ExportTypography,
) -> f64 {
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

    let (row_names, col_names) = fit_heatmap_names(scene, spec, cell_w, cell_h, typography);

    let mut non_positive_log_count = 0_usize;
    for (vis_row, &orig_row) in spec.row_order.iter().enumerate() {
        let Some(row_vals) = spec.values.get(orig_row) else { continue };
        let y = grid.y + (vis_row as f64) * cell_h;
        for (vis_col, &orig_col) in spec.col_order.iter().enumerate() {
            let x = grid.x + (vis_col as f64) * cell_w;
            let tile_rect = RectPt::new(x + half_gap, y + half_gap, (cell_w - gap).max(1.0), (cell_h - gap).max(1.0));
            let val_opt = row_vals.get(orig_col).copied().flatten().filter(|v| v.is_finite());
            draw_heatmap_tile(scene, tile_rect, val_opt, spec, show_cell_values, &mut non_positive_log_count);
        }

        let row_label_text = match spec.lbl_spec.row_labels {
            _ if vis_row % row_names.step != 0 => None,
            HeatmapRowLabelMode::RowTitles => Some(spec.row_labels.get(orig_row).map(String::as_str).unwrap_or("").to_owned()),
            HeatmapRowLabelMode::RowNumbers => Some(format!("{}", orig_row + 1)),
            HeatmapRowLabelMode::None => None,
        };
        if let Some(raw_row_lbl) = row_label_text {
            let max_row_w = (spec.row_label_x - 2.0).max(8.0);
            let fitted = crate::scales::truncate_plain_to_width_pt(&raw_row_lbl, max_row_w, row_names.font_pt, typography);
            scene.primitives.push(ScenePrimitive::Text(PositionedText {
                rich: RichText::plain(fitted),
                anchor_pt: PointPt::new(spec.row_label_x, y + cell_h * 0.5 + 0.4 * row_names.font_pt),
                anchor: TextAnchor::End,
                font_size_pt: row_names.font_pt,
                rotation_deg: 0.0,
                color: Rgba8::BLACK,
            }));
        }
    }

    for (vis_col, lbl) in spec.col_order.iter().filter_map(|&c| spec.resolved_col_labels.get(c)).enumerate().step_by(col_names.step) {
        let cx = grid.x + ((vis_col as f64) + 0.5) * cell_w;
        let (anchor_pt, anchor, rotation_deg, max_w) = match spec.lbl_spec.column_angle {
            HeatmapColumnLabelAngle::Horizontal0 => {
                let half_avail = (cx - 2.0).min(scene.width_pt - 2.0 - cx).max(4.0);
                (PointPt::new(cx, (grid.bottom() + 11.0).min(scene.height_pt - 2.0)), TextAnchor::Middle, 0.0, 2.0 * half_avail)
            }
            HeatmapColumnLabelAngle::Angled45 => {
                let ax = cx + 2.0;
                let ay = grid.bottom() + 6.0;
                let avail_left = (ax - 6.0).max(4.0);
                let avail_bot = (scene.height_pt - 6.0 - ay).max(4.0);
                let max_len = (avail_left.min(avail_bot) / std::f64::consts::FRAC_1_SQRT_2).max(8.0);
                (PointPt::new(ax, ay), TextAnchor::End, -45.0, max_len)
            }
            HeatmapColumnLabelAngle::Vertical90 => {
                let ax = (cx + col_names.font_pt / 3.0).max(8.0);
                let ay = grid.bottom() + 6.0;
                let max_len = (scene.height_pt - 4.0 - ay).max(8.0);
                (PointPt::new(ax, ay), TextAnchor::End, -90.0, max_len)
            }
        };
        let fitted = crate::scales::truncate_plain_to_width_pt(lbl, max_w, col_names.font_pt, typography);
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: RichText::plain(fitted),
            anchor_pt,
            anchor,
            font_size_pt: col_names.font_pt,
            rotation_deg,
            color: Rgba8::BLACK,
        }));
    }
    emit_non_positive_log_color_warning(non_positive_log_count, &mut scene.warnings);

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
        cb.color,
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

    #[test]
    fn heatmap_truncates_long_row_and_angled_vertical_column_labels_within_canvas() {
        use curvebook_doc::{
            Cell, DataSheet, DiagnosticPlotKind, GraphKind, GraphSheet, GroupedTable, HeatmapColumnLabelAngle, HeatmapRowLabelMode, ProjectDocument,
            SheetId, SizePt, SubcolumnMode, TableArchetype,
        };
        use curvebook_text::{ExportTypography, measure_text_pt_with_typography};

        use crate::{ScenePrimitive, compile_graph};

        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 3, 2).expect("grp");
        grp.row_titles =
            vec!["Extremely Long Gene Expression Pathway Row Title Alpha".into(), "Extremely Long Gene Expression Pathway Row Title Beta".into()];
        for (c, ds_col) in grp.data_sets.iter_mut().enumerate() {
            ds_col.title = format!("ExtremelyLongTreatmentConditionColumnName_{c}");
            ds_col.cells[0][0] = Cell::number((c + 1) as f64);
            ds_col.cells[1][0] = Cell::number((c + 2) as f64);
        }
        let ds = DataSheet::new(SheetId::new("hm-clip"), "HmClip", TableArchetype::Grouped(grp)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add ds");
        let typo = ExportTypography::default();

        for (angle, row_mode) in [
            (HeatmapColumnLabelAngle::Angled45, HeatmapRowLabelMode::RowTitles),
            (HeatmapColumnLabelAngle::Angled45, HeatmapRowLabelMode::None),
            (HeatmapColumnLabelAngle::Vertical90, HeatmapRowLabelMode::RowTitles),
        ] {
            let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-hm-clip"), &ds).expect("gs");
            gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::Heatmap);
            gs.spec.canvas_size_pt = SizePt { width: 220.0, height: 150.0 };
            gs.spec.heatmap_labels.column_angle = angle;
            gs.spec.heatmap_labels.row_labels = row_mode;
            let scene = compile_graph(&gs, &doc).expect("compile");
            for p in &scene.primitives {
                if let ScenePrimitive::Text(t) = p {
                    let w = measure_text_pt_with_typography(&t.rich, t.font_size_pt, &typo, None).width_pt;
                    if (t.rotation_deg - (-45.0)).abs() < 1e-6 {
                        let proj = w * std::f64::consts::FRAC_1_SQRT_2;
                        assert!(t.anchor_pt.x - proj >= -0.5, "angled45 col label clipped left: {}", t.rich.plain_text());
                        assert!(t.anchor_pt.y + proj <= scene.height_pt + 0.5, "angled45 col label clipped bottom: {}", t.rich.plain_text());
                    } else if (t.rotation_deg - (-90.0)).abs() < 1e-6 {
                        assert!(t.anchor_pt.y + w <= scene.height_pt + 0.5, "vertical90 col label clipped bottom: {}", t.rich.plain_text());
                    } else if t.rotation_deg == 0.0 && t.anchor == crate::TextAnchor::End {
                        assert!(t.anchor_pt.x - w >= -0.5, "row label clipped left: {}", t.rich.plain_text());
                    }
                }
            }
        }
    }
}
