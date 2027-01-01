//! Reusable study-role and quantity declarations attached optionally to [`DataSheet`](crate::DataSheet) (`R38.7`).
//!
//! Bindings reference stable column indices, optional level indices/labels, or hook-safe [`SheetId`]s
//! rather than bare display titles. Edits copy compatible defaults into **new** analyses only and
//! never retroactively mutate an existing `ResultSheet::analysis`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{DocError, ValidationMode, validate_title, validate_title_with_mode};
use crate::ids::SheetId;
use crate::schema::{SchemaNode, enum_schema, integer_schema, nullable_schema, object_schema, one_of_schema, ref_schema, string_schema};

/// Stable reference to a column, categorical level, or external sheet source inside a [`StudyDeclaration`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StudySourceRef {
    /// Zero-based column index inside the owning [`DataSheet`](crate::DataSheet).
    Column {
        /// Zero-based column index on the owning sheet.
        col: usize,
    },
    /// Level within a column; supports unnamed groups without inventing dummy labels via `level_index`.
    Level {
        /// Zero-based column index containing the level.
        col: usize,
        /// Optional zero-based level position (preserves unnamed groups without dummy labels).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        level_index: Option<usize>,
        /// Optional categorical level label updated across recoding/renames.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
    },
    /// Linked/external sheet source identified by hook-safe [`SheetId`].
    Sheet {
        /// Hook-safe identifier of the referenced sheet.
        sheet_id: SheetId,
        /// Optional zero-based column index on the referenced sheet.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        col: Option<usize>,
    },
    /// Missing or deleted target retained explicitly so conflicts are surfaced instead of silently rebinding.
    Broken {
        /// Previous zero-based column index before removal, if known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        previous_col: Option<usize>,
        /// Optional explanation of why the binding broke.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

impl StudySourceRef {
    /// Validate bounded lengths and sheet-ID hygiene on this binding.
    pub fn validate(&self) -> Result<(), DocError> {
        match self {
            Self::Column { .. } => Ok(()),
            Self::Level { label, .. } => {
                if let Some(lbl) = label {
                    validate_title(lbl)?;
                }
                Ok(())
            }
            Self::Sheet { sheet_id, .. } => sheet_id.validate_non_empty_bounded(),
            Self::Broken { reason, .. } => {
                if let Some(r) = reason {
                    validate_title(r)?;
                }
                Ok(())
            }
        }
    }

    fn validate_with_mode(&mut self, mode: ValidationMode, warnings: &mut Vec<String>) -> Result<(), DocError> {
        match self {
            Self::Level { label: Some(lbl), .. } => {
                validate_title_with_mode(lbl, "study level label", mode, warnings)?;
            }
            Self::Broken { reason: Some(r), .. } => {
                validate_title_with_mode(r, "study broken-link reason", mode, warnings)?;
            }
            _ => {}
        }
        self.validate()
    }

    fn map_column(&mut self, map_col: &mut impl FnMut(usize) -> Option<usize>) {
        match self {
            Self::Column { col } => match map_col(*col) {
                Some(next) => *col = next,
                None => *self = Self::Broken { previous_col: Some(*col), reason: Some(String::from("bound column removed")) },
            },
            Self::Level { col, .. } => match map_col(*col) {
                Some(next) => *col = next,
                None => *self = Self::Broken { previous_col: Some(*col), reason: Some(String::from("bound column removed")) },
            },
            Self::Sheet { .. } | Self::Broken { .. } => {}
        }
    }

    fn rename_level(&mut self, target_col: usize, renames: &[(String, String)]) {
        if let Self::Level { col, label: Some(lbl), .. } = self
            && *col == target_col
            && let Some((_, next)) = renames.iter().find(|(old, _)| old == lbl)
        {
            *lbl = next.clone();
        }
    }

    fn remap_sheet_id(&mut self, remap: &BTreeMap<SheetId, SheetId>) {
        if let Self::Sheet { sheet_id, .. } = self
            && let Some(next) = remap.get(sheet_id)
        {
            *sheet_id = next.clone();
        }
    }

    fn poison_deleted_sheet_ids(&mut self, deleted: &[SheetId]) {
        if let Self::Sheet { sheet_id, col } = self
            && deleted.contains(sheet_id)
        {
            let prev = *col;
            let deleted_id = sheet_id.as_str().to_owned();
            *self = Self::Broken {
                previous_col: prev,
                reason: Some(format!("referenced sheet `{deleted_id}` was deleted")),
            };
        }
    }

    fn conflict_message(&self, col_count: usize) -> Option<String> {
        match self {
            Self::Column { col } | Self::Level { col, .. } if *col >= col_count => {
                Some(format!("column index {col} is out of range for table with {col_count} column(s)"))
            }
            Self::Broken { previous_col, reason } => {
                let detail = reason.as_deref().unwrap_or("bound source missing");
                match previous_col {
                    Some(prev) => Some(format!("{detail} (previously column {prev})")),
                    None => Some(detail.to_owned()),
                }
            }
            _ => None,
        }
    }

    /// Return the local column index iff this binding points directly to a column on the owning sheet.
    #[must_use]
    pub const fn local_column(&self) -> Option<usize> {
        match self {
            Self::Column { col } | Self::Level { col, .. } => Some(*col),
            Self::Sheet { .. } | Self::Broken { .. } => None,
        }
    }
}

/// Declared normalization basis for a [`DataSheet`](crate::DataSheet)'s primary quantity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StudyNormalizationBasis {
    /// Raw unnormalized quantity scale.
    None,
    /// Relative to a control/reference source (e.g. vehicle or baseline group).
    Reference {
        /// Reference source used as the baseline.
        source: StudySourceRef,
    },
    /// Relative to a total/denominator source (e.g. loading control or protein content).
    Denominator {
        /// Denominator source used to divide measurements.
        source: StudySourceRef,
    },
    /// Explicitly described custom normalization basis.
    Custom {
        /// Analyst-authored description of the normalization basis.
        description: String,
    },
}

impl StudyNormalizationBasis {
    /// Validate bounds on any referenced source or description.
    pub fn validate(&self) -> Result<(), DocError> {
        match self {
            Self::None => Ok(()),
            Self::Reference { source } | Self::Denominator { source } => source.validate(),
            Self::Custom { description } => validate_title(description),
        }
    }

    fn validate_with_mode(&mut self, mode: ValidationMode, warnings: &mut Vec<String>) -> Result<(), DocError> {
        match self {
            Self::None => Ok(()),
            Self::Reference { source } | Self::Denominator { source } => source.validate_with_mode(mode, warnings),
            Self::Custom { description } => validate_title_with_mode(description, "study normalization description", mode, warnings),
        }
    }
}

/// Role slot inside [`StudyDeclaration`] reported in [`StudyConflict`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StudyRoleSlot {
    /// Treatment or condition allocation slot.
    Allocation,
    /// Blocking or stratification slot (e.g. day block or batch).
    Block,
    /// Parent hierarchy slot for nested designs.
    Parent,
    /// Independent replication unit slot.
    IndependentUnit,
    /// Reference/control group or level slot.
    ReferenceGroup,
    /// Normalization basis source slot.
    NormalizationBasis,
}

/// Structured conflict detected when checking a [`StudyDeclaration`] against its owning table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StudyConflict {
    /// Role slot carrying the broken or out-of-range binding.
    pub slot: StudyRoleSlot,
    /// Human-readable description of the conflict.
    pub message: String,
}

/// Optional reusable study-role and quantity declaration on [`DataSheet`](crate::DataSheet) (`R38.7`).
///
/// Absent (`None`) for ordinary tables with zero overhead.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StudyDeclaration {
    /// Allocation / treatment-group source.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allocation: Option<StudySourceRef>,
    /// Blocking / stratification source (e.g. day blocks, batch, or plate).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<StudySourceRef>,
    /// Parent hierarchy source for nested designs (e.g. nested culture, donor, or litter).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<StudySourceRef>,
    /// Independent replication unit source (never assumed implicitly).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub independent_unit: Option<StudySourceRef>,
    /// Optional measured quantity label (never invented when omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quantity_label: Option<String>,
    /// Optional measured quantity units (never invented when omitted).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<String>,
    /// Optional reference/control group or level binding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_group: Option<StudySourceRef>,
    /// Optional normalization basis (distinct from display-only axis scaling).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalization_basis: Option<StudyNormalizationBasis>,
}

impl StudyDeclaration {
    /// True when every field is unset (`None`).
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.allocation.is_none()
            && self.block.is_none()
            && self.parent.is_none()
            && self.independent_unit.is_none()
            && self.quantity_label.is_none()
            && self.units.is_none()
            && self.reference_group.is_none()
            && self.normalization_basis.is_none()
    }

    /// True when the study explicitly declares a non-percent ratio/fold-change normalization basis
    /// ([`StudyNormalizationBasis::Reference`] without percent units/label).
    /// [`StudyNormalizationBasis::Denominator`] (e.g. amount per mg protein), percent-of-control,
    /// free-text [`StudyNormalizationBasis::Custom`], and bare quantity labels never anchor at 1.
    #[must_use]
    pub fn is_declared_ratio(&self) -> bool {
        let is_percent = |s: &str| {
            let lower = s.to_ascii_lowercase();
            lower.contains('%') || lower.contains("percent") || lower.split(|c: char| !c.is_ascii_alphanumeric()).any(|tok| tok == "pct")
        };
        if !matches!(self.normalization_basis, Some(StudyNormalizationBasis::Reference { .. })) {
            return false;
        }
        let units_pct = self.units.as_deref().is_some_and(is_percent);
        let label_pct = self.quantity_label.as_deref().is_some_and(is_percent);
        !units_pct && !label_pct
    }

    /// Validate string bounds and sheet identifiers across all declared bindings.
    pub fn validate(&self) -> Result<(), DocError> {
        for r in [self.allocation.as_ref(), self.block.as_ref(), self.parent.as_ref(), self.independent_unit.as_ref(), self.reference_group.as_ref()]
            .into_iter()
            .flatten()
        {
            r.validate()?;
        }
        if let Some(q) = &self.quantity_label {
            validate_title(q)?;
        }
        if let Some(u) = &self.units {
            validate_title(u)?;
        }
        if let Some(norm) = &self.normalization_basis {
            norm.validate()?;
        }
        Ok(())
    }

    /// Normalize recoverable text bounds under `ValidationMode::Normalize`, then run [`Self::validate`].
    pub fn validate_with_mode(&mut self, mode: ValidationMode, warnings: &mut Vec<String>) -> Result<(), DocError> {
        if mode == ValidationMode::Normalize {
            for r in
                [self.allocation.as_mut(), self.block.as_mut(), self.parent.as_mut(), self.independent_unit.as_mut(), self.reference_group.as_mut()]
                    .into_iter()
                    .flatten()
            {
                r.validate_with_mode(mode, warnings)?;
            }
            if let Some(q) = &mut self.quantity_label {
                validate_title_with_mode(q, "study quantity label", mode, warnings)?;
            }
            if let Some(u) = &mut self.units {
                validate_title_with_mode(u, "study units", mode, warnings)?;
            }
            if let Some(norm) = &mut self.normalization_basis {
                norm.validate_with_mode(mode, warnings)?;
            }
        }
        self.validate()
    }

    /// Return structured conflicts for broken or out-of-range column bindings on a table with `col_count` columns.
    #[must_use]
    pub fn conflicts(&self, col_count: usize) -> Vec<StudyConflict> {
        let mut out = Vec::new();
        for (slot, binding) in [
            (StudyRoleSlot::Allocation, self.allocation.as_ref()),
            (StudyRoleSlot::Block, self.block.as_ref()),
            (StudyRoleSlot::Parent, self.parent.as_ref()),
            (StudyRoleSlot::IndependentUnit, self.independent_unit.as_ref()),
            (StudyRoleSlot::ReferenceGroup, self.reference_group.as_ref()),
        ] {
            if let Some(src) = binding
                && let Some(message) = src.conflict_message(col_count)
            {
                out.push(StudyConflict { slot, message });
            }
        }
        if let Some(StudyNormalizationBasis::Reference { source } | StudyNormalizationBasis::Denominator { source }) = &self.normalization_basis
            && let Some(message) = source.conflict_message(col_count)
        {
            out.push(StudyConflict { slot: StudyRoleSlot::NormalizationBasis, message });
        }
        out
    }

    /// Remap local column indices across insert, delete, or reorder; deleted targets become [`StudySourceRef::Broken`].
    pub fn map_columns(&mut self, mut map_col: impl FnMut(usize) -> Option<usize>) {
        for r in [self.allocation.as_mut(), self.block.as_mut(), self.parent.as_mut(), self.independent_unit.as_mut(), self.reference_group.as_mut()]
            .into_iter()
            .flatten()
        {
            r.map_column(&mut map_col);
        }
        if let Some(StudyNormalizationBasis::Reference { source } | StudyNormalizationBasis::Denominator { source }) = &mut self.normalization_basis {
            source.map_column(&mut map_col);
        }
    }

    /// Update stored categorical level labels after level recoding/renaming on `col`.
    pub fn rename_levels(&mut self, col: usize, renames: &[(String, String)]) {
        if renames.is_empty() {
            return;
        }
        for r in [self.allocation.as_mut(), self.block.as_mut(), self.parent.as_mut(), self.independent_unit.as_mut(), self.reference_group.as_mut()]
            .into_iter()
            .flatten()
        {
            r.rename_level(col, renames);
        }
        if let Some(StudyNormalizationBasis::Reference { source } | StudyNormalizationBasis::Denominator { source }) = &mut self.normalization_basis {
            source.rename_level(col, renames);
        }
    }

    /// Remap external [`SheetId`] references inside [`StudySourceRef::Sheet`].
    pub fn remap_sheet_ids(&mut self, remap: &BTreeMap<SheetId, SheetId>) {
        if remap.is_empty() {
            return;
        }
        for r in [self.allocation.as_mut(), self.block.as_mut(), self.parent.as_mut(), self.independent_unit.as_mut(), self.reference_group.as_mut()]
            .into_iter()
            .flatten()
        {
            r.remap_sheet_id(remap);
        }
        if let Some(StudyNormalizationBasis::Reference { source } | StudyNormalizationBasis::Denominator { source }) = &mut self.normalization_basis {
            source.remap_sheet_id(remap);
        }
    }

    /// Poison external [`StudySourceRef::Sheet`] bindings pointing to any sheet in `deleted`.
    pub fn poison_deleted_sheet_ids(&mut self, deleted: &[SheetId]) {
        if deleted.is_empty() {
            return;
        }
        for r in [self.allocation.as_mut(), self.block.as_mut(), self.parent.as_mut(), self.independent_unit.as_mut(), self.reference_group.as_mut()]
            .into_iter()
            .flatten()
        {
            r.poison_deleted_sheet_ids(deleted);
        }
        if let Some(StudyNormalizationBasis::Reference { source } | StudyNormalizationBasis::Denominator { source }) = &mut self.normalization_basis {
            source.poison_deleted_sheet_ids(deleted);
        }
    }
}

fn study_source_ref_schema() -> SchemaNode {
    one_of_schema(vec![
        object_schema(vec![("kind", enum_schema(&["column"])), ("col", integer_schema().with_minimum_i64(0))], &["kind", "col"], false),
        object_schema(
            vec![
                ("kind", enum_schema(&["level"])),
                ("col", integer_schema().with_minimum_i64(0)),
                ("level_index", nullable_schema(integer_schema().with_minimum_i64(0))),
                ("label", nullable_schema(string_schema())),
            ],
            &["kind", "col"],
            false,
        ),
        object_schema(
            vec![
                ("kind", enum_schema(&["sheet"])),
                ("sheet_id", ref_schema("SheetId")),
                ("col", nullable_schema(integer_schema().with_minimum_i64(0))),
            ],
            &["kind", "sheet_id"],
            false,
        ),
        object_schema(
            vec![
                ("kind", enum_schema(&["broken"])),
                ("previous_col", nullable_schema(integer_schema().with_minimum_i64(0))),
                ("reason", nullable_schema(string_schema())),
            ],
            &["kind"],
            false,
        ),
    ])
    .with_title("StudySourceRef")
}

fn study_normalization_basis_schema() -> SchemaNode {
    one_of_schema(vec![
        object_schema(vec![("kind", enum_schema(&["none"]))], &["kind"], false),
        object_schema(vec![("kind", enum_schema(&["reference"])), ("source", study_source_ref_schema())], &["kind", "source"], false),
        object_schema(vec![("kind", enum_schema(&["denominator"])), ("source", study_source_ref_schema())], &["kind", "source"], false),
        object_schema(vec![("kind", enum_schema(&["custom"])), ("description", string_schema())], &["kind", "description"], false),
    ])
    .with_title("StudyNormalizationBasis")
}

/// Draft 2020-12 JSON Schema for [`StudyDeclaration`].
pub fn study_declaration_schema() -> SchemaNode {
    object_schema(
        vec![
            ("allocation", nullable_schema(study_source_ref_schema())),
            ("block", nullable_schema(study_source_ref_schema())),
            ("parent", nullable_schema(study_source_ref_schema())),
            ("independent_unit", nullable_schema(study_source_ref_schema())),
            ("quantity_label", nullable_schema(string_schema())),
            ("units", nullable_schema(string_schema())),
            ("reference_group", nullable_schema(study_source_ref_schema())),
            ("normalization_basis", nullable_schema(study_normalization_basis_schema())),
        ],
        &[],
        false,
    )
    .with_title("StudyDeclaration")
}
