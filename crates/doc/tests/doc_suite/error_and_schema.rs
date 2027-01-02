//! Verification tests for structured L1 error codes, `RemediationKind`, and Draft 2020-12 JSON Schema helpers (`C2`).

use curvebook_doc::analysis::ALL_ANALYSIS_DESCRIPTORS;
use curvebook_doc::layout::{LayoutItemLimitError, MAX_LAYOUT_ITEMS};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistItem, ChecklistStatus, ColumnDesignHint, ColumnTable, ContingencyTable, DRAFT_2020_12_SCHEMA_URI,
    DataSetColumn, DataSheet, DemingErrorSpec, DocError, ErrorCategory, ErrorCode, GroupedTable, JournalWidthPreset, JsonSchema, LayoutItem,
    LayoutSpec, LinearRegressionSpec, MAX_SUBCOLUMNS, MultipleVariablesTable, NestedTable, PROJECT_DOCUMENT_SCHEMA_ID, PartsOfWholeTable,
    ProjectDocument, RectPt, RemediationKind, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SequenceProgression, SheetId,
    SubcolumnMode, SurvivalTable, TableArchetype, VariableColumn, XColumnMode, XyTable, array_schema, bool_schema, enum_schema, integer_schema,
    number_schema, object_schema, project_document_schema, string_schema, transpose_cell_grid,
};
use serde_json::json;

#[test]
fn error_code_canonical_roundtrip_and_categories() {
    for code in ErrorCode::ALL {
        let s = code.as_str();
        assert_eq!(code.to_string(), s);
        let json = serde_json::to_value(code).expect("serialize ErrorCode");
        assert_eq!(json, serde_json::Value::String(s.to_owned()));
        let decoded: ErrorCode = serde_json::from_value(json).expect("deserialize ErrorCode");
        assert_eq!(decoded, code);
        assert_eq!(ErrorCode::from_code_str(s), code);
    }

    assert_eq!(ErrorCode::BadInput.category(), ErrorCategory::Input);
    assert_eq!(ErrorCode::NotFound.category(), ErrorCategory::State);
    assert_eq!(ErrorCode::AlreadyExists.category(), ErrorCategory::State);
    assert_eq!(ErrorCode::Conflict.category(), ErrorCategory::State);
    assert_eq!(ErrorCode::FrozenSheet.category(), ErrorCategory::State);
    assert_eq!(ErrorCode::CycleDetected.category(), ErrorCategory::State);
    assert_eq!(ErrorCode::UnsupportedFormat.category(), ErrorCategory::Format);
    assert_eq!(ErrorCode::UnsupportedVersion.category(), ErrorCategory::Format);
    assert_eq!(ErrorCode::CorruptData.category(), ErrorCategory::Format);
    assert_eq!(ErrorCode::IoError.category(), ErrorCategory::Io);
    assert_eq!(ErrorCode::PathEscape.category(), ErrorCategory::Policy);
    assert_eq!(ErrorCode::ResourceLimit.category(), ErrorCategory::Policy);
    assert_eq!(ErrorCode::SolverFailed.category(), ErrorCategory::Compute);
    assert_eq!(ErrorCode::InsufficientData.category(), ErrorCategory::Compute);
    assert_eq!(ErrorCode::Cancelled.category(), ErrorCategory::Compute);
    assert_eq!(ErrorCode::InternalPanic.category(), ErrorCategory::Internal);
    assert_eq!(ErrorCode::InternalError.category(), ErrorCategory::Internal);
}

#[test]
fn legacy_freeform_result_status_codes_deserialize_cleanly() {
    let analysis_err: ResultStatus = serde_json::from_value(json!({
        "Failed": { "code": "analysis_error", "message": "did not converge" }
    }))
    .expect("legacy analysis_error");
    assert_eq!(analysis_err, ResultStatus::Failed { code: ErrorCode::SolverFailed, message: String::from("did not converge") });

    let missing_source: ResultStatus = serde_json::from_value(json!({
        "Failed": { "code": "missing_source", "message": "missing source table" }
    }))
    .expect("legacy missing_source");
    assert_eq!(missing_source, ResultStatus::Failed { code: ErrorCode::NotFound, message: String::from("missing source table") });

    let unknown_legacy: ResultStatus = serde_json::from_value(json!({
        "Failed": { "code": "E_TEST_LEGACY", "message": "historical snapshot error" }
    }))
    .expect("unknown legacy string maps to InternalError");
    assert_eq!(unknown_legacy, ResultStatus::Failed { code: ErrorCode::InternalError, message: String::from("historical snapshot error") });
}

#[test]
fn checklist_item_remediation_is_backwards_compatible_when_omitted() {
    let legacy_json = json!({
        "assumption": "Equal variances",
        "status": "Violated",
        "diagnostic_metric": "F = 9.1, p = 0.003",
        "explanation": "Variance differs significantly."
    });
    let decoded: ChecklistItem = serde_json::from_value(legacy_json).expect("legacy ChecklistItem without remediation");
    assert_eq!(decoded.remediation, None);

    let reserialized = serde_json::to_value(&decoded).expect("serialize ChecklistItem");
    assert!(reserialized.get("remediation").is_none(), "remediation: None should skip_serializing_if");

    let with_remediation = ChecklistItem {
        assumption: String::from("Normality"),
        status: ChecklistStatus::Warn,
        diagnostic_metric: None,
        explanation: String::from("Non-normal"),
        remediation: Some(RemediationKind::MannWhitneyU),
    };
    let roundtrip: ChecklistItem = serde_json::from_value(serde_json::to_value(&with_remediation).unwrap()).unwrap();
    assert_eq!(roundtrip.remediation, Some(RemediationKind::MannWhitneyU));
}

#[test]
fn schema_helpers_produce_valid_draft_2020_12_json() {
    let node = object_schema(
        vec![
            ("name", string_schema()),
            ("enabled", bool_schema()),
            ("weight", number_schema()),
            ("count", integer_schema()),
            ("tags", array_schema(string_schema())),
            ("mode", enum_schema(&["fast", "accurate"])),
        ],
        &["name", "mode"],
        false,
    );
    let val = serde_json::to_value(&node).expect("serialize SchemaNode");
    assert_eq!(val["type"], "object");
    assert_eq!(val["additionalProperties"], false);
    assert_eq!(val["required"], json!(["name", "mode"]));
    assert_eq!(val["properties"]["enabled"]["type"], "boolean");
    assert_eq!(val["properties"]["weight"]["type"], "number");
    assert_eq!(val["properties"]["count"]["type"], "integer");
    assert_eq!(val["properties"]["tags"]["type"], "array");
    assert_eq!(val["properties"]["tags"]["items"]["type"], "string");
    assert_eq!(val["properties"]["mode"]["enum"], json!(["fast", "accurate"]));

    let doc_schema = project_document_schema();
    assert_eq!(ProjectDocument::json_schema(), doc_schema);
    let doc_val = serde_json::to_value(&doc_schema).expect("serialize ProjectDocument schema");
    assert_eq!(doc_val["$schema"], DRAFT_2020_12_SCHEMA_URI);
    assert_eq!(doc_val["$id"], PROJECT_DOCUMENT_SCHEMA_ID);
    assert_eq!(doc_val["title"], "ProjectDocument");
    assert_eq!(doc_val["type"], "object");
    assert!(doc_val["$defs"]["ErrorCode"]["enum"].as_array().expect("ErrorCode enum").len() == ErrorCode::ALL.len());
    assert!(doc_val["$defs"]["RemediationKind"]["enum"].as_array().expect("RemediationKind enum").len() == RemediationKind::ALL.len());
    assert!(doc_val["$defs"]["ChecklistItem"]["properties"]["remediation"].is_object());
    assert!(doc_val["$defs"]["ResultStatus"]["oneOf"].is_array());

    // Every AnalysisKind variant (including R18 FitSplineLowess, SimpleLogisticRegression, LeveneTest) appears in AnalysisSpec.kind schema.
    let kind_prop = doc_schema.defs.get("AnalysisSpec").expect("AnalysisSpec $def").properties.get("kind").expect("kind property");
    assert_eq!(kind_prop.any_of.len(), 2);
    let (power_props, other_props) = (&kind_prop.any_of[0].properties, &kind_prop.any_of[1].properties);
    for req in ["FitSplineLowess", "SimpleLogisticRegression", "LeveneTest"] {
        assert!(other_props.contains_key(req), "missing {req} in schema");
    }
    assert!(power_props.contains_key("PowerAnalysis"));
    for desc in &ALL_ANALYSIS_DESCRIPTORS {
        assert!(power_props.contains_key(desc.serde_variant) || other_props.contains_key(desc.serde_variant), "missing {}", desc.serde_variant);
    }
    assert_eq!(power_props.len() + other_props.len(), ALL_ANALYSIS_DESCRIPTORS.len());
}

#[test]
fn layout_spec_enforces_max_layout_items_in_methods_and_serde() {
    let mut spec = LayoutSpec::from_preset(JournalWidthPreset::DoubleColumn174Mm);
    let make_callout = |i: usize| LayoutItem::TextCallout {
        id: format!("c-{i}"),
        markdown: format!("Note {i}"),
        bounds_pt: RectPt::new(10.0, 10.0, 40.0, 20.0),
        font_size_pt: 9.0,
    };

    for i in 0..MAX_LAYOUT_ITEMS {
        spec.add_item(make_callout(i)).expect("items up to MAX_LAYOUT_ITEMS should be accepted");
    }
    assert!(spec.validate_item_count().is_ok());

    let add_err = spec.add_item(make_callout(MAX_LAYOUT_ITEMS)).unwrap_err();
    assert_eq!(add_err, LayoutItemLimitError { count: MAX_LAYOUT_ITEMS + 1, max: MAX_LAYOUT_ITEMS });
    assert_eq!(spec.items.len(), MAX_LAYOUT_ITEMS);

    let at_limit_json = serde_json::to_value(&spec).expect("serialize LayoutSpec at limit");
    let decoded_ok: LayoutSpec = serde_json::from_value(at_limit_json).expect("deserialize LayoutSpec at limit");
    assert_eq!(decoded_ok.items.len(), MAX_LAYOUT_ITEMS);

    let extra_item = LayoutItem::LiveGraph {
        id: String::from("overflow-panel"),
        graph_sheet_id: SheetId::new("g-1"),
        bounds_pt: RectPt::new(0.0, 0.0, 50.0, 50.0),
        scale_percent: 100.0,
        badge_override: None,
    };
    spec.items.push(extra_item);
    assert_eq!(spec.validate_item_count(), Err(LayoutItemLimitError { count: MAX_LAYOUT_ITEMS + 1, max: MAX_LAYOUT_ITEMS }));

    let over_limit_json = serde_json::to_value(&spec).expect("serialize over-limit LayoutSpec");
    let serde_err = serde_json::from_value::<LayoutSpec>(over_limit_json).unwrap_err();
    assert!(serde_err.to_string().contains(&MAX_LAYOUT_ITEMS.to_string()), "unexpected serde error: {serde_err}");

    for i in (MAX_LAYOUT_ITEMS + 1)..500 {
        spec.items.push(make_callout(i));
    }
    let burst_json = serde_json::to_value(&spec).expect("serialize 500-item LayoutSpec");
    assert!(serde_json::from_value::<LayoutSpec>(burst_json).is_err());
}

#[test]
fn r1_s05_01_datasheet_and_serde_enforce_rectangular_and_subcolumn_invariants() {
    // 1. Ragged MultipleVariables rejected on DataSheet::new and serde deserialization.
    let mut mv = MultipleVariablesTable::new(2, 3).expect("valid mv");
    mv.variables[1].cells.pop();
    let mv_json = serde_json::to_value(&mv).expect("serialize ragged mv");
    assert!(serde_json::from_value::<MultipleVariablesTable>(mv_json.clone()).is_err());
    assert!(matches!(DataSheet::new("mv-rag", "Ragged MV", TableArchetype::MultipleVariables(mv)), Err(DocError::InvalidCellValue { .. })));

    // 2. Ragged XyTable (mismatched x_cells rows, subcolumn width, and non-empty row_titles).
    let mut xy_rows = XyTable::new(SubcolumnMode::Single, 1, 2).expect("valid xy");
    xy_rows.x_cells.pop();
    assert!(serde_json::from_value::<XyTable>(serde_json::to_value(&xy_rows).expect("serialize xy")).is_err());
    assert!(DataSheet::new("xy-rows", "Ragged XY", TableArchetype::Xy(xy_rows)).is_err());

    let mut xy_subs = XyTable::new(SubcolumnMode::Single, 1, 2).expect("valid xy");
    xy_subs.data_sets[0].cells[0].push(Cell::number(9.0));
    assert!(serde_json::from_value::<XyTable>(serde_json::to_value(&xy_subs).expect("serialize xy subs")).is_err());
    assert!(DataSheet::new("xy-subs", "Bad Subcols", TableArchetype::Xy(xy_subs)).is_err());

    let mut xy_titles = XyTable::new(SubcolumnMode::Single, 1, 2).expect("valid xy");
    xy_titles.row_titles = vec![String::from("only-one")];
    assert!(DataSheet::new("xy-titles", "Bad RowTitles", TableArchetype::Xy(xy_titles)).is_err());

    // Empty row_titles (legacy omitted) remains valid, and GeneratedSequence with 0-wide or 1-wide x_cells remains valid.
    let mut xy_seq = XyTable::new(SubcolumnMode::Single, 1, 2).expect("valid xy");
    xy_seq.row_titles.clear();
    xy_seq.x_mode = XColumnMode::GeneratedSequence { start: 0.0, step: 1.0, progression: SequenceProgression::Arithmetic };
    let seq_sheet = DataSheet::new("xy-seq", "Generated XY", TableArchetype::Xy(xy_seq)).expect("1-wide GeneratedSequence");
    let seq_round: DataSheet = serde_json::from_value(serde_json::to_value(&seq_sheet).expect("ser")).expect("de");
    assert_eq!(seq_round.archetype.row_count(), 2);

    // 3. Disallowed SubcolumnMode on Column / Grouped rejected on DataSheet::new and serde.
    let col_bad_json = json!({
        "design_hint": "UnpairedReplicates",
        "subcolumn_mode": { "RawReplicates": 3 },
        "row_titles": ["", ""],
        "row_titles_expanded": false,
        "data_sets": [{ "title": "A", "cells": [[], []] }]
    });
    assert!(serde_json::from_value::<ColumnTable>(col_bad_json).is_err());

    let mut col_bad = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("valid col");
    col_bad.subcolumn_mode = SubcolumnMode::RawReplicates(3);
    assert!(matches!(DataSheet::new("col-bad", "Bad Column Mode", TableArchetype::Column(col_bad)), Err(DocError::IncompatibleSubcolumnMode { .. })));

    let mut grp_bad = GroupedTable::new(SubcolumnMode::RawReplicates(2), 1, 2).expect("valid grp");
    grp_bad.subcolumn_mode = SubcolumnMode::Single;
    assert!(serde_json::from_value::<GroupedTable>(serde_json::to_value(&grp_bad).expect("ser grp")).is_err());
    assert!(matches!(
        DataSheet::new("grp-bad", "Bad Grouped Mode", TableArchetype::Grouped(grp_bad)),
        Err(DocError::IncompatibleSubcolumnMode { .. })
    ));

    // 4. Ragged Grouped row_numeric_spacing, Contingency, Survival, PartsOfWhole, Nested rejected.
    let mut grp_sp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 1, 2).expect("valid grp");
    grp_sp.row_numeric_spacing = Some(vec![Some(1.0)]);
    assert!(DataSheet::new("grp-sp", "Bad Spacing", TableArchetype::Grouped(grp_sp)).is_err());

    let mut cont = ContingencyTable::new(2, 2).expect("valid contingency");
    cont.data_sets[1].cells.push(vec![Cell::number(1.0)]);
    assert!(DataSheet::new("cont-rag", "Ragged Cont", TableArchetype::Contingency(cont)).is_err());

    let mut surv = SurvivalTable::new(1, 2).expect("valid surv");
    surv.times.pop();
    assert!(DataSheet::new("surv-rag", "Ragged Surv", TableArchetype::Survival(surv)).is_err());

    let mut pow = PartsOfWholeTable::new(1, 2).expect("valid pow");
    pow.slice_labels = vec![String::from("OnlyOne")];
    assert!(DataSheet::new("pow-rag", "Bad Labels", TableArchetype::PartsOfWhole(pow)).is_err());

    let mut nested = NestedTable::new(1, 2, 2).expect("valid nested");
    nested.groups[0].cells[1].pop();
    assert!(DataSheet::new("nest-rag", "Ragged Nested", TableArchetype::Nested(nested)).is_err());

    // 5. DataSheet JSON payload with ragged dataset rejects cleanly during serde::Deserialize
    //    (start from a valid serialized sheet and mutate only one column length; CB-1955).
    let base_mv = MultipleVariablesTable::new(2, 2).expect("valid mv");
    let valid_sheet = DataSheet::new("forged", "Forged", TableArchetype::MultipleVariables(base_mv)).expect("valid sheet");
    let valid_json = serde_json::to_value(&valid_sheet).expect("serialize valid sheet");
    assert!(serde_json::from_value::<DataSheet>(valid_json.clone()).is_ok(), "baseline serialized sheet must deserialize cleanly");
    let mut forged_sheet = valid_json;
    forged_sheet["archetype"]["MultipleVariables"]["variables"][1]["cells"] = json!([]);
    let err = serde_json::from_value::<DataSheet>(forged_sheet).expect_err("ragged variable column must fail deserialization");
    let msg = err.to_string();
    assert!(msg.contains("cells.len()") || msg.contains("row") || msg.contains("length"), "unexpected error for ragged MV column: {msg}");
    let _ = (DataSetColumn::new("T", 0, 1).expect("empty col"), VariableColumn::new("V", 0).expect("empty var"));
}

#[test]
fn r1_s05_03_x_column_mode_validated_on_ctor_and_serde() {
    let zero_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(0) };
    assert!(matches!(zero_mode.validate(), Err(DocError::InvalidSubcolumnCount { count: 0 })));

    let over_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::RawReplicates(MAX_SUBCOLUMNS + 1) };
    assert!(matches!(over_mode.validate(), Err(DocError::TooManySubcolumns { .. })));

    let forged_huge = json!({ "Numbers": { "subcolumn_mode": { "RawReplicates": usize::MAX } } });
    assert!(serde_json::from_value::<XColumnMode>(forged_huge).is_err());

    let forged_zero = json!({ "Numbers": { "subcolumn_mode": { "RawReplicates": 0 } } });
    assert!(serde_json::from_value::<XColumnMode>(forged_zero).is_err());

    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).expect("valid xy");
    xy.x_mode = over_mode;
    assert!(matches!(DataSheet::new("xy-over-x", "Over X", TableArchetype::Xy(xy)), Err(DocError::TooManySubcolumns { .. })));
}

#[test]
fn r1_s05_02_transpose_ragged_cell_grid_is_bounded() {
    let mut grid = Vec::with_capacity(1_001);
    grid.push((0..1_000).map(|i| Cell::number(i as f64)).collect::<Vec<_>>());
    for r in 0..1_000 {
        grid.push(vec![Cell::number((1_000 + r) as f64)]);
    }
    let input_cells: usize = grid.iter().map(Vec::len).sum();
    assert_eq!(input_cells, 2_000);

    let transposed = transpose_cell_grid(&grid);
    let out_cells: usize = transposed.iter().map(Vec::len).sum();
    assert!(out_cells <= 2 * input_cells, "expected bounded output <= {}, got {out_cells}", 2 * input_cells);
    assert_eq!(transposed.len(), 1_000);
    assert_eq!(transposed[0].len(), 1_001);
    assert_eq!(transposed[1].len(), 1);
    assert_eq!(transposed[999].len(), 1);
    assert_eq!(transposed[999][0].active_number(), Some(999.0));
    assert_eq!(transposed[0][1_000].active_number(), Some(1_999.0));

    // Empty input stays empty; rectangular involution still holds.
    assert!(transpose_cell_grid(&[]).is_empty());
    let rect = vec![vec![Cell::number(1.0), Cell::number(2.0), Cell::number(3.0)], vec![Cell::number(4.0), Cell::number(5.0), Cell::number(6.0)]];
    assert_eq!(transpose_cell_grid(&transpose_cell_grid(&rect)), rect);
}

#[test]
fn non_finite_linear_regression_and_result_pvalue_rejected() {
    let cases = [
        (LinearRegressionSpec { fixed_point: Some((f64::NAN, 0.0)), ..Default::default() }, "analysis.fixed_point.x0"),
        (LinearRegressionSpec { fixed_point: Some((0.0, f64::INFINITY)), ..Default::default() }, "analysis.fixed_point.y0"),
        (
            LinearRegressionSpec {
                deming_model_ii: true,
                deming_error: DemingErrorSpec::StandardDeviations { sd_x: f64::NAN, sd_y: 1.0 },
                ..Default::default()
            },
            "analysis.deming_error.sd_x",
        ),
        (
            LinearRegressionSpec {
                deming_model_ii: true,
                deming_error: DemingErrorSpec::StandardDeviations { sd_x: 1.0, sd_y: f64::NEG_INFINITY },
                ..Default::default()
            },
            "analysis.deming_error.sd_y",
        ),
        (
            LinearRegressionSpec {
                deming_model_ii: true,
                deming_error: DemingErrorSpec::VarianceRatio { lambda: f64::INFINITY },
                ..Default::default()
            },
            "analysis.deming_error.lambda",
        ),
    ];
    for (spec, expected_path) in cases {
        let kind = AnalysisKind::LinearRegression(spec);
        assert!(AnalysisSpec::new("lin-bad", "data-1", kind.clone()).is_err(), "{expected_path}");
        let mut raw = AnalysisSpec::new("lin-raw", "data-1", AnalysisKind::LinearRegression(Default::default())).unwrap();
        raw.kind = kind;
        assert_eq!(raw.first_non_finite_float().as_deref(), Some(expected_path));
        assert!(raw.validate_structural().is_err());
        let mut doc = ProjectDocument::new("Finite Check").unwrap();
        let mut rs = ResultSheet::new(AnalysisSpec::new("lin-rs", "data-1", AnalysisKind::LinearRegression(Default::default())).unwrap()).unwrap();
        rs.analysis.kind = raw.kind;
        doc.result_sheets.push(rs);
        assert_eq!(doc.first_non_finite_float().as_deref(), Some(format!("lin-rs.{expected_path}").as_str()));
    }
    let valid = LinearRegressionSpec {
        deming_model_ii: true,
        fixed_point: Some((1.5, 2.5)),
        deming_error: DemingErrorSpec::StandardDeviations { sd_x: 0.5, sd_y: 0.25 },
        ..Default::default()
    };
    assert_eq!(AnalysisSpec::new("lin-ok", "data-1", AnalysisKind::LinearRegression(valid)).unwrap().first_non_finite_float(), None);

    let make_p_sheet = |raw: f64| {
        let mut rs = ResultSheet::new(AnalysisSpec::new("res-p", "data-1", AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
        rs.tabs.push(ResultTab {
            id: String::from("summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("P value")],
            row_labels: vec![String::from("Row 1")],
            rows: vec![vec![ResultCell::PValue { raw, formatted: String::from("0.0123"), stars: String::from("*") }]],
            footnotes: Vec::new(),
        });
        rs
    };
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(matches!(make_p_sheet(bad).validate(), Err(DocError::InvalidResultSheet { reason: "result.tabs.rows.p_value" })), "{bad:?}");
    }
    make_p_sheet(0.0123).validate().unwrap();

    // Bayes factor finite-float check reports only NaN/±Inf, not finite non-positive values.
    for finite_r in [-1.0, 0.0, std::f64::consts::FRAC_1_SQRT_2] {
        let mut s = AnalysisSpec::new(
            "tg-bf-finite",
            "data-1",
            AnalysisKind::TwoGroupComparison(curvebook_doc::TwoGroupSpec {
                bayes_factor: Some(curvebook_doc::BayesFactorSpec { prior_scale_r: finite_r }),
                ..Default::default()
            }),
        )
        .unwrap();
        assert_eq!(s.first_non_finite_float(), None, "finite prior_scale_r={finite_r} must not fail finite check");
        s.kind = AnalysisKind::TwoGroupComparison(curvebook_doc::TwoGroupSpec {
            bayes_factor: Some(curvebook_doc::BayesFactorSpec { prior_scale_r: f64::NAN }),
            ..Default::default()
        });
        assert_eq!(s.first_non_finite_float().as_deref(), Some("analysis.bayes_factor.prior_scale_r"));
    }
}

#[test]
fn default_specs_always_emit_explicit_method_multiplicity_and_error_bar_metric_keys() {
    let tg_json = serde_json::to_value(curvebook_doc::TwoGroupSpec::default()).unwrap();
    let tg_obj = tg_json.as_object().expect("TwoGroupSpec JSON object");
    assert!(tg_obj.contains_key("method"), "TwoGroupSpec::default() must always serialize `method`");
    assert!(tg_obj.contains_key("two_tailed"), "TwoGroupSpec::default() must always serialize `two_tailed`");
    assert!(tg_obj.contains_key("compute_effect_sizes"), "TwoGroupSpec::default() must always serialize `compute_effect_sizes`");

    let anova_json = serde_json::to_value(curvebook_doc::OneWayAnovaSpec::default()).unwrap();
    let anova_obj = anova_json.as_object().expect("OneWayAnovaSpec JSON object");
    assert!(anova_obj.contains_key("method"), "OneWayAnovaSpec::default() must always serialize `method`");
    assert!(anova_obj.contains_key("multiplicity"), "OneWayAnovaSpec::default() must always serialize `multiplicity`");
    let mult_obj = anova_obj["multiplicity"].as_object().expect("OneWayAnovaSpec.multiplicity JSON object");
    assert!(mult_obj.contains_key("method"), "MultiplicitySpec::default() must always serialize `method`");
    assert!(mult_obj.contains_key("threshold"), "MultiplicitySpec::default() must always serialize `threshold`");
    assert!(mult_obj.contains_key("report_confidence_intervals"), "MultiplicitySpec::default() must always serialize `report_confidence_intervals`");

    let eb_json = serde_json::to_value(curvebook_doc::ErrorBarSpec::default()).unwrap();
    let eb_obj = eb_json.as_object().expect("ErrorBarSpec JSON object");
    assert!(eb_obj.contains_key("metric"), "ErrorBarSpec::default() must always serialize `metric`");
    assert!(eb_obj.contains_key("direction"), "ErrorBarSpec::default() must always serialize `direction`");

    let eq_json = serde_json::to_value(curvebook_doc::EquivalenceSpec::new(-0.5, 0.5, curvebook_doc::EquivalenceBoundsUnit::Raw)).unwrap();
    let eq_obj = eq_json.as_object().expect("EquivalenceSpec JSON object");
    assert!(eq_obj.contains_key("lower") && eq_obj.contains_key("upper") && eq_obj.contains_key("unit"));

    let roc_json = serde_json::to_value(curvebook_doc::RocSpec::default()).unwrap();
    assert!(roc_json.as_object().expect("RocSpec JSON object").contains_key("ci_method"));

    let spec = AnalysisSpec::new("res-guard", "data-1", AnalysisKind::OneWayAnova(curvebook_doc::OneWayAnovaSpec::default())).unwrap();
    let spec_json = serde_json::to_value(&spec).unwrap();
    let spec_obj = spec_json.as_object().expect("AnalysisSpec JSON object");
    for key in ["id", "source_sheet_id", "confidence_level", "p_value_format", "show_significance_stars", "kind"] {
        assert!(spec_obj.contains_key(key), "AnalysisSpec must always serialize `{key}`");
    }
}

#[test]
fn explicit_legacy_default_specs_deserialize_without_consulting_rust_defaults() {
    let tg: curvebook_doc::TwoGroupSpec = serde_json::from_str(r#"{"method":"UnpairedT","two_tailed":true,"compute_effect_sizes":true}"#).unwrap();
    assert_eq!(tg.method, curvebook_doc::TwoGroupMethod::UnpairedT);

    let anova: curvebook_doc::OneWayAnovaSpec = serde_json::from_str(
        r#"{"method":"OrdinaryAnova","compute_effect_sizes":false,"multiplicity":{"method":"None","threshold":0.05,"report_confidence_intervals":true}}"#,
    )
    .unwrap();
    assert_eq!(anova.method, curvebook_doc::OneWayMethod::OrdinaryAnova);
    assert_eq!(anova.multiplicity.method, curvebook_doc::MultiplicityMethod::None);

    let eb: curvebook_doc::ErrorBarSpec =
        serde_json::from_str(r#"{"metric":"Sd","direction":"Both","dash_style":"Solid","stroke_width_pt":1.0,"cap_width_pt":4.0,"color":null}"#)
            .unwrap();
    assert_eq!(eb.metric, curvebook_doc::ErrorBarMetric::Sd);
}

#[test]
fn pre10_storage_contract_sort_copy_and_memory_footprint() {
    use std::collections::BTreeMap;

    use curvebook_doc::analysis::AlternativeHypothesis;
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, ConfidenceLevel, ContingencySpec, DataSheet, ErrorBarMetric, ErrorBarSpec,
        FigureStyleProfile, GraphSheet, GraphSpec, LevelNumbering, MultiplicitySpec, ProjectDocument, ResultSheet, ResultStatus,
        SeriesStyleOverrideFlags, SheetId, SmallNErrorBars, SurvivalAnalysisSpec, SurvivalOtherValuePolicy, TableArchetype, TransformAnalysisSpec,
        TwoGroupMethod, TwoGroupSpec, remap_document_sheet_ids, settle_spec_level_references,
    };

    // ConfidenceLevel boundary refusals (R39.6) and exact decimal round-trip.
    for invalid in [0.0_f64, 0.009, 99.991, 100.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(ConfidenceLevel::new(invalid).is_err(), "expected refusal for confidence level {invalid}");
    }
    for valid in [90.0_f64, 99.9] {
        let level = ConfidenceLevel::new(valid).unwrap();
        let json = serde_json::to_string(&level).unwrap();
        let roundtripped: ConfidenceLevel = serde_json::from_str(&json).unwrap();
        assert_eq!(roundtripped.percent().to_bits(), valid.to_bits());
    }

    // Build a 200-row table and measure metadata overhead of linked results/graphs (no row duplication per mark).
    let mut base_doc = ProjectDocument::new("Storage Contract").unwrap();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 200).unwrap();
    col.data_sets[0].title = String::from("Control");
    col.data_sets[1].title = String::from("Treated");
    for r in 0..200 {
        col.data_sets[0].cells[r][0] = Cell::number(r as f64);
        col.data_sets[1].cells[r][0] = Cell::number(r as f64 + 2.5);
    }
    col.data_sets[0].cells[0][0] = Cell::excluded_number(0.0);
    base_doc.add_data_sheet(DataSheet::new("ds-1", "Assay", TableArchetype::Column(col)).unwrap()).unwrap();
    let base_bytes = serde_json::to_vec(&base_doc).unwrap().len();

    let mut full_doc = base_doc.clone();
    let mut tg_spec = AnalysisSpec::new(
        "res-tg",
        "ds-1",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec {
            method: TwoGroupMethod::WelchT,
            two_tailed: false,
            alternative: Some(AlternativeHypothesis::Greater),
            ..TwoGroupSpec::default()
        }),
    )
    .unwrap();
    tg_spec.confidence_level = ConfidenceLevel::new(99.9).unwrap();
    tg_spec.level_numbering = vec![LevelNumbering::single(0, vec![String::from("Control"), String::from("Treated")])];
    let mut tg_res = ResultSheet::new(tg_spec).unwrap();
    tg_res.frozen = true;
    tg_res.status = ResultStatus::FrozenStale;
    full_doc.result_sheets.push(tg_res);
    let imp_spec = AnalysisSpec::new(
        "res-imp",
        "ds-1",
        AnalysisKind::ImportedSnapshot(curvebook_doc::ImportedSnapshotSpec { original_kind_label: String::from("Unpaired t test") }),
    )
    .unwrap();
    full_doc.result_sheets.push(ResultSheet::new_imported(imp_spec, "pzfx", "Unpaired t test", "Imported snapshot fixture").unwrap());

    let cont = ContingencySpec { null_proportion: Some(0.25), expected_proportions: Some(vec![0.2, 0.3, 0.5]), ..ContingencySpec::default() };
    full_doc.result_sheets.push(ResultSheet::new(AnalysisSpec::new("res-cont", "ds-1", AnalysisKind::Contingency(cont)).unwrap()).unwrap());

    let km = SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: MultiplicitySpec::default(),
        mv_time_column: None,
        mv_status_column: None,
        mv_group_column: None,
        status_codes: Some(curvebook_doc::SurvivalStatusCodes {
            event: Some(curvebook_doc::SurvivalStatusCode::Number(2.0)),
            censored: Some(curvebook_doc::SurvivalStatusCode::Number(9.0)),
        }),
        treat_other_as: SurvivalOtherValuePolicy::Exclude,
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
        display_metric: None,
    };
    full_doc.result_sheets.push(ResultSheet::new(AnalysisSpec::new("res-km", "ds-1", AnalysisKind::Survival(km)).unwrap()).unwrap());

    let sim_spec = AnalysisSpec::new(
        "res-sim",
        "ds-1",
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate {
            seed: 424_242,
            row_count: 10,
            replicates: 3,
            x_min: 0.0,
            x_max: 9.0,
            equation_id: String::from("line"),
            parameters: vec![(String::from("slope"), 1.0)],
            noise: curvebook_doc::SimulationNoise::None,
            simulation_mode: None,
        }),
    )
    .unwrap();
    full_doc.result_sheets.push(ResultSheet::new(sim_spec).unwrap());

    let mut graph_spec = GraphSpec::default_for_data_sheet(&full_doc.data_sheets[0]);
    graph_spec.figure_style.profile = FigureStyleProfile::UnifiedV1;
    // Retired `"LegacyV1"` payloads from 0.x archives deserialize cleanly as `UnifiedV1` and re-serialize as `"UnifiedV1"`.
    let legacy_profile: FigureStyleProfile = serde_json::from_str("\"LegacyV1\"").unwrap();
    assert_eq!(legacy_profile, FigureStyleProfile::UnifiedV1);
    assert_eq!(serde_json::to_string(&legacy_profile).unwrap(), "\"UnifiedV1\"");
    let legacy_style: curvebook_doc::FigureStyle = serde_json::from_str(r#"{"profile":"LegacyV1"}"#).unwrap();
    assert_eq!(legacy_style.profile, FigureStyleProfile::UnifiedV1);
    // Retired `"Pass"` checklist statuses from pre-1.0 archives deserialize cleanly as `ChecklistStatus::Info`.
    let legacy_status: ChecklistStatus = serde_json::from_str("\"Pass\"").unwrap();
    assert_eq!(legacy_status, ChecklistStatus::Info);
    assert_eq!(serde_json::to_string(&legacy_status).unwrap(), "\"Info\"");
    let legacy_item: ChecklistItem =
        serde_json::from_str(r#"{"assumption":"Normality","status":"Pass","diagnostic_metric":null,"explanation":"No departure detected."}"#)
            .unwrap();
    assert_eq!(legacy_item.status, ChecklistStatus::Info);
    graph_spec.series[0].style_overrides = SeriesStyleOverrideFlags { marker_shape: true, ..SeriesStyleOverrideFlags::default() };
    graph_spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, small_n: SmallNErrorBars::Show, ..ErrorBarSpec::default() });
    full_doc.graph_sheets.push(GraphSheet {
        id: SheetId::new("graph-1"),
        title: String::from("Figure"),
        initialized: true,
        spec: graph_spec,
        floating_notes: Vec::new(),
        color_tag: None,
        origin: None,
    });

    let full_bytes = serde_json::to_vec(&full_doc).unwrap().len();
    let metadata_overhead = full_bytes.saturating_sub(base_bytes);
    assert!(
        metadata_overhead < base_bytes,
        "linked results/graph metadata ({metadata_overhead} B) must remain smaller than the 200-row table ({base_bytes} B)"
    );

    // Rename/reorder level tracking stays bound to renamed level tokens instead of dropping references.
    let mut numbering = full_doc.result_sheets[0].analysis.level_numbering[0].clone();
    numbering.rename_levels(0, &[(String::from("Control"), String::from("Vehicle"))]);
    assert_eq!(numbering.labels(), vec![String::from("Vehicle"), String::from("Treated")]);

    // Sorting/reordering levels moves a stored control reference with its level via `settle_spec_level_references`
    // instead of silently rebinding to index 0.
    let mut km_spec = full_doc.result_sheets[3].analysis.clone();
    if let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) = &mut km_spec.kind {
        multiplicity.control_column = Some(0);
    }
    km_spec.level_numbering = vec![LevelNumbering::single(0, vec![String::from("Control"), String::from("Treated")])];
    let settled = settle_spec_level_references(&mut km_spec, vec![LevelNumbering::single(0, vec![String::from("Treated"), String::from("Control")])]);
    assert_eq!(settled[0].labels(), vec![String::from("Treated"), String::from("Control")]);
    assert!(matches!(
        &km_spec.kind,
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, .. }) if multiplicity.control_column == Some(1)
    ));

    // Copying + remapping sheet IDs rewrites graph and result links cleanly without cross-talk.
    let mut copied = full_doc.clone();
    let mut remap = BTreeMap::new();
    remap.insert(SheetId::new("ds-1"), SheetId::new("ds-copy"));
    remap.insert(SheetId::new("res-tg"), SheetId::new("res-tg-copy"));
    remap.insert(SheetId::new("graph-1"), SheetId::new("graph-copy"));
    remap_document_sheet_ids(&mut copied, &remap);
    assert_eq!(copied.data_sheets[0].id, SheetId::new("ds-copy"));
    assert_eq!(copied.result_sheets[0].analysis.source_sheet_id, Some(SheetId::new("ds-copy")));
    assert_eq!(copied.graph_sheets[0].spec.primary_source_sheet_id, SheetId::new("ds-copy"));
    assert_eq!(copied.graph_sheets[0].spec.series[0].source_sheet_id, SheetId::new("ds-copy"));
    assert_eq!(full_doc.data_sheets[0].id, SheetId::new("ds-1"));
    assert_eq!(full_doc.graph_sheets[0].spec.series[0].source_sheet_id, SheetId::new("ds-1"));
}

#[test]
fn resolved_membership_tracks_units_states_and_refuses_unlike_reconciliation() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, ColumnDesignHint, ColumnTable, CountingUnit, DataSheet, LinearRegressionSpec, MembershipIdentityState,
        MembershipMismatch, MembershipResultState, ObservationAccounting, ObservationAccountingKind, ProjectDocument, ResolvedMembership,
        ResultSheet, ResultStatus, SheetId, SubcolumnMode, TableArchetype, TwoGroupMethod, TwoGroupSpec, XyTable,
    };

    let mut doc = ProjectDocument::default();
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 5).unwrap();
    for r in 0..5 {
        xy.x_cells[r][0] = Cell::number((r + 1) as f64);
        xy.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64 * 2.0);
        xy.data_sets[1].cells[r][0] = Cell::number((r + 1) as f64 * 3.0);
    }
    let xy_ds = DataSheet::new(SheetId::new("xy-m"), "XY", TableArchetype::Xy(xy)).unwrap();
    let col_ds = DataSheet::new(
        SheetId::new("col-m"),
        "Pairs",
        TableArchetype::Column(ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 5).unwrap()),
    )
    .unwrap();
    doc.add_data_sheet(xy_ds.clone()).unwrap();
    doc.add_data_sheet(col_ds).unwrap();

    // Compatible regression membership pair on the same selection.
    let mut spec_a = AnalysisSpec::new("fit-a", "xy-m", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    spec_a.selected_data_sets = vec![0];
    let mut res_a = ResultSheet::new(spec_a).unwrap();
    res_a.status = ResultStatus::UpToDate;
    res_a.observation_accounting =
        Some(ObservationAccounting { omitted_excluded: 1, ..ObservationAccounting::new(ObservationAccountingKind::Regression, 4) });

    let mut spec_b = AnalysisSpec::new("fit-b", "xy-m", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    spec_b.selected_data_sets = vec![0];
    let mut res_b = ResultSheet::new(spec_b).unwrap();
    res_b.status = ResultStatus::UpToDate;
    res_b.observation_accounting =
        Some(ObservationAccounting { omitted_out_of_range: 2, ..ObservationAccounting::new(ObservationAccountingKind::Regression, 3) });

    let m_a = ResolvedMembership::resolve_for_result(&res_a, &doc);
    let m_b = ResolvedMembership::resolve_for_result(&res_b, &doc);
    assert_eq!(m_a.counting_unit, CountingUnit::FittedObservations);
    assert_eq!(m_a.result_state, MembershipResultState::Current);
    assert_eq!(m_a.recorded_rows, Some(5));
    assert_eq!(m_a.identities, MembershipIdentityState::Unavailable);
    let diff = m_a.reconcile_counts(&m_b).unwrap();
    assert_eq!(diff.analyzed_delta, 1);
    assert_eq!(diff.omitted_delta, -1);

    // Different column selection refuses subtraction.
    let mut spec_other_col = AnalysisSpec::new("fit-c1", "xy-m", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    spec_other_col.selected_data_sets = vec![1];
    let mut res_other_col = ResultSheet::new(spec_other_col).unwrap();
    res_other_col.status = ResultStatus::UpToDate;
    res_other_col.observation_accounting = Some(ObservationAccounting::new(ObservationAccountingKind::Regression, 5));
    let m_other_col = ResolvedMembership::resolve_for_result(&res_other_col, &doc);
    assert!(matches!(m_a.reconcile_counts(&m_other_col), Err(MembershipMismatch::PopulationMismatch { .. })));

    // Different counting units (CompletePairs vs FittedObservations) refuse subtraction.
    let spec_pair = AnalysisSpec::new(
        "pair-m",
        "col-m",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, ..TwoGroupSpec::default() }),
    )
    .unwrap();
    let mut res_pair = ResultSheet::new(spec_pair).unwrap();
    res_pair.status = ResultStatus::UpToDate;
    res_pair.observation_accounting = Some(ObservationAccounting::new(ObservationAccountingKind::Paired, 4));
    let m_pair = ResolvedMembership::resolve_for_result(&res_pair, &doc);
    assert!(matches!(m_a.reconcile_counts(&m_pair), Err(MembershipMismatch::UnitMismatch { .. })));

    // Stale, failed, and frozen snapshot states.
    res_a.status = ResultStatus::Dirty;
    let m_stale = ResolvedMembership::resolve_for_result(&res_a, &doc);
    assert_eq!(m_stale.result_state, MembershipResultState::Stale);
    assert_eq!(m_stale.accounting, None);
    assert!(matches!(
        m_stale.reconcile_counts(&m_b),
        Err(MembershipMismatch::AccountingUnavailable { side: "lhs", state: MembershipResultState::Stale })
    ));

    res_a.status = ResultStatus::Failed { code: curvebook_doc::ErrorCode::SolverFailed, message: String::from("failed") };
    let m_failed = ResolvedMembership::resolve_for_result(&res_a, &doc);
    assert_eq!(m_failed.result_state, MembershipResultState::Failed);
    assert_eq!(m_failed.accounting, None);

    res_b.frozen = true;
    let m_frozen = ResolvedMembership::resolve_for_result(&res_b, &doc);
    assert_eq!(m_frozen.result_state, MembershipResultState::FrozenSnapshot);
    assert_eq!(m_frozen.recorded_rows, None);
    assert_eq!(m_frozen.accounting.map(|a| a.analyzed), Some(3));
    let m_b_live = {
        let mut live = res_b.clone();
        live.frozen = false;
        ResolvedMembership::resolve_for_result(&live, &doc)
    };
    assert!(matches!(m_b_live.reconcile_counts(&m_frozen), Err(MembershipMismatch::PopulationMismatch { .. })));

    // Unlinked raw selection.
    let m_raw = ResolvedMembership::resolve_unlinked_data(&xy_ds, vec![0], CountingUnit::Observations);
    assert_eq!(m_raw.result_state, MembershipResultState::Unlinked);
    assert_eq!(m_raw.accounting, None);
}

#[test]
fn study_declaration_round_trips_remap_reorder_conflicts_and_zero_overhead() {
    use curvebook_doc::{
        DataSheet, MultipleVariablesTable, ProjectDocument, SheetId, StudyDeclaration, StudyNormalizationBasis, StudyRoleSlot, StudySourceRef,
        TableArchetype, remap_document_sheet_references,
    };

    // Absent declaration omits JSON key completely (zero overhead for ordinary tables).
    let plain = DataSheet::new("d-plain", "Plain", TableArchetype::MultipleVariables(MultipleVariablesTable::new(2, 2).unwrap())).unwrap();
    let plain_json = serde_json::to_value(&plain).unwrap();
    assert!(plain_json.get("study_design").is_none());

    // Unnamed group + nested culture + day block + external Sheet ref round-trip identically.
    let mut ds = DataSheet::new("d-study", "Study", TableArchetype::MultipleVariables(MultipleVariablesTable::new(4, 3).unwrap())).unwrap();
    ds.study_design = Some(StudyDeclaration {
        allocation: Some(StudySourceRef::Level { col: 0, level_index: Some(0), label: None }),
        block: Some(StudySourceRef::Column { col: 1 }),
        parent: Some(StudySourceRef::Column { col: 2 }),
        independent_unit: Some(StudySourceRef::Column { col: 3 }),
        quantity_label: Some(String::from("OD450")),
        units: Some(String::from("AU")),
        reference_group: Some(StudySourceRef::Sheet { sheet_id: SheetId::new("ref-1"), col: Some(0) }),
        normalization_basis: Some(StudyNormalizationBasis::Denominator { source: StudySourceRef::Column { col: 1 } }),
    });
    let rt: DataSheet = serde_json::from_str(&serde_json::to_string(&ds).unwrap()).unwrap();
    assert_eq!(rt.study_design, ds.study_design);

    // Reorder columns via `map_columns` updates local indices without touching external `Sheet` refs.
    let mut sd = ds.study_design.clone().unwrap();
    sd.map_columns(|c| match c {
        0 => Some(3),
        1 => Some(0),
        2 => None, // removed column becomes Broken conflict instead of rebinding silently
        3 => Some(2),
        other => Some(other),
    });
    assert_eq!(sd.allocation, Some(StudySourceRef::Level { col: 3, level_index: Some(0), label: None }));
    assert_eq!(sd.block, Some(StudySourceRef::Column { col: 0 }));
    assert_eq!(sd.independent_unit, Some(StudySourceRef::Column { col: 2 }));
    assert_eq!(sd.reference_group, Some(StudySourceRef::Sheet { sheet_id: SheetId::new("ref-1"), col: Some(0) }));
    assert!(matches!(sd.parent, Some(StudySourceRef::Broken { previous_col: Some(2), .. })));
    let conflicts = sd.conflicts(4);
    assert_eq!(conflicts.len(), 1);
    assert_eq!(conflicts[0].slot, StudyRoleSlot::Parent);

    // `remap_document_sheet_references` updates `StudySourceRef::Sheet`.
    let mut doc = ProjectDocument::new("Remap").unwrap();
    doc.add_data_sheet(ds).unwrap();
    let mut remap = std::collections::BTreeMap::new();
    remap.insert(SheetId::new("ref-1"), SheetId::new("ref-renamed"));
    remap_document_sheet_references(&mut doc, &remap);
    assert_eq!(
        doc.data_sheets[0].study_design.as_ref().and_then(|s| s.reference_group.as_ref()),
        Some(&StudySourceRef::Sheet { sheet_id: SheetId::new("ref-renamed"), col: Some(0) })
    );
}
