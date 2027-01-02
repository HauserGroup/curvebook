//! Schema v13 -> v14 migration tests for the figure-styling fields (Raincloud GDO, `palette_slot`,
//! `fill_pattern`, `aspect_mode`, `Symlog10`/`Asinh` axes, protrusion grid, and shared legend):
//! v13 projects open with defaults, v14 projects round-trip losslessly, and newer schemas are refused.

use curvebook_doc::{
    AspectMode, AxisScale, CURRENT_SCHEMA_VERSION, ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, GraphicalDataObject, JournalWidthPreset,
    LayoutSheet, LayoutSpec, ProjectDocument, ReplicateOverlayStyle, SheetId, TableArchetype, WhiskerMethod,
};
use curvebook_format::archive::{migrate_document_json, open_project_bytes, save_project_bytes};
use curvebook_format::error::FormatError;
use curvebook_palette::{FillPattern, Rgba8};
use serde_json::json;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn styled_project() -> Result<ProjectDocument, Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::new("Styled")?;
    let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4)?;
    let ds = DataSheet::new(SheetId::new("ds-1"), "Groups", TableArchetype::Column(col))?;
    let mut gs = GraphSheet::new_uninitialized_for_data("g-1", &ds)?;
    gs.initialized = true;
    gs.spec.aspect_mode = AspectMode::Fixed(1.5);
    gs.spec.y_axis.segments[0].scale = AxisScale::Symlog10 { linthresh: 0.5 };
    gs.spec.series[0].gdo = GraphicalDataObject::Raincloud {
        fill_color: Rgba8::rgba(86, 180, 233, 190),
        stroke_color: Rgba8::BLACK,
        whiskers: WhiskerMethod::Tukey1_5Iqr,
        clip_to_observed_range: true,
        point_style: ReplicateOverlayStyle::DeterministicBeeswarm,
        marker: None,
    };
    gs.spec.series[1].fill_pattern = FillPattern::Cross;
    doc.add_data_sheet(ds)?;
    doc.add_graph_sheet(gs)?;
    let mut spec = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
    spec.protrusion_grid.enabled = true;
    spec.shared_legend.enabled = true;
    doc.add_layout_sheet(LayoutSheet::new("layout-1", "Figure 1", spec)?)?;
    Ok(doc)
}

#[test]
fn schema_v13_to_v14_backfills_figure_style_defaults_and_v14_round_trips() -> TestResult {
    assert_eq!(CURRENT_SCHEMA_VERSION, 20);

    // A v13 project carries none of the v14 fields; migration must open it with their defaults.
    let mut v13_doc = styled_project()?;
    let gs = &mut v13_doc.graph_sheets[0];
    gs.spec.aspect_mode = AspectMode::Auto;
    gs.spec.y_axis.segments[0].scale = AxisScale::Linear;
    gs.spec.series[0].gdo = GraphicalDataObject::BoxAndWhisker {
        whiskers: WhiskerMethod::Tukey1_5Iqr,
        fill_color: Rgba8::rgba(86, 180, 233, 190),
        stroke_color: Rgba8::BLACK,
        show_outliers: true,
        show_all_points: false,
    };
    let mut v13_val = serde_json::to_value(&v13_doc)?;
    v13_val["schema_version"] = json!(13);
    for series in v13_val["graph_sheets"][0]["spec"]["series"].as_array_mut().ok_or("series array")? {
        let obj = series.as_object_mut().ok_or("series object")?;
        obj.remove("palette_slot");
        obj.remove("fill_pattern");
    }
    let layout_spec = v13_val["layout_sheets"][0]["spec"].as_object_mut().ok_or("layout spec")?;
    layout_spec.remove("protrusion_grid");
    layout_spec.remove("shared_legend");

    let upgraded: ProjectDocument = serde_json::from_value(migrate_document_json(v13_val, 13)?)?;
    assert_eq!(upgraded.schema_version, CURRENT_SCHEMA_VERSION);
    let up_gs = &upgraded.graph_sheets[0];
    assert!(up_gs.spec.series.iter().all(|s| s.palette_slot.is_none() && s.fill_pattern == FillPattern::Solid));
    assert_eq!(up_gs.spec.aspect_mode, AspectMode::Auto);
    assert!(!upgraded.layout_sheets[0].spec.protrusion_grid.enabled);
    assert!(!upgraded.layout_sheets[0].spec.shared_legend.enabled);

    // A v14 project with every new field set survives save + reopen unchanged.
    let v14_doc = styled_project()?;
    let reopened = open_project_bytes(&save_project_bytes(&v14_doc)?)?;
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.graph_sheets[0].spec, v14_doc.graph_sheets[0].spec);
    assert_eq!(reopened.layout_sheets[0].spec, v14_doc.layout_sheets[0].spec);

    // A schema newer than this release is refused cleanly rather than opened lossily.
    let future = CURRENT_SCHEMA_VERSION + 1;
    let mut future_val = serde_json::to_value(&reopened)?;
    future_val["schema_version"] = json!(future);
    let err = migrate_document_json(future_val, future).unwrap_err();
    assert_eq!(err, FormatError::UnsupportedSchemaVersion { version: future, max_supported: CURRENT_SCHEMA_VERSION });
    Ok(())
}

#[test]
fn schema_v13_to_v14_linear_replicate_fit_mode_round_trip_and_forward_refusal() -> TestResult {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, LinearRegressionSpec, ReplicateFitMode, ResultSheet, SubcolumnMode, XyTable};

    let mut doc = ProjectDocument::new("Linear Replicates")?;
    let xy = XyTable::new(SubcolumnMode::RawReplicates(3), 1, 4)?;
    let ds = DataSheet::new(SheetId::new("xy-1"), "Calibration", TableArchetype::Xy(xy))?;
    doc.add_data_sheet(ds)?;
    let lin = LinearRegressionSpec { replicate_fit_mode: ReplicateFitMode::RowMeansOnly, ..LinearRegressionSpec::default() };
    let spec = AnalysisSpec::new("res-lin", "xy-1", AnalysisKind::LinearRegression(lin))?;
    doc.add_result_sheet(ResultSheet::new(spec)?)?;

    // 1. v13 archive omitting `replicate_fit_mode` migrates cleanly to v14 with default `IndividualReplicates`.
    let mut v13_val = serde_json::to_value(&doc)?;
    v13_val["schema_version"] = json!(13);
    v13_val["result_sheets"][0]["analysis"]["kind"]["LinearRegression"]
        .as_object_mut()
        .ok_or("LinearRegression object")?
        .remove("replicate_fit_mode");
    let upgraded: ProjectDocument = serde_json::from_value(migrate_document_json(v13_val, 13)?)?;
    assert_eq!(upgraded.schema_version, CURRENT_SCHEMA_VERSION);
    let AnalysisKind::LinearRegression(migrated_lin) = &upgraded.result_sheets[0].analysis.kind else {
        return Err("expected LinearRegression".into());
    };
    assert_eq!(migrated_lin.replicate_fit_mode, ReplicateFitMode::IndividualReplicates);

    // 2. v14 archive with `RowMeansOnly` round-trips losslessly through save + reopen.
    let reopened = open_project_bytes(&save_project_bytes(&doc)?)?;
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    let AnalysisKind::LinearRegression(reopened_lin) = &reopened.result_sheets[0].analysis.kind else {
        return Err("expected LinearRegression".into());
    };
    assert_eq!(reopened_lin.replicate_fit_mode, ReplicateFitMode::RowMeansOnly);

    // 3. Forward refusal on CURRENT_SCHEMA_VERSION + 1 (v15).
    let future = CURRENT_SCHEMA_VERSION + 1;
    let mut future_val = serde_json::to_value(&reopened)?;
    future_val["schema_version"] = json!(future);
    let err = migrate_document_json(future_val, future).unwrap_err();
    assert_eq!(err, FormatError::UnsupportedSchemaVersion { version: future, max_supported: CURRENT_SCHEMA_VERSION });
    Ok(())
}

#[test]
fn schema_v13_to_v14_marker_shape_cycle_round_trip_and_forward_refusal() -> TestResult {
    use curvebook_palette::MarkerShape;

    let mut doc = styled_project()?;
    let custom_cycle = vec![MarkerShape::Diamond, MarkerShape::TriangleDown, MarkerShape::Cross];
    doc.graph_sheets[0].spec.figure_style.marker_role.shape_cycle = Some(custom_cycle.clone());

    // 1. v13 archive omitting `shape_cycle` migrates cleanly to v14 with `shape_cycle == None`.
    let mut v13_val = serde_json::to_value(&doc)?;
    v13_val["schema_version"] = json!(13);
    if let Some(mr) = v13_val["graph_sheets"][0]["spec"]["figure_style"]["marker_role"].as_object_mut() {
        mr.remove("shape_cycle");
    }
    let upgraded: ProjectDocument = serde_json::from_value(migrate_document_json(v13_val, 13)?)?;
    assert_eq!(upgraded.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(upgraded.graph_sheets[0].spec.figure_style.marker_role.shape_cycle, None);

    // 2. v14 archive with custom marker shape cycle round-trips losslessly through save + reopen.
    let reopened = open_project_bytes(&save_project_bytes(&doc)?)?;
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.graph_sheets[0].spec.figure_style.marker_role.shape_cycle.as_deref(), Some(custom_cycle.as_slice()));

    // 3. Forward refusal on v15 (CURRENT_SCHEMA_VERSION + 1).
    let future = CURRENT_SCHEMA_VERSION + 1;
    let mut future_val = serde_json::to_value(&reopened)?;
    future_val["schema_version"] = json!(future);
    let err = migrate_document_json(future_val, future).unwrap_err();
    assert_eq!(err, FormatError::UnsupportedSchemaVersion { version: future, max_supported: CURRENT_SCHEMA_VERSION });
    Ok(())
}

#[test]
fn schema_v13_to_v14_migrates_style_sentinels_and_preserves_explicit_overrides() -> TestResult {
    let mut doc = styled_project()?;
    let spec = &mut doc.graph_sheets[0].spec;
    spec.series[0].y_error_bars = Some(curvebook_doc::ErrorBarSpec {
        stroke_width_pt: Some(1.0),
        cap_width_pt: Some(4.0),
        dash_style: Some(curvebook_palette::LineDashStyle::Solid),
        ..curvebook_doc::ErrorBarSpec::default()
    });
    spec.series[0].style_overrides = curvebook_doc::SeriesStyleOverrideFlags {
        marker_shape: true,
        marker_size_pt: true,
        marker_stroke_width_pt: false,
        line_stroke_width_pt: false,
    };

    // 1. Legacy v13 payload: default sentinels are stripped to None, non-default values become explicit.
    let mut v13_val = serde_json::to_value(&doc)?;
    v13_val["schema_version"] = json!(13);
    let s0 = &mut v13_val["graph_sheets"][0]["spec"]["series"][0];
    s0.as_object_mut().ok_or("series object")?.remove("style_overrides");
    s0["y_error_bars"] = json!({
        "metric": "ConfidenceInterval95",
        "direction": "Both",
        "dash_style": "Solid",
        "stroke_width_pt": 1.0,
        "cap_width_pt": 4.0,
        "color": null
    });
    s0["x_error_bars"] = json!({
        "metric": "Sd",
        "direction": "Both",
        "dash_style": "Dashed",
        "stroke_width_pt": 1.75,
        "cap_width_pt": 4.0,
        "color": null
    });
    v13_val["graph_sheets"][0]["spec"]["compact_letter_display"] = json!({
        "result_sheet_id": "res-1",
        "offset_pt": 6.0
    });
    v13_val["graph_sheets"][0]["spec"]["comparisons"] = json!([{
        "result_sheet_id": "res-1",
        "group_a": 0,
        "group_b": 1,
        "style": "Square",
        "label_mode": "NumericPOrQ",
        "hide_if_non_significant": false,
        "stroke_width_pt": 1.0,
        "font_size_pt": 8.5,
        "bracket_step_pt": 12.0
    }]);
    let upgraded: ProjectDocument = serde_json::from_value(migrate_document_json(v13_val, 13)?)?;
    assert_eq!(upgraded.schema_version, CURRENT_SCHEMA_VERSION);
    let up_s0 = &upgraded.graph_sheets[0].spec.series[0];
    let up_yeb = up_s0.y_error_bars.ok_or("y_error_bars")?;
    assert_eq!(up_yeb.stroke_width_pt, None);
    assert_eq!(up_yeb.cap_width_pt, None);
    assert_eq!(up_yeb.dash_style, None);
    let up_xeb = up_s0.x_error_bars.ok_or("x_error_bars")?;
    assert_eq!(up_xeb.stroke_width_pt, Some(1.75));
    assert_eq!(up_xeb.cap_width_pt, None);
    assert_eq!(up_xeb.dash_style, Some(curvebook_palette::LineDashStyle::Dashed));
    assert_eq!(upgraded.graph_sheets[0].spec.compact_letter_display.as_ref().ok_or("cld")?.offset_pt, None);
    assert_eq!(upgraded.graph_sheets[0].spec.comparisons[0].bracket_step_pt, None);

    // 2. Explicit v14 default-valued overrides survive save + reopen intact.
    let reopened = open_project_bytes(&save_project_bytes(&doc)?)?;
    let r_s0 = &reopened.graph_sheets[0].spec.series[0];
    assert_eq!(r_s0.y_error_bars.ok_or("y_error_bars")?.stroke_width_pt, Some(1.0));
    assert!(r_s0.style_overrides.marker_size_pt);
    assert!(r_s0.style_overrides.marker_shape);

    // 3. Forward refusal on v15.
    let future = CURRENT_SCHEMA_VERSION + 1;
    let mut future_val = serde_json::to_value(&reopened)?;
    future_val["schema_version"] = json!(future);
    assert_eq!(
        migrate_document_json(future_val, future).unwrap_err(),
        FormatError::UnsupportedSchemaVersion { version: future, max_supported: CURRENT_SCHEMA_VERSION }
    );
    Ok(())
}

#[test]
fn schema_v13_to_v14_strips_protrusion_grid_default_gutter_sentinel_and_preserves_explicit() -> TestResult {
    let mut doc = ProjectDocument::new("Protrusion Grid v13 Migration")?;
    let mut l_inherit = curvebook_doc::LayoutSheet::new("l-inherit", "Inherit Layout Gutter", curvebook_doc::LayoutSpec::default())?;
    l_inherit.spec.col_gutter_pt = 24.0;
    l_inherit.spec.row_gutter_pt = 18.0;
    l_inherit.spec.protrusion_grid.enabled = true;
    l_inherit.spec.protrusion_grid.col_gap_pt = Some(12.0);
    l_inherit.spec.protrusion_grid.row_gap_pt = Some(12.0);
    doc.add_layout_sheet(l_inherit)?;

    let mut l_explicit = curvebook_doc::LayoutSheet::new("l-explicit", "Explicit Grid Gutter", curvebook_doc::LayoutSpec::default())?;
    l_explicit.spec.col_gutter_pt = 24.0;
    l_explicit.spec.row_gutter_pt = 18.0;
    l_explicit.spec.protrusion_grid.enabled = true;
    l_explicit.spec.protrusion_grid.col_gap_pt = Some(30.0);
    l_explicit.spec.protrusion_grid.row_gap_pt = Some(12.0);
    doc.add_layout_sheet(l_explicit)?;

    // 1. Legacy v13 payload (including when `graph_sheets` is absent): 12.0 sentinel becomes None,
    //    while non-default 30.0 stays Some(30.0).
    let mut v13_val = serde_json::to_value(&doc)?;
    v13_val["schema_version"] = json!(13);
    v13_val.as_object_mut().ok_or("root object")?.remove("graph_sheets");
    let upgraded: ProjectDocument = serde_json::from_value(migrate_document_json(v13_val, 13)?)?;
    assert_eq!(upgraded.schema_version, CURRENT_SCHEMA_VERSION);
    let up_inherit = upgraded.layout_sheet(&SheetId::new("l-inherit")).ok_or("l-inherit")?;
    assert_eq!(up_inherit.spec.col_gutter_pt, 24.0);
    assert_eq!(up_inherit.spec.row_gutter_pt, 18.0);
    assert_eq!(up_inherit.spec.protrusion_grid.col_gap_pt, None);
    assert_eq!(up_inherit.spec.protrusion_grid.row_gap_pt, None);
    let up_explicit = upgraded.layout_sheet(&SheetId::new("l-explicit")).ok_or("l-explicit")?;
    assert_eq!(up_explicit.spec.protrusion_grid.col_gap_pt, Some(30.0));
    assert_eq!(up_explicit.spec.protrusion_grid.row_gap_pt, None);

    // 2. Explicit v14 `Some(12.0)` override survives save + reopen without stripping.
    let reopened = open_project_bytes(&save_project_bytes(&doc)?)?;
    let r_inherit = reopened.layout_sheet(&SheetId::new("l-inherit")).ok_or("reopened l-inherit")?;
    assert_eq!(r_inherit.spec.protrusion_grid.col_gap_pt, Some(12.0));
    assert_eq!(r_inherit.spec.protrusion_grid.row_gap_pt, Some(12.0));
    Ok(())
}

#[test]
fn schema_v13_figures_stay_vector_after_migration() -> TestResult {
    let mut value = serde_json::to_value(styled_project()?)?;
    value["schema_version"] = json!(13);
    for stored in [None, Some(json!(null)), Some(json!(2_500))] {
        let mut v13 = value.clone();
        let spec = v13["graph_sheets"][0]["spec"].as_object_mut().ok_or("graph spec")?;
        spec.remove("rasterize_dense_scatter_threshold");
        if let Some(threshold) = stored.clone() {
            spec.insert(String::from("rasterize_dense_scatter_threshold"), threshold);
        }
        let upgraded: ProjectDocument = serde_json::from_value(migrate_document_json(v13, 13)?)?;
        let expected = if stored == Some(json!(2_500)) { Some(2_500) } else { Some(0) };
        assert_eq!(upgraded.graph_sheets[0].spec.rasterize_dense_scatter_threshold, expected, "{stored:?}");
    }
    Ok(())
}

#[test]
fn schema_v11_to_v12_migration_stamps_unified_v1_materializes_defaults_and_refuses_future() -> TestResult {
    use curvebook_chart::compile_graph;
    use curvebook_doc::{FigureStyle, FigureStyleProfile, FigureTypeRoles, SizePt, SmallNErrorBars};

    assert_eq!(CURRENT_SCHEMA_VERSION, 20);

    // 1. Build a representative v11 project with per-element values and compile before migration.
    let mut doc = super::schema_and_migrations::base_image_project();
    let gs = &mut doc.graph_sheets[0];
    gs.spec.canvas_size_pt = SizePt::new(360.0, 260.0);
    gs.spec.title = String::from("Legacy Figure");
    gs.spec.custom_title = true;
    gs.spec.figure_style = FigureStyle::unified_v1();
    if let Some(series) = gs.spec.series.first_mut()
        && let Some(eb) = series.y_error_bars.as_mut()
    {
        eb.stroke_width_pt = Some(1.75);
        eb.cap_width_pt = Some(5.5);
        eb.small_n = SmallNErrorBars::Show;
    }
    let pre_scene = compile_graph(&doc.graph_sheets[0], &doc)?;

    // 2. Synthesize a schema-v11 document JSON without `figure_style`, `canvas_size_pt`, `custom_title`, or `small_n`.
    let mut v11_val = serde_json::to_value(&doc)?;
    v11_val["schema_version"] = json!(11);
    v11_val.as_object_mut().unwrap().remove("figure_style");
    for g in v11_val["graph_sheets"].as_array_mut().unwrap() {
        let spec_obj = g["spec"].as_object_mut().unwrap();
        spec_obj.remove("figure_style");
        spec_obj.remove("canvas_size_pt");
        spec_obj.remove("custom_title");
        for s in spec_obj["series"].as_array_mut().unwrap() {
            if let Some(eb) = s.get_mut("y_error_bars").and_then(serde_json::Value::as_object_mut) {
                eb.remove("small_n");
            }
        }
    }

    // 3. Migrate via archive open (11 -> CURRENT_SCHEMA_VERSION).
    let v11_zip = super::common::build_archive_zip_from_value(&v11_val, 11);
    let migrated = open_project_bytes(&v11_zip)?;
    assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
    assert!(migrated.figure_style.is_none());
    assert_eq!(migrated.graph_sheets[0].spec.figure_style.profile, FigureStyleProfile::UnifiedV1);
    assert!(!migrated.graph_sheets[0].spec.figure_style.has_overrides());
    assert_eq!(migrated.graph_sheets[0].spec.canvas_size_pt, SizePt::new(360.0, 260.0));
    assert_eq!(migrated.graph_sheets[0].spec.title, "Legacy Figure");
    assert!(migrated.graph_sheets[0].spec.custom_title);
    let eb_after = migrated.graph_sheets[0].spec.series[0].y_error_bars.as_ref().unwrap();
    assert_eq!(eb_after.stroke_width_pt, Some(1.75));
    assert_eq!(eb_after.cap_width_pt, Some(5.5));
    assert_eq!(eb_after.small_n, SmallNErrorBars::Show);

    let after_mig_scene = compile_graph(&migrated.graph_sheets[0], &migrated)?;
    assert_eq!(pre_scene, after_mig_scene, "v11 -> v12 migration must produce identical ChartScene");

    // 3b. Explicit `"LegacyV1"` stamped in 0.x archives also opens cleanly as `UnifiedV1`.
    let mut legacy_val = serde_json::to_value(&migrated)?;
    legacy_val["graph_sheets"][0]["spec"]["figure_style"]["profile"] = json!("LegacyV1");
    let legacy_zip = super::common::build_archive_zip_from_value(&legacy_val, CURRENT_SCHEMA_VERSION);
    let from_legacy_tag = open_project_bytes(&legacy_zip)?;
    assert_eq!(from_legacy_tag.graph_sheets[0].spec.figure_style.profile, FigureStyleProfile::UnifiedV1);

    // 4. Save at current schema and reopen, proving round-trip scene equivalence and project-level figure_style persistence.
    let saved_v12 = save_project_bytes(&migrated)?;
    let reopened = open_project_bytes(&saved_v12)?;
    assert_eq!(reopened.schema_version, CURRENT_SCHEMA_VERSION);
    assert_eq!(reopened.graph_sheets[0].spec.figure_style.profile, FigureStyleProfile::UnifiedV1);
    let after_reopen_scene = compile_graph(&reopened.graph_sheets[0], &reopened)?;
    assert_eq!(pre_scene, after_reopen_scene, "v12 save + reopen must produce identical ChartScene");

    let mut with_proj_style = reopened;
    with_proj_style.figure_style = Some(FigureStyle {
        profile: FigureStyleProfile::UnifiedV1,
        type_roles: FigureTypeRoles { title_pt: Some(13.0), ..FigureTypeRoles::default() },
        ..FigureStyle::unified_v1()
    });
    let saved_with_style = save_project_bytes(&with_proj_style)?;
    let reopened_with_style = open_project_bytes(&saved_with_style)?;
    assert_eq!(reopened_with_style.figure_style, with_proj_style.figure_style);

    // 5. Forward-safety refusal: schema_version > CURRENT_SCHEMA_VERSION must be rejected cleanly.
    let future_ver = CURRENT_SCHEMA_VERSION + 1;
    let mut future_val = serde_json::to_value(&migrated)?;
    future_val["schema_version"] = json!(future_ver);
    let err = open_project_bytes(&super::common::build_archive_zip_from_value(&future_val, future_ver)).unwrap_err();
    assert_eq!(err, FormatError::UnsupportedSchemaVersion { version: future_ver, max_supported: CURRENT_SCHEMA_VERSION });

    Ok(())
}

#[test]
fn schema_v19_to_v20_migrates_all_six_legacy_fields() -> TestResult {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, AreaUnderCurveSpec, AucReplicateMode, CorrelationMethod, GroupedTable, ModelComparisonMethod,
        ModelComparisonQuestion, MultivariateSpec, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod, ResultSheet, RmSphericityCorrection,
        SubcolumnMode, SurvivalAnalysisSpec, SurvivalStatusCode, SurvivalStatusCodes, XyTable,
    };

    let mut doc = ProjectDocument::new("V19 Legacy Hygiene")?;
    let xy = DataSheet::new("ds-xy", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::RawReplicates(2), 1, 4)?))?;
    let col = DataSheet::new("ds-col", "Col", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 4)?))?;
    let grp = DataSheet::new("ds-grp", "Grp", TableArchetype::Grouped(GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 3)?))?;
    doc.add_data_sheet(xy)?;
    doc.add_data_sheet(col)?;
    doc.add_data_sheet(grp)?;

    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("r-auc", "ds-xy", AnalysisKind::AreaUnderCurve(AreaUnderCurveSpec::default()))?)?)?;
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
        "r-corr",
        "ds-col",
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { method: CorrelationMethod::Pearson }),
    )?)?)?;
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
        "r-rm",
        "ds-col",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec::for_method(OneWayMethod::RepeatedMeasures)),
    )?)?)?;
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
        "r-km",
        "ds-col",
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: Default::default(),
            mv_time_column: Some(0),
            mv_status_column: Some(1),
            mv_group_column: None,
            status_codes: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        }),
    )?)?)?;
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new(
        "r-nl",
        "ds-xy",
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("four_pl"))),
    )?)?)?;

    // Synthesize a schema-v19 JSON document carrying all 6 legacy fields.
    let mut v19 = serde_json::to_value(&doc)?;
    v19["schema_version"] = json!(19);
    // 5. GroupedTable::replicate_stacking
    v19["data_sheets"][2]["archetype"]["Grouped"]["replicate_stacking"] = json!("Stacked");
    // 1. AreaUnderCurveSpec::independent_time_points
    let auc_obj = v19["result_sheets"][0]["analysis"]["kind"]["AreaUnderCurve"].as_object_mut().ok_or("auc")?;
    auc_obj.remove("replicate_mode");
    auc_obj.insert(String::from("independent_time_points"), json!(true));
    // 2. CorrelationMatrix::spearman_rank
    let corr_obj = v19["result_sheets"][1]["analysis"]["kind"]["Multivariate"]["CorrelationMatrix"].as_object_mut().ok_or("corr")?;
    corr_obj.remove("method");
    corr_obj.insert(String::from("spearman_rank"), json!(true));
    // 3. OneWayMethod::RepeatedMeasures { geisser_greenhouse: true }
    let rm_obj = v19["result_sheets"][2]["analysis"]["kind"]["OneWayAnova"].as_object_mut().ok_or("rm")?;
    rm_obj.insert(String::from("method"), json!({ "RepeatedMeasures": { "geisser_greenhouse": true } }));
    rm_obj.insert(String::from("sphericity_correction"), json!(null));
    // 4. SurvivalAnalysisSpec::KaplanMeier::{event_code, censored_code}
    let km_obj = v19["result_sheets"][3]["analysis"]["kind"]["Survival"]["KaplanMeier"].as_object_mut().ok_or("km")?;
    km_obj.remove("status_codes");
    km_obj.insert(String::from("event_code"), json!(2.0));
    km_obj.insert(String::from("censored_code"), json!(9.0));
    // 6. NonlinearFitSpec::comparison
    let nl_obj = v19["result_sheets"][4]["analysis"]["kind"]["NonlinearRegression"].as_object_mut().ok_or("nl")?;
    nl_obj.insert(String::from("comparison"), json!({ "Aicc": { "alternative_equation_id": "three_pl" } }));

    let v19_zip = super::common::build_archive_zip_from_value(&v19, 19);
    let migrated = open_project_bytes(&v19_zip)?;
    assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);

    match &migrated.result_sheets[0].analysis.kind {
        AnalysisKind::AreaUnderCurve(a) => assert_eq!(a.replicate_mode, AucReplicateMode::IndependentCohortsBailer),
        other => return Err(format!("expected AreaUnderCurve, got {other:?}").into()),
    }
    match &migrated.result_sheets[1].analysis.kind {
        AnalysisKind::Multivariate(MultivariateSpec::CorrelationMatrix { method }) => assert_eq!(*method, CorrelationMethod::Spearman),
        other => return Err(format!("expected CorrelationMatrix, got {other:?}").into()),
    }
    match &migrated.result_sheets[2].analysis.kind {
        AnalysisKind::OneWayAnova(ow) => {
            assert_eq!(ow.method, OneWayMethod::RepeatedMeasures);
            assert_eq!(ow.sphericity_correction, RmSphericityCorrection::GreenhouseGeisser);
        }
        other => return Err(format!("expected OneWayAnova, got {other:?}").into()),
    }
    match &migrated.result_sheets[3].analysis.kind {
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { status_codes, .. }) => {
            assert_eq!(
                *status_codes,
                Some(SurvivalStatusCodes { event: Some(SurvivalStatusCode::Number(2.0)), censored: Some(SurvivalStatusCode::Number(9.0)) })
            );
        }
        other => return Err(format!("expected KaplanMeier, got {other:?}").into()),
    }
    match &migrated.result_sheets[4].analysis.kind {
        AnalysisKind::NonlinearRegression(nl) => {
            assert_eq!(
                nl.effective_comparison(),
                Some((
                    ModelComparisonMethod::Aicc,
                    ModelComparisonQuestion::AlternativeEquation { alternative_equation_id: String::from("three_pl") }
                ))
            );
        }
        other => return Err(format!("expected NonlinearRegression, got {other:?}").into()),
    }

    // Round-trip save + reopen at v20 preserves everything cleanly.
    let reopened = open_project_bytes(&save_project_bytes(&migrated)?)?;
    assert_eq!(reopened, migrated);
    Ok(())
}
