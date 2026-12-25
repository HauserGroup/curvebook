//! Preflight audit and warning generation for data-only `.prism` export (`CB-518`, `CB-811`).

use curvebook_doc::{
    CellValue, ColumnDesignHint, LevelOrderKind, ProjectDocument, ReplicateStacking, SequenceProgression, SubcolumnMode, TableArchetype,
    TableFormatMetadata, VariableRole, VariableSource, XColumnMode,
};

use curvebook_format_core::error::{ImportWarning, ImportWarningKind};
use curvebook_format_core::export_preflight::{
    ExportDroppedKind, ExportPreflight, ExportPreflightMessages, build_data_only_export_preflight, collect_numeric_looking_text_cells,
};

use super::data::{normalize_datetime_unit, omits_calendar_x_labels, requires_numeric_elapsed_x, xy_exports_as_date_se};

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

fn collect_archive_archetype_preflight_notes(
    title: &str,
    archetype: &TableArchetype,
    format_metadata: Option<&TableFormatMetadata>,
    formula_count: &mut usize,
    formula_items: &mut Vec<String>,
    unrep_items: &mut Vec<String>,
) {
    match archetype {
        TableArchetype::Xy(xy) => {
            match &xy.x_mode {
                XColumnMode::GeneratedSequence { progression: SequenceProgression::Geometric, .. } => {
                    unrep_items.push(format!("{title}: geometric X sequence materialized as explicit numeric X values"));
                }
                XColumnMode::Numbers { subcolumn_mode } => match subcolumn_mode {
                    SubcolumnMode::Single | SubcolumnMode::MeanSd => {}
                    SubcolumnMode::RawReplicates(n) if *n <= 1 => {}
                    SubcolumnMode::RawReplicates(n) => {
                        unrep_items.push(format!("{title}: X replicates ({n} subcolumns) summarized to Mean and SD for `.prism` export"));
                    }
                    SubcolumnMode::MeanSdN => {
                        unrep_items.push(format!("{title}: X subcolumn mode {subcolumn_mode:?} truncated to 2 subcolumns (Mean and SD; N omitted)"));
                    }
                    SubcolumnMode::MeanSemN => {
                        unrep_items.push(format!("{title}: X subcolumn mode {subcolumn_mode:?} converted from SEM and N to Mean and SD"));
                    }
                    SubcolumnMode::MeanCvN => {
                        unrep_items.push(format!("{title}: X subcolumn mode {subcolumn_mode:?} converted from %CV to Mean and SD (N omitted)"));
                    }
                    SubcolumnMode::MeanSem | SubcolumnMode::MeanLowHigh | SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
                        unrep_items.push(format!(
                            "{title}: X subcolumn mode {subcolumn_mode:?} cannot be converted to symmetric X SD; exported X central values only"
                        ));
                    }
                },
                XColumnMode::DateOrElapsedTime { unit_label } if requires_numeric_elapsed_x(xy, unit_label) => {
                    let is_unknown_unit = normalize_datetime_unit(unit_label).is_none();
                    if is_unknown_unit && xy_exports_as_date_se(xy, format_metadata) {
                        // Start/end dates need a time unit; plain numbers would lose the end dates.
                        unrep_items.push(format!(
                            "{title} (elapsed X unit `{unit_label}` is not a standard `.prism` timeSpan unit; written as hours to keep the start and end dates)"
                        ));
                    } else if is_unknown_unit {
                        unrep_items.push(format!(
                            "{title} (elapsed X unit `{unit_label}` is not a standard `.prism` timeSpan unit; exported as numeric X values)"
                        ));
                    } else {
                        unrep_items.push(format!(
                            "{title} (elapsed X values exported as numbers because coordinates cannot be represented at millisecond precision)"
                        ));
                    }
                }
                _ => {}
            }
            if !xy.x_subcolumn_titles.is_empty() {
                unrep_items.push(format!("{title}: X-column subcolumn titles"));
            }
            if matches!(xy.y_subcolumn_mode, SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr) {
                unrep_items.push(format!("{title}: subcolumn mode {:?} converted to high/low offsets", xy.y_subcolumn_mode));
            }
        }
        TableArchetype::Column(col) => {
            if matches!(col.design_hint, ColumnDesignHint::PairedRepeatedMeasures) {
                unrep_items.push(format!("{title}: paired/repeated-measures column design hint"));
            }
            if matches!(col.subcolumn_mode, SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr) {
                unrep_items.push(format!("{title}: subcolumn mode {:?} converted to high/low offsets", col.subcolumn_mode));
            }
        }
        TableArchetype::Grouped(grp) => {
            if matches!(grp.subcolumn_mode, SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr) {
                unrep_items.push(format!("{title}: subcolumn mode {:?} converted to high/low offsets", grp.subcolumn_mode));
            }
            if matches!(grp.replicate_stacking, ReplicateStacking::Stacked) {
                unrep_items.push(format!("{title}: stacked replicate layout"));
            }
            if grp.row_numeric_spacing.is_some() {
                unrep_items.push(format!("{title}: numeric row spacing"));
            }
            if grp.three_way_grouping.is_some() {
                unrep_items.push(format!("{title}: three-way column grouping metadata"));
            }
            if !grp.column_factor_title.is_empty() && grp.column_factor_title != "Column Factor" {
                unrep_items.push(format!("{title}: column factor title `{}`", grp.column_factor_title));
            }
        }
        TableArchetype::Contingency(cont) => {
            if !cont.column_factor_title.is_empty() && cont.column_factor_title != "Group" {
                unrep_items.push(format!("{title}: column factor title `{}`", cont.column_factor_title));
            }
        }
        TableArchetype::Survival(surv) => {
            if surv.event_code != 1 || surv.censored_code != 0 {
                unrep_items.push(format!(
                    "{title} (custom survival codes event={}, censored={} are not preserved by `.prism`)",
                    surv.event_code, surv.censored_code
                ));
            }
        }
        TableArchetype::PartsOfWhole(_) | TableArchetype::Nested(_) => {}
        TableArchetype::MultipleVariables(mv) => {
            for col in &mv.variables {
                if matches!(col.source, VariableSource::Calculated { .. }) {
                    *formula_count = formula_count.saturating_add(1);
                    formula_items.push(format!("{title}: {}", col.title));
                }
                if col.level_order.order != LevelOrderKind::EntryOrder || col.level_order.reversed {
                    unrep_items.push(format!("{title}: {} (custom categorical level_order)", col.title));
                }
                if matches!(col.role, VariableRole::Continuous | VariableRole::Calculated)
                    && col.cells.iter().any(|c| matches!(c.value, CellValue::Text(_)))
                {
                    unrep_items
                        .push(format!("{title}: `{}` (continuous variable containing text cells exported as categorical in `.prism`)", col.title));
                }
            }
        }
    }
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
        collect_archive_archetype_preflight_notes(
            &ds.title,
            &ds.archetype,
            ds.format_metadata.as_ref(),
            &mut formula_count,
            &mut formula_items,
            &mut unrep_items,
        );
        if collect_numeric_looking_text_cells(&ds.archetype, false, is_numeric_looking_text).0 > 0 {
            unrep_items.push(format!("{} (numeric-looking text cells may coerce to numbers on `.prism` re-import)", ds.title));
        }
        if !ds.exclusion_notes.is_empty() {
            unrep_items.push(format!("{} ({} exclusion note(s))", ds.title, ds.exclusion_notes.len()));
        }
        if !ds.plate_well_origins.is_empty() {
            unrep_items.push(format!("{} (plate well origin metadata)", ds.title));
        }
        let is_xy_date_mode = matches!(&ds.archetype, TableArchetype::Xy(xy) if matches!(xy.x_mode, XColumnMode::DateOrElapsedTime { .. }));
        if !is_xy_date_mode && ds.format_metadata.as_ref().is_some_and(|fmt| !fmt.x_error_cells.is_empty()) {
            unrep_items.push(format!("{} (imported X error values)", ds.title));
        }
        if let (TableArchetype::Xy(xy), Some(fmt)) = (&ds.archetype, &ds.format_metadata)
            && omits_calendar_x_labels(xy, fmt)
        {
            unrep_items.push(format!("{} (calendar date labels on X; the elapsed X values are written)", ds.title));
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

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        Cell, ColumnDesignHint, ColumnTable, ContingencyTable, DataSheet, GroupedTable, ProjectDocument, ReplicateStacking, SequenceProgression,
        SubcolumnMode, TableArchetype, ThreeWayColumnGrouping, XColumnMode, XyTable,
    };
    use curvebook_format_core::export_preflight::ExportDroppedKind;

    use super::preflight_archive_export;

    #[test]
    fn preflight_archive_export_reports_dropped_table_features_and_coercions() {
        let mut doc = ProjectDocument::new("Preflight Features").expect("doc");

        let mut xy_geom = XyTable::new(SubcolumnMode::UpperLowerLimits, 1, 2).expect("xy");
        xy_geom.x_mode = XColumnMode::GeneratedSequence { start: 1.0, step: 2.0, progression: SequenceProgression::Geometric };
        doc.add_data_sheet(DataSheet::new("xy-g", "XY Geom", TableArchetype::Xy(xy_geom)).expect("ds")).expect("add");

        let mut xy_x3 = XyTable::new(SubcolumnMode::Single, 1, 2).expect("xy3");
        xy_x3.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN };
        xy_x3.x_cells = vec![vec![Cell::empty(); 3]; 2].into();
        xy_x3.x_subcolumn_titles = vec![String::from("Mean"), String::from("SD"), String::from("N")];
        doc.add_data_sheet(DataSheet::new("xy-3", "XY X3", TableArchetype::Xy(xy_x3)).expect("ds")).expect("add");

        let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 1, 2).expect("col");
        col.subcolumn_mode = SubcolumnMode::MedianIqr;
        if let Some(ds0) = col.data_sets.first_mut() {
            ds0.cells = vec![vec![Cell::empty(); 3]; 2].into();
        }
        doc.add_data_sheet(DataSheet::new("col-p", "Col Paired", TableArchetype::Column(col)).expect("ds")).expect("add");

        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 4, 2).expect("grp");
        grp.replicate_stacking = ReplicateStacking::Stacked;
        grp.row_numeric_spacing = Some(vec![Some(1.0), Some(2.0)]);
        grp.three_way_grouping = Some(ThreeWayColumnGrouping {
            factor_1_name: String::from("Drug"),
            factor_2_name: String::from("Dose"),
            factor_1_levels: [String::from("A"), String::from("B")],
            factor_2_levels: [String::from("Low"), String::from("High")],
        });
        grp.column_factor_title = String::from("Treatment");
        doc.add_data_sheet(DataSheet::new("grp-f", "Grouped Meta", TableArchetype::Grouped(grp)).expect("ds")).expect("add");

        let mut cont = ContingencyTable::new(2, 2).expect("cont");
        cont.column_factor_title = String::from("Exposure");
        doc.add_data_sheet(DataSheet::new("cont-f", "Cont Meta", TableArchetype::Contingency(cont)).expect("ds")).expect("add");

        let preflight = preflight_archive_export(&doc);
        let unrep = preflight.group(ExportDroppedKind::UnrepresentableTableFeatures).expect("expected unrepresentable group");
        for needle in [
            "geometric X sequence",
            "X-column subcolumn titles",
            "UpperLowerLimits",
            "truncated to 2 subcolumns",
            "paired/repeated-measures",
            "MedianIqr",
            "stacked replicate layout",
            "numeric row spacing",
            "three-way column grouping",
            "column factor title `Treatment`",
            "column factor title `Exposure`",
        ] {
            assert!(unrep.items.iter().any(|item| item.contains(needle)), "missing preflight item containing `{needle}` in {:?}", unrep.items);
        }
    }
}
