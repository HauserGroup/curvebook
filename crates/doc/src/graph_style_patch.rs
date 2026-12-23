//! Serializable visual style snapshots for copying and pasting formatting across [`GraphSpec`]s.
//!
//! [`GraphStyleSnapshot`] captures visual styling only — palette, paper background, canvas size,
//! frame preset, axis styling, typography/stroke/marker/spacing roles, legend placement/style,
//! and default line/marker/error-bar sizing — while never capturing or overwriting data bindings
//! (`primary_source_sheet_id`, series columns), graph/axis titles, axis data ranges/scales,
//! regression overlays, pairwise brackets, or annotations.

use curvebook_palette::{LineDashStyle, PaletteId, Rgba8};

use crate::error::DocError;
use crate::figure_style::{FigureStyle, FigureStyleDefaults, figure_style_defaults};
use crate::graph::{
    AspectMode, AxisSpec, BreakOrnament, FramePreset, GraphAxisScale, GraphKind, GraphSpec, GraphicalDataObject, LegendSpec, MultivariatePlotMode,
    TickDirection, TickLabelFormat,
};
use crate::ids::SizePt;

fn default_true() -> bool {
    true
}

const fn default_axis_stroke_width_pt() -> f64 {
    1.0
}

const fn default_axis_gap_width_pt() -> f64 {
    8.0
}

fn is_pure_numeric_tick_format(fmt: TickLabelFormat) -> bool {
    matches!(fmt, TickLabelFormat::Decimal | TickLabelFormat::PowerOfTenSuperscript | TickLabelFormat::ScientificE | TickLabelFormat::EngineeringSi)
}

fn copy_role_field(donor_override: Option<f64>, donor_default: f64, target_default: f64) -> Option<f64> {
    const EPS: f64 = 1e-9;
    match donor_override {
        Some(v) => Some(v),
        None => {
            if (donor_default - target_default).abs() <= EPS {
                None
            } else {
                Some(donor_default)
            }
        }
    }
}

/// Visual formatting snapshot for a single graph axis (`x_axis`, `y_axis`, or `y2_axis`).
///
/// Captures spine/tick styling only — excludes axis `title`, segment data ranges (`min`/`max`),
/// segment scales, thresholds, additional ticks, and autolimit margins.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AxisStyleSnapshot {
    /// Spine and tick-mark stroke width in typographic points (`>= 0.0`, finite).
    #[serde(default = "default_axis_stroke_width_pt")]
    pub stroke_width_pt: f64,
    /// Visual break-mark symbol drawn at segment boundaries when an axis is broken.
    #[serde(default)]
    pub break_ornament: BreakOrnament,
    /// Direction in which major and minor axis tick marks protrude from the axis spine.
    #[serde(default)]
    pub tick_direction: TickDirection,
    /// When `true`, renders numeric or categorical tick labels alongside tick marks.
    #[serde(default = "default_true")]
    pub show_tick_labels: bool,
    /// Physical gap width in typographic points inserted between adjacent discontinuous segments.
    #[serde(default = "default_axis_gap_width_pt")]
    pub gap_width_pt: f64,
    /// Numeric or categorical formatting applied to major tick labels.
    #[serde(default)]
    pub tick_format: TickLabelFormat,
    /// Rotation angle of tick labels in degrees.
    #[serde(default)]
    pub tick_angle_deg: f64,
    /// Primary segment scale on the donor axis, used to guard pure-numeric tick-format transfer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub primary_scale: Option<GraphAxisScale>,
}

impl Default for AxisStyleSnapshot {
    fn default() -> Self {
        Self {
            stroke_width_pt: default_axis_stroke_width_pt(),
            break_ornament: BreakOrnament::default(),
            tick_direction: TickDirection::default(),
            show_tick_labels: true,
            gap_width_pt: default_axis_gap_width_pt(),
            tick_format: TickLabelFormat::default(),
            tick_angle_deg: 0.0,
            primary_scale: Some(GraphAxisScale::Linear),
        }
    }
}

impl AxisStyleSnapshot {
    /// Extract visual styling from `axis` without capturing its title or data ranges.
    #[must_use]
    pub fn from_axis(axis: &AxisSpec) -> Self {
        Self {
            stroke_width_pt: axis.stroke_width_pt,
            break_ornament: axis.break_ornament,
            tick_direction: axis.tick_direction,
            show_tick_labels: axis.show_tick_labels,
            gap_width_pt: axis.gap_width_pt,
            tick_format: axis.tick_format,
            tick_angle_deg: axis.tick_angle_deg,
            primary_scale: axis.segments.first().map(|s| s.scale),
        }
    }

    /// Apply this visual axis style to `target` without touching its title, segments, or thresholds.
    pub fn apply_to(&self, target: &mut AxisSpec) {
        target.stroke_width_pt = self.stroke_width_pt;
        target.break_ornament = self.break_ornament;
        target.tick_direction = self.tick_direction;
        target.show_tick_labels = self.show_tick_labels;
        target.gap_width_pt = self.gap_width_pt;
        let target_scale = target.segments.first().map(|s| s.scale);
        let scale_compatible = self.primary_scale.is_none() || self.primary_scale == target_scale;
        if scale_compatible && is_pure_numeric_tick_format(self.tick_format) && is_pure_numeric_tick_format(target.tick_format) {
            target.tick_format = self.tick_format;
        }
        target.tick_angle_deg = self.tick_angle_deg;
    }

    /// Validate that all numeric axis style properties are finite and in valid ranges.
    pub fn validate(&self, field: &'static str) -> Result<(), DocError> {
        if !self.stroke_width_pt.is_finite() || self.stroke_width_pt < 0.0 {
            return Err(DocError::InvalidGraphSpec { field, reason: "axis stroke_width_pt must be finite and >= 0" });
        }
        if !self.gap_width_pt.is_finite() || self.gap_width_pt < 0.0 {
            return Err(DocError::InvalidGraphSpec { field, reason: "axis gap_width_pt must be finite and >= 0" });
        }
        if !self.tick_angle_deg.is_finite() || !(-360.0..=360.0).contains(&self.tick_angle_deg) {
            return Err(DocError::InvalidGraphSpec { field, reason: "axis tick_angle_deg must be finite and in [-360, 360]" });
        }
        Ok(())
    }
}

/// Typed, serde-serializable visual style snapshot extracted from a [`GraphSpec`].
///
/// Captures visual formatting only (palette, background fill, optional canvas dimensions,
/// frame preset, axis styling, figure typography/stroke/marker/spacing roles, legend placement
/// and frame style, and default line/marker/error-bar sizing). Applying a snapshot to another
/// [`GraphSpec`] never alters `primary_source_sheet_id`, series data bindings, axis titles or
/// data ranges, regression overlays, or annotations.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GraphStyleSnapshot {
    /// Categorical color palette applied to palette-bound series.
    #[serde(default)]
    pub palette: PaletteId,
    /// Optional solid canvas background fill color (`None` = transparent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paper_fill: Option<Rgba8>,
    /// Optional figure canvas dimensions in typographic points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub canvas_size_pt: Option<SizePt>,
    /// Axis spine arrangement preset.
    #[serde(default)]
    pub frame_preset: FramePreset,
    /// Horizontal *X* axis visual formatting.
    #[serde(default)]
    pub x_axis: AxisStyleSnapshot,
    /// Primary left vertical *Y* axis visual formatting.
    #[serde(default)]
    pub y_axis: AxisStyleSnapshot,
    /// Optional secondary right vertical *Y2* axis visual formatting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y2_axis: Option<AxisStyleSnapshot>,
    /// Legend visibility, placement, border, mode, and ordering.
    #[serde(default)]
    pub legend: LegendSpec,
    /// Figure-style typography, stroke, marker, and spacing role overrides.
    #[serde(default)]
    pub figure_style: FigureStyle,
    /// Optional default connecting-line stroke width in typographic points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_line_width_pt: Option<f64>,
    /// Optional default point-marker diameter in typographic points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_marker_size_pt: Option<f64>,
    /// Optional default error-bar line dash style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_error_bar_dash: Option<LineDashStyle>,
    /// Optional default error-bar stroke width in typographic points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_error_bar_stroke_width_pt: Option<f64>,
    /// Optional default error-bar cap width in typographic points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_error_bar_cap_width_pt: Option<f64>,
    /// Plot-box aspect ratio constraint (`Auto`, `DataAspect`, or `Fixed(ratio)`).
    #[serde(default)]
    pub aspect_mode: AspectMode,
    /// Optional donor graph family used to resolve inherited figure-style profile defaults.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_kind: Option<GraphKind>,
}

impl Default for GraphStyleSnapshot {
    fn default() -> Self {
        Self {
            palette: PaletteId::default(),
            paper_fill: Some(Rgba8::WHITE),
            canvas_size_pt: None,
            frame_preset: FramePreset::default(),
            x_axis: AxisStyleSnapshot::default(),
            y_axis: AxisStyleSnapshot::default(),
            y2_axis: None,
            legend: LegendSpec::default(),
            figure_style: FigureStyle::default(),
            default_line_width_pt: None,
            default_marker_size_pt: None,
            default_error_bar_dash: None,
            default_error_bar_stroke_width_pt: None,
            default_error_bar_cap_width_pt: None,
            aspect_mode: AspectMode::default(),
            source_kind: None,
        }
    }
}

impl GraphStyleSnapshot {
    /// Validate that every numeric field in this style snapshot is finite and within valid bounds.
    pub fn validate(&self) -> Result<(), DocError> {
        if let Some(size) = self.canvas_size_pt
            && (!size.width.is_finite() || !size.height.is_finite() || size.width <= 0.0 || size.height <= 0.0)
        {
            return Err(DocError::InvalidGraphSpec {
                field: "style.canvas_size_pt",
                reason: "canvas_size_pt width and height must be finite and > 0",
            });
        }
        self.x_axis.validate("style.x_axis")?;
        self.y_axis.validate("style.y_axis")?;
        if let Some(y2) = &self.y2_axis {
            y2.validate("style.y2_axis")?;
        }
        if let Some((lx, ly)) = self.legend.position_pt
            && (!lx.is_finite() || !ly.is_finite())
        {
            return Err(DocError::InvalidGraphSpec { field: "style.legend.position_pt", reason: "legend position_pt coordinates must be finite" });
        }
        self.figure_style.validate()?;
        for (field, val) in [
            ("style.default_line_width_pt", self.default_line_width_pt),
            ("style.default_marker_size_pt", self.default_marker_size_pt),
            ("style.default_error_bar_stroke_width_pt", self.default_error_bar_stroke_width_pt),
            ("style.default_error_bar_cap_width_pt", self.default_error_bar_cap_width_pt),
        ] {
            if let Some(v) = val
                && (!v.is_finite() || v <= 0.0)
            {
                return Err(DocError::InvalidGraphSpec { field, reason: "style dimension must be finite and > 0" });
            }
        }
        if let AspectMode::Fixed(ratio) = self.aspect_mode
            && (!ratio.is_finite() || ratio <= 0.0)
        {
            return Err(DocError::InvalidGraphSpec { field: "style.aspect_mode", reason: "fixed aspect_mode ratio must be finite and > 0" });
        }
        Ok(())
    }
}

/// Stored widths and sizes at which an unflagged series inherits the figure's role.
const INHERITED_LINE_WIDTH_PT: f64 = 1.5;
const INHERITED_MARKER_SIZE_PT: f64 = 5.0;

/// Line width set on the first series that sets one. A series that only stores the inherited value
/// has no width of its own to copy.
fn first_series_line_width_pt(spec: &GraphSpec) -> Option<f64> {
    spec.series.iter().find_map(|s| {
        let stored = match &s.gdo {
            GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => l.stroke_width_pt,
            GraphicalDataObject::BeforeAfterLines { stroke_width_pt, .. } | GraphicalDataObject::KaplanMeierStep { stroke_width_pt, .. } => {
                *stroke_width_pt
            }
            _ => return None,
        };
        (s.style_overrides.line_stroke_width_pt || (stored - INHERITED_LINE_WIDTH_PT).abs() > 1e-9).then_some(stored)
    })
}

/// Marker size set on the first series that sets one.
fn first_series_marker_size_pt(spec: &GraphSpec) -> Option<f64> {
    spec.series.iter().find_map(|s| {
        let stored = s.gdo.marker_style()?.size_pt;
        (s.style_overrides.marker_size_pt || (stored - INHERITED_MARKER_SIZE_PT).abs() > 1e-9).then_some(stored)
    })
}

fn first_y_error_bar(spec: &GraphSpec) -> Option<crate::graph::ErrorBarSpec> {
    spec.series.first().and_then(|s| s.y_error_bars).or_else(|| match spec.multivariate.as_ref().map(|m| &m.plot_mode) {
        Some(MultivariatePlotMode::CategoricalSummary { y_error_bars, .. }) => *y_error_bars,
        _ => None,
    })
}

fn apply_figure_style_roles(
    target: &mut FigureStyle,
    donor: &FigureStyle,
    donor_defaults: &FigureStyleDefaults,
    target_defaults: &FigureStyleDefaults,
) {
    let d_tr = &donor.type_roles;
    let t_tr = &mut target.type_roles;
    t_tr.title_pt = copy_role_field(d_tr.title_pt, donor_defaults.title_pt, target_defaults.title_pt);
    t_tr.axis_title_pt = copy_role_field(d_tr.axis_title_pt, donor_defaults.axis_title_pt, target_defaults.axis_title_pt);
    t_tr.tick_pt = copy_role_field(d_tr.tick_pt, donor_defaults.tick_pt, target_defaults.tick_pt);
    t_tr.legend_pt = copy_role_field(d_tr.legend_pt, donor_defaults.legend_pt, target_defaults.legend_pt);
    t_tr.annotation_pt = copy_role_field(d_tr.annotation_pt, donor_defaults.annotation_pt, target_defaults.annotation_pt);
    t_tr.dense_pt = copy_role_field(d_tr.dense_pt, donor_defaults.dense_pt, target_defaults.dense_pt);
    t_tr.badge_pt = copy_role_field(d_tr.badge_pt, donor_defaults.badge_pt, target_defaults.badge_pt);

    let d_sr = &donor.stroke_roles;
    let t_sr = &mut target.stroke_roles;
    t_sr.axis_pt = copy_role_field(d_sr.axis_pt, donor_defaults.axis_pt, target_defaults.axis_pt);
    t_sr.tick_length_pt = copy_role_field(d_sr.tick_length_pt, donor_defaults.tick_length_pt, target_defaults.tick_length_pt);
    t_sr.error_bar_pt = copy_role_field(d_sr.error_bar_pt, donor_defaults.error_bar_pt, target_defaults.error_bar_pt);
    t_sr.error_cap_width_pt = copy_role_field(d_sr.error_cap_width_pt, donor_defaults.error_cap_width_pt, target_defaults.error_cap_width_pt);
    t_sr.error_bar_dash = d_sr.error_bar_dash;
    t_sr.data_line_pt = copy_role_field(d_sr.data_line_pt, donor_defaults.data_line_pt, target_defaults.data_line_pt);
    t_sr.fit_curve_pt = copy_role_field(d_sr.fit_curve_pt, donor_defaults.fit_curve_pt, target_defaults.fit_curve_pt);
    t_sr.reference_pt = copy_role_field(d_sr.reference_pt, donor_defaults.reference_pt, target_defaults.reference_pt);
    t_sr.grid_pt = copy_role_field(d_sr.grid_pt, donor_defaults.grid_pt, target_defaults.grid_pt);
    t_sr.arrow_pt = copy_role_field(d_sr.arrow_pt, donor_defaults.arrow_pt, target_defaults.arrow_pt);
    t_sr.leader_pt = copy_role_field(d_sr.leader_pt, donor_defaults.leader_pt, target_defaults.leader_pt);

    let d_mr = &donor.marker_role;
    let t_mr = &mut target.marker_role;
    t_mr.diameter_pt = copy_role_field(d_mr.diameter_pt, donor_defaults.marker_diameter_pt, target_defaults.marker_diameter_pt);
    t_mr.outline_pt = copy_role_field(d_mr.outline_pt, donor_defaults.marker_outline_pt, target_defaults.marker_outline_pt);
    t_mr.shape_cycle.clone_from(&d_mr.shape_cycle);

    let d_sp = &donor.spacing;
    let t_sp = &mut target.spacing;
    t_sp.xs_pt = copy_role_field(d_sp.xs_pt, donor_defaults.spacing_xs_pt, target_defaults.spacing_xs_pt);
    t_sp.sm_pt = copy_role_field(d_sp.sm_pt, donor_defaults.spacing_sm_pt, target_defaults.spacing_sm_pt);
    t_sp.md_pt = copy_role_field(d_sp.md_pt, donor_defaults.spacing_md_pt, target_defaults.spacing_md_pt);
    t_sp.lg_pt = copy_role_field(d_sp.lg_pt, donor_defaults.spacing_lg_pt, target_defaults.spacing_lg_pt);
    t_sp.xl_pt = copy_role_field(d_sp.xl_pt, donor_defaults.spacing_xl_pt, target_defaults.spacing_xl_pt);
}

impl GraphSpec {
    /// Extract a serializable visual [`GraphStyleSnapshot`] from this graph without capturing
    /// data bindings, titles, axis ranges, regression overlays, or annotations.
    #[must_use]
    pub fn extract_style(&self) -> GraphStyleSnapshot {
        let eb = first_y_error_bar(self);
        GraphStyleSnapshot {
            palette: self.palette,
            paper_fill: self.paper_fill,
            canvas_size_pt: Some(self.canvas_size_pt),
            frame_preset: self.frame_preset,
            x_axis: AxisStyleSnapshot::from_axis(&self.x_axis),
            y_axis: AxisStyleSnapshot::from_axis(&self.y_axis),
            y2_axis: self.y2_axis.as_ref().map(AxisStyleSnapshot::from_axis),
            legend: self.legend,
            figure_style: self.figure_style.clone(),
            default_line_width_pt: self.figure_style.stroke_roles.data_line_pt.or_else(|| first_series_line_width_pt(self)),
            default_marker_size_pt: self.figure_style.marker_role.diameter_pt.or_else(|| first_series_marker_size_pt(self)),
            default_error_bar_dash: eb.and_then(|e| e.dash_style).or(self.figure_style.stroke_roles.error_bar_dash),
            default_error_bar_stroke_width_pt: eb.and_then(|e| e.stroke_width_pt).or(self.figure_style.stroke_roles.error_bar_pt),
            default_error_bar_cap_width_pt: eb.and_then(|e| e.cap_width_pt).or(self.figure_style.stroke_roles.error_cap_width_pt),
            aspect_mode: self.aspect_mode,
            source_kind: Some(self.kind),
        }
    }

    /// Apply a visual [`GraphStyleSnapshot`] onto this graph without altering
    /// `primary_source_sheet_id`, series data bindings, axis titles or ranges, regression
    /// overlays, comparisons, or annotations.
    pub fn apply_style(&mut self, snapshot: &GraphStyleSnapshot) {
        let donor_kind = snapshot.source_kind.unwrap_or(self.kind);
        let donor_defaults = figure_style_defaults(snapshot.figure_style.profile, donor_kind);
        let target_defaults = figure_style_defaults(self.figure_style.profile, self.kind);

        self.set_palette(snapshot.palette);
        self.paper_fill = snapshot.paper_fill;
        if let Some(size) = snapshot.canvas_size_pt
            && size.width.is_finite()
            && size.height.is_finite()
            && size.width > 0.0
            && size.height > 0.0
        {
            self.canvas_size_pt = size;
        }
        self.frame_preset = snapshot.frame_preset;
        self.aspect_mode = snapshot.aspect_mode;

        snapshot.x_axis.apply_to(&mut self.x_axis);
        snapshot.y_axis.apply_to(&mut self.y_axis);
        if let Some(target_y2) = &mut self.y2_axis {
            let donor_y2 = snapshot.y2_axis.as_ref().unwrap_or(&snapshot.y_axis);
            donor_y2.apply_to(target_y2);
        }

        self.legend = snapshot.legend;

        apply_figure_style_roles(&mut self.figure_style, &snapshot.figure_style, &donor_defaults, &target_defaults);

        if let Some(w) = snapshot.default_line_width_pt.filter(|v| v.is_finite() && *v > 0.0) {
            self.figure_style.stroke_roles.data_line_pt = Some(w);
        }
        if let Some(d) = snapshot.default_marker_size_pt.filter(|v| v.is_finite() && *v > 0.0) {
            self.figure_style.marker_role.diameter_pt = Some(d);
        }
        if let Some(dash) = snapshot.default_error_bar_dash {
            self.figure_style.stroke_roles.error_bar_dash = Some(dash);
        }
        if let Some(w) = snapshot.default_error_bar_stroke_width_pt.filter(|v| v.is_finite() && *v > 0.0) {
            self.figure_style.stroke_roles.error_bar_pt = Some(w);
        }
        if let Some(c) = snapshot.default_error_bar_cap_width_pt.filter(|v| v.is_finite() && *v > 0.0) {
            self.figure_style.stroke_roles.error_cap_width_pt = Some(c);
        }

        for series in &mut self.series {
            if let Some(line_w) = snapshot.default_line_width_pt.filter(|v| v.is_finite() && *v > 0.0)
                && !series.style_overrides.line_stroke_width_pt
            {
                match &mut series.gdo {
                    GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => {
                        l.stroke_width_pt = line_w;
                    }
                    GraphicalDataObject::BeforeAfterLines { stroke_width_pt, .. } | GraphicalDataObject::KaplanMeierStep { stroke_width_pt, .. } => {
                        *stroke_width_pt = line_w;
                    }
                    _ => {}
                }
            }
            if let Some(marker_sz) = snapshot.default_marker_size_pt.filter(|v| v.is_finite() && *v > 0.0)
                && !series.style_overrides.marker_size_pt
            {
                match &mut series.gdo {
                    GraphicalDataObject::ScatterAndLine { marker: Some(m), .. }
                    | GraphicalDataObject::BeforeAfterLines { marker: Some(m), .. }
                    | GraphicalDataObject::Raincloud { marker: Some(m), .. } => {
                        m.size_pt = marker_sz;
                    }
                    GraphicalDataObject::AlignedDotPlot { marker, .. } => {
                        marker.size_pt = marker_sz;
                    }
                    _ => {}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use curvebook_palette::{PaletteId, Rgba8};

    use super::{AxisStyleSnapshot, GraphStyleSnapshot};
    use crate::archetypes::{TableArchetype, XyTable};
    use crate::cell::SubcolumnMode;
    use crate::graph::{
        BreakOrnament, FramePreset, GraphSpec, GraphicalDataObject, LegendMode, RegressionOverlaySpec, TickDirection, TickLabelFormat,
    };
    use crate::ids::{SheetId, SizePt};
    use crate::links::DataSheet;

    fn make_xy_graph(sheet_id: &str, title: &str, x_title: &str, y_title: &str) -> GraphSpec {
        let table = XyTable::new(SubcolumnMode::Single, 2, 4).expect("xy table");
        let ds = DataSheet::new(sheet_id, title, TableArchetype::Xy(table)).expect("data sheet");
        let mut spec = GraphSpec::default_for_data_sheet(&ds);
        spec.title = title.to_owned();
        spec.x_axis.title = x_title.to_owned();
        spec.y_axis.title = y_title.to_owned();
        spec
    }

    fn assert_visuals_transferred(target: &GraphSpec) {
        assert_eq!(target.palette, PaletteId::PaulTolMuted);
        assert_eq!(target.paper_fill, Some(Rgba8::rgba(248, 249, 250, 255)));
        assert_eq!(target.canvas_size_pt, SizePt::new(320.0, 240.0));
        assert_eq!(target.frame_preset, FramePreset::PlainBoxed);
        assert!((target.x_axis.stroke_width_pt - 1.75).abs() < 1e-9);
        assert_eq!(target.x_axis.tick_direction, TickDirection::Inside);
        assert_eq!(target.x_axis.break_ornament, BreakOrnament::Zigzag);
        assert_eq!(target.x_axis.tick_format, TickLabelFormat::ScientificE);
        assert!((target.x_axis.tick_angle_deg - 45.0).abs() < 1e-9);
        assert!((target.y_axis.stroke_width_pt - 1.5).abs() < 1e-9);
        assert!(!target.y_axis.show_tick_labels);
        assert!(target.legend.bordered);
        assert_eq!(target.legend.mode, LegendMode::LegendOnly);
        assert!(target.legend.reverse_order);
        assert_eq!(target.legend.position_pt, Some((210.0, 24.0)));
        assert_eq!(target.figure_style.type_roles.title_pt, Some(14.0));
        assert_eq!(target.figure_style.type_roles.axis_title_pt, Some(11.0));
        assert_eq!(target.figure_style.stroke_roles.data_line_pt, Some(2.25));
        assert_eq!(target.figure_style.marker_role.diameter_pt, Some(7.0));
        if let Some(s) = target.series.first()
            && let GraphicalDataObject::ScatterAndLine { marker: Some(m), .. } = &s.gdo
        {
            assert!((m.size_pt - 7.0).abs() < 1e-9);
        }
    }

    #[test]
    fn graph_style_snapshot_round_trip_transfers_visuals_without_touching_data_or_ranges() {
        let mut donor = make_xy_graph("data-donor", "Donor Curve", "Concentration (nM)", "Response (%)");
        donor.set_palette(PaletteId::PaulTolMuted);
        donor.paper_fill = Some(Rgba8::rgba(248, 249, 250, 255));
        donor.canvas_size_pt = SizePt::new(320.0, 240.0);
        donor.frame_preset = FramePreset::PlainBoxed;
        donor.x_axis.stroke_width_pt = 1.75;
        donor.x_axis.tick_direction = TickDirection::Inside;
        donor.x_axis.break_ornament = BreakOrnament::Zigzag;
        donor.x_axis.tick_format = TickLabelFormat::ScientificE;
        donor.x_axis.tick_angle_deg = 45.0;
        donor.y_axis.stroke_width_pt = 1.5;
        donor.y_axis.show_tick_labels = false;
        donor.legend.bordered = true;
        donor.legend.mode = LegendMode::LegendOnly;
        donor.legend.reverse_order = true;
        donor.legend.position_pt = Some((210.0, 24.0));
        donor.figure_style.type_roles.title_pt = Some(14.0);
        donor.figure_style.type_roles.axis_title_pt = Some(11.0);
        donor.figure_style.stroke_roles.data_line_pt = Some(2.25);
        donor.figure_style.marker_role.diameter_pt = Some(7.0);

        let snap = donor.extract_style();
        let json_str = serde_json::to_string(&snap).expect("serialize snapshot");
        let decoded: GraphStyleSnapshot = serde_json::from_str(&json_str).expect("deserialize snapshot");
        assert_eq!(snap, decoded);
        decoded.validate().expect("valid snapshot");

        let mut target = make_xy_graph("data-target", "Target Assay", "Time (min)", "Absorbance (AU)");
        let x_seg = target.x_axis.segments.first_mut().expect("x segment");
        x_seg.min = Some(0.0);
        x_seg.max = Some(60.0);
        let y_seg = target.y_axis.segments.first_mut().expect("y segment");
        y_seg.min = Some(-5.0);
        y_seg.max = Some(120.0);
        target.series.first_mut().expect("first series").regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: SheetId::new("res-fit-1"),
            sample_segments: 256,
            show_confidence_band: true,
            show_prediction_band: false,
            shaded_ribbon: true,
        });
        let orig_source = target.primary_source_sheet_id.clone();
        let orig_series_source = target.series.first().expect("first series").source_sheet_id.clone();
        let orig_overlay = target.series.first().expect("first series").regression_overlay.clone();

        target.apply_style(&decoded);
        assert_visuals_transferred(&target);

        // Data bindings, titles, axis ranges, and regression overlays strictly preserved
        assert_eq!(target.primary_source_sheet_id, orig_source);
        assert_eq!(target.series.first().expect("first series").source_sheet_id, orig_series_source);
        assert_eq!(target.series.first().expect("first series").regression_overlay, orig_overlay);
        assert_eq!(target.title, "Target Assay");
        assert_eq!(target.x_axis.title, "Time (min)");
        assert_eq!(target.y_axis.title, "Absorbance (AU)");
        assert_eq!(target.x_axis.segments.first().expect("x segment").min, Some(0.0));
        assert_eq!(target.x_axis.segments.first().expect("x segment").max, Some(60.0));
        assert_eq!(target.y_axis.segments.first().expect("y segment").min, Some(-5.0));
        assert_eq!(target.y_axis.segments.first().expect("y segment").max, Some(120.0));
    }

    #[test]
    fn graph_style_snapshot_validation_rejects_non_finite_and_negative_dims() {
        let mut snap = GraphStyleSnapshot { x_axis: AxisStyleSnapshot { stroke_width_pt: -1.0, ..Default::default() }, ..Default::default() };
        assert!(snap.validate().is_err());

        snap.x_axis.stroke_width_pt = 1.0;
        snap.default_line_width_pt = Some(f64::NAN);
        assert!(snap.validate().is_err());

        snap.default_line_width_pt = Some(0.0);
        assert!(snap.validate().is_err());
    }

    #[test]
    fn copying_a_style_takes_only_the_widths_and_sizes_the_user_set() {
        let mut donor = make_xy_graph("data-donor", "Donor", "X", "Y");
        assert_eq!(donor.extract_style().default_marker_size_pt, None, "an inherited size is not a size of the donor");
        assert_eq!(donor.extract_style().default_line_width_pt, None);

        // The default value set by hand is still a choice.
        let series = donor.series.first_mut().expect("series");
        series.style_overrides.marker_size_pt = true;
        let stored = series.gdo.marker_style().expect("marker").size_pt;
        assert_eq!(donor.extract_style().default_marker_size_pt, Some(stored));
    }

    #[test]
    fn applying_a_style_keeps_error_bar_styling_of_single_series() {
        use curvebook_palette::LineDashStyle;

        let mut target = make_xy_graph("data-target", "Target", "X", "Y");
        let own = crate::graph::ErrorBarSpec {
            stroke_width_pt: Some(3.0),
            cap_width_pt: Some(9.0),
            dash_style: Some(LineDashStyle::Dotted),
            ..Default::default()
        };
        target.series.first_mut().expect("series").y_error_bars = Some(own);
        let snap = GraphStyleSnapshot {
            default_error_bar_stroke_width_pt: Some(0.75),
            default_error_bar_cap_width_pt: Some(4.0),
            default_error_bar_dash: Some(LineDashStyle::Solid),
            ..GraphStyleSnapshot::default()
        };
        target.apply_style(&snap);
        assert_eq!(target.series.first().expect("series").y_error_bars, Some(own));
        assert_eq!(target.figure_style.stroke_roles.error_bar_pt, Some(0.75));
        assert_eq!(target.figure_style.stroke_roles.error_cap_width_pt, Some(4.0));
    }
}
