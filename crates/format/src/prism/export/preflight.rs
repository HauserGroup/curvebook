//! Preflight audit and warning generation for data-only `.prism` export (`CB-518`).

use curvebook_doc::{Cell, CellValue, LevelOrderKind, ProjectDocument, TableArchetype, VariableSource, XColumnMode};

use crate::error::{ImportWarning, ImportWarningKind};
use crate::pzfx::{PzfxDroppedGroup, PzfxDroppedKind, PzfxExportPreflight};

use super::data::requires_numeric_elapsed_x;

fn has_numeric_looking_text_cells<'a>(cells: impl Iterator<Item = &'a Cell>) -> bool {
    cells
        .filter_map(|c| match &c.value {
            CellValue::Text(s) => Some(s.trim()),
            _ => None,
        })
        .any(|s| !s.is_empty() && s.parse::<f64>().is_ok_and(f64::is_finite))
}

fn non_mv_has_numeric_looking_text(archetype: &TableArchetype) -> bool {
    match archetype {
        TableArchetype::Xy(xy) => {
            has_numeric_looking_text_cells(xy.x_cells.iter().flat_map(|r| r.iter()))
                || has_numeric_looking_text_cells(xy.data_sets.iter().flat_map(|c| c.cells.iter().flat_map(|r| r.iter())))
        }
        TableArchetype::Column(t) => has_numeric_looking_text_cells(t.data_sets.iter().flat_map(|c| c.cells.iter().flat_map(|r| r.iter()))),
        TableArchetype::Grouped(t) => has_numeric_looking_text_cells(t.data_sets.iter().flat_map(|c| c.cells.iter().flat_map(|r| r.iter()))),
        TableArchetype::Contingency(t) => has_numeric_looking_text_cells(t.data_sets.iter().flat_map(|c| c.cells.iter().flat_map(|r| r.iter()))),
        TableArchetype::Survival(t) => {
            has_numeric_looking_text_cells(t.times.iter())
                || has_numeric_looking_text_cells(t.cohorts.iter().flat_map(|c| c.cells.iter().flat_map(|r| r.iter())))
        }
        TableArchetype::PartsOfWhole(t) => has_numeric_looking_text_cells(t.data_sets.iter().flat_map(|c| c.cells.iter().flat_map(|r| r.iter()))),
        TableArchetype::Nested(t) => has_numeric_looking_text_cells(t.groups.iter().flat_map(|g| g.cells.iter().flat_map(|r| r.iter()))),
        TableArchetype::MultipleVariables(_) => false,
    }
}

/// Pure preflight audit computing every item dropped or flattened when exporting `doc` to `.prism`.
///
/// Shared verbatim by GUI confirmation modals and [`super::export_prism_bytes`] so preview counts and
/// sheet names never diverge from the final [`super::ArchiveExportReport`].
#[must_use]
pub fn preflight_archive_export(doc: &ProjectDocument) -> PzfxExportPreflight {
    let mut dropped = Vec::new();

    if !doc.result_sheets.is_empty() {
        let items: Vec<String> = doc.result_sheets.iter().map(|s| s.title().to_owned()).collect();
        let count = items.len();
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::AnalysesAndResults,
            count,
            items,
            summary: format!(
                "dropped {count} analysis/result sheet(s) (`.prism` export stores data tables, info sheets, and data-sheet floating notes only)"
            ),
        });
    }
    if !doc.graph_sheets.is_empty() {
        let items: Vec<String> = doc.graph_sheets.iter().map(|s| s.title.clone()).collect();
        let count = items.len();
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::Graphs,
            count,
            items,
            summary: format!("dropped {count} graph sheet(s) (`.prism` export is data-only; graph visuals require binary blobs)"),
        });
    }
    if !doc.layout_sheets.is_empty() {
        let items: Vec<String> = doc.layout_sheets.iter().map(|s| s.title.clone()).collect();
        let count = items.len();
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::Layouts,
            count,
            items,
            summary: format!("dropped {count} layout sheet(s) (`.prism` export is data-only; layout geometry requires binary blobs)"),
        });
    }

    let mut link_count = 0_usize;
    let mut link_sheets = Vec::new();
    let mut formula_count = 0_usize;
    let mut formula_items = Vec::new();
    let mut unrep_items = Vec::new();

    for ds in &doc.data_sheets {
        if !ds.linked_regions.is_empty() {
            link_count = link_count.saturating_add(ds.linked_regions.len());
            link_sheets.push(ds.title.clone());
        }
        if let TableArchetype::MultipleVariables(mv) = &ds.archetype {
            for col in &mv.variables {
                if matches!(col.source, VariableSource::Calculated { .. }) {
                    formula_count = formula_count.saturating_add(1);
                    formula_items.push(format!("{}: {}", ds.title, col.title));
                }
                if col.level_order.order != LevelOrderKind::EntryOrder || col.level_order.reversed {
                    unrep_items.push(format!("{}: {} (custom categorical level_order)", ds.title, col.title));
                }
            }
        }
        if let TableArchetype::Survival(surv) = &ds.archetype
            && (surv.event_code != 1 || surv.censored_code != 0)
        {
            unrep_items.push(format!(
                "{} (custom survival codes event={}, censored={} are not preserved by `.prism`)",
                ds.title, surv.event_code, surv.censored_code
            ));
        }
        if non_mv_has_numeric_looking_text(&ds.archetype) {
            unrep_items.push(format!("{} (numeric-looking text cells may coerce to numbers on `.prism` re-import)", ds.title));
        }
        if let TableArchetype::Xy(xy) = &ds.archetype
            && let XColumnMode::DateOrElapsedTime { unit_label } = &xy.x_mode
            && requires_numeric_elapsed_x(xy, unit_label)
        {
            unrep_items.push(format!("{} (elapsed X values exported as numbers to preserve precision)", ds.title));
        }
        if !ds.exclusion_notes.is_empty() {
            unrep_items.push(format!("{} ({} exclusion note(s))", ds.title, ds.exclusion_notes.len()));
        }
        if !ds.plate_well_origins.is_empty() {
            unrep_items.push(format!("{} (plate well origin metadata)", ds.title));
        }
    }
    for info in &doc.info_sheets {
        for id in info.linked_data_sheets.iter().skip(1) {
            let title = doc.data_sheet(id).map_or_else(|| id.as_str(), |sheet| sheet.title.as_str());
            unrep_items.push(format!("{} (link to data sheet “{title}” omitted)", info.title));
        }
        if !info.floating_notes.is_empty() {
            unrep_items.push(format!("{} ({} info-sheet floating note(s))", info.title, info.floating_notes.len()));
        }
    }

    if link_count > 0 {
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::LiveLinks,
            count: link_count,
            items: link_sheets,
            summary: format!("dropped {link_count} live linked region(s) (current cell values exported statically)"),
        });
    }
    if !doc.image_assets.is_empty() {
        let items: Vec<String> = doc.image_assets.iter().map(|a| a.asset_id.clone()).collect();
        let count = items.len();
        dropped.push(PzfxDroppedGroup { kind: PzfxDroppedKind::Images, count, items, summary: format!("dropped {count} embedded image asset(s)") });
    }
    if !doc.checkpoints.is_empty() {
        let items: Vec<String> = doc.checkpoints.iter().map(|cp| cp.name.clone()).collect();
        let count = items.len();
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::Checkpoints,
            count,
            items,
            summary: format!("dropped {count} project checkpoint(s)"),
        });
    }
    if formula_count > 0 {
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::FormulasWrittenAsValues,
            count: formula_count,
            items: formula_items,
            summary: format!("exported {formula_count} calculated-variable formula column(s) as their current evaluated values"),
        });
    }
    if !unrep_items.is_empty() {
        let count = unrep_items.len();
        dropped.push(PzfxDroppedGroup {
            kind: PzfxDroppedKind::UnrepresentableTableFeatures,
            count,
            items: unrep_items,
            summary: format!("{count} table/sheet feature(s) have no `.prism` equivalent and were materialized or omitted"),
        });
    }

    PzfxExportPreflight { dropped, data_sheet_count: doc.data_sheets.len(), info_sheet_count: doc.info_sheets.len() }
}

pub(super) fn push_preflight_warnings(doc: &ProjectDocument, preflight: &PzfxExportPreflight, warnings: &mut Vec<ImportWarning>) {
    if !doc.title.trim().is_empty() && doc.title != "Untitled Project" && doc.title != "Imported Project" {
        warnings.push(ImportWarning::new(
            ImportWarningKind::MissingMetadata,
            "document",
            format!("omitted project title `{}` during `.prism` export (external `.prism` derives title from filename)", doc.title),
        ));
    }
    for group in &preflight.dropped {
        let (kind, source) = match group.kind {
            PzfxDroppedKind::AnalysesAndResults => (ImportWarningKind::UnsupportedAnalysis, "analyses"),
            PzfxDroppedKind::Graphs => (ImportWarningKind::UnsupportedGraphOrLayout, "graphs"),
            PzfxDroppedKind::Layouts => (ImportWarningKind::UnsupportedGraphOrLayout, "layouts"),
            PzfxDroppedKind::LiveLinks => (ImportWarningKind::UnsupportedChunk, "live_links"),
            PzfxDroppedKind::Images => (ImportWarningKind::UnsupportedChunk, "images"),
            PzfxDroppedKind::Checkpoints => (ImportWarningKind::UnsupportedChunk, "checkpoints"),
            PzfxDroppedKind::FormulasWrittenAsValues => (ImportWarningKind::UnsupportedChunk, "formulas"),
            PzfxDroppedKind::UnrepresentableTableFeatures => (ImportWarningKind::UnsupportedChunk, "table_features"),
        };
        warnings.push(ImportWarning::new(kind, source, group.summary.clone()));
    }
}
