//! Format-neutral data-only export preflight types and shared drop collectors (`CB-811`).
//!
//! Shared between `.pzfx` and `.prism` exporters and GUI confirmation modals so preview counts,
//! dropped-item categories, and numeric-looking-text detection stay consistent across formats.

use curvebook_doc::{Cell, CellValue, DataSetColumn, ProjectDocument, TableArchetype};

/// Category of non-tabular content or metadata dropped or flattened during a data-only export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize)]
pub enum ExportDroppedKind {
    /// Analysis and result sheets (`ProjectDocument::result_sheets`).
    AnalysesAndResults,
    /// Graph sheets (`ProjectDocument::graph_sheets`).
    Graphs,
    /// Multi-panel layout sheets (`ProjectDocument::layout_sheets`).
    Layouts,
    /// Live linked regions inside data sheets (`DataSheet::linked_regions`).
    LiveLinks,
    /// Embedded raster image assets (`ProjectDocument::image_assets`).
    Images,
    /// Named project milestone checkpoints (`ProjectDocument::checkpoints`).
    Checkpoints,
    /// Calculated-variable formulas written as their current evaluated values.
    FormulasWrittenAsValues,
    /// Table or sheet features with no exact target-format equivalent (materialized or omitted).
    UnrepresentableTableFeatures,
}

impl ExportDroppedKind {
    /// Neutral human-readable label for dialogs and reports.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::AnalysesAndResults => "Analyses and results",
            Self::Graphs => "Graphs",
            Self::Layouts => "Layouts",
            Self::LiveLinks => "Live linked regions",
            Self::Images => "Embedded images",
            Self::Checkpoints => "Project checkpoints",
            Self::FormulasWrittenAsValues => "Formulas (written as current values)",
            Self::UnrepresentableTableFeatures => "Unrepresentable table features",
        }
    }
}

/// Summary of items dropped or flattened under one [`ExportDroppedKind`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExportDroppedGroup {
    pub kind: ExportDroppedKind,
    pub count: usize,
    pub items: Vec<String>,
    pub summary: String,
}

/// Format-neutral preflight report shared between GUI confirmation prompts and data-only exporters.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExportPreflight {
    pub dropped: Vec<ExportDroppedGroup>,
    pub data_sheet_count: usize,
    pub info_sheet_count: usize,
}

impl ExportPreflight {
    /// `true` when at least one non-tabular item or table feature will be dropped or flattened.
    #[must_use]
    pub fn has_dropped_items(&self) -> bool {
        !self.dropped.is_empty()
    }

    /// Total count of dropped or flattened items summed across all groups.
    #[must_use]
    pub fn total_dropped_count(&self) -> usize {
        self.dropped.iter().map(|g| g.count).fold(0_usize, usize::saturating_add)
    }

    /// Look up the dropped-item group for `kind`, if present.
    #[must_use]
    pub fn group(&self, kind: ExportDroppedKind) -> Option<&ExportDroppedGroup> {
        self.dropped.iter().find(|g| g.kind == kind)
    }
}

/// Format-specific summary clauses used by [`build_data_only_export_preflight`].
pub(crate) struct ExportPreflightMessages {
    pub(crate) analyses_detail: &'static str,
    pub(crate) graphs_detail: &'static str,
    pub(crate) layouts_detail: &'static str,
    pub(crate) unrepresentable_detail: &'static str,
}

/// Assemble the canonical 8-group [`ExportPreflight`] for a data-only project export.
pub(crate) fn build_data_only_export_preflight(
    doc: &ProjectDocument,
    messages: &ExportPreflightMessages,
    formula_count: usize,
    formula_items: Vec<String>,
    unrep_items: Vec<String>,
) -> ExportPreflight {
    let mut dropped = Vec::new();

    if !doc.result_sheets.is_empty() {
        let items: Vec<String> = doc.result_sheets.iter().map(|s| s.title().to_owned()).collect();
        let count = items.len();
        dropped.push(ExportDroppedGroup {
            kind: ExportDroppedKind::AnalysesAndResults,
            count,
            items,
            summary: format!("dropped {count} analysis/result sheet(s) ({})", messages.analyses_detail),
        });
    }
    if !doc.graph_sheets.is_empty() {
        let items: Vec<String> = doc.graph_sheets.iter().map(|s| s.title.clone()).collect();
        let count = items.len();
        dropped.push(ExportDroppedGroup {
            kind: ExportDroppedKind::Graphs,
            count,
            items,
            summary: format!("dropped {count} graph sheet(s) ({})", messages.graphs_detail),
        });
    }
    if !doc.layout_sheets.is_empty() {
        let items: Vec<String> = doc.layout_sheets.iter().map(|s| s.title.clone()).collect();
        let count = items.len();
        dropped.push(ExportDroppedGroup {
            kind: ExportDroppedKind::Layouts,
            count,
            items,
            summary: format!("dropped {count} layout sheet(s) ({})", messages.layouts_detail),
        });
    }

    let mut link_count = 0_usize;
    let mut link_sheets = Vec::new();
    for ds in &doc.data_sheets {
        if !ds.linked_regions.is_empty() {
            link_count = link_count.saturating_add(ds.linked_regions.len());
            link_sheets.push(ds.title.clone());
        }
    }

    if link_count > 0 {
        dropped.push(ExportDroppedGroup {
            kind: ExportDroppedKind::LiveLinks,
            count: link_count,
            items: link_sheets,
            summary: format!("dropped {link_count} live linked region(s) (current cell values exported statically)"),
        });
    }
    if !doc.image_assets.is_empty() {
        let items: Vec<String> = doc.image_assets.iter().map(|a| a.asset_id.clone()).collect();
        let count = items.len();
        dropped.push(ExportDroppedGroup {
            kind: ExportDroppedKind::Images,
            count,
            items,
            summary: format!("dropped {count} embedded image asset(s)"),
        });
    }
    if !doc.checkpoints.is_empty() {
        let items: Vec<String> = doc.checkpoints.iter().map(|cp| cp.name.clone()).collect();
        let count = items.len();
        dropped.push(ExportDroppedGroup {
            kind: ExportDroppedKind::Checkpoints,
            count,
            items,
            summary: format!("dropped {count} project checkpoint(s)"),
        });
    }
    if formula_count > 0 {
        dropped.push(ExportDroppedGroup {
            kind: ExportDroppedKind::FormulasWrittenAsValues,
            count: formula_count,
            items: formula_items,
            summary: format!("exported {formula_count} calculated-variable formula column(s) as their current evaluated values"),
        });
    }
    if !unrep_items.is_empty() {
        let count = unrep_items.len();
        dropped.push(ExportDroppedGroup {
            kind: ExportDroppedKind::UnrepresentableTableFeatures,
            count,
            items: unrep_items,
            summary: format!("{count} table/sheet feature(s) {}", messages.unrepresentable_detail),
        });
    }

    ExportPreflight { dropped, data_sheet_count: doc.data_sheets.len(), info_sheet_count: doc.info_sheets.len() }
}

fn record_numeric_looking_text(cell: &Cell, count: &mut usize, samples: &mut Vec<String>, is_numeric_text: &impl Fn(&str) -> bool) {
    if let CellValue::Text(s) = &cell.value
        && is_numeric_text(s)
    {
        *count = count.saturating_add(1);
        if samples.len() < 3 && !samples.iter().any(|existing| existing == s) {
            samples.push(s.clone());
        }
    }
}

fn record_numeric_looking_text_cols(cols: &[DataSetColumn], count: &mut usize, samples: &mut Vec<String>, is_numeric_text: &impl Fn(&str) -> bool) {
    for col in cols {
        for row in &col.cells {
            for cell in row {
                record_numeric_looking_text(cell, count, samples, is_numeric_text);
            }
        }
    }
}

/// Count text cells matching `is_numeric_text` (and collect up to 3 unique samples) across a
/// [`TableArchetype`].
///
/// When `include_multiple_variables` is `false` (used by `.prism`, which preserves column types in
/// `MultipleVariables` tables), `TableArchetype::MultipleVariables` returns `(0, Vec::new())`.
pub(crate) fn collect_numeric_looking_text_cells(
    arch: &TableArchetype,
    include_multiple_variables: bool,
    is_numeric_text: impl Fn(&str) -> bool,
) -> (usize, Vec<String>) {
    let mut count = 0_usize;
    let mut samples: Vec<String> = Vec::new();
    match arch {
        TableArchetype::Xy(xy) => {
            for row in &xy.x_cells {
                for cell in row {
                    record_numeric_looking_text(cell, &mut count, &mut samples, &is_numeric_text);
                }
            }
            record_numeric_looking_text_cols(&xy.data_sets, &mut count, &mut samples, &is_numeric_text);
        }
        TableArchetype::Column(c) => record_numeric_looking_text_cols(&c.data_sets, &mut count, &mut samples, &is_numeric_text),
        TableArchetype::Grouped(g) => record_numeric_looking_text_cols(&g.data_sets, &mut count, &mut samples, &is_numeric_text),
        TableArchetype::Contingency(c) => record_numeric_looking_text_cols(&c.data_sets, &mut count, &mut samples, &is_numeric_text),
        TableArchetype::PartsOfWhole(p) => record_numeric_looking_text_cols(&p.data_sets, &mut count, &mut samples, &is_numeric_text),
        TableArchetype::Survival(s) => {
            for cell in &s.times {
                record_numeric_looking_text(cell, &mut count, &mut samples, &is_numeric_text);
            }
            record_numeric_looking_text_cols(&s.cohorts, &mut count, &mut samples, &is_numeric_text);
        }
        TableArchetype::MultipleVariables(mv) => {
            if include_multiple_variables {
                for var in &mv.variables {
                    for cell in &var.cells {
                        record_numeric_looking_text(cell, &mut count, &mut samples, &is_numeric_text);
                    }
                }
            }
        }
        TableArchetype::Nested(n) => {
            for g in &n.groups {
                for row in &g.cells {
                    for cell in row {
                        record_numeric_looking_text(cell, &mut count, &mut samples, &is_numeric_text);
                    }
                }
            }
        }
    }
    (count, samples)
}
