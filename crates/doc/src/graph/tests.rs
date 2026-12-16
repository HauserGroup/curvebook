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

#[test]
fn continuous_color_mapping_serde_v13_compat_and_validation() {
    use super::{ColorChannelMapping, ColorScale, MultivariateGraphEncoding, MultivariatePlotMode, SizeChannelMapping};
    use crate::MultipleVariablesTable;
    use curvebook_palette::{ColorRamp, ColormapId};

    // Legacy v13 JSON lacking scale / color_bins / lowclip / highclip / nan_color.
    let v13_json = serde_json::json!({
        "Continuous": {
            "column": 2,
            "ramp": { "Named": { "id": "Viridis", "reversed": false } },
            "domain_clamp": [1.0, 100.0]
        }
    });
    let decoded: ColorChannelMapping = serde_json::from_value(v13_json).expect("v13 Continuous must deserialize");
    assert_eq!(decoded, ColorChannelMapping::continuous(2, ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, Some((1.0, 100.0))));

    let full = ColorChannelMapping::Continuous {
        column: 2,
        ramp: ColorRamp::Named { id: ColormapId::Plasma, reversed: true },
        domain_clamp: Some((-10.0, 10.0)),
        scale: ColorScale::Symlog10 { linthresh: 0.5 },
        color_bins: Some(6),
        lowclip: Some(Rgba8::rgb(0, 0, 255)),
        highclip: Some(Rgba8::rgb(255, 0, 0)),
        nan_color: Some(Rgba8::rgb(140, 140, 140)),
    };
    let round_trip: ColorChannelMapping = serde_json::from_value(serde_json::to_value(&full).expect("serialize")).expect("round-trip");
    assert_eq!(round_trip, full);

    let mv = MultipleVariablesTable::new(3, 3).expect("mv table");
    let ds = DataSheet::new(SheetId::new("mv_cc"), "MV", TableArchetype::MultipleVariables(mv)).expect("ds");
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    let make_mv = |color: ColorChannelMapping| MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color,
        size: SizeChannelMapping::Constant { radius_pt: 4.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    };

    spec.multivariate = Some(make_mv(full));
    assert!(spec.validate().is_ok());

    let with_scale = |scale| ColorChannelMapping::Continuous {
        column: 2,
        ramp: ColorRamp::default(),
        domain_clamp: None,
        scale,
        color_bins: None,
        lowclip: None,
        highclip: None,
        nan_color: None,
    };
    let with_bins = |color_bins| ColorChannelMapping::Continuous {
        column: 2,
        ramp: ColorRamp::default(),
        domain_clamp: None,
        scale: ColorScale::Linear,
        color_bins,
        lowclip: None,
        highclip: None,
        nan_color: None,
    };
    for bad in [
        with_scale(ColorScale::Symlog10 { linthresh: 0.0 }),
        with_scale(ColorScale::Symlog10 { linthresh: f64::NAN }),
        with_bins(Some(1)),
        with_bins(Some(0)),
    ] {
        spec.multivariate = Some(make_mv(bad));
        assert!(spec.validate().is_err(), "expected validation failure for invalid color spec");
    }
}

#[test]
fn color_scale_bijection_covers_linear_log10_and_symlog10() {
    use super::{AxisScale, ColorScale};

    for v in [-100.0, -1.0, -0.25, 0.0, 0.25, 1.0, 100.0] {
        let symlog = ColorScale::Symlog10 { linthresh: 0.5 };
        let axis_symlog = AxisScale::Symlog10 { linthresh: 0.5 };
        let t = symlog.transform(v).expect("symlog transform");
        assert_eq!(Some(t), axis_symlog.transform(v), "ColorScale::Symlog10 must match AxisScale::Symlog10 at {v}");
        let rt = symlog.inverse(t).expect("symlog inverse");
        assert_eq!(Some(rt), axis_symlog.inverse(t), "ColorScale::Symlog10 inverse must match AxisScale::Symlog10 at {v}");
        assert!((rt - v).abs() <= 1e-13 * v.abs().max(1.0), "symlog round-trip failed for {v}: got {rt}");
    }
    assert_eq!(ColorScale::Log10.transform(0.0), None);
    assert_eq!(ColorScale::Log10.transform(-5.0), None);
    assert!((ColorScale::Log10.transform(1000.0).expect("log10(1000)") - 3.0).abs() < 1e-14);
    assert!((ColorScale::Log10.inverse(3.0).expect("10^3") - 1000.0).abs() < 1e-12);
    assert_eq!(ColorScale::Symlog10 { linthresh: 0.0 }.transform(1.0), None);
    assert_eq!(ColorScale::Symlog10 { linthresh: f64::NAN }.transform(1.0), None);
}

#[test]
fn palette_slot_binding_persists_across_palette_switches_and_preserves_custom_overrides() {
    use super::GraphicalDataObject;
    use curvebook_palette::PaletteId;

    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).expect("column table");
    let ds = DataSheet::new(SheetId::new("col_pal"), "Palette Slot", TableArchetype::Column(col)).expect("data sheet");
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    assert_eq!(spec.palette, PaletteId::OkabeIto);
    assert_eq!(spec.series.len(), 3);
    assert_eq!(spec.series[0].palette_slot, Some(0));
    assert_eq!(spec.series[1].palette_slot, Some(1));
    assert_eq!(spec.series[2].palette_slot, Some(2));

    // Manually bind series 1 to palette slot 4 (theme-relative) and series 2 to a custom RGB color.
    spec.series[1].bind_palette_slot(PaletteId::OkabeIto, 4);
    let custom = Rgba8::rgb(12, 34, 56);
    spec.series[2].set_custom_color(custom);
    assert_eq!(spec.series[1].palette_slot, Some(4));
    assert_eq!(spec.series[2].palette_slot, None);

    spec.set_palette(PaletteId::MonochromePrint);
    assert_eq!(spec.palette, PaletteId::MonochromePrint);
    let swatch = |gdo: &GraphicalDataObject| match gdo {
        GraphicalDataObject::BarWithReplicates { fill_color, .. } => *fill_color,
        other => panic!("expected BarWithReplicates, got {other:?}"),
    };
    assert_eq!(swatch(&spec.series[0].gdo).with_alpha(255), PaletteId::MonochromePrint.color_at(0).with_alpha(255));
    assert_eq!(swatch(&spec.series[1].gdo).with_alpha(255), PaletteId::MonochromePrint.color_at(4).with_alpha(255));
    assert_eq!(spec.series[1].palette_slot, Some(4));
    assert_eq!(swatch(&spec.series[2].gdo).with_alpha(255), custom.with_alpha(255));
    assert_eq!(spec.series[2].palette_slot, None);

    spec.set_palette(PaletteId::PaulTolBright);
    assert_eq!(swatch(&spec.series[1].gdo).with_alpha(255), PaletteId::PaulTolBright.color_at(4).with_alpha(255));
    assert_eq!(swatch(&spec.series[2].gdo).with_alpha(255), custom.with_alpha(255));
}

#[test]
fn series_fill_pattern_v13_compat_and_raincloud_gdo_round_trip() {
    use super::{GraphicalDataObject, ReplicateOverlayStyle, SeriesSpec, WhiskerMethod};
    use curvebook_palette::FillPattern;

    for (idx, &pat) in FillPattern::ALL.iter().enumerate() {
        assert_eq!(FillPattern::for_index(idx), pat);
        let json = serde_json::to_value(pat).expect("serialize fill pattern");
        let back: FillPattern = serde_json::from_value(json).expect("deserialize fill pattern");
        assert_eq!(back, pat);
    }

    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).expect("column table");
    let ds = DataSheet::new(SheetId::new("col_rc"), "Raincloud", TableArchetype::Column(col)).expect("data sheet");
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    spec.series[0].fill_pattern = FillPattern::Cross;
    spec.series[0].gdo = GraphicalDataObject::Raincloud {
        fill_color: Rgba8::rgba(86, 180, 233, 180),
        stroke_color: Rgba8::BLACK,
        whiskers: WhiskerMethod::Tukey1_5Iqr,
        clip_to_observed_range: true,
        point_style: ReplicateOverlayStyle::DeterministicBeeswarm,
        marker: None,
    };
    spec.series[0].gdo.set_marker_shape(MarkerShape::TriangleUp);
    assert_eq!(spec.series[0].gdo.marker_style().map(|m| m.shape), Some(MarkerShape::TriangleUp));
    assert!(spec.validate().is_ok());

    let serialized = serde_json::to_value(&spec).expect("serialize GraphSpec");
    let decoded: GraphSpec = serde_json::from_value(serialized.clone()).expect("deserialize GraphSpec");
    assert_eq!(decoded, spec);

    // Strip optional fields (`palette_slot`, `fill_pattern`, `gdo.Raincloud.marker`) to confirm backward-compatible JSON deserialization.
    let mut legacy_series_json = serde_json::to_value(&spec.series[0]).expect("serialize SeriesSpec");
    let obj = legacy_series_json.as_object_mut().expect("series JSON object");
    obj.remove("palette_slot");
    obj.remove("fill_pattern");
    if let Some(rc_obj) = obj.get_mut("gdo").and_then(|g| g.get_mut("Raincloud")).and_then(|r| r.as_object_mut()) {
        rc_obj.remove("marker");
    }
    let legacy_series: SeriesSpec = serde_json::from_value(legacy_series_json).expect("deserialize v13 SeriesSpec");
    assert!(legacy_series.gdo.marker_style().is_none());
    assert_eq!(legacy_series.palette_slot, None);
    assert_eq!(legacy_series.fill_pattern, FillPattern::Solid);
}

#[test]
fn graph_spec_rasterize_dense_scatter_threshold_v13_compat_and_roundtrip() {
    use crate::{SubcolumnMode, XyTable};

    let xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy table");
    let ds = DataSheet::new(SheetId::new("xy_rast"), "Scatter", TableArchetype::Xy(xy)).expect("data sheet");
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    assert_eq!(spec.rasterize_dense_scatter_threshold, None);

    spec.rasterize_dense_scatter_threshold = Some(2_500);
    let mut json = serde_json::to_value(&spec).expect("serialize GraphSpec");
    let roundtrip: GraphSpec = serde_json::from_value(json.clone()).expect("roundtrip GraphSpec");
    assert_eq!(roundtrip.rasterize_dense_scatter_threshold, Some(2_500));

    // Strip v14 optional field to verify v13 backward compatibility.
    json.as_object_mut().expect("GraphSpec object").remove("rasterize_dense_scatter_threshold");
    let legacy: GraphSpec = serde_json::from_value(json).expect("deserialize v13 GraphSpec");
    assert_eq!(legacy.rasterize_dense_scatter_threshold, None);
}
