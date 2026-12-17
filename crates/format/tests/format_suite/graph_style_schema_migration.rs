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
    assert_eq!(CURRENT_SCHEMA_VERSION, 14);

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
