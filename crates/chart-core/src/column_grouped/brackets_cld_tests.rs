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
            stroke_width_pt: 0.0, // design-token-exempt: unit test fixture
            font_size_pt: 0.0,    // design-token-exempt: unit test fixture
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

#[test]
fn factorial_anova_cld_places_letters_on_exact_row_colon_col_bar_for_symmetric_names() {
    use curvebook_doc::{CompactLetterDisplaySpec, FactorialAnovaSpec, GroupedTable, PairwiseDisplayMode, SubcolumnMode};

    // row factor levels ["A", "B"] and column factor levels ["A", "B"] produce symmetric
    // "A:B" (row A, col B) and "B:A" (row B, col A) cells with very different heights.
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).expect("grp");
    grp.row_titles = vec![String::from("A"), String::from("B")];
    grp.data_sets[0].title = String::from("A");
    grp.data_sets[1].title = String::from("B");
    // Row 0 ("A"), Col 0 ("A") = 10; Row 0 ("A"), Col 1 ("B") = 90 (tallest -> letter "a")
    // Row 1 ("B"), Col 0 ("A") = 20 (short -> letter "b"); Row 1 ("B"), Col 1 ("B") = 30
    for sc in 0..2 {
        grp.data_sets[0].cells[0][sc] = Cell::number(10.0);
        grp.data_sets[1].cells[0][sc] = Cell::number(90.0);
        grp.data_sets[0].cells[1][sc] = Cell::number(20.0);
        grp.data_sets[1].cells[1][sc] = Cell::number(30.0);
    }
    let ds_id = SheetId::new("grp-sym");
    let ds = DataSheet::new(ds_id.clone(), "Symmetric", TableArchetype::Grouped(grp)).expect("ds");
    let rs_id = SheetId::new("res-fact");
    let spec = AnalysisSpec::new(rs_id.clone(), ds_id.clone(), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())).expect("spec");
    let mut rs = ResultSheet::new(spec).expect("rs");
    rs.status = ResultStatus::UpToDate;
    // Factorial ANOVA emits "row:col" labels: "A:B" (90) significantly > "B:A" (20).
    let labels = ["A:A", "A:B", "B:A", "B:B"];
    let means = [10.0, 90.0, 20.0, 30.0];
    for i in 0..4 {
        for j in (i + 1)..4 {
            rs.pairwise_comparisons.push(PairwiseComparisonRecord {
                group_a: i,
                group_b: j,
                label_a: labels[i].to_owned(),
                label_b: labels[j].to_owned(),
                raw_p_or_q: if i == 1 || j == 1 { 0.0001 } else { 0.5 },
                significant: i == 1 || j == 1,
                is_fdr_q: false,
                estimate_diff: Some(means[i] - means[j]),
                ci_lower: None,
                ci_upper: None,
                ci_coverage: None,
                standard_error: None,
            });
        }
    }
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).expect("add ds");
    doc.add_result_sheet(rs).expect("add rs");

    let mut gs = GraphSheet::new_uninitialized_for_data("g-fact-cld", &ds).expect("gs");
    gs.spec.pairwise_display_mode = PairwiseDisplayMode::CompactLetterDisplayOnly;
    gs.spec.compact_letter_display = Some(CompactLetterDisplaySpec::new(rs_id));
    let scene = compile_graph(&gs, &doc).expect("compile factorial cld");

    // In grouped layout, Row 0 ("A") bars sit in the left half of plot_rect_pt; Row 1 ("B") in the right half.
    // "A:B" (height 90, left half) gets CLD letter "a" and must sit in the LEFT half of the plot.
    let mid_x = scene.plot_rect_pt.x + 0.5 * scene.plot_rect_pt.width;
    let letter_a = scene
        .primitives
        .iter()
        .find_map(|p| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text() == "a" && t.anchor_pt.y < scene.plot_rect_pt.bottom() => Some(t.anchor_pt),
            _ => None,
        })
        .expect("expected CLD letter 'a' for tallest cell A:B");
    assert!(
        letter_a.x < mid_x,
        "Factorial ANOVA CLD letter 'a' for A:B (row A, col B) must be placed in left half (< {mid_x:.1}), got x={:.1}",
        letter_a.x
    );
}

#[test]
fn a_bracket_with_table_cells_is_drawn_over_those_cells() {
    use curvebook_doc::{ComparedCell, ComparisonCell, FactorialAnovaSpec, GraphKind, GroupedTable, SubcolumnMode};

    // Both rows have the same title, so labels cannot tell the cells apart.
    let mut table = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).expect("grouped table");
    table.row_titles = vec![String::from("Dose"), String::from("Dose")];
    for (col, ds) in table.data_sets.iter_mut().enumerate() {
        ds.title = format!("C{}", col + 1);
        for row in ds.cells.iter_mut() {
            *row = vec![Cell::number(10.0 + col as f64), Cell::number(11.0 + col as f64)];
        }
    }
    let ds_id = SheetId::new("d");
    let mut doc = ProjectDocument::new("Cells").expect("doc");
    doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Cells", TableArchetype::Grouped(table)).expect("ds")).expect("add ds");
    let rs_id = SheetId::new("r");
    let mut rs =
        ResultSheet::new(AnalysisSpec::new(rs_id.clone(), ds_id.clone(), AnalysisKind::FactorialAnova(FactorialAnovaSpec::default())).expect("spec"))
            .expect("rs");
    rs.status = ResultStatus::UpToDate;
    for (row, p) in [(0, 0.011), (1, 0.022)] {
        let first = 4 + 2 * row;
        rs.pairwise_comparisons.push(PairwiseComparisonRecord {
            group_a: first,
            group_b: first + 1,
            label_a: String::from("Dose | C1"),
            label_b: String::from("Dose | C2"),
            raw_p_or_q: p,
            significant: true,
            is_fdr_q: false,
            estimate_diff: Some(1.0),
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        });
        rs.comparison_cells.extend((0..2).map(|column| ComparisonCell { group: first + column, cell: ComparedCell { row, column } }));
    }
    doc.add_result_sheet(rs).expect("add rs");

    let label_of = |cells: Option<[ComparedCell; 2]>| -> Vec<(String, f64)> {
        let mut graph = GraphSheet::new_uninitialized_for_data("g", doc.data_sheet(&ds_id).expect("ds")).expect("graph");
        graph.spec.kind = GraphKind::Grouped;
        // The group numbers are out of date on purpose: they are those of the first row.
        graph.spec.comparisons = vec![PairwiseBracketSpec {
            result_sheet_id: rs_id.clone(),
            group_a: 4,
            group_b: 5,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 1.0, // design-token-exempt: unit test fixture
            font_size_pt: 8.0,    // design-token-exempt: unit test fixture
            bracket_step_pt: None,
            cells,
        }];
        let scene = compile_graph(&graph, &doc).expect("compile");
        let text = |p: &ScenePrimitive| match p {
            ScenePrimitive::Text(t) if t.rich.plain_text().starts_with("P ") => Some((t.rich.plain_text(), t.anchor_pt.x)),
            _ => None,
        };
        scene.primitives.iter().filter_map(text).collect()
    };
    let cells = |row| Some([ComparedCell { row, column: 0 }, ComparedCell { row, column: 1 }]);
    let (first, second) = (label_of(cells(0)), label_of(cells(1)));
    assert_eq!((first.len(), second.len()), (1, 1), "{first:?} {second:?}");
    assert!(first[0].0.contains("0.011") && second[0].0.contains("0.022"), "{first:?} {second:?}");
    assert!(second[0].1 > first[0].1 + 20.0, "the second row is drawn to the right: {first:?} {second:?}");
    // A cell that was not compared is not replaced by another pair.
    assert!(label_of(Some([ComparedCell { row: 0, column: 0 }, ComparedCell { row: 1, column: 1 }])).is_empty());
}

#[test]
fn horizontal_pairwise_brackets_render_all_four_styles() {
    use curvebook_doc::CartesianOrientation;

    let mut doc = ProjectDocument::new("Horizontal Brackets").expect("doc");
    let mut tbl = ColumnTable::new(ColumnDesignHint::default(), 2, 3).expect("column table");
    tbl.data_sets[0].title = String::from("Ctrl");
    tbl.data_sets[1].title = String::from("Drug");
    for (r, (a, b)) in [(10.0, 25.0), (12.0, 28.0), (11.0, 27.0)].into_iter().enumerate() {
        tbl.data_sets[0].cells[r][0] = Cell::number(a);
        tbl.data_sets[1].cells[r][0] = Cell::number(b);
    }
    let ds_id = SheetId::new("d-horiz-br");
    doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Horiz", TableArchetype::Column(tbl)).expect("ds")).expect("add ds");

    let rs_id = SheetId::new("r-horiz-br");
    let mut rs =
        ResultSheet::new(AnalysisSpec::new(rs_id.clone(), ds_id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec"))
            .expect("rs");
    rs.status = ResultStatus::UpToDate;
    rs.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("Ctrl"),
        label_b: String::from("Drug"),
        raw_p_or_q: 0.001,
        significant: true,
        is_fdr_q: false,
        estimate_diff: Some(15.0),
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    doc.add_result_sheet(rs).expect("add rs");

    let compile_style = |style: BracketStyle| -> Vec<Vec<PathCmd>> {
        let ds = doc.data_sheet(&ds_id).expect("ds");
        let mut graph = GraphSheet::new_uninitialized_for_data("g-horiz-br", ds).expect("graph");
        graph.spec.orientation = CartesianOrientation::Horizontal;
        graph.spec.comparisons = vec![PairwiseBracketSpec {
            result_sheet_id: rs_id.clone(),
            group_a: 0,
            group_b: 1,
            style,
            label_mode: BracketLabelMode::SummaryStars,
            hide_if_non_significant: false,
            stroke_width_pt: 1.0, // design-token-exempt: unit test fixture
            font_size_pt: 8.0,    // design-token-exempt: unit test fixture
            bracket_step_pt: None,
            cells: None,
        }];
        let scene = compile_graph(&graph, &doc).expect("compile");
        scene
            .primitives
            .into_iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } => Some(path.commands),
                _ => None,
            })
            .collect()
    };

    // FlatLine: straight vertical segment at bar_x (2 commands, no horizontal legs).
    let flat_paths = compile_style(BracketStyle::FlatLine);
    assert!(
        flat_paths.iter().any(|cmds| {
            cmds.len() == 2
                && matches!(
                    (&cmds[0], &cmds[1]),
                    (PathCmd::MoveTo(p0), PathCmd::LineTo(p1)) if (p0.x - p1.x).abs() < 1e-6 && (p1.y - p0.y).abs() > 5.0
                )
        }),
        "FlatLine horizontal bracket must emit a straight vertical 2-command path, got {flat_paths:?}"
    );

    // HalfTick: 4-command path with 2.5 pt left-pointing legs.
    let half_paths = compile_style(BracketStyle::HalfTick);
    assert!(
        half_paths.iter().any(|cmds| {
            cmds.len() == 4
                && matches!(
                    (&cmds[0], &cmds[1], &cmds[2], &cmds[3]),
                    (PathCmd::MoveTo(p0), PathCmd::LineTo(p1), PathCmd::LineTo(p2), PathCmd::LineTo(p3))
                        if ((p1.x - p0.x) - 2.5).abs() < 1e-6
                            && (p1.x - p2.x).abs() < 1e-6
                            && ((p2.x - p3.x) - 2.5).abs() < 1e-6
                )
        }),
        "HalfTick horizontal bracket must emit 2.5 pt legs, got {half_paths:?}"
    );

    // Square: 4-command path with 4.0 pt left-pointing legs.
    let sq_paths = compile_style(BracketStyle::Square);
    assert!(
        sq_paths.iter().any(|cmds| {
            cmds.len() == 4
                && matches!(
                    (&cmds[0], &cmds[1], &cmds[2], &cmds[3]),
                    (PathCmd::MoveTo(p0), PathCmd::LineTo(p1), PathCmd::LineTo(p2), PathCmd::LineTo(p3))
                        if ((p1.x - p0.x) - 4.0).abs() < 1e-6
                            && (p1.x - p2.x).abs() < 1e-6
                            && ((p2.x - p3.x) - 4.0).abs() < 1e-6
                )
        }),
        "Square horizontal bracket must emit 4.0 pt legs, got {sq_paths:?}"
    );

    // CurlyBrace: 3-command path (MoveTo + 2 CubicTo) pointing right at the midpoint.
    let curly_paths = compile_style(BracketStyle::CurlyBrace);
    assert!(
        curly_paths.iter().any(|cmds| {
            cmds.len() == 3
                && matches!(
                    (&cmds[0], &cmds[1], &cmds[2]),
                    (PathCmd::MoveTo(start), PathCmd::CubicTo { to: mid, .. }, PathCmd::CubicTo { to: end, .. })
                        if mid.x > start.x + 4.0 && (start.x - end.x).abs() < 1e-6 && (end.y - start.y).abs() > 5.0
                )
        }),
        "CurlyBrace horizontal bracket must emit a 3-command cubic brace pointing right, got {curly_paths:?}"
    );
}

#[test]
fn cld_caption_on_252pt_figure_stays_at_least_5pt() {
    use crate::column_grouped::{ResolvedCldLabels, render_cld_labels};
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSheet, GraphSheet, SheetId, TableArchetype};
    use curvebook_palette::Rgba8;

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).expect("col");
    col.data_sets[0].cells[0][0] = Cell::number(1.0);
    col.data_sets[1].cells[0][0] = Cell::number(2.0);
    let ds = DataSheet::new(SheetId::new("ds-cld252"), "D", TableArchetype::Column(col)).expect("ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-cld252"), &ds).expect("gs");
    gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(252.0, 200.0);
    let mut scene = crate::scene::ChartScene::new("g-cld252", "CLD", 252.0, 200.0, None);
    scene.plot_rect_pt = crate::scene::RectPt::new(36.0, 24.0, 200.0, 140.0);
    let cld = ResolvedCldLabels {
        font_size_pt: 8.0,
        offset_pt: 4.0,
        color: Rgba8::BLACK,
        labels: Vec::new(),
        caption: String::from(
            "Means sharing at least one letter are not significantly different (Tukey's multiple comparisons test with Holm-Sidak follow-up, α = 0.05).",
        ),
        prefer_row_colon_col: false,
    };
    render_cld_labels(&mut scene, &gs, &cld, &mut [], &ExportTypography::default());
    let caption_fonts: Vec<f64> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.font_size_pt),
            _ => None,
        })
        .collect();
    assert!(!caption_fonts.is_empty(), "expected rendered CLD caption");
    assert!(caption_fonts.iter().all(|&pt| pt >= 5.0), "CLD caption font must be >= 5.0 pt on 252 pt figure: {caption_fonts:?}");
}

#[test]
fn horizontal_pairwise_brackets_stay_distinct_and_ordered_when_crowded() {
    use curvebook_doc::CartesianOrientation;

    let mut doc = ProjectDocument::new("Horizontal Crowded Brackets").expect("doc");
    let mut tbl = ColumnTable::new(ColumnDesignHint::default(), 4, 4).expect("column table");
    let names = ["Vehicle", "Low", "Mid", "High"];
    let vals = [[10.0, 11.0, 9.0, 10.5], [18.0, 19.0, 17.5, 18.5], [28.0, 29.0, 27.0, 28.5], [38.0, 39.0, 37.5, 38.5]];
    for c in 0..4 {
        tbl.data_sets[c].title = names[c].to_owned();
        for r in 0..4 {
            tbl.data_sets[c].cells[r][0] = Cell::number(vals[c][r]);
        }
    }
    let ds_id = SheetId::new("d-horiz-crowd");
    doc.add_data_sheet(DataSheet::new(ds_id.clone(), "Crowded", TableArchetype::Column(tbl)).expect("ds")).expect("add ds");

    let rs_id = SheetId::new("r-horiz-crowd");
    let mut rs =
        ResultSheet::new(AnalysisSpec::new(rs_id.clone(), ds_id.clone(), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).expect("spec"))
            .expect("rs");
    rs.status = ResultStatus::UpToDate;
    let pairs = [(0, 1), (1, 2), (0, 2), (0, 3)];
    for &(a, b) in &pairs {
        rs.pairwise_comparisons.push(PairwiseComparisonRecord {
            group_a: a,
            group_b: b,
            label_a: names[a].to_owned(),
            label_b: names[b].to_owned(),
            raw_p_or_q: 0.0012,
            significant: true,
            is_fdr_q: false,
            estimate_diff: Some(10.0),
            ci_lower: None,
            ci_upper: None,
            ci_coverage: None,
            standard_error: None,
        });
    }
    doc.add_result_sheet(rs).expect("add rs");

    let ds = doc.data_sheet(&ds_id).expect("ds");
    let mut graph = GraphSheet::new_uninitialized_for_data("g-horiz-crowd", ds).expect("graph");
    graph.spec.orientation = CartesianOrientation::Horizontal;
    graph.spec.figure_style = FigureStyle::unified_v1();
    graph.spec.canvas_size_pt = SizePt::new(240.0, 180.0);
    for &(a, b) in &pairs {
        graph.spec.comparisons.push(PairwiseBracketSpec {
            result_sheet_id: rs_id.clone(),
            group_a: a,
            group_b: b,
            style: BracketStyle::Square,
            label_mode: BracketLabelMode::NumericPOrQ,
            hide_if_non_significant: false,
            stroke_width_pt: 0.0, // design-token-exempt: unit test fixture
            font_size_pt: 0.0,    // design-token-exempt: unit test fixture
            bracket_step_pt: None,
            cells: None,
        });
    }

    let scene = compile_graph(&graph, &doc).expect("compile");

    // Extract horizontal square brackets: (bar_x, y_lo, y_hi)
    let mut bars: Vec<(f64, f64, f64)> = Vec::new();
    for prim in &scene.primitives {
        if let ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } = prim
            && path.commands.len() == 4
            && let (PathCmd::MoveTo(p0), PathCmd::LineTo(p1), PathCmd::LineTo(p2), PathCmd::LineTo(p3)) =
                (&path.commands[0], &path.commands[1], &path.commands[2], &path.commands[3])
            && (p1.x - p2.x).abs() < 1e-6
            && p1.x > p0.x + 1.0
            && p2.x > p3.x + 1.0
        {
            bars.push((p1.x, p1.y.min(p2.y), p1.y.max(p2.y)));
        }
    }
    assert_eq!(bars.len(), pairs.len(), "expected {} horizontal brackets, got {bars:?}", pairs.len());

    // Overlapping brackets must never collapse onto the same vertical line.
    for i in 0..bars.len() {
        for j in (i + 1)..bars.len() {
            let (xi, y_lo_i, y_hi_i) = bars[i];
            let (xj, y_lo_j, y_hi_j) = bars[j];
            let y_overlaps = y_hi_i >= y_lo_j - 2.0 && y_lo_i <= y_hi_j + 2.0;
            if y_overlaps {
                assert!(
                    (xi - xj).abs() > 1.0,
                    "overlapping horizontal brackets {i} (x={xi:.2}, y=[{y_lo_i:.2},{y_hi_i:.2}]) and {j} (x={xj:.2}, y=[{y_lo_j:.2},{y_hi_j:.2}]) must not collapse onto one line"
                );
            }
        }
    }
}
