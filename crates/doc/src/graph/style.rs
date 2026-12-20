//! Selective style cloning (`graph.applyStyleFrom`) and graphical data object style helpers.

use curvebook_palette::{FillPattern, LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, PaletteId, Rgba8};

use super::annotations::GraphAnnotation;
use super::axis::AxisSpec;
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

fn copy_axis_style(target: &mut AxisSpec, donor: &AxisSpec) {
    target.stroke_width_pt = donor.stroke_width_pt;
    target.break_ornament = donor.break_ornament;
    target.tick_direction = donor.tick_direction;
    target.show_tick_labels = donor.show_tick_labels;
    target.gap_width_pt = donor.gap_width_pt;
    target.tick_format = donor.tick_format;
    target.tick_angle_deg = donor.tick_angle_deg;
}

fn error_bar_has_style_override(eb: &ErrorBarSpec, target_defaults: &crate::figure_style::FigureStyleDefaults) -> bool {
    const EPS: f64 = 1e-6;
    eb.dash_style != LineDashStyle::Solid
        || (eb.stroke_width_pt - target_defaults.error_bar_pt).abs() > EPS
        || (eb.cap_width_pt - target_defaults.error_cap_width_pt).abs() > EPS
        || eb.color.is_some()
}

fn apply_donor_error_bar_style(target_eb: &mut ErrorBarSpec, donor_eb: &ErrorBarSpec, reset_override: bool) {
    target_eb.dash_style = donor_eb.dash_style;
    target_eb.stroke_width_pt = donor_eb.stroke_width_pt;
    target_eb.cap_width_pt = donor_eb.cap_width_pt;
    if reset_override {
        target_eb.color = donor_eb.color;
    }
}

fn reset_error_bar_style(eb: &mut ErrorBarSpec, target_defaults: &crate::figure_style::FigureStyleDefaults) {
    eb.dash_style = LineDashStyle::Solid;
    eb.stroke_width_pt = target_defaults.error_bar_pt;
    eb.cap_width_pt = target_defaults.error_cap_width_pt;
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
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => {
            marker.as_ref().is_none_or(|m| rgb_eq(m.fill_color, swatch) && rgb_eq(m.stroke_color, swatch))
                && line.as_ref().is_none_or(|l| rgb_eq(l.color, swatch))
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
                ColorChannelMapping::Constant(color) if rgb_eq(*color, old_primary) => *color = new_primary,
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
        let override_count_before = self.count_preserved_target_overrides(old_palette, &target_defaults);

        if groups.palette {
            self.palette = donor.palette;
            self.paper_fill = donor.paper_fill;
        }
        if groups.frame_and_axes {
            self.canvas_size_pt = donor.canvas_size_pt;
            self.frame_preset = donor.frame_preset;
            copy_axis_style(&mut self.x_axis, &donor.x_axis);
            copy_axis_style(&mut self.y_axis, &donor.y_axis);
            if let Some(target_y2) = &mut self.y2_axis {
                let donor_y2 = donor.y2_axis.as_ref().unwrap_or(&donor.y_axis);
                copy_axis_style(target_y2, donor_y2);
            }

            let d_tr = &donor.figure_style.type_roles;
            let t_tr = &mut self.figure_style.type_roles;
            t_tr.title_pt = copy_role_field(d_tr.title_pt, donor_defaults.title_pt, target_defaults.title_pt);
            t_tr.axis_title_pt = copy_role_field(d_tr.axis_title_pt, donor_defaults.axis_title_pt, target_defaults.axis_title_pt);
            t_tr.tick_pt = copy_role_field(d_tr.tick_pt, donor_defaults.tick_pt, target_defaults.tick_pt);
            t_tr.badge_pt = copy_role_field(d_tr.badge_pt, donor_defaults.badge_pt, target_defaults.badge_pt);

            let d_sr = &donor.figure_style.stroke_roles;
            let t_sr = &mut self.figure_style.stroke_roles;
            t_sr.axis_pt = copy_role_field(d_sr.axis_pt, donor_defaults.axis_pt, target_defaults.axis_pt);
            t_sr.tick_length_pt = copy_role_field(d_sr.tick_length_pt, donor_defaults.tick_length_pt, target_defaults.tick_length_pt);
            t_sr.grid_pt = copy_role_field(d_sr.grid_pt, donor_defaults.grid_pt, target_defaults.grid_pt);
        }
        if groups.error_bars_and_legend {
            self.legend.bordered = donor.legend.bordered;
            self.legend.visible = donor.legend.visible;
            self.legend.reverse_order = donor.legend.reverse_order;
            self.legend.mode = donor.legend.mode;
            self.legend.position_pt = donor.legend.position_pt;

            self.figure_style.type_roles.legend_pt =
                copy_role_field(donor.figure_style.type_roles.legend_pt, donor_defaults.legend_pt, target_defaults.legend_pt);
            self.figure_style.stroke_roles.error_bar_pt =
                copy_role_field(donor.figure_style.stroke_roles.error_bar_pt, donor_defaults.error_bar_pt, target_defaults.error_bar_pt);
            self.figure_style.stroke_roles.error_cap_width_pt = copy_role_field(
                donor.figure_style.stroke_roles.error_cap_width_pt,
                donor_defaults.error_cap_width_pt,
                target_defaults.error_cap_width_pt,
            );
        }
        if groups.marks_and_annotations {
            let d_mr = &donor.figure_style.marker_role;
            let t_mr = &mut self.figure_style.marker_role;
            t_mr.diameter_pt = copy_role_field(d_mr.diameter_pt, donor_defaults.marker_diameter_pt, target_defaults.marker_diameter_pt);
            t_mr.outline_pt = copy_role_field(d_mr.outline_pt, donor_defaults.marker_outline_pt, target_defaults.marker_outline_pt);
            t_mr.shape_cycle.clone_from(&d_mr.shape_cycle);

            let d_sr = &donor.figure_style.stroke_roles;
            let t_sr = &mut self.figure_style.stroke_roles;
            t_sr.data_line_pt = copy_role_field(d_sr.data_line_pt, donor_defaults.data_line_pt, target_defaults.data_line_pt);
            t_sr.fit_curve_pt = copy_role_field(d_sr.fit_curve_pt, donor_defaults.fit_curve_pt, target_defaults.fit_curve_pt);
            t_sr.reference_pt = copy_role_field(d_sr.reference_pt, donor_defaults.reference_pt, target_defaults.reference_pt);
            t_sr.arrow_pt = copy_role_field(d_sr.arrow_pt, donor_defaults.arrow_pt, target_defaults.arrow_pt);
            t_sr.leader_pt = copy_role_field(d_sr.leader_pt, donor_defaults.leader_pt, target_defaults.leader_pt);

            let d_tr = &donor.figure_style.type_roles;
            let t_tr = &mut self.figure_style.type_roles;
            t_tr.annotation_pt = copy_role_field(d_tr.annotation_pt, donor_defaults.annotation_pt, target_defaults.annotation_pt);
            t_tr.dense_pt = copy_role_field(d_tr.dense_pt, donor_defaults.dense_pt, target_defaults.dense_pt);

            let d_sp = &donor.figure_style.spacing;
            let t_sp = &mut self.figure_style.spacing;
            t_sp.xs_pt = copy_role_field(d_sp.xs_pt, donor_defaults.spacing_xs_pt, target_defaults.spacing_xs_pt);
            t_sp.sm_pt = copy_role_field(d_sp.sm_pt, donor_defaults.spacing_sm_pt, target_defaults.spacing_sm_pt);
            t_sp.md_pt = copy_role_field(d_sp.md_pt, donor_defaults.spacing_md_pt, target_defaults.spacing_md_pt);
            t_sp.lg_pt = copy_role_field(d_sp.lg_pt, donor_defaults.spacing_lg_pt, target_defaults.spacing_lg_pt);
            t_sp.xl_pt = copy_role_field(d_sp.xl_pt, donor_defaults.spacing_xl_pt, target_defaults.spacing_xl_pt);
        }

        if reset_target_overrides {
            self.reset_element_overrides(&target_defaults);
        }

        let donor_y_eb = if groups.error_bars_and_legend {
            donor.series.first().and_then(|s| s.y_error_bars).or_else(|| match donor.multivariate.as_ref().map(|m| &m.plot_mode) {
                Some(MultivariatePlotMode::CategoricalSummary { y_error_bars, .. }) => *y_error_bars,
                _ => None,
            })
        } else {
            None
        };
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
            if let Some(d_eb) = donor_y_eb
                && let Some(eb) = &mut series.y_error_bars
                && (reset_target_overrides || !error_bar_has_style_override(eb, &target_defaults))
            {
                apply_donor_error_bar_style(eb, &d_eb, reset_target_overrides);
            }
            if let Some(d_eb) = donor_x_eb
                && let Some(eb) = &mut series.x_error_bars
                && (reset_target_overrides || !error_bar_has_style_override(eb, &target_defaults))
            {
                apply_donor_error_bar_style(eb, &d_eb, reset_target_overrides);
            }
        }

        let donor_continuous = donor.multivariate.as_ref().and_then(|m| match &m.color {
            ColorChannelMapping::Continuous { ramp, color_bins, lowclip, highclip, nan_color, .. } => {
                Some((ramp, *color_bins, *lowclip, *highclip, *nan_color))
            }
            _ => None,
        });

        if let Some(mv) = &mut self.multivariate {
            let primary_swatch = self.palette.color_at(0);
            if groups.palette {
                match &mut mv.color {
                    ColorChannelMapping::Constant(color) => *color = primary_swatch,
                    ColorChannelMapping::Categorical { palette, .. } => *palette = self.palette,
                    ColorChannelMapping::Continuous { ramp, color_bins, lowclip, highclip, nan_color, .. } => {
                        if let Some((d_ramp, d_bins, d_lo, d_hi, d_nan)) = donor_continuous {
                            *ramp = d_ramp.clone();
                            *color_bins = d_bins;
                            *lowclip = d_lo;
                            *highclip = d_hi;
                            *nan_color = d_nan;
                        }
                    }
                }
            }
            if let MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars } = &mut mv.plot_mode {
                if groups.palette {
                    recolor_gdo(gdo, primary_swatch);
                }
                if let Some(d_eb) = donor_y_eb
                    && let Some(eb) = y_error_bars
                    && (reset_target_overrides || !error_bar_has_style_override(eb, &target_defaults))
                {
                    apply_donor_error_bar_style(eb, &d_eb, reset_target_overrides);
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
            if let Some(m) = gdo_marker_mut(&mut series.gdo) {
                m.shape = default_marker_shape(idx);
                m.size_pt = target_defaults.marker_diameter_pt;
                m.stroke_width_pt = target_defaults.marker_outline_pt;
            }
            if let Some(eb) = &mut series.y_error_bars {
                reset_error_bar_style(eb, target_defaults);
            }
            if let Some(eb) = &mut series.x_error_bars {
                reset_error_bar_style(eb, target_defaults);
            }
        }

        if let Some(mv) = &mut self.multivariate
            && let MultivariatePlotMode::CategoricalSummary { y_error_bars: Some(eb), .. } = &mut mv.plot_mode
        {
            reset_error_bar_style(eb, target_defaults);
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

    fn count_preserved_target_overrides(&self, old_palette: PaletteId, target_defaults: &crate::figure_style::FigureStyleDefaults) -> usize {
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
            let expected_shape = self
                .figure_style
                .marker_role
                .shape_cycle
                .as_deref()
                .and_then(|c| (!c.is_empty()).then(|| c.get(idx % c.len()).copied()).flatten())
                .unwrap_or_else(|| default_marker_shape(idx));
            if let Some(m) = gdo_marker(&series.gdo)
                && ((m.shape != default_marker_shape(idx) && m.shape != expected_shape)
                    || (m.size_pt - target_defaults.marker_diameter_pt).abs() > EPS
                    || (m.stroke_width_pt - target_defaults.marker_outline_pt).abs() > EPS)
            {
                count = count.saturating_add(1);
            }
            if let Some(eb) = &series.y_error_bars
                && error_bar_has_style_override(eb, target_defaults)
            {
                count = count.saturating_add(1);
            }
            if let Some(eb) = &series.x_error_bars
                && error_bar_has_style_override(eb, target_defaults)
            {
                count = count.saturating_add(1);
            }
        }

        if let Some(mv) = &self.multivariate
            && let MultivariatePlotMode::CategoricalSummary { y_error_bars: Some(eb), .. } = &mv.plot_mode
            && error_bar_has_style_override(eb, target_defaults)
        {
            count = count.saturating_add(1);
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
