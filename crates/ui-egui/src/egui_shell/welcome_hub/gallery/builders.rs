//! Empty-table param builders, sample dataset intent builders, and starter template builders.

#[cfg(test)]
use super::SAMPLE_FIXTURES;
use super::{
    Cell, CellValue, ColumnDesignHint, ColumnTable, DataSetColumn, DataSheet, GraphSheet, GroupedTable, InfoSheet, PendingUiIntents, ProjectDocument,
    ResultSheet, SafeClamp, SampleFixtureDescriptor, SequenceProgression, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, UiApp, UiIntent,
    Value, VariableSource, WelcomeArchetypeChoice, WelcomeSchemaDraft, XColumnMode, XyTable, instantiate_sample_fixture, json,
    normalize_summary_subcolumn_kind, sample_fixture_instructional_note, save_template_bytes, tr,
};

pub(in crate::egui_shell::welcome_hub) fn build_empty_create_params(
    arch: WelcomeArchetypeChoice,
    schema: &WelcomeSchemaDraft,
    locale: &str,
) -> Value {
    let title = if schema.title.trim().is_empty() { arch.label(locale).to_owned() } else { schema.title.trim().to_owned() };
    let mut obj = json!({
        "kind": arch.as_command_kind(),
        "title": title,
        "cols": schema.cols.clamp_or_lo(1, 64),
        "rows": schema.rows.clamp_or_lo(1, 10_000),
        "auto_graph": schema.auto_graph,
        "auto_info": schema.auto_info,
    });
    if let Some(map) = obj.as_object_mut() {
        match arch {
            WelcomeArchetypeChoice::Xy => {
                let x_mode = match schema.x_mode_kind {
                    1 => XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN },
                    2 => XColumnMode::DateOrElapsedTime { unit_label: String::from("Date") },
                    3 => XColumnMode::DateOrElapsedTime { unit_label: String::from("min") },
                    4 => XColumnMode::GeneratedSequence { start: 0.0, step: 1.0, progression: SequenceProgression::Arithmetic },
                    _ => XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
                };
                map.insert(String::from("x_mode"), json!(x_mode));
                map.insert(String::from("x_title"), json!(schema.x_title));
                map.insert(String::from("subcolumn_mode"), json!(subcolumn_mode_from_index(schema.y_subcolumn_kind, schema.subcols)));
            }
            WelcomeArchetypeChoice::Column => {
                let (design, subcol) = match schema.col_design_kind {
                    1 => (ColumnDesignHint::PairedRepeatedMeasures, SubcolumnMode::Single),
                    2 => (
                        ColumnDesignHint::PrecomputedError,
                        subcolumn_mode_from_index(normalize_summary_subcolumn_kind(schema.y_subcolumn_kind), schema.subcols),
                    ),
                    _ => (ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single),
                };
                map.insert(String::from("design_hint"), json!(design));
                map.insert(String::from("subcolumn_mode"), json!(subcol));
            }
            WelcomeArchetypeChoice::Grouped => {
                map.insert(String::from("subcolumn_mode"), json!(subcolumn_mode_from_index(schema.y_subcolumn_kind.max(1), schema.subcols)));
                map.insert(String::from("replicates"), json!(schema.subcols.clamp_or_lo(1, 256)));
                map.insert(String::from("row_factor_title"), json!(schema.row_factor_title));
                map.insert(String::from("column_factor_title"), json!(schema.column_factor_title));
            }
            WelcomeArchetypeChoice::Contingency => {
                map.insert(String::from("row_factor_title"), json!(schema.row_factor_title));
                map.insert(String::from("column_factor_title"), json!(schema.column_factor_title));
            }
            WelcomeArchetypeChoice::Survival => {
                map.insert(String::from("time_title"), json!(schema.survival_time_title.as_str()));
                map.insert(String::from("event_code"), json!(schema.survival_event_code));
                map.insert(String::from("censored_code"), json!(schema.survival_censored_code));
            }
            WelcomeArchetypeChoice::PartsOfWhole => {
                map.insert(String::from("cols"), json!(schema.cols.clamp_or_lo(1, 16)));
            }
            WelcomeArchetypeChoice::MultipleVariables => {
                let n = schema.cols.clamp_or_lo(1, 32);
                let mut vars = Vec::with_capacity(n);
                for idx in 0..n {
                    let role = match schema.mv_role_kinds.get(idx).copied().unwrap_or(0) {
                        1 => "categorical",
                        2 => "label",
                        _ => "continuous",
                    };
                    vars.push(json!({ "title": format!("Var {}", idx + 1), "role": role }));
                }
                map.insert(String::from("variables"), Value::Array(vars));
            }
            WelcomeArchetypeChoice::Nested => {
                map.insert(String::from("replicates"), json!(schema.subcols.clamp_or_lo(2, 64)));
            }
        }
    }
    obj
}

fn subcolumn_mode_from_index(idx: usize, replicates: usize) -> SubcolumnMode {
    match idx {
        1 => SubcolumnMode::RawReplicates(replicates.clamp_or_lo(1, 256)),
        2 => SubcolumnMode::MeanSdN,
        3 => SubcolumnMode::MeanSemN,
        4 => SubcolumnMode::MeanCvN,
        5 => SubcolumnMode::MeanLowHigh,
        6 => SubcolumnMode::UpperLowerLimits,
        7 => SubcolumnMode::MedianIqr,
        _ => SubcolumnMode::Single,
    }
}

#[cfg(test)]
fn matching_samples_in(fixtures: &'static [SampleFixtureDescriptor], arch: WelcomeArchetypeChoice) -> Vec<&'static SampleFixtureDescriptor> {
    fixtures.iter().filter(|f| f.kind == arch.table_kind()).collect()
}

/// Queue creation of the selected sample fixture at `schema.selected_sample_index` from `catalog`.
///
/// Never falls back to an empty table: an empty catalog, or a fixture that fails to build,
/// returns a localized error and queues nothing.
pub(in crate::egui_shell::welcome_hub) fn dispatch_sample_by_index(
    app: &UiApp,
    catalog: &'static [SampleFixtureDescriptor],
    schema: &WelcomeSchemaDraft,
    intents: &mut PendingUiIntents,
) -> Result<(), String> {
    let Some(fx) = catalog.get(schema.selected_sample_index.min(catalog.len().saturating_sub(1))) else {
        return Err(tr(&app.locale, "welcome.sample.unavailable").to_owned());
    };
    match build_sample_creation_intent_with_options(app, fx.id, Some(&schema.title), schema.auto_graph, schema.auto_info, schema.include_sample_notes)
    {
        Ok(intent) => {
            intents.push(intent);
            Ok(())
        }
        Err(err) => Err(format!("{} {err}", tr(&app.locale, "welcome.sample.load_failed"))),
    }
}

/// Build an atomic [`UiIntent::EngineCommandGroup`] instantiating sample fixture `fixture_id`.
///
/// # Errors
/// Returns an error string if `fixture_id` is unknown or cannot be constructed.
pub fn build_sample_creation_intent(
    app: &UiApp,
    fixture_id: &str,
    title_override: Option<&str>,
    auto_graph: bool,
    auto_info: bool,
) -> Result<UiIntent, String> {
    build_sample_creation_intent_with_options(app, fixture_id, title_override, auto_graph, auto_info, false)
}

/// Build an atomic [`UiIntent::EngineCommandGroup`] instantiating sample fixture `fixture_id`,
/// optionally appending a clean-room instructional [`curvebook_doc::FloatingNote`] via `sheet.addFloatingNote`.
///
/// # Errors
/// Returns an error string if `fixture_id` is unknown or cannot be constructed.
pub fn build_sample_creation_intent_with_options(
    app: &UiApp,
    fixture_id: &str,
    title_override: Option<&str>,
    auto_graph: bool,
    auto_info: bool,
    include_sample_notes: bool,
) -> Result<UiIntent, String> {
    let doc = app.document();
    let new_sid = next_unique_sheet_id(doc, "data");
    let ds = instantiate_sample_fixture(fixture_id, new_sid.clone()).map_err(|e| e.to_string())?;
    let title = title_override.map(str::trim).filter(|s| !s.is_empty()).map_or_else(|| ds.title.clone(), str::to_owned);
    let mut create_obj = json!({
        "sheet_id": new_sid.as_str(),
        "title": title,
        "kind": ds.archetype.kind(),
        "cols": ds.archetype.column_count().max(1),
        "rows": ds.archetype.row_count().max(1),
        "auto_graph": auto_graph,
        "auto_info": auto_info,
    });
    if let Some(map) = create_obj.as_object_mut() {
        match &ds.archetype {
            TableArchetype::Xy(t) => {
                map.insert(String::from("x_mode"), json!(t.x_mode));
                map.insert(String::from("x_title"), json!(t.x_title));
                map.insert(String::from("subcolumn_mode"), json!(t.y_subcolumn_mode));
            }
            TableArchetype::Column(t) => {
                map.insert(String::from("design_hint"), json!(t.design_hint));
                map.insert(String::from("subcolumn_mode"), json!(t.subcolumn_mode));
            }
            TableArchetype::Grouped(t) => {
                map.insert(String::from("subcolumn_mode"), json!(t.subcolumn_mode));
                map.insert(String::from("row_factor_title"), json!(t.row_factor_title));
                map.insert(String::from("column_factor_title"), json!(t.column_factor_title));
            }
            TableArchetype::Contingency(t) => {
                map.insert(String::from("row_factor_title"), json!(t.row_factor_title));
                map.insert(String::from("column_factor_title"), json!(t.column_factor_title));
            }
            TableArchetype::Survival(t) => {
                map.insert(String::from("time_title"), json!(t.time_title));
                map.insert(String::from("event_code"), json!(t.event_code));
                map.insert(String::from("censored_code"), json!(t.censored_code));
            }
            TableArchetype::MultipleVariables(t) => {
                let vars: Vec<Value> = t
                    .variables
                    .iter()
                    .map(|v| {
                        let role = if matches!(v.source, VariableSource::Calculated { .. }) { json!("continuous") } else { json!(v.role) };
                        json!({ "title": v.title, "role": role })
                    })
                    .collect();
                map.insert(String::from("variables"), Value::Array(vars));
            }
            TableArchetype::Nested(t) => {
                let reps = t.groups.first().map_or(2, |g| g.subcolumn_titles.len().max(1));
                map.insert(String::from("replicates"), json!(reps));
            }
            TableArchetype::PartsOfWhole(_) => {}
        }
    }
    let mut commands = vec![(String::from("sheet.createData"), create_obj)];
    collect_sample_population_commands(new_sid.as_str(), &ds.archetype, &mut commands);
    if include_sample_notes && let Some(note) = sample_fixture_instructional_note(fixture_id) {
        commands.push((
            String::from("sheet.addFloatingNote"),
            json!({
                "sheet_id": new_sid.as_str(),
                "body_markdown": note,
                "bounds_pt": { "x": 24.0, "y": 24.0, "width": 260.0, "height": 116.0 },
            }),
        ));
    }
    Ok(UiIntent::EngineCommandGroup { commands })
}

#[cfg(test)]
pub(in crate::egui_shell::welcome_hub) fn dispatch_sample_creation(
    app: &UiApp,
    arch: WelcomeArchetypeChoice,
    schema: &WelcomeSchemaDraft,
    intents: &mut PendingUiIntents,
) -> Result<(), String> {
    dispatch_sample_creation_from(app, SAMPLE_FIXTURES, arch, schema, intents)
}

/// Queue creation of the selected sample fixture drawn from `catalog`.
///
/// Never falls back to an empty table: an archetype with no fixture, or a fixture that fails to
/// build, returns a localised error and queues nothing.
#[cfg(test)]
pub(in crate::egui_shell::welcome_hub) fn dispatch_sample_creation_from(
    app: &UiApp,
    catalog: &'static [SampleFixtureDescriptor],
    arch: WelcomeArchetypeChoice,
    schema: &WelcomeSchemaDraft,
    intents: &mut PendingUiIntents,
) -> Result<(), String> {
    let fixtures = matching_samples_in(catalog, arch);
    let Some(fx) = fixtures.get(schema.selected_sample_index.min(fixtures.len().saturating_sub(1))) else {
        return Err(tr(&app.locale, "welcome.sample.unavailable").to_owned());
    };
    match build_sample_creation_intent_with_options(app, fx.id, Some(&schema.title), schema.auto_graph, schema.auto_info, schema.include_sample_notes)
    {
        Ok(intent) => {
            intents.push(intent);
            Ok(())
        }
        Err(err) => Err(format!("{} {err}", tr(&app.locale, "welcome.sample.load_failed"))),
    }
}

fn collect_sample_population_commands(sid: &str, arch: &TableArchetype, commands: &mut Vec<(String, Value)>) {
    let mut x_edits = Vec::new();
    match arch {
        TableArchetype::Xy(t) => {
            for (r, subs) in t.x_cells.iter().enumerate() {
                for (s, cell) in subs.iter().enumerate() {
                    push_cell_edit(&mut x_edits, r, None, Some(s), cell);
                }
            }
        }
        TableArchetype::Survival(t) => {
            for (r, cell) in t.times.iter().enumerate() {
                push_cell_edit(&mut x_edits, r, None, Some(0), cell);
            }
        }
        _ => {}
    }
    if !x_edits.is_empty() {
        commands.push((String::from("table.setXCells"), json!({ "sheet_id": sid, "edits": x_edits })));
    }

    let col_titles: Vec<String> = match arch {
        TableArchetype::Xy(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Column(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Grouped(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Contingency(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::Survival(t) => t.cohorts.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().map(|d| d.title.clone()).collect(),
        TableArchetype::MultipleVariables(t) => t.variables.iter().map(|v| v.title.clone()).collect(),
        TableArchetype::Nested(t) => t.groups.iter().map(|g| g.title.clone()).collect(),
    };
    if col_titles.iter().any(|t| !t.trim().is_empty()) {
        commands.push((String::from("table.setTitles"), json!({ "sheet_id": sid, "titles": col_titles })));
    }

    let row_titles: &[String] = match arch {
        TableArchetype::Xy(t) => &t.row_titles,
        TableArchetype::Column(t) => &t.row_titles,
        TableArchetype::Grouped(t) => &t.row_titles,
        TableArchetype::Contingency(t) => &t.row_titles,
        TableArchetype::Survival(t) => &t.row_titles,
        TableArchetype::PartsOfWhole(t) => &t.slice_labels,
        TableArchetype::MultipleVariables(t) => &t.row_titles,
        TableArchetype::Nested(t) => &t.row_titles,
    };
    if row_titles.iter().any(|t| !t.trim().is_empty()) {
        let titles: Vec<Option<String>> = row_titles.iter().map(|t| (!t.trim().is_empty()).then(|| t.clone())).collect();
        commands.push((String::from("table.setRowTitles"), json!({ "sheet_id": sid, "titles": titles })));
    }

    if let TableArchetype::Nested(t) = arch {
        for (col, grp) in t.groups.iter().enumerate() {
            if grp.subcolumn_titles.iter().any(|s| !s.trim().is_empty()) {
                commands.push((String::from("table.setSubcolumnTitles"), json!({ "sheet_id": sid, "col": col, "titles": grp.subcolumn_titles })));
            }
        }
    }

    let mut edits = Vec::new();
    match arch {
        TableArchetype::Xy(t) => collect_dataset_edits(&t.data_sets, &mut edits),
        TableArchetype::Column(t) => collect_dataset_edits(&t.data_sets, &mut edits),
        TableArchetype::Grouped(t) => collect_dataset_edits(&t.data_sets, &mut edits),
        TableArchetype::Contingency(t) => collect_dataset_edits(&t.data_sets, &mut edits),
        TableArchetype::PartsOfWhole(t) => collect_dataset_edits(&t.data_sets, &mut edits),
        TableArchetype::Survival(t) => collect_dataset_edits(&t.cohorts, &mut edits),
        TableArchetype::MultipleVariables(t) => {
            for (c, var) in t.variables.iter().enumerate() {
                if matches!(var.source, VariableSource::Calculated { .. }) {
                    continue;
                }
                for (r, cell) in var.cells.iter().enumerate() {
                    push_cell_edit(&mut edits, r, Some(c), Some(0), cell);
                }
            }
        }
        TableArchetype::Nested(t) => {
            for (c, grp) in t.groups.iter().enumerate() {
                for (r, subs) in grp.cells.iter().enumerate() {
                    for (s, cell) in subs.iter().enumerate() {
                        push_cell_edit(&mut edits, r, Some(c), Some(s), cell);
                    }
                }
            }
        }
    }
    if !edits.is_empty() {
        commands.push((String::from("table.setCells"), json!({ "sheet_id": sid, "edits": edits })));
    }

    if let TableArchetype::MultipleVariables(t) = arch {
        for (col, var) in t.variables.iter().enumerate() {
            if let VariableSource::Calculated { formula } = &var.source {
                commands.push((
                    String::from("table.setCalculatedVariable"),
                    json!({ "sheet_id": sid, "col": col, "title": var.title, "formula": formula }),
                ));
            }
        }
    }
}

fn collect_dataset_edits(cols: &[DataSetColumn], out: &mut Vec<Value>) {
    for (c, col) in cols.iter().enumerate() {
        for (r, subs) in col.cells.iter().enumerate() {
            for (s, cell) in subs.iter().enumerate() {
                push_cell_edit(out, r, Some(c), Some(s), cell);
            }
        }
    }
}

fn push_cell_edit(out: &mut Vec<Value>, row: usize, col: Option<usize>, subcol: Option<usize>, cell: &Cell) {
    let val = match &cell.value {
        CellValue::Empty => return,
        CellValue::Number(v) if v.is_finite() => json!(v),
        CellValue::Number(_) => return,
        CellValue::Text(s) => json!(s),
    };
    let mut obj = json!({ "row": row, "value": val, "excluded": cell.excluded });
    if let Some(map) = obj.as_object_mut() {
        if let Some(c) = col {
            map.insert(String::from("col"), json!(c));
        }
        if let Some(s) = subcol {
            map.insert(String::from("subcol"), json!(s));
        }
    }
    out.push(obj);
}

fn next_unique_sheet_id(doc: &ProjectDocument, prefix: &str) -> SheetId {
    for idx in 1..10_000 {
        let candidate = SheetId::from(format!("{prefix}-{idx}"));
        if doc.sheet_section(&candidate).is_none() {
            return candidate;
        }
    }
    SheetId::from(format!("{prefix}-new"))
}

pub(in crate::egui_shell::welcome_hub) fn build_starter_template_bytes(template_id: &str) -> Result<Vec<u8>, String> {
    let mut doc = ProjectDocument::new("Starter Template").map_err(|e| e.to_string())?;
    let data_id = SheetId::from("data-1");
    let info_id = SheetId::from("info-1");
    let graph_id = SheetId::from("graph-1");

    let (ds_title, arch) = match template_id {
        "dose_response_ic50" => {
            let mut xy =
                XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::RawReplicates(3), 2, 8)
                    .map_err(|e| e.to_string())?;
            xy.x_title = String::from("Log[Agonist] (M)");
            ("Dose-Response IC50", TableArchetype::Xy(xy))
        }
        "paired_treatment_column" => {
            let col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 10).map_err(|e| e.to_string())?;
            ("Paired Before / After", TableArchetype::Column(col))
        }
        "kaplan_meier_cohort" => {
            let surv = SurvivalTable::new(2, 16).map_err(|e| e.to_string())?;
            ("Kaplan–Meier Cohort", TableArchetype::Survival(surv))
        }
        _ => {
            let grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 3).map_err(|e| e.to_string())?;
            ("Two-Way Grouped Assay", TableArchetype::Grouped(grp))
        }
    };

    let mut ds = DataSheet::new(data_id.clone(), ds_title, arch).map_err(|e| e.to_string())?;
    ds.info_sheet_id = Some(info_id.clone());
    doc.title = String::from(ds_title);
    let graph = GraphSheet::new_uninitialized_for_data(graph_id, &ds).map_err(|e| e.to_string())?;
    doc.data_sheets.push(ds);
    let mut info = InfoSheet::new_preseeded(info_id, format!("{ds_title} Info")).map_err(|e| e.to_string())?;
    info.linked_data_sheets = vec![data_id.clone()];
    info.notes_markdown = format!("Starter template: {ds_title}");
    doc.info_sheets.push(info);
    doc.graph_sheets.push(graph);
    doc.result_sheets = Vec::<ResultSheet>::new();
    doc.active_sheet_id = Some(data_id);

    save_template_bytes(&doc).map_err(|e| e.to_string())
}

#[cfg(test)]
mod cb1874_tests {
    use super::*;

    #[test]
    fn cb_1874_survival_empty_params_keep_elapsed_time_title_even_if_legacy_flag_set() {
        let mut schema = WelcomeSchemaDraft::default();
        schema.survival_time_kind = 1;
        schema.survival_time_title = String::from("Elapsed Time (days)");
        let params = build_empty_create_params(WelcomeArchetypeChoice::Survival, &schema, "en");
        assert_eq!(params["time_title"].as_str(), Some("Elapsed Time (days)"));
    }
}
