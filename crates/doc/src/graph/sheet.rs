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
        }
        self.validate()
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct RawGraphSheet {
    id: SheetId,
    title: String,
    initialized: bool,
    spec: GraphSpec,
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
            spec: raw.spec,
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
