//! Preflight audit and warning generation for data-only `.prism` export (`CB-518`, `CB-811`).

use curvebook_doc::{LevelOrderKind, ProjectDocument, TableArchetype, VariableSource, XColumnMode};

use curvebook_format_core::error::{ImportWarning, ImportWarningKind};
use curvebook_format_core::export_preflight::{
    ExportDroppedKind, ExportPreflight, ExportPreflightMessages, build_data_only_export_preflight, collect_numeric_looking_text_cells,
};

use super::data::requires_numeric_elapsed_x;

const ARCHIVE_PREFLIGHT_MESSAGES: ExportPreflightMessages = ExportPreflightMessages {
    analyses_detail: "`.prism` export stores data tables, info sheets, and data-sheet floating notes only",
    graphs_detail: "`.prism` export is data-only; graph visuals require binary blobs",
    layouts_detail: "`.prism` export is data-only; layout geometry requires binary blobs",
    unrepresentable_detail: "have no `.prism` equivalent and were materialized or omitted",
};

fn is_numeric_looking_text(s: &str) -> bool {
    let trimmed = s.trim();
    !trimmed.is_empty() && trimmed.parse::<f64>().is_ok_and(f64::is_finite)
}

/// Pure preflight audit computing every item dropped or flattened when exporting `doc` to `.prism`.
///
/// Shared verbatim by GUI confirmation modals and [`super::export_prism_bytes`] so preview counts and
/// sheet names never diverge from the final [`super::ArchiveExportReport`].
#[must_use]
pub fn preflight_archive_export(doc: &ProjectDocument) -> ExportPreflight {
    let mut formula_count = 0_usize;
    let mut formula_items = Vec::new();
    let mut unrep_items = Vec::new();

    for ds in &doc.data_sheets {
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
        if collect_numeric_looking_text_cells(&ds.archetype, false, is_numeric_looking_text).0 > 0 {
            unrep_items.push(format!("{} (numeric-looking text cells may coerce to numbers on `.prism` re-import)", ds.title));
        }
        if let TableArchetype::Xy(xy) = &ds.archetype
            && let XColumnMode::DateOrElapsedTime { unit_label } = &xy.x_mode
            && requires_numeric_elapsed_x(xy, unit_label)
        {
            unrep_items.push(format!(
                "{} (elapsed X values exported as numbers because coordinates cannot be represented at millisecond precision)",
                ds.title
            ));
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

    build_data_only_export_preflight(doc, &ARCHIVE_PREFLIGHT_MESSAGES, formula_count, formula_items, unrep_items)
}

pub(super) fn push_preflight_warnings(doc: &ProjectDocument, preflight: &ExportPreflight, warnings: &mut Vec<ImportWarning>) {
    if !doc.title.trim().is_empty() && doc.title != "Untitled Project" && doc.title != "Imported Project" {
        warnings.push(ImportWarning::new(
            ImportWarningKind::MissingMetadata,
            "document",
            format!("omitted project title `{}` during `.prism` export (external `.prism` derives title from filename)", doc.title),
        ));
    }
    for group in &preflight.dropped {
        let (kind, source) = match group.kind {
            ExportDroppedKind::AnalysesAndResults => (ImportWarningKind::UnsupportedAnalysis, "analyses"),
            ExportDroppedKind::Graphs => (ImportWarningKind::UnsupportedGraphOrLayout, "graphs"),
            ExportDroppedKind::Layouts => (ImportWarningKind::UnsupportedGraphOrLayout, "layouts"),
            ExportDroppedKind::LiveLinks => (ImportWarningKind::UnsupportedChunk, "live_links"),
            ExportDroppedKind::Images => (ImportWarningKind::UnsupportedChunk, "images"),
            ExportDroppedKind::Checkpoints => (ImportWarningKind::UnsupportedChunk, "checkpoints"),
            ExportDroppedKind::FormulasWrittenAsValues => (ImportWarningKind::UnsupportedChunk, "formulas"),
            ExportDroppedKind::UnrepresentableTableFeatures => (ImportWarningKind::UnsupportedChunk, "table_features"),
        };
        warnings.push(ImportWarning::new(kind, source, group.summary.clone()));
    }
}
