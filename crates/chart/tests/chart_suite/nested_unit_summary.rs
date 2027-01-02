//! Tests for generated nested-graph unit-count captions and summary lines (`R33.7`, `SP2.3`).

use curvebook_chart::{
    FigureCaptionFacts, FigureDescription, compile_graph, nested_graph_unit_summary, nested_graph_unit_summary_for_sheet, pluralize_nested_noun,
    preflight_check_scene,
};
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
fn nested_graph_keeps_unit_count_and_summary_in_caption_not_on_canvas() -> TestResult {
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
    let expected_for_sheet_head =
        "n = 4 mice/group (from wells); large points are unit means; small points are individual observations; bars show 95% CI of unit means";
    let scope_note = "grouping only (independent unit not declared); 24 observations";
    let expected_for_sheet = format!("{expected_for_sheet_head}; {scope_note}");
    assert_eq!(nested_graph_unit_summary(&gs, &nested).as_deref(), Some(expected));
    assert_eq!(nested_graph_unit_summary_for_sheet(&gs, &ds, &nested).as_deref(), Some(expected_for_sheet.as_str()));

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
    assert!(
        texts.iter().all(|t| !t.contains("n = 4 mice") && !t.contains("unit means") && !t.contains("grouping only")),
        "nested unit-count footnote must not be rendered onto the plot canvas (VP8.4), got texts: {texts:?}"
    );

    let caption = FigureCaptionFacts::resolve(&gs, &scene, &doc).render_english();
    assert!(caption.contains(&expected_for_sheet), "separate figure caption must retain full nested summary: {caption}");
    let description = FigureDescription::from_graph(&gs, &scene, &doc);
    assert!(description.caption.contains(&expected_for_sheet), "accessible description must retain full nested summary: {}", description.caption);

    let issues = preflight_check_scene(&scene);
    assert!(
        issues.iter().all(|i| !i.message.contains("out of bounds") && !i.message.contains("outside")),
        "nested scene must stay within bounds: {issues:?}"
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

#[test]
fn nested_three_cultures_of_100_cells_separates_units_observations_and_declarations() -> TestResult {
    use curvebook_chart::{FigureCaptionFacts, ScenePrimitive, nested_graph_unit_summary_for_sheet};
    use curvebook_doc::{FigureStyleProfile, SmallNErrorBars, StudyDeclaration, StudySourceRef, WhiskerMethod};

    let mut nested = NestedTable::new(1, 3, 100)?;
    nested.row_titles = (1..=100).map(|r| format!("Cell {r}")).collect();
    nested.groups[0].title = String::from("Culture Set");
    nested.groups[0].subcolumn_titles = (1..=3).map(|b| format!("Culture {b}")).collect();
    for (r, row) in nested.groups[0].cells.iter_mut().enumerate() {
        for (b, cell) in row.iter_mut().enumerate() {
            *cell = Cell::number(10.0 + (b as f64) * 5.0 + ((r as f64) - 49.5) * 0.1);
        }
    }

    let ds_undeclared = DataSheet::new(SheetId::new("ds-cultures"), "Cultures", TableArchetype::Nested(nested.clone()))?;
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds_undeclared.clone())?;
    let gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cultures"), &ds_undeclared)?;

    // 1. Without declared independence: grouping only, 3 units separated from 300 observations, default 95% CI omitted.
    let undeclared_summary = nested_graph_unit_summary_for_sheet(&gs, &ds_undeclared, &nested).expect("undeclared summary");
    assert!(
        undeclared_summary.contains("n = 3 cultures (from cells)")
            && undeclared_summary.contains("grouping only (independent unit not declared); 300 observations")
            && !undeclared_summary.contains("95% CI"),
        "{undeclared_summary}"
    );
    let scene = compile_graph(&gs, &doc)?;
    assert!(all_points_finite(&scene));
    assert_eq!(scene.plotted_points.len(), 3, "only 3 culture unit means should be prominent plotted points");
    let sub_idx = scene.primitives.iter().position(|p| matches!(p, ScenePrimitive::PushGroup { id } if id == "nested-subordinate-points"));
    assert!(sub_idx.is_some(), "expected subordinate observations group behind unit summaries");
    assert!(
        !scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::PushGroup { id } if id == "error-bars")),
        "default 95% CI should be omitted at n = 3 units"
    );
    let caption_undeclared = FigureCaptionFacts::resolve(&gs, &scene, &doc).render_english();
    assert!(caption_undeclared.contains("grouping only (independent unit not declared); 300 observations"), "{caption_undeclared}");

    // Determinism: repeat compile emits identical primitives.
    assert_eq!(compile_graph(&gs, &doc)?.primitives, scene.primitives);

    // 2. Broken independent_unit binding is NOT treated as declared independence.
    let mut ds_broken = ds_undeclared.clone();
    ds_broken.study_design = Some(StudyDeclaration {
        independent_unit: Some(StudySourceRef::Broken { previous_col: Some(0), reason: Some(String::from("deleted")) }),
        ..StudyDeclaration::default()
    });
    let broken_summary = nested_graph_unit_summary_for_sheet(&gs, &ds_broken, &nested).expect("broken summary");
    assert!(broken_summary.contains("grouping only (independent unit not declared)"), "{broken_summary}");

    // 3. With explicit independent_unit declaration: reports declared independent units separately from 300 observations,
    //    still omits default 95% CI, and preserves an explicitly chosen 95% CI (`SmallNErrorBars::Show`).
    let mut ds_declared = ds_undeclared.clone();
    ds_declared.study_design = Some(StudyDeclaration { independent_unit: Some(StudySourceRef::Column { col: 0 }), ..StudyDeclaration::default() });
    let mut doc_decl = ProjectDocument::default();
    doc_decl.add_data_sheet(ds_declared.clone())?;
    let declared_summary = nested_graph_unit_summary_for_sheet(&gs, &ds_declared, &nested).expect("declared summary");
    assert!(declared_summary.contains("declared independent units; 300 observations") && !declared_summary.contains("95% CI"), "{declared_summary}");
    let mut gs_explicit = gs.clone();
    gs_explicit.spec.series[0].y_error_bars =
        Some(ErrorBarSpec { metric: ErrorBarMetric::ConfidenceInterval95, small_n: SmallNErrorBars::Show, ..ErrorBarSpec::default() });
    let explicit_summary = nested_graph_unit_summary_for_sheet(&gs_explicit, &ds_declared, &nested).expect("explicit CI summary");
    assert!(explicit_summary.contains("95% CI") && explicit_summary.contains("declared independent units; 300 observations"), "{explicit_summary}");
    let scene_explicit = compile_graph(&gs_explicit, &doc_decl)?;
    assert!(
        scene_explicit.primitives.iter().any(|p| matches!(p, ScenePrimitive::PushGroup { id } if id == "error-bars")),
        "explicitly chosen 95% CI at n = 3 must remain drawn"
    );
    let caption_decl = FigureCaptionFacts::resolve(&gs_explicit, &scene_explicit, &doc_decl).render_english();
    assert!(caption_decl.contains("declared independent units; 300 observations"), "{caption_decl}");

    // 4. Requesting BoxAndWhisker or Violin at n = 3 discloses fallback to unit-mean points and keeps subordinate cloud.
    for gdo in [
        GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::Tukey1_5Iqr,
            fill_color: Rgba8::rgba(0x44, 0x77, 0xAA, 0xFF),
            stroke_color: Rgba8::BLACK,
            show_outliers: true,
            show_all_points: false,
        },
        GraphicalDataObject::Violin {
            fill_color: Rgba8::rgba(0x44, 0x77, 0xAA, 0xFF),
            stroke_color: Rgba8::BLACK,
            clip_to_observed_range: true,
            show_median_and_quartiles: true,
            half_violin_with_points: false,
        },
    ] {
        let mut gs_dist = gs.clone();
        gs_dist.spec.series[0].gdo = gdo;
        let scene_dist = compile_graph(&gs_dist, &doc)?;
        assert_eq!(scene_dist.plotted_points.len(), 3);
        assert!(
            scene_dist.warnings.iter().any(|w| w.code == "nested_summary_level" && w.message.contains("below n = 5")),
            "expected disclosed n < 5 fallback warning, got {:?}",
            scene_dist.warnings
        );
        assert!(scene_dist.primitives.iter().any(|p| matches!(p, ScenePrimitive::PushGroup { id } if id == "nested-subordinate-points")));
    }

    // 5. LegacyV1 preserves saved scenes without injecting nested subordinate observation dots.
    let mut gs_legacy = gs.clone();
    gs_legacy.spec.figure_style.profile = FigureStyleProfile::LegacyV1;
    let scene_legacy = compile_graph(&gs_legacy, &doc)?;
    assert!(!scene_legacy.primitives.iter().any(|p| matches!(p, ScenePrimitive::PushGroup { id } if id == "nested-subordinate-points")));
    Ok(())
}

#[test]
fn nested_subordinate_observations_expand_auto_y_warn_when_hidden_and_name_mismatched_unit() -> TestResult {
    use curvebook_chart::{ScenePrimitive, nested_graph_unit_summary_for_sheet};
    use curvebook_doc::{StudyDeclaration, StudySourceRef};
    use curvebook_palette::MarkerStyle;

    // 3 units all have mean = 10, but individual observations spread from 0 to 100.
    let mut nested = NestedTable::new(1, 3, 2)?;
    nested.row_titles = vec![String::from("Cell 1"), String::from("Cell 2")];
    nested.groups[0].title = String::from("Treated");
    nested.groups[0].subcolumn_titles = (1..=3).map(|b| format!("Dish {b}")).collect();
    for b in 0..3 {
        nested.groups[0].cells[0][b] = Cell::number(0.0);
        nested.groups[0].cells[1][b] = Cell::number(20.0 + (b as f64) * 40.0); // max = 100.0
    }
    let mut ds = DataSheet::new(SheetId::new("nested-spread"), "Spread", TableArchetype::Nested(nested.clone()))?;
    ds.study_design = Some(StudyDeclaration {
        independent_unit: Some(StudySourceRef::Level { col: 0, level_index: None, label: Some(String::from("Cage")) }),
        ..StudyDeclaration::default()
    });
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone())?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nested-spread"), &ds)?;
    gs.spec.series[0].gdo =
        GraphicalDataObject::AlignedDotPlot { summary: SummaryMeasure::Mean, marker: MarkerStyle::default(), show_crossbar: true };

    // Caption distinguishes large unit means from small observations & names mismatched declared unit.
    let summary = nested_graph_unit_summary_for_sheet(&gs, &ds, &nested).expect("summary");
    assert!(summary.contains("large points are unit means; small points are individual observations"), "{summary}");
    assert!(summary.contains("declared independent unit (Cage)"), "{summary}");

    // Auto Y range includes all subordinate observations up to 100 (no hidden warning).
    let scene_auto = compile_graph(&gs, &doc)?;
    assert!(
        !scene_auto.warnings.iter().any(|w| w.code == "nested_subordinate_observations_hidden"),
        "auto Y range should include subordinate observations: {:?}",
        scene_auto.warnings
    );
    let y_tick_max = scene_auto
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if t.anchor == curvebook_chart::TextAnchor::End => t.rich.plain_text().parse::<f64>().ok(),
            _ => None,
        })
        .fold(f64::NEG_INFINITY, f64::max);
    assert!(y_tick_max >= 100.0, "expected auto Y axis to reach >= 100, got max tick {y_tick_max}");

    // Manual Y range [0, 30] hides high subordinate observations and emits nested_subordinate_observations_hidden.
    let mut gs_man = gs.clone();
    gs_man.spec.y_axis.segments[0].min = Some(0.0);
    gs_man.spec.y_axis.segments[0].max = Some(30.0);
    let scene_man = compile_graph(&gs_man, &doc)?;
    assert!(
        scene_man.warnings.iter().any(|w| w.code == "nested_subordinate_observations_hidden" && w.message.contains("2 subordinate")),
        "expected hidden subordinate warning with count 2, got {:?}",
        scene_man.warnings
    );
    Ok(())
}
