//! Selective style cloning (`graph.applyStyleFrom`) and graphical data object style helpers.

use curvebook_palette::{ColorRamp, FillPattern, LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, PaletteId, Rgba8};

use super::annotations::GraphAnnotation;
use super::axis::{AxisSpec, TickLabelFormat};
use super::series::{ColorChannelMapping, ErrorBarSpec, GraphicalDataObject, MultivariatePlotMode, SeriesSpec, default_marker_shape, recolor_gdo};
use super::spec::GraphSpec;

/// Selective style-copy group switches for [`GraphSpec::apply_style_from_selective`] (`F6.1`).
///
/// Every [`crate::FigureStyle`] field belongs to exactly one of these four groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StyleCopyGroups {
    /// Copy palette and paper fill (and recolour series inheriting the palette).
    pub palette: bool,
    /// Copy canvas size, frame preset, axis/grid strokes, ticks, break ornaments, and title/axis/tick/badge type roles.
    pub frame_and_axes: bool,
    /// Copy error-bar stroke/caps, legend visibility/border, and legend type role.
    pub error_bars_and_legend: bool,
    /// Copy marker geometry, data/fit/reference/arrow/leader strokes, annotation/dense type roles, and spacing scale.
    pub marks_and_annotations: bool,
}

impl StyleCopyGroups {
    /// Copy all four style groups.
    pub const ALL: Self = Self { palette: true, frame_and_axes: true, error_bars_and_legend: true, marks_and_annotations: true };
}

impl Default for StyleCopyGroups {
    fn default() -> Self {
        Self::ALL
    }
}

/// Summary outcome returned by [`GraphSpec::apply_style_from`],
/// [`GraphSpec::apply_style_from_selective`], and [`GraphSpec::apply_style_from_with_reset`] (`F6.1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ApplyStyleOutcome {
    /// Number of target series- and element-level overrides preserved untouched.
    pub preserved_override_count: usize,
    /// Number of target series- and element-level overrides explicitly reset when requested.
    pub reset_override_count: usize,
}

pub(crate) fn is_pure_numeric_tick_format(fmt: TickLabelFormat) -> bool {
    matches!(fmt, TickLabelFormat::Decimal | TickLabelFormat::PowerOfTenSuperscript | TickLabelFormat::ScientificE | TickLabelFormat::EngineeringSi)
}

fn copy_axis_style(target: &mut AxisSpec, donor: &AxisSpec) {
    target.stroke_width_pt = donor.stroke_width_pt;
    target.break_ornament = donor.break_ornament;
    target.tick_direction = donor.tick_direction;
    target.show_tick_labels = donor.show_tick_labels;
    target.gap_width_pt = donor.gap_width_pt;
    let donor_scale = donor.segments.first().map(|s| s.scale);
    let target_scale = target.segments.first().map(|s| s.scale);
    if donor_scale == target_scale && is_pure_numeric_tick_format(donor.tick_format) && is_pure_numeric_tick_format(target.tick_format) {
        target.tick_format = donor.tick_format;
    }
    target.tick_angle_deg = donor.tick_angle_deg;
}

fn error_bar_has_style_override(
    eb: &ErrorBarSpec,
    _target_defaults: &crate::figure_style::FigureStyleDefaults,
    role_defaults: (f64, f64, LineDashStyle),
) -> bool {
    const EPS: f64 = 1e-6;
    if eb.color.is_some() {
        return true;
    }
    eb.dash_style.is_some_and(|d| d != role_defaults.2)
        || eb.stroke_width_pt.is_some_and(|w| (w - role_defaults.0).abs() > EPS)
        || eb.cap_width_pt.is_some_and(|c| (c - role_defaults.1).abs() > EPS)
}

pub(crate) fn donor_y_error_bars(donor: &GraphSpec) -> Option<ErrorBarSpec> {
    donor.series.first().and_then(|s| s.y_error_bars).or_else(|| match donor.multivariate.as_ref().map(|m| &m.plot_mode) {
        Some(MultivariatePlotMode::CategoricalSummary { y_error_bars, .. }) => *y_error_bars,
        _ => None,
    })
}

pub(crate) fn apply_figure_style_roles(
    target: &mut crate::figure_style::FigureStyle,
    donor: &crate::figure_style::FigureStyle,
    donor_defaults: &crate::figure_style::FigureStyleDefaults,
    target_defaults: &crate::figure_style::FigureStyleDefaults,
    groups: StyleCopyGroups,
) {
    if groups.frame_and_axes {
        let d_tr = &donor.type_roles;
        let t_tr = &mut target.type_roles;
        t_tr.title_pt = copy_role_field(d_tr.title_pt, donor_defaults.title_pt, target_defaults.title_pt);
        t_tr.axis_title_pt = copy_role_field(d_tr.axis_title_pt, donor_defaults.axis_title_pt, target_defaults.axis_title_pt);
        t_tr.tick_pt = copy_role_field(d_tr.tick_pt, donor_defaults.tick_pt, target_defaults.tick_pt);
        t_tr.badge_pt = copy_role_field(d_tr.badge_pt, donor_defaults.badge_pt, target_defaults.badge_pt);

        let d_sr = &donor.stroke_roles;
        let t_sr = &mut target.stroke_roles;
        t_sr.axis_pt = copy_role_field(d_sr.axis_pt, donor_defaults.axis_pt, target_defaults.axis_pt);
        t_sr.tick_length_pt = copy_role_field(d_sr.tick_length_pt, donor_defaults.tick_length_pt, target_defaults.tick_length_pt);
        t_sr.grid_pt = copy_role_field(d_sr.grid_pt, donor_defaults.grid_pt, target_defaults.grid_pt);
    }
    if groups.error_bars_and_legend {
        target.type_roles.legend_pt = copy_role_field(donor.type_roles.legend_pt, donor_defaults.legend_pt, target_defaults.legend_pt);
        let d_sr = &donor.stroke_roles;
        let t_sr = &mut target.stroke_roles;
        t_sr.error_bar_pt = copy_role_field(d_sr.error_bar_pt, donor_defaults.error_bar_pt, target_defaults.error_bar_pt);
        t_sr.error_cap_width_pt = copy_role_field(d_sr.error_cap_width_pt, donor_defaults.error_cap_width_pt, target_defaults.error_cap_width_pt);
        t_sr.error_bar_dash = d_sr.error_bar_dash;
    }
    if groups.marks_and_annotations {
        let d_mr = &donor.marker_role;
        let t_mr = &mut target.marker_role;
        t_mr.diameter_pt = copy_role_field(d_mr.diameter_pt, donor_defaults.marker_diameter_pt, target_defaults.marker_diameter_pt);
        t_mr.outline_pt = copy_role_field(d_mr.outline_pt, donor_defaults.marker_outline_pt, target_defaults.marker_outline_pt);
        t_mr.shape_cycle.clone_from(&d_mr.shape_cycle);

        let d_sr = &donor.stroke_roles;
        let t_sr = &mut target.stroke_roles;
        t_sr.data_line_pt = copy_role_field(d_sr.data_line_pt, donor_defaults.data_line_pt, target_defaults.data_line_pt);
        t_sr.fit_curve_pt = copy_role_field(d_sr.fit_curve_pt, donor_defaults.fit_curve_pt, target_defaults.fit_curve_pt);
        t_sr.reference_pt = copy_role_field(d_sr.reference_pt, donor_defaults.reference_pt, target_defaults.reference_pt);
        t_sr.arrow_pt = copy_role_field(d_sr.arrow_pt, donor_defaults.arrow_pt, target_defaults.arrow_pt);
        t_sr.leader_pt = copy_role_field(d_sr.leader_pt, donor_defaults.leader_pt, target_defaults.leader_pt);

        let d_tr = &donor.type_roles;
        let t_tr = &mut target.type_roles;
        t_tr.annotation_pt = copy_role_field(d_tr.annotation_pt, donor_defaults.annotation_pt, target_defaults.annotation_pt);
        t_tr.dense_pt = copy_role_field(d_tr.dense_pt, donor_defaults.dense_pt, target_defaults.dense_pt);

        let d_sp = &donor.spacing;
        let t_sp = &mut target.spacing;
        t_sp.xs_pt = copy_role_field(d_sp.xs_pt, donor_defaults.spacing_xs_pt, target_defaults.spacing_xs_pt);
        t_sp.sm_pt = copy_role_field(d_sp.sm_pt, donor_defaults.spacing_sm_pt, target_defaults.spacing_sm_pt);
        t_sp.md_pt = copy_role_field(d_sp.md_pt, donor_defaults.spacing_md_pt, target_defaults.spacing_md_pt);
        t_sp.lg_pt = copy_role_field(d_sp.lg_pt, donor_defaults.spacing_lg_pt, target_defaults.spacing_lg_pt);
        t_sp.xl_pt = copy_role_field(d_sp.xl_pt, donor_defaults.spacing_xl_pt, target_defaults.spacing_xl_pt);
    }
}

fn copy_error_bar_stroke_roles(
    target: &mut GraphSpec,
    donor: &GraphSpec,
    donor_defaults: &crate::figure_style::FigureStyleDefaults,
    target_defaults: &crate::figure_style::FigureStyleDefaults,
) {
    let t_sr = &mut target.figure_style.stroke_roles;
    let d_sr = &donor.figure_style.stroke_roles;
    t_sr.error_bar_pt = copy_role_field(d_sr.error_bar_pt, donor_defaults.error_bar_pt, target_defaults.error_bar_pt);
    t_sr.error_cap_width_pt = copy_role_field(d_sr.error_cap_width_pt, donor_defaults.error_cap_width_pt, target_defaults.error_cap_width_pt);
    // Carry donor error-bar geometry/dash through graph-level stroke roles so subsequent
    // Apply Style From operations replace them cleanly instead of flagging them as overrides.
    if let Some(d_eb) = donor_y_error_bars(donor) {
        if t_sr.error_bar_pt.is_none()
            && let Some(w) = d_eb.stroke_width_pt
            && (w - donor_defaults.error_bar_pt).abs() > 1e-6
        {
            t_sr.error_bar_pt = Some(w);
        }
        if t_sr.error_cap_width_pt.is_none()
            && let Some(c) = d_eb.cap_width_pt
            && (c - donor_defaults.error_cap_width_pt).abs() > 1e-6
        {
            t_sr.error_cap_width_pt = Some(c);
        }
        t_sr.error_bar_dash = d_eb.dash_style.filter(|&d| d != LineDashStyle::Solid).or(d_sr.error_bar_dash);
    } else {
        t_sr.error_bar_dash = d_sr.error_bar_dash;
    }
}

fn apply_donor_or_reset_y_error_bars(
    target_eb: &mut ErrorBarSpec,
    donor_eb: Option<ErrorBarSpec>,
    target_defaults: &crate::figure_style::FigureStyleDefaults,
    role_defaults: (f64, f64, LineDashStyle),
    reset_target_overrides: bool,
) {
    if !reset_target_overrides && error_bar_has_style_override(target_eb, target_defaults, role_defaults) {
        return;
    }
    if let Some(d_eb) = donor_eb {
        apply_donor_error_bar_style(target_eb, &d_eb, reset_target_overrides);
    } else if !reset_target_overrides {
        target_eb.dash_style = None;
        target_eb.stroke_width_pt = None;
        target_eb.cap_width_pt = None;
    }
}

fn apply_donor_error_bar_style(target_eb: &mut ErrorBarSpec, donor_eb: &ErrorBarSpec, reset_override: bool) {
    target_eb.dash_style = donor_eb.dash_style;
    target_eb.stroke_width_pt = donor_eb.stroke_width_pt;
    target_eb.cap_width_pt = donor_eb.cap_width_pt;
    if reset_override {
        target_eb.color = donor_eb.color;
    }
}

fn reset_error_bar_style(eb: &mut ErrorBarSpec, _target_defaults: &crate::figure_style::FigureStyleDefaults) {
    eb.dash_style = None;
    eb.stroke_width_pt = None;
    eb.cap_width_pt = None;
    eb.color = None;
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

fn rgb_eq(a: Rgba8, b: Rgba8) -> bool {
    a.r == b.r && a.g == b.g && a.b == b.b
}

fn gdo_matches_palette_swatch(gdo: &GraphicalDataObject, swatch: Rgba8) -> bool {
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, area_fill, .. } => {
            marker.as_ref().is_none_or(|m| rgb_eq(m.fill_color, swatch) && rgb_eq(m.stroke_color, swatch))
                && line.as_ref().is_none_or(|l| rgb_eq(l.color, swatch))
                && area_fill.as_ref().is_none_or(|af| rgb_eq(af.fill_color, swatch))
        }
        GraphicalDataObject::BarWithReplicates { fill_color, .. }
        | GraphicalDataObject::FloatingBar { fill_color, .. }
        | GraphicalDataObject::BoxAndWhisker { fill_color, .. }
        | GraphicalDataObject::Violin { fill_color, .. }
        | GraphicalDataObject::Raincloud { fill_color, .. } => rgb_eq(*fill_color, swatch),
        GraphicalDataObject::AlignedDotPlot { marker, .. } => rgb_eq(marker.fill_color, swatch) && rgb_eq(marker.stroke_color, swatch),
        GraphicalDataObject::BeforeAfterLines { marker, line_color, .. } => {
            rgb_eq(*line_color, swatch) && marker.as_ref().is_none_or(|m| rgb_eq(m.fill_color, swatch) && rgb_eq(m.stroke_color, swatch))
        }
        GraphicalDataObject::KaplanMeierStep { line_color, .. } => rgb_eq(*line_color, swatch),
        GraphicalDataObject::PartsOfWhole { .. } => true,
    }
}

fn gdo_marker(gdo: &GraphicalDataObject) -> Option<&MarkerStyle> {
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, .. }
        | GraphicalDataObject::BeforeAfterLines { marker, .. }
        | GraphicalDataObject::Raincloud { marker, .. } => marker.as_ref(),
        GraphicalDataObject::AlignedDotPlot { marker, .. } => Some(marker),
        GraphicalDataObject::BarWithReplicates { .. }
        | GraphicalDataObject::FloatingBar { .. }
        | GraphicalDataObject::BoxAndWhisker { .. }
        | GraphicalDataObject::Violin { .. }
        | GraphicalDataObject::KaplanMeierStep { .. }
        | GraphicalDataObject::PartsOfWhole { .. } => None,
    }
}

fn gdo_marker_mut(gdo: &mut GraphicalDataObject) -> Option<&mut MarkerStyle> {
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, .. }
        | GraphicalDataObject::BeforeAfterLines { marker, .. }
        | GraphicalDataObject::Raincloud { marker, .. } => marker.as_mut(),
        GraphicalDataObject::AlignedDotPlot { marker, .. } => Some(marker),
        GraphicalDataObject::BarWithReplicates { .. }
        | GraphicalDataObject::FloatingBar { .. }
        | GraphicalDataObject::BoxAndWhisker { .. }
        | GraphicalDataObject::Violin { .. }
        | GraphicalDataObject::KaplanMeierStep { .. }
        | GraphicalDataObject::PartsOfWhole { .. } => None,
    }
}

impl GraphicalDataObject {
    /// Return `true` when this object's primary colour channels still match the palette swatch `swatch` (RGB).
    #[must_use]
    pub fn matches_palette_swatch(&self, swatch: Rgba8) -> bool {
        gdo_matches_palette_swatch(self, swatch)
    }

    /// Borrow the marker style of this graphical object, if it draws point markers.
    #[must_use]
    pub fn marker_style(&self) -> Option<&MarkerStyle> {
        gdo_marker(self)
    }

    /// Recolor this graphical object's primary colour channels to `swatch` (preserving existing fill alpha).
    pub fn recolor(&mut self, swatch: Rgba8) {
        recolor_gdo(self, swatch);
    }

    /// Set the marker shape on this graphical object when it draws point markers.
    pub fn set_marker_shape(&mut self, shape: MarkerShape) {
        match self {
            Self::ScatterAndLine { marker, .. } | Self::BeforeAfterLines { marker, .. } => {
                if let Some(m) = marker {
                    m.shape = shape;
                }
            }
            Self::AlignedDotPlot { marker, .. } => {
                marker.shape = shape;
            }
            Self::Raincloud { fill_color, stroke_color, marker, .. } => {
                if let Some(m) = marker {
                    m.shape = shape;
                } else {
                    *marker = Some(MarkerStyle {
                        shape,
                        fill_mode: MarkerFillMode::Filled,
                        size_pt: 3.2,
                        fill_color: fill_color.with_alpha(255),
                        stroke_color: *stroke_color,
                        stroke_width_pt: 0.0,
                    });
                }
            }
            Self::BarWithReplicates { .. }
            | Self::FloatingBar { .. }
            | Self::BoxAndWhisker { .. }
            | Self::Violin { .. }
            | Self::KaplanMeierStep { .. }
            | Self::PartsOfWhole { .. } => {}
        }
    }
}

fn series_bound_palette_slot(series: &SeriesSpec, old_palette: PaletteId, idx: usize) -> Option<usize> {
    match series.palette_slot {
        Some(slot) => {
            let matches_bound = gdo_matches_palette_swatch(&series.gdo, old_palette.color_at(slot))
                || (slot != idx && gdo_matches_palette_swatch(&series.gdo, old_palette.color_at(idx)));
            matches_bound.then_some(slot)
        }
        None => gdo_matches_palette_swatch(&series.gdo, old_palette.color_at(idx)).then_some(idx),
    }
}

impl SeriesSpec {
    /// Bind this series to semantic palette slot `slot` and recolour its GDO to `palette.color_at(slot)` (`F2.7`).
    pub fn bind_palette_slot(&mut self, palette: PaletteId, slot: usize) {
        self.palette_slot = Some(slot);
        recolor_gdo(&mut self.gdo, palette.color_at(slot));
    }

    /// Style a new series for `data_set_index` like this one: same graph type, summary, error bars and
    /// visibility, in the next palette colour. A custom colour is kept. Bindings that belong to this
    /// series alone (label, offsets, right axis, fitted curve) are not copied.
    #[must_use]
    pub fn styled_like_for(&self, position: usize, palette: PaletteId, data_set_index: usize) -> Self {
        let mut new = Self {
            data_set_index,
            legend_label: None,
            bind_to_right_y2: false,
            regression_overlay: None,
            offset: super::series::SeriesOffsetSpec::default(),
            direct_label_offset_pt: None,
            ..self.clone()
        };
        if series_bound_palette_slot(self, palette, position).is_some() {
            new.bind_palette_slot(palette, data_set_index);
        }
        if self.gdo.marker_style().is_some_and(|m| m.shape == default_marker_shape(self.data_set_index)) {
            new.gdo.set_marker_shape(default_marker_shape(data_set_index));
        }
        new
    }

    /// Apply an explicit custom colour to this series, detaching any semantic [`SeriesSpec::palette_slot`] binding.
    pub fn set_custom_color(&mut self, color: Rgba8) {
        self.palette_slot = None;
        recolor_gdo(&mut self.gdo, color);
    }
}

impl GraphSpec {
    /// Switch this graph's categorical [`GraphSpec::palette`] and recolour all palette-bound series
    /// according to their semantic [`SeriesSpec::palette_slot`] (or positional index for legacy
    /// `v13` series without an explicit slot), leaving custom overrides untouched (`F2.7`).
    pub fn set_palette(&mut self, palette: PaletteId) {
        let old_palette = self.palette;
        self.palette = palette;
        self.recolor_palette_bound_series(old_palette);
    }

    /// Recolour palette-bound series and multivariate categorical encodings after `self.palette`
    /// changed from `old_palette`.
    pub fn recolor_palette_bound_series(&mut self, old_palette: PaletteId) {
        for (idx, series) in self.series.iter_mut().enumerate() {
            if let Some(slot) = series_bound_palette_slot(series, old_palette, idx) {
                recolor_gdo(&mut series.gdo, self.palette.color_at(slot));
            }
        }
        if let Some(mv) = &mut self.multivariate {
            let old_primary = old_palette.color_at(0);
            let new_primary = self.palette.color_at(0);
            match &mut mv.color {
                ColorChannelMapping::Constant(color) if rgb_eq(*color, old_primary) => *color = new_primary.with_alpha(color.a),
                ColorChannelMapping::Categorical { palette, .. } => *palette = self.palette,
                _ => {}
            }
            if let MultivariatePlotMode::CategoricalSummary { gdo, .. } = &mut mv.plot_mode
                && gdo_matches_palette_swatch(gdo, old_primary)
            {
                recolor_gdo(gdo, new_primary);
            }
        }
    }
    /// Copy all four visual styling groups from `donor` without mutating data bindings or
    /// target series-/element-level overrides (`graph.applyStyleFrom`; `F6.1`).
    pub fn apply_style_from(&mut self, donor: &Self) -> ApplyStyleOutcome {
        self.apply_style_from_with_reset(donor, StyleCopyGroups::ALL, false)
    }

    /// Selectively copy visual styling groups from `donor` without mutating data bindings,
    /// the target's `figure_style.profile`, or target series-/element-level overrides (`F6.1`).
    pub fn apply_style_from_selective(&mut self, donor: &Self, groups: StyleCopyGroups) -> ApplyStyleOutcome {
        self.apply_style_from_with_reset(donor, groups, false)
    }

    /// Selectively copy visual styling groups from `donor` without mutating data bindings or
    /// the target's `figure_style.profile`. When `reset_target_overrides` is `true`, explicit
    /// target series- and element-level overrides are cleared before applying graph-level style
    /// roles (`F6.1`).
    pub fn apply_style_from_with_reset(&mut self, donor: &Self, groups: StyleCopyGroups, reset_target_overrides: bool) -> ApplyStyleOutcome {
        let old_palette = self.palette;
        let donor_defaults = crate::figure_style::figure_style_defaults(donor.figure_style.profile, donor.kind);
        let target_defaults = crate::figure_style::figure_style_defaults(self.figure_style.profile, self.kind);
        let target_role_defaults = (
            self.figure_style.stroke_roles.error_bar_pt.unwrap_or(target_defaults.error_bar_pt),
            self.figure_style.stroke_roles.error_cap_width_pt.unwrap_or(target_defaults.error_cap_width_pt),
            self.figure_style.stroke_roles.error_bar_dash.unwrap_or(LineDashStyle::Solid),
        );
        let override_count_before = self.count_preserved_target_overrides(old_palette, &target_defaults, target_role_defaults);

        if groups.palette {
            self.palette = donor.palette;
            self.paper_fill = donor.paper_fill;
        }
        apply_figure_style_roles(&mut self.figure_style, &donor.figure_style, &donor_defaults, &target_defaults, groups);
        if groups.frame_and_axes {
            self.canvas_size_pt = donor.canvas_size_pt;
            self.frame_preset = donor.frame_preset;
            self.aspect_mode = donor.aspect_mode;
            copy_axis_style(&mut self.x_axis, &donor.x_axis);
            copy_axis_style(&mut self.y_axis, &donor.y_axis);
            if let Some(target_y2) = &mut self.y2_axis {
                let donor_y2 = donor.y2_axis.as_ref().unwrap_or(&donor.y_axis);
                copy_axis_style(target_y2, donor_y2);
            }
        }
        if groups.error_bars_and_legend {
            self.legend.bordered = donor.legend.bordered;
            self.legend.visible = donor.legend.visible;
            self.legend.reverse_order = donor.legend.reverse_order;
            self.legend.mode = donor.legend.mode;
            self.legend.position_pt = donor.legend.position_pt;
            copy_error_bar_stroke_roles(self, donor, &donor_defaults, &target_defaults);
        }

        if reset_target_overrides {
            self.reset_element_overrides(&target_defaults);
        }

        let donor_y_eb = if groups.error_bars_and_legend { donor_y_error_bars(donor) } else { None };
        let donor_x_eb = if groups.error_bars_and_legend { donor.series.first().and_then(|s| s.x_error_bars) } else { None };

        for (idx, series) in self.series.iter_mut().enumerate() {
            if groups.palette {
                if reset_target_overrides {
                    let slot = series.palette_slot.unwrap_or(idx);
                    series.bind_palette_slot(self.palette, slot);
                } else if let Some(slot) = series_bound_palette_slot(series, old_palette, idx) {
                    let swatch = self.palette.color_at(slot);
                    recolor_gdo(&mut series.gdo, swatch);
                }
            }
            if groups.error_bars_and_legend {
                if let Some(eb) = &mut series.y_error_bars {
                    apply_donor_or_reset_y_error_bars(eb, donor_y_eb, &target_defaults, target_role_defaults, reset_target_overrides);
                }
                if let Some(d_eb) = donor_x_eb
                    && let Some(eb) = &mut series.x_error_bars
                    && (reset_target_overrides || !error_bar_has_style_override(eb, &target_defaults, target_role_defaults))
                {
                    apply_donor_error_bar_style(eb, &d_eb, reset_target_overrides);
                }
            }
        }

        let donor_continuous = donor.multivariate.as_ref().and_then(|m| match &m.color {
            ColorChannelMapping::Continuous { ramp, color_bins, lowclip, highclip, nan_color, center, .. } => {
                Some((ramp, *color_bins, *lowclip, *highclip, *nan_color, *center))
            }
            _ => None,
        });

        if let Some(mv) = &mut self.multivariate {
            let old_primary = old_palette.color_at(0);
            let primary_swatch = self.palette.color_at(0);
            if groups.palette {
                match &mut mv.color {
                    ColorChannelMapping::Constant(color) if reset_target_overrides || rgb_eq(*color, old_primary) => {
                        *color = primary_swatch.with_alpha(color.a);
                    }
                    ColorChannelMapping::Constant(_) => {}
                    ColorChannelMapping::Categorical { palette, .. } => *palette = self.palette,
                    ColorChannelMapping::Continuous { ramp, color_bins, lowclip, highclip, nan_color, center, .. } => {
                        if let Some((d_ramp, d_bins, d_lo, d_hi, d_nan, d_center)) = donor_continuous {
                            *ramp = d_ramp.clone();
                            *color_bins = d_bins;
                            *lowclip = d_lo;
                            *highclip = d_hi;
                            *nan_color = d_nan;
                            let is_div = matches!(d_ramp, ColorRamp::Named { id, .. } if id.kind() == curvebook_palette::ColormapKind::Diverging);
                            *center = if is_div { d_center.or(Some(0.0)) } else { None };
                        }
                    }
                }
            }
            if let MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars } = &mut mv.plot_mode {
                if groups.palette && (reset_target_overrides || gdo_matches_palette_swatch(gdo, old_primary)) {
                    recolor_gdo(gdo, primary_swatch);
                }
                if groups.error_bars_and_legend
                    && let Some(eb) = y_error_bars
                {
                    apply_donor_or_reset_y_error_bars(eb, donor_y_eb, &target_defaults, target_role_defaults, reset_target_overrides);
                }
            }
        }

        if reset_target_overrides {
            ApplyStyleOutcome { preserved_override_count: 0, reset_override_count: override_count_before }
        } else {
            ApplyStyleOutcome { preserved_override_count: override_count_before, reset_override_count: 0 }
        }
    }

    fn reset_element_overrides(&mut self, target_defaults: &crate::figure_style::FigureStyleDefaults) {
        let is_legacy = self.figure_style.profile == crate::figure_style::FigureStyleProfile::LegacyV1;
        self.point_overrides.clear();

        for (idx, series) in self.series.iter_mut().enumerate() {
            let slot = series.palette_slot.unwrap_or(idx);
            series.bind_palette_slot(self.palette, slot);
            series.fill_pattern = FillPattern::Solid;
            series.bar_width_override_pt = None;
            series.style_overrides = super::series::SeriesStyleOverrideFlags::default();
            if let Some(m) = gdo_marker_mut(&mut series.gdo) {
                m.shape = default_marker_shape(slot);
                m.size_pt = target_defaults.marker_diameter_pt;
                m.stroke_width_pt = target_defaults.marker_outline_pt;
            }
            match &mut series.gdo {
                GraphicalDataObject::ScatterAndLine { line: Some(l), .. } => {
                    l.stroke_width_pt = crate::graph_style_patch::INHERITED_LINE_WIDTH_PT;
                }
                GraphicalDataObject::BeforeAfterLines { stroke_width_pt, .. } | GraphicalDataObject::KaplanMeierStep { stroke_width_pt, .. } => {
                    *stroke_width_pt = crate::graph_style_patch::INHERITED_LINE_WIDTH_PT;
                }
                _ => {}
            }
            if let Some(eb) = &mut series.y_error_bars {
                reset_error_bar_style(eb, target_defaults);
            }
            if let Some(eb) = &mut series.x_error_bars {
                reset_error_bar_style(eb, target_defaults);
            }
        }

        if let Some(mv) = &mut self.multivariate {
            let primary = self.palette.color_at(0);
            if let ColorChannelMapping::Constant(color) = &mut mv.color {
                *color = primary.with_alpha(color.a);
            }
            if let MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars } = &mut mv.plot_mode {
                recolor_gdo(gdo, primary);
                if let Some(eb) = y_error_bars {
                    reset_error_bar_style(eb, target_defaults);
                }
            }
        }

        for cmp in &mut self.comparisons {
            cmp.font_size_pt = target_defaults.annotation_pt;
            cmp.stroke_width_pt = target_defaults.axis_pt;
        }

        if let Some(cld) = &mut self.compact_letter_display {
            cld.font_size_pt = if is_legacy { 9.5 } else { target_defaults.annotation_pt };
        }

        for ann in &mut self.annotations {
            match ann {
                GraphAnnotation::ModelEquation { font_size_pt, .. } => {
                    *font_size_pt = if is_legacy { 10.0 } else { target_defaults.annotation_pt };
                }
                GraphAnnotation::EmbeddedResultTable { style, .. } => {
                    style.font_size_pt = target_defaults.dense_pt;
                }
                GraphAnnotation::Shape { stroke_width_pt, .. } => {
                    *stroke_width_pt = target_defaults.axis_pt;
                }
                GraphAnnotation::LineOrArrow { width_pt, .. } => {
                    *width_pt = None;
                }
                GraphAnnotation::TextBox { .. } | GraphAnnotation::EmbeddedImage { .. } => {}
            }
        }
    }

    fn count_preserved_target_overrides(
        &self,
        old_palette: PaletteId,
        target_defaults: &crate::figure_style::FigureStyleDefaults,
        target_role_defaults: (f64, f64, LineDashStyle),
    ) -> usize {
        const EPS: f64 = 1e-6;
        let is_legacy = self.figure_style.profile == crate::figure_style::FigureStyleProfile::LegacyV1;
        let mut count = self.point_overrides.len();

        for (idx, series) in self.series.iter().enumerate() {
            if series_bound_palette_slot(series, old_palette, idx).is_none() {
                count = count.saturating_add(1);
            }
            if series.fill_pattern != FillPattern::Solid {
                count = count.saturating_add(1);
            }
            if series.bar_width_override_pt.is_some() {
                count = count.saturating_add(1);
            }
            let slot = series.palette_slot.unwrap_or(idx);
            let expected_shape = self
                .figure_style
                .marker_role
                .shape_cycle
                .as_deref()
                .and_then(|c| (!c.is_empty()).then(|| c.get(slot % c.len()).copied()).flatten())
                .unwrap_or_else(|| default_marker_shape(slot));
            if let Some(m) = gdo_marker(&series.gdo)
                && (series.style_overrides.marker_shape
                    || series.style_overrides.marker_size_pt
                    || series.style_overrides.marker_stroke_width_pt
                    || (m.shape != default_marker_shape(slot) && m.shape != expected_shape)
                    || (m.size_pt - target_defaults.marker_diameter_pt).abs() > EPS
                    || (m.stroke_width_pt - target_defaults.marker_outline_pt).abs() > EPS)
            {
                count = count.saturating_add(1);
            }
            if series.style_overrides.line_stroke_width_pt {
                count = count.saturating_add(1);
            }
            if let Some(eb) = &series.y_error_bars
                && error_bar_has_style_override(eb, target_defaults, target_role_defaults)
            {
                count = count.saturating_add(1);
            }
            if let Some(eb) = &series.x_error_bars
                && error_bar_has_style_override(eb, target_defaults, target_role_defaults)
            {
                count = count.saturating_add(1);
            }
        }

        if let Some(mv) = &self.multivariate {
            let old_primary = old_palette.color_at(0);
            if let ColorChannelMapping::Constant(color) = &mv.color
                && !rgb_eq(*color, old_primary)
            {
                count = count.saturating_add(1);
            }
            if let MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars } = &mv.plot_mode {
                if !gdo_matches_palette_swatch(gdo, old_primary) {
                    count = count.saturating_add(1);
                }
                if let Some(eb) = y_error_bars
                    && error_bar_has_style_override(eb, target_defaults, target_role_defaults)
                {
                    count = count.saturating_add(1);
                }
            }
        }

        for cmp in &self.comparisons {
            if (cmp.font_size_pt - target_defaults.annotation_pt).abs() > EPS {
                count = count.saturating_add(1);
            }
            if (cmp.stroke_width_pt - target_defaults.axis_pt).abs() > EPS {
                count = count.saturating_add(1);
            }
        }

        if let Some(cld) = &self.compact_letter_display {
            let cld_default = if is_legacy { 9.5 } else { target_defaults.annotation_pt };
            if (cld.font_size_pt - cld_default).abs() > EPS {
                count = count.saturating_add(1);
            }
        }

        for ann in &self.annotations {
            match ann {
                GraphAnnotation::ModelEquation { font_size_pt, .. } => {
                    let eq_default = if is_legacy { 10.0 } else { target_defaults.annotation_pt };
                    if (*font_size_pt - eq_default).abs() > EPS {
                        count = count.saturating_add(1);
                    }
                }
                GraphAnnotation::EmbeddedResultTable { style, .. } => {
                    if (style.font_size_pt - target_defaults.dense_pt).abs() > EPS {
                        count = count.saturating_add(1);
                    }
                }
                GraphAnnotation::Shape { stroke_width_pt, .. } => {
                    if (*stroke_width_pt - target_defaults.axis_pt).abs() > EPS {
                        count = count.saturating_add(1);
                    }
                }
                GraphAnnotation::LineOrArrow { width_pt, .. } => {
                    if let Some(w) = width_pt
                        && (*w - target_defaults.arrow_pt).abs() > EPS
                    {
                        count = count.saturating_add(1);
                    }
                }
                GraphAnnotation::TextBox { .. } | GraphAnnotation::EmbeddedImage { .. } => {}
            }
        }

        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DataSheet, SubcolumnMode, TableArchetype, XyTable};
    use curvebook_palette::ColormapId;

    #[test]
    fn apply_style_from_guards_tick_format_error_bars_and_diverging_center() {
        let xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 3).expect("xy");
        let ds = DataSheet::new("ds", "Data", TableArchetype::Xy(xy)).expect("ds");

        let mut donor_a = GraphSpec::default_for_data_sheet(&ds);
        donor_a.x_axis.tick_format = TickLabelFormat::Antilog;
        let eb_a = ErrorBarSpec { stroke_width_pt: Some(1.5), dash_style: Some(LineDashStyle::Dashed), ..ErrorBarSpec::default() };
        donor_a.series[0].y_error_bars = Some(eb_a);

        let mut donor_b = GraphSpec::default_for_data_sheet(&ds);
        donor_b.x_axis.tick_format = TickLabelFormat::ScientificE;
        let eb_b = ErrorBarSpec { stroke_width_pt: Some(2.0), dash_style: Some(LineDashStyle::Solid), ..ErrorBarSpec::default() };
        donor_b.series[0].y_error_bars = Some(eb_b);

        let mut target = GraphSpec::default_for_data_sheet(&ds);
        target.x_axis.tick_format = TickLabelFormat::Decimal;
        target.series[0].y_error_bars = Some(ErrorBarSpec::default());

        let o1 = target.apply_style_from(&donor_a);
        assert_eq!(o1.preserved_override_count, 0);
        assert_eq!(target.x_axis.tick_format, TickLabelFormat::Decimal, "Antilog must not overwrite Decimal");
        assert_eq!(target.figure_style.stroke_roles.error_bar_dash, Some(LineDashStyle::Dashed));
        assert_eq!(target.series[0].y_error_bars.unwrap().dash_style, Some(LineDashStyle::Dashed));
        assert_eq!(target.series[0].y_error_bars.unwrap().stroke_width_pt, Some(1.5));

        // Second apply replaces donor A's copied bar style cleanly without flagging an override.
        let o2 = target.apply_style_from(&donor_b);
        assert_eq!(o2.preserved_override_count, 0);
        assert_eq!(target.x_axis.tick_format, TickLabelFormat::ScientificE);
        assert_eq!(target.figure_style.stroke_roles.error_bar_dash, None);
        assert_eq!(target.series[0].y_error_bars.unwrap().dash_style, Some(LineDashStyle::Solid));
        assert_eq!(target.series[0].y_error_bars.unwrap().stroke_width_pt, Some(2.0));

        // Diverging center copied when applying diverging ramp, cleared for non-diverging ramp.
        let mut mv_donor = GraphSpec::default_for_data_sheet(&ds);
        mv_donor.multivariate = Some(crate::graph::series::MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 0,
            y_column: 1,
            color: ColorChannelMapping::Continuous {
                column: 0,
                ramp: ColorRamp::Named { id: ColormapId::DivergingBlueRed, reversed: false },
                domain_clamp: None,
                scale: crate::graph::series::ColorScale::Linear,
                color_bins: None,
                lowclip: None,
                highclip: None,
                nan_color: None,
                center: Some(0.0),
            },
            size: crate::graph::series::SizeChannelMapping::Constant { radius_pt: 5.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let mut mv_target = mv_donor.clone();
        if let Some(mv) = &mut mv_target.multivariate
            && let ColorChannelMapping::Continuous { ramp, center, .. } = &mut mv.color
        {
            *ramp = ColorRamp::Named { id: ColormapId::Viridis, reversed: false };
            *center = None;
        }
        mv_target.apply_style_from(&mv_donor);
        if let Some(mv) = &mv_target.multivariate
            && let ColorChannelMapping::Continuous { center, .. } = &mv.color
        {
            assert_eq!(*center, Some(0.0));
        }
        let mut seq_donor = mv_target.clone();
        if let Some(mv) = &mut seq_donor.multivariate
            && let ColorChannelMapping::Continuous { ramp, center, .. } = &mut mv.color
        {
            *ramp = ColorRamp::Named { id: ColormapId::Viridis, reversed: false };
            *center = None;
        }
        mv_target.apply_style_from(&seq_donor);
        if let Some(mv) = &mv_target.multivariate
            && let ColorChannelMapping::Continuous { center, .. } = &mv.color
        {
            assert_eq!(*center, None);
        }
    }

    #[test]
    fn apply_style_preserves_multivariate_custom_color_resets_line_width_and_copies_aspect_and_alpha() {
        use crate::graph::series::{AreaFillSpec, ConnectingLineStyle, LineConnectionKind, ReplicateLineMode, SizeChannelMapping};
        use crate::graph::{AspectMode, MultivariateGraphEncoding};

        let xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
        let ds = DataSheet::new("ds", "Data", TableArchetype::Xy(xy)).expect("ds");

        // CB-1706 & CB-1709: aspect_mode copied; reset_target_overrides resets stored line stroke width.
        let mut donor = GraphSpec::default_for_data_sheet(&ds);
        donor.aspect_mode = AspectMode::DataAspect;
        let mut target = GraphSpec::default_for_data_sheet(&ds);
        target.series[0].style_overrides.line_stroke_width_pt = true;
        target.series[0].gdo = GraphicalDataObject::ScatterAndLine {
            marker: Some(MarkerStyle {
                shape: MarkerShape::Circle,
                fill_mode: MarkerFillMode::Filled,
                size_pt: 5.0,
                fill_color: target.palette.color_at(0).with_alpha(102),
                stroke_color: target.palette.color_at(0).with_alpha(102),
                stroke_width_pt: 1.0,
            }),
            line: Some(ConnectingLineStyle {
                kind: LineConnectionKind::PointToPoint,
                dash_style: LineDashStyle::Solid,
                stroke_width_pt: 3.0,
                color: target.palette.color_at(0).with_alpha(102),
            }),
            area_fill: Some(AreaFillSpec { baseline_y: 0.0, fill_color: target.palette.color_at(0).with_alpha(64) }),
            replicate_lines: ReplicateLineMode::SummaryCenter,
        };

        // CB-1708: palette change keeps translucent alpha and recolors area_fill.
        target.set_palette(PaletteId::PaulTolMuted);
        let new_primary = PaletteId::PaulTolMuted.color_at(0);
        if let GraphicalDataObject::ScatterAndLine { marker: Some(m), line: Some(l), area_fill: Some(af), .. } = &target.series[0].gdo {
            assert_eq!(m.fill_color, new_primary.with_alpha(102));
            assert_eq!(m.stroke_color, new_primary.with_alpha(102));
            assert_eq!(l.color, new_primary.with_alpha(102));
            assert_eq!(af.fill_color, new_primary.with_alpha(64));
        } else {
            panic!("expected ScatterAndLine");
        }

        // CB-1706: resetting overrides clears both flag and stored line width.
        let outcome = target.apply_style_from_with_reset(&donor, StyleCopyGroups::ALL, true);
        assert!(outcome.reset_override_count >= 1);
        assert_eq!(target.aspect_mode, AspectMode::DataAspect);
        assert!(!target.series[0].style_overrides.line_stroke_width_pt);
        if let GraphicalDataObject::ScatterAndLine { line: Some(l), .. } = &target.series[0].gdo {
            assert!((l.stroke_width_pt - crate::graph_style_patch::INHERITED_LINE_WIDTH_PT).abs() < 1e-9);
        }

        // CB-1705: custom MV Constant color and CategoricalSummary color are preserved unless reset.
        let custom = Rgba8::rgb(0x0C, 0x22, 0x38);
        let mut mv_target = GraphSpec::default_for_data_sheet(&ds);
        mv_target.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::CategoricalSummary {
                gdo: GraphicalDataObject::BarWithReplicates {
                    summary: crate::graph::SummaryMeasure::Mean,
                    fill_color: custom.with_alpha(200),
                    border_color: Rgba8::BLACK,
                    border_width_pt: 1.0,
                    replicate_overlay: None,
                },
                y_error_bars: None,
            },
            x_column: 0,
            y_column: 1,
            color: ColorChannelMapping::Constant(custom),
            size: SizeChannelMapping::Constant { radius_pt: 5.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        let kept = mv_target.apply_style_from(&donor);
        assert_eq!(kept.preserved_override_count, 2);
        let mv = mv_target.multivariate.as_ref().expect("mv");
        assert_eq!(mv.color, ColorChannelMapping::Constant(custom));
        if let MultivariatePlotMode::CategoricalSummary { gdo: GraphicalDataObject::BarWithReplicates { fill_color, .. }, .. } = &mv.plot_mode {
            assert_eq!(*fill_color, custom.with_alpha(200));
        }

        let reset = mv_target.apply_style_from_with_reset(&donor, StyleCopyGroups::ALL, true);
        assert_eq!(reset.reset_override_count, 2);
        let mv = mv_target.multivariate.as_ref().expect("mv");
        assert_eq!(mv.color, ColorChannelMapping::Constant(donor.palette.color_at(0)));
    }
}
