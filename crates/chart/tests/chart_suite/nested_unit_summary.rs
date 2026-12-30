//! Tests for generated nested-graph unit-count captions and summary lines (`R33.7`, `SP2.3`).

use curvebook_chart::{compile_graph, nested_graph_unit_summary, pluralize_nested_noun, preflight_check_scene};
use curvebook_doc::{
    Cell, DataSheet, ErrorBarDirection, ErrorBarMetric, ErrorBarSpec, GraphSheet, GraphicalDataObject, NestedTable, ProjectDocument,
    ReplicateOverlayStyle, SheetId, SummaryMeasure, TableArchetype,
};
use curvebook_palette::Rgba8;

use crate::common::{TestResult, all_points_finite};

fn build_mice_wells_nested_table() -> TestResult<NestedTable> {
    let mut nested = NestedTable::new(2, 4, 3)?;
    nested.row_titles = vec![String::from("Well 1"), String::from("Well 2"), String::from("Well 3")];
    nested.groups[0].title = String::from("Control");
    nested.groups[1].title = String::from("Treated");
    for (group, base) in nested.groups.iter_mut().zip([10.0_f64, 20.0_f64]) {
        group.subcolumn_titles = (1..=4).map(|i| format!("Mouse {i}")).collect();
        for (r, row) in group.cells.iter_mut().enumerate() {
            for (b, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(base + (b as f64) * 2.0 + (r as f64) * 0.2);
            }
        }
    }
    Ok(nested)
}

#[test]
fn nested_graph_emits_unit_count_and_summary_caption_in_scene() -> TestResult {
    let nested = build_mice_wells_nested_table()?;
    let mut doc = ProjectDocument::default();
    let ds = DataSheet::new(SheetId::new("ds-nested-cap"), "MiceWells", TableArchetype::Nested(nested.clone()))?;
    doc.add_data_sheet(ds.clone())?;

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nested-cap"), &ds)?;
    for s in &mut gs.spec.series {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgba(0x44, 0x77, 0xAA, 0xFF),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        };
        s.y_error_bars = Some(ErrorBarSpec {
            metric: ErrorBarMetric::ConfidenceInterval95,
            direction: ErrorBarDirection::Both,
            cap_width_pt: Some(6.0),
            stroke_width_pt: Some(1.25),
            ..ErrorBarSpec::default()
        });
    }

    let expected = "n = 4 mice/group (from wells); points are unit means; bars show 95% CI of unit means";
    assert_eq!(nested_graph_unit_summary(&gs, &nested).as_deref(), Some(expected));

    let scene = compile_graph(&gs, &doc)?;
    assert!(all_points_finite(&scene));
    let texts: Vec<String> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            curvebook_chart::ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t == expected), "expected nested unit caption `{expected}` in scene texts: {texts:?}");

    let issues = preflight_check_scene(&scene);
    assert!(
        issues.iter().all(|i| !i.message.contains("out of bounds") && !i.message.contains("outside")),
        "nested caption must stay within scene bounds: {issues:?}"
    );
    Ok(())
}

#[test]
fn nested_graph_summary_adapts_to_varying_units_single_unit_and_default_labels() -> TestResult {
    // 1. Default A:1 / B:1 labels -> falls back to "units", varying unit counts 1..=3
    let mut nested = NestedTable::new(2, 3, 2)?;
    nested.groups[0].title = String::from("Ctrl");
    nested.groups[1].title = String::from("Drug");
    nested.groups[0].subcolumn_titles = vec![String::from("Ctrl:1"), String::from("Ctrl:2"), String::from("Ctrl:3")];
    nested.groups[1].subcolumn_titles = vec![String::from("Drug:1"), String::from("Drug:2"), String::from("Drug:3")];
    // Group 0 has 1 active unit; Group 1 has 3 active units
    nested.groups[0].cells[0][0] = Cell::number(5.0);
    nested.groups[0].cells[1][0] = Cell::number(6.0);
    for b in 0..3 {
        nested.groups[1].cells[0][b] = Cell::number(10.0 + b as f64);
        nested.groups[1].cells[1][b] = Cell::number(11.0 + b as f64);
    }

    let ds = DataSheet::new(SheetId::new("ds-nested-var"), "VarUnits", TableArchetype::Nested(nested.clone()))?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nested-var"), &ds)?;
    for s in &mut gs.spec.series {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgba(0x44, 0x77, 0xAA, 0xFF),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: None,
        };
        s.y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sem, ..ErrorBarSpec::default() });
    }
    let summary = nested_graph_unit_summary(&gs, &nested).expect("non-empty nested table");
    assert_eq!(summary, "n = 1\u{2013}3 units/group (4 total); bars show SEM of unit means");

    // 2. All groups n = 1 with inferential error bar -> notes omission honestly
    let mut single = NestedTable::new(1, 1, 3)?;
    single.groups[0].title = String::from("Only");
    single.groups[0].subcolumn_titles = vec![String::from("Donor 1")];
    single.groups[0].cells[0][0] = Cell::number(1.0);
    single.groups[0].cells[1][0] = Cell::number(2.0);
    let ds1 = DataSheet::new(SheetId::new("ds-single"), "Single", TableArchetype::Nested(single.clone()))?;
    let mut gs1 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-single"), &ds1)?;
    gs1.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Mean,
        fill_color: Rgba8::rgba(0x44, 0x77, 0xAA, 0xFF),
        border_color: Rgba8::BLACK,
        border_width_pt: 1.0,
        replicate_overlay: None,
    };
    gs1.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::ConfidenceInterval95, ..ErrorBarSpec::default() });
    assert_eq!(
        nested_graph_unit_summary(&gs1, &single).as_deref(),
        Some("n = 1 donor; bars show mean of unit means (inferential error bars omitted for n = 1)")
    );

    // 3. Empty nested table -> None
    let empty = NestedTable::new(2, 2, 2)?;
    assert_eq!(nested_graph_unit_summary(&gs, &empty), None);

    // 4. Pluralization helper sanity
    assert_eq!(pluralize_nested_noun("mouse", 1), "mouse");
    assert_eq!(pluralize_nested_noun("mouse", 4), "mice");
    assert_eq!(pluralize_nested_noun("well", 3), "wells");
    assert_eq!(pluralize_nested_noun("colony", 2), "colonies");
    assert_eq!(pluralize_nested_noun("dish", 2), "dishes");
    Ok(())
}

#[test]
fn nested_graph_unit_summary_omits_small_n_default_bar_and_95ci() -> TestResult {
    // CB-1314: For n <= 3 units under UnifiedV1 with default ErrorBarSpec::default(),
    // the default AlignedDotPlot omits inferential 95% CI error bars (drawing crossbar + points only),
    // and explicit BarWithReplicates keeps bars while omitting the default 95% CI error bars.
    let mut nested = NestedTable::new(2, 3, 2)?;
    nested.groups[0].title = String::from("Ctrl");
    nested.groups[1].title = String::from("Drug");
    nested.groups[0].subcolumn_titles = vec![String::from("Mouse 1"), String::from("Mouse 2"), String::from("Mouse 3")];
    nested.groups[1].subcolumn_titles = vec![String::from("Mouse 4"), String::from("Mouse 5"), String::from("Mouse 6")];
    for (g, group) in nested.groups.iter_mut().enumerate() {
        for (r, row) in group.cells.iter_mut().enumerate() {
            for (b, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number((10 + r) as f64 + (g as f64) * 5.0 + (b as f64));
            }
        }
    }
    let ds = DataSheet::new(SheetId::new("ds-nested-small-n"), "SmallN", TableArchetype::Nested(nested.clone()))?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nested-small-n"), &ds)?;

    // Default new Nested graph (AlignedDotPlot + 95% CI) omits 95% CI error bars and draws no bars at n <= 3.
    let dot_summary = nested_graph_unit_summary(&gs, &nested).expect("non-empty dot summary");
    assert!(
        !dot_summary.contains("bars show") && !dot_summary.contains("95% CI") && !dot_summary.contains("error bars show"),
        "UnifiedV1 small-n AlignedDotPlot must not claim omitted bars or 95% CI error bars: `{dot_summary}`"
    );
    assert!(dot_summary.contains("points are unit means"), "expected point unit-mean note: `{dot_summary}`");

    // Explicit BarWithReplicates at n <= 3 keeps its bars while omitting the noisy default 95% CI error bar.
    for s in &mut gs.spec.series {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgba(0x44, 0x77, 0xAA, 0xFF),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        };
        s.y_error_bars = Some(ErrorBarSpec::default());
    }
    let summary = nested_graph_unit_summary(&gs, &nested).expect("non-empty nested summary");
    assert!(
        summary.contains("bars show mean of unit means") && !summary.contains("95% CI"),
        "UnifiedV1 small-n explicit bar graph must disclose bars while omitting 95% CI error bars: `{summary}`"
    );
    assert!(summary.contains("points are unit means"), "expected point unit-mean note: `{summary}`");

    // A figure saved before the small-n choice was stored has no filled bar here, and says so.
    for s in &mut gs.spec.series {
        s.y_error_bars = Some(ErrorBarSpec { small_n: Default::default(), ..ErrorBarSpec::default() });
    }
    assert_eq!(nested_graph_unit_summary(&gs, &nested).as_deref(), Some("n = 3 mice/group; points are unit means"));
    Ok(())
}

#[test]
fn nested_caption_names_the_drawn_centre_and_the_groups_without_interval() -> TestResult {
    let mut nested = NestedTable::new(2, 4, 1)?;
    for (group, units) in nested.groups.iter_mut().zip([4, 3]) {
        for (b, cell) in group.cells[0].iter_mut().take(units).enumerate() {
            *cell = Cell::number(10.0 + b as f64);
        }
    }
    let ds = DataSheet::new(SheetId::new("ds-centre"), "Centre", TableArchetype::Nested(nested.clone()))?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-centre"), &ds)?;
    for s in &mut gs.spec.series {
        if let GraphicalDataObject::AlignedDotPlot { summary, .. } = &mut s.gdo {
            *summary = SummaryMeasure::Median;
        }
    }
    let caption = nested_graph_unit_summary(&gs, &nested).expect("caption");
    assert!(
        caption.ends_with("points are unit means; error bars show 95% CI of the median of unit means (not drawn for 1 group with n \u{2264} 3)"),
        "{caption}"
    );
    Ok(())
}

#[test]
fn nested_single_unit_bar_with_replicates_and_low_n_box_whisker_disclosures_are_honest() -> TestResult {
    // CB-1335: n = 1 nested bar with replicate_overlay: Some(_) draws a bar (not points-only),
    // so caption must state bars + inferential error bars omitted for n = 1.
    let mut nested1 = NestedTable::new(1, 1, 2)?;
    nested1.groups[0].title = String::from("Ctrl");
    nested1.groups[0].subcolumn_titles = vec![String::from("Donor 1")];
    nested1.groups[0].cells[0][0] = Cell::number(10.0);
    nested1.groups[0].cells[1][0] = Cell::number(12.0);
    let ds1 = DataSheet::new(SheetId::new("ds-n1-rep"), "N1Rep", TableArchetype::Nested(nested1.clone()))?;
    let mut gs1 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-n1-rep"), &ds1)?;
    gs1.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Mean,
        fill_color: Rgba8::rgba(0x44, 0x77, 0xAA, 0xFF),
        border_color: Rgba8::BLACK,
        border_width_pt: 1.0,
        replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
    };
    gs1.spec.series[0].y_error_bars = Some(ErrorBarSpec::default());
    let summary1 = nested_graph_unit_summary(&gs1, &nested1).expect("n=1 summary");
    assert!(
        summary1.contains("bars show mean of unit means") && summary1.contains("inferential error bars omitted for n = 1"),
        "n = 1 bar with replicate overlay must honestly disclose drawn bar: `{summary1}`"
    );

    // CB-1338: Nested box-and-whisker with < 5 units falls back to points, so dispersion labels must omit whiskers.
    let mut nested3 = NestedTable::new(1, 3, 2)?;
    nested3.groups[0].title = String::from("Ctrl");
    for b in 0..3 {
        nested3.groups[0].cells[0][b] = Cell::number(5.0 + b as f64);
        nested3.groups[0].cells[1][b] = Cell::number(6.0 + b as f64);
    }
    let ds3 = DataSheet::new(SheetId::new("ds-n3-box"), "N3Box", TableArchetype::Nested(nested3))?;
    let mut gs3 = GraphSheet::new_uninitialized_for_data(SheetId::new("g-n3-box"), &ds3)?;
    gs3.spec.series[0].gdo = GraphicalDataObject::BoxAndWhisker {
        whiskers: curvebook_doc::WhiskerMethod::Tukey1_5Iqr,
        fill_color: Rgba8::rgba(0x44, 0x77, 0xAA, 0xFF),
        stroke_color: Rgba8::BLACK,
        show_outliers: true,
        show_all_points: false,
    };
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds3)?;
    doc.add_graph_sheet(gs3.clone())?;
    let (_, whiskers) = curvebook_chart::scales::collect_graph_dispersion_labels(&gs3.spec, &doc);
    assert!(whiskers.is_empty(), "nested box plot falling back to points (n < 5) must not disclose whiskers: {whiskers:?}");
    Ok(())
}

#[test]
fn nested_caption_names_every_error_bar_type_in_use() -> TestResult {
    // CB-2021: the first group's error bars used to name all groups.
    let nested = build_mice_wells_nested_table()?;
    let ds = DataSheet::new(SheetId::new("ds-nested-mixed"), "Mixed", TableArchetype::Nested(nested.clone()))?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nested-mixed"), &ds)?;
    for (s, metric) in gs.spec.series.iter_mut().zip([ErrorBarMetric::Sd, ErrorBarMetric::Sem]) {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgba(0x44, 0x77, 0xAA, 0xFF),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        };
        s.y_error_bars = Some(ErrorBarSpec { metric, ..ErrorBarSpec::default() });
    }
    assert_eq!(
        nested_graph_unit_summary(&gs, &nested).as_deref(),
        Some("n = 4 mice/group (from wells); points are unit means; bars show SD or SEM of unit means")
    );
    Ok(())
}
