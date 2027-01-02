//! Format version upgrades (`v0`..=`CURRENT_SCHEMA_VERSION`) and backwards-compatible
//! schema field backfill hooks.

use curvebook_doc::{CURRENT_SCHEMA_VERSION, DataSheet};

use crate::error::FormatError;

use super::streaming::normalize_legacy_waffle_in_graph;

/// Single forward migration step transforming raw JSON from `from_version` to `from_version + 1`.
#[derive(Debug, Clone, Copy)]
pub struct VersionStep {
    /// Source schema version matched by this step.
    pub from_version: u32,
    /// In-place transformation applied to the raw JSON payload.
    pub apply: fn(&mut serde_json::Value) -> Result<(), FormatError>,
}

/// Upgrade a raw `serde_json::Value` payload step-by-step from `from_version` to `current_version`.
///
/// Rejects versions strictly below `first_supported` or strictly above `current_version` with
/// [`FormatError::UnsupportedSchemaVersion`], as well as any gap in `steps`.
pub fn upgrade(
    mut value: serde_json::Value,
    from_version: u32,
    first_supported: u32,
    current_version: u32,
    steps: &[VersionStep],
) -> Result<serde_json::Value, FormatError> {
    if from_version < first_supported || from_version > current_version {
        return Err(FormatError::UnsupportedSchemaVersion { version: from_version, max_supported: current_version });
    }

    for step_ver in from_version..current_version {
        let Some(step) = steps.iter().find(|candidate| candidate.from_version == step_ver) else {
            return Err(FormatError::UnsupportedSchemaVersion { version: step_ver, max_supported: current_version });
        };
        (step.apply)(&mut value)?;
    }

    Ok(value)
}

const MIGRATION_STEPS: &[VersionStep] = &[
    VersionStep { from_version: 0, apply: migrate_v0_to_v1 },
    VersionStep { from_version: 1, apply: migrate_v1_to_v2 },
    VersionStep { from_version: 2, apply: migrate_v2_to_v3 },
    VersionStep { from_version: 3, apply: migrate_v3_to_v4 },
    VersionStep { from_version: 4, apply: migrate_v4_to_v5 },
    VersionStep { from_version: 5, apply: migrate_v5_to_v6 },
    VersionStep { from_version: 6, apply: migrate_v6_to_v7 },
    VersionStep { from_version: 7, apply: migrate_v7_to_v8 },
    VersionStep { from_version: 8, apply: migrate_v8_to_v9 },
    VersionStep { from_version: 9, apply: migrate_v9_to_v10 },
    VersionStep { from_version: 10, apply: migrate_v10_to_v11 },
    VersionStep { from_version: 11, apply: migrate_v11_to_v12 },
    VersionStep { from_version: 12, apply: migrate_v12_to_v13 },
    VersionStep { from_version: 13, apply: migrate_v13_to_v14 },
    VersionStep { from_version: 14, apply: migrate_v14_to_v15 },
    VersionStep { from_version: 15, apply: migrate_v15_to_v16 },
    VersionStep { from_version: 16, apply: migrate_v16_to_v17 },
    VersionStep { from_version: 17, apply: migrate_v17_to_v18 },
    VersionStep { from_version: 18, apply: migrate_v18_to_v19 },
    VersionStep { from_version: 19, apply: super::migration_v20::migrate_v19_to_v20 },
];

/// Oldest schema version whose migration steps only raise `schema_version`, so its files can be read directly as
/// the current typed document. Raise this whenever a later step changes content.
pub(super) const FIRST_TYPED_COMPATIBLE_SCHEMA_VERSION: u32 = 20;

const _: () = assert!(MIGRATION_STEPS.len() == CURRENT_SCHEMA_VERSION as usize);

/// Migrate a deserialized JSON [`curvebook_doc::ProjectDocument`] forward step-by-step from `from_version` to
/// [`CURRENT_SCHEMA_VERSION`], filling backwards-compatible optional fields and rejecting unsupported
/// future major schemas cleanly.
pub fn migrate_document_json(value: serde_json::Value, from_version: u32) -> Result<serde_json::Value, FormatError> {
    let mut upgraded = upgrade(value, from_version, 0, CURRENT_SCHEMA_VERSION, MIGRATION_STEPS)?;
    backfill_compatible_fields(&mut upgraded, from_version < CURRENT_SCHEMA_VERSION);
    Ok(upgraded)
}

fn migrate_v0_to_v1(value: &mut serde_json::Value) -> Result<(), FormatError> {
    if let Some(obj) = value.as_object_mut() {
        obj.insert(String::from("schema_version"), serde_json::Value::from(1_u32));
        backfill_top_level_fields(obj);
    }
    Ok(())
}

fn migrate_result_sheet_step(value: &mut serde_json::Value, schema_version: u32) {
    if let Some(obj) = value.as_object_mut() {
        obj.insert(String::from("schema_version"), serde_json::Value::from(schema_version));
        backfill_top_level_fields(obj);
        if let Some(result_sheets) = obj.get_mut("result_sheets").and_then(serde_json::Value::as_array_mut) {
            for res in result_sheets {
                backfill_result_sheet_defaults(res);
            }
        }
    }
}

macro_rules! result_sheet_migration_step {
    ($($fn_name:ident => $ver:literal),* $(,)?) => {
        $(
            fn $fn_name(value: &mut serde_json::Value) -> Result<(), FormatError> {
                migrate_result_sheet_step(value, $ver);
                Ok(())
            }
        )*
    };
}

result_sheet_migration_step!(
    migrate_v1_to_v2 => 2,
    migrate_v2_to_v3 => 3,
    migrate_v3_to_v4 => 4,
    migrate_v4_to_v5 => 5,
    migrate_v5_to_v6 => 6,
    migrate_v6_to_v7 => 7,
    migrate_v12_to_v13 => 13,
);

fn strip_legacy_error_bar_sentinels(eb: &mut serde_json::Value) {
    let Some(obj) = eb.as_object_mut() else {
        return;
    };
    if obj.get("stroke_width_pt").and_then(serde_json::Value::as_f64).is_some_and(|v| (v - 1.0).abs() <= 1e-9) {
        obj.remove("stroke_width_pt");
    }
    if obj.get("cap_width_pt").and_then(serde_json::Value::as_f64).is_some_and(|v| (v - 4.0).abs() <= 1e-9) {
        obj.remove("cap_width_pt");
    }
    if obj.get("dash_style").and_then(serde_json::Value::as_str) == Some("Solid") {
        obj.remove("dash_style");
    }
}

fn migrate_v14_to_v15(value: &mut serde_json::Value) -> Result<(), FormatError> {
    if let Some(obj) = value.as_object_mut() {
        obj.insert(String::from("schema_version"), serde_json::Value::from(15_u32));
        backfill_top_level_fields(obj);
    }
    Ok(())
}

fn migrate_v15_to_v16(value: &mut serde_json::Value) -> Result<(), FormatError> {
    if let Some(obj) = value.as_object_mut() {
        obj.insert(String::from("schema_version"), serde_json::Value::from(16_u32));
        backfill_top_level_fields(obj);
    }
    Ok(())
}

/// v17 adds the `Curvebook` and `CurvebookBright` palettes plus optional `TwoGroupSpec::multiplicity`,
/// `FactorialAnovaSpec::all_pairs_factor`, and `AreaUnderCurveSpec::replicate_mode` fields. Saved
/// graphs always name their palette, and omitted v17 analysis fields keep legacy defaults.
fn migrate_v16_to_v17(value: &mut serde_json::Value) -> Result<(), FormatError> {
    if let Some(obj) = value.as_object_mut() {
        obj.insert(String::from("schema_version"), serde_json::Value::from(17_u32));
        backfill_top_level_fields(obj);
    }
    Ok(())
}

/// v18 adds optional `DataSheet::study_design` (`StudyDeclaration`) for reusable study-role and
/// quantity bindings (`R38.7`). Legacy v0..=v17 documents deserialize cleanly with `study_design: None`.
fn migrate_v17_to_v18(value: &mut serde_json::Value) -> Result<(), FormatError> {
    if let Some(obj) = value.as_object_mut() {
        obj.insert(String::from("schema_version"), serde_json::Value::from(18_u32));
        backfill_top_level_fields(obj);
    }
    Ok(())
}

/// v19 adds:
/// - Explicit user-authored dynamic file/sheet tokens `FileConstantKind::SaveDate`
///   (`{{file:save_date}}`) and `FileConstantKind::SheetName` (`{{file:sheet_name}}`, `R40.70` / `CE-B19`).
/// - Optional `ArchiveManifest::template_metadata` (`TemplateMetadata`) on `.cbtemplate`
///   archives (`R40.61` / `CE-B01`).
///
/// Legacy v0..=v18 documents and archives migrate forward cleanly without altering existing tokens
/// or fields, and deserialize with `template_metadata: None`.
fn migrate_v18_to_v19(value: &mut serde_json::Value) -> Result<(), FormatError> {
    if let Some(obj) = value.as_object_mut() {
        obj.insert(String::from("schema_version"), serde_json::Value::from(19_u32));
        backfill_top_level_fields(obj);
    }
    Ok(())
}

fn migrate_v13_to_v14(value: &mut serde_json::Value) -> Result<(), FormatError> {
    migrate_result_sheet_step(value, 14);
    if let Some(graph_sheets) = value.get_mut("graph_sheets").and_then(serde_json::Value::as_array_mut) {
        for gs in graph_sheets {
            let Some(spec) = gs.get_mut("spec").and_then(serde_json::Value::as_object_mut) else {
                continue;
            };
            // v14 turned automatic dense-scatter rasterization on for a missing threshold; keep older
            // figures fully vector (`0` disables it).
            let threshold = spec.entry(String::from("rasterize_dense_scatter_threshold")).or_insert(serde_json::Value::Null);
            if threshold.is_null() {
                *threshold = serde_json::Value::from(0_u32);
            }
            if let Some(series_arr) = spec.get_mut("series").and_then(serde_json::Value::as_array_mut) {
                for (idx, series) in series_arr.iter_mut().enumerate() {
                    let Some(s_obj) = series.as_object_mut() else {
                        continue;
                    };
                    if let Some(eb) = s_obj.get_mut("y_error_bars") {
                        strip_legacy_error_bar_sentinels(eb);
                    }
                    if let Some(eb) = s_obj.get_mut("x_error_bars") {
                        strip_legacy_error_bar_sentinels(eb);
                    }
                    let slot = s_obj.get("palette_slot").and_then(serde_json::Value::as_u64).and_then(|v| usize::try_from(v).ok()).unwrap_or(idx);
                    let default_shape = serde_json::to_value(curvebook_doc::default_marker_shape(slot)).ok();
                    let mut marker_shape = false;
                    let mut marker_size_pt = false;
                    let mut marker_stroke_width_pt = false;
                    let mut line_stroke_width_pt = false;
                    if let Some(gdo_obj) = s_obj.get("gdo").and_then(serde_json::Value::as_object) {
                        let marker_val = gdo_obj
                            .get("ScatterAndLine")
                            .and_then(|v| v.get("marker"))
                            .or_else(|| gdo_obj.get("AlignedDotPlot").and_then(|v| v.get("marker")))
                            .or_else(|| gdo_obj.get("Raincloud").and_then(|v| v.get("marker")))
                            .or_else(|| gdo_obj.get("BeforeAfterLines").and_then(|v| v.get("marker")));
                        if let Some(m) = marker_val.and_then(serde_json::Value::as_object) {
                            if let Some(def) = &default_shape
                                && m.get("shape").is_some_and(|sh| sh != def)
                            {
                                marker_shape = true;
                            }
                            if m.get("size_pt").and_then(serde_json::Value::as_f64).is_some_and(|v| (v - 5.0).abs() > 1e-9) {
                                marker_size_pt = true;
                            }
                            if m.get("stroke_width_pt").and_then(serde_json::Value::as_f64).is_some_and(|v| (v - 1.0).abs() > 1e-9) {
                                marker_stroke_width_pt = true;
                            }
                        }
                        if let Some(w) = gdo_obj
                            .get("ScatterAndLine")
                            .and_then(|v| v.get("line"))
                            .and_then(|v| v.get("stroke_width_pt"))
                            .and_then(serde_json::Value::as_f64)
                            && (w - 1.5).abs() > 1e-9
                        {
                            line_stroke_width_pt = true;
                        }
                    }
                    if marker_shape || marker_size_pt || marker_stroke_width_pt || line_stroke_width_pt {
                        let mut flags = serde_json::Map::new();
                        if marker_shape {
                            flags.insert(String::from("marker_shape"), serde_json::Value::Bool(true));
                        }
                        if marker_size_pt {
                            flags.insert(String::from("marker_size_pt"), serde_json::Value::Bool(true));
                        }
                        if marker_stroke_width_pt {
                            flags.insert(String::from("marker_stroke_width_pt"), serde_json::Value::Bool(true));
                        }
                        if line_stroke_width_pt {
                            flags.insert(String::from("line_stroke_width_pt"), serde_json::Value::Bool(true));
                        }
                        s_obj.insert(String::from("style_overrides"), serde_json::Value::Object(flags));
                    }
                }
            }
            if let Some(mv_eb) = spec
                .get_mut("multivariate")
                .and_then(|v| v.get_mut("plot_mode"))
                .and_then(|v| v.get_mut("CategoricalSummary"))
                .and_then(|v| v.get_mut("y_error_bars"))
            {
                strip_legacy_error_bar_sentinels(mv_eb);
            }
            if let Some(cmps) = spec.get_mut("comparisons").and_then(serde_json::Value::as_array_mut) {
                for cmp in cmps {
                    if let Some(obj) = cmp.as_object_mut()
                        && obj.get("bracket_step_pt").and_then(serde_json::Value::as_f64).is_some_and(|v| (v - 12.0).abs() <= 1e-9)
                    {
                        obj.remove("bracket_step_pt");
                    }
                }
            }
            if let Some(cld) = spec.get_mut("compact_letter_display").and_then(serde_json::Value::as_object_mut)
                && cld.get("offset_pt").and_then(serde_json::Value::as_f64).is_some_and(|v| (v - 6.0).abs() <= 1e-9)
            {
                cld.remove("offset_pt");
            }
        }
    }
    if let Some(layout_sheets) = value.get_mut("layout_sheets").and_then(serde_json::Value::as_array_mut) {
        for ls in layout_sheets {
            if let Some(pg) = ls.get_mut("spec").and_then(|s| s.get_mut("protrusion_grid")).and_then(serde_json::Value::as_object_mut) {
                if pg.get("col_gap_pt").and_then(serde_json::Value::as_f64).is_some_and(|v| (v - 12.0).abs() <= 1e-9) {
                    pg.remove("col_gap_pt");
                }
                if pg.get("row_gap_pt").and_then(serde_json::Value::as_f64).is_some_and(|v| (v - 12.0).abs() <= 1e-9) {
                    pg.remove("row_gap_pt");
                }
            }
        }
    }
    Ok(())
}

fn materialize_legacy_error_bar_small_n(eb: &mut serde_json::Value) {
    if let Some(eb_obj) = eb.as_object_mut() {
        eb_obj.entry(String::from("small_n")).or_insert_with(|| serde_json::Value::String(String::from("Show")));
    }
}

fn migrate_v11_to_v12(value: &mut serde_json::Value) -> Result<(), FormatError> {
    migrate_result_sheet_step(value, 12);
    if let Some(graph_sheets) = value.get_mut("graph_sheets").and_then(serde_json::Value::as_array_mut) {
        for gs in graph_sheets {
            let sheet_title = gs.get("title").and_then(serde_json::Value::as_str).map(str::to_owned);
            if let Some(spec) = gs.get_mut("spec").and_then(serde_json::Value::as_object_mut) {
                spec.entry(String::from("figure_style")).or_insert_with(|| serde_json::json!({ "profile": "UnifiedV1" }));
                if spec.get("canvas_size_pt").is_none_or(serde_json::Value::is_null) {
                    spec.insert(String::from("canvas_size_pt"), serde_json::json!({ "width": 360.0, "height": 260.0 }));
                }
                if spec.get("title").is_none_or(serde_json::Value::is_null)
                    && let Some(title) = sheet_title.as_deref()
                    && !title.is_empty()
                {
                    spec.insert(String::from("title"), serde_json::Value::String(title.to_owned()));
                }
                if spec.get("title").and_then(serde_json::Value::as_str).is_some_and(|t| !t.trim().is_empty()) {
                    spec.entry(String::from("custom_title")).or_insert(serde_json::Value::Bool(true));
                }
                if let Some(series_arr) = spec.get_mut("series").and_then(serde_json::Value::as_array_mut) {
                    for series in series_arr {
                        if let Some(s_obj) = series.as_object_mut() {
                            if let Some(eb) = s_obj.get_mut("y_error_bars") {
                                materialize_legacy_error_bar_small_n(eb);
                            }
                            if let Some(eb) = s_obj.get_mut("x_error_bars") {
                                materialize_legacy_error_bar_small_n(eb);
                            }
                        }
                    }
                }
                if let Some(mv_eb) = spec
                    .get_mut("multivariate")
                    .and_then(|v| v.get_mut("plot_mode"))
                    .and_then(|v| v.get_mut("CategoricalSummary"))
                    .and_then(|v| v.get_mut("y_error_bars"))
                {
                    materialize_legacy_error_bar_small_n(mv_eb);
                }
            }
        }
    }
    if let Some(layout_sheets) = value.get_mut("layout_sheets").and_then(serde_json::Value::as_array_mut) {
        for ls in layout_sheets {
            if let Some(spec) = ls.get_mut("spec").and_then(serde_json::Value::as_object_mut) {
                spec.entry(String::from("style_profile")).or_insert_with(|| serde_json::Value::String(String::from("UnifiedV1")));
            }
        }
    }
    Ok(())
}

fn migrate_v10_to_v11(value: &mut serde_json::Value) -> Result<(), FormatError> {
    migrate_result_sheet_step(value, 11);
    if let Some(result_sheets) = value.get_mut("result_sheets").and_then(serde_json::Value::as_array_mut) {
        for res in result_sheets {
            if let Some(analysis) = res.get_mut("analysis").and_then(serde_json::Value::as_object_mut) {
                analysis.entry(String::from("show_significance_stars")).or_insert(serde_json::Value::Bool(true));
            }
        }
    }
    if let Some(graph_sheets) = value.get_mut("graph_sheets").and_then(serde_json::Value::as_array_mut) {
        for gs in graph_sheets {
            if let Some(comparisons) = gs.get_mut("spec").and_then(|s| s.get_mut("comparisons")).and_then(serde_json::Value::as_array_mut) {
                for cmp in comparisons {
                    if let Some(cmp_obj) = cmp.as_object_mut() {
                        cmp_obj.entry(String::from("label_mode")).or_insert_with(|| serde_json::Value::String(String::from("SummaryStars")));
                    }
                }
            }
        }
    }
    Ok(())
}

fn migrate_v9_to_v10(value: &mut serde_json::Value) -> Result<(), FormatError> {
    migrate_result_sheet_step(value, 10);
    if let Some(graphs) = value.get_mut("graph_sheets").and_then(serde_json::Value::as_array_mut) {
        for gs in graphs {
            if let Some(spec) = gs.get_mut("spec").and_then(serde_json::Value::as_object_mut)
                && spec.get("estimation_paired_lines").and_then(serde_json::Value::as_bool) == Some(true)
                && !spec.contains_key("estimation")
            {
                spec.insert(String::from("estimation"), serde_json::json!({ "paired_lines": true }));
            }
        }
    }
    let mut legacy_links = Vec::new();
    if let Some(data_sheets) = value.get("data_sheets").and_then(serde_json::Value::as_array) {
        for ds in data_sheets {
            let Some(sheet_id) = ds.get("id").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let Some(regions) = ds.get("linked_regions").and_then(serde_json::Value::as_array) else {
                continue;
            };
            for region in regions {
                let missing_footprint = region.get("owned_cells").is_none_or(serde_json::Value::is_null);
                if missing_footprint && let Some(region_id) = region.get("id").and_then(serde_json::Value::as_str) {
                    legacy_links.push(serde_json::json!({
                        "sheet_id": sheet_id,
                        "region_id": region_id,
                    }));
                }
            }
        }
    }
    if !legacy_links.is_empty()
        && let Some(obj) = value.as_object_mut()
    {
        obj.insert(String::from("legacy_unverified_links"), serde_json::Value::Array(legacy_links));
    }
    Ok(())
}

fn migrate_v7_to_v8(value: &mut serde_json::Value) -> Result<(), FormatError> {
    migrate_result_sheet_step(value, 8);
    if let Some(data_sheets) = value.get_mut("data_sheets").and_then(serde_json::Value::as_array_mut) {
        for ds in data_sheets {
            backfill_data_sheet_defaults(ds);
        }
    }
    Ok(())
}

fn migrate_v8_to_v9(value: &mut serde_json::Value) -> Result<(), FormatError> {
    migrate_result_sheet_step(value, 9);
    if let Some(result_sheets) = value.get_mut("result_sheets").and_then(serde_json::Value::as_array_mut) {
        for res in result_sheets {
            migrate_v8_result_sheet_to_v9(res);
        }
    }
    if let Some(data_sheets) = value.get_mut("data_sheets").and_then(serde_json::Value::as_array_mut) {
        for ds in data_sheets {
            backfill_data_sheet_defaults(ds);
            migrate_v8_data_sheet_json_to_v9(ds);
        }
    }
    Ok(())
}

pub(super) fn migrate_v8_streamed_data_sheets(data_sheets: &mut [DataSheet], warnings: &mut Vec<String>) {
    for ds in data_sheets {
        if let curvebook_doc::TableArchetype::MultipleVariables(mv) = &mut ds.archetype {
            for var in &mut mv.variables {
                if let curvebook_doc::VariableSource::Calculated { formula } = &mut var.source {
                    let (rewritten, advisories) = migrate_v8_formula_str(formula);
                    *formula = rewritten;
                    warnings.extend(advisories);
                }
            }
        }
    }
}

fn migrate_v8_data_sheet_json_to_v9(ds: &mut serde_json::Value) {
    let Some(mv) = ds.get_mut("archetype").and_then(|a| a.get_mut("MultipleVariables")).and_then(serde_json::Value::as_object_mut) else {
        return;
    };
    let Some(variables) = mv.get_mut("variables").and_then(serde_json::Value::as_array_mut) else {
        return;
    };
    for var in variables {
        if let Some(calc) = var.get_mut("source").and_then(|s| s.get_mut("Calculated")).and_then(serde_json::Value::as_object_mut)
            && let Some(formula) = calc.get("formula").and_then(serde_json::Value::as_str)
        {
            let (rewritten, _) = migrate_v8_formula_str(formula);
            calc.insert(String::from("formula"), serde_json::Value::String(rewritten));
        }
    }
}

fn push_migration_checklist_item(res_obj: &mut serde_json::Map<String, serde_json::Value>, status: &str, assumption: &str, explanation: String) {
    let checklist = res_obj.entry(String::from("checklist")).or_insert_with(|| serde_json::Value::Array(Vec::new()));
    if let Some(arr) = checklist.as_array_mut() {
        arr.push(serde_json::json!({
            "assumption": assumption,
            "status": status,
            "diagnostic_metric": serde_json::Value::Null,
            "explanation": explanation,
        }));
    }
}

fn map_rule_numeric_values(rule_obj: &mut serde_json::Map<String, serde_json::Value>, mut f: impl FnMut(f64) -> Option<f64>) {
    for key in ["initial_override", "lower_bound", "upper_bound"] {
        if let Some(v) = rule_obj.get(key).and_then(serde_json::Value::as_f64) {
            match f(v).filter(|x| x.is_finite()) {
                Some(mapped) => {
                    rule_obj.insert(String::from(key), serde_json::Value::from(mapped));
                }
                None => {
                    rule_obj.insert(String::from(key), serde_json::Value::Null);
                }
            }
        }
    }
    if let Some(scope_obj) = rule_obj.get_mut("scope").and_then(serde_json::Value::as_object_mut) {
        if let Some(v) = scope_obj.get("Constant").and_then(serde_json::Value::as_f64)
            && let Some(mapped) = f(v).filter(|x| x.is_finite())
        {
            scope_obj.insert(String::from("Constant"), serde_json::Value::from(mapped));
        }
        if let Some(pairs) = scope_obj.get_mut("PerDatasetConstant").and_then(serde_json::Value::as_array_mut) {
            for pair in pairs {
                if let Some(arr) = pair.as_array_mut()
                    && arr.len() == 2
                    && let Some(val_slot) = arr.get_mut(1)
                    && let Some(v) = val_slot.as_f64()
                    && let Some(mapped) = f(v).filter(|x| x.is_finite())
                {
                    *val_slot = serde_json::Value::from(mapped);
                }
            }
        }
    }
}

fn invert_positive_rule_values(rule_obj: &mut serde_json::Map<String, serde_json::Value>) {
    map_rule_numeric_values(rule_obj, |v| (v > 0.0).then_some(1.0 / v));
    let new_hi = rule_obj.get("lower_bound").and_then(serde_json::Value::as_f64).map_or(serde_json::Value::Null, serde_json::Value::from);
    let new_lo = rule_obj.get("upper_bound").and_then(serde_json::Value::as_f64).map_or(serde_json::Value::Null, serde_json::Value::from);
    rule_obj.insert(String::from("lower_bound"), new_lo);
    rule_obj.insert(String::from("upper_bound"), new_hi);
}

fn migrate_v8_formula_field(obj: &mut serde_json::Map<String, serde_json::Value>, key: &str, notes: &mut Vec<(&'static str, &'static str, String)>) {
    if let Some(f) = obj.get(key).and_then(serde_json::Value::as_str) {
        let (rewritten, advisories) = migrate_v8_formula_str(f);
        obj.insert(String::from(key), serde_json::Value::String(rewritten));
        for msg in advisories {
            notes.push(("Warn", "Schema v8 to v9 formula migration", msg));
        }
    }
}

fn rename_param_rule(fit: &mut serde_json::Map<String, serde_json::Value>, from: &str, to: &str) {
    if let Some(rules) = fit.get_mut("parameter_rules").and_then(serde_json::Value::as_array_mut) {
        for rule in rules {
            if let Some(r_obj) = rule.as_object_mut()
                && r_obj.get("name").and_then(serde_json::Value::as_str) == Some(from)
            {
                r_obj.insert(String::from("name"), serde_json::Value::String(String::from(to)));
            }
        }
    }
}

fn remap_v8_alt_equation_id(eq_id: &str) -> Option<&'static str> {
    match eq_id {
        "sine_wave" => Some("classic_sine_wave"),
        "association_kinetics_one_conc" => Some("classic_one_phase_association"),
        "operational_model_agonist" => Some("operational_model_depletion_log"),
        "operational_model_agonist_conc" => Some("operational_model_depletion_conc"),
        _ => None,
    }
}

fn migrate_v8_result_sheet_to_v9(res: &mut serde_json::Value) {
    let Some(res_obj) = res.as_object_mut() else {
        return;
    };
    let mut notes: Vec<(&'static str, &'static str, String)> = Vec::new();

    if let Some(kind) = res_obj.get_mut("analysis").and_then(|a| a.get_mut("kind")).and_then(serde_json::Value::as_object_mut) {
        // D-5 & D-7: Transform analysis migrations (RemoveBaseline retention + legacy v8 formulas).
        if let Some(tx) = kind.get_mut("Transform").and_then(serde_json::Value::as_object_mut) {
            if let Some(rb) = tx.get_mut("RemoveBaseline").and_then(serde_json::Value::as_object_mut) {
                rb.entry(String::from("retain_unselected_columns")).or_insert(serde_json::Value::Bool(true));
            }
            if let Some(st) = tx.get_mut("SelectAndTransform").and_then(serde_json::Value::as_object_mut) {
                migrate_v8_formula_field(st, "filter_formula", &mut notes);
                if let Some(derived) = st.get_mut("derived_columns").and_then(serde_json::Value::as_array_mut) {
                    for col in derived {
                        if let Some(col_obj) = col.as_object_mut() {
                            migrate_v8_formula_field(col_obj, "formula", &mut notes);
                        }
                    }
                }
            }
            if let Some(math) = tx.get_mut("Math").and_then(serde_json::Value::as_object_mut) {
                for axis_key in ["x_transform", "y_transform"] {
                    if let Some(custom_obj) = math.get_mut(axis_key).and_then(serde_json::Value::as_object_mut) {
                        migrate_v8_formula_field(custom_obj, "CustomExpression", &mut notes);
                    }
                }
            }
        }

        // C-5 & C-6: Built-in nonlinear regression equation reparameterizations between schema v8 and v9.
        if let Some(fit) = kind.get_mut("NonlinearRegression").and_then(serde_json::Value::as_object_mut)
            && fit.get("custom_dsl").is_none_or(serde_json::Value::is_null)
        {
            migrate_v8_nonlinear_fit_to_v9(fit, &mut notes);
        }
    }

    for (status, assumption, explanation) in notes {
        push_migration_checklist_item(res_obj, status, assumption, explanation);
    }
}

fn migrate_v8_nonlinear_fit_to_v9(fit: &mut serde_json::Map<String, serde_json::Value>, notes: &mut Vec<(&'static str, &'static str, String)>) {
    // Remap competing alternative_equation_id references where a classic v8 equivalent exists.
    if let Some(cmp_obj) = fit.get_mut("comparison").and_then(serde_json::Value::as_object_mut) {
        for variant_val in cmp_obj.values_mut() {
            if let Some(inner) = variant_val.as_object_mut()
                && let Some(alt_id) = inner.get("alternative_equation_id").and_then(serde_json::Value::as_str)
                && let Some(mapped) = remap_v8_alt_equation_id(alt_id)
            {
                inner.insert(String::from("alternative_equation_id"), serde_json::Value::String(String::from(mapped)));
            }
        }
    }
    if let Some(q_obj) = fit.get_mut("comparison_question").and_then(|q| q.get_mut("AlternativeEquation")).and_then(serde_json::Value::as_object_mut)
        && let Some(alt_id) = q_obj.get("alternative_equation_id").and_then(serde_json::Value::as_str)
        && let Some(mapped) = remap_v8_alt_equation_id(alt_id)
    {
        q_obj.insert(String::from("alternative_equation_id"), serde_json::Value::String(String::from(mapped)));
    }

    let Some(eq_id) = fit.get("equation_id").and_then(serde_json::Value::as_str).map(str::to_owned) else {
        return;
    };

    if !migrate_v8_curve_equation_to_v9(fit, eq_id.as_str(), notes) {
        migrate_v8_pharma_equation_to_v9(fit, eq_id.as_str(), notes);
    }
}

fn migrate_v8_curve_equation_to_v9(
    fit: &mut serde_json::Map<String, serde_json::Value>,
    eq_id: &str,
    notes: &mut Vec<(&'static str, &'static str, String)>,
) -> bool {
    match eq_id {
        // C-5: Lorentzian Width changed from FWHM (v8) to HWHM (v9).
        "lorentzian" => {
            if let Some(rules) = fit.get_mut("parameter_rules").and_then(serde_json::Value::as_array_mut) {
                for rule in rules {
                    if let Some(r_obj) = rule.as_object_mut()
                        && r_obj.get("name").and_then(serde_json::Value::as_str) == Some("Width")
                    {
                        map_rule_numeric_values(r_obj, |v| Some(0.5 * v));
                    }
                }
            }
            notes.push((
                "Warn",
                "Schema v8 to v9 equation migration (lorentzian)",
                String::from(
                    "Migrated v8 Lorentzian `Width` parameter rules from FWHM to v9 HWHM (scaled by 0.5). Re-run the fit to refresh cached parameter estimates.",
                ),
            ));
            true
        }
        // C-5: v8 sine_wave (Frequency parameterization) maps losslessly to classic_sine_wave.
        "sine_wave" => {
            fit.insert(String::from("equation_id"), serde_json::Value::String(String::from("classic_sine_wave")));
            notes.push((
                "Info",
                "Schema v8 to v9 equation migration (sine_wave)",
                String::from(
                    "Remapped v8 `sine_wave` (frequency parameterization) to `classic_sine_wave` to preserve exact v8 parameter rules and model semantics.",
                ),
            ));
            true
        }
        // C-5: damped_sine_wave changed from (Frequency, Baseline) to Wavelength = 1/Frequency without Baseline.
        "damped_sine_wave" => {
            let mut dropped_baseline = false;
            if let Some(rules) = fit.get_mut("parameter_rules").and_then(serde_json::Value::as_array_mut) {
                rules.retain_mut(|rule| {
                    let Some(r_obj) = rule.as_object_mut() else {
                        return true;
                    };
                    match r_obj.get("name").and_then(serde_json::Value::as_str) {
                        Some("Frequency") => {
                            r_obj.insert(String::from("name"), serde_json::Value::String(String::from("Wavelength")));
                            invert_positive_rule_values(r_obj);
                            true
                        }
                        Some("Baseline") => {
                            dropped_baseline = true;
                            false
                        }
                        _ => true,
                    }
                });
            }
            let extra = if dropped_baseline { " Dropped obsolete `Baseline` parameter rule." } else { "" };
            notes.push((
                "Warn",
                "Schema v8 to v9 equation migration (damped_sine_wave)",
                format!(
                    "Migrated v8 `damped_sine_wave` `Frequency` rules to v9 `Wavelength = 1 / Frequency` (v9 omits the additive `Baseline` offset).{extra} Re-run the fit to refresh estimates."
                ),
            ));
            true
        }
        // C-5: sinc_wave changed from (Amplitude, Center, Width, Baseline) to (Amplitude, Wavelength = 2*pi*Width).
        "sinc_wave" => {
            let mut dropped_params: Vec<&'static str> = Vec::new();
            if let Some(rules) = fit.get_mut("parameter_rules").and_then(serde_json::Value::as_array_mut) {
                rules.retain_mut(|rule| {
                    let Some(r_obj) = rule.as_object_mut() else {
                        return true;
                    };
                    match r_obj.get("name").and_then(serde_json::Value::as_str) {
                        Some("Width") => {
                            r_obj.insert(String::from("name"), serde_json::Value::String(String::from("Wavelength")));
                            map_rule_numeric_values(r_obj, |v| (v > 0.0).then_some(2.0 * std::f64::consts::PI * v));
                            true
                        }
                        Some("Center") => {
                            dropped_params.push("Center");
                            false
                        }
                        Some("Baseline") => {
                            dropped_params.push("Baseline");
                            false
                        }
                        _ => true,
                    }
                });
            }
            let extra = if dropped_params.is_empty() {
                String::new()
            } else {
                format!(" Dropped obsolete parameter rule(s): {}.", dropped_params.join(", "))
            };
            notes.push((
                "Warn",
                "Schema v8 to v9 equation migration (sinc_wave)",
                format!(
                    "Migrated v8 `sinc_wave` `Width` rules to v9 `Wavelength = 2*pi*Width` (v9 centers the sinc peak at X = 0 with zero baseline).{extra} Re-run the fit to refresh estimates."
                ),
            ));
            true
        }
        _ => false,
    }
}

fn migrate_v8_pharma_equation_to_v9(
    fit: &mut serde_json::Map<String, serde_json::Value>,
    eq_id: &str,
    notes: &mut Vec<(&'static str, &'static str, String)>,
) {
    match eq_id {
        // C-6: 5PL Richards renamed LogXb -> LogEC50.
        "log_agonist_vs_response_5pl" => {
            rename_param_rule(fit, "LogXb", "LogEC50");
            notes.push((
                "Warn",
                "Schema v8 to v9 equation migration (log_agonist_vs_response_5pl)",
                String::from(
                    "Renamed v8 `LogXb` parameter rule to v9 `LogEC50` on `log_agonist_vs_response_5pl`; re-run the fit to refresh half-maximal potency estimates.",
                ),
            ));
        }
        // C-6: Allosteric EC50 shift changed linear (Kb, alpha) -> log10 (LogKB, Logalpha).
        "allosteric_ec50_shift" => {
            if let Some(rules) = fit.get_mut("parameter_rules").and_then(serde_json::Value::as_array_mut) {
                for rule in rules {
                    if let Some(r_obj) = rule.as_object_mut() {
                        match r_obj.get("name").and_then(serde_json::Value::as_str) {
                            Some("Kb") => {
                                r_obj.insert(String::from("name"), serde_json::Value::String(String::from("LogKB")));
                                map_rule_numeric_values(r_obj, |v| (v > 0.0).then(|| v.log10()));
                            }
                            Some("alpha") => {
                                r_obj.insert(String::from("name"), serde_json::Value::String(String::from("Logalpha")));
                                map_rule_numeric_values(r_obj, |v| (v > 0.0).then(|| v.log10()));
                            }
                            _ => {}
                        }
                    }
                }
            }
            notes.push((
                "Warn",
                "Schema v8 to v9 equation migration (allosteric_ec50_shift)",
                String::from(
                    "Migrated v8 `allosteric_ec50_shift` parameter rules `Kb -> LogKB` and `alpha -> Logalpha` via log10 transformation; re-run the fit to refresh estimates.",
                ),
            ));
        }
        // C-6: Two-site Ki renamed LogKi_1/2, HotConc_nM, and split HotKd_nM into HotKdNMHi + HotKdNMLo.
        "two_sites_fit_ki" => {
            if let Some(rules) = fit.get_mut("parameter_rules").and_then(serde_json::Value::as_array_mut) {
                let mut duplicated_kd_lo: Vec<serde_json::Value> = Vec::new();
                for rule in rules.iter_mut() {
                    if let Some(r_obj) = rule.as_object_mut() {
                        match r_obj.get("name").and_then(serde_json::Value::as_str) {
                            Some("LogKi_1") => {
                                r_obj.insert(String::from("name"), serde_json::Value::String(String::from("LogKiHi")));
                            }
                            Some("LogKi_2") => {
                                r_obj.insert(String::from("name"), serde_json::Value::String(String::from("LogKiLo")));
                            }
                            Some("HotConc_nM") => {
                                r_obj.insert(String::from("name"), serde_json::Value::String(String::from("HotNM")));
                            }
                            Some("HotKd_nM") => {
                                r_obj.insert(String::from("name"), serde_json::Value::String(String::from("HotKdNMHi")));
                                let mut lo_clone = r_obj.clone();
                                lo_clone.insert(String::from("name"), serde_json::Value::String(String::from("HotKdNMLo")));
                                duplicated_kd_lo.push(serde_json::Value::Object(lo_clone));
                            }
                            _ => {}
                        }
                    }
                }
                rules.extend(duplicated_kd_lo);
            }
            notes.push((
                "Info",
                "Schema v8 to v9 equation migration (two_sites_fit_ki)",
                String::from(
                    "Migrated v8 `two_sites_fit_ki` parameter rules (`LogKi_1/2 -> LogKiHi/LogKiLo`, `HotConc_nM -> HotNM`, `HotKd_nM -> HotKdNMHi & HotKdNMLo`).",
                ),
            ));
        }
        // C-6: v8 association_kinetics_one_conc (Ymax, Kobs) maps losslessly to classic_one_phase_association (Ymax, K).
        "association_kinetics_one_conc" => {
            fit.insert(String::from("equation_id"), serde_json::Value::String(String::from("classic_one_phase_association")));
            rename_param_rule(fit, "Kobs", "K");
            notes.push((
                "Info",
                "Schema v8 to v9 equation migration (association_kinetics_one_conc)",
                String::from(
                    "Remapped v8 `association_kinetics_one_conc` (`Ymax`, `Kobs`) to `classic_one_phase_association` (`Ymax`, `K`) to preserve exact v8 kinetics semantics.",
                ),
            ));
        }
        // C-6: v8 5-parameter operational_model_agonist[_conc] maps to operational_model_depletion_{log,conc} with Emax -> EffectMax.
        "operational_model_agonist" | "operational_model_agonist_conc" => {
            let target_id = if eq_id == "operational_model_agonist" { "operational_model_depletion_log" } else { "operational_model_depletion_conc" };
            fit.insert(String::from("equation_id"), serde_json::Value::String(String::from(target_id)));
            rename_param_rule(fit, "Emax", "EffectMax");
            notes.push((
                "Info",
                "Schema v8 to v9 equation migration (operational_model_agonist)",
                format!(
                    "Remapped v8 5-parameter `{eq_id}` (`Emax -> EffectMax`) to `{target_id}` to preserve single-curve operational model semantics."
                ),
            ));
        }
        _ => {}
    }
}

fn scan_delimited_token(bytes: &[u8], start: usize, close: u8) -> usize {
    let len = bytes.len();
    let mut i = start + 1;
    while let Some(&ch) = bytes.get(i) {
        if ch == b'\\' && i + 1 < len {
            i += 2;
            continue;
        }
        i += 1;
        if ch == close {
            break;
        }
    }
    i
}

/// Token-aware rewriter migrating schema-v8 formula expressions to schema-v9 semantics:
/// - `log(` -> `ln(` (v8 `log()` was natural logarithm; v9 `log()` is base-10)
/// - `int(` -> `floor(` (v8 `int()` was floor; v9 `int()` truncates toward zero)
///
/// String literals (`"..."`, `'...'`) and bracketed column identifiers (`[...]`) are preserved verbatim.
fn migrate_v8_formula_str(formula: &str) -> (String, Vec<String>) {
    let bytes = formula.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut advisories: Vec<String> = Vec::new();
    let mut saw_count_adv = false;
    let mut saw_order_by_adv = false;
    let mut i = 0_usize;

    while let Some(&b) = bytes.get(i) {
        // Preserve string literals and bracketed identifiers verbatim.
        if b == b'"' || b == b'\'' || b == b'[' {
            let close = if b == b'[' { b']' } else { b };
            let end = scan_delimited_token(bytes, i, close);
            if let Some(seg) = formula.get(i..end) {
                out.push_str(seg);
            }
            i = end;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            let prev_is_ident = start
                .checked_sub(1)
                .and_then(|idx| bytes.get(idx))
                .is_some_and(|&pb| pb.is_ascii_alphanumeric() || pb == b'_' || pb == b'.' || pb == b'$');
            i += 1;
            while bytes.get(i).is_some_and(|&cb| cb.is_ascii_alphanumeric() || cb == b'_') {
                i += 1;
            }
            let ident = formula.get(start..i).unwrap_or("");
            let mut look = i;
            while bytes.get(look).is_some_and(u8::is_ascii_whitespace) {
                look += 1;
            }
            let followed_by_paren = bytes.get(look) == Some(&b'(');
            if !prev_is_ident && followed_by_paren {
                if ident.eq_ignore_ascii_case("log") {
                    out.push_str("ln");
                    continue;
                }
                if ident.eq_ignore_ascii_case("int") {
                    out.push_str("floor");
                    continue;
                }
                if ident.eq_ignore_ascii_case("count") && !saw_count_adv {
                    saw_count_adv = true;
                    advisories.push(String::from(
                        "Legacy v8 formula uses `COUNT(...)`; in v9 `COUNT` counts finite numbers only (use `COUNTA(...)` to count non-empty text cells).",
                    ));
                }
            } else if !prev_is_ident && ident.eq_ignore_ascii_case("order") && !saw_order_by_adv {
                // Check if followed by `BY` without a later `ROWS` framing keyword.
                let rest = formula.get(look..).map_or("", str::trim_start);
                if rest.as_bytes().get(..2).is_some_and(|pair| pair.eq_ignore_ascii_case(b"by"))
                    && rest.as_bytes().get(2).is_none_or(|c| !c.is_ascii_alphanumeric() && *c != b'_')
                    && !formula.to_ascii_lowercase().contains("rows")
                {
                    saw_order_by_adv = true;
                    advisories.push(String::from(
                        "Legacy v8 formula uses `ORDER BY` without an explicit `ROWS` frame; v9 evaluates unframed `ORDER BY` windows over the full partition.",
                    ));
                }
            }
            out.push_str(ident);
            continue;
        }
        // Advance one UTF-8 character safely.
        if let Some(ch) = formula.get(i..).and_then(|s| s.chars().next()) {
            out.push(ch);
            i += ch.len_utf8();
        } else {
            break;
        }
    }

    (out, advisories)
}

fn set_default_arrays(obj: &mut serde_json::Map<String, serde_json::Value>, keys: &[&str]) {
    for &key in keys {
        obj.entry(String::from(key)).or_insert_with(|| serde_json::Value::Array(Vec::new()));
    }
}

fn set_default_nulls(obj: &mut serde_json::Map<String, serde_json::Value>, keys: &[&str]) {
    for &key in keys {
        obj.entry(String::from(key)).or_insert(serde_json::Value::Null);
    }
}

fn set_default_bools(obj: &mut serde_json::Map<String, serde_json::Value>, keys: &[&str], value: bool) {
    for &key in keys {
        obj.entry(String::from(key)).or_insert(serde_json::Value::Bool(value));
    }
}

fn set_default_str(obj: &mut serde_json::Map<String, serde_json::Value>, key: &str, value: &str) {
    obj.entry(String::from(key)).or_insert_with(|| serde_json::Value::String(String::from(value)));
}

pub(super) fn backfill_top_level_fields(obj: &mut serde_json::Map<String, serde_json::Value>) {
    set_default_str(obj, "title", "Untitled Project");
    set_default_arrays(obj, &["data_sheets", "info_sheets", "result_sheets", "graph_sheets", "layout_sheets", "checkpoints", "image_assets"]);
    set_default_nulls(obj, &["active_sheet_id", "family_anchor_sheet_id"]);
}

fn backfill_json_array(obj: &mut serde_json::Map<String, serde_json::Value>, key: &str, mut f: impl FnMut(&mut serde_json::Value)) {
    if let Some(items) = obj.get_mut(key).and_then(serde_json::Value::as_array_mut) {
        for item in items {
            f(item);
        }
    }
}

fn backfill_compatible_fields(value: &mut serde_json::Value, bump_schema_version: bool) {
    let Some(obj) = value.as_object_mut() else {
        return;
    };
    if bump_schema_version {
        obj.insert(String::from("schema_version"), serde_json::Value::from(CURRENT_SCHEMA_VERSION));
    } else {
        obj.entry(String::from("schema_version")).or_insert_with(|| serde_json::Value::from(CURRENT_SCHEMA_VERSION));
    }
    backfill_top_level_fields(obj);

    backfill_json_array(obj, "data_sheets", backfill_data_sheet_defaults);
    backfill_json_array(obj, "info_sheets", backfill_info_sheet_defaults);
    backfill_json_array(obj, "result_sheets", |res| {
        backfill_result_sheet_defaults(res);
        if bump_schema_version
            && let Some(res_obj) = res.as_object_mut()
            && let Some(outer_id) = res_obj.get("id").cloned()
            && let Some(analysis) = res_obj.get_mut("analysis").and_then(serde_json::Value::as_object_mut)
        {
            analysis.insert(String::from("id"), outer_id);
        }
    });
    backfill_json_array(obj, "graph_sheets", backfill_graph_sheet_defaults);
    backfill_json_array(obj, "layout_sheets", backfill_layout_sheet_defaults);
}

fn backfill_info_sheet_defaults(info: &mut serde_json::Value) {
    let Some(obj) = info.as_object_mut() else {
        return;
    };
    set_default_arrays(obj, &["linked_data_sheets", "constants", "floating_notes"]);
    set_default_str(obj, "notes_markdown", "");
    set_default_nulls(obj, &["color_tag"]);
}

fn backfill_layout_sheet_defaults(ls: &mut serde_json::Value) {
    let Some(obj) = ls.as_object_mut() else {
        return;
    };
    set_default_arrays(obj, &["floating_notes"]);
    set_default_nulls(obj, &["color_tag"]);
}

fn backfill_data_sheet_defaults(ds: &mut serde_json::Value) {
    let Some(obj) = ds.as_object_mut() else {
        return;
    };
    set_default_bools(obj, &["frozen"], false);
    set_default_nulls(obj, &["info_sheet_id", "color_tag"]);
    set_default_arrays(obj, &["linked_regions", "floating_notes", "exclusion_notes", "plate_well_origins"]);
}

fn backfill_result_sheet_defaults(res: &mut serde_json::Value) {
    let Some(res_obj) = res.as_object_mut() else {
        return;
    };
    set_default_str(res_obj, "status", "UpToDate");
    set_default_bools(res_obj, &["frozen"], false);
    set_default_str(res_obj, "provenance", "Computed");
    set_default_nulls(res_obj, &["analyzable_data", "color_tag"]);
    set_default_arrays(
        res_obj,
        &[
            "tabs",
            "scalars",
            "pairwise_comparisons",
            "fitted_curves",
            "eliminated_outliers",
            "bootstrap_distributions",
            "checklist",
            "floating_notes",
        ],
    );
    let Some(kind) = res_obj.get_mut("analysis").and_then(|a| a.get_mut("kind")).and_then(serde_json::Value::as_object_mut) else {
        return;
    };
    if let Some(fit) = kind.get_mut("LinearRegression").and_then(serde_json::Value::as_object_mut) {
        set_default_nulls(fit, &["x_range_filter", "plot_x_min", "plot_x_max", "plot_segments"]);
    }
    if let Some(fit) = kind.get_mut("NonlinearRegression").and_then(serde_json::Value::as_object_mut) {
        set_default_nulls(fit, &["x_range_filter", "y_range_filter", "plot_x_min", "plot_x_max", "mv_y_column", "flag_r_squared_below"]);
        set_default_arrays(fit, &["mv_group_columns", "mv_x_columns"]);
        set_default_bools(
            fit,
            &["plot_function_only", "homoscedasticity_test", "emit_residuals_tab", "emit_covariance_tab", "identify_unstable_parameters"],
            false,
        );
    }
    if let Some(two_grp) = kind.get_mut("TwoGroupComparison").and_then(serde_json::Value::as_object_mut) {
        set_default_nulls(two_grp, &["mv_group_column", "mv_response_column"]);
    }
    if let Some(km) = kind.get_mut("Survival").and_then(|s| s.get_mut("KaplanMeier")).and_then(serde_json::Value::as_object_mut) {
        set_default_nulls(km, &["mv_time_column", "mv_status_column", "mv_group_column"]);
    }
    for anova_key in ["OneWayAnova", "FactorialAnova"] {
        if let Some(anova) = kind.get_mut(anova_key).and_then(serde_json::Value::as_object_mut) {
            set_default_bools(anova, &["mixed_effects_reml"], false);
            set_default_str(anova, "df_method", "KenwardRoger");
            set_default_str(anova, "residual_covariance", "CompoundSymmetry");
        }
    }
    if let Some(nested) = kind.get_mut("NestedComparison").and_then(serde_json::Value::as_object_mut) {
        set_default_str(nested, "df_method", "KenwardRoger");
    }
    if let Some(levene) = kind.get_mut("LeveneTest").and_then(serde_json::Value::as_object_mut) {
        set_default_str(levene, "center", "Median");
    }
    if let Some(manova) = kind.get_mut("Manova").and_then(serde_json::Value::as_object_mut) {
        set_default_nulls(manova, &["group_column"]);
        set_default_arrays(manova, &["response_columns"]);
    }
    if let Some(cr) = kind.get_mut("CompetingRisks").and_then(serde_json::Value::as_object_mut) {
        set_default_nulls(cr, &["time_column", "status_column", "group_column", "competing_event_code"]);
        cr.entry(String::from("censored_code")).or_insert_with(|| serde_json::json!(0.0));
        cr.entry(String::from("primary_event_code")).or_insert_with(|| serde_json::json!(1.0));
        cr.entry(String::from("gray_rho")).or_insert_with(|| serde_json::json!(0.0));
        set_default_bools(cr, &["log_log_ci"], true);
    }
    if let Some(cmh) = kind.get_mut("CochranMantelHaenszel").and_then(serde_json::Value::as_object_mut) {
        set_default_bools(cmh, &["continuity_correction"], true);
        set_default_nulls(cmh, &["exposure_column", "outcome_column", "stratum_column", "count_column"]);
    }
}

fn backfill_graph_sheet_defaults(gs: &mut serde_json::Value) {
    let _ = normalize_legacy_waffle_in_graph(gs);
    let Some(gs_obj) = gs.as_object_mut() else {
        return;
    };
    set_default_bools(gs_obj, &["initialized"], true);
    set_default_arrays(gs_obj, &["floating_notes"]);
    set_default_nulls(gs_obj, &["color_tag"]);
    let Some(spec) = gs_obj.get_mut("spec").and_then(serde_json::Value::as_object_mut) else {
        return;
    };
    for axis_key in ["x_axis", "y_axis", "y2_axis"] {
        if let Some(axis) = spec.get_mut(axis_key).and_then(serde_json::Value::as_object_mut) {
            set_default_arrays(axis, &["additional_ticks"]);
        }
    }
}
