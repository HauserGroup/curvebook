use curvebook_doc::{
    BracketLabelMode, BracketStyle, Cell, ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, GraphicalDataObject, GroupedArrangement,
    GroupedTable, PairwiseBracketSpec, PointStyleOverride, ProjectDocument, ReplicateOverlayStyle, SheetId, SubcolumnMode, SummaryMeasure,
    TableArchetype,
};
use curvebook_palette::{MarkerShape, Rgba8};

use crate::{ScenePrimitive, compile_graph};

#[test]
fn column_point_overrides_restyle_and_hide_individual_points() {
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 3).expect("column table");
    table.data_sets[0].cells = vec![vec![Cell::number(4.0)], vec![Cell::number(7.0)], vec![Cell::number(11.0)]].into();
    let ds = DataSheet::new(SheetId::new("col_1"), "Samples", TableArchetype::Column(table)).expect("data sheet");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_1"), &ds).expect("graph sheet");
    gs.spec.series[0].gdo = GraphicalDataObject::AlignedDotPlot {
        summary: SummaryMeasure::Mean,
        marker: curvebook_palette::MarkerStyle::default(),
        show_crossbar: false,
    };
    let custom_color = Rgba8::rgb(204, 121, 167);
    gs.spec.point_overrides = vec![
        PointStyleOverride {
            series_index: 0,
            point_index: 1,
            color: Some(custom_color),
            symbol: Some(MarkerShape::Diamond),
            size_pt: Some(9.0),
            ..PointStyleOverride::default()
        },
        PointStyleOverride { series_index: 0, point_index: 2, hidden: true, ..PointStyleOverride::default() },
    ];

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add data");
    doc.add_graph_sheet(gs.clone()).expect("add graph");
    let scene = compile_graph(&gs, &doc).expect("compile graph");

    assert_eq!(scene.plotted_points.len(), 2, "hidden row should not emit plotted point metadata");
    assert!(scene.plotted_points.iter().all(|p| p.source_cell.row != 2));
    let overridden_meta = scene.plotted_points.iter().find(|p| p.source_cell.row == 1).expect("row 1 plotted");
    assert!((overridden_meta.radius_pt - 4.5).abs() < 1e-6);
    assert!(scene.primitives.iter().any(|prim| { matches!(prim, ScenePrimitive::Path { fill: Some(f), .. } if f.color == custom_color) }));
}

#[test]
fn stacked_grouped_guards_intra_stack_brackets_and_clamps_inter_stack_brackets() {
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 2).expect("grouped");
    g.row_titles = vec![String::from("Day 1"), String::from("Day 2")];
    g.data_sets[0].title = String::from("Drug A");
    g.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(20.0)]].into();
    g.data_sets[1].title = String::from("Drug B");
    g.data_sets[1].cells = vec![vec![Cell::number(15.0)], vec![Cell::number(25.0)]].into();
    let ds = DataSheet::new(SheetId::new("grp_1"), "Grouped", TableArchetype::Grouped(g)).expect("sheet");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_1"), &ds).expect("graph");
    gs.spec.grouped_arrangement = GroupedArrangement::Stacked;
    gs.spec.comparisons = vec![
        // Intra-stack (Day 1 Drug A vs Day 1 Drug B at same X): must be guarded cleanly.
        PairwiseBracketSpec {
            result_sheet_id: SheetId::new("res_missing"),
            group_a: 0,
            group_b: 1,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::Custom(String::from("intra")),
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 8.5,
            bracket_step_pt: Some(14.0),
            cells: None,
        },
        // Inter-stack (Day 1 vs Day 2 across distinct X positions): placed cleanly above stack summit inside canvas.
        PairwiseBracketSpec {
            result_sheet_id: SheetId::new("res_missing"),
            group_a: 0,
            group_b: 2,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::Custom(String::from("p=0.01")),
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 8.5,
            bracket_step_pt: Some(14.0),
            cells: None,
        },
    ];

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add data");
    doc.add_graph_sheet(gs.clone()).expect("add graph");
    let scene = compile_graph(&gs, &doc).expect("compile stacked");

    assert!(scene.warnings.iter().any(|w| w.code == "stacked_bracket_guarded"));
    assert!(!scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "intra")));
    let inter_label = scene
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "p=0.01" => Some(t.anchor_pt.y),
            _ => None,
        })
        .expect("inter-stack bracket label rendered");
    assert!(inter_label >= 24.0 && inter_label < scene.plot_rect_pt.bottom(), "bracket y={inter_label} out of panel frame");
}

#[test]
fn superimposed_grouped_draws_larger_bars_behind_smaller_bars() {
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 1).expect("grouped");
    g.row_titles = vec![String::from("Baseline")];
    // Series 0 is shorter (10.0) than Series 1 (30.0); in Superimposed order Series 1 renders BEFORE Series 0 so Series 0 is in front.
    g.data_sets[0].title = String::from("Short");
    g.data_sets[0].cells = vec![vec![Cell::number(10.0)]].into();
    g.data_sets[1].title = String::from("Tall");
    g.data_sets[1].cells = vec![vec![Cell::number(30.0)]].into();
    let ds = DataSheet::new(SheetId::new("grp_sup"), "Superimposed", TableArchetype::Grouped(g)).expect("sheet");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_sup"), &ds).expect("graph");
    gs.spec.grouped_arrangement = GroupedArrangement::Superimposed;
    gs.spec.series[0].gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Mean,
        fill_color: Rgba8::rgb(0, 114, 178),
        border_color: Rgba8::rgb(0, 114, 178),
        border_width_pt: 1.0,
        replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
    };
    gs.spec.series[1].gdo = GraphicalDataObject::BarWithReplicates {
        summary: SummaryMeasure::Mean,
        fill_color: Rgba8::rgb(213, 94, 0),
        border_color: Rgba8::rgb(213, 94, 0),
        border_width_pt: 1.0,
        replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
    };

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add data");
    doc.add_graph_sheet(gs.clone()).expect("add graph");
    let scene = compile_graph(&gs, &doc).expect("compile superimposed");

    let bar_colors: Vec<Rgba8> = scene
        .primitives
        .iter()
        .filter_map(|prim| match prim {
            ScenePrimitive::Path { fill: Some(f), clip: Some(_), .. } if f.color == Rgba8::rgb(0, 114, 178) || f.color == Rgba8::rgb(213, 94, 0) => {
                Some(f.color)
            }
            _ => None,
        })
        .collect();
    assert_eq!(bar_colors.first().copied(), Some(Rgba8::rgb(213, 94, 0)));
    assert_eq!(bar_colors.last().copied(), Some(Rgba8::rgb(0, 114, 178)));
}

#[test]
fn cld_display_modes_avoid_bracket_and_title_collisions_across_bar_and_box() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CompactLetterDisplaySpec, OneWayAnovaSpec, PairwiseComparisonRecord, PairwiseDisplayMode, ResultSheet,
        ResultStatus,
    };

    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4).expect("column table");
    table.data_sets[0].title = String::from("Ctrl");
    table.data_sets[1].title = String::from("Mid");
    table.data_sets[2].title = String::from("High");
    for (c, base) in [(0, 10.0), (1, 14.0), (2, 22.0)] {
        table.data_sets[c].cells =
            vec![vec![Cell::number(base - 1.0)], vec![Cell::number(base)], vec![Cell::number(base + 1.0)], vec![Cell::number(base)]].into();
    }
    let ds = DataSheet::new(SheetId::new("col_cld"), "Treatment", TableArchetype::Column(table)).expect("ds");

    let mut anova_spec = OneWayAnovaSpec::default();
    anova_spec.multiplicity.method = curvebook_doc::MultiplicityMethod::TukeyHsd;
    let spec = AnalysisSpec::new(SheetId::new("res_anova"), SheetId::new("col_cld"), AnalysisKind::OneWayAnova(anova_spec)).expect("spec");
    let mut res = ResultSheet::new(spec).expect("res");
    res.status = ResultStatus::UpToDate;
    res.pairwise_comparisons = vec![
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: String::from("Ctrl"),
            label_b: String::from("Mid"),
            estimate_diff: Some(-4.0),
            raw_p_or_q: 0.14,
            is_fdr_q: false,
            significant: false,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 2,
            label_a: String::from("Ctrl"),
            label_b: String::from("High"),
            estimate_diff: Some(-12.0),
            raw_p_or_q: 0.001,
            is_fdr_q: false,
            significant: true,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
        PairwiseComparisonRecord {
            group_a: 1,
            group_b: 2,
            label_a: String::from("Mid"),
            label_b: String::from("High"),
            estimate_diff: Some(-8.0),
            raw_p_or_q: 0.12,
            is_fdr_q: false,
            significant: false,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
    ];

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_cld"), &ds).expect("gs");
    gs.spec.title = String::from("CLD Height Title");
    gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res_anova")));
    gs.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
    gs.spec.comparisons = vec![PairwiseBracketSpec {
        result_sheet_id: SheetId::new("res_anova"),
        group_a: 0,
        group_b: 2,
        style: BracketStyle::Square,
        label_mode: BracketLabelMode::Custom(String::from("**sig**")),
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 8.5,
        bracket_step_pt: Some(14.0),
        cells: None,
    }];

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_result_sheet(res).expect("add res");
    doc.add_graph_sheet(gs.clone()).expect("add gs");

    // 1. CompactLetterDisplayOnly: letters appear (`a` for High, `ab` for Mid, `b` for Ctrl), brackets suppressed.
    let scene_only = compile_graph(&gs, &doc).expect("compile cld only");
    assert!(scene_only.warnings.is_empty(), "unexpected warnings: {:?}", scene_only.warnings);
    let texts: Vec<(f64, f64, String)> = scene_only
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some((t.anchor_pt.x, t.anchor_pt.y, t.rich.plain_text())),
            _ => None,
        })
        .collect();
    assert!(!texts.iter().any(|(_, _, s)| s == "sig"), "CompactLetterDisplayOnly must suppress brackets");
    let a_lbl = texts.iter().find(|(_, _, s)| s == "a").expect("label a");
    let ab_lbl = texts.iter().find(|(_, _, s)| s == "ab").expect("label ab");
    let b_lbl = texts.iter().find(|(_, _, s)| s == "b").expect("label b");
    assert!(b_lbl.0 < ab_lbl.0 && ab_lbl.0 < a_lbl.0, "High should sit rightmost as 'a', Ctrl leftmost as 'b'");
    assert!(a_lbl.1 >= 24.0 && ab_lbl.1 >= 24.0 && b_lbl.1 >= 24.0, "CLD letters must sit below title");
    let caption = texts
        .iter()
        .find(|(_, _, s)| s.contains("sharing at least one letter are not significantly different"))
        .expect("CLD graph must render a self-explaining caption");
    assert!(
        caption.2.contains("Games\u{2013}Howell test") && caption.2.contains("\u{03b1} = 0.05"),
        "CLD caption must name the executed test and alpha, got: {}",
        caption.2
    );
    assert!(caption.1 > scene_only.plot_rect_pt.bottom(), "CLD caption must sit below plot area");

    // Alpha override on CLD spec updates the caption threshold.
    let mut gs_alpha01 = gs.clone();
    if let Some(cld) = gs_alpha01.spec.compact_letter_display.as_mut() {
        cld.alpha_override = Some(0.01);
    }
    let scene_alpha01 = compile_graph(&gs_alpha01, &doc).expect("compile cld alpha 0.01");
    let caption_01 = scene_alpha01
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .find(|s| s.contains("sharing at least one letter are not significantly different"))
        .expect("CLD caption with alpha override");
    assert!(caption_01.contains("\u{03b1} = 0.01"), "expected overridden alpha in CLD caption, got: {caption_01}");

    // 2. BracketsAndCompactLetterDisplay: brackets render ABOVE CLD letters with zero overlap.
    let mut gs_both = gs.clone();
    gs_both.spec.pairwise_display_mode = PairwiseDisplayMode::BracketsAndCompactLetterDisplay;
    let scene_both = compile_graph(&gs_both, &doc).expect("compile cld + brackets");
    let cld_top_a = scene_both
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if matches!(t.rich.plain_text().as_str(), "a" | "ab" | "b") => Some(t.anchor_pt.y - t.font_size_pt),
            _ => None,
        })
        .fold(f64::INFINITY, f64::min);
    let sig_y = scene_both
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "sig" => Some(t.anchor_pt.y),
            _ => None,
        })
        .expect("bracket text rendered");
    assert!(sig_y + 3.5 < cld_top_a, "bracket baseline+leg ({sig_y}+3.5) must clear top of CLD labels ({cld_top_a})");
    assert!(sig_y >= 24.0, "bracket text must clear title floor");

    // 3. BoxAndWhisker variant preserves CLD letters cleanly.
    let mut gs_box = gs;
    for s in &mut gs_box.spec.series {
        s.gdo = GraphicalDataObject::BoxAndWhisker {
            whiskers: curvebook_doc::WhiskerMethod::MinToMax,
            fill_color: Rgba8::rgb(86, 180, 233),
            stroke_color: Rgba8::BLACK,
            show_outliers: false,
            show_all_points: false,
        };
    }
    let scene_box = compile_graph(&gs_box, &doc).expect("compile box cld");
    assert!(scene_box.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "ab")));
}

#[test]
fn cld_handles_missing_failed_incompatible_and_stacked_gracefully() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CompactLetterDisplaySpec, ErrorCode, OneWayAnovaSpec, PairwiseComparisonRecord, PairwiseDisplayMode, ResultSheet,
        ResultStatus,
    };

    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 1).expect("grouped");
    g.row_titles = vec![String::from("Day 1")];
    g.data_sets[0].title = String::from("Drug A");
    g.data_sets[0].cells = vec![vec![Cell::number(10.0)]].into();
    g.data_sets[1].title = String::from("Drug B");
    g.data_sets[1].cells = vec![vec![Cell::number(20.0)]].into();
    let ds = DataSheet::new(SheetId::new("grp_cld"), "Grouped", TableArchetype::Grouped(g)).expect("ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_grp"), &ds).expect("gs");
    gs.spec.grouped_arrangement = GroupedArrangement::Stacked;
    gs.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
    gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res_missing")));

    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds).expect("add ds");
    doc.add_graph_sheet(gs.clone()).expect("add gs");

    let s_missing = compile_graph(&gs, &doc).expect("missing result");
    assert!(s_missing.warnings.iter().any(|w| w.code == "missing_cld_result"));

    let spec_fail = AnalysisSpec::new(SheetId::new("res_fail"), SheetId::new("grp_cld"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default()))
        .expect("spec_fail");
    let mut res_fail = ResultSheet::new(spec_fail).expect("res_fail");
    res_fail.status = ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("boom") };
    doc.add_result_sheet(res_fail).expect("add failed");
    gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res_fail")));
    let s_failed = compile_graph(&gs, &doc).expect("failed result");
    assert!(s_failed.warnings.iter().any(|w| w.code == "failed_cld_result"));

    // 3 groups missing pair (0,2) -> incomplete matrix (e.g. Dunnett) -> incompatible_cld_result warning.
    let spec_inc =
        AnalysisSpec::new(SheetId::new("res_inc"), SheetId::new("grp_cld"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec_inc");
    let mut res_inc = ResultSheet::new(spec_inc).expect("res_inc");
    res_inc.status = ResultStatus::UpToDate;
    res_inc.pairwise_comparisons = vec![
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: String::from("A"),
            label_b: String::from("B"),
            estimate_diff: Some(-5.0),
            raw_p_or_q: 0.01,
            is_fdr_q: false,
            significant: true,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 2,
            label_a: String::from("A"),
            label_b: String::from("C"),
            estimate_diff: Some(-8.0),
            raw_p_or_q: 0.01,
            is_fdr_q: false,
            significant: true,
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
    ];
    doc.add_result_sheet(res_inc).expect("add incomplete");
    gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res_inc")));
    let s_inc = compile_graph(&gs, &doc).expect("incomplete result");
    assert!(s_inc.warnings.iter().any(|w| w.code == "incompatible_cld_result"));

    // Stacked coinciding X -> stacked_cld_guarded warning.
    let spec_stk =
        AnalysisSpec::new(SheetId::new("res_stk"), SheetId::new("grp_cld"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec_stk");
    let mut res_stk = ResultSheet::new(spec_stk).expect("res_stk");
    res_stk.status = ResultStatus::UpToDate;
    res_stk.pairwise_comparisons = vec![PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("Drug A:Day 1"),
        label_b: String::from("Drug B:Day 1"),
        estimate_diff: Some(-10.0),
        raw_p_or_q: 0.01,
        is_fdr_q: false,
        significant: true,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    }];
    doc.add_result_sheet(res_stk).expect("add stacked");
    gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(SheetId::new("res_stk")));
    let s_stk = compile_graph(&gs, &doc).expect("stacked cld");
    assert!(s_stk.warnings.iter().any(|w| w.code == "stacked_cld_guarded"));
}

#[test]
fn column_nested_and_contingency_legends_fall_back_to_data_set_titles() {
    use curvebook_doc::{ContingencyTable, NestedTable};

    // 1. Column graph: actual column titles appear in both build_legend_items and compiled scene,
    // while explicit legend_label overrides and out-of-bounds indices fall back to "Group N".
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2).expect("column table");
    col.data_sets[0].title = String::from("Vehicle");
    col.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(12.0)]].into();
    col.data_sets[1].title = String::from("Drug X");
    col.data_sets[1].cells = vec![vec![Cell::number(18.0)], vec![Cell::number(20.0)]].into();
    col.data_sets[2].title = String::from("Drug Y");
    col.data_sets[2].cells = vec![vec![Cell::number(25.0)], vec![Cell::number(27.0)]].into();
    let col_ds = DataSheet::new(SheetId::new("col_leg"), "Column", TableArchetype::Column(col)).expect("col ds");
    let mut col_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_col_leg"), &col_ds).expect("col gs");
    col_gs.spec.legend.visible = true;
    col_gs.spec.series[0].legend_label = None;
    col_gs.spec.series[1].legend_label = None;
    col_gs.spec.series[2].legend_label = Some(String::from("Custom Override"));

    let col_items = super::build_legend_items(&col_gs, &col_ds, None);
    let col_labels: Vec<&str> = col_items.iter().map(|it| it.label.as_str()).collect();
    assert_eq!(col_labels, vec!["Vehicle", "Drug X", "Custom Override"]);

    // Out-of-bounds data_set_index falls back to "Group N".
    let mut oob_gs = col_gs.clone();
    oob_gs.spec.series[1].data_set_index = 99;
    let oob_items = super::build_legend_items(&oob_gs, &col_ds, None);
    assert_eq!(oob_items[1].label, "Group 2");

    // End-to-end compile_graph check: rendered scene contains column titles, not "Group 1"/"Group 2".
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(col_ds).expect("add col ds");
    doc.add_graph_sheet(col_gs.clone()).expect("add col gs");
    let scene = compile_graph(&col_gs, &doc).expect("compile col graph");
    let texts: Vec<String> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(texts.iter().any(|t| t == "Vehicle"), "expected Vehicle in legend texts: {texts:?}");
    assert!(texts.iter().any(|t| t == "Drug X"), "expected Drug X in legend texts: {texts:?}");
    assert!(texts.iter().any(|t| t == "Custom Override"), "expected Custom Override in legend texts: {texts:?}");
    assert!(!texts.iter().any(|t| t == "Group 1" || t == "Group 2"), "unexpected Group N fallback in scene texts: {texts:?}");

    // 2. Nested graph: falls back to NestedGroupColumn::title.
    let mut nested = NestedTable::new(2, 2, 2).expect("nested table");
    nested.groups[0].title = String::from("Wildtype");
    nested.groups[1].title = String::from("Knockout");
    let nested_ds = DataSheet::new(SheetId::new("nst_leg"), "Nested", TableArchetype::Nested(nested)).expect("nested ds");
    let mut nested_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_nst_leg"), &nested_ds).expect("nested gs");
    for s in &mut nested_gs.spec.series {
        s.legend_label = None;
    }
    let nested_labels: Vec<String> = super::build_legend_items(&nested_gs, &nested_ds, None).into_iter().map(|it| it.label).collect();
    assert_eq!(nested_labels, vec!["Wildtype", "Knockout"]);

    // 3. Contingency graph: falls back to ContingencyTable data_sets title.
    let mut cont = ContingencyTable::new(2, 2).expect("contingency table");
    cont.data_sets[0].title = String::from("Responder");
    cont.data_sets[1].title = String::from("Non-responder");
    let cont_ds = DataSheet::new(SheetId::new("ctg_leg"), "Contingency", TableArchetype::Contingency(cont)).expect("cont ds");
    let mut cont_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_ctg_leg"), &cont_ds).expect("cont gs");
    for s in &mut cont_gs.spec.series {
        s.legend_label = None;
    }
    let cont_labels: Vec<String> = super::build_legend_items(&cont_gs, &cont_ds, None).into_iter().map(|it| it.label).collect();
    assert_eq!(cont_labels, vec!["Responder", "Non-responder"]);
}

#[test]
fn column_grouped_and_floating_bars_honor_bar_width_override_vertical_and_horizontal() {
    use curvebook_doc::CartesianOrientation;

    use crate::PathCmd;

    let bar_spans = |scene: &crate::ChartScene, fill_color: Rgba8, is_horizontal: bool| -> Vec<(f64, f64)> {
        scene
            .primitives
            .iter()
            .filter_map(|prim| match prim {
                ScenePrimitive::Path { path, fill: Some(f), clip: Some(_), .. } if f.color == fill_color => {
                    let coords: Vec<f64> = path
                        .commands
                        .iter()
                        .filter_map(|cmd| match *cmd {
                            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => Some(if is_horizontal { p.y } else { p.x }),
                            _ => None,
                        })
                        .collect();
                    if coords.len() < 4 {
                        return None;
                    }
                    let lo = coords.iter().copied().fold(f64::INFINITY, f64::min);
                    let hi = coords.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                    Some((0.5 * (lo + hi), hi - lo))
                }
                _ => None,
            })
            .collect()
    };

    let c0 = Rgba8::rgb(40, 120, 200);
    let c1 = Rgba8::rgb(210, 90, 40);
    let border = Rgba8::rgb(15, 25, 45);

    // 1. Column BarWithReplicates (vertical & horizontal) with replicate beeswarm dots.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).expect("column table");
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(10.0)], vec![Cell::number(10.5)], vec![Cell::number(11.0)]].into();
    col.data_sets[1].title = String::from("Drug");
    col.data_sets[1].cells = vec![vec![Cell::number(20.0)], vec![Cell::number(21.0)], vec![Cell::number(19.0)], vec![Cell::number(22.0)]].into();
    let col_ds = DataSheet::new(SheetId::new("col_bw"), "Column BW", TableArchetype::Column(col)).expect("col ds");
    let mut col_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_col_bw"), &col_ds).expect("col gs");
    for (idx, fill_color) in [(0, c0), (1, c1)] {
        col_gs.spec.series[idx].gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color,
            border_color: border,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        };
    }
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(col_ds).expect("add col ds");
    doc.add_graph_sheet(col_gs.clone()).expect("add col gs");

    for (orientation, is_horiz, override_w) in [(CartesianOrientation::Vertical, false, 22.0), (CartesianOrientation::Horizontal, true, 16.0)] {
        let mut auto_gs = col_gs.clone();
        auto_gs.spec.orientation = orientation;
        let auto_scene = compile_graph(&auto_gs, &doc).expect("compile auto col");
        let (auto_c0, auto_w0) = bar_spans(&auto_scene, c0, is_horiz)[0];
        let (_, auto_w1) = bar_spans(&auto_scene, c1, is_horiz)[0];
        assert!(auto_w0 > 4.0 && auto_w1 > 4.0 && (auto_w0 - override_w).abs() > 1.0);

        let mut ov_gs = auto_gs.clone();
        ov_gs.spec.series[0].bar_width_override_pt = Some(override_w);
        let ov_scene = compile_graph(&ov_gs, &doc).expect("compile override col");
        let (ov_c0, ov_w0) = bar_spans(&ov_scene, c0, is_horiz)[0];
        let (_, ov_w1) = bar_spans(&ov_scene, c1, is_horiz)[0];
        assert!((ov_w0 - override_w).abs() < 1e-6, "expected override {override_w}, got {ov_w0} ({orientation:?})");
        assert!((ov_c0 - auto_c0).abs() < 1e-6, "bar must stay centered on slot center ({orientation:?})");
        assert!((ov_w1 - auto_w1).abs() < 1e-6, "unmodified series must fall back to auto width ({orientation:?})");
        for pt in ov_scene.plotted_points.iter().filter(|p| p.source_cell.col == 0) {
            let coord = if is_horiz { pt.center_pt.y } else { pt.center_pt.x };
            assert!(
                (coord - ov_c0).abs() <= override_w * 0.40 + 1e-6,
                "replicate dot offset {} exceeded effective bar width half-bound ({orientation:?})",
                (coord - ov_c0).abs()
            );
        }
    }

    // 2. Grouped Interleaved bars (vertical & horizontal).
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 2).expect("grouped");
    grp.row_titles = vec![String::from("R1"), String::from("R2")];
    grp.data_sets[0].title = String::from("A");
    grp.data_sets[0].cells = vec![vec![Cell::number(12.0)], vec![Cell::number(18.0)]].into();
    grp.data_sets[1].title = String::from("B");
    grp.data_sets[1].cells = vec![vec![Cell::number(15.0)], vec![Cell::number(22.0)]].into();
    let grp_ds = DataSheet::new(SheetId::new("grp_bw"), "Grouped BW", TableArchetype::Grouped(grp)).expect("grp ds");
    let mut grp_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g_grp_bw"), &grp_ds).expect("grp gs");
    grp_gs.spec.grouped_arrangement = GroupedArrangement::Interleaved;
    for (idx, fill_color) in [(0, c0), (1, c1)] {
        grp_gs.spec.series[idx].gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color,
            border_color: border,
            border_width_pt: 1.0,
            replicate_overlay: None,
        };
    }
    doc.add_data_sheet(grp_ds).expect("add grp ds");
    doc.add_graph_sheet(grp_gs.clone()).expect("add grp gs");

    for (orientation, is_horiz) in [(CartesianOrientation::Vertical, false), (CartesianOrientation::Horizontal, true)] {
        let mut auto_gs = grp_gs.clone();
        auto_gs.spec.orientation = orientation;
        let auto_scene = compile_graph(&auto_gs, &doc).expect("compile auto grp");
        let auto_s1 = bar_spans(&auto_scene, c1, is_horiz);
        assert_eq!(auto_s1.len(), 2);

        let mut ov_gs = auto_gs;
        ov_gs.spec.series[0].bar_width_override_pt = Some(12.0);
        let ov_scene = compile_graph(&ov_gs, &doc).expect("compile override grp");
        let ov_s0 = bar_spans(&ov_scene, c0, is_horiz);
        let ov_s1 = bar_spans(&ov_scene, c1, is_horiz);
        assert_eq!(ov_s0.len(), 2);
        assert!(ov_s0.iter().all(|&(_, w)| (w - 12.0).abs() < 1e-6), "grouped bars must obey 12.0 pt ({orientation:?})");
        for ((_, a), (_, b)) in auto_s1.iter().zip(ov_s1.iter()) {
            assert!((a - b).abs() < 1e-6, "grouped auto fallback mismatch ({orientation:?})");
        }
    }

    // 3. FloatingBar (vertical & horizontal).
    let mut flt_gs = col_gs;
    for (idx, fill_color) in [(0, c0), (1, c1)] {
        flt_gs.spec.series[idx].gdo =
            GraphicalDataObject::FloatingBar { summary: Some(SummaryMeasure::Mean), fill_color, border_color: border, border_width_pt: 1.0 };
    }
    for (orientation, is_horiz) in [(CartesianOrientation::Vertical, false), (CartesianOrientation::Horizontal, true)] {
        let mut auto_gs = flt_gs.clone();
        auto_gs.spec.orientation = orientation;
        let auto_scene = compile_graph(&auto_gs, &doc).expect("compile auto floating");
        let (_, auto_w1) = bar_spans(&auto_scene, c1, is_horiz)[0];

        let mut ov_gs = auto_gs;
        ov_gs.spec.series[0].bar_width_override_pt = Some(18.0);
        let ov_scene = compile_graph(&ov_gs, &doc).expect("compile override floating");
        let (_, ov_w0) = bar_spans(&ov_scene, c0, is_horiz)[0];
        let (_, ov_w1) = bar_spans(&ov_scene, c1, is_horiz)[0];
        assert!((ov_w0 - 18.0).abs() < 1e-6, "floating bar override must be 18.0 pt ({orientation:?})");
        assert!((ov_w1 - auto_w1).abs() < 1e-6, "floating bar auto fallback mismatch ({orientation:?})");
    }
}

mod brackets_cld_tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BracketLabelMode, BracketStyle, Cell, ColumnDesignHint, ColumnTable, DataSheet, FigureStyle, GraphSheet,
        OneWayAnovaSpec, PairwiseBracketSpec, PairwiseComparisonRecord, ProjectDocument, ResultSheet, ResultStatus, SheetId, SizePt, TableArchetype,
    };
    use curvebook_text::{ExportTypography, measure_text_pt_with_typography};

    use crate::compile_graph;
    use crate::scene::{PathCmd, ScenePrimitive};

    #[test]
    fn six_bracket_unified_v1_vertical_legs_never_intersect_lower_labels() {
        let mut doc = ProjectDocument::new("Cytokine Dose Screen").expect("doc");
        let mut tbl = ColumnTable::new(ColumnDesignHint::default(), 4, 4).expect("column table");
        let names = ["Vehicle", "Low (1 uM)", "Mid (10 uM)", "High (50 uM)"];
        let vals = [[100.0, 102.0, 98.0, 101.0], [88.0, 91.0, 86.0, 89.0], [62.0, 65.0, 60.0, 64.0], [35.0, 38.0, 34.0, 37.0]];
        for c in 0..4 {
            tbl.data_sets[c].title = names[c].to_owned();
            for r in 0..4 {
                tbl.data_sets[c].cells[r][0] = Cell::number(vals[c][r]);
            }
        }
        let ds_id = SheetId::new("d-cytokine");
        doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Cytokine Dose Screen", TableArchetype::Column(tbl)).expect("ds")).expect("add ds");

        let rs_id = SheetId::new("res-anova");
        let spec = AnalysisSpec::new(rs_id.clone(), ds_id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec");
        let mut rs = ResultSheet::new(spec).expect("rs");
        rs.status = ResultStatus::UpToDate;
        let pairs = [(0, 1), (1, 2), (2, 3), (0, 2), (1, 3), (0, 3)];
        for &(a, b) in &pairs {
            rs.pairwise_comparisons.push(PairwiseComparisonRecord {
                group_a: a,
                group_b: b,
                label_a: names[a].to_owned(),
                label_b: names[b].to_owned(),
                raw_p_or_q: 1e-6,
                significant: true,
                is_fdr_q: false,
                estimate_diff: Some(20.0),
                ci_lower: None,
                ci_upper: None,
                ci_coverage: None,
                standard_error: None,
            });
        }
        doc.add_result_sheet(rs).expect("add rs");

        let ds = doc.data_sheet(&ds_id).expect("ds");
        let mut graph = GraphSheet::new_uninitialized_for_data("g-cytokine", ds).expect("graph");
        graph.spec.title = String::from("Cytokine Dose Screen");
        graph.spec.figure_style = FigureStyle::unified_v1();
        graph.spec.canvas_size_pt = SizePt::new(255.0, 180.0);
        for &(a, b) in &pairs {
            graph.spec.comparisons.push(PairwiseBracketSpec {
                result_sheet_id: rs_id.clone(),
                group_a: a,
                group_b: b,
                style: BracketStyle::Square,
                label_mode: BracketLabelMode::NumericPOrQ,
                hide_if_non_significant: true,
                stroke_width_pt: 0.0,
                font_size_pt: 0.0,
                bracket_step_pt: Some(14.0),
                cells: None,
            });
        }

        let scene = compile_graph(&graph, &doc).expect("compile");
        let typography = ExportTypography::default();

        // Extract square bracket 4-point paths: (x_lo, x_hi, bar_y, leg_bot_y)
        let mut brackets: Vec<(f64, f64, f64, f64)> = Vec::new();
        let mut p_labels: Vec<(f64, f64, f64, f64)> = Vec::new(); // (x_lo, x_hi, y_top, y_bot)
        for prim in &scene.primitives {
            match prim {
                ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } if path.commands.len() == 4 => {
                    if let (PathCmd::MoveTo(p0), PathCmd::LineTo(p1), PathCmd::LineTo(p2), PathCmd::LineTo(p3)) =
                        (&path.commands[0], &path.commands[1], &path.commands[2], &path.commands[3])
                        && (p0.x - p1.x).abs() < 1e-6
                        && (p2.x - p3.x).abs() < 1e-6
                        && (p1.y - p2.y).abs() < 1e-6
                        && p0.y >= p1.y
                        && p3.y >= p2.y
                    {
                        brackets.push((p1.x.min(p2.x), p1.x.max(p2.x), p1.y, p0.y.max(p3.y)));
                    }
                }
                ScenePrimitive::Text(t) if t.rich.plain_text().starts_with("P ") => {
                    assert!(t.font_size_pt >= 5.0, "bracket label font size {:.2} pt must stay >= 5.0 pt preflight floor", t.font_size_pt);
                    let m = measure_text_pt_with_typography(&t.rich, t.font_size_pt, &typography, None);
                    let x_lo = t.anchor_pt.x - 0.5 * m.width_pt;
                    let x_hi = t.anchor_pt.x + 0.5 * m.width_pt;
                    let y_top = t.anchor_pt.y - m.ascent_pt;
                    let y_bot = t.anchor_pt.y + m.descent_pt;
                    p_labels.push((x_lo, x_hi, y_top, y_bot));
                }
                _ => {}
            }
        }

        assert_eq!(brackets.len(), 6, "expected 6 square brackets, got {brackets:?}");
        assert_eq!(p_labels.len(), 6, "expected 6 P-value labels, got {p_labels:?}");

        for (bi, &(bx_lo, bx_hi, bar_y, leg_bot_y)) in brackets.iter().enumerate() {
            for (li, &(lx_lo, lx_hi, ly_top, ly_bot)) in p_labels.iter().enumerate() {
                if bi == li {
                    continue;
                }
                for leg_x in [bx_lo, bx_hi] {
                    let x_in_label = leg_x >= lx_lo && leg_x <= lx_hi;
                    let y_overlaps = bar_y < ly_bot && leg_bot_y > ly_top;
                    assert!(
                        !(x_in_label && y_overlaps),
                        "bracket {bi} vertical leg at x={leg_x:.2} y=[{bar_y:.2}, {leg_bot_y:.2}] intersects label {li} x=[{lx_lo:.2}, {lx_hi:.2}] y=[{ly_top:.2}, {ly_bot:.2}]"
                    );
                }
                let bar_x_overlaps_label = bx_lo <= lx_hi && bx_hi >= lx_lo;
                let bar_y_in_label = bar_y >= ly_top && bar_y <= ly_bot;
                assert!(
                    !(bar_x_overlaps_label && bar_y_in_label),
                    "bracket {bi} horizontal bar x=[{bx_lo:.2}, {bx_hi:.2}] y={bar_y:.2} intersects label {li} x=[{lx_lo:.2}, {lx_hi:.2}] y=[{ly_top:.2}, {ly_bot:.2}]"
                );
            }
        }

        for i in 0..p_labels.len() {
            for j in (i + 1)..p_labels.len() {
                let (ax0, ax1, ay0, ay1) = p_labels[i];
                let (bx0, bx1, by0, by1) = p_labels[j];
                let x_ov = ax0 < bx1 && bx0 < ax1;
                let y_ov = ay0 < by1 && by0 < ay1;
                assert!(
                    !(x_ov && y_ov),
                    "label {i} x=[{ax0:.2}, {ax1:.2}] y=[{ay0:.2}, {ay1:.2}] overlaps label {j} x=[{bx0:.2}, {bx1:.2}] y=[{by0:.2}, {by1:.2}]"
                );
            }
        }
    }
}

#[test]
fn cb_1735_cb_1739_cb_1741_cb_1744_cb_1745_brackets_stale_spacing_whiskers_and_nested_caption() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, BracketLabelMode, Cell, ColumnDesignHint, ColumnTable, DataSheet, ErrorBarMetric, ErrorBarSpec, GraphKind,
        GraphSheet, GroupedArrangement, GroupedTable, NestedTable, PairwiseBracketSpec, PairwiseComparisonRecord, ProjectDocument, ResultSheet,
        ResultStatus, SheetId, SubcolumnMode, TableArchetype, TickLabelFormat, WhiskerMethod,
    };

    // 1. CB-1744: Tukey whiskers never end inside [q1, q3].
    let sorted = [0.0, 0.0, 0.0, 0.0, 0.0, 100.0];
    let (w_lo, w_hi, outliers) = super::items::compute_box_whiskers(&sorted, 0.0, 25.0, WhiskerMethod::Tukey1_5Iqr);
    assert!(w_lo <= 0.0, "lower whisker must be <= q1 (got {w_lo})");
    assert!(w_hi >= 25.0, "CB-1744: upper whisker must be >= q3=25 (got {w_hi})");
    assert_eq!(outliers, vec![5]);

    // 2. CB-1745: Nested box plot caption must not report error bars.
    let mut nested = NestedTable::new(2, 4, 3).expect("nested");
    for g in &mut nested.groups {
        for (r, row) in g.cells.iter_mut().enumerate() {
            for (u, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(10.0 + (r + u) as f64);
            }
        }
    }
    let ds_nest = DataSheet::new(SheetId::new("nes-1"), "Nest", TableArchetype::Nested(nested.clone())).expect("ds_nest");
    let mut gs_nest = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nest"), &ds_nest).expect("gs_nest");
    gs_nest.spec.kind = GraphKind::Column;
    for s in &mut gs_nest.spec.series {
        s.gdo = curvebook_doc::GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::Tukey1_5Iqr,
            fill_color: curvebook_palette::Rgba8::rgb(100, 140, 200),
            stroke_color: curvebook_palette::Rgba8::BLACK,
            show_outliers: true,
            show_all_points: false,
        };
        s.y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
    }
    let caption = super::nested::nested_graph_unit_summary(&gs_nest, &nested).expect("caption");
    assert!(!caption.contains("error bars"), "CB-1745: nested box plot caption must omit error bars: {caption}");

    // 3. CB-1735 + CB-1739: Duplicate column titles ("Ctrl", "Drug", "Drug") place all 3 brackets on distinct pairs, and FrozenStale warns.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 3).expect("col");
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Drug");
    col.data_sets[2].title = String::from("Drug");
    for (c, base) in [10.0, 12.0, 25.0].into_iter().enumerate() {
        for r in 0..3 {
            col.data_sets[c].cells[r][0] = Cell::number(base + r as f64);
        }
    }
    let ds_dup = DataSheet::new(SheetId::new("col-dup"), "Dup", TableArchetype::Column(col)).expect("ds_dup");
    let analysis =
        AnalysisSpec::new(SheetId::new("res-dup"), ds_dup.id.clone(), AnalysisKind::OneWayAnova(curvebook_doc::OneWayAnovaSpec::default()))
            .expect("analysis");
    let mut res = ResultSheet::new(analysis).expect("res");
    res.status = ResultStatus::FrozenStale;
    res.pairwise_comparisons = vec![
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 1,
            label_a: String::from("Ctrl"),
            label_b: String::from("Drug"),
            raw_p_or_q: 0.9882,
            is_fdr_q: false,
            significant: false,
            estimate_diff: Some(2.0),
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
        PairwiseComparisonRecord {
            group_a: 0,
            group_b: 2,
            label_a: String::from("Ctrl"),
            label_b: String::from("Drug"),
            raw_p_or_q: 0.00001,
            is_fdr_q: false,
            significant: true,
            estimate_diff: Some(15.0),
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
        PairwiseComparisonRecord {
            group_a: 1,
            group_b: 2,
            label_a: String::from("Drug"),
            label_b: String::from("Drug"),
            raw_p_or_q: 0.0002,
            is_fdr_q: false,
            significant: true,
            estimate_diff: Some(13.0),
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        },
    ];
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds_dup.clone()).expect("add ds");
    doc.add_result_sheet(res.clone()).expect("add res");
    let mut gs_dup = GraphSheet::new_uninitialized_for_data(SheetId::new("g-dup"), &ds_dup).expect("gs_dup");
    gs_dup.spec.kind = GraphKind::Column;
    for &(a, b) in &[(0, 1), (0, 2), (1, 2)] {
        gs_dup.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: res.id.clone(),
            group_a: a,
            group_b: b,
            style: curvebook_doc::BracketStyle::default(),
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.9,
            font_size_pt: 8.0,
            bracket_step_pt: None,
            cells: None,
        });
    }
    let sc_dup = crate::compile_graph(&gs_dup, &doc).expect("compile dup");
    let p_texts: Vec<String> = sc_dup
        .primitives
        .iter()
        .filter_map(|p| match p {
            crate::scene::ScenePrimitive::Text(t) if t.rich.plain_text().starts_with('P') => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert_eq!(p_texts.len(), 3, "CB-1735: all 3 comparisons between Ctrl/Drug/Drug must render: {p_texts:?}");
    assert!(
        sc_dup.warnings.iter().any(|w| w.code == "stale_comparison_result"),
        "CB-1739: FrozenStale comparison result must emit stale_comparison_result warning: {:?}",
        sc_dup.warnings
    );

    // 4. CB-1741: Grouped interleaved bars at uneven numeric positions [1, 10, 100] must not overlap.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 3).expect("grp");
    grp.row_numeric_spacing = Some(vec![Some(1.0), Some(10.0), Some(100.0)]);
    for r in 0..3 {
        grp.data_sets[0].cells[r][0] = Cell::number(5.0);
        grp.data_sets[1].cells[r][0] = Cell::number(8.0);
    }
    let ds_grp = DataSheet::new(SheetId::new("grp-num"), "GrpNum", TableArchetype::Grouped(grp.clone())).expect("ds_grp");
    let mut gs_grp = GraphSheet::new_uninitialized_for_data(SheetId::new("g-grp"), &ds_grp).expect("gs_grp");
    gs_grp.spec.kind = GraphKind::Grouped;
    gs_grp.spec.grouped_arrangement = GroupedArrangement::Interleaved;
    gs_grp.spec.x_axis.tick_format = TickLabelFormat::Decimal;
    let mut ticks = Vec::new();
    let mut warns = Vec::new();
    let items = super::extract_grouped_items(&gs_grp, &ds_grp.id, &grp, &mut ticks, &mut warns);
    assert_eq!(items.len(), 6);
    for (i, a) in items.iter().enumerate() {
        for b in items.iter().skip(i + 1) {
            let a_lo = a.x_pos - 0.5 * a.slot_width_data;
            let a_hi = a.x_pos + 0.5 * a.slot_width_data;
            let b_lo = b.x_pos - 0.5 * b.slot_width_data;
            let b_hi = b.x_pos + 0.5 * b.slot_width_data;
            assert!(a_hi <= b_lo + 1e-9 || b_hi <= a_lo + 1e-9, "CB-1741: bars overlap: [{a_lo}, {a_hi}] vs [{b_lo}, {b_hi}]");
        }
    }
}

fn two_series_three_row_graph(arrangement: GroupedArrangement, values: [[f64; 3]; 2]) -> (DataSheet, GraphSheet) {
    let mut g = GroupedTable::new(SubcolumnMode::RawReplicates(1), 2, 3).expect("grouped");
    for (c, (title, col)) in ["Alpha", "Beta"].into_iter().zip(values).enumerate() {
        g.data_sets[c].title = String::from(title);
        g.data_sets[c].cells = col.map(|v| vec![Cell::number(v)]).to_vec().into();
    }
    let ds = DataSheet::new(SheetId::new("grp-series"), "Series", TableArchetype::Grouped(g)).expect("sheet");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-series"), &ds).expect("graph");
    gs.spec.grouped_arrangement = arrangement;
    (ds, gs)
}

#[test]
fn grouped_scene_has_one_semantic_group_per_series() {
    // CB-2023: groups used to be numbered by cell (`series-6-beta-row-3`).
    let series_groups = |arrangement, values| -> Vec<String> {
        let (ds, gs) = two_series_three_row_graph(arrangement, values);
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add data");
        doc.add_graph_sheet(gs.clone()).expect("add graph");
        let scene = compile_graph(&gs, &doc).expect("compile");
        let ids = scene.primitives.iter().filter_map(|p| match p {
            ScenePrimitive::PushGroup { id } if id.starts_with("series-") => Some(id.clone()),
            _ => None,
        });
        ids.collect()
    };
    let rising = [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]];
    for arrangement in [GroupedArrangement::Interleaved, GroupedArrangement::Separated, GroupedArrangement::Stacked] {
        assert_eq!(series_groups(arrangement, rising), ["series-1-alpha", "series-2-beta"], "{arrangement:?}");
    }
    // Overlapping bars keep larger bars behind smaller ones, so a series may need several groups.
    let crossing = series_groups(GroupedArrangement::Superimposed, [[1.0, 9.0, 1.0], [5.0, 5.0, 5.0]]);
    assert!(crossing.len() > 2 && crossing.iter().all(|id| id == "series-1-alpha" || id == "series-2-beta"), "{crossing:?}");
}

#[test]
fn categorical_legend_shows_no_line_for_marker_and_line_series() {
    use curvebook_palette::{LineDashStyle, MarkerStyle, PaletteId};

    // CB-2022: category plots draw markers only, so the key must not show a (dashed) line.
    let line = curvebook_doc::ConnectingLineStyle {
        kind: curvebook_doc::LineConnectionKind::PointToPoint,
        dash_style: LineDashStyle::Dashed,
        stroke_width_pt: 1.0,
        color: Rgba8::BLACK,
    };
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).expect("column table");
    col.data_sets[0].title = String::from("A");
    col.data_sets[1].title = String::from("B");
    let col_ds = DataSheet::new(SheetId::new("col-dash"), "Column", TableArchetype::Column(col)).expect("col ds");
    let col_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-dash"), &col_ds).expect("col gs");
    let grouped = two_series_three_row_graph(GroupedArrangement::Interleaved, [[1.0; 3], [2.0; 3]]);
    for (ds, mut gs) in [(col_ds, col_gs), grouped] {
        gs.spec.set_palette(PaletteId::MonochromePrint);
        for (idx, s) in gs.spec.series.iter_mut().enumerate() {
            s.gdo = GraphicalDataObject::ScatterAndLine {
                marker: (idx == 0).then(MarkerStyle::default),
                line: Some(line),
                replicate_lines: curvebook_doc::ReplicateLineMode::default(),
                area_fill: None,
            };
        }
        let entries = super::build_legend_items(&gs, &ds, None);
        assert_eq!(entries.len(), 2);
        assert!(entries.iter().all(|e| e.dash_style.is_none()), "{entries:?}");
    }
}

#[test]
fn two_table_column_graph_legend_uses_each_series_own_source_table_titles() {
    let mut c1 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).expect("c1");
    c1.data_sets[0].title = String::from("Alfa");
    c1.data_sets[1].title = String::from("Bravo");
    let ds1 = DataSheet::new("t1", "Table 1", TableArchetype::Column(c1)).expect("ds1");

    let mut c2 = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).expect("c2");
    c2.data_sets[0].title = String::from("E1");
    c2.data_sets[1].title = String::from("E2");
    let ds2 = DataSheet::new("t2", "Table 2", TableArchetype::Column(c2)).expect("ds2");

    let mut doc = ProjectDocument::new("Two Tables").expect("doc");
    doc.add_data_sheet(ds1.clone()).expect("add ds1");
    doc.add_data_sheet(ds2).expect("add ds2");

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-two"), &ds1).expect("gs");
    for idx in [0, 1] {
        let mut s = gs.spec.series[0].clone();
        s.source_sheet_id = SheetId::new("t2");
        s.data_set_index = idx;
        gs.spec.series.push(s);
    }

    let labels: Vec<String> = super::build_legend_items(&gs, &ds1, Some(&doc)).into_iter().map(|e| e.label).collect();
    assert_eq!(labels, vec!["Alfa", "Bravo", "E1", "E2"]);
}

#[test]
fn column_and_grouped_presummarized_guard_n1_inconsistent_bounds_and_overflow() {
    use curvebook_doc::{ErrorBarMetric, ErrorBarSpec};

    // 1. Pre-summarized Column table with N=1 must omit SD/SEM error bars and emit warning.
    for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN] {
        let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, mode, 1, 1).expect("col");
        col.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(2.0), Cell::number(1.0)];
        let ds = DataSheet::new(SheetId::new("c-n1"), "N1", TableArchetype::Column(col)).expect("ds");
        for metric in [ErrorBarMetric::Sd, ErrorBarMetric::Sem] {
            let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-n1"), &ds).expect("gs");
            gs.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric, ..ErrorBarSpec::default() });
            let mut doc = ProjectDocument::default();
            doc.add_data_sheet(ds.clone()).expect("add");
            doc.add_graph_sheet(gs.clone()).expect("add");
            let sc = compile_graph(&gs, &doc).expect("compile");
            assert!(sc.warnings.iter().any(|w| w.code == "insufficient_sample_size_for_error_bar"), "{mode:?}/{metric:?}: {:?}", sc.warnings);
        }
    }

    // 2. Pre-summarized Column tables whose mean + SD overflows f64 keep the bar/point and warn.
    let mut ovf_pooled = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSdN, 1, 2).expect("col");
    ovf_pooled.data_sets[0].cells[0] = vec![Cell::number(0.0), Cell::number(0.0), Cell::number(1.0)];
    ovf_pooled.data_sets[0].cells[1] = vec![Cell::number(1.5e308), Cell::number(0.0), Cell::number(2.0)];
    let mut ovf_direct = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, SubcolumnMode::MeanSd, 1, 1).expect("col");
    ovf_direct.data_sets[0].cells[0] = vec![Cell::number(1.5e308), Cell::number(0.5e308)];
    for (id, tbl) in [("c-ovf-pool", ovf_pooled), ("c-ovf-dir", ovf_direct)] {
        let ds_ovf = DataSheet::new(SheetId::new(id), "Ovf", TableArchetype::Column(tbl)).expect("ds");
        let mut gs_ovf = GraphSheet::new_uninitialized_for_data(SheetId::new(format!("g-{id}")), &ds_ovf).expect("gs");
        gs_ovf.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sd, ..ErrorBarSpec::default() });
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds_ovf).expect("add");
        doc.add_graph_sheet(gs_ovf.clone()).expect("add");
        let sc_ovf = compile_graph(&gs_ovf, &doc).expect("compile");
        assert!(sc_ovf.warnings.iter().any(|w| w.code == "error_bar_overflow"), "{id}: {:?}", sc_ovf.warnings);
        assert!(!sc_ovf.plotted_points.is_empty(), "{id}: overflowing error bar must not silently drop the column datum");
    }

    // 3. Grouped UpperLowerLimits with center outside [lo, hi] warns instead of drawing half-whisker.
    let mut grp = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, 1).expect("grp");
    grp.row_titles = vec![String::from("R1")];
    grp.data_sets[0].cells[0] = vec![Cell::number(5.0), Cell::number(8.0), Cell::number(12.0)];
    let ds_grp = DataSheet::new(SheetId::new("g-inc-d"), "Inc", TableArchetype::Grouped(grp)).expect("ds");
    let mut gs_grp = GraphSheet::new_uninitialized_for_data(SheetId::new("g-inc"), &ds_grp).expect("gs");
    gs_grp.spec.series[0].y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::ExplicitSubcolumns, ..ErrorBarSpec::default() });
    let mut doc_grp = ProjectDocument::default();
    doc_grp.add_data_sheet(ds_grp).expect("add");
    doc_grp.add_graph_sheet(gs_grp.clone()).expect("add");
    let sc_grp = compile_graph(&gs_grp, &doc_grp).expect("compile");
    assert!(sc_grp.warnings.iter().any(|w| w.code == "inconsistent_explicit_error_bounds"), "{:?}", sc_grp.warnings);
}

#[test]
fn unclipped_violin_and_raincloud_warn_on_constant_observations() {
    use curvebook_doc::WhiskerMethod;

    // F50: constant observations [10; 5] must warn and omit fabricated +-10% density band.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5).expect("col");
    col.data_sets[0].cells = vec![vec![Cell::number(10.0)]; 5].into();
    let ds = DataSheet::new(SheetId::new("c-const-kde"), "ConstKde", TableArchetype::Column(col)).expect("ds");

    for gdo in [
        GraphicalDataObject::Violin {
            fill_color: Rgba8::rgb(100, 150, 200),
            stroke_color: Rgba8::BLACK,
            clip_to_observed_range: false,
            show_median_and_quartiles: true,
            half_violin_with_points: false,
        },
        GraphicalDataObject::Raincloud {
            fill_color: Rgba8::rgb(100, 150, 200),
            stroke_color: Rgba8::BLACK,
            clip_to_observed_range: false,
            whiskers: WhiskerMethod::default(),
            point_style: ReplicateOverlayStyle::default(),
            marker: Some(curvebook_palette::MarkerStyle::default()),
        },
    ] {
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-const-kde"), &ds).expect("gs");
        gs.spec.series[0].gdo = gdo;
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add");
        doc.add_graph_sheet(gs.clone()).expect("add");
        let sc = compile_graph(&gs, &doc).expect("compile");
        assert!(sc.warnings.iter().any(|w| w.code == "degenerate_constant_kde"), "expected degenerate_constant_kde warning: {:?}", sc.warnings);
    }
}

#[test]
fn f26_column_and_grouped_default_color_and_legend_follow_palette_slot() {
    use curvebook_doc::ReplicateLineMode;
    use curvebook_palette::PaletteId;

    // 1. Grouped graph: series shifted to data_set_index 1 and 2 retain palette_slot 0 and 3.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 3, 2).expect("grouped");
    for (c, title) in ["Inserted", "Alpha", "Beta"].into_iter().enumerate() {
        grp.data_sets[c].title = title.into();
        for r in 0..2 {
            grp.data_sets[c].cells[r][0] = Cell::number((c + r + 1) as f64);
        }
    }
    let grp_ds = DataSheet::new(SheetId::new("grp-slot"), "GrpSlot", TableArchetype::Grouped(grp)).expect("ds");
    let mut grp_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-grp-slot"), &grp_ds).expect("gs");
    grp_gs.spec.set_palette(PaletteId::OkabeIto);
    grp_gs.spec.series.try_remove(0); // Only cols 1 and 2 remain.
    grp_gs.spec.series[0].palette_slot = Some(0);
    grp_gs.spec.series[1].palette_slot = Some(3);
    // Use ScatterAndLine with marker: None so entry_from_gdo falls back to `palette_color`.
    for s in &mut grp_gs.spec.series {
        s.gdo = GraphicalDataObject::ScatterAndLine { marker: None, line: None, replicate_lines: ReplicateLineMode::default(), area_fill: None };
    }
    let pal = grp_gs.spec.palette;
    assert_eq!(super::resolve_series_style(&grp_gs, 1, 3).default_color, pal.color_at(0));
    assert_eq!(super::resolve_series_style(&grp_gs, 2, 3).default_color, pal.color_at(3));
    let grp_legend = super::build_legend_items(&grp_gs, &grp_ds, None);
    let alpha_entry = grp_legend.iter().find(|e| e.label == "Alpha").expect("Alpha legend");
    let beta_entry = grp_legend.iter().find(|e| e.label == "Beta").expect("Beta legend");
    assert_eq!(alpha_entry.swatch_color, pal.color_at(0), "Grouped legend must use palette_slot 0, not col index 1");
    assert_eq!(beta_entry.swatch_color, pal.color_at(3), "Grouped legend must use palette_slot 3, not col index 2");

    // 2. Column graph: legend uses s.palette_slot rather than raw position idx.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 2).expect("col");
    for (c, title) in ["Inserted", "Ctrl", "Trt"].into_iter().enumerate() {
        col.data_sets[c].title = title.into();
    }
    let col_ds = DataSheet::new(SheetId::new("col-slot"), "ColSlot", TableArchetype::Column(col)).expect("ds");
    let mut col_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-col-slot"), &col_ds).expect("gs");
    col_gs.spec.set_palette(PaletteId::OkabeIto);
    col_gs.spec.series.try_remove(0); // Remaining series at positions idx=0,1 map to data_set_index 1,2.
    col_gs.spec.series[0].palette_slot = Some(4);
    col_gs.spec.series[1].palette_slot = Some(2);
    for s in &mut col_gs.spec.series {
        s.gdo = GraphicalDataObject::ScatterAndLine { marker: None, line: None, replicate_lines: ReplicateLineMode::default(), area_fill: None };
    }
    assert_eq!(super::resolve_series_style(&col_gs, 1, 3).default_color, pal.color_at(4));
    assert_eq!(super::resolve_series_style(&col_gs, 2, 3).default_color, pal.color_at(2));
    let col_legend = super::build_legend_items(&col_gs, &col_ds, None);
    assert_eq!(col_legend.len(), 2);
    assert_eq!(col_legend[0].swatch_color, pal.color_at(4), "Column legend must use palette_slot 4, not idx 0");
    assert_eq!(col_legend[1].swatch_color, pal.color_at(2), "Column legend must use palette_slot 2, not idx 1");
}

#[test]
fn fig_a2_box_and_full_violin_overlay_all_points_deterministically_and_preserve_half_violin() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, ProjectDocument, SheetId, TableArchetype, WhiskerMethod};

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6).expect("col");
    col.data_sets[0].title = String::from("Ties");
    col.data_sets[1].title = String::from("Small");
    for (r, v) in [10.0, 10.0, 10.0, 12.0, 15.0, 15.0].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    col.data_sets[1].cells[0][0] = Cell::number(5.0);
    col.data_sets[1].cells[1][0] = Cell::number(8.0);
    let ds = DataSheet::new(SheetId::new("col-a2"), "Dist", TableArchetype::Column(col)).expect("ds");
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).expect("add ds");

    let compile = |gs: &GraphSheet| {
        let mut scene = crate::scene::ChartScene::new(gs.id.as_str(), &gs.title, gs.spec.canvas_size_pt.width, gs.spec.canvas_size_pt.height, None);
        let _ = super::compile_column_or_grouped_graph_with_typography(gs, &doc, &mut scene, curvebook_text::ExportTypography::bundled_only());
        scene
    };

    // 1. BoxAndWhisker with show_all_points: true overlays all 6 + 2 = 8 points deterministically.
    let mut gs_box = GraphSheet::new_uninitialized_for_data(SheetId::new("g-box"), &ds).expect("gs");
    for s in &mut gs_box.spec.series {
        s.gdo = GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::Tukey1_5Iqr,
            fill_color: Rgba8::rgba(100, 140, 200, 160),
            stroke_color: Rgba8::rgb(20, 20, 20),
            show_outliers: true,
            show_all_points: true,
        };
    }
    let sc_b1 = compile(&gs_box);
    let sc_b2 = compile(&gs_box);
    assert_eq!(sc_b1.plotted_points.len(), 8, "expected all 6 tied + 2 small-group observations");
    assert_eq!(
        sc_b1.plotted_points.iter().map(|p| (p.center_pt.x.to_bits(), p.center_pt.y.to_bits())).collect::<Vec<_>>(),
        sc_b2.plotted_points.iter().map(|p| (p.center_pt.x.to_bits(), p.center_pt.y.to_bits())).collect::<Vec<_>>(),
        "beeswarm point placement must be deterministic"
    );

    // 2. Full symmetric Violin with violin_show_all_points: true overlays all 8 points; false draws 0.
    let mut gs_vio = GraphSheet::new_uninitialized_for_data(SheetId::new("g-vio"), &ds).expect("gs");
    for s in &mut gs_vio.spec.series {
        s.gdo = GraphicalDataObject::Violin {
            fill_color: Rgba8::rgba(100, 180, 140, 160),
            stroke_color: Rgba8::rgb(20, 20, 20),
            clip_to_observed_range: true,
            show_median_and_quartiles: true,
            half_violin_with_points: false,
        };
        s.violin_show_all_points = false;
    }
    assert_eq!(compile(&gs_vio).plotted_points.len(), 0);
    for s in &mut gs_vio.spec.series {
        s.violin_show_all_points = true;
    }
    let sc_v1 = compile(&gs_vio);
    let sc_v2 = compile(&gs_vio);
    assert_eq!(sc_v1.plotted_points.len(), 8, "full symmetric violin must overlay all observations when enabled");
    assert_eq!(
        sc_v1.plotted_points.iter().map(|p| (p.center_pt.x.to_bits(), p.center_pt.y.to_bits())).collect::<Vec<_>>(),
        sc_v2.plotted_points.iter().map(|p| (p.center_pt.x.to_bits(), p.center_pt.y.to_bits())).collect::<Vec<_>>(),
        "full-violin beeswarm must be deterministic"
    );

    // 3. Saved half-violin with violin_show_all_points: false preserves its exact existing layout.
    let mut gs_half = gs_vio.clone();
    for s in &mut gs_half.spec.series {
        s.gdo = GraphicalDataObject::Violin {
            fill_color: Rgba8::rgba(100, 180, 140, 160),
            stroke_color: Rgba8::rgb(20, 20, 20),
            clip_to_observed_range: true,
            show_median_and_quartiles: true,
            half_violin_with_points: true,
        };
        s.violin_show_all_points = false;
    }
    assert_eq!(compile(&gs_half).plotted_points.len(), 8);
}

#[test]
fn column_aligned_dot_plot_separates_non_circular_shapes_without_overlap() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable};
    use curvebook_palette::{MarkerFillMode, MarkerStyle};

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 8).expect("4x8 column table");
    let labels = ["Circle", "Square", "Diamond", "Triangle"];
    let values = [
        [10.0, 10.4, 10.8, 11.1, 11.5, 11.9, 12.2, 12.6],
        [12.0, 12.4, 12.8, 13.1, 13.5, 13.9, 14.2, 14.6],
        [14.0, 14.4, 14.8, 15.1, 15.5, 15.9, 16.2, 16.6],
        [16.0, 16.4, 16.8, 17.1, 17.5, 17.9, 18.2, 18.6],
    ];
    for c in 0..4 {
        col.data_sets[c].title = labels[c].to_owned();
        for (r, &v) in values[c].iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let mut doc = ProjectDocument::new("BeeswarmShapes").expect("doc");
    let ds = DataSheet::new(SheetId::new("d-shapes"), "Shapes", TableArchetype::Column(col)).expect("ds");
    doc.add_data_sheet(ds.clone()).expect("add");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-shapes"), &ds).expect("gs");
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(420.0, 280.0);
    let shapes = [MarkerShape::Circle, MarkerShape::Square, MarkerShape::Diamond, MarkerShape::TriangleUp];
    let resolved_style = crate::resolve_figure_style(&doc, &gs.spec);
    let mut styles = Vec::with_capacity(4);
    for (idx, s) in gs.spec.series.iter_mut().enumerate() {
        let m = MarkerStyle {
            shape: shapes[idx],
            fill_mode: MarkerFillMode::Filled,
            size_pt: 5.5,
            fill_color: Rgba8::rgb(0, 114, 178),
            stroke_color: Rgba8::WHITE,
            stroke_width_pt: 0.75,
        };
        s.style_overrides.marker_shape = true;
        styles.push(resolved_style.resolve_marker_style(m, Some(idx), s.style_overrides));
        s.gdo = GraphicalDataObject::AlignedDotPlot { summary: SummaryMeasure::Mean, show_crossbar: true, marker: m };
    }
    let mut scene = crate::scene::ChartScene::new(gs.id.as_str(), &gs.title, gs.spec.canvas_size_pt.width, gs.spec.canvas_size_pt.height, None);
    super::compile_column_or_grouped_graph_with_typography(&gs, &doc, &mut scene, curvebook_text::ExportTypography::bundled_only())
        .expect("compile aligned dot plot");
    assert_eq!(scene.plotted_points.len(), 32, "expected 4 groups * 8 replicates = 32 points");

    for (col_idx, (label, style)) in labels.iter().zip(styles.iter()).enumerate() {
        let outer_r = crate::markers::marker_outer_radius_pt(style);
        let pts: Vec<_> = scene.plotted_points.iter().filter(|p| p.series_label == *label).collect();
        assert_eq!(pts.len(), 8, "group {col_idx} ({label}) must plot all 8 points");
        for i in 0..pts.len() {
            for j in (i + 1)..pts.len() {
                let dist = (pts[i].center_pt.x - pts[j].center_pt.x).hypot(pts[i].center_pt.y - pts[j].center_pt.y);
                assert!(dist >= 2.0 * outer_r - 1e-6, "group {label} pair ({i}, {j}) overlapped: dist={dist:.3} < 2*outer_r={:.3}", 2.0 * outer_r);
            }
        }
    }

    // Verify DeterministicJitter overlay renders deterministically with distinct horizontal spread.
    let mut gs_jit = gs.clone();
    for s in &mut gs_jit.spec.series {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgba(0, 114, 178, 160),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicJitter),
        };
    }
    let compile = |g: &GraphSheet| {
        let mut sc = crate::scene::ChartScene::new(g.id.as_str(), &g.title, g.spec.canvas_size_pt.width, g.spec.canvas_size_pt.height, None);
        super::compile_column_or_grouped_graph_with_typography(g, &doc, &mut sc, curvebook_text::ExportTypography::bundled_only())
            .expect("compile jitter bar plot");
        sc
    };
    let sc_j1 = compile(&gs_jit);
    let sc_j2 = compile(&gs_jit);
    assert_eq!(sc_j1.plotted_points.len(), 32);
    assert_eq!(
        sc_j1.plotted_points.iter().map(|p| (p.center_pt.x.to_bits(), p.center_pt.y.to_bits())).collect::<Vec<_>>(),
        sc_j2.plotted_points.iter().map(|p| (p.center_pt.x.to_bits(), p.center_pt.y.to_bits())).collect::<Vec<_>>(),
        "DeterministicJitter overlay must be deterministic"
    );
    let circle_xs: Vec<f64> = sc_j1.plotted_points.iter().filter(|p| p.series_label == "Circle").map(|p| p.center_pt.x).collect();
    let min_x = circle_xs.iter().copied().fold(f64::INFINITY, f64::min);
    let max_x = circle_xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    assert!(max_x - min_x > 2.0, "DeterministicJitter must spread replicates horizontally (span={:.3})", max_x - min_x);
}

#[test]
fn saturated_dot_plot_adaptively_scales_markers_and_crossbar_emits_knockout_on_opaque_bg() {
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable};
    use curvebook_palette::{MarkerFillMode, MarkerStyle};

    // 1. Tight cluster of 8 tied points on a compact 220pt canvas saturates nominal 6.0pt triangles
    //    and triggers proportional downscaling (>= 3.0pt diameter floor) so points stay separated.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 4, 8).expect("4x8 table");
    for (c, ds) in col.data_sets.iter_mut().enumerate().take(4) {
        ds.title = format!("G{c}");
        for row in ds.cells.iter_mut().take(8) {
            row[0] = Cell::number(10.0 + (c as f64) * 5.0);
        }
    }
    let mut doc = ProjectDocument::new("AdaptiveDotFit").expect("doc");
    let ds = DataSheet::new(SheetId::new("d-adapt"), "Adapt", TableArchetype::Column(col)).expect("ds");
    doc.add_data_sheet(ds.clone()).expect("add");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-adapt"), &ds).expect("gs");
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(240.0, 200.0);
    for s in &mut gs.spec.series {
        s.style_overrides.marker_shape = true;
        s.gdo = GraphicalDataObject::AlignedDotPlot {
            summary: SummaryMeasure::Mean,
            show_crossbar: true,
            marker: MarkerStyle {
                shape: MarkerShape::TriangleUp,
                fill_mode: MarkerFillMode::Filled,
                size_pt: 6.0,
                fill_color: Rgba8::rgb(0, 114, 178),
                stroke_color: Rgba8::WHITE,
                stroke_width_pt: 0.9,
            },
        };
    }

    // Opaque white background emits round-cap background knockout stroke directly under each crossbar.
    let mut scene_opaque =
        crate::scene::ChartScene::new(gs.id.as_str(), &gs.title, gs.spec.canvas_size_pt.width, gs.spec.canvas_size_pt.height, Some(Rgba8::WHITE));
    super::compile_column_or_grouped_graph_with_typography(&gs, &doc, &mut scene_opaque, curvebook_text::ExportTypography::bundled_only())
        .expect("compile opaque");
    assert_eq!(scene_opaque.plotted_points.len(), 32);
    // Adaptive scaling reduces dot diameter from nominal (~5.5-6.0pt -> radius >= 2.75) toward floor >= 3.0pt (radius >= 1.5).
    let g0_radii: Vec<f64> = scene_opaque.plotted_points.iter().filter(|p| p.series_label == "G0").map(|p| p.radius_pt).collect();
    assert!(g0_radii.iter().all(|&r| (1.5..=3.0).contains(&r)), "adaptive dot radii out of bounds: {g0_radii:?}");

    let knockout_count = scene_opaque
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path {
                    fill: None,
                    stroke: Some(s),
                    ..
                } if s.color == Rgba8::WHITE && (s.width_pt - 3.0).abs() < 1e-6 && s.cap == crate::scene::LineCap::Round
            )
        })
        .count();
    assert_eq!(knockout_count, 4, "expected 1 white round-cap crossbar knockout per group on opaque background");

    // Transparent background omits the knockout stroke.
    let mut scene_trans = crate::scene::ChartScene::new(gs.id.as_str(), &gs.title, gs.spec.canvas_size_pt.width, gs.spec.canvas_size_pt.height, None);
    super::compile_column_or_grouped_graph_with_typography(&gs, &doc, &mut scene_trans, curvebook_text::ExportTypography::bundled_only())
        .expect("compile transparent");
    let trans_knockout_count = scene_trans
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path {
                    fill: None,
                    stroke: Some(s),
                    ..
                } if s.color == Rgba8::WHITE && (s.width_pt - 3.0).abs() < 1e-6 && s.cap == crate::scene::LineCap::Round
            )
        })
        .count();
    assert_eq!(trans_knockout_count, 0, "transparent background must not emit crossbar knockout strokes");
}
