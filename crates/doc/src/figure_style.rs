//! Unified figure-style tokens and profile versioning (`R24.4a` / `docs/figure-design.md` §2).
//!
//! Each [`crate::GraphSpec`] carries one [`FigureStyle`] specifying its active
//! [`FigureStyleProfile`] (`UnifiedV1` or `LegacyV1`) and optional graph-level overrides
//! (`F2.7` defaults cascade: built-in profile -> project -> graph -> series -> element).

use curvebook_palette::MarkerShape;

use crate::error::DocError;
use crate::graph::{DiagnosticPlotKind, GraphKind};

/// Maximum number of entries allowed in [`FigureMarkerRole::shape_cycle`] (`F2.5`, `F6.1`).
pub const MAX_MARKER_SHAPE_CYCLE: usize = 16;

/// Versioned figure-style profile governing built-in defaults and legacy drawing behaviour (`F2.11`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum FigureStyleProfile {
    /// Unified publication figure style (`docs/figure-design.md` §2.1–§2.3).
    UnifiedV1,
    /// Frozen pre-refactor per-family style preserving saved schema `<= 11` figures (`F2.11`).
    ///
    /// Default in `R24.4a` so existing and newly created graphs produce zero visible change until
    /// `UnifiedV1` defaults are activated in `R24.4b`.
    #[default]
    LegacyV1,
}

/// Optional graph- or project-level overrides for figure typography roles (`docs/figure-design.md` §2.1).
///
/// Every `None` field inherits from the active [`FigureStyleProfile`] (and project-level style, if set).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct FigureTypeRoles {
    /// Graph title font size in PostScript points (`UnifiedV1` target: `12.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title_pt: Option<f64>,
    /// Axis title and colour-bar title font size in PostScript points (`UnifiedV1` target: `10.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis_title_pt: Option<f64>,
    /// Axis tick label and category label font size in PostScript points (`UnifiedV1` target: `8.5 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick_pt: Option<f64>,
    /// Legend entry font size in PostScript points (`UnifiedV1` target: `8.5 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legend_pt: Option<f64>,
    /// Significance brackets, compact letters, equations, fit-summary card, AUC badge, and threshold labels (`UnifiedV1` target: `8.5 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotation_pt: Option<f64>,
    /// Heatmap cell values, number-at-risk rows, point labels, and embedded tables (`UnifiedV1` target: `7.5 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dense_pt: Option<f64>,
    /// Panel badge letter font size on layout pages (`UnifiedV1` target: `12.0 pt`, bold).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_pt: Option<f64>,
}

impl FigureTypeRoles {
    /// Returns `true` when no type role override is set.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.title_pt.is_none()
            && self.axis_title_pt.is_none()
            && self.tick_pt.is_none()
            && self.legend_pt.is_none()
            && self.annotation_pt.is_none()
            && self.dense_pt.is_none()
            && self.badge_pt.is_none()
    }

    /// Every populated override paired with its field path.
    fn fields(&self) -> [(&'static str, Option<f64>); 7] {
        [
            ("figure_style.type_roles.title_pt", self.title_pt),
            ("figure_style.type_roles.axis_title_pt", self.axis_title_pt),
            ("figure_style.type_roles.tick_pt", self.tick_pt),
            ("figure_style.type_roles.legend_pt", self.legend_pt),
            ("figure_style.type_roles.annotation_pt", self.annotation_pt),
            ("figure_style.type_roles.dense_pt", self.dense_pt),
            ("figure_style.type_roles.badge_pt", self.badge_pt),
        ]
    }

    /// Validate that every populated font size is finite and strictly positive.
    pub fn validate(&self) -> Result<(), DocError> {
        for (field, val) in self.fields() {
            validate_positive_opt(field, val)?;
        }
        Ok(())
    }

    /// Field path of the first non-finite override, if any.
    #[must_use]
    pub fn first_non_finite_float(&self) -> Option<&'static str> {
        self.fields().into_iter().find_map(|(field, val)| val.filter(|v| !v.is_finite()).map(|_| field))
    }
}

/// Optional graph- or project-level overrides for figure stroke roles (`docs/figure-design.md` §2.2).
///
/// Every `None` field inherits from the active [`FigureStyleProfile`] (and project-level style, if set).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct FigureStrokeRoles {
    /// Axis spines and tick marks stroke width in PostScript points (`UnifiedV1` target: `1.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis_pt: Option<f64>,
    /// Axis tick mark length in PostScript points (`UnifiedV1` target: `4.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick_length_pt: Option<f64>,
    /// Error bar stem and cap stroke width in PostScript points (`UnifiedV1` target: `1.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_bar_pt: Option<f64>,
    /// Error bar horizontal/vertical cap width in PostScript points (`UnifiedV1` target: `4.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_cap_width_pt: Option<f64>,
    /// Default error bar line dash style inherited by series without an explicit dash override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_bar_dash: Option<curvebook_palette::LineDashStyle>,
    /// Connecting lines, survival steps, before-after lines, and bar/box outlines (`UnifiedV1` target: `1.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_line_pt: Option<f64>,
    /// Fitted curves and distribution overlays (`UnifiedV1` target: `1.5 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit_curve_pt: Option<f64>,
    /// Identity lines, thresholds, zero lines, cut heights, and quartile rules (`UnifiedV1` target: `0.75 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_pt: Option<f64>,
    /// Gridlines when enabled (`UnifiedV1` target: `0.5 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_pt: Option<f64>,
    /// Arrow annotations and PCA loading vectors (`UnifiedV1` target: `1.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrow_pt: Option<f64>,
    /// Plain leader lines tying a displaced label to its data point (`UnifiedV1` target: `0.5 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leader_pt: Option<f64>,
}

impl FigureStrokeRoles {
    /// Returns `true` when no stroke role override is set.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.axis_pt.is_none()
            && self.tick_length_pt.is_none()
            && self.error_bar_pt.is_none()
            && self.error_cap_width_pt.is_none()
            && self.error_bar_dash.is_none()
            && self.data_line_pt.is_none()
            && self.fit_curve_pt.is_none()
            && self.reference_pt.is_none()
            && self.grid_pt.is_none()
            && self.arrow_pt.is_none()
            && self.leader_pt.is_none()
    }

    /// Every populated override paired with its field path.
    fn fields(&self) -> [(&'static str, Option<f64>); 10] {
        [
            ("figure_style.stroke_roles.axis_pt", self.axis_pt),
            ("figure_style.stroke_roles.tick_length_pt", self.tick_length_pt),
            ("figure_style.stroke_roles.error_bar_pt", self.error_bar_pt),
            ("figure_style.stroke_roles.error_cap_width_pt", self.error_cap_width_pt),
            ("figure_style.stroke_roles.data_line_pt", self.data_line_pt),
            ("figure_style.stroke_roles.fit_curve_pt", self.fit_curve_pt),
            ("figure_style.stroke_roles.reference_pt", self.reference_pt),
            ("figure_style.stroke_roles.grid_pt", self.grid_pt),
            ("figure_style.stroke_roles.arrow_pt", self.arrow_pt),
            ("figure_style.stroke_roles.leader_pt", self.leader_pt),
        ]
    }

    /// Validate that every populated stroke width or length is finite and strictly positive.
    pub fn validate(&self) -> Result<(), DocError> {
        for (field, val) in self.fields() {
            validate_positive_opt(field, val)?;
        }
        Ok(())
    }

    /// Field path of the first non-finite override, if any.
    #[must_use]
    pub fn first_non_finite_float(&self) -> Option<&'static str> {
        self.fields().into_iter().find_map(|(field, val)| val.filter(|v| !v.is_finite()).map(|_| field))
    }
}

/// Optional graph- or project-level overrides for default marker geometry (`docs/figure-design.md` §2.3, `F2.5`).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct FigureMarkerRole {
    /// Default marker diameter in PostScript points (`UnifiedV1` target: `5.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diameter_pt: Option<f64>,
    /// Default marker outline width in PostScript points (`UnifiedV1` target: `1.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline_pt: Option<f64>,
    /// Optional cyclic series marker-shape order overriding the built-in `F2.5` cycle
    /// (`Circle`, `Square`, `TriangleUp`, `TriangleDown`, `Diamond`, `Hexagon`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shape_cycle: Option<Vec<MarkerShape>>,
}

impl FigureMarkerRole {
    /// Returns `true` when no marker role override is set.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.diameter_pt.is_none() && self.outline_pt.is_none() && self.shape_cycle.is_none()
    }

    /// Every populated numeric override paired with its field path.
    fn fields(&self) -> [(&'static str, Option<f64>); 2] {
        [("figure_style.marker_role.diameter_pt", self.diameter_pt), ("figure_style.marker_role.outline_pt", self.outline_pt)]
    }

    /// Validate that every populated marker dimension is finite and strictly positive, and that
    /// any configured `shape_cycle` is non-empty and within [`MAX_MARKER_SHAPE_CYCLE`].
    pub fn validate(&self) -> Result<(), DocError> {
        for (field, val) in self.fields() {
            validate_positive_opt(field, val)?;
        }
        if let Some(cycle) = &self.shape_cycle {
            if cycle.is_empty() {
                return Err(DocError::InvalidGraphSpec {
                    field: "figure_style.marker_role.shape_cycle",
                    reason: "figure_style marker shape_cycle must contain at least one shape",
                });
            }
            if cycle.len() > MAX_MARKER_SHAPE_CYCLE {
                return Err(DocError::InvalidGraphSpec {
                    field: "figure_style.marker_role.shape_cycle",
                    reason: "figure_style marker shape_cycle exceeds maximum length of 16",
                });
            }
        }
        Ok(())
    }

    /// Field path of the first non-finite override, if any.
    #[must_use]
    pub fn first_non_finite_float(&self) -> Option<&'static str> {
        self.fields().into_iter().find_map(|(field, val)| val.filter(|v| !v.is_finite()).map(|_| field))
    }
}

/// Optional graph- or project-level overrides for the five-step figure spacing scale (`docs/figure-design.md` §2.3, `F2.6`).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct FigureSpacingScale {
    /// Extra-small spacing step in PostScript points (`UnifiedV1` target: `2.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xs_pt: Option<f64>,
    /// Small spacing step in PostScript points (`UnifiedV1` target: `4.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sm_pt: Option<f64>,
    /// Medium spacing step in PostScript points (`UnifiedV1` target: `6.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub md_pt: Option<f64>,
    /// Large spacing step in PostScript points (`UnifiedV1` target: `8.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lg_pt: Option<f64>,
    /// Extra-large spacing step in PostScript points (`UnifiedV1` target: `12.0 pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub xl_pt: Option<f64>,
}

impl FigureSpacingScale {
    /// Returns `true` when no spacing override is set.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.xs_pt.is_none() && self.sm_pt.is_none() && self.md_pt.is_none() && self.lg_pt.is_none() && self.xl_pt.is_none()
    }

    /// Every populated override paired with its field path.
    fn fields(&self) -> [(&'static str, Option<f64>); 5] {
        [
            ("figure_style.spacing.xs_pt", self.xs_pt),
            ("figure_style.spacing.sm_pt", self.sm_pt),
            ("figure_style.spacing.md_pt", self.md_pt),
            ("figure_style.spacing.lg_pt", self.lg_pt),
            ("figure_style.spacing.xl_pt", self.xl_pt),
        ]
    }

    /// Validate that every populated spacing value is finite and strictly positive.
    pub fn validate(&self) -> Result<(), DocError> {
        for (field, val) in self.fields() {
            validate_positive_opt(field, val)?;
        }
        Ok(())
    }

    /// Field path of the first non-finite override, if any.
    #[must_use]
    pub fn first_non_finite_float(&self) -> Option<&'static str> {
        self.fields().into_iter().find_map(|(field, val)| val.filter(|v| !v.is_finite()).map(|_| field))
    }
}

/// Complete figure-style configuration attached to a [`crate::GraphSpec`] or [`crate::ProjectDocument`] (`F2.1`, `F2.7`, `F2.11`).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct FigureStyle {
    /// Active built-in style profile (`LegacyV1` or `UnifiedV1`).
    #[serde(default)]
    pub profile: FigureStyleProfile,
    /// Optional typography role overrides.
    #[serde(default, skip_serializing_if = "FigureTypeRoles::is_empty")]
    pub type_roles: FigureTypeRoles,
    /// Optional stroke role overrides.
    #[serde(default, skip_serializing_if = "FigureStrokeRoles::is_empty")]
    pub stroke_roles: FigureStrokeRoles,
    /// Optional marker geometry overrides.
    #[serde(default, skip_serializing_if = "FigureMarkerRole::is_empty")]
    pub marker_role: FigureMarkerRole,
    /// Optional spacing scale overrides.
    #[serde(default, skip_serializing_if = "FigureSpacingScale::is_empty")]
    pub spacing: FigureSpacingScale,
}

impl FigureStyle {
    /// Construct an un-overridden [`FigureStyleProfile::LegacyV1`] style.
    #[must_use]
    pub const fn legacy_v1() -> Self {
        Self {
            profile: FigureStyleProfile::LegacyV1,
            type_roles: FigureTypeRoles {
                title_pt: None,
                axis_title_pt: None,
                tick_pt: None,
                legend_pt: None,
                annotation_pt: None,
                dense_pt: None,
                badge_pt: None,
            },
            stroke_roles: FigureStrokeRoles {
                axis_pt: None,
                tick_length_pt: None,
                error_bar_pt: None,
                error_cap_width_pt: None,
                error_bar_dash: None,
                data_line_pt: None,
                fit_curve_pt: None,
                reference_pt: None,
                grid_pt: None,
                arrow_pt: None,
                leader_pt: None,
            },
            marker_role: FigureMarkerRole { diameter_pt: None, outline_pt: None, shape_cycle: None },
            spacing: FigureSpacingScale { xs_pt: None, sm_pt: None, md_pt: None, lg_pt: None, xl_pt: None },
        }
    }

    /// Construct an un-overridden [`FigureStyleProfile::UnifiedV1`] style.
    #[must_use]
    pub const fn unified_v1() -> Self {
        Self {
            profile: FigureStyleProfile::UnifiedV1,
            type_roles: FigureTypeRoles {
                title_pt: None,
                axis_title_pt: None,
                tick_pt: None,
                legend_pt: None,
                annotation_pt: None,
                dense_pt: None,
                badge_pt: None,
            },
            stroke_roles: FigureStrokeRoles {
                axis_pt: None,
                tick_length_pt: None,
                error_bar_pt: None,
                error_cap_width_pt: None,
                error_bar_dash: None,
                data_line_pt: None,
                fit_curve_pt: None,
                reference_pt: None,
                grid_pt: None,
                arrow_pt: None,
                leader_pt: None,
            },
            marker_role: FigureMarkerRole { diameter_pt: None, outline_pt: None, shape_cycle: None },
            spacing: FigureSpacingScale { xs_pt: None, sm_pt: None, md_pt: None, lg_pt: None, xl_pt: None },
        }
    }

    /// Returns `true` if any explicit role override is set on this style.
    #[must_use]
    pub const fn has_overrides(&self) -> bool {
        !self.type_roles.is_empty() || !self.stroke_roles.is_empty() || !self.marker_role.is_empty() || !self.spacing.is_empty()
    }

    /// Field path of the first non-finite override across all roles, if any.
    #[must_use]
    pub fn first_non_finite_float(&self) -> Option<&'static str> {
        self.type_roles
            .first_non_finite_float()
            .or_else(|| self.stroke_roles.first_non_finite_float())
            .or_else(|| self.marker_role.first_non_finite_float())
            .or_else(|| self.spacing.first_non_finite_float())
    }

    /// Validate all override fields are finite and strictly positive.
    pub fn validate(&self) -> Result<(), DocError> {
        self.type_roles.validate()?;
        self.stroke_roles.validate()?;
        self.marker_role.validate()?;
        self.spacing.validate()?;
        Ok(())
    }
}

fn validate_positive_opt(field: &'static str, value: Option<f64>) -> Result<(), DocError> {
    if let Some(v) = value
        && (!v.is_finite() || v <= 0.0)
    {
        return Err(DocError::InvalidGraphSpec { field, reason: "figure_style dimension must be finite and > 0" });
    }
    Ok(())
}

/// Concrete built-in default values for every [`FigureStyle`] role given a [`FigureStyleProfile`]
/// and [`GraphKind`] (`F2.1`, `F2.11`, `F6.1`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FigureStyleDefaults {
    /// Graph title font size in PostScript points.
    pub title_pt: f64,
    /// Axis title font size in PostScript points.
    pub axis_title_pt: f64,
    /// Axis tick and category label font size in PostScript points.
    pub tick_pt: f64,
    /// Legend entry font size in PostScript points.
    pub legend_pt: f64,
    /// Annotation font size in PostScript points.
    pub annotation_pt: f64,
    /// Dense text font size in PostScript points.
    pub dense_pt: f64,
    /// Layout panel badge font size in PostScript points.
    pub badge_pt: f64,
    /// Axis spine and tick stroke width in PostScript points.
    pub axis_pt: f64,
    /// Axis tick mark length in PostScript points.
    pub tick_length_pt: f64,
    /// Error bar stroke width in PostScript points.
    pub error_bar_pt: f64,
    /// Error bar cap width in PostScript points.
    pub error_cap_width_pt: f64,
    /// Data line stroke width in PostScript points.
    pub data_line_pt: f64,
    /// Fitted curve stroke width in PostScript points.
    pub fit_curve_pt: f64,
    /// Reference line stroke width in PostScript points.
    pub reference_pt: f64,
    /// Gridline stroke width in PostScript points.
    pub grid_pt: f64,
    /// Arrow and loading-vector stroke width in PostScript points.
    pub arrow_pt: f64,
    /// Plain leader line stroke width in PostScript points.
    pub leader_pt: f64,
    /// Default marker diameter in PostScript points.
    pub marker_diameter_pt: f64,
    /// Default marker outline width in PostScript points.
    pub marker_outline_pt: f64,
    /// Extra-small spacing step in PostScript points.
    pub spacing_xs_pt: f64,
    /// Small spacing step in PostScript points.
    pub spacing_sm_pt: f64,
    /// Medium spacing step in PostScript points.
    pub spacing_md_pt: f64,
    /// Large spacing step in PostScript points.
    pub spacing_lg_pt: f64,
    /// Extra-large spacing step in PostScript points.
    pub spacing_xl_pt: f64,
}

/// Canonical built-in `UnifiedV1` defaults shared across all graph families.
pub const UNIFIED_V1_DEFAULTS: FigureStyleDefaults = FigureStyleDefaults {
    title_pt: 12.0,
    axis_title_pt: 10.0,
    tick_pt: 8.5,
    legend_pt: 8.5,
    annotation_pt: 8.5,
    dense_pt: 7.5,
    badge_pt: 12.0,
    axis_pt: 1.0,
    tick_length_pt: 4.0,
    error_bar_pt: 1.0,
    error_cap_width_pt: 4.0,
    data_line_pt: 1.0,
    fit_curve_pt: 1.5,
    reference_pt: 0.75,
    grid_pt: 0.5,
    arrow_pt: 1.0,
    leader_pt: 0.5,
    marker_diameter_pt: 5.0,
    marker_outline_pt: 1.0,
    spacing_xs_pt: 2.0,
    spacing_sm_pt: 4.0,
    spacing_md_pt: 6.0,
    spacing_lg_pt: 8.0,
    spacing_xl_pt: 12.0,
};

const LEGACY_V1_BASE_DEFAULTS: FigureStyleDefaults = FigureStyleDefaults { badge_pt: 11.5, arrow_pt: 1.25, leader_pt: 0.65, ..UNIFIED_V1_DEFAULTS };

/// Resolve the built-in effective default values for `(profile, kind)` (`F2.11`, `F6.1`).
///
/// Mirrors `curvebook_chart::UNIFIED_V1_STYLE` and `curvebook_chart::legacy_figure_style_for_family`
/// so cross-profile and cross-family style copying compares identical effective defaults.
#[must_use]
pub const fn figure_style_defaults(profile: FigureStyleProfile, kind: GraphKind) -> FigureStyleDefaults {
    match profile {
        FigureStyleProfile::UnifiedV1 => UNIFIED_V1_DEFAULTS,
        FigureStyleProfile::LegacyV1 => match kind {
            GraphKind::Xy => FigureStyleDefaults { data_line_pt: 1.5, ..LEGACY_V1_BASE_DEFAULTS },
            GraphKind::PartsOfWhole => FigureStyleDefaults { tick_pt: 8.0, axis_pt: 0.9, data_line_pt: 0.9, ..LEGACY_V1_BASE_DEFAULTS },
            GraphKind::Survival => FigureStyleDefaults { data_line_pt: 1.8, ..LEGACY_V1_BASE_DEFAULTS },
            GraphKind::Histogram => FigureStyleDefaults { data_line_pt: 0.9, fit_curve_pt: 1.8, ..LEGACY_V1_BASE_DEFAULTS },
            GraphKind::Diagnostic(DiagnosticPlotKind::PcaBiplot) => FigureStyleDefaults { arrow_pt: 1.35, legend_pt: 7.5, ..LEGACY_V1_BASE_DEFAULTS },
            GraphKind::Column
            | GraphKind::Grouped
            | GraphKind::Contingency
            | GraphKind::MultipleVariables
            | GraphKind::Diagnostic(
                DiagnosticPlotKind::Dendrogram
                | DiagnosticPlotKind::GapStatisticPlot
                | DiagnosticPlotKind::RocCurve
                | DiagnosticPlotKind::ForestPlot
                | DiagnosticPlotKind::Heatmap
                | DiagnosticPlotKind::ParameterCorrelationHeatmap
                | DiagnosticPlotKind::Volcano
                | DiagnosticPlotKind::BlandAltman
                | DiagnosticPlotKind::ResidualPlot
                | DiagnosticPlotKind::NormalQqPlot
                | DiagnosticPlotKind::HomoscedasticityPlot
                | DiagnosticPlotKind::ActualVsPredictedPlot
                | DiagnosticPlotKind::ResidualVsRowPlot
                | DiagnosticPlotKind::LognormalQqPlot
                | DiagnosticPlotKind::EstimationPlot,
            ) => LEGACY_V1_BASE_DEFAULTS,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn figure_stroke_roles_validate_and_first_non_finite_float() {
        let valid = FigureStrokeRoles { axis_pt: Some(1.0), grid_pt: Some(0.5), leader_pt: Some(0.75), ..FigureStrokeRoles::default() };
        assert!(FigureStrokeRoles::default().validate().is_ok());
        assert!(valid.validate().is_ok());
        assert_eq!(valid.first_non_finite_float(), None);

        let zero_axis = FigureStrokeRoles { axis_pt: Some(0.0), ..FigureStrokeRoles::default() };
        assert!(matches!(zero_axis.validate(), Err(DocError::InvalidGraphSpec { field: "figure_style.stroke_roles.axis_pt", .. })));

        let neg_leader = FigureStrokeRoles { leader_pt: Some(-0.25), ..FigureStrokeRoles::default() };
        assert!(matches!(neg_leader.validate(), Err(DocError::InvalidGraphSpec { field: "figure_style.stroke_roles.leader_pt", .. })));

        let nan_axis = FigureStrokeRoles { axis_pt: Some(f64::NAN), ..FigureStrokeRoles::default() };
        assert_eq!(nan_axis.first_non_finite_float(), Some("figure_style.stroke_roles.axis_pt"));
        assert!(matches!(nan_axis.validate(), Err(DocError::InvalidGraphSpec { field: "figure_style.stroke_roles.axis_pt", .. })));

        let inf_grid = FigureStrokeRoles { grid_pt: Some(f64::INFINITY), ..FigureStrokeRoles::default() };
        assert_eq!(inf_grid.first_non_finite_float(), Some("figure_style.stroke_roles.grid_pt"));
        assert!(matches!(inf_grid.validate(), Err(DocError::InvalidGraphSpec { field: "figure_style.stroke_roles.grid_pt", .. })));
    }

    #[test]
    fn figure_marker_role_validate_rejects_non_positive_and_non_finite() {
        assert!(FigureMarkerRole::default().validate().is_ok());
        assert!(
            FigureMarkerRole { diameter_pt: Some(5.0), outline_pt: Some(1.0), shape_cycle: Some(vec![MarkerShape::Diamond, MarkerShape::Square]) }
                .validate()
                .is_ok()
        );

        let zero_diameter = FigureMarkerRole { diameter_pt: Some(0.0), outline_pt: Some(1.0), shape_cycle: None };
        assert!(matches!(zero_diameter.validate(), Err(DocError::InvalidGraphSpec { field: "figure_style.marker_role.diameter_pt", .. })));

        let neg_outline = FigureMarkerRole { diameter_pt: Some(4.0), outline_pt: Some(-0.5), shape_cycle: None };
        assert!(matches!(neg_outline.validate(), Err(DocError::InvalidGraphSpec { field: "figure_style.marker_role.outline_pt", .. })));

        let nan_outline = FigureMarkerRole { diameter_pt: Some(4.0), outline_pt: Some(f64::NAN), shape_cycle: None };
        assert!(matches!(nan_outline.validate(), Err(DocError::InvalidGraphSpec { field: "figure_style.marker_role.outline_pt", .. })));

        let empty_cycle = FigureMarkerRole { diameter_pt: None, outline_pt: None, shape_cycle: Some(Vec::new()) };
        assert!(matches!(empty_cycle.validate(), Err(DocError::InvalidGraphSpec { field: "figure_style.marker_role.shape_cycle", .. })));

        let huge_cycle = FigureMarkerRole { diameter_pt: None, outline_pt: None, shape_cycle: Some(vec![MarkerShape::Circle; 17]) };
        assert!(matches!(huge_cycle.validate(), Err(DocError::InvalidGraphSpec { field: "figure_style.marker_role.shape_cycle", .. })));
    }
}
