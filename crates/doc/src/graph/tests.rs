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
        center: Some(0.0),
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
        center: None,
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
        center: None,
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
        GraphicalDataObject::AlignedDotPlot { marker, .. } => marker.fill_color,
        other => panic!("expected AlignedDotPlot, got {other:?}"),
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

fn populated_valid_graph_spec() -> GraphSpec {
    use super::{
        AspectMode, BracketLabelMode, BracketStyle, CldOrdering, CompactLetterDisplaySpec, ErrorBarDirection, ErrorBarMetric, ErrorBarSpec,
        PairwiseBracketSpec, RegressionOverlaySpec,
    };
    use crate::analysis::FrequencyBinningRule;
    use curvebook_palette::LineDashStyle;

    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).expect("column table");
    let ds = DataSheet::new(SheetId::new("col_guard"), "Guard", TableArchetype::Column(col)).expect("data sheet");
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    spec.aspect_mode = AspectMode::Fixed(1.2);
    spec.legend.position_pt = Some((20.0, 30.0));
    spec.histogram.binning_rule = FrequencyBinningRule::ExplicitWidth { width: 2.0 };
    spec.volcano.p_threshold = Some(0.05);
    spec.volcano.fc_lower = Some(-1.0);
    spec.volcano.fc_upper = Some(1.0);
    spec.volcano.pinned_labels = vec![String::from("GeneA")];
    spec.dismissed_advisories = vec![String::from("adv_1")];
    spec.series[0].bar_width_override_pt = Some(12.0);
    spec.series[0].direct_label_offset_pt = Some((2.0, -3.0));
    spec.series[0].y_error_bars = Some(ErrorBarSpec {
        metric: ErrorBarMetric::Sd,
        direction: ErrorBarDirection::Both,
        dash_style: Some(LineDashStyle::Solid),
        stroke_width_pt: Some(1.0),
        cap_width_pt: Some(4.0),
        color: None,
        small_n: Default::default(),
    });
    spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res_1"),
        sample_segments: 512,
        show_confidence_band: true,
        show_prediction_band: false,
        shaded_ribbon: true,
    });
    spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res_cmp"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::SummaryStars,
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 9.0,
        bracket_step_pt: Some(6.0),
        cells: None,
    });
    spec.compact_letter_display = Some(CompactLetterDisplaySpec {
        result_sheet_id: SheetId::new("res_cld"),
        alpha_override: Some(0.05),
        ordering: CldOrdering::DescendingMean,
        uppercase: false,
        font_size_pt: 10.0,
        offset_pt: Some(4.0),
        color: Rgba8::BLACK,
    });
    spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 0,
        size_pt: Some(5.0),
        border_width_pt: Some(1.0),
        ..PointStyleOverride::default()
    });
    spec
}

#[test]
fn graph_spec_first_non_finite_float_single_faults() {
    use super::AspectMode;
    use crate::analysis::FrequencyBinningRule;

    let base = populated_valid_graph_spec();
    assert_eq!(base.first_non_finite_float(), None);

    type GraphMut = fn(&mut GraphSpec);
    let cases: [(&str, GraphMut, &str); 25] = [
        ("canvas_w", |s| s.canvas_size_pt.width = f64::NAN, "spec.canvas_size_pt"),
        ("canvas_h", |s| s.canvas_size_pt.height = f64::INFINITY, "spec.canvas_size_pt"),
        ("offset_x_data", |s| s.series[0].offset.x_data = f64::NAN, "spec.series.offset"),
        ("offset_x_pt", |s| s.series[0].offset.x_pt = f64::NAN, "spec.series.offset"),
        ("offset_y_pt", |s| s.series[0].offset.y_pt = f64::INFINITY, "spec.series.offset"),
        ("bar_width", |s| s.series[0].bar_width_override_pt = Some(f64::NAN), "spec.series.bar_width_override_pt"),
        ("direct_lbl_dx", |s| s.series[0].direct_label_offset_pt = Some((f64::NAN, 1.0)), "spec.series.direct_label_offset_pt"),
        ("direct_lbl_dy", |s| s.series[0].direct_label_offset_pt = Some((1.0, f64::NAN)), "spec.series.direct_label_offset_pt"),
        ("cmp_stroke", |s| s.comparisons[0].stroke_width_pt = f64::NAN, "spec.comparisons"),
        ("cmp_font", |s| s.comparisons[0].font_size_pt = f64::INFINITY, "spec.comparisons"),
        ("cmp_step", |s| s.comparisons[0].bracket_step_pt = Some(f64::NAN), "spec.comparisons"),
        ("cld_font", |s| s.compact_letter_display.as_mut().expect("cld").font_size_pt = f64::NAN, "spec.compact_letter_display"),
        ("cld_offset", |s| s.compact_letter_display.as_mut().expect("cld").offset_pt = Some(f64::INFINITY), "spec.compact_letter_display"),
        (
            "cld_alpha",
            |s| s.compact_letter_display.as_mut().expect("cld").alpha_override = Some(f64::NAN),
            "spec.compact_letter_display.alpha_override",
        ),
        ("ov_size", |s| s.point_overrides[0].size_pt = Some(f64::NAN), "spec.point_overrides"),
        ("ov_border", |s| s.point_overrides[0].border_width_pt = Some(f64::INFINITY), "spec.point_overrides"),
        ("legend_x", |s| s.legend.position_pt = Some((f64::NAN, 10.0)), "spec.legend.position_pt"),
        ("legend_y", |s| s.legend.position_pt = Some((10.0, f64::NAN)), "spec.legend.position_pt"),
        ("heatmap_gap", |s| s.heatmap_labels.cell_gap_pt = f64::NAN, "spec.heatmap_labels.cell_gap_pt"),
        ("hist_alpha", |s| s.histogram.bar_alpha = f32::NAN, "spec.histogram.bar_alpha"),
        ("hist_width", |s| s.histogram.binning_rule = FrequencyBinningRule::ExplicitWidth { width: f64::NAN }, "spec.histogram.binning_rule.width"),
        ("volc_p", |s| s.volcano.p_threshold = Some(f64::NAN), "spec.volcano.p_threshold"),
        ("volc_fc_lo", |s| s.volcano.fc_lower = Some(f64::NAN), "spec.volcano.fc_lower"),
        ("volc_fc_hi", |s| s.volcano.fc_upper = Some(f64::INFINITY), "spec.volcano.fc_upper"),
        ("volc_ns_alpha", |s| s.volcano.ns_alpha = f32::NAN, "spec.volcano.ns_alpha"),
    ];
    for (label, mutate, expected) in cases {
        let mut s = base.clone();
        mutate(&mut s);
        assert_eq!(s.first_non_finite_float(), Some(expected), "failed for {label}");
    }

    let mut bad_aspect = base;
    bad_aspect.aspect_mode = AspectMode::Fixed(f64::NAN);
    assert_eq!(bad_aspect.first_non_finite_float(), Some("spec.aspect_mode"));
}

#[test]
fn graph_spec_annotation_non_finite_single_faults() {
    use super::{AnnotationShapeKind, EmbeddedTableStyle, EquationDisplayMode, GraphAnnotation};
    use crate::{CropInsetsPt, ImageBorderSpec, RectPt};
    use curvebook_palette::LineDashStyle;

    let base = populated_valid_graph_spec();
    let ok_rect = RectPt::new(1.0, 2.0, 30.0, 20.0);
    let bad_rect = RectPt { x: f64::NAN, y: 2.0, width: 30.0, height: 20.0 };

    let with_ann = |ann: GraphAnnotation| {
        let mut s = base.clone();
        s.annotations.push(ann);
        s
    };

    // Valid baseline for all 6 variants
    let valid_anns = [
        GraphAnnotation::TextBox { bounds_pt: ok_rect, markdown: String::from("hi"), bordered: false },
        GraphAnnotation::EmbeddedResultTable {
            result_sheet_id: SheetId::new("res_1"),
            tab_id: None,
            bounds_pt: ok_rect,
            selected_rows: None,
            selected_cols: None,
            style: EmbeddedTableStyle::default(),
        },
        GraphAnnotation::LineOrArrow {
            start_pt: (1.0, 2.0),
            end_pt: (3.0, 4.0),
            arrowhead: true,
            dash: LineDashStyle::Solid,
            color: Rgba8::BLACK,
            width_pt: Some(1.5),
        },
        GraphAnnotation::Shape {
            kind: AnnotationShapeKind::Rectangle,
            bounds_pt: ok_rect,
            stroke_color: Rgba8::BLACK,
            stroke_width_pt: 1.0,
            dash: LineDashStyle::Solid,
            fill_color: None,
        },
        GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("res_1"),
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: ok_rect,
            font_size_pt: 10.0,
            bordered: false,
        },
        GraphAnnotation::EmbeddedImage {
            asset_id: String::from("img_1"),
            bounds_pt: ok_rect,
            rotation_deg: 0.0,
            lock_aspect_ratio: true,
            crop: CropInsetsPt::default(),
            border: Some(ImageBorderSpec::default()),
        },
    ];
    for ann in valid_anns {
        assert_eq!(with_ann(ann).first_non_finite_float(), None);
    }

    let bad_anns: [(&str, GraphAnnotation, &str); 14] = [
        ("textbox_bounds", GraphAnnotation::TextBox { bounds_pt: bad_rect, markdown: String::new(), bordered: false }, "spec.annotations.bounds_pt"),
        (
            "table_bounds",
            GraphAnnotation::EmbeddedResultTable {
                result_sheet_id: SheetId::new("res_1"),
                tab_id: None,
                bounds_pt: bad_rect,
                selected_rows: None,
                selected_cols: None,
                style: EmbeddedTableStyle::default(),
            },
            "spec.annotations.bounds_pt",
        ),
        (
            "line_start_x",
            GraphAnnotation::LineOrArrow {
                start_pt: (f64::NAN, 2.0),
                end_pt: (3.0, 4.0),
                arrowhead: false,
                dash: LineDashStyle::Solid,
                color: Rgba8::BLACK,
                width_pt: Some(1.0),
            },
            "spec.annotations.line_endpoints",
        ),
        (
            "line_start_y",
            GraphAnnotation::LineOrArrow {
                start_pt: (1.0, f64::NAN),
                end_pt: (3.0, 4.0),
                arrowhead: false,
                dash: LineDashStyle::Solid,
                color: Rgba8::BLACK,
                width_pt: Some(1.0),
            },
            "spec.annotations.line_endpoints",
        ),
        (
            "line_end_x",
            GraphAnnotation::LineOrArrow {
                start_pt: (1.0, 2.0),
                end_pt: (f64::INFINITY, 4.0),
                arrowhead: false,
                dash: LineDashStyle::Solid,
                color: Rgba8::BLACK,
                width_pt: Some(1.0),
            },
            "spec.annotations.line_endpoints",
        ),
        (
            "line_end_y",
            GraphAnnotation::LineOrArrow {
                start_pt: (1.0, 2.0),
                end_pt: (3.0, f64::NEG_INFINITY),
                arrowhead: false,
                dash: LineDashStyle::Solid,
                color: Rgba8::BLACK,
                width_pt: Some(1.0),
            },
            "spec.annotations.line_endpoints",
        ),
        (
            "line_width",
            GraphAnnotation::LineOrArrow {
                start_pt: (1.0, 2.0),
                end_pt: (3.0, 4.0),
                arrowhead: false,
                dash: LineDashStyle::Solid,
                color: Rgba8::BLACK,
                width_pt: Some(f64::NAN),
            },
            "spec.annotations.line_or_arrow.width_pt",
        ),
        (
            "shape_bounds",
            GraphAnnotation::Shape {
                kind: AnnotationShapeKind::Ellipse,
                bounds_pt: bad_rect,
                stroke_color: Rgba8::BLACK,
                stroke_width_pt: 1.0,
                dash: LineDashStyle::Solid,
                fill_color: None,
            },
            "spec.annotations.shape",
        ),
        (
            "shape_stroke",
            GraphAnnotation::Shape {
                kind: AnnotationShapeKind::Ellipse,
                bounds_pt: ok_rect,
                stroke_color: Rgba8::BLACK,
                stroke_width_pt: f64::NAN,
                dash: LineDashStyle::Solid,
                fill_color: None,
            },
            "spec.annotations.shape",
        ),
        (
            "eq_bounds",
            GraphAnnotation::ModelEquation {
                result_sheet_id: SheetId::new("res_1"),
                data_set_index: 0,
                mode: EquationDisplayMode::Symbolic,
                bounds_pt: bad_rect,
                font_size_pt: 10.0,
                bordered: false,
            },
            "spec.annotations.model_equation",
        ),
        (
            "eq_font",
            GraphAnnotation::ModelEquation {
                result_sheet_id: SheetId::new("res_1"),
                data_set_index: 0,
                mode: EquationDisplayMode::Symbolic,
                bounds_pt: ok_rect,
                font_size_pt: f64::NAN,
                bordered: false,
            },
            "spec.annotations.model_equation",
        ),
        (
            "img_bounds",
            GraphAnnotation::EmbeddedImage {
                asset_id: String::from("img_1"),
                bounds_pt: bad_rect,
                rotation_deg: 0.0,
                lock_aspect_ratio: true,
                crop: CropInsetsPt::default(),
                border: Some(ImageBorderSpec::default()),
            },
            "spec.annotations.embedded_image",
        ),
        (
            "img_rot",
            GraphAnnotation::EmbeddedImage {
                asset_id: String::from("img_1"),
                bounds_pt: ok_rect,
                rotation_deg: f64::NAN,
                lock_aspect_ratio: true,
                crop: CropInsetsPt::default(),
                border: Some(ImageBorderSpec::default()),
            },
            "spec.annotations.embedded_image",
        ),
        (
            "img_border_w",
            GraphAnnotation::EmbeddedImage {
                asset_id: String::from("img_1"),
                bounds_pt: ok_rect,
                rotation_deg: 0.0,
                lock_aspect_ratio: true,
                crop: CropInsetsPt::default(),
                border: Some(ImageBorderSpec { width_pt: f64::NAN, ..ImageBorderSpec::default() }),
            },
            "spec.annotations.embedded_image.border.width_pt",
        ),
    ];
    for (label, ann, expected) in bad_anns {
        assert_eq!(with_ann(ann).first_non_finite_float(), Some(expected), "failed for {label}");
    }
}

#[test]
fn graph_spec_validate_geometry_and_bounds_multi_clause_single_faults() {
    use super::{
        AnnotationShapeKind, ColorChannelMapping, EmbeddedTableStyle, EquationDisplayMode, ErrorBarDirection, ErrorBarMetric, ErrorBarSpec,
        GraphAnnotation, MAX_VOLCANO_PINNED_LABEL_BYTES, MultivariateGraphEncoding, MultivariatePlotMode, SizeChannelMapping,
    };
    use crate::{CropInsetsPt, RectPt};
    use curvebook_palette::LineDashStyle;

    let base = populated_valid_graph_spec();
    assert!(base.validate_geometry_and_bounds().is_ok());

    type GraphMut = fn(&mut GraphSpec);
    let scalar_faults: [(&str, GraphMut); 25] = [
        ("canvas_w_zero", |s| s.canvas_size_pt.width = 0.0),
        ("canvas_h_zero", |s| s.canvas_size_pt.height = 0.0),
        ("heatmap_gap_neg", |s| s.heatmap_labels.cell_gap_pt = -0.1),
        ("hist_alpha_low", |s| s.histogram.bar_alpha = 0.01),
        ("boot_resamples_low", |s| s.estimation.bootstrap.resamples = 100),
        ("volc_p_zero", |s| s.volcano.p_threshold = Some(0.0)),
        ("volc_p_one", |s| s.volcano.p_threshold = Some(1.0)),
        ("volc_p_neg", |s| s.volcano.p_threshold = Some(-0.1)),
        ("volc_ns_alpha_low", |s| s.volcano.ns_alpha = 0.01),
        ("pinned_empty", |s| s.volcano.pinned_labels = vec![String::from("  ")]),
        ("pinned_too_long", |s| s.volcano.pinned_labels = vec!["a".repeat(MAX_VOLCANO_PINNED_LABEL_BYTES + 1)]),
        ("advisory_empty", |s| s.dismissed_advisories = vec![String::from("  ")]),
        ("advisory_too_long", |s| s.dismissed_advisories = vec!["a".repeat(129)]),
        ("eb_stroke_neg", |s| s.series[0].y_error_bars.as_mut().expect("eb").stroke_width_pt = Some(-0.5)),
        ("eb_cap_neg", |s| s.series[0].y_error_bars.as_mut().expect("eb").cap_width_pt = Some(-0.5)),
        ("reg_segments_low", |s| s.series[0].regression_overlay.as_mut().expect("ro").sample_segments = 100),
        ("cmp_stroke_neg", |s| s.comparisons[0].stroke_width_pt = -0.5),
        ("cmp_font_zero", |s| s.comparisons[0].font_size_pt = 0.0),
        ("cmp_step_neg", |s| s.comparisons[0].bracket_step_pt = Some(-1.0)),
        ("cld_font_zero", |s| s.compact_letter_display.as_mut().expect("cld").font_size_pt = 0.0),
        ("cld_font_huge", |s| s.compact_letter_display.as_mut().expect("cld").font_size_pt = 145.0),
        ("cld_offset_neg", |s| s.compact_letter_display.as_mut().expect("cld").offset_pt = Some(-1.0)),
        ("cld_offset_huge", |s| s.compact_letter_display.as_mut().expect("cld").offset_pt = Some(201.0)),
        ("cld_alpha_zero", |s| s.compact_letter_display.as_mut().expect("cld").alpha_override = Some(0.0)),
        ("cld_alpha_one", |s| s.compact_letter_display.as_mut().expect("cld").alpha_override = Some(1.0)),
    ];
    for (label, mutate) in scalar_faults {
        let mut s = base.clone();
        mutate(&mut s);
        assert!(s.validate_geometry_and_bounds().is_err(), "expected geom err for {label}");
    }

    // Multivariate variable size and categorical summary y_error_bars
    let make_mv = |size: SizeChannelMapping, eb: Option<ErrorBarSpec>| MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary { gdo: base.series[0].gdo.clone(), y_error_bars: eb },
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Constant(Rgba8::BLACK),
        size,
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    };
    let ok_eb = ErrorBarSpec {
        metric: ErrorBarMetric::Sd,
        direction: ErrorBarDirection::Both,
        dash_style: Some(LineDashStyle::Solid),
        stroke_width_pt: Some(1.0),
        cap_width_pt: Some(3.0),
        color: None,
        small_n: Default::default(),
    };
    let mut mv_ok = base.clone();
    mv_ok.multivariate = Some(make_mv(SizeChannelMapping::Variable { column: 2, min_radius_pt: 2.0, max_radius_pt: 6.0 }, Some(ok_eb)));
    assert!(mv_ok.validate_geometry_and_bounds().is_ok());

    for (label, mv) in [
        ("mv_min_zero", make_mv(SizeChannelMapping::Variable { column: 2, min_radius_pt: 0.0, max_radius_pt: 6.0 }, Some(ok_eb))),
        ("mv_max_lt_min", make_mv(SizeChannelMapping::Variable { column: 2, min_radius_pt: 6.0, max_radius_pt: 4.0 }, Some(ok_eb))),
        (
            "mv_eb_stroke_neg",
            make_mv(
                SizeChannelMapping::Variable { column: 2, min_radius_pt: 2.0, max_radius_pt: 6.0 },
                Some(ErrorBarSpec { stroke_width_pt: Some(-1.0), ..ok_eb }),
            ),
        ),
        (
            "mv_eb_cap_neg",
            make_mv(
                SizeChannelMapping::Variable { column: 2, min_radius_pt: 2.0, max_radius_pt: 6.0 },
                Some(ErrorBarSpec { cap_width_pt: Some(-1.0), ..ok_eb }),
            ),
        ),
    ] {
        let mut s = base.clone();
        s.multivariate = Some(mv);
        assert!(s.validate_geometry_and_bounds().is_err(), "expected geom err for {label}");
    }

    // Annotation bounds_pt and font_size_pt multi-clause faults
    let neg_w = RectPt { x: 0.0, y: 0.0, width: -1.0, height: 10.0 };
    let neg_h = RectPt { x: 0.0, y: 0.0, width: 10.0, height: -1.0 };
    let ok_rect = RectPt::new(0.0, 0.0, 10.0, 10.0);
    let ann_faults: [(&str, GraphAnnotation); 12] = [
        (
            "eq_neg_w",
            GraphAnnotation::ModelEquation {
                result_sheet_id: SheetId::new("res_1"),
                data_set_index: 0,
                mode: EquationDisplayMode::Symbolic,
                bounds_pt: neg_w,
                font_size_pt: 10.0,
                bordered: false,
            },
        ),
        (
            "eq_neg_h",
            GraphAnnotation::ModelEquation {
                result_sheet_id: SheetId::new("res_1"),
                data_set_index: 0,
                mode: EquationDisplayMode::Symbolic,
                bounds_pt: neg_h,
                font_size_pt: 10.0,
                bordered: false,
            },
        ),
        (
            "eq_font_zero",
            GraphAnnotation::ModelEquation {
                result_sheet_id: SheetId::new("res_1"),
                data_set_index: 0,
                mode: EquationDisplayMode::Symbolic,
                bounds_pt: ok_rect,
                font_size_pt: 0.0,
                bordered: false,
            },
        ),
        (
            "eq_font_huge",
            GraphAnnotation::ModelEquation {
                result_sheet_id: SheetId::new("res_1"),
                data_set_index: 0,
                mode: EquationDisplayMode::Symbolic,
                bounds_pt: ok_rect,
                font_size_pt: 145.0,
                bordered: false,
            },
        ),
        ("tb_neg_w", GraphAnnotation::TextBox { bounds_pt: neg_w, markdown: String::new(), bordered: false }),
        ("tb_neg_h", GraphAnnotation::TextBox { bounds_pt: neg_h, markdown: String::new(), bordered: false }),
        (
            "tbl_neg_w",
            GraphAnnotation::EmbeddedResultTable {
                result_sheet_id: SheetId::new("res_1"),
                tab_id: None,
                bounds_pt: neg_w,
                selected_rows: None,
                selected_cols: None,
                style: EmbeddedTableStyle::default(),
            },
        ),
        (
            "tbl_neg_h",
            GraphAnnotation::EmbeddedResultTable {
                result_sheet_id: SheetId::new("res_1"),
                tab_id: None,
                bounds_pt: neg_h,
                selected_rows: None,
                selected_cols: None,
                style: EmbeddedTableStyle::default(),
            },
        ),
        (
            "shape_neg_w",
            GraphAnnotation::Shape {
                kind: AnnotationShapeKind::Rectangle,
                bounds_pt: neg_w,
                stroke_color: Rgba8::BLACK,
                stroke_width_pt: 1.0,
                dash: LineDashStyle::Solid,
                fill_color: None,
            },
        ),
        (
            "shape_neg_h",
            GraphAnnotation::Shape {
                kind: AnnotationShapeKind::Rectangle,
                bounds_pt: neg_h,
                stroke_color: Rgba8::BLACK,
                stroke_width_pt: 1.0,
                dash: LineDashStyle::Solid,
                fill_color: None,
            },
        ),
        (
            "img_zero_w",
            GraphAnnotation::EmbeddedImage {
                asset_id: String::from("img_1"),
                bounds_pt: RectPt::new(0.0, 0.0, 0.0, 10.0),
                rotation_deg: 0.0,
                lock_aspect_ratio: true,
                crop: CropInsetsPt::default(),
                border: None,
            },
        ),
        (
            "img_zero_h",
            GraphAnnotation::EmbeddedImage {
                asset_id: String::from("img_1"),
                bounds_pt: RectPt::new(0.0, 0.0, 10.0, 0.0),
                rotation_deg: 0.0,
                lock_aspect_ratio: true,
                crop: CropInsetsPt::default(),
                border: None,
            },
        ),
    ];
    for (label, ann) in ann_faults {
        let mut s = base.clone();
        s.annotations.push(ann);
        assert!(s.validate_geometry_and_bounds().is_err(), "expected geom err for {label}");
    }
}

#[test]
fn diverging_color_center_and_reverse_legend_order_roundtrip_and_validation() {
    use super::{ColorChannelMapping, ColorScale, LegendSpec, MultivariateGraphEncoding, MultivariatePlotMode, SizeChannelMapping};
    use curvebook_palette::{ColorRamp, ColormapId};

    // New diverging continuous ramp defaults center to Some(0.0); sequential defaults to None.
    let div = ColorChannelMapping::continuous(0, ColorRamp::Named { id: ColormapId::DivergingBlueRed, reversed: false }, None);
    assert!(matches!(div, ColorChannelMapping::Continuous { center: Some(c), .. } if c == 0.0));
    let seq = ColorChannelMapping::continuous(0, ColorRamp::Named { id: ColormapId::Viridis, reversed: false }, None);
    assert!(matches!(seq, ColorChannelMapping::Continuous { center: None, .. }));

    // Pre-v14 diverging JSON without `center` deserializes to `center: None` (F2.11).
    let legacy_json = serde_json::json!({
        "Continuous": {
            "column": 1,
            "ramp": { "Named": { "id": "DivergingBlueRed", "reversed": false } },
            "domain_clamp": null
        }
    });
    let legacy_decoded: ColorChannelMapping = serde_json::from_value(legacy_json).expect("legacy diverging json");
    assert!(matches!(legacy_decoded, ColorChannelMapping::Continuous { center: None, .. }));

    // Non-finite center is rejected by validation.
    let mv = crate::MultipleVariablesTable::new(3, 3).expect("mv");
    let ds = DataSheet::new(SheetId::new("mv_center"), "MV", TableArchetype::MultipleVariables(mv)).expect("ds");
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::Continuous {
            column: 2,
            ramp: ColorRamp::Named { id: ColormapId::DivergingBlueRed, reversed: false },
            domain_clamp: None,
            scale: ColorScale::Linear,
            color_bins: None,
            lowclip: None,
            highclip: None,
            nan_color: None,
            center: Some(f64::NAN),
        },
        size: SizeChannelMapping::Constant { radius_pt: 4.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    assert_eq!(spec.first_non_finite_float(), Some("spec.multivariate.color.center"));

    // LegendSpec::reverse_order defaults to false (both on Default and legacy JSON missing the field),
    // serializes explicitly so graph.setSpec deep-merge can clear true -> false, and round-trips when true.
    let default_leg = LegendSpec::default();
    assert!(!default_leg.reverse_order);
    let default_json = serde_json::to_value(default_leg).expect("serialize default legend");
    assert_eq!(default_json.get("reverse_order"), Some(&serde_json::json!(false)));
    let legacy_leg: LegendSpec =
        serde_json::from_value(serde_json::json!({ "visible": true, "position_pt": null, "bordered": false })).expect("legacy legend de");
    assert!(!legacy_leg.reverse_order);
    let rev_leg = LegendSpec { reverse_order: true, ..LegendSpec::default() };
    let rev_rt: LegendSpec = serde_json::from_value(serde_json::to_value(rev_leg).expect("ser")).expect("de");
    assert!(rev_rt.reverse_order);
}

#[test]
fn graph_spec_validate_bounds_annotations_labels_stops_and_domain_clamp() {
    use crate::{
        BracketLabelMode, BracketStyle, ColorChannelMapping, EmbeddedTableStyle, GraphAnnotation, MultivariateGraphEncoding, MultivariatePlotMode,
        PairwiseBracketSpec, SizeChannelMapping,
    };
    use curvebook_palette::{ColorRamp, ColorStop, Rgba8};

    let mv = crate::MultipleVariablesTable::new(3, 3).expect("mv");
    let ds = DataSheet::new(SheetId::new("mv_bounds"), "MV", TableArchetype::MultipleVariables(mv)).expect("ds");
    let base = GraphSpec::default_for_data_sheet(&ds);
    assert!(base.validate().is_ok());

    // Inverted domain_clamp rejected.
    let mut inv_clamp = base.clone();
    inv_clamp.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::continuous(2, ColorRamp::default(), Some((10.0, 1.0))),
        size: SizeChannelMapping::Constant { radius_pt: 4.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    assert!(inv_clamp.validate().is_err());

    // Excess custom ColorRamp stops rejected.
    let mut bad_stops = base.clone();
    let stops = (0..257).map(|i| ColorStop { position: f64::from(i) / 256.0, color: Rgba8::BLACK }).collect();
    bad_stops.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::BubbleScatter,
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::continuous(2, ColorRamp::Custom { stops }, None),
        size: SizeChannelMapping::Constant { radius_pt: 4.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    assert!(bad_stops.validate().is_err());

    // Oversized TextBox markdown rejected.
    let mut bad_md = base.clone();
    bad_md.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: crate::RectPt::new(0.0, 0.0, 100.0, 40.0),
        markdown: "m".repeat(crate::MAX_FLOATING_NOTE_BODY_BYTES + 1),
        bordered: false,
    });
    assert!(matches!(bad_md.validate(), Err(crate::DocError::TitleTooLong { .. })));

    // Oversized EmbeddedResultTable tab_id rejected.
    let mut bad_tab = base.clone();
    bad_tab.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("res-1"),
        tab_id: Some("t".repeat(crate::MAX_TITLE_BYTES + 1)),
        bounds_pt: crate::RectPt::new(0.0, 0.0, 100.0, 40.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    });
    assert!(matches!(bad_tab.validate(), Err(crate::DocError::TitleTooLong { .. })));

    // Oversized EmbeddedImage asset_id rejected.
    let mut bad_img = base.clone();
    bad_img.annotations.push(GraphAnnotation::EmbeddedImage {
        asset_id: "a".repeat(crate::MAX_TITLE_BYTES + 1),
        bounds_pt: crate::RectPt::new(0.0, 0.0, 50.0, 50.0),
        rotation_deg: 0.0,
        lock_aspect_ratio: true,
        crop: crate::CropInsetsPt::default(),
        border: None,
    });
    assert!(matches!(bad_img.validate(), Err(crate::DocError::TitleTooLong { .. })));

    // Oversized series legend_label and BracketLabelMode::Custom rejected.
    let mut bad_legend = base.clone();
    if let Some(s) = bad_legend.series.first_mut() {
        s.legend_label = Some("l".repeat(crate::MAX_TITLE_BYTES + 1));
        assert!(matches!(bad_legend.validate(), Err(crate::DocError::TitleTooLong { .. })));
    }
    let mut bad_bracket = base;
    bad_bracket.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res-1"),
        group_a: 0,
        group_b: 1,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::Custom("b".repeat(crate::MAX_TITLE_BYTES + 1)),
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 8.0,
        bracket_step_pt: Some(4.0),
        cells: None,
    });
    assert!(matches!(bad_bracket.validate(), Err(crate::DocError::TitleTooLong { .. })));
}

#[test]
fn default_group_graphs_use_aligned_dot_plot_while_contingency_and_paired_keep_defaults() {
    use super::{ErrorBarMetric, GraphicalDataObject, SummaryMeasure};
    use crate::{ContingencyTable, GroupedTable, NestedTable, SubcolumnMode};

    // 1. Unpaired Column -> AlignedDotPlot (mean + crossbar) + 95% CI
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).expect("col");
    let col_ds = DataSheet::new(SheetId::new("col-def"), "Col", TableArchetype::Column(col)).expect("col ds");
    let col_spec = GraphSpec::default_for_data_sheet(&col_ds);
    for s in &col_spec.series {
        assert!(
            matches!(s.gdo, GraphicalDataObject::AlignedDotPlot { summary: SummaryMeasure::Mean, show_crossbar: true, .. }),
            "new unpaired Column graph must default to AlignedDotPlot with mean crossbar, got {:?}",
            s.gdo
        );
        assert_eq!(s.y_error_bars.map(|e| e.metric), Some(ErrorBarMetric::ConfidenceInterval95));
    }

    // 2. Grouped -> AlignedDotPlot (mean + crossbar) + 95% CI
    let grp = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 3).expect("grp");
    let grp_ds = DataSheet::new(SheetId::new("grp-def"), "Grp", TableArchetype::Grouped(grp)).expect("grp ds");
    let grp_spec = GraphSpec::default_for_data_sheet(&grp_ds);
    for s in &grp_spec.series {
        assert!(
            matches!(s.gdo, GraphicalDataObject::AlignedDotPlot { summary: SummaryMeasure::Mean, show_crossbar: true, .. }),
            "new Grouped graph must default to AlignedDotPlot with mean crossbar, got {:?}",
            s.gdo
        );
        assert_eq!(s.y_error_bars.map(|e| e.metric), Some(ErrorBarMetric::ConfidenceInterval95));
    }

    // 3. Nested -> AlignedDotPlot (mean + crossbar) + 95% CI
    let nest = NestedTable::new(2, 4, 3).expect("nest");
    let nest_ds = DataSheet::new(SheetId::new("nest-def"), "Nest", TableArchetype::Nested(nest)).expect("nest ds");
    let nest_spec = GraphSpec::default_for_data_sheet(&nest_ds);
    for s in &nest_spec.series {
        assert!(
            matches!(s.gdo, GraphicalDataObject::AlignedDotPlot { summary: SummaryMeasure::Mean, show_crossbar: true, .. }),
            "new Nested graph must default to AlignedDotPlot with mean crossbar, got {:?}",
            s.gdo
        );
        assert_eq!(s.y_error_bars.map(|e| e.metric), Some(ErrorBarMetric::ConfidenceInterval95));
    }

    // 4. Contingency -> keeps BarWithReplicates (counts)
    let cont = ContingencyTable::new(2, 2).expect("cont");
    let cont_ds = DataSheet::new(SheetId::new("cont-def"), "Cont", TableArchetype::Contingency(cont)).expect("cont ds");
    let cont_spec = GraphSpec::default_for_data_sheet(&cont_ds);
    for s in &cont_spec.series {
        assert!(matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. }), "new Contingency graph must keep BarWithReplicates, got {:?}", s.gdo);
        assert!(s.y_error_bars.is_none());
    }

    // 5. Paired Column -> keeps BeforeAfterLines
    let paired = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 2, 5).expect("paired");
    let paired_ds = DataSheet::new(SheetId::new("paired-def"), "Paired", TableArchetype::Column(paired)).expect("paired ds");
    let paired_spec = GraphSpec::default_for_data_sheet(&paired_ds);
    for s in &paired_spec.series {
        assert!(matches!(s.gdo, GraphicalDataObject::BeforeAfterLines { .. }), "new Paired Column graph must keep BeforeAfterLines, got {:?}", s.gdo);
    }
}

#[test]
fn points_with_ci_rationale_is_offered_only_when_every_group_draws_its_interval() {
    use super::{ErrorBarMetric, ErrorBarSpec, GraphKind, GraphicalDataObject, SmallNErrorBars, SummaryMeasure};
    use crate::{Cell, GroupedTable, NestedTable, SubcolumnMode};

    let value = |i: usize| Cell::number(f64::from(u32::try_from(i).expect("small")) + 1.0);
    let column = |n: usize| {
        let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, n).expect("col");
        for ds in &mut table.data_sets {
            (0..n).for_each(|r| ds.cells[r][0] = value(r));
        }
        DataSheet::new(SheetId::new("t"), "T", TableArchetype::Column(table)).expect("ds")
    };
    let ids = |spec: &GraphSpec, ds: &DataSheet| crate::default_rationales_for_graph(spec, Some(ds)).iter().map(|r| r.id).collect::<Vec<_>>();
    let with = |change: &dyn Fn(&mut super::SeriesSpec)| {
        let mut spec = GraphSpec::default_for_data_sheet(&column(5));
        spec.series.iter_mut().for_each(change);
        spec
    };

    let five = column(5);
    let spec = GraphSpec::default_for_data_sheet(&five);
    assert_eq!(ids(&spec, &five), ["points_with_95_ci_graph"]);
    assert!(crate::default_rationales_for_graph(&spec, None).is_empty(), "no table, nothing to describe");

    let three = column(3);
    assert!(ids(&spec, &three).is_empty(), "the default interval is not drawn at n = 3");
    let shown = with(&|s| s.y_error_bars = Some(ErrorBarSpec { small_n: SmallNErrorBars::Show, ..ErrorBarSpec::default() }));
    assert_eq!(ids(&shown, &three), ["points_with_95_ci_graph"]);

    let empty =
        DataSheet::new(SheetId::new("t"), "T", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5).expect("col")))
            .expect("ds");
    assert!(ids(&spec, &empty).is_empty(), "no data drawn yet");

    let sd = with(&|s| s.y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() }));
    assert!(ids(&sd, &five).is_empty());
    let median = with(&|s| {
        if let GraphicalDataObject::AlignedDotPlot { summary, .. } = &mut s.gdo {
            *summary = SummaryMeasure::Median;
        }
    });
    assert!(ids(&median, &five).is_empty(), "the sentence says group means");
    let no_line = with(&|s| {
        if let GraphicalDataObject::AlignedDotPlot { show_crossbar, .. } = &mut s.gdo {
            *show_crossbar = false;
        }
    });
    assert!(ids(&no_line, &five).is_empty());

    let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(4), 2, 1).expect("grp");
    for ds in &mut grouped.data_sets {
        (0..4).for_each(|c| ds.cells[0][c] = value(c));
    }
    let grouped = DataSheet::new(SheetId::new("t"), "T", TableArchetype::Grouped(grouped)).expect("ds");
    assert_eq!(ids(&GraphSpec::default_for_data_sheet(&grouped), &grouped), ["points_with_95_ci_graph"]);

    let mut summary = GroupedTable::new(SubcolumnMode::MeanSdN, 2, 1).expect("grp");
    for ds in &mut summary.data_sets {
        ds.cells[0] = vec![Cell::number(5.0), Cell::number(1.0), Cell::number(6.0)];
    }
    let summary = DataSheet::new(SheetId::new("t"), "T", TableArchetype::Grouped(summary)).expect("ds");
    assert!(ids(&GraphSpec::default_for_data_sheet(&summary), &summary).is_empty(), "entered means have no individual points");

    let mut nested = NestedTable::new(2, 4, 2).expect("nest");
    for group in &mut nested.groups {
        (0..4).for_each(|unit| group.cells[0][unit] = value(unit));
    }
    let nested = DataSheet::new(SheetId::new("t"), "T", TableArchetype::Nested(nested)).expect("ds");
    let nested_spec = GraphSpec::default_for_data_sheet(&nested);
    assert_eq!(nested_spec.kind, GraphKind::Column);
    assert_eq!(ids(&nested_spec, &nested), ["unit_means_with_95_ci_graph"]);
}
