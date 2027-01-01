//! Graph specification float-finiteness, geometry-bounds, and full validation routines.

use curvebook_palette::{ColorRamp, MarkerStyle};

use super::annotations::{BracketLabelMode, GraphAnnotation, MAX_GRAPH_ANNOTATIONS};
use super::axis::AxisSpec;
use super::series::{
    ColorChannelMapping, ColorScale, ErrorBarSpec, GraphicalDataObject, MultivariateGraphEncoding, MultivariatePlotMode, SizeChannelMapping,
};
use super::spec::{GraphSpec, MAX_VOLCANO_AUTO_LABELS, MAX_VOLCANO_PINNED_LABEL_BYTES, MAX_VOLCANO_PINNED_LABELS};
use crate::archetypes::LevelOrderKind;
use crate::error::{DocError, validate_rows, validate_title};

/// Maximum number of [`super::SeriesSpec`] entries allowed on a single [`GraphSpec`].
const MAX_GRAPH_SERIES: usize = crate::MAX_DATA_SETS;

/// Maximum number of [`super::PairwiseBracketSpec`] entries allowed on a single [`GraphSpec`].
const MAX_GRAPH_COMPARISONS: usize = 4_096;

/// Maximum number of [`super::PointStyleOverride`] entries allowed on a single [`GraphSpec`].
const MAX_GRAPH_POINT_OVERRIDES: usize = 100_000;

/// Maximum number of gradient color stops allowed on a custom [`ColorRamp`].
const MAX_CUSTOM_COLOR_RAMP_STOPS: usize = 256;

impl GraphSpec {
    /// Return the first non-finite float field path in this graph specification, if any.
    #[must_use]
    pub fn first_non_finite_float(&self) -> Option<&'static str> {
        if !self.canvas_size_pt.width.is_finite() || !self.canvas_size_pt.height.is_finite() {
            return Some("spec.canvas_size_pt");
        }
        if let Some(field) = self.figure_style.first_non_finite_float() {
            return Some(field);
        }
        if let Some(field) = self.x_axis.first_non_finite_float() {
            return Some(field);
        }
        if let Some(field) = self.y_axis.first_non_finite_float() {
            return Some(field);
        }
        if let Some(field) = self.y2_axis.as_ref().and_then(AxisSpec::first_non_finite_float) {
            return Some(field);
        }
        for series in &self.series {
            if let Some(field) = gdo_non_finite(&series.gdo) {
                return Some(field);
            }
            if !series.offset.x_data.is_finite() || !series.offset.x_pt.is_finite() || !series.offset.y_pt.is_finite() {
                return Some("spec.series.offset");
            }
            if series.bar_width_override_pt.is_some_and(|w| !w.is_finite()) {
                return Some("spec.series.bar_width_override_pt");
            }
            if series.direct_label_offset_pt.is_some_and(|(dx, dy)| !dx.is_finite() || !dy.is_finite()) {
                return Some("spec.series.direct_label_offset_pt");
            }
            if let Some(field) = series.y_error_bars.as_ref().and_then(error_bars_non_finite) {
                return Some(field);
            }
            if let Some(field) = series.x_error_bars.as_ref().and_then(error_bars_non_finite) {
                return Some(field);
            }
        }
        if let Some(mv) = &self.multivariate
            && let Some(field) = multivariate_non_finite(mv)
        {
            return Some(field);
        }
        for cmp in &self.comparisons {
            if !cmp.stroke_width_pt.is_finite() || !cmp.font_size_pt.is_finite() || cmp.bracket_step_pt.is_some_and(|v| !v.is_finite()) {
                return Some("spec.comparisons");
            }
        }
        if let Some(cld) = &self.compact_letter_display {
            if !cld.font_size_pt.is_finite() || cld.offset_pt.is_some_and(|v| !v.is_finite()) {
                return Some("spec.compact_letter_display");
            }
            if cld.alpha_override.is_some_and(|a| !a.is_finite()) {
                return Some("spec.compact_letter_display.alpha_override");
            }
        }
        for ann in &self.annotations {
            if let Some(field) = annotation_non_finite(ann) {
                return Some(field);
            }
        }
        for ov in &self.point_overrides {
            if ov.size_pt.is_some_and(|v| !v.is_finite()) || ov.border_width_pt.is_some_and(|v| !v.is_finite()) {
                return Some("spec.point_overrides");
            }
        }
        if self.legend.position_pt.is_some_and(|(x, y)| !x.is_finite() || !y.is_finite()) {
            return Some("spec.legend.position_pt");
        }
        if !self.heatmap_labels.cell_gap_pt.is_finite() {
            return Some("spec.heatmap_labels.cell_gap_pt");
        }
        if !self.histogram.bar_alpha.is_finite() {
            return Some("spec.histogram.bar_alpha");
        }
        if let crate::analysis::FrequencyBinningRule::ExplicitWidth { width } = self.histogram.binning_rule
            && !width.is_finite()
        {
            return Some("spec.histogram.binning_rule.width");
        }
        if self.volcano.p_threshold.is_some_and(|p| !p.is_finite()) {
            return Some("spec.volcano.p_threshold");
        }
        if self.volcano.fc_lower.is_some_and(|v| !v.is_finite()) {
            return Some("spec.volcano.fc_lower");
        }
        if self.volcano.fc_upper.is_some_and(|v| !v.is_finite()) {
            return Some("spec.volcano.fc_upper");
        }
        if !self.volcano.ns_alpha.is_finite() {
            return Some("spec.volcano.ns_alpha");
        }
        if let super::axis::AspectMode::Fixed(ratio) = self.aspect_mode
            && !ratio.is_finite()
        {
            return Some("spec.aspect_mode");
        }
        None
    }

    /// Normalize recoverable legacy 0.2.0 graph geometry anomalies (negative axis gaps,
    /// non-positive tick intervals, and reversed multivariate color clamps) with load warnings (`CB-1553`).
    pub(crate) fn normalize_legacy_geometry(&mut self, warnings: &mut Vec<String>) {
        self.x_axis.normalize_legacy_geometry("X", warnings);
        self.y_axis.normalize_legacy_geometry("Y", warnings);
        if let Some(y2) = &mut self.y2_axis {
            y2.normalize_legacy_geometry("Y2", warnings);
        }
        if let Some(mv) = &mut self.multivariate
            && let ColorChannelMapping::Continuous { domain_clamp: Some((lo, hi)), .. } = &mut mv.color
            && lo.is_finite()
            && hi.is_finite()
            && *lo > *hi
        {
            std::mem::swap(lo, hi);
            warnings.push(format!("swapped reversed multivariate color domain_clamp ({hi}, {lo}) to ({lo}, {hi})"));
        }
    }

    /// Validate axis segment counts, geometry bounds, and float finiteness without checking string title ceilings
    /// (allowing `engine` command handlers to surface `TitleTooLong` with `ErrorCode::ResourceLimit`).
    pub fn validate_geometry_and_bounds(&self) -> Result<(), DocError> {
        self.primary_source_sheet_id.validate_non_empty_bounded()?;
        self.x_axis.validate_geometry_and_bounds()?;
        self.y_axis.validate_geometry_and_bounds()?;
        if let Some(y2) = &self.y2_axis {
            y2.validate_geometry_and_bounds()?;
        }
        self.figure_style.validate()?;
        if let Some(caption) = &self.caption {
            caption.validate()?;
        }
        if let Some(field) = self.first_non_finite_float() {
            return Err(DocError::InvalidGraphSpec { field, reason: "graph specification float must be finite" });
        }
        let geom_err = |reason: &'static str| DocError::InvalidGraphSpec { field: "graph.spec", reason };
        if self.canvas_size_pt.width <= 0.0 || self.canvas_size_pt.height <= 0.0 {
            return Err(geom_err("spec.canvas_size_pt width and height must be > 0"));
        }
        if let super::axis::AspectMode::Fixed(ratio) = self.aspect_mode
            && ratio <= 0.0
        {
            return Err(geom_err("spec.aspect_mode fixed ratio must be finite and > 0"));
        }
        if !(0.0..=12.0).contains(&self.heatmap_labels.cell_gap_pt) {
            return Err(geom_err("spec.heatmap_labels.cell_gap_pt must lie in [0, 12]"));
        }
        if !(0.05..=1.0).contains(&self.histogram.bar_alpha) {
            return Err(geom_err("spec.histogram.bar_alpha must lie in [0.05, 1.0]"));
        }
        if let crate::analysis::FrequencyBinningRule::ExplicitWidth { width } = self.histogram.binning_rule
            && width <= 0.0
        {
            return Err(geom_err("spec.histogram.binning_rule.width must be > 0"));
        }
        if !(crate::analysis::BootstrapCiSpec::MIN_RESAMPLES..=crate::analysis::BootstrapCiSpec::MAX_RESAMPLES)
            .contains(&self.estimation.bootstrap.resamples)
        {
            return Err(geom_err("spec.estimation.bootstrap.resamples must lie in [200, 50000]"));
        }
        if self.estimation.bootstrap.seed > crate::analysis::BootstrapCiSpec::MAX_SEED {
            return Err(geom_err("spec.estimation.bootstrap.seed exceeds MAX_SEED"));
        }
        if self.volcano.p_threshold.is_some_and(|p| !(0.0..1.0).contains(&p) || p == 0.0) {
            return Err(geom_err("spec.volcano.p_threshold must lie strictly in (0, 1)"));
        }
        if let (Some(lo), Some(hi)) = (self.volcano.fc_lower, self.volcano.fc_upper)
            && lo > hi
        {
            return Err(geom_err("spec.volcano.fc_lower must not exceed spec.volcano.fc_upper"));
        }
        if !(0.05..=1.0).contains(&self.volcano.ns_alpha) {
            return Err(geom_err("spec.volcano.ns_alpha must lie in [0.05, 1.0]"));
        }
        if self.volcano.top_n_labels > MAX_VOLCANO_AUTO_LABELS {
            return Err(geom_err("spec.volcano.top_n_labels exceeds MAX_VOLCANO_AUTO_LABELS"));
        }
        if self.volcano.pinned_labels.len() > MAX_VOLCANO_PINNED_LABELS {
            return Err(geom_err("spec.volcano.pinned_labels count exceeds MAX_VOLCANO_PINNED_LABELS"));
        }
        for lbl in &self.volcano.pinned_labels {
            let trimmed = lbl.trim();
            if trimmed.is_empty() || lbl.len() > MAX_VOLCANO_PINNED_LABEL_BYTES {
                return Err(geom_err("spec.volcano.pinned_labels entries must be non-empty and <= 128 bytes"));
            }
        }
        if self.annotations.len() > MAX_GRAPH_ANNOTATIONS {
            return Err(geom_err("spec.annotations count exceeds maximum allowed MAX_GRAPH_ANNOTATIONS"));
        }
        if self.series.len() > MAX_GRAPH_SERIES {
            return Err(DocError::TooManyDataSets { count: self.series.len(), max: MAX_GRAPH_SERIES });
        }
        if self.comparisons.len() > MAX_GRAPH_COMPARISONS {
            return Err(DocError::TooManyCells { count: self.comparisons.len(), max: MAX_GRAPH_COMPARISONS });
        }
        if self.point_overrides.len() > MAX_GRAPH_POINT_OVERRIDES {
            return Err(DocError::TooManyCells { count: self.point_overrides.len(), max: MAX_GRAPH_POINT_OVERRIDES });
        }
        if self.dismissed_advisories.len() > 64 {
            return Err(geom_err("spec.dismissed_advisories count exceeds maximum allowed 64"));
        }
        for code in &self.dismissed_advisories {
            if code.trim().is_empty() || code.len() > 128 {
                return Err(geom_err("spec.dismissed_advisories entries must be non-empty and <= 128 bytes"));
            }
        }
        for series in &self.series {
            series.source_sheet_id.validate_non_empty_bounded()?;
            validate_gdo_bounds(&series.gdo)?;
            if series.bar_width_override_pt.is_some_and(|w| w <= 0.0) {
                return Err(geom_err("spec.series.bar_width_override_pt must be finite and > 0"));
            }
            for eb in series.y_error_bars.iter().chain(series.x_error_bars.iter()) {
                if eb.stroke_width_pt.is_some_and(|v| v < 0.0) || eb.cap_width_pt.is_some_and(|v| v < 0.0) {
                    return Err(geom_err("spec.series error_bars stroke_width_pt and cap_width_pt must be >= 0"));
                }
            }
            if let Some(ro) = &series.regression_overlay {
                ro.result_sheet_id.validate_non_empty_bounded()?;
                if !(256..=1024).contains(&ro.sample_segments) {
                    return Err(geom_err("spec.series.regression_overlay.sample_segments must be in [256, 1024]"));
                }
            }
        }
        for cmp in &self.comparisons {
            if cmp.stroke_width_pt < 0.0 || cmp.font_size_pt <= 0.0 || cmp.bracket_step_pt.is_some_and(|v| v < 0.0) {
                return Err(geom_err("spec.comparisons stroke_width_pt/bracket_step_pt must be >= 0 and font_size_pt > 0"));
            }
        }
        if let Some(mv) = &self.multivariate {
            match &mv.color {
                ColorChannelMapping::Continuous { ramp, domain_clamp, scale, color_bins, .. } => {
                    if let ColorRamp::Custom { stops } = ramp
                        && stops.len() > MAX_CUSTOM_COLOR_RAMP_STOPS
                    {
                        return Err(geom_err("spec.multivariate.color.ramp custom stops exceed maximum allowed"));
                    }
                    if let Some((lo, hi)) = domain_clamp
                        && lo > hi
                    {
                        return Err(geom_err("spec.multivariate.color.domain_clamp must satisfy min <= max"));
                    }
                    if let ColorScale::Symlog10 { linthresh } = scale
                        && *linthresh <= 0.0
                    {
                        return Err(geom_err("spec.multivariate.color.scale.linthresh must be > 0"));
                    }
                    if color_bins.is_some_and(|n| n < 2) {
                        return Err(geom_err("spec.multivariate.color.color_bins must be >= 2"));
                    }
                }
                ColorChannelMapping::Categorical { level_order_override: Some(spec), .. } => {
                    if let LevelOrderKind::Explicit(levels) = &spec.order {
                        validate_rows(levels.len())?;
                    }
                }
                ColorChannelMapping::Constant(_) | ColorChannelMapping::Categorical { level_order_override: None, .. } => {}
            }
            match mv.size {
                SizeChannelMapping::Constant { radius_pt } if radius_pt <= 0.0 => {
                    return Err(geom_err("spec.multivariate.size.radius_pt must be > 0"));
                }
                SizeChannelMapping::Variable { min_radius_pt, max_radius_pt, .. } if min_radius_pt <= 0.0 || max_radius_pt < min_radius_pt => {
                    return Err(geom_err("spec.multivariate.size variable radii must satisfy 0 < min <= max"));
                }
                _ => {}
            }
            if let MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars } = &mv.plot_mode {
                validate_gdo_bounds(gdo)?;
                if let Some(eb) = y_error_bars
                    && (eb.stroke_width_pt.is_some_and(|v| v < 0.0) || eb.cap_width_pt.is_some_and(|v| v < 0.0))
                {
                    return Err(geom_err("spec.multivariate.plot_mode.y_error_bars widths must be >= 0"));
                }
            }
        }
        for ann in &self.annotations {
            match ann {
                GraphAnnotation::ModelEquation { bounds_pt, font_size_pt, .. } => {
                    if bounds_pt.width < 0.0 || bounds_pt.height < 0.0 {
                        return Err(DocError::InvalidGraphSpec {
                            field: "spec.annotations.model_equation.bounds_pt",
                            reason: "spec.annotations.model_equation bounds_pt dimensions must be >= 0",
                        });
                    }
                    if *font_size_pt <= 0.0 || *font_size_pt > 144.0 {
                        return Err(DocError::InvalidGraphSpec {
                            field: "spec.annotations.model_equation.font_size_pt",
                            reason: "spec.annotations.model_equation font_size_pt must be in (0, 144]",
                        });
                    }
                }
                GraphAnnotation::TextBox { bounds_pt, .. } => {
                    if bounds_pt.width < 0.0 || bounds_pt.height < 0.0 {
                        return Err(DocError::InvalidGraphSpec {
                            field: "spec.annotations.text_box.bounds_pt",
                            reason: "spec.annotations.bounds_pt dimensions must be >= 0",
                        });
                    }
                }
                GraphAnnotation::EmbeddedResultTable { bounds_pt, selected_rows, selected_cols, style, .. } => {
                    if bounds_pt.width < 0.0 || bounds_pt.height < 0.0 {
                        return Err(DocError::InvalidGraphSpec {
                            field: "spec.annotations.embedded_result_table.bounds_pt",
                            reason: "spec.annotations.bounds_pt dimensions must be >= 0",
                        });
                    }
                    if let Some(rows) = selected_rows
                        && rows.len() > crate::MAX_ROWS
                    {
                        return Err(DocError::TooManyRows { count: rows.len(), max: crate::MAX_ROWS });
                    }
                    let max_selected_cols = crate::MAX_DATA_SETS.saturating_mul(crate::MAX_SUBCOLUMNS);
                    if let Some(cols) = selected_cols
                        && cols.len() > max_selected_cols
                    {
                        return Err(DocError::TooManyDataSets { count: cols.len(), max: max_selected_cols });
                    }
                    style.validate()?;
                }
                GraphAnnotation::Shape { bounds_pt, stroke_width_pt, .. } => {
                    if bounds_pt.width < 0.0 || bounds_pt.height < 0.0 {
                        return Err(DocError::InvalidGraphSpec {
                            field: "spec.annotations.shape.bounds_pt",
                            reason: "spec.annotations.shape bounds_pt dimensions must be >= 0",
                        });
                    }
                    if *stroke_width_pt < 0.0 {
                        return Err(DocError::InvalidGraphSpec {
                            field: "spec.annotations.shape.stroke_width_pt",
                            reason: "spec.annotations.shape stroke_width_pt must be >= 0",
                        });
                    }
                }
                GraphAnnotation::LineOrArrow { width_pt, .. } => {
                    if width_pt.is_some_and(|w| w <= 0.0) {
                        return Err(DocError::InvalidGraphSpec {
                            field: "spec.annotations.line_or_arrow.width_pt",
                            reason: "spec.annotations.line_or_arrow width_pt must be > 0",
                        });
                    }
                }
                GraphAnnotation::EmbeddedImage { bounds_pt, crop, border, .. } => {
                    if bounds_pt.width <= 0.0 || bounds_pt.height <= 0.0 {
                        return Err(DocError::InvalidGraphSpec {
                            field: "spec.annotations.embedded_image.bounds_pt",
                            reason: "spec.annotations.embedded_image bounds_pt width and height must be > 0",
                        });
                    }
                    crop.validate()?;
                    if let Some(b) = border {
                        b.validate()?;
                    }
                }
            }
        }
        for ov in &self.point_overrides {
            if ov.size_pt.is_some_and(|v| v <= 0.0) {
                return Err(DocError::InvalidGraphSpec {
                    field: "spec.point_overrides.size_pt",
                    reason: "spec.point_overrides.size_pt must be finite and > 0",
                });
            }
            if ov.border_width_pt.is_some_and(|v| v < 0.0) {
                return Err(DocError::InvalidGraphSpec {
                    field: "spec.point_overrides.border_width_pt",
                    reason: "spec.point_overrides.border_width_pt must be finite and >= 0",
                });
            }
        }
        if let Some(cld) = &self.compact_letter_display {
            if cld.font_size_pt <= 0.0 || cld.font_size_pt > 144.0 {
                return Err(DocError::InvalidGraphSpec {
                    field: "spec.compact_letter_display.font_size_pt",
                    reason: "spec.compact_letter_display.font_size_pt must be in (0, 144]",
                });
            }
            if cld.offset_pt.is_some_and(|v| !(0.0..=200.0).contains(&v)) {
                return Err(DocError::InvalidGraphSpec {
                    field: "spec.compact_letter_display.offset_pt",
                    reason: "spec.compact_letter_display.offset_pt must be in [0, 200]",
                });
            }
            if cld.alpha_override.is_some_and(|a| a <= 0.0 || a >= 1.0) {
                return Err(DocError::InvalidGraphSpec {
                    field: "spec.compact_letter_display.alpha_override",
                    reason: "spec.compact_letter_display.alpha_override must be in (0, 1)",
                });
            }
        }
        Ok(())
    }

    /// Validate axis segment counts, title byte ceilings, geometry bounds, and float finiteness.
    pub fn validate(&self) -> Result<(), DocError> {
        validate_title(&self.title)?;
        for series in &self.series {
            if let Some(label) = &series.legend_label {
                validate_title(label)?;
            }
        }
        for cmp in &self.comparisons {
            cmp.result_sheet_id.validate_non_empty_bounded()?;
            if let BracketLabelMode::Custom(label) = &cmp.label_mode {
                validate_title(label)?;
            }
        }
        if let Some(cld) = &self.compact_letter_display {
            cld.result_sheet_id.validate_non_empty_bounded()?;
        }
        if let Some(mv) = &self.multivariate
            && let ColorChannelMapping::Categorical { level_order_override: Some(spec), .. } = &mv.color
            && let LevelOrderKind::Explicit(levels) = &spec.order
        {
            for level in levels {
                validate_title(level)?;
            }
        }
        for ann in &self.annotations {
            match ann {
                GraphAnnotation::TextBox { markdown, .. } => {
                    if markdown.len() > crate::ids::MAX_FLOATING_NOTE_BODY_BYTES {
                        return Err(DocError::TitleTooLong { byte_len: markdown.len(), max: crate::ids::MAX_FLOATING_NOTE_BODY_BYTES });
                    }
                }
                GraphAnnotation::EmbeddedResultTable { result_sheet_id, tab_id, .. } => {
                    result_sheet_id.validate_non_empty_bounded()?;
                    if let Some(tid) = tab_id {
                        validate_title(tid)?;
                    }
                }
                GraphAnnotation::ModelEquation { result_sheet_id, .. } => {
                    result_sheet_id.validate_non_empty_bounded()?;
                }
                GraphAnnotation::EmbeddedImage { asset_id, .. } => {
                    validate_title(asset_id)?;
                }
                GraphAnnotation::LineOrArrow { .. } | GraphAnnotation::Shape { .. } => {}
            }
        }
        self.x_axis.validate_titles()?;
        self.y_axis.validate_titles()?;
        if let Some(y2) = &self.y2_axis {
            y2.validate_titles()?;
        }
        self.validate_geometry_and_bounds()
    }
}

fn marker_non_finite(marker: &MarkerStyle) -> Option<&'static str> {
    if !marker.size_pt.is_finite() || !marker.stroke_width_pt.is_finite() {
        return Some("spec.series.marker");
    }
    None
}

fn error_bars_non_finite(bars: &ErrorBarSpec) -> Option<&'static str> {
    if bars.stroke_width_pt.is_some_and(|v| !v.is_finite()) || bars.cap_width_pt.is_some_and(|v| !v.is_finite()) {
        return Some("spec.series.error_bars");
    }
    None
}

fn validate_marker_bounds(marker: &MarkerStyle) -> Result<(), DocError> {
    if marker.size_pt <= 0.0 || marker.stroke_width_pt < 0.0 {
        return Err(DocError::InvalidGraphSpec { field: "spec.series.marker", reason: "marker size_pt must be > 0 and stroke_width_pt >= 0" });
    }
    Ok(())
}

fn validate_gdo_bounds(gdo: &GraphicalDataObject) -> Result<(), DocError> {
    let invalid = |reason: &'static str| DocError::InvalidGraphSpec { field: "spec.series.gdo", reason };
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, .. } => {
            if let Some(m) = marker {
                validate_marker_bounds(m)?;
            }
            if let Some(l) = line
                && l.stroke_width_pt < 0.0
            {
                return Err(invalid("spec.series.gdo connecting line stroke_width_pt must be >= 0"));
            }
        }
        GraphicalDataObject::BarWithReplicates { border_width_pt, .. } if *border_width_pt < 0.0 => {
            return Err(invalid("spec.series.gdo bar border_width_pt must be >= 0"));
        }
        GraphicalDataObject::AlignedDotPlot { marker, .. } => validate_marker_bounds(marker)?,
        GraphicalDataObject::FloatingBar { border_width_pt, .. } if *border_width_pt < 0.0 => {
            return Err(invalid("spec.series.gdo floating_bar border_width_pt must be >= 0"));
        }
        GraphicalDataObject::BeforeAfterLines { marker, stroke_width_pt, .. } => {
            if let Some(m) = marker {
                validate_marker_bounds(m)?;
            }
            if *stroke_width_pt < 0.0 {
                return Err(invalid("spec.series.gdo before_after_lines stroke_width_pt must be >= 0"));
            }
        }
        GraphicalDataObject::KaplanMeierStep { stroke_width_pt, .. } if *stroke_width_pt < 0.0 => {
            return Err(invalid("spec.series.gdo kaplan_meier_step stroke_width_pt must be >= 0"));
        }
        GraphicalDataObject::Raincloud { marker, .. } => {
            if let Some(m) = marker {
                validate_marker_bounds(m)?;
            }
        }
        GraphicalDataObject::BarWithReplicates { .. }
        | GraphicalDataObject::BoxAndWhisker { .. }
        | GraphicalDataObject::Violin { .. }
        | GraphicalDataObject::FloatingBar { .. }
        | GraphicalDataObject::KaplanMeierStep { .. }
        | GraphicalDataObject::PartsOfWhole { .. } => {}
    }
    Ok(())
}

fn gdo_non_finite(gdo: &GraphicalDataObject) -> Option<&'static str> {
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, area_fill, .. } => {
            if let Some(m) = marker
                && let Some(field) = marker_non_finite(m)
            {
                return Some(field);
            }
            if let Some(l) = line
                && !l.stroke_width_pt.is_finite()
            {
                return Some("spec.series.line.stroke_width_pt");
            }
            if let Some(area) = area_fill
                && !area.baseline_y.is_finite()
            {
                return Some("spec.series.area_fill.baseline_y");
            }
            None
        }
        GraphicalDataObject::BarWithReplicates { border_width_pt, .. } | GraphicalDataObject::FloatingBar { border_width_pt, .. } => {
            (!border_width_pt.is_finite()).then_some("spec.series.border_width_pt")
        }
        GraphicalDataObject::AlignedDotPlot { marker, .. } => marker_non_finite(marker),
        GraphicalDataObject::BeforeAfterLines { marker, stroke_width_pt, .. } => {
            if let Some(m) = marker
                && let Some(field) = marker_non_finite(m)
            {
                return Some(field);
            }
            (!stroke_width_pt.is_finite()).then_some("spec.series.stroke_width_pt")
        }
        GraphicalDataObject::KaplanMeierStep { stroke_width_pt, .. } => (!stroke_width_pt.is_finite()).then_some("spec.series.stroke_width_pt"),
        GraphicalDataObject::Raincloud { marker, .. } => marker.as_ref().and_then(marker_non_finite),
        GraphicalDataObject::BoxAndWhisker { .. } | GraphicalDataObject::Violin { .. } | GraphicalDataObject::PartsOfWhole { .. } => None,
    }
}

fn multivariate_non_finite(mv: &MultivariateGraphEncoding) -> Option<&'static str> {
    if let ColorChannelMapping::Continuous { ramp, domain_clamp, scale, center, .. } = &mv.color {
        if domain_clamp.is_some_and(|(lo, hi)| !lo.is_finite() || !hi.is_finite()) {
            return Some("spec.multivariate.color.domain_clamp");
        }
        if center.is_some_and(|c| !c.is_finite()) {
            return Some("spec.multivariate.color.center");
        }
        if let ColorScale::Symlog10 { linthresh } = scale
            && !linthresh.is_finite()
        {
            return Some("spec.multivariate.color.scale.linthresh");
        }
        if let ColorRamp::Custom { stops } = ramp
            && stops.iter().any(|s| !s.position.is_finite())
        {
            return Some("spec.multivariate.color.ramp.stops");
        }
    }
    match mv.size {
        SizeChannelMapping::Constant { radius_pt } => {
            if !radius_pt.is_finite() {
                return Some("spec.multivariate.size.radius_pt");
            }
        }
        SizeChannelMapping::Variable { min_radius_pt, max_radius_pt, .. } => {
            if !min_radius_pt.is_finite() || !max_radius_pt.is_finite() {
                return Some("spec.multivariate.size.radius_range");
            }
        }
    }
    match &mv.plot_mode {
        MultivariatePlotMode::BubbleScatter => None,
        MultivariatePlotMode::CategoricalSummary { gdo, y_error_bars } => {
            gdo_non_finite(gdo).or_else(|| y_error_bars.as_ref().and_then(error_bars_non_finite))
        }
    }
}

fn annotation_non_finite(ann: &GraphAnnotation) -> Option<&'static str> {
    match ann {
        GraphAnnotation::TextBox { bounds_pt, .. } => (!bounds_pt.is_finite()).then_some("spec.annotations.bounds_pt"),
        GraphAnnotation::EmbeddedResultTable { bounds_pt, style, .. } => {
            if !bounds_pt.is_finite() {
                return Some("spec.annotations.bounds_pt");
            }
            style.first_non_finite_float("spec.annotations.embedded_table.style")
        }
        GraphAnnotation::LineOrArrow { start_pt, end_pt, width_pt, .. } => {
            if !start_pt.0.is_finite() || !start_pt.1.is_finite() || !end_pt.0.is_finite() || !end_pt.1.is_finite() {
                return Some("spec.annotations.line_endpoints");
            }
            if width_pt.is_some_and(|w| !w.is_finite()) {
                return Some("spec.annotations.line_or_arrow.width_pt");
            }
            None
        }
        GraphAnnotation::Shape { bounds_pt, stroke_width_pt, .. } => {
            if !bounds_pt.is_finite() || !stroke_width_pt.is_finite() {
                return Some("spec.annotations.shape");
            }
            None
        }
        GraphAnnotation::ModelEquation { bounds_pt, font_size_pt, .. } => {
            if !bounds_pt.is_finite() || !font_size_pt.is_finite() {
                return Some("spec.annotations.model_equation");
            }
            None
        }
        GraphAnnotation::EmbeddedImage { bounds_pt, rotation_deg, crop, border, .. } => {
            if !bounds_pt.is_finite() || !rotation_deg.is_finite() {
                return Some("spec.annotations.embedded_image");
            }
            if let Some(field) = crop.first_non_finite_float("spec.annotations.embedded_image.crop") {
                return Some(field);
            }
            if border.is_some_and(|b| !b.width_pt.is_finite()) {
                return Some("spec.annotations.embedded_image.border.width_pt");
            }
            None
        }
    }
}
