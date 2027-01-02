//! Document sheet, table dimension/archetype, cell, and mutation invariants.

use curvebook_doc::error::MAX_SHEET_ID_BYTES;
use curvebook_doc::param_spellings::canonical_command_param_alias;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, AxisSegment, Cell, CellCoord, CellExclusionNote, CellValue, CloneDataSheetOptions, ColumnDesignHint, ColumnTable,
    ConstantValue, ContingencyTable, DataSheet, DocError, FloatingNote, GraphKind, GraphSheet, GraphSpec, GroupedTable, HookSource, ImageMimeKind,
    ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, InfoConstant, InfoSheet, JournalWidthPreset, LayoutSheet, LayoutSpec, LevelOrderKind,
    LevelOrderSpec, LinkSource, LinkedDataRegion, MAX_IMAGE_ASSET_BYTES, MAX_IMAGE_DECODED_BYTES, MAX_IMAGE_DECODER_SCRATCH_BYTES,
    MAX_PROJECT_CELL_TEXT_BYTES, MAX_PROJECT_CELLS, MAX_PROJECT_IMAGE_ASSET_BYTES, MAX_PROJECT_IMAGE_ASSETS, MAX_SHEET_CELLS, MAX_SHEETS_PER_PROJECT,
    MAX_TITLE_BYTES, MultipleVariablesTable, NestedTable, PartsOfWholeTable, PlacementMode, PowerAnalysisSpec, PowerEffectSpec,
    PowerOneSidedDirection, PowerTailMode, PowerTestFamily, ProjectDocument, ProjectImageAsset, RectPt, ResultCell, ResultScalarEntry, ResultSheet,
    ResultStatus, ResultTab, ResultTabKind, SequenceProgression, SheetCellRange, SheetId, SubcolumnMode, SummaryPointError, SurvivalTable,
    TableArchetype, VariableColumn, VariableRole, XColumnMode, XyTable, all_analysis_descriptors, project_document_schema,
};

type TestRes = Result<(), Box<dyn std::error::Error>>;

fn make_col_sheet(id: &str, cols: usize, rows: usize) -> Result<DataSheet, DocError> {
    let tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols, rows)?;
    DataSheet::new(id, id, TableArchetype::Column(tbl))
}

#[test]
fn fa_sec02_01_analysis_shorthand_alias_covers_all_families() -> TestRes {
    for glm_kind in [
        "glm",
        "generalized_linear_model",
        "linear_glm",
        "multiple_linear",
        "logistic_glm",
        "multiple_logistic",
        "poisson_glm",
        "multiple_poisson",
        "negbin_glm",
        "negative_binomial_glm",
        "multiple_regression",
        "multiple_linear_regression",
        "logistic_regression",
        "poisson_regression",
        "negative_binomial_regression",
    ] {
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(glm_kind), "response_column"), None, "kind={glm_kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(glm_kind), "target_column"), Some("response_column"), "kind={glm_kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(glm_kind), "predictors"), Some("predictor_columns"), "kind={glm_kind}");
    }

    for mv_kind in [
        "multivariate",
        "pca",
        "principal_components",
        "principal_component_analysis",
        "correlation",
        "correlation_matrix",
        "clustering",
        "kmeans",
        "hierarchical_clustering",
        "multiple_imputation",
        "mice",
    ] {
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(mv_kind), "response_column"), None, "kind={mv_kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(mv_kind), "target_column"), Some("response_column"), "kind={mv_kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(mv_kind), "predictors"), Some("predictor_columns"), "kind={mv_kind}");
    }

    for pstack_kind in ["pvalue_stack", "p_value_stack", "pvaluestack", "pvalues", "stats.pvalue_stack", "stats.pvaluestack"] {
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(pstack_kind), "multiplicity"), Some("method"), "kind={pstack_kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(pstack_kind), "alpha"), Some("threshold"), "kind={pstack_kind}");
    }

    for cox_kind in ["cox", "cox_ph", "cox_proportional_hazards", "coxph"] {
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(cox_kind), "time_column"), None, "kind={cox_kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(cox_kind), "status_column"), None, "kind={cox_kind}");
    }

    for km_kind in ["kaplan_meier", "survival", "log_rank", "logrank", "km"] {
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(km_kind), "time_column"), Some("mv_time_column"), "kind={km_kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(km_kind), "status_column"), Some("mv_status_column"), "kind={km_kind}");
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(km_kind), "group_column"), Some("mv_group_column"), "kind={km_kind}");
    }

    for outlier_kind in ["outlier", "outliers", "outlier_detection", "identify_outliers", "rout", "grubbs"] {
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(outlier_kind), "fdr_q_percent"), Some("q_percent"), "kind={outlier_kind}");
    }

    for sim_kind in ["simulate", "simulate_xy", "transform.simulate", "simulate_data"] {
        assert_eq!(canonical_command_param_alias("analysis.run", &[], Some(sim_kind), "params"), Some("parameters"), "kind={sim_kind}");
    }

    for desc in all_analysis_descriptors() {
        for &sh in desc.shorthands {
            let mapped = canonical_command_param_alias("analysis.run", &[], Some(sh), "threshold");
            if matches!(mapped, None | Some("alpha" | "threshold")) {
                continue;
            }
            return Err(format!("unexpected threshold alias `{mapped:?}` for shorthand `{sh}`").into());
        }
    }
    Ok(())
}

#[test]
fn fa_sec02_02_datasheet_shift_rows_down_updates_exclusions_and_links() -> TestRes {
    let mut ds = make_col_sheet("data-1", 2, 5)?;
    ds.exclusion_notes.push(CellExclusionNote {
        coord: CellCoord::new(0, 0, 0),
        reason_tag: String::from("note0"),
        note: String::from("stay"),
        timestamp_utc: String::from("2026-11-22T00:00:00Z"),
    });
    ds.exclusion_notes.push(CellExclusionNote {
        coord: CellCoord::new(2, 1, 0),
        reason_tag: String::from("note2"),
        note: String::from("shift"),
        timestamp_utc: String::from("2026-11-22T00:00:00Z"),
    });
    ds.add_linked_region(LinkedDataRegion {
        id: String::from("link-1"),
        spec: ImportLinkSpec {
            source: LinkSource::Clipboard,
            filter: ImportFilterSpec::default(),
            placement: ImportPlacementSpec { anchor: CellCoord::new(2, 0, 0), mode: PlacementMode::Overwrite, ..ImportPlacementSpec::default() },
        },
        target_range: SheetCellRange::new(CellCoord::new(2, 0, 0), CellCoord::new(4, 1, 0)),
        provenance_summary: String::from("Clipboard"),
        owned_cells: None,
        source_digest: None,
        record_source_constants: false,
    })?;

    ds.shift_rows_down(1, 3, 5);
    assert_eq!(ds.exclusion_notes[0].coord.row, 0);
    assert_eq!(ds.exclusion_notes[1].coord.row, 5);
    assert_eq!(ds.linked_regions[0].target_range.start.row, 5);
    assert_eq!(ds.linked_regions[0].target_range.end.row, 7);
    assert_eq!(ds.linked_regions[0].spec.placement.anchor.row, 5);

    // start_row >= existing_rows and frozen == true must leave metadata untouched.
    ds.shift_rows_down(5, 2, 5);
    assert_eq!(ds.exclusion_notes[1].coord.row, 5);
    assert_eq!(ds.linked_regions[0].target_range.start.row, 5);

    ds.frozen = true;
    ds.shift_rows_down(0, 2, 10);
    assert_eq!(ds.exclusion_notes[0].coord.row, 0);
    assert_eq!(ds.exclusion_notes[1].coord.row, 5);
    assert_eq!(ds.linked_regions[0].target_range.start.row, 5);
    Ok(())
}

#[test]
fn fa_sec02_03_upstream_dependencies_preserves_self_cycle() -> TestRes {
    let mut doc = ProjectDocument::new("CycleTest")?;
    let ds = make_col_sheet("data-1", 1, 3)?;
    doc.add_data_sheet(ds)?;

    let mut spec = AnalysisSpec::new("self-res", "self-res", AnalysisKind::DescriptiveStats(Default::default()))?;
    spec.kind = AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::Normalize {
        zero_anchor: curvebook_doc::NormalizeAnchor::FixedValue(0.0),
        hundred_anchor: curvebook_doc::NormalizeAnchor::Hooked(HookSource::ResultScalar {
            result_sheet_id: SheetId::new("self-res"),
            parameter_key: String::from("Mean"),
            data_set_index: None,
        }),
        output_percent: true,
        per_data_set: true,
    });
    doc.result_sheets.push(ResultSheet::new(spec)?);

    let deps = doc.upstream_dependencies(&SheetId::new("self-res"));
    assert!(deps.contains(&SheetId::new("self-res")), "self-dependency must remain visible: {deps:?}");
    Ok(())
}

#[test]
fn fa_sec02_04_project_and_image_asset_deserialize_enforce_budgets() -> TestRes {
    // Over MAX_SHEETS_PER_PROJECT rejected on ProjectDocument::Deserialize.
    let doc = ProjectDocument::new("SheetCap")?;
    let mut doc_json = serde_json::to_value(&doc)?;
    let mut info_arr = Vec::with_capacity(MAX_SHEETS_PER_PROJECT + 1);
    for idx in 0..=MAX_SHEETS_PER_PROJECT {
        let sheet = InfoSheet::new_preseeded(format!("info-{idx}"), "Info")?;
        info_arr.push(serde_json::to_value(&sheet)?);
    }
    doc_json["info_sheets"] = serde_json::Value::Array(info_arr);
    assert!(serde_json::from_value::<ProjectDocument>(doc_json).is_err());

    // Cumulative project cell budget (> MAX_PROJECT_CELLS) enforced in add_data_sheet & add_result_sheet.
    let s1 = make_col_sheet("big-1", 250, 105_000)?;
    let s2 = make_col_sheet("big-2", 250, 105_000)?;
    let s3 = make_col_sheet("big-3", 250, 105_000)?;
    let mut cell_doc = ProjectDocument::new("CellsCap")?;
    cell_doc.add_data_sheet(s1)?;
    assert!(matches!(cell_doc.add_data_sheet(s2), Err(DocError::TooManyCells { max, .. }) if max == MAX_PROJECT_CELLS));

    let rspec = AnalysisSpec::new(
        "res-big",
        "big-1",
        AnalysisKind::Transform(curvebook_doc::TransformAnalysisSpec::Transpose { swap_row_and_column_titles: false }),
    )?;
    let mut rsheet = ResultSheet::new(rspec)?;
    rsheet.analyzable_data = Some(s3);
    assert!(matches!(cell_doc.add_result_sheet(rsheet), Err(DocError::TooManyCells { max, .. }) if max == MAX_PROJECT_CELLS));
    drop(cell_doc);

    // Over MAX_PROJECT_IMAGE_ASSETS rejected on ProjectDocument::Deserialize.
    let mut img_doc_json = serde_json::to_value(ProjectDocument::new("ImgCap")?)?;
    let valid_asset = serde_json::json!({
        "asset_id": "img-0123456789abcdef",
        "media_type": "Png",
        "pixel_size": [4, 4]
    });
    img_doc_json["image_assets"] = serde_json::Value::Array(vec![valid_asset; MAX_PROJECT_IMAGE_ASSETS + 1]);
    assert!(serde_json::from_value::<ProjectDocument>(img_doc_json).is_err());

    // Corrupt ProjectImageAsset rejected on Deserialize (including MAX_IMAGE_DIM_PX & MAX_IMAGE_PIXELS).
    for bad_asset in [
        serde_json::json!({ "asset_id": "not-valid-id", "media_type": "Png", "pixel_size": [4, 4] }),
        serde_json::json!({ "asset_id": "img-0123456789abcdef", "media_type": "Png", "pixel_size": [0, 4] }),
        serde_json::json!({ "asset_id": "img-0123456789abcdef", "media_type": "Png", "pixel_size": [16_385, 1] }),
        serde_json::json!({ "asset_id": "img-0123456789abcdef", "media_type": "Png", "pixel_size": [8_193, 8_193] }),
    ] {
        assert!(serde_json::from_value::<ProjectImageAsset>(bad_asset).is_err());
    }

    // Oversized base64 string rejected in visitor before decoding > MAX_IMAGE_ASSET_BYTES.
    let over_encoded = "AAAA".repeat((MAX_IMAGE_ASSET_BYTES.div_ceil(3)) + 2);
    let over_json = serde_json::json!({
        "asset_id": "img-0123456789abcdef",
        "media_type": "Png",
        "pixel_size": [4, 4],
        "bytes": over_encoded
    });
    assert!(serde_json::from_value::<ProjectImageAsset>(over_json).is_err());
    Ok(())
}

#[test]
fn fa_sec02_05_recode_and_ordered_levels_trim_inputs() -> TestRes {
    let mut tbl = MultipleVariablesTable::new(1, 3)?;
    tbl.variables[0].role = VariableRole::Categorical;
    tbl.variables[0].cells[0] = Cell::text("  Alpha ");
    tbl.variables[0].cells[1] = Cell::text("Beta");
    tbl.variables[0].cells[2] = Cell::text("Gamma");

    let changed = tbl.variables[0].recode_levels(&[(String::from("  Alpha  "), String::from("  Treated  "))]);
    assert_eq!(changed, 1);
    assert_eq!(tbl.variables[0].cells[0].value, CellValue::Text(String::from("Treated")));

    let order = LevelOrderSpec {
        order: LevelOrderKind::Explicit(vec![String::from(" Gamma "), String::from("  Treated "), String::from("Beta")]),
        reversed: false,
    };
    let ordered: Vec<String> = tbl.variables[0].ordered_levels_with(&order).into_iter().map(|s| s.level).collect();
    assert_eq!(ordered, vec!["Gamma", "Treated", "Beta"]);
    Ok(())
}

#[test]
fn fa_sec02_06_power_analysis_and_analysis_spec_validate_domain() -> TestRes {
    // Draft PowerAnalysisSpec::default() stays serde-roundtrippable.
    let def_json = serde_json::to_value(PowerAnalysisSpec::default())?;
    assert_eq!(serde_json::from_value::<PowerAnalysisSpec>(def_json)?, PowerAnalysisSpec::default());

    let invalid_alpha = serde_json::json!({
        "family": "TwoSampleUnpairedT",
        "solve_target": "SampleSize",
        "tail_mode": "TwoSided",
        "alpha": 1.5,
        "target_power": 0.8,
        "allocation_ratio": 1.0,
        "effect": { "Standardized": 0.5 },
        "chi_square_df": 1.0,
        "two_proportions_mode": "PooledNullUnpooledAlt",
        "continuity_correction": false,
        "correlation_method": "FisherZ"
    });
    assert!(serde_json::from_value::<PowerAnalysisSpec>(invalid_alpha.clone()).is_err());

    let bad_anova_tail = PowerAnalysisSpec {
        family: PowerTestFamily::OneWayAnova,
        tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Greater),
        effect: PowerEffectSpec::Standardized(0.4),
        ..PowerAnalysisSpec::default()
    };
    let bad_anova_val = serde_json::to_value(&bad_anova_tail)?;
    assert!(serde_json::from_value::<PowerAnalysisSpec>(bad_anova_val).is_err());
    assert!(AnalysisSpec::new("p1", "d1", AnalysisKind::PowerAnalysis(bad_anova_tail.clone())).is_err());

    let mut spec = AnalysisSpec::new("p-ok", "d1", AnalysisKind::PowerAnalysis(PowerAnalysisSpec::default()))?;
    assert!(spec.try_update_kind(AnalysisKind::PowerAnalysis(bad_anova_tail)).is_err());

    let mut analysis_json = serde_json::to_value(&spec)?;
    analysis_json["kind"] = serde_json::json!({ "PowerAnalysis": invalid_alpha });
    assert!(serde_json::from_value::<AnalysisSpec>(analysis_json).is_err());
    Ok(())
}

#[test]
fn fa_sec02_07_sheet_id_validation_and_project_validate() -> TestRes {
    assert!(SheetId::new("valid_sheet-1").validate().is_ok());
    for bad in ["", "   ", "bad:id", "bad id", "bad\tid", "bad{{hook}}", "bad}}hook", &"x".repeat(MAX_SHEET_ID_BYTES + 1)] {
        assert!(SheetId::new(bad).validate().is_err(), "expected invalid SheetId `{bad}`");
    }
    assert!(serde_json::from_value::<SheetId>(serde_json::json!("")).is_err());
    assert!(serde_json::from_value::<SheetId>(serde_json::json!("bad\0id")).is_err());
    assert!(serde_json::from_value::<SheetId>(serde_json::json!("x".repeat(MAX_TITLE_BYTES + 1))).is_err());

    let mut doc = ProjectDocument::new("IdValidation")?;
    for bad_insert in ["bad:id", "bad id", "bad{{1}}"] {
        let ds = DataSheet::new(bad_insert, "Title", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1)?))?;
        assert!(doc.add_data_sheet(ds).is_err(), "add_data_sheet must reject `{bad_insert}`");
    }

    let ds_long = DataSheet::new(
        "z".repeat(MAX_SHEET_ID_BYTES + 10),
        "Long",
        TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1)?),
    )?;
    doc.data_sheets.push(ds_long);
    assert!(doc.validate().is_err(), "ProjectDocument::validate must reject >256 byte SheetId");

    let mut retarget = AnalysisSpec::new("res-rt", "data-1", AnalysisKind::DescriptiveStats(Default::default()))?;
    assert!(retarget.retarget_source("bad\0id", curvebook_doc::TableKind::Column, vec![]).is_err());
    assert!(retarget.retarget_source("x".repeat(MAX_TITLE_BYTES + 1), curvebook_doc::TableKind::Column, vec![]).is_err());
    Ok(())
}

#[test]
fn fa_sec02_08_lookup_scalar_requires_up_to_date_status() -> TestRes {
    let spec = AnalysisSpec::new("res-1", "data-1", AnalysisKind::LinearRegression(Default::default()))?;
    let mut res = ResultSheet::new(spec)?;
    res.scalars.push(ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(0), value: 2.5, units: None });
    assert_eq!(res.status, ResultStatus::Dirty);
    assert_eq!(res.lookup_scalar("Slope", Some(0)), None, "Dirty ResultSheet must return None");

    res.status = ResultStatus::UpToDate;
    assert_eq!(res.lookup_scalar("Slope", Some(0)), Some(2.5));

    res.status = ResultStatus::Failed { code: curvebook_doc::ErrorCode::SolverFailed, message: String::from("failed") };
    assert_eq!(res.lookup_scalar("Slope", Some(0)), None);
    Ok(())
}

#[test]
fn fa_sec02_09_nested_clone_preserves_custom_subcolumn_titles() -> TestRes {
    let mut tbl = NestedTable::new(2, 2, 3)?;
    tbl.groups[0].title = String::from("Control");
    tbl.groups[0].subcolumn_titles = vec![String::from("Rat-1"), String::from("Rat-2")];
    tbl.groups[1].title = String::from("Drug");
    tbl.groups[1].subcolumn_titles = vec![String::from("Rat-3"), String::from("Rat-4")];
    let ds = DataSheet::new("nest-1", "Nested", TableArchetype::Nested(tbl))?;

    let cloned_preserved = ds.clone_structure(
        "nest-2",
        &CloneDataSheetOptions {
            title: String::from("Cloned"),
            keep_x_values: false,
            clear_y_values: false,
            clear_column_titles: false,
            clear_row_titles: false,
            override_replicates: None,
            override_subcolumn_mode: None,
        },
    )?;
    if let TableArchetype::Nested(nt) = &cloned_preserved.archetype {
        assert_eq!(nt.groups[0].subcolumn_titles, vec!["Rat-1", "Rat-2"]);
        assert_eq!(nt.groups[1].subcolumn_titles, vec!["Rat-3", "Rat-4"]);
    } else {
        return Err(String::from("expected Nested archetype").into());
    }

    let cloned_reset = ds.clone_structure(
        "nest-3",
        &CloneDataSheetOptions {
            title: String::from("Reset"),
            keep_x_values: false,
            clear_y_values: false,
            clear_column_titles: false,
            clear_row_titles: false,
            override_replicates: Some(3),
            override_subcolumn_mode: None,
        },
    )?;
    if let TableArchetype::Nested(nt) = &cloned_reset.archetype {
        assert_eq!(nt.groups[0].subcolumn_titles, vec!["Control:1", "Control:2", "Control:3"]);
    } else {
        return Err(String::from("expected Nested archetype").into());
    }
    Ok(())
}

#[test]
fn fa_sec02_10_generated_sequence_validation_and_exclusion_plus_grouped_spacing() -> TestRes {
    let bad_mode = XColumnMode::GeneratedSequence { start: f64::NAN, step: 1.0, progression: SequenceProgression::Arithmetic };
    assert!(bad_mode.validate().is_err());

    let mut grp = GroupedTable::new(curvebook_doc::SubcolumnMode::RawReplicates(2), 2, 2)?;
    grp.row_numeric_spacing = Some(vec![Some(1.0), Some(f64::INFINITY)]);
    assert!(grp.validate_finite().is_err());

    let mut xy = XyTable::new(curvebook_doc::SubcolumnMode::Single, 1, 4)?;
    xy.x_mode = XColumnMode::GeneratedSequence { start: 10.0, step: 5.0, progression: SequenceProgression::Arithmetic };
    xy.x_cells = vec![Vec::new(); 4].into();
    let mut ds = DataSheet::new("xy-seq", "Seq", TableArchetype::Xy(xy))?;
    ds.set_x_or_time_excluded(2, 0, true)?;
    ds.validate()?;
    let x2 = ds.archetype.x_or_time_cell(2, 0).ok_or("expected materialized generated X cell")?;
    assert!(x2.excluded);
    assert_eq!(x2.value, CellValue::Number(20.0));
    Ok(())
}

#[test]
fn fa_sec02_11_deserialize_enforces_domain_bounds_on_specs_and_sheets() -> TestRes {
    assert!(InfoConstant::new("bad", ConstantValue::Number(f64::INFINITY), None).is_err());

    // LayoutSpec invalid geometry rejected on Deserialize.
    let mut bad_layout = serde_json::to_value(LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm))?;
    bad_layout["width"] = serde_json::json!(0.0);
    assert!(serde_json::from_value::<LayoutSpec>(bad_layout).is_err());

    // GraphSpec invalid bounds rejected on Deserialize.
    let ds = make_col_sheet("d-g", 1, 2)?;
    let mut gspec = GraphSpec::default_for_data_sheet(&ds);
    gspec.kind = GraphKind::Column;
    let base_gjson = serde_json::to_value(&gspec)?;

    let mut zero_canvas = base_gjson.clone();
    zero_canvas["canvas_size_pt"]["width"] = serde_json::json!(0.0);
    assert!(serde_json::from_value::<GraphSpec>(zero_canvas).is_err());

    let mut neg_axis = base_gjson.clone();
    neg_axis["x_axis"]["stroke_width_pt"] = serde_json::json!(-1.0);
    assert!(serde_json::from_value::<GraphSpec>(neg_axis).is_err());

    let mut empty_segs = base_gjson.clone();
    empty_segs["y_axis"]["segments"] = serde_json::json!([]);
    assert!(serde_json::from_value::<GraphSpec>(empty_segs).is_err());

    let mut zero_share = base_gjson.clone();
    zero_share["x_axis"]["segments"] = serde_json::json!([serde_json::to_value(AxisSegment { length_share: 0.0, ..AxisSegment::default() })?]);
    assert!(serde_json::from_value::<GraphSpec>(zero_share).is_err());

    let mut bad_gap = base_gjson.clone();
    bad_gap["heatmap_labels"]["cell_gap_pt"] = serde_json::json!(20.0);
    assert!(serde_json::from_value::<GraphSpec>(bad_gap).is_err());

    // Negative GDO stroke / border widths & invalid markers rejected on GraphSpec::Deserialize
    // (verify valid positive-width baseline deserializes first, then mutate only the width; CB-1955).
    let assert_width_rejected = |mut valid_spec: serde_json::Value, mut_fn: fn(&mut serde_json::Value), expected_field: &str| {
        assert!(serde_json::from_value::<GraphSpec>(valid_spec.clone()).is_ok(), "baseline valid {expected_field} must deserialize");
        mut_fn(&mut valid_spec);
        let err = serde_json::from_value::<GraphSpec>(valid_spec).expect_err("negative width must be rejected");
        let msg = err.to_string();
        assert!(msg.contains(expected_field), "expected `{expected_field}` validation error, got: {msg}");
    };

    let mut bar_spec = base_gjson.clone();
    bar_spec["series"][0]["gdo"] = serde_json::json!({
        "BarWithReplicates": {
            "summary": "Mean",
            "fill_color": { "r": 0, "g": 0, "b": 0, "a": 255 },
            "border_color": { "r": 0, "g": 0, "b": 0, "a": 255 },
            "border_width_pt": 1.0,
            "replicate_overlay": null
        }
    });
    assert_width_rejected(bar_spec, |v| v["series"][0]["gdo"]["BarWithReplicates"]["border_width_pt"] = serde_json::json!(-1.0), "border_width_pt");

    let mut line_spec = base_gjson.clone();
    line_spec["series"][0]["gdo"] = serde_json::json!({
        "ScatterAndLine": {
            "marker": null,
            "line": {
                "kind": "PointToPoint",
                "dash_style": "Solid",
                "stroke_width_pt": 1.5,
                "color": { "r": 0, "g": 0, "b": 0, "a": 255 }
            },
            "area_fill": null,
            "replicate_lines": "SummaryCenter"
        }
    });
    assert_width_rejected(
        line_spec,
        |v| v["series"][0]["gdo"]["ScatterAndLine"]["line"]["stroke_width_pt"] = serde_json::json!(-0.5),
        "stroke_width_pt",
    );

    let mut fbar_spec = base_gjson.clone();
    fbar_spec["series"][0]["gdo"] = serde_json::json!({
        "FloatingBar": {
            "summary": null,
            "fill_color": { "r": 0, "g": 0, "b": 0, "a": 255 },
            "border_color": { "r": 0, "g": 0, "b": 0, "a": 255 },
            "border_width_pt": 1.0
        }
    });
    assert_width_rejected(fbar_spec, |v| v["series"][0]["gdo"]["FloatingBar"]["border_width_pt"] = serde_json::json!(-2.0), "border_width_pt");

    let mut ba_spec = base_gjson.clone();
    ba_spec["series"][0]["gdo"] = serde_json::json!({
        "BeforeAfterLines": {
            "marker": null,
            "line_color": { "r": 0, "g": 0, "b": 0, "a": 255 },
            "stroke_width_pt": 1.0
        }
    });
    assert_width_rejected(ba_spec, |v| v["series"][0]["gdo"]["BeforeAfterLines"]["stroke_width_pt"] = serde_json::json!(-1.0), "stroke_width_pt");

    let mut km_spec = base_gjson;
    km_spec["series"][0]["gdo"] = serde_json::json!({
        "KaplanMeierStep": {
            "line_color": { "r": 0, "g": 0, "b": 0, "a": 255 },
            "stroke_width_pt": 1.0,
            "show_censored_ticks": true,
            "show_greenwood_ci": false,
            "ci_dashed": false
        }
    });
    assert_width_rejected(km_spec, |v| v["series"][0]["gdo"]["KaplanMeierStep"]["stroke_width_pt"] = serde_json::json!(-1.0), "stroke_width_pt");

    let mv = MultipleVariablesTable::new(2, 2)?;
    let mv_ds = DataSheet::new("mv-g", "MV", TableArchetype::MultipleVariables(mv))?;
    let mut mv_gspec = serde_json::to_value(GraphSpec::default_for_data_sheet(&mv_ds))?;
    mv_gspec["multivariate"]["plot_mode"] = serde_json::json!({
        "CategoricalSummary": {
            "gdo": {
                "BarWithReplicates": {
                    "summary": "Mean",
                    "fill_color": { "r": 0, "g": 0, "b": 0, "a": 255 },
                    "border_color": { "r": 0, "g": 0, "b": 0, "a": 255 },
                    "border_width_pt": 1.0,
                    "replicate_overlay": null
                }
            },
            "y_error_bars": null
        }
    });
    assert_width_rejected(
        mv_gspec,
        |v| v["multivariate"]["plot_mode"]["CategoricalSummary"]["gdo"]["BarWithReplicates"]["border_width_pt"] = serde_json::json!(-1.0),
        "border_width_pt",
    );

    // FloatingNote negative width rejected on InfoSheet/GraphSheet/LayoutSheet Deserialize.
    let mut gs = GraphSheet::new_uninitialized_for_data("g-1", &ds)?;
    gs.floating_notes.push(FloatingNote::new("n-1", RectPt { x: 0.0, y: 0.0, width: -5.0, height: 10.0 }, "note"));
    assert!(serde_json::from_value::<GraphSheet>(serde_json::to_value(&gs)?).is_err());

    let mut ls = LayoutSheet::new("l-1", "Layout", LayoutSpec::default())?;
    ls.floating_notes.push(FloatingNote::new("n-1", RectPt { x: 0.0, y: 0.0, width: 10.0, height: -2.0 }, "note"));
    assert!(serde_json::from_value::<LayoutSheet>(serde_json::to_value(&ls)?).is_err());

    let mut isheet = InfoSheet::new_preseeded("i-1", "Info")?;
    isheet.floating_notes.push(FloatingNote::new("", RectPt::new(0.0, 0.0, 10.0, 10.0), "note"));
    assert!(serde_json::from_value::<InfoSheet>(serde_json::to_value(&isheet)?).is_err());
    Ok(())
}

#[test]
fn fa_sec02_12_schema_tightens_sheet_id_caps_and_eliminates_wildcards() -> TestRes {
    let val = serde_json::to_value(project_document_schema())?;
    assert_eq!(val["$defs"]["SheetId"]["maxLength"], MAX_SHEET_ID_BYTES);
    let pat = val["$defs"]["SheetId"]["pattern"].as_str().ok_or("missing SheetId pattern")?;
    assert!(pat.contains(r"\{\{") && pat.contains(':'), "pattern must exclude delimiters: {pat}");
    assert_eq!(val["$defs"]["NamedCheckpoint"]["properties"]["id"]["maxLength"], MAX_SHEET_ID_BYTES);
    assert_eq!(val["properties"]["image_assets"]["maxItems"], MAX_PROJECT_IMAGE_ASSETS);

    for sheet_def in ["DataSheet", "InfoSheet", "ResultSheet", "GraphSheet", "LayoutSheet"] {
        let props = val["$defs"][sheet_def]["properties"].as_object().ok_or("missing sheet properties")?;
        for (k, prop_val) in props {
            assert_ne!(*prop_val, serde_json::json!({}), "{sheet_def}.{k} must not be empty wildcard schema");
        }
    }
    Ok(())
}

#[test]
fn fa_sec02_13_summary_point_non_integer_n_message() -> TestRes {
    let mut xy = XyTable::new(curvebook_doc::SubcolumnMode::MeanSdN, 1, 1)?;
    xy.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(1.0), Cell::number(2.5)];
    let err = xy.summarized_y_point(0, 0).err().ok_or("expected error for non-integer N=2.5")?;
    assert!(matches!(err, SummaryPointError::SampleSizeBelowOne { n } if (n - 2.5).abs() < 1e-12));
    let msg = err.to_string();
    assert!(msg.contains("integer >= 1"), "unexpected SummaryPointError message: {msg}");
    Ok(())
}

#[test]
fn fa_sec02_14_project_too_many_cells_display_mentions_project() {
    let proj_err = DocError::TooManyCells { count: MAX_PROJECT_CELLS + 1, max: MAX_PROJECT_CELLS };
    assert!(proj_err.to_string().starts_with("project cell count "), "got: {proj_err}");
    let sheet_err = DocError::TooManyCells { count: MAX_SHEET_CELLS + 1, max: MAX_SHEET_CELLS };
    assert!(sheet_err.to_string().starts_with("sheet cell count "), "got: {sheet_err}");
}

#[test]
fn r1_s05_04_clone_structure_rejects_override_replicates_on_presummarized_and_incompatible_tables() {
    let base_opts = CloneDataSheetOptions {
        title: String::from("Cloned"),
        keep_x_values: true,
        clear_y_values: false,
        clear_column_titles: false,
        clear_row_titles: false,
        override_replicates: Some(3),
        override_subcolumn_mode: None,
    };

    // Pre-summarized XY / Grouped must reject `override_replicates` when `clear_y_values == false`.
    let xy_presum = DataSheet::new("xy-sum", "XY Sum", TableArchetype::Xy(XyTable::new(SubcolumnMode::MeanSdN, 1, 2).unwrap())).unwrap();
    assert!(xy_presum.clone_structure("xy-sum-c1", &base_opts).is_err());

    let grp_presum =
        DataSheet::new("grp-sum", "Grp Sum", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::MeanSemN, 2, 2).unwrap())).unwrap();
    assert!(grp_presum.clone_structure("grp-sum-c1", &base_opts).is_err());

    // Clearing Y values explicitly allows switching subcolumn mode to RawReplicates(n).
    let clear_opts = CloneDataSheetOptions { clear_y_values: true, ..base_opts.clone() };
    let xy_cleared = xy_presum.clone_structure("xy-sum-c2", &clear_opts).unwrap();
    let TableArchetype::Xy(xy_out) = xy_cleared.archetype else {
        panic!("expected Xy");
    };
    assert_eq!(xy_out.y_subcolumn_mode, SubcolumnMode::RawReplicates(3));

    let grp_cleared = grp_presum.clone_structure("grp-sum-c2", &clear_opts).unwrap();
    let TableArchetype::Grouped(grp_out) = grp_cleared.archetype else {
        panic!("expected Grouped");
    };
    assert_eq!(grp_out.subcolumn_mode, SubcolumnMode::RawReplicates(3));

    // Incompatible archetypes must reject `override_replicates` regardless of `clear_y_values`.
    let incompatible = [
        DataSheet::new("col", "Col", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).unwrap())).unwrap(),
        DataSheet::new("con", "Con", TableArchetype::Contingency(ContingencyTable::new(2, 2).unwrap())).unwrap(),
        DataSheet::new("srv", "Srv", TableArchetype::Survival(SurvivalTable::new(2, 2).unwrap())).unwrap(),
        DataSheet::new("pow", "PoW", TableArchetype::PartsOfWhole(PartsOfWholeTable::new(2, 2).unwrap())).unwrap(),
        DataSheet::new("mv", "MV", TableArchetype::MultipleVariables(MultipleVariablesTable::new(2, 2).unwrap())).unwrap(),
    ];
    for sheet in &incompatible {
        assert!(sheet.clone_structure("bad-1", &base_opts).is_err(), "expected error on {:?} with clear_y_values=false", sheet.kind());
        assert!(sheet.clone_structure("bad-2", &clear_opts).is_err(), "expected error on {:?} with clear_y_values=true", sheet.kind());
    }

    // RawReplicates XY with clear_y_values=false preserves existing replicates up to new width.
    let mut xy_raw = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 1).unwrap();
    xy_raw.data_sets[0].cells[0][0] = Cell::number(11.0);
    xy_raw.data_sets[0].cells[0][1] = Cell::number(22.0);
    let xy_raw_sheet = DataSheet::new("xy-raw", "XY Raw", TableArchetype::Xy(xy_raw)).unwrap();
    let cloned_raw = xy_raw_sheet.clone_structure("xy-raw-c", &base_opts).unwrap();
    let TableArchetype::Xy(raw_out) = cloned_raw.archetype else {
        panic!("expected Xy");
    };
    assert_eq!(raw_out.y_subcolumn_mode, SubcolumnMode::RawReplicates(3));
    assert_eq!(raw_out.data_sets[0].cells[0][0].active_number(), Some(11.0));
    assert_eq!(raw_out.data_sets[0].cells[0][1].active_number(), Some(22.0));
    assert!(raw_out.data_sets[0].cells[0][2].is_empty());
}

#[test]
fn r1_s05_06_ordered_levels_with_handles_large_distinct_level_set() {
    // Correctness on a large distinct-level set (50,000 levels) without flaky parallel wall-clock
    // thresholds (CB-1962); a quadratic regression on Explicit ordering still trips the test timeout.
    let n = 50_000;
    let mut var = VariableColumn::new("LargeCat", n).unwrap();
    let mut explicit = Vec::with_capacity(n);
    for i in 0..n {
        let label = format!("level_{i:05}");
        var.cells[i] = Cell::text(&label);
        explicit.push(label);
    }
    explicit.reverse();

    let entry_levels = var.ordered_levels_with(&LevelOrderSpec { order: LevelOrderKind::EntryOrder, reversed: false });
    let explicit_levels = var.ordered_levels_with(&LevelOrderSpec { order: LevelOrderKind::Explicit(explicit), reversed: false });
    let alpha_levels = var.ordered_levels_with(&LevelOrderSpec { order: LevelOrderKind::Alphabetical, reversed: true });

    assert_eq!(entry_levels.len(), n);
    assert_eq!(entry_levels[0].level, "level_00000");
    assert_eq!(entry_levels[n - 1].level, "level_49999");

    assert_eq!(explicit_levels.len(), n);
    assert_eq!(explicit_levels[0].level, "level_49999");
    assert_eq!(explicit_levels[n - 1].level, "level_00000");

    assert_eq!(alpha_levels.len(), n);
    assert_eq!(alpha_levels[0].level, "level_49999");
    assert_eq!(alpha_levels[n - 1].level, "level_00000");
}

#[test]
fn r1_s02_13_complete_paired_rows_with_report_counts_omissions_and_trailing_blanks() {
    // 7 allocated rows across 3 columns; last 2 rows are trailing blank padding.
    let mut tab = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 7).unwrap();

    // Row 0: complete active numeric block
    tab.data_sets[0].cells[0][0] = Cell::number(1.0);
    tab.data_sets[1].cells[0][0] = Cell::number(2.0);
    tab.data_sets[2].cells[0][0] = Cell::number(3.0);

    // Row 1: internal blank spacer row (all empty, none excluded) -> NOT counted as skipped
    // (leaves default empty cells)

    // Row 2: partial row (missing col 2) -> skipped_incomplete_rows += 1
    tab.data_sets[0].cells[2][0] = Cell::number(4.0);
    tab.data_sets[1].cells[2][0] = Cell::number(5.0);

    // Row 3: excluded numeric cell in col 1 -> skipped_incomplete_rows += 1, non_numeric_cells unchanged
    tab.data_sets[0].cells[3][0] = Cell::number(6.0);
    let mut excl_num = Cell::number(7.0);
    excl_num.excluded = true;
    tab.data_sets[1].cells[3][0] = excl_num;
    tab.data_sets[2].cells[3][0] = Cell::number(8.0);

    // Row 4: unexcluded non-numeric text cell "<0.5" + excluded text cell -> skipped_incomplete_rows += 1, non_numeric_cells == 1
    tab.data_sets[0].cells[4][0] = Cell::number(9.0);
    tab.data_sets[1].cells[4][0] = Cell::text("<0.5");
    let mut excl_txt = Cell::text("bdl");
    excl_txt.excluded = true;
    tab.data_sets[2].cells[4][0] = excl_txt;

    // Rows 5..7 are trailing empty rows -> outside active_end, ignored.

    let report = tab.complete_paired_rows_with_report(&[0, 1, 2]);
    assert_eq!(report.blocks, vec![vec![1.0, 2.0, 3.0]]);
    assert_eq!(report.skipped_incomplete_rows, 3, "partial, excluded, and text rows must be counted once each");
    assert_eq!(report.non_numeric_cells, 1, "only unexcluded non-numeric cells count toward non_numeric_cells");
    assert_eq!(tab.complete_paired_rows(&[0, 1, 2]), report.blocks);

    // Empty column slice yields default empty report.
    let empty = tab.complete_paired_rows_with_report(&[]);
    assert!(empty.blocks.is_empty());
    assert_eq!(empty.skipped_incomplete_rows, 0);
    assert_eq!(empty.non_numeric_cells, 0);
}

#[test]
fn project_image_asset_aggregate_byte_cap_enforced_on_upsert_validate_and_deserialize() -> TestRes {
    assert_eq!(MAX_IMAGE_DECODED_BYTES, 64 * 1024 * 1024);
    assert_eq!(MAX_IMAGE_DECODER_SCRATCH_BYTES, 4 * 1024 * 1024);
    assert_eq!(MAX_PROJECT_IMAGE_ASSET_BYTES, 128 * 1024 * 1024);

    let make_asset = |tag: u8, len: usize| ProjectImageAsset {
        asset_id: format!("img-{tag:016x}"),
        media_type: ImageMimeKind::Png,
        pixel_size: (4, 4),
        bytes: vec![tag; len],
    };

    // 4 × 32 MiB = 128 MiB exactly fits MAX_PROJECT_IMAGE_ASSET_BYTES.
    let mut doc = ProjectDocument::new("ImgByteCap")?;
    let first = make_asset(1, MAX_IMAGE_ASSET_BYTES);
    doc.upsert_image_asset(first.clone())?;
    for tag in 2..=4u8 {
        doc.upsert_image_asset(make_asset(tag, MAX_IMAGE_ASSET_BYTES))?;
    }
    doc.validate()?;

    // Deduplicating an already-registered asset_id must not double-count against the cap.
    assert_eq!(doc.upsert_image_asset(first)?, "img-0000000000000001");
    assert_eq!(doc.image_assets.len(), 4);

    // Inserting a new 1-byte asset pushes the aggregate to MAX_PROJECT_IMAGE_ASSET_BYTES + 1.
    let overflow_asset = make_asset(5, 1);
    let err = doc.upsert_image_asset(overflow_asset.clone()).expect_err("expected ImageAssetsTooLarge on upsert");
    assert_eq!(err, DocError::ImageAssetsTooLarge { total_bytes: MAX_PROJECT_IMAGE_ASSET_BYTES + 1, max_bytes: MAX_PROJECT_IMAGE_ASSET_BYTES });
    assert_eq!(doc.image_assets.len(), 4);

    // Direct push + ProjectDocument::validate rejects aggregate > MAX_PROJECT_IMAGE_ASSET_BYTES.
    doc.image_assets.push(overflow_asset);
    let val_err = doc.validate().expect_err("expected ImageAssetsTooLarge on validate");
    assert_eq!(val_err, DocError::ImageAssetsTooLarge { total_bytes: MAX_PROJECT_IMAGE_ASSET_BYTES + 1, max_bytes: MAX_PROJECT_IMAGE_ASSET_BYTES });
    drop(doc);

    // ProjectDocument::Deserialize rejects aggregate > MAX_PROJECT_IMAGE_ASSET_BYTES.
    // 11_184_810 * 3 = 33_554_430 bytes per asset (< 32 MiB); 4 assets = 134_217_720 bytes;
    // adding 12 more bytes ("AAAA" * 4) yields 134_217_732 > 134_217_728 (128 MiB).
    let near_max_b64 = "AAAA".repeat(MAX_IMAGE_ASSET_BYTES / 3);
    let mut json_doc = serde_json::to_value(ProjectDocument::new("ImgByteCapDe")?)?;
    let mut assets_json = Vec::with_capacity(5);
    for tag in 1..=4u8 {
        assets_json.push(serde_json::json!({
            "asset_id": format!("img-{tag:016x}"),
            "media_type": "Png",
            "pixel_size": [4, 4],
            "bytes": near_max_b64,
        }));
    }
    assets_json.push(serde_json::json!({
        "asset_id": "img-0000000000000005",
        "media_type": "Png",
        "pixel_size": [4, 4],
        "bytes": "AAAAAAAAAAAAAAAA",
    }));
    json_doc["image_assets"] = serde_json::Value::Array(assets_json);
    let de_err = serde_json::from_value::<ProjectDocument>(json_doc).expect_err("expected ImageAssetsTooLarge on Deserialize");
    assert!(de_err.to_string().contains("project image asset bytes"), "unexpected Deserialize error message: {de_err}");
    Ok(())
}

#[test]
fn project_validate_and_deserialize_reject_cumulative_cell_text_exceeding_budget() -> TestRes {
    let chunk_mb = 1024 * 1024;
    let payload_1m = "a".repeat(chunk_mb);

    // 1. Cumulative text across `data_sheets` + `result_sheets` exceeding `MAX_PROJECT_CELL_TEXT_BYTES` (256 MiB)
    //    is rejected by `ProjectDocument::validate` (and `add_data_sheet` / `add_result_sheet`).
    {
        let mut mv = MultipleVariablesTable::new(1, 200)?;
        for r in 0..200 {
            mv.variables[0].cells[r] = Cell::text(payload_1m.clone());
        }
        let ds = DataSheet::new("text-ds", "Text Data", TableArchetype::MultipleVariables(mv))?;

        let spec = AnalysisSpec::new("text-rs", "text-ds", AnalysisKind::DescriptiveStats(Default::default()))?;
        let mut rs = ResultSheet::new(spec)?;
        let mut rs_mv = MultipleVariablesTable::new(1, 30)?;
        for r in 0..30 {
            rs_mv.variables[0].cells[r] = Cell::text(payload_1m.clone());
        }
        rs.analyzable_data = Some(DataSheet::new("text-rs-data", "Derived Data", TableArchetype::MultipleVariables(rs_mv))?);
        rs.tabs.push(ResultTab {
            id: String::from("summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Note")],
            row_labels: (0..30).map(|i| format!("R{i}")).collect(),
            rows: (0..30).map(|_| vec![ResultCell::Text(payload_1m.clone())]).collect(),
            footnotes: Vec::new(),
        });

        let mut doc = ProjectDocument::new("TextBudgetValidate")?;
        doc.add_data_sheet(ds)?;
        assert_eq!(doc.total_cell_text_bytes()?, 200 * chunk_mb);

        // `add_result_sheet` rejects 200 MiB + 60 MiB = 260 MiB > 256 MiB.
        assert!(matches!(
            doc.add_result_sheet(rs.clone()),
            Err(DocError::ProjectCellTextTooLarge { total_bytes, max_bytes })
                if total_bytes == 260 * chunk_mb && max_bytes == MAX_PROJECT_CELL_TEXT_BYTES
        ));

        // Direct structural mutation followed by `validate()` also rejects 260 MiB > 256 MiB.
        doc.result_sheets.push(rs);
        assert!(matches!(
            doc.validate(),
            Err(DocError::ProjectCellTextTooLarge { total_bytes, max_bytes })
                if total_bytes == 260 * chunk_mb && max_bytes == MAX_PROJECT_CELL_TEXT_BYTES
        ));
    }

    // 2. `ProjectDocument` deserialization (`Deserialize`) rejects cumulative cell text > `MAX_PROJECT_CELL_TEXT_BYTES`.
    {
        let mut mv1 = MultipleVariablesTable::new(1, 130)?;
        let mut mv2 = MultipleVariablesTable::new(1, 130)?;
        for r in 0..130 {
            mv1.variables[0].cells[r] = Cell::text(payload_1m.clone());
            mv2.variables[0].cells[r] = Cell::text(payload_1m.clone());
        }
        let mut raw_doc = ProjectDocument::new("TextBudgetDeserialize")?;
        raw_doc.data_sheets.push(DataSheet::new("ds-1", "Part 1", TableArchetype::MultipleVariables(mv1))?);
        raw_doc.data_sheets.push(DataSheet::new("ds-2", "Part 2", TableArchetype::MultipleVariables(mv2))?);

        let serialized = serde_json::to_vec(&raw_doc)?;
        drop(raw_doc);

        let err = serde_json::from_slice::<ProjectDocument>(&serialized).expect_err("260 MiB cell text JSON must fail ProjectDocument::Deserialize");
        assert!(err.to_string().contains("project cell text total"), "unexpected deserialize error: {err}");
    }

    Ok(())
}

#[test]
fn sheet_index_matches_direct_lookups_and_cycle_detection_on_450_sheet_project() -> TestRes {
    use std::collections::BTreeMap;

    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ConstantValue, EmbeddedTableStyle, GraphSheet, HookSource, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec,
        InfoSheet, InternalLinkKind, JournalWidthPreset, LayoutItem, LayoutSheet, LayoutSpec, LinkSource, LinkedDataRegion, NonlinearFitSpec,
        ParameterRule, ParameterScope, RectPt, RegressionOverlaySpec, SheetCellRange,
    };

    let mut doc = ProjectDocument::new("Large Indexed DAG")?;

    // 10 InfoSheets
    for i in 0..10 {
        let mut info = InfoSheet::new_preseeded(format!("info-{i:03}"), format!("Info {i}"))?;
        info.set_constant("K", ConstantValue::Number(1.0 + i as f64), None)?;
        doc.add_info_sheet(info)?;
    }

    // 110 DataSheets (paired with InfoSheets and forming linked-region chains)
    let mut data_sheets = Vec::with_capacity(110);
    for i in 0..110 {
        let tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?;
        let mut ds = DataSheet::new(format!("data-{i:03}"), format!("Data {i}"), TableArchetype::Column(tbl))?;
        if i % 3 == 0 {
            ds.info_sheet_id = Some(SheetId::new(format!("info-{:03}", i % 10)));
        }
        if i > 0 && i % 2 == 1 {
            ds.add_linked_region(LinkedDataRegion {
                id: format!("lnk-{i}"),
                spec: ImportLinkSpec {
                    source: LinkSource::InternalSheet {
                        sheet_id: SheetId::new(format!("data-{:03}", i - 1)),
                        kind: InternalLinkKind::DataSheet,
                        tab_id: None,
                        range: SheetCellRange::default(),
                    },
                    filter: ImportFilterSpec::default(),
                    placement: ImportPlacementSpec::default(),
                },
                target_range: SheetCellRange::default(),
                provenance_summary: String::from("chain link"),
                owned_cells: None,
                source_digest: None,
                record_source_constants: false,
            })?;
        }
        data_sheets.push(ds.clone());
        doc.add_data_sheet(ds)?;
    }

    // 150 ResultSheets (including deep chains with unpinned InfoConstant hooks and ResultScalar hooks)
    for i in 0..150 {
        let source_id = if i < 50 { format!("data-{:03}", i % 110) } else { format!("res-{:03}", i - 1) };
        let mut fit = NonlinearFitSpec::new("one_site_fit_ki");
        if i % 4 == 0 {
            fit.parameter_rules.push(ParameterRule {
                name: String::from("K"),
                scope: ParameterScope::HookedConstant(HookSource::InfoConstant { info_sheet_id: None, constant_name: String::from("K") }),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            });
        }
        if i > 10 && i % 5 == 0 {
            fit.parameter_rules.push(ParameterRule {
                name: String::from("Ref"),
                scope: ParameterScope::HookedConstant(HookSource::ResultScalar {
                    result_sheet_id: SheetId::new(format!("res-{:03}", i - 7)),
                    parameter_key: String::from("Ki"),
                    data_set_index: None,
                }),
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            });
        }
        let spec = AnalysisSpec::new(format!("res-{i:03}"), source_id, AnalysisKind::NonlinearRegression(Box::new(fit)))?;
        doc.add_result_sheet(ResultSheet::new(spec)?)?;
    }

    // 100 GraphSheets with regression overlays and inline hooks
    for i in 0..100 {
        let ds = &data_sheets[i % data_sheets.len()];
        let mut gs = GraphSheet::new_uninitialized_for_data(format!("graph-{i:03}"), ds)?;
        gs.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
            result_sheet_id: SheetId::new(format!("res-{:03}", i % 150)),
            sample_segments: 256,
            show_confidence_band: false,
            show_prediction_band: false,
            shaded_ribbon: true,
        });
        if i % 3 == 0 {
            gs.spec.title = String::from("Curve {{info::K}}");
        }
        doc.add_graph_sheet(gs)?;
    }

    // 80 LayoutSheets referencing LiveGraph and LiveTable items
    for i in 0..80 {
        let mut lspec = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
        lspec.items.push(LayoutItem::LiveGraph {
            id: format!("g-{i}"),
            graph_sheet_id: SheetId::new(format!("graph-{:03}", i % 100)),
            bounds_pt: RectPt::new(10.0, 10.0, 120.0, 80.0),
            scale_percent: 100.0,
            badge_override: None,
        });
        lspec.items.push(LayoutItem::LiveTable {
            id: format!("t-{i}"),
            source_sheet_id: SheetId::new(format!("data-{:03}", i % 110)),
            tab_id: None,
            bounds_pt: RectPt::new(10.0, 100.0, 120.0, 60.0),
            selected_rows: None,
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        });
        doc.add_layout_sheet(LayoutSheet::new(format!("layout-{i:03}"), format!("Layout {i}"), lspec)?)?;
    }

    assert_eq!(doc.total_sheet_count(), 450);

    let index = doc.sheet_index();
    let indexed_all = index.all_upstream_dependencies();
    let mut direct_all: BTreeMap<SheetId, Vec<SheetId>> = BTreeMap::new();
    for id in doc
        .data_sheets
        .iter()
        .map(|s| &s.id)
        .chain(doc.info_sheets.iter().map(|s| &s.id))
        .chain(doc.result_sheets.iter().map(|s| &s.id))
        .chain(doc.graph_sheets.iter().map(|s| &s.id))
        .chain(doc.layout_sheets.iter().map(|s| &s.id))
    {
        direct_all.insert(id.clone(), doc.upstream_dependencies(id));
        assert_eq!(index.upstream_dependencies(id), doc.upstream_dependencies(id), "upstream_dependencies mismatch for {id}");
        assert_eq!(index.paired_info_sheet_id(id), doc.paired_info_sheet_id(id), "paired_info_sheet_id mismatch for {id}");
    }
    assert_eq!(indexed_all, direct_all);
    assert!(doc.find_dependency_cycle().is_none(), "450-sheet acyclic project must report no cycle");

    // Inject a mutual cycle between two deep ResultSheets and verify closed cycle detection.
    doc.result_sheets[140].analysis.source_sheet_id = Some(SheetId::new("res-149"));
    let cycle = doc.find_dependency_cycle().expect("injected cycle must be detected");
    assert!(cycle.len() >= 3 && cycle.first() == cycle.last(), "cycle must be closed: {cycle:?}");
    assert!(cycle.contains(&SheetId::new("res-140")) && cycle.contains(&SheetId::new("res-149")));
    Ok(())
}

#[test]
fn set_excluded_batch_and_linked_region_box_and_sparse_helpers() -> TestRes {
    use curvebook_doc::{ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion, SheetCellRange};

    let tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
    let mut ds = DataSheet::new("ds-batch", "Batch", TableArchetype::Column(tbl))?;

    // Frozen sheet refusal is atomic and leaves cells untouched.
    ds.frozen = true;
    assert!(matches!(ds.set_excluded_batch([CellCoord::new(0, 0, 0)], true), Err(DocError::SheetFrozen { .. })));
    assert!(!ds.cell(CellCoord::new(0, 0, 0)).unwrap().excluded);
    ds.frozen = false;

    // Out-of-bounds validation happens upfront before any cell in the batch is mutated.
    assert!(matches!(
        ds.set_excluded_batch([CellCoord::new(0, 0, 0), CellCoord::new(99, 0, 0)], true),
        Err(DocError::CellOutOfBounds { row: 99, .. })
    ));
    assert!(!ds.cell(CellCoord::new(0, 0, 0)).unwrap().excluded);

    // Exclude a batch, attach notes, then unexclude a subset in one batch and verify note pruning.
    let all_coords = [CellCoord::new(0, 0, 0), CellCoord::new(1, 0, 0), CellCoord::new(2, 1, 0), CellCoord::new(3, 2, 0)];
    assert_eq!(ds.set_excluded_batch(all_coords, true)?, 4);
    for &c in &all_coords {
        ds.set_excluded_with_reason(c, "outlier", "flagged", "unix:1")?;
    }
    assert_eq!(ds.exclusion_notes.len(), 4);

    assert_eq!(ds.set_excluded_batch([CellCoord::new(0, 0, 0), CellCoord::new(2, 1, 0)], false)?, 2);
    assert!(!ds.cell(CellCoord::new(0, 0, 0)).unwrap().excluded);
    assert!(ds.cell(CellCoord::new(1, 0, 0)).unwrap().excluded);
    assert!(!ds.cell(CellCoord::new(2, 1, 0)).unwrap().excluded);
    assert!(ds.cell(CellCoord::new(3, 2, 0)).unwrap().excluded);
    let remaining_notes: Vec<CellCoord> = ds.exclusion_notes.iter().map(|n| n.coord).collect();
    assert_eq!(remaining_notes, vec![CellCoord::new(1, 0, 0), CellCoord::new(3, 2, 0)]);

    // Dense multi-subcolumn box overlap vs lexicographic `(col, subcol)` ordering.
    let make_region = |target_range, owned_cells| LinkedDataRegion {
        id: String::from("lnk-1"),
        spec: ImportLinkSpec { source: LinkSource::Clipboard, filter: ImportFilterSpec::default(), placement: ImportPlacementSpec::default() },
        target_range,
        provenance_summary: String::from("test"),
        owned_cells,
        source_digest: None,
        record_source_constants: false,
    };
    let dense = make_region(SheetCellRange::new(CellCoord::new(0, 0, 2), CellCoord::new(0, 1, 0)), None);
    // Box `(0,0,1)..=(0,1,1)` touches only `(0,0,1)` and `(0,1,1)` — neither is in `(0,0,2)..=(0,1,0)`.
    assert!(!dense.overlaps_cell_box(SheetCellRange::new(CellCoord::new(0, 0, 1), CellCoord::new(0, 1, 1))));
    assert!(dense.overlaps_cell_box(SheetCellRange::new(CellCoord::new(0, 0, 2), CellCoord::new(0, 0, 2))));
    assert!(dense.overlaps_cell_box(SheetCellRange::new(CellCoord::new(0, 1, 0), CellCoord::new(0, 1, 0))));
    // Dense spanning across an interior column `(0,0,2)..=(0,2,0)` overlaps `(0,0,1)..=(0,2,1)` at `(0,1,1)`.
    let wide_dense = make_region(SheetCellRange::new(CellCoord::new(0, 0, 2), CellCoord::new(0, 2, 0)), None);
    assert!(wide_dense.overlaps_cell_box(SheetCellRange::new(CellCoord::new(0, 0, 1), CellCoord::new(0, 2, 1))));

    // Sparse and empty `owned_cells` footprints agree across `owns_coord`, `owns_coord_with_set`, and `overlaps_cell_box`.
    let sparse = make_region(
        SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(5, 5, 0)),
        Some(vec![CellCoord::new(1, 2, 0), CellCoord::new(4, 1, 0)]),
    );
    let owned_set = sparse.owned_cells_set();
    assert!(owned_set.is_some());
    for r in 0..6 {
        for c in 0..6 {
            let coord = CellCoord::new(r, c, 0);
            assert_eq!(sparse.owns_coord(coord), sparse.owns_coord_with_set(coord, owned_set.as_ref()));
        }
    }
    assert!(!sparse.overlaps_cell_box(SheetCellRange::new(CellCoord::new(2, 0, 0), CellCoord::new(3, 5, 0))));
    assert!(sparse.overlaps_cell_box(SheetCellRange::new(CellCoord::new(0, 2, 0), CellCoord::new(2, 2, 0))));

    let empty = make_region(SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(5, 5, 0)), Some(Vec::new()));
    assert!(!empty.overlaps_cell_box(SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(5, 5, 0))));
    Ok(())
}

#[test]
fn doc_hardening_and_scoping_invariants_hold() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::remap::pin_unscoped_info_hooks_with_id;
    use curvebook_doc::{
        BlandAltmanSpec, BootstrapCiSpec, ConstantValue, ContingencyTable, DescriptiveSpec, FloatingNote, LayoutSpec, MultivariateSpec,
        PartsOfWholeTable, PhysicalUnit, RectPt, ResultBootstrapDistribution, ResultCell, ResultTab, ResultTabKind, SummaryModeSupport,
        SurvivalTable, TableKind, TwoGroupMethod, TwoGroupSpec, analysis_uses_xy_x, analyzed_column_indices, summary_mode_support,
    };

    // 1. PartsOfWholeTable::fractions_for_series rescales without overflowing f64::MAX.
    let mut pow = PartsOfWholeTable::new(1, 2)?;
    pow.data_sets[0].cells[0][0] = Cell::number(1e308);
    pow.data_sets[0].cells[1][0] = Cell::number(1e308);
    let fracs = pow.fractions_for_series(0)?;
    assert_eq!(fracs.len(), 2);
    assert!((fracs[0].fraction - 0.5).abs() < 1e-12);
    assert!((fracs[1].fraction - 0.5).abs() < 1e-12);

    // 2. ContingencyTable::count_at rejects 2^64 and SurvivalTable::cohort_observations rejects 2^63.
    let mut cont = ContingencyTable::new(1, 1)?;
    cont.data_sets[0].cells[0][0] = Cell::number(2.0_f64.powi(64));
    assert!(cont.count_at(0, 0).is_err());

    let mut surv = SurvivalTable::new(1, 1)?;
    surv.times[0] = Cell::number(5.0);
    surv.event_code = i64::MAX;
    surv.cohorts[0].cells[0][0] = Cell::number(2.0_f64.powi(63));
    assert!(surv.cohort_observations(0).is_err());

    // 3. LayoutSpec::validate rejects to_points overflow and oversized callout markdown.
    let layout = LayoutSpec { unit: PhysicalUnit::Inches, width: 1e307, ..LayoutSpec::default() };
    assert!(layout.validate().is_err());

    // 4. InfoSheet::validate rejects oversized notes_markdown and ConstantValue::Text.
    let mut info = InfoSheet::new_preseeded("info-cap", "Info")?;
    info.notes_markdown = "x".repeat(curvebook_doc::info::MAX_INFO_NOTES_BYTES + 1);
    assert!(info.validate().is_err());
    info.notes_markdown.clear();
    assert!(info.set_constant("Huge", ConstantValue::Text("y".repeat(curvebook_doc::info::MAX_INFO_CONSTANT_TEXT_BYTES + 1)), None).is_err());

    // 5. ResultSheet::validate rejects out-of-range p-values and invalid bootstrap distributions.
    let mut rs = ResultSheet::new(AnalysisSpec::new("res-val", "data-1", AnalysisKind::DescriptiveStats(Default::default()))?)?;
    rs.tabs.push(ResultTab {
        id: String::from("t"),
        title: String::from("T"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("P")],
        row_labels: Vec::new(),
        rows: vec![vec![ResultCell::PValue { raw: 1.5, formatted: String::from("1.5"), stars: String::new() }]],
        footnotes: Vec::new(),
    });
    assert!(rs.validate().is_err());
    rs.tabs.clear();
    rs.bootstrap_distributions.push(ResultBootstrapDistribution {
        metric: String::from("Diff"),
        method: Default::default(),
        estimate: 1.0,
        lower: 2.0,
        upper: 1.0,
        bootstrap_se: 0.5,
        confidence_percent: 95.0,
        resamples: 1000,
        seed: 42,
        support_min: 0.0,
        support_max: 3.0,
        density_points: Vec::new(),
    });
    assert!(rs.validate().is_err());

    // 6. SummaryModeSupport refuses normality_only DescriptiveStats and bootstrap_ci TwoGroupSpec.
    let norm_kind = AnalysisKind::DescriptiveStats(DescriptiveSpec { normality_only: true, ..Default::default() });
    assert!(summary_mode_support(&norm_kind, TableKind::Column, SubcolumnMode::MeanSdN).is_some_and(SummaryModeSupport::is_refused));
    let boot_kind = AnalysisKind::TwoGroupComparison(TwoGroupSpec {
        method: TwoGroupMethod::UnpairedT,
        bootstrap_ci: Some(BootstrapCiSpec::default()),
        ..Default::default()
    });
    assert!(summary_mode_support(&boot_kind, TableKind::Column, SubcolumnMode::MeanSdN).is_some_and(SummaryModeSupport::is_refused));

    // 7. analyzed_column_indices scopes OneSampleT to [0] and BlandAltman to [column_a, column_b].
    let col_ds = DataSheet::new("c1", "Cols", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 3)?))?;
    let one_sample = AnalysisSpec::new(
        "r1",
        "c1",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::OneSampleT { hypothetical: 0.0 }, ..Default::default() }),
    )?;
    assert_eq!(analyzed_column_indices(&col_ds, &one_sample), vec![0]);
    let ba = AnalysisSpec::new("r2", "c1", AnalysisKind::BlandAltman(BlandAltmanSpec { column_a: 1, column_b: 3, ..Default::default() }))?;
    assert_eq!(analyzed_column_indices(&col_ds, &ba), vec![1, 3]);
    let xy_ds = DataSheet::new("xy1", "XY", TableArchetype::Xy(curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 3, 3)?))?;
    let ba_xy_default =
        AnalysisSpec::new("r2-xy0", "xy1", AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(true), ..Default::default() }))?;
    assert_eq!(analyzed_column_indices(&xy_ds, &ba_xy_default), vec![0]);
    let ba_xy_col2 = AnalysisSpec::new(
        "r2-xy2",
        "xy1",
        AnalysisKind::BlandAltman(BlandAltmanSpec { xy_compare_x_vs_y: Some(true), xy_y_column: Some(2), ..Default::default() }),
    )?;
    assert_eq!(analyzed_column_indices(&xy_ds, &ba_xy_col2), vec![2]);
    assert!(analysis_uses_xy_x(&AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix {
        method: curvebook_doc::CorrelationMethod::Pearson
    })));

    // 8. pin_unscoped_info_hooks_with_id honors analyzable_data.info_sheet_id and pins derived floating_notes.
    let mut doc = ProjectDocument::new("PinDerived")?;
    doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Info 1")?)?;
    doc.add_data_sheet(DataSheet::new("d1", "D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?))?)?;
    let mut derived = DataSheet::new("r-paired", "Derived", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?))?;
    derived.info_sheet_id = Some(SheetId::new("info-1"));
    let mut rs_paired = ResultSheet::new(AnalysisSpec::new("r-paired", "d1", AnalysisKind::DescriptiveStats(Default::default()))?)?;
    rs_paired.floating_notes.push(FloatingNote::new("n1", RectPt::new(0.0, 0.0, 100.0, 40.0), "val={{info:Dose}}"));
    rs_paired.analyzable_data = Some(derived);
    doc.add_result_sheet(rs_paired)?;
    let mut derived_unpaired =
        DataSheet::new("r-unpaired", "Derived2", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?))?;
    derived_unpaired.floating_notes.push(FloatingNote::new("n2", RectPt::new(0.0, 0.0, 100.0, 40.0), "val={{info:Dose}}"));
    let mut rs_unpaired = ResultSheet::new(AnalysisSpec::new("r-unpaired", "d1", AnalysisKind::DescriptiveStats(Default::default()))?)?;
    rs_unpaired.analyzable_data = Some(derived_unpaired);
    doc.add_result_sheet(rs_unpaired)?;
    pin_unscoped_info_hooks_with_id(&mut doc, &SheetId::new("fallback-info"));
    assert_eq!(doc.result_sheet(&SheetId::new("r-paired")).unwrap().floating_notes[0].body_markdown, "val={{info:Dose}}");
    assert_eq!(
        doc.result_sheet(&SheetId::new("r-unpaired")).unwrap().analyzable_data.as_ref().unwrap().floating_notes[0].body_markdown,
        "val={{info:fallback-info:Dose}}"
    );

    // 9. CB-729: first_non_finite_float catches non-finite values in ResultSheet::bootstrap_distributions.
    let mut boot_doc = ProjectDocument::new("BootNonFinite")?;
    boot_doc.add_data_sheet(DataSheet::new("d1", "D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2)?))?)?;
    let mut boot_rs = ResultSheet::new(AnalysisSpec::new("r-boot", "d1", AnalysisKind::DescriptiveStats(Default::default()))?)?;
    boot_rs.bootstrap_distributions.push(ResultBootstrapDistribution {
        metric: String::from("Diff"),
        estimate: f64::NAN,
        lower: 0.0,
        upper: 1.0,
        bootstrap_se: 0.2,
        confidence_percent: 95.0,
        resamples: 500,
        seed: 7,
        method: curvebook_doc::BootstrapCiMethod::Bca,
        density_points: vec![(0.0, 1.0)],
        support_min: 0.0,
        support_max: 1.0,
    });
    boot_doc.add_result_sheet(boot_rs)?;
    assert!(boot_doc.first_non_finite_float().is_some_and(|loc| loc.contains("bootstrap_distributions[0]")));
    boot_doc.result_sheet_mut(&SheetId::new("r-boot")).unwrap().bootstrap_distributions[0].estimate = 0.5;
    boot_doc.result_sheet_mut(&SheetId::new("r-boot")).unwrap().bootstrap_distributions[0].density_points = vec![(0.0, f64::INFINITY)];
    assert!(boot_doc.first_non_finite_float().is_some_and(|loc| loc.contains("density_points[0]")));
    Ok(())
}

#[test]
fn cb_855_figure_style_exclusion_notes_date_and_axis_link_validation() -> TestRes {
    use curvebook_doc::{AxisLinkGroup, AxisSlot, FigureStyle, ResultBootstrapDistribution};

    // GraphSpec validates figure_style and reports non-finite style floats.
    let ds = make_col_sheet("d1", 1, 2)?;
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    spec.figure_style.type_roles.title_pt = Some(f64::NAN);
    assert_eq!(spec.first_non_finite_float(), Some("figure_style.type_roles.title_pt"));
    assert!(spec.validate_geometry_and_bounds().is_err());
    spec.figure_style.type_roles.title_pt = Some(-1.0);
    assert!(spec.validate_geometry_and_bounds().is_err());

    // ProjectDocument::validate and first_non_finite_float cover project figure_style.
    let mut doc = ProjectDocument::new("p")?;
    let mut style = FigureStyle::unified_v1();
    style.spacing.md_pt = Some(f64::INFINITY);
    doc.figure_style = Some(style);
    assert!(doc.validate().is_err());
    assert_eq!(doc.first_non_finite_float().as_deref(), Some("figure_style.spacing.md_pt"));
    doc.figure_style = None;
    assert!(doc.validate().is_ok());

    // Bootstrap distributions and axis-link manual limits are covered.
    let mut rs = ResultSheet::new(AnalysisSpec::new("r1", "d1", AnalysisKind::DescriptiveStats(Default::default()))?)?;
    rs.bootstrap_distributions.push(ResultBootstrapDistribution {
        metric: String::from("mean_diff"),
        estimate: 0.0,
        lower: -1.0,
        upper: 1.0,
        bootstrap_se: 0.5,
        confidence_percent: 95.0,
        resamples: 100,
        seed: 1,
        method: curvebook_doc::BootstrapCiMethod::Percentile,
        density_points: vec![(0.0, f64::NAN)],
        support_min: -1.0,
        support_max: 1.0,
    });
    doc.result_sheets.push(rs);
    assert!(doc.first_non_finite_float().is_some_and(|loc| loc.contains("bootstrap_distributions")));
    doc.result_sheets.clear();
    doc.axis_link_groups.push(AxisLinkGroup {
        id: String::from("g"),
        name: String::from("g"),
        axis_slot: AxisSlot::Y,
        members: Vec::new(),
        manual_limits: Some((0.0, f64::NAN)),
    });
    assert!(doc.first_non_finite_float().is_some_and(|loc| loc.contains("manual_limits")));

    // Deserialization rejects invalid axis_link_groups (duplicate ids).
    doc.axis_link_groups = vec![
        AxisLinkGroup { id: String::from("g"), name: String::from("a"), axis_slot: AxisSlot::Y, members: Vec::new(), manual_limits: None },
        AxisLinkGroup { id: String::from("g"), name: String::from("b"), axis_slot: AxisSlot::Y, members: Vec::new(), manual_limits: None },
    ];
    let json = serde_json::to_string(&doc)?;
    assert!(serde_json::from_str::<ProjectDocument>(&json).is_err());

    // DataSheet::validate checks exclusion_notes coordinates and uniqueness.
    let mut sheet = make_col_sheet("d2", 1, 2)?;
    let note = |row| CellExclusionNote {
        coord: CellCoord::new(row, 0, 0),
        reason_tag: String::from("x"),
        note: String::from("n"),
        timestamp_utc: String::from("2026-01-01T00:00:00Z"),
    };
    sheet.exclusion_notes.push(note(99));
    assert!(sheet.validate().is_err());
    sheet.exclusion_notes = vec![note(0), note(0)];
    assert!(sheet.validate().is_err());
    sheet.exclusion_notes = vec![note(1)];
    assert!(sheet.validate().is_ok());

    // ConstantValue::Date is length-bounded like Text.
    let too_long = "d".repeat(65_537);
    assert!(InfoConstant::new("when", ConstantValue::Date(too_long), None).is_err());
    Ok(())
}

#[test]
fn cb_859_estimation_paired_lines_has_single_serialized_source_of_truth() -> TestRes {
    let ds = make_col_sheet("d1", 1, 2)?;
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    spec.estimation.paired_lines = true;
    let json = serde_json::to_value(&spec)?;
    assert!(json.get("estimation_paired_lines").is_none());
    assert_eq!(json["estimation"]["paired_lines"], serde_json::json!(true));
    let back: GraphSpec = serde_json::from_value(json)?;
    assert!(back.estimation.paired_lines);

    // Turning the flag off round-trips as off (no one-way OR resurrecting it).
    spec.estimation.paired_lines = false;
    let back: GraphSpec = serde_json::from_value(serde_json::to_value(&spec)?)?;
    assert!(!back.estimation.paired_lines);

    // Legacy files carrying only the old top-level flag migrate on read.
    let mut legacy = serde_json::to_value(&spec)?;
    legacy["estimation_paired_lines"] = serde_json::json!(true);
    let migrated: GraphSpec = serde_json::from_value(legacy)?;
    assert!(migrated.estimation.paired_lines);
    assert!(serde_json::to_value(&migrated)?.get("estimation_paired_lines").is_none());
    Ok(())
}

#[test]
fn cb_861_survival_table_rejects_colliding_status_codes() -> TestRes {
    let mut table = SurvivalTable::new(1, 2)?;
    assert!(table.validate().is_ok());
    table.censored_code = table.event_code;
    assert!(table.validate().is_err());
    Ok(())
}

#[test]
fn cb_878_categorical_token_is_canonical_across_cell_kinds() {
    assert_eq!(Cell::number(-0.0).categorical_token().as_deref(), Some("0"));
    assert_eq!(Cell::number(0.0).categorical_token().as_deref(), Some("0"));
    assert_eq!(Cell::number(3.0).categorical_token().as_deref(), Some("3"));
    assert_eq!(Cell::number(2.5).categorical_token().as_deref(), Some("2.5"));
    assert_eq!(Cell::text("  ctl ").categorical_token().as_deref(), Some("ctl"));
    assert_eq!(Cell::text("   ").categorical_token(), None);
    assert_eq!(Cell::empty().categorical_token(), None);
    let mut excluded = Cell::number(1.0);
    excluded.excluded = true;
    assert_eq!(excluded.categorical_token(), None);
    assert_eq!(excluded.value.categorical_token().as_deref(), Some("1"));
    assert_eq!(CellValue::Number(f64::NAN).categorical_token(), None);
}
