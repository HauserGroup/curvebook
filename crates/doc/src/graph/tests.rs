use super::{GraphSpec, GroupedArrangement, PointStyleOverride};
use crate::{ColumnDesignHint, ColumnTable, DataSheet, SheetId, TableArchetype};
use curvebook_palette::{MarkerFillMode, MarkerShape, Rgba8};

#[test]
fn graph_spec_point_overrides_round_trip_and_backward_compat() {
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 1).expect("column table");
    let ds = DataSheet::new(SheetId::new("col_1"), "Dose Response", TableArchetype::Column(col)).expect("data sheet");
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    spec.grouped_arrangement = GroupedArrangement::Superimposed;
    spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 2,
        color: Some(Rgba8::rgb(213, 94, 0)),
        symbol: Some(MarkerShape::Diamond),
        size_pt: Some(6.5),
        border_width_pt: Some(1.5),
        fill_color: Some(Rgba8::rgb(255, 255, 255)),
        fill_mode: Some(MarkerFillMode::Open),
        hidden: false,
        ..PointStyleOverride::default()
    });
    spec.point_overrides.push(PointStyleOverride { series_index: 1, point_index: 0, hidden: true, ..PointStyleOverride::default() });

    let serialized = serde_json::to_value(&spec).expect("serialize GraphSpec");
    let decoded: GraphSpec = serde_json::from_value(serialized.clone()).expect("deserialize GraphSpec");
    assert_eq!(decoded, spec);
    assert_eq!(decoded.point_override(0, 2).and_then(|ov| ov.symbol), Some(MarkerShape::Diamond));
    assert_eq!(decoded.point_override(1, 0).map(|ov| ov.hidden), Some(true));

    let mut legacy = serialized.as_object().cloned().expect("object JSON");
    legacy.remove("point_overrides");
    let legacy_decoded: GraphSpec = serde_json::from_value(serde_json::Value::Object(legacy)).expect("deserialize legacy GraphSpec");
    assert!(legacy_decoded.point_overrides.is_empty());
    assert_eq!(legacy_decoded.grouped_arrangement, GroupedArrangement::Superimposed);
}

#[test]
fn multivariate_default_for_data_sheet_assigns_categorical_x_and_continuous_y() {
    use crate::{MultipleVariablesTable, MultivariatePlotMode, VariableRole};

    // 1. [Continuous, Categorical] -> CategoricalSummary with X = col 1 (Cat), Y = col 0 (Cont).
    let mut mv_rev = MultipleVariablesTable::new(2, 4).expect("mv 2");
    mv_rev.variables[0].title = String::from("Biomarker");
    mv_rev.variables[1].title = String::from("Group");
    mv_rev.variables[1].lock_role(VariableRole::Categorical);
    let ds_rev = DataSheet::new(SheetId::new("mv_rev"), "Rev", TableArchetype::MultipleVariables(mv_rev)).expect("ds_rev");
    let spec_rev = GraphSpec::default_for_data_sheet(&ds_rev);
    let enc_rev = spec_rev.multivariate.as_ref().expect("mv enc");
    assert!(matches!(enc_rev.plot_mode, MultivariatePlotMode::CategoricalSummary { .. }));
    assert_eq!(enc_rev.x_column, 1);
    assert_eq!(enc_rev.y_column, 0);

    // 2. [Label, Categorical, Continuous] -> CategoricalSummary with X = col 1 (Cat), Y = col 2 (Cont).
    let mut mv_lbl = MultipleVariablesTable::new(3, 4).expect("mv 3");
    mv_lbl.variables[0].lock_role(VariableRole::Label);
    mv_lbl.variables[1].lock_role(VariableRole::Categorical);
    mv_lbl.variables[2].lock_role(VariableRole::Continuous);
    let ds_lbl = DataSheet::new(SheetId::new("mv_lbl"), "Lbl", TableArchetype::MultipleVariables(mv_lbl)).expect("ds_lbl");
    let spec_lbl = GraphSpec::default_for_data_sheet(&ds_lbl);
    let enc_lbl = spec_lbl.multivariate.as_ref().expect("mv enc lbl");
    assert!(matches!(enc_lbl.plot_mode, MultivariatePlotMode::CategoricalSummary { .. }));
    assert_eq!(enc_lbl.x_column, 1);
    assert_eq!(enc_lbl.y_column, 2);

    // 3. All Continuous -> BubbleScatter with X = 0, Y = 1.
    let mv_cont = MultipleVariablesTable::new(3, 4).expect("mv all cont");
    let ds_cont = DataSheet::new(SheetId::new("mv_cont"), "Cont", TableArchetype::MultipleVariables(mv_cont)).expect("ds_cont");
    let spec_cont = GraphSpec::default_for_data_sheet(&ds_cont);
    let enc_cont = spec_cont.multivariate.as_ref().expect("mv enc cont");
    assert_eq!(enc_cont.plot_mode, MultivariatePlotMode::BubbleScatter);
    assert_eq!(enc_cont.x_column, 0);
    assert_eq!(enc_cont.y_column, 1);
}

#[test]
fn graph_spec_enforces_max_graph_annotations_in_validate_and_serde() {
    use super::{GraphAnnotation, MAX_GRAPH_ANNOTATIONS};
    use crate::RectPt;

    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).expect("column table");
    let ds = DataSheet::new(SheetId::new("col_ann"), "Annotations", TableArchetype::Column(col)).expect("data sheet");
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    let make_box =
        |i: usize| GraphAnnotation::TextBox { bounds_pt: RectPt::new(10.0, 10.0, 40.0, 20.0), markdown: format!("Note {i}"), bordered: false };
    for i in 0..MAX_GRAPH_ANNOTATIONS {
        spec.annotations.push(make_box(i));
    }
    assert!(spec.validate_geometry_and_bounds().is_ok());
    assert!(spec.validate().is_ok());

    let at_limit_json = serde_json::to_value(&spec).expect("serialize at limit");
    let decoded_ok: GraphSpec = serde_json::from_value(at_limit_json).expect("deserialize at limit");
    assert_eq!(decoded_ok.annotations.len(), MAX_GRAPH_ANNOTATIONS);

    spec.annotations.push(make_box(MAX_GRAPH_ANNOTATIONS));
    assert!(spec.validate_geometry_and_bounds().is_err());
    assert!(spec.validate().is_err());

    let over_limit_json = serde_json::to_value(&spec).expect("serialize over limit");
    let err = serde_json::from_value::<GraphSpec>(over_limit_json).expect_err("over-limit annotations must be rejected on deserialize");
    assert!(err.to_string().contains(&MAX_GRAPH_ANNOTATIONS.to_string()), "unexpected error: {err}");
}
