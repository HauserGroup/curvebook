//! Navigator [`GraphSheet`] wrapper and validated deserialization.

use curvebook_palette::Rgba8;

use super::spec::GraphSpec;
use crate::error::{DocError, validate_title};
use crate::ids::{FloatingNote, SheetId};
use crate::links::DataSheet;

/// Navigator sheet wrapping a [`GraphSpec`] and tracking first-visit gallery initialization.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct GraphSheet {
    /// Project-unique sheet identifier.
    pub id: SheetId,
    /// Display title shown in the `Graphs` navigator folder.
    pub title: String,
    /// Starts `false` when auto-provisioned alongside a new `DataSheet` so the first visit presents
    /// the visual family schematic chooser (`docs/implementation/graphing-and-layouts.md` §2).
    pub initialized: bool,
    /// Declarative resolution-independent figure specification.
    pub spec: GraphSpec,
    /// Sticky-note callouts attached to this graph sheet.
    pub floating_notes: Vec<FloatingNote>,
    /// Optional navigator color swatch; `None` uses no color badge.
    pub color_tag: Option<Rgba8>,
    /// Optional external import/merge origin metadata; `None` for natively authored sheets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<crate::ids::SheetOrigin>,
}

impl GraphSheet {
    /// Return the first non-finite float field path in this graph sheet, if any.
    #[must_use]
    pub fn first_non_finite_float(&self) -> Option<&'static str> {
        if let Some(field) = self.spec.first_non_finite_float() {
            return Some(field);
        }
        if self.floating_notes.iter().any(|note| !note.bounds_pt.is_finite()) {
            return Some("floating_notes.bounds_pt");
        }
        None
    }

    /// Validate sheet identity, title, graph specification, origin metadata, and floating notes.
    pub fn validate(&self) -> Result<(), DocError> {
        self.id.validate_non_empty_bounded()?;
        validate_title(&self.title)?;
        self.spec.validate()?;
        crate::ids::validate_floating_notes(&self.floating_notes)?;
        if let Some(origin) = &self.origin {
            origin.validate()?;
        }
        Ok(())
    }

    /// Validate or normalize graph sheet metadata and floating notes under `mode`, then run [`Self::validate`].
    pub fn validate_with_mode(&mut self, mode: crate::error::ValidationMode, warnings: &mut Vec<String>) -> Result<(), DocError> {
        if mode == crate::error::ValidationMode::Normalize {
            crate::error::validate_title_with_mode(&mut self.title, "graph sheet title", mode, warnings)?;
            crate::ids::validate_floating_notes_with_mode(&mut self.floating_notes, true, mode, warnings)?;
            if let Some(origin) = &mut self.origin {
                origin.validate_with_mode(mode, warnings)?;
            }
            self.spec.normalize_legacy_geometry(warnings);
        }
        self.validate()
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct RawGraphSheet {
    id: SheetId,
    title: String,
    initialized: bool,
    spec: super::spec::RawGraphSpec,
    floating_notes: Vec<FloatingNote>,
    color_tag: Option<Rgba8>,
    #[serde(default)]
    origin: Option<crate::ids::SheetOrigin>,
}

impl GraphSheet {
    pub(crate) fn from_raw(raw: RawGraphSheet) -> Self {
        Self {
            id: raw.id,
            title: raw.title,
            initialized: raw.initialized,
            spec: GraphSpec::from_raw(raw.spec),
            floating_notes: raw.floating_notes,
            color_tag: raw.color_tag,
            origin: raw.origin,
        }
    }
}

impl_validated_sheet_deserialize!(GraphSheet, RawGraphSheet);

impl GraphSheet {
    /// Provision an uninitialized (`initialized = false`) `GraphSheet` populated with [`GraphSpec::default_for_data_sheet`].
    pub fn new_uninitialized_for_data(id: impl Into<SheetId>, data_sheet: &DataSheet) -> Result<Self, DocError> {
        let id = id.into();
        id.validate_non_empty_bounded()?;
        Ok(Self {
            id,
            title: data_sheet.title.clone(),
            initialized: false,
            spec: GraphSpec::default_for_data_sheet(data_sheet),
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        })
    }

    /// Return the optional navigator color tag assigned to this graph sheet.
    #[must_use]
    pub const fn color_tag(&self) -> Option<Rgba8> {
        self.color_tag
    }

    /// Assign or clear the navigator color tag for this graph sheet.
    pub fn set_color_tag(&mut self, color: Option<Rgba8>) {
        self.color_tag = color;
    }
}

#[cfg(test)]
mod tests {
    use curvebook_palette::ColorRamp;

    use crate::{
        ColorChannelMapping, ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, MultivariateGraphEncoding, MultivariatePlotMode,
        SizeChannelMapping, TableArchetype, ValidationMode,
    };

    #[test]
    fn normalize_mode_repairs_legacy_v02_axis_and_color_clamp_with_warnings_while_strict_rejects() {
        let ds = DataSheet::new("d1", "Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
        let base = GraphSheet::new_uninitialized_for_data("g1", &ds).unwrap();

        // 1. Zero major_tick_interval
        let mut g_tick = base.clone();
        g_tick.spec.y_axis.segments[0].major_tick_interval = Some(0.0);
        assert!(g_tick.validate().is_err());
        let mut warnings = Vec::new();
        g_tick.validate_with_mode(ValidationMode::Normalize, &mut warnings).unwrap();
        assert_eq!(g_tick.spec.y_axis.segments[0].major_tick_interval, None);
        assert!(warnings.iter().any(|w| w.contains("major_tick_interval")), "expected warning: {warnings:?}");

        // 2. Negative gap_width_pt
        let mut g_gap = base.clone();
        g_gap.spec.x_axis.gap_width_pt = -3.5;
        assert!(g_gap.validate().is_err());
        let mut warnings = Vec::new();
        g_gap.validate_with_mode(ValidationMode::Normalize, &mut warnings).unwrap();
        assert_eq!(g_gap.spec.x_axis.gap_width_pt, 8.0);
        assert!(warnings.iter().any(|w| w.contains("gap_width_pt")), "expected warning: {warnings:?}");

        // 3. Reversed multivariate color domain_clamp
        let mut g_clamp = base;
        g_clamp.spec.multivariate = Some(MultivariateGraphEncoding {
            plot_mode: MultivariatePlotMode::BubbleScatter,
            x_column: 0,
            y_column: 0,
            color: ColorChannelMapping::Continuous {
                column: 0,
                ramp: ColorRamp::default(),
                domain_clamp: Some((10.0, 2.0)),
                scale: Default::default(),
                color_bins: None,
                lowclip: None,
                highclip: None,
                nan_color: None,
                center: None,
            },
            size: SizeChannelMapping::Constant { radius_pt: 3.0 },
            label_column: None,
            x_level_order_override: None,
            show_convex_hulls: false,
            show_confidence_ellipses: false,
        });
        assert!(g_clamp.validate().is_err());
        let mut warnings = Vec::new();
        g_clamp.validate_with_mode(ValidationMode::Normalize, &mut warnings).unwrap();
        let Some(mv) = &g_clamp.spec.multivariate else { panic!("expected multivariate") };
        let ColorChannelMapping::Continuous { domain_clamp, .. } = &mv.color else { panic!("expected continuous color") };
        assert_eq!(*domain_clamp, Some((2.0, 10.0)));
        assert!(warnings.iter().any(|w| w.contains("domain_clamp")), "expected warning: {warnings:?}");
    }
}
