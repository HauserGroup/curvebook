//! Two-dimensional TeX equation typesetting, format determinism, model equation boxes, and logistic/fitted overlays.

use super::common::assert_rect_bits_eq;
use super::common::assert_scenes_bit_identical;
use super::common::scene_texts;
use curvebook_chart::ChartScene;
use curvebook_chart::Path2D;
use curvebook_chart::PathCmd;
use curvebook_chart::PointPt;
use curvebook_chart::ScenePrimitive;
use curvebook_chart::compile_graph;
use curvebook_chart::compile_layout;
use curvebook_chart::equation_box::ModelEquationParams;
use curvebook_chart::equation_box::is_parametric_equation_analysis;
use curvebook_chart::equation_box::render_model_equation_annotation;
use curvebook_chart::equation_box::render_tex_equation_box;
use curvebook_chart::equation_box::resolve_model_equation_hit_bounds;
use curvebook_chart::equation_box::resolve_model_equation_tex;
use curvebook_chart::extract_fit_summary_entries;
use curvebook_chart::preflight_check_scene;
use curvebook_chart::scales::resolve_template_hooks;
use curvebook_doc::AnalysisKind;
use curvebook_doc::AnalysisSpec;
use curvebook_doc::Cell;
use curvebook_doc::CurveSamplePoint;
use curvebook_doc::DataSheet;
use curvebook_doc::DiagnosticPlotKind;
use curvebook_doc::EquationDisplayMode;
use curvebook_doc::ErrorCode;
use curvebook_doc::FittedCurveOverlay;
use curvebook_doc::GlmFamily;
use curvebook_doc::GlmSpec;
use curvebook_doc::GraphAnnotation;
use curvebook_doc::GraphKind;
use curvebook_doc::GraphSheet;
use curvebook_doc::IdentifiabilityMode;
use curvebook_doc::LayoutItem;
use curvebook_doc::LayoutSheet;
use curvebook_doc::LayoutSpec;
use curvebook_doc::LinearRegressionSpec;
use curvebook_doc::MultipleVariablesTable;
use curvebook_doc::NonlinearFitSpec;
use curvebook_doc::ParameterRule;
use curvebook_doc::ParameterScope;
use curvebook_doc::ProjectDocument;
use curvebook_doc::RectPt;
use curvebook_doc::RectPt as DocRectPt;
use curvebook_doc::RegressionOverlaySpec;
use curvebook_doc::ResultCell;
use curvebook_doc::ResultScalarEntry;
use curvebook_doc::ResultSheet;
use curvebook_doc::ResultStatus;
use curvebook_doc::ResultTab;
use curvebook_doc::ResultTabKind;
use curvebook_doc::SheetId;
use curvebook_doc::SimpleLogisticSpec;
use curvebook_doc::SplineLowessSpec;
use curvebook_doc::SubcolumnMode;
use curvebook_doc::TableArchetype;
use curvebook_doc::XyTable;
use curvebook_fit::HookContext;
use curvebook_fit::execute_analysis;
use curvebook_fit::list_builtin_equations;
use curvebook_palette::Rgba8;
use curvebook_stats::run_analysis;
use curvebook_text::BUNDLED_FONTS;
use curvebook_text::RichText;
use curvebook_text::has_bundled_fonts_feature;
use curvebook_text::measure_text_pt;
use curvebook_text::parse_markup;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn assert_cleanroom_font_baseline() {
    if !has_bundled_fonts_feature() {
        assert!(BUNDLED_FONTS.is_empty(), "cleanroom build without bundled-fonts must not link host/bundled font blobs");
    }
}

fn joined_scene_text(scene: &ChartScene) -> String {
    scene_texts(scene).join(" | ")
}

fn assert_equation_scene_clean(scene: &ChartScene) {
    let joined = joined_scene_text(scene);
    for raw in ["\\frac", "\\binom", "\\sqrt", "\\sum", "\\int", "\\text", "\\cdot", "\\alpha", "\\Delta", "\\left", "\\right"] {
        assert!(!joined.contains(raw), "unexpanded TeX escape `{raw}` in `{joined}`");
    }
    for prim in &scene.primitives {
        if let ScenePrimitive::Text(t) = prim {
            assert!(t.anchor_pt.x.is_finite() && t.anchor_pt.y.is_finite());
            assert!(t.font_size_pt.is_finite() && t.font_size_pt > 0.0);
        }
    }
}

fn build_nonlinear_result_sheet(
    id: &str,
    data_id: &str,
    equation_id: &str,
    custom_dsl: Option<&str>,
    scalars: Vec<ResultScalarEntry>,
) -> Result<ResultSheet, Box<dyn std::error::Error>> {
    let mut nl = NonlinearFitSpec::new(equation_id);
    nl.custom_dsl = custom_dsl.map(str::to_owned);
    let spec = AnalysisSpec::new(id, data_id, AnalysisKind::NonlinearRegression(nl))?;
    let mut sheet = ResultSheet::new(spec)?;
    sheet.status = ResultStatus::UpToDate;
    sheet.scalars = scalars;
    sheet.fitted_curves =
        vec![FittedCurveOverlay { data_set_index: 0, equation_id: equation_id.to_owned(), converged: true, ambiguous: false, points: Vec::new() }];
    Ok(sheet)
}

struct EquationProjectFixture {
    doc: ProjectDocument,
    graph: GraphSheet,
    layout: LayoutSheet,
    nl_spec: AnalysisSpec,
    lin_spec: AnalysisSpec,
}

fn build_4pl_and_linear_doc() -> Result<EquationProjectFixture, Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::new("ChartDetLiveRefresh")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 8)?;
    let pts: [(f64, f64); 8] = [(-9.0, 12.0), (-8.0, 15.0), (-7.0, 31.0), (-6.0, 62.0), (-5.0, 88.0), (-4.0, 96.0), (-3.0, 99.0), (-2.0, 100.0)];
    for (r, (x, y)) in pts.into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x))?;
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new("xy-4pl", "Dose Response", TableArchetype::Xy(xy))?;
    doc.add_data_sheet(ds.clone())?;

    let nl_spec = AnalysisSpec::new("res-4pl", "xy-4pl", AnalysisKind::NonlinearRegression(NonlinearFitSpec::new("log_agonist_vs_response_4pl")))?;
    let nl_res = execute_analysis(&nl_spec, &ds, &HookContext::default())?;
    assert_eq!(nl_res.status, ResultStatus::UpToDate);
    doc.add_result_sheet(nl_res)?;

    let lin_spec = AnalysisSpec::new("res-lin", "xy-4pl", AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
    let lin_res = execute_analysis(&lin_spec, &ds, &HookContext::default())?;
    assert_eq!(lin_res.status, ResultStatus::UpToDate);
    doc.add_result_sheet(lin_res)?;

    let interval_sheet = build_nonlinear_result_sheet(
        "res-interval",
        "xy-4pl",
        "beta_growth_then_decay",
        None,
        vec![
            ResultScalarEntry { key: "Ym".to_owned(), data_set_index: Some(0), value: 42.5, units: None },
            ResultScalarEntry { key: "te".to_owned(), data_set_index: Some(0), value: 12.0, units: None },
            ResultScalarEntry { key: "tm".to_owned(), data_set_index: Some(0), value: 5.5, units: None },
        ],
    )?;
    doc.add_result_sheet(interval_sheet)?;

    let mut graph = GraphSheet::new_uninitialized_for_data("g-main", doc.data_sheet(&SheetId::new("xy-4pl")).ok_or("missing xy-4pl")?)?;
    graph.spec.title = String::from("<b>IC<sub>50</sub></b> &amp; Linear Fit (α = 0.05)");
    graph.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-4pl"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: DocRectPt::new(72.0, 26.0, 0.0, 0.0),
        font_size_pt: 10.0,
        bordered: true,
    });
    graph.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-lin"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: DocRectPt::new(72.0, 92.0, 0.0, 0.0),
        font_size_pt: 10.0,
        bordered: true,
    });
    graph.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-interval"),
        data_set_index: 0,
        mode: EquationDisplayMode::Symbolic,
        bounds_pt: DocRectPt::new(72.0, 128.0, 260.0, 44.0),
        font_size_pt: 10.0,
        bordered: false,
    });
    graph.spec.annotations.push(GraphAnnotation::TextBox {
        bounds_pt: DocRectPt::new(72.0, 178.0, 180.0, 22.0),
        markdown: String::from("<b>EC<sub>50</sub></b> ∈ [10<sup>-7</sup>, 10<sup>-5</sup>] M"),
        bordered: true,
    });
    doc.add_graph_sheet(graph.clone())?;

    let mut layout_spec = LayoutSpec::default();
    layout_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("panel-a"),
        graph_sheet_id: SheetId::new("g-main"),
        bounds_pt: DocRectPt::new(16.0, 16.0, 320.0, 220.0),
        scale_percent: 100.0,
        badge_override: Some(String::from("A")),
    });
    layout_spec.items.push(LayoutItem::TextCallout {
        id: String::from("note-a"),
        markdown: String::from("<i>Y</i><sub>obs</sub> ± SEM (μM)"),
        bounds_pt: DocRectPt::new(348.0, 24.0, 140.0, 48.0),
        font_size_pt: 10.0,
    });
    let layout = LayoutSheet::new(SheetId::new("layout-main"), "Panel Layout", layout_spec)?;
    doc.add_layout_sheet(layout.clone())?;

    Ok(EquationProjectFixture { doc, graph, layout, nl_spec, lin_spec })
}

#[test]
fn knuth_2d_math_formulas_and_hit_bounds_are_bit_identical_across_runs() -> TestResult {
    assert_cleanroom_font_baseline();

    let formulas = [
        ("nested_frac_binom", r"Y = \frac{1}{1 + \frac{a}{b}} + \binom{n}{k}"),
        ("stacked_scripts_exp", r"S^n_j + x_i^2 + e^{-\frac{X}{2}} + 10^{(\text{LogEC}_{50} - X) \cdot h}"),
        ("roots_and_nth_root", r"Y = \sqrt{a^2 + b^2} + \sqrt[3]{X + \Delta}"),
        (
            "summation_and_integral",
            r"Y = \sum_{i=1}^{n} \frac{\alpha_i \cdot X_i}{\sigma_i^2} + \int_{0}^{\infty} \lambda \cdot \exp(-\lambda \cdot t) \, dt",
        ),
        (
            "scaled_delims_and_intervals",
            r"Y = \left[\frac{X - \mu}{\sigma}\right] \cdot \left(0 \le X \le t_e\right) + \left|\frac{\Delta G}{R \cdot T}\right|",
        ),
        ("negative_coeffs_and_sci", r"Y = -2.5 \cdot X - 1.23 \times 10^{-5} \pm 0.045"),
    ];

    for (label, tex) in formulas {
        for (bounds, bordered) in [
            (DocRectPt::new(24.0, 24.0, 0.0, 0.0), true),
            (DocRectPt::new(24.0, 24.0, 0.0, 0.0), false),
            (DocRectPt::new(24.0, 24.0, 165.0, 72.0), true),
        ] {
            let mut s1 = ChartScene::new("eq-det", label, 520.0, 240.0, Some(Rgba8::WHITE));
            render_tex_equation_box(&mut s1, bounds, tex, 12.0, bordered);
            let mut s2 = ChartScene::new("eq-det", label, 520.0, 240.0, Some(Rgba8::WHITE));
            render_tex_equation_box(&mut s2, bounds, tex, 12.0, bordered);

            assert_scenes_bit_identical(&s1, &s2);
            assert_equation_scene_clean(&s1);
            assert!(
                preflight_check_scene(&s1).is_empty(),
                "preflight warnings for `{label}` (bordered={bordered}): {:?}",
                preflight_check_scene(&s1)
            );

            let hb1 = resolve_model_equation_hit_bounds(&s1, bounds, 12.0, bordered).ok_or("missing hit bounds s1")?;
            let hb2 = resolve_model_equation_hit_bounds(&s2, bounds, 12.0, bordered).ok_or("missing hit bounds s2")?;
            assert_rect_bits_eq(hb1, hb2, label);
            assert!(hb1.width > 12.0 && hb1.height > 12.0, "degenerate hit bounds for `{label}`: {hb1:?}");

            if bounds.width == 0.0 && bounds.height == 0.0 && bordered {
                for prim in &s1.primitives {
                    if let ScenePrimitive::Text(t) = prim {
                        let m = measure_text_pt(&t.rich, t.font_size_pt);
                        assert!(
                            t.anchor_pt.x >= hb1.x && t.anchor_pt.x + m.width_pt <= hb1.right() + 0.5,
                            "text `{}` overflows auto-sized width for `{label}`",
                            t.rich.plain_text()
                        );
                    }
                }
            }
        }
    }

    let mut rich_scene_a = ChartScene::new("rich-eq", "Rich", 360.0, 140.0, Some(Rgba8::WHITE));
    let rich = parse_markup("<b>IC<sub>50</sub></b> = 2.4 ± 0.3 µM · [10<sup>-6</sup>, 10<sup>-3</sup>]");
    rich_scene_a.primitives.push(ScenePrimitive::Text(curvebook_chart::PositionedText {
        rich: rich.clone(),
        anchor_pt: PointPt::new(24.0, 40.0),
        anchor: curvebook_chart::TextAnchor::Start,
        font_size_pt: 11.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    let mut rich_scene_b = ChartScene::new("rich-eq", "Rich", 360.0, 140.0, Some(Rgba8::WHITE));
    rich_scene_b.primitives.push(ScenePrimitive::Text(curvebook_chart::PositionedText {
        rich,
        anchor_pt: PointPt::new(24.0, 40.0),
        anchor: curvebook_chart::TextAnchor::Start,
        font_size_pt: 11.0,
        rotation_deg: 0.0,
        color: Rgba8::BLACK,
    }));
    assert_scenes_bit_identical(&rich_scene_a, &rich_scene_b);

    Ok(())
}

#[test]
fn compiled_graph_and_layout_with_model_equations_are_bit_identical() -> TestResult {
    assert_cleanroom_font_baseline();
    let EquationProjectFixture { doc, graph, layout, .. } = build_4pl_and_linear_doc()?;

    let g1 = compile_graph(&graph, &doc)?;
    let g2 = compile_graph(&graph, &doc)?;
    assert_scenes_bit_identical(&g1, &g2);
    assert_equation_scene_clean(&g1);

    let l1 = compile_layout(&layout, &doc)?;
    let l2 = compile_layout(&layout, &doc)?;
    assert_scenes_bit_identical(&l1, &l2);
    assert_equation_scene_clean(&l1);

    let text = joined_scene_text(&g1);
    for expected in ["Y =", "10", "≤", "EC", "∈", "α"] {
        assert!(text.contains(expected), "missing expected equation/symbol `{expected}` in `{text}`");
    }
    let layout_text = joined_scene_text(&l1);
    assert!(layout_text.contains("μM"), "missing μM in layout `{layout_text}`");
    let _ = RichText::plain("ok");
    Ok(())
}

#[test]
fn upstream_xy_fit_and_scalar_edits_refresh_equations_and_hit_bounds_immediately() -> TestResult {
    assert_cleanroom_font_baseline();
    let EquationProjectFixture { mut doc, mut graph, layout, nl_spec, lin_spec } = build_4pl_and_linear_doc()?;

    let g_v1 = compile_graph(&graph, &doc)?;
    let g_v1_repeat = compile_graph(&graph, &doc)?;
    assert_scenes_bit_identical(&g_v1, &g_v1_repeat);
    let l_v1 = compile_layout(&layout, &doc)?;
    let text_v1 = joined_scene_text(&g_v1);
    let hb_lin_v1 = resolve_model_equation_hit_bounds(&g_v1, DocRectPt::new(72.0, 92.0, 0.0, 0.0), 10.0, true).ok_or("missing lin hit bounds v1")?;

    // 1) Mutate upstream XY table: invert slope and scale responses into 4-digit range.
    {
        let ds_mut = doc.data_sheet_mut(&SheetId::new("xy-4pl")).ok_or("missing xy-4pl")?;
        if let TableArchetype::Xy(xy) = &mut ds_mut.archetype {
            let inverted = [1200.0, 1140.0, 940.0, 620.0, 310.0, 180.0, 125.0, 110.0];
            for (r, y_val) in inverted.into_iter().enumerate() {
                xy.data_sets[0].cells[r][0] = Cell::number(y_val);
            }
        }
    }
    let ds_updated = doc.data_sheet(&SheetId::new("xy-4pl")).ok_or("missing xy-4pl after edit")?.clone();
    doc.result_sheets[0] = execute_analysis(&nl_spec, &ds_updated, &HookContext::default())?;
    doc.result_sheets[1] = execute_analysis(&lin_spec, &ds_updated, &HookContext::default())?;

    let g_v2 = compile_graph(&graph, &doc)?;
    let g_v2_repeat = compile_graph(&graph, &doc)?;
    assert_scenes_bit_identical(&g_v2, &g_v2_repeat);
    let l_v2 = compile_layout(&layout, &doc)?;
    let l_v2_repeat = compile_layout(&layout, &doc)?;
    assert_scenes_bit_identical(&l_v2, &l_v2_repeat);

    let text_v2 = joined_scene_text(&g_v2);
    assert_ne!(text_v1, text_v2, "equation text must refresh after upstream XY re-fit");
    assert_ne!(joined_scene_text(&l_v1), joined_scene_text(&l_v2), "layout equation text must refresh");
    assert!(text_v2.contains("- "), "inverted response curve must refresh linear equation to negative slope: {text_v2}");

    let hb_lin_v2 = resolve_model_equation_hit_bounds(&g_v2, DocRectPt::new(72.0, 92.0, 0.0, 0.0), 10.0, true).ok_or("missing lin hit bounds v2")?;
    assert_ne!(
        (hb_lin_v1.width.to_bits(), hb_lin_v1.height.to_bits()),
        (hb_lin_v2.width.to_bits(), hb_lin_v2.height.to_bits()),
        "auto-sized bounding box must refresh when coefficient width changes"
    );

    // 2) Mutate ResultStatus::Dirty -> Failed -> UpToDate with negative scalar & wider digits.
    doc.result_sheets[1].status = ResultStatus::Dirty;
    let g_dirty = compile_graph(&graph, &doc)?;
    let text_dirty = joined_scene_text(&g_dirty);
    assert!(text_dirty.contains("(Fit pending)"), "dirty result must suppress stale coefficients: {text_dirty}");

    doc.result_sheets[1].status = ResultStatus::Failed { code: ErrorCode::SolverFailed, message: String::from("Singular Jacobian") };
    let g_failed = compile_graph(&graph, &doc)?;
    let text_failed = joined_scene_text(&g_failed);
    assert!(text_failed.contains("(Fit failed"), "failed result must suppress stale coefficients: {text_failed}");

    doc.result_sheets[1].status = ResultStatus::UpToDate;
    doc.result_sheets[1].scalars = vec![
        ResultScalarEntry { key: "Slope".to_owned(), data_set_index: Some(0), value: -148.3, units: None },
        ResultScalarEntry { key: "YIntercept".to_owned(), data_set_index: Some(0), value: -0.000_045_6, units: None },
    ];
    let g_v3 = compile_graph(&graph, &doc)?;
    let g_v3_repeat = compile_graph(&graph, &doc)?;
    assert_scenes_bit_identical(&g_v3, &g_v3_repeat);
    let text_v3 = joined_scene_text(&g_v3);
    assert!(text_v3.contains("-148.3"), "expected refreshed negative slope in `{text_v3}`");
    assert!(text_v3.contains("- 4.56"), "expected refreshed negative sci-notation intercept in `{text_v3}`");

    // 3) Toggle Symbolic <-> Substituted and update custom DSL formula.
    graph.spec.annotations[0] = GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-4pl"),
        data_set_index: 0,
        mode: EquationDisplayMode::Symbolic,
        bounds_pt: DocRectPt::new(72.0, 26.0, 0.0, 0.0),
        font_size_pt: 10.0,
        bordered: true,
    };
    let g_sym = compile_graph(&graph, &doc)?;
    let sym_text = joined_scene_text(&g_sym);
    assert!(sym_text.contains("HillSlope") && sym_text.contains("Bottom"), "symbolic mode refresh failed: {sym_text}");

    let mut dsl_sheet = build_nonlinear_result_sheet(
        "res-dsl",
        "xy-4pl",
        "custom",
        Some("Y = Delta * exp(-theta * X) + alpha * sqrt(X + 1)"),
        vec![
            ResultScalarEntry { key: "Delta".to_owned(), data_set_index: Some(0), value: 33.5, units: None },
            ResultScalarEntry { key: "theta".to_owned(), data_set_index: Some(0), value: 0.75, units: None },
            ResultScalarEntry { key: "alpha".to_owned(), data_set_index: Some(0), value: -2.25, units: None },
            ResultScalarEntry { key: "alpha".to_owned(), data_set_index: Some(1), value: 9.5, units: None },
        ],
    )?;
    dsl_sheet.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 1,
        equation_id: String::from("custom"),
        converged: true,
        ambiguous: false,
        points: Vec::new(),
    });
    let mut dsl_doc = ProjectDocument::new("DslIsolation")?;
    dsl_doc.add_result_sheet(dsl_sheet)?;

    let p_ds0 = ModelEquationParams {
        result_sheet_id: &SheetId::new("res-dsl"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: DocRectPt::new(20.0, 20.0, 0.0, 0.0),
        font_size_pt: 10.0,
        bordered: true,
    };
    let p_ds1 = ModelEquationParams { data_set_index: 1, ..p_ds0 };

    let mut s_ds0_before = ChartScene::new("ds0", "DS0", 400.0, 140.0, Some(Rgba8::WHITE));
    render_model_equation_annotation(&mut s_ds0_before, &dsl_doc, &p_ds0);
    let mut s_ds1_before = ChartScene::new("ds1", "DS1", 400.0, 140.0, Some(Rgba8::WHITE));
    render_model_equation_annotation(&mut s_ds1_before, &dsl_doc, &p_ds1);

    // Mutate dataset 1 scalar only -> dataset 0 remains bit-identical while dataset 1 updates.
    dsl_doc.result_sheets[0].scalars[3].value = 88.25;
    let mut s_ds0_after = ChartScene::new("ds0", "DS0", 400.0, 140.0, Some(Rgba8::WHITE));
    render_model_equation_annotation(&mut s_ds0_after, &dsl_doc, &p_ds0);
    let mut s_ds1_after = ChartScene::new("ds1", "DS1", 400.0, 140.0, Some(Rgba8::WHITE));
    render_model_equation_annotation(&mut s_ds1_after, &dsl_doc, &p_ds1);

    assert_scenes_bit_identical(&s_ds0_before, &s_ds0_after);
    assert_ne!(joined_scene_text(&s_ds1_before), joined_scene_text(&s_ds1_after));
    assert!(joined_scene_text(&s_ds1_after).contains("88.25"));

    Ok(())
}

#[derive(Debug, Clone)]
struct TextBox {
    text: String,
    font_size: f64,
    x0: f64,
    x1: f64,
    y_top: f64,
    y_bot: f64,
    baseline_y: f64,
}

#[derive(Debug, Clone, Copy)]
struct RuleSegment {
    x0: f64,
    x1: f64,
    y: f64,
    stroke_w: f64,
}

fn empty_scene() -> ChartScene {
    ChartScene::new("eq-test", "Equation Test", 480.0, 320.0, Some(Rgba8::WHITE))
}

fn text_boxes(scene: &ChartScene) -> Vec<TextBox> {
    let mut out = Vec::new();
    for p in &scene.primitives {
        let ScenePrimitive::Text(t) = p else {
            continue;
        };
        let mut cursor_x = t.anchor_pt.x;
        for span in &t.rich.spans {
            let m = measure_text_pt(&RichText { spans: vec![span.clone()] }, t.font_size_pt);
            out.push(TextBox {
                text: span.text.clone(),
                font_size: t.font_size_pt,
                x0: cursor_x,
                x1: cursor_x + m.width_pt,
                y_top: t.anchor_pt.y - m.ascent_pt,
                y_bot: t.anchor_pt.y + m.descent_pt,
                baseline_y: t.anchor_pt.y,
            });
            cursor_x += m.width_pt;
        }
    }
    out
}

fn horizontal_rules(scene: &ChartScene) -> Vec<RuleSegment> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: None, stroke: Some(st), clip: None } if path.commands.len() == 2 => {
                match (path.commands.first(), path.commands.get(1)) {
                    (Some(PathCmd::MoveTo(a)), Some(PathCmd::LineTo(b))) if (a.y - b.y).abs() < 1e-6 && (b.x - a.x).abs() > 2.0 => {
                        Some(RuleSegment { x0: a.x.min(b.x), x1: a.x.max(b.x), y: a.y, stroke_w: st.width_pt })
                    }
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

fn path_y_bounds(path: &Path2D) -> Option<(f64, f64)> {
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut any = false;
    let mut push_pt = |pt: PointPt| {
        any = true;
        min_y = min_y.min(pt.y);
        max_y = max_y.max(pt.y);
    };
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => push_pt(p),
            PathCmd::QuadTo { control, to } => {
                push_pt(control);
                push_pt(to);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                push_pt(c1);
                push_pt(c2);
                push_pt(to);
            }
            PathCmd::Close => {}
        }
    }
    any.then_some((min_y, max_y))
}

fn path_x_bounds(path: &Path2D) -> Option<(f64, f64)> {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut any = false;
    let mut push_pt = |pt: PointPt| {
        any = true;
        min_x = min_x.min(pt.x);
        max_x = max_x.max(pt.x);
    };
    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => push_pt(p),
            PathCmd::QuadTo { control, to } => {
                push_pt(control);
                push_pt(to);
            }
            PathCmd::CubicTo { c1, c2, to } => {
                push_pt(c1);
                push_pt(c2);
                push_pt(to);
            }
            PathCmd::Close => {}
        }
    }
    any.then_some((min_x, max_x))
}

fn assert_scene_backend_ready(scene: &ChartScene) {
    let mut clip_depth = 0usize;
    for prim in &scene.primitives {
        match prim {
            ScenePrimitive::Path { path, stroke, clip, .. } => {
                if let Some(st) = stroke {
                    assert!(st.width_pt.is_finite() && st.width_pt > 0.0, "invalid stroke width {}", st.width_pt);
                }
                if let Some(r) = clip {
                    assert!(r.x.is_finite() && r.y.is_finite() && r.width >= 0.0 && r.height >= 0.0);
                }
                for cmd in &path.commands {
                    match *cmd {
                        PathCmd::MoveTo(p) | PathCmd::LineTo(p) => assert!(p.x.is_finite() && p.y.is_finite()),
                        PathCmd::QuadTo { control, to } => {
                            assert!(control.x.is_finite() && control.y.is_finite() && to.x.is_finite() && to.y.is_finite());
                        }
                        PathCmd::CubicTo { c1, c2, to } => {
                            assert!(
                                c1.x.is_finite() && c1.y.is_finite() && c2.x.is_finite() && c2.y.is_finite() && to.x.is_finite() && to.y.is_finite()
                            );
                        }
                        PathCmd::Close => {}
                    }
                }
            }
            ScenePrimitive::Text(t) => {
                assert!(t.anchor_pt.x.is_finite() && t.anchor_pt.y.is_finite());
                assert!(t.font_size_pt.is_finite() && t.font_size_pt >= 3.5);
                assert!(t.rotation_deg.is_finite());
                let plain = t.rich.plain_text();
                for raw in ["\\frac", "\\sqrt", "\\text", "\\cdot", "\\alpha", "\\Delta", "\\left", "\\right"] {
                    assert!(!plain.contains(raw), "unexpanded TeX escape `{raw}` in `{plain}`");
                }
                assert!(!plain.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')), "XML-unsafe control character in `{plain}`");
            }
            ScenePrimitive::RasterImage(img) => {
                assert!(img.bounds_pt.x.is_finite() && img.bounds_pt.y.is_finite());
                assert!(img.bounds_pt.width > 0.0 && img.bounds_pt.height > 0.0);
                assert!(img.rotation_deg.is_finite());
            }
            ScenePrimitive::PushClip { rect } => {
                assert!(rect.x.is_finite() && rect.y.is_finite() && rect.width >= 0.0 && rect.height >= 0.0);
                clip_depth += 1;
            }
            ScenePrimitive::PopClip => {
                assert!(clip_depth > 0, "unbalanced PopClip");
                clip_depth -= 1;
            }
        }
    }
    assert_eq!(clip_depth, 0, "unclosed PushClip");
}

#[test]
fn appendix_g_rule_15_nested_fractions_and_math_axis_alignment() {
    // Outer display fraction with nested fraction in denominator: Y = \frac{1}{1 + \frac{a}{b}}
    let mut scene = empty_scene();
    render_tex_equation_box(&mut scene, DocRectPt::new(40.0, 40.0, 0.0, 0.0), r"Y = \frac{1}{1 + \frac{a}{b}}", 10.0, false);
    assert_scene_backend_ready(&scene);
    assert!(preflight_check_scene(&scene).is_empty(), "preflight issues: {:?}", preflight_check_scene(&scene));

    let boxes = text_boxes(&scene);
    let rules = horizontal_rules(&scene);
    assert_eq!(rules.len(), 2, "expected outer + inner fraction vinculum rules, got {rules:?}");

    // Outer rule is wider than inner rule and sits on the top-level Display math axis (baseline - 0.34*10).
    let (outer_rule, inner_rule) =
        if (rules[0].x1 - rules[0].x0) >= (rules[1].x1 - rules[1].x0) { (rules[0], rules[1]) } else { (rules[1], rules[0]) };
    let main_y = boxes.iter().find(|b| b.text == "Y").expect("italic Y baseline run");
    let main_eq = boxes.iter().find(|b| b.text.contains('=')).expect("= baseline run");
    assert!((main_y.baseline_y - main_eq.baseline_y).abs() < 1e-6);
    let expected_outer_axis = main_eq.baseline_y - 0.34 * 10.0;
    assert!((outer_rule.y - expected_outer_axis).abs() < 1e-4, "outer_y={} axis={expected_outer_axis}", outer_rule.y);

    // Numerator `1` (Text style 10pt) strictly clears outer vinculum by >= 3*theta.
    let num_1 = boxes.iter().find(|b| b.text == "1" && b.y_bot < outer_rule.y).expect("outer numerator '1'");
    assert!((num_1.font_size - 10.0).abs() < 1e-6);
    assert!(
        num_1.y_bot <= outer_rule.y - 0.5 * outer_rule.stroke_w - 3.0 * outer_rule.stroke_w + 1e-6,
        "numerator bottom {} must clear outer rule top by 3*theta",
        num_1.y_bot
    );
    assert!(num_1.x0 >= outer_rule.x0 && num_1.x1 <= outer_rule.x1);

    // Inner fraction `a / b` (Script 7pt) sits strictly below outer vinculum and aligns to inner axis.
    let den_prefix = boxes.iter().find(|b| b.text == "1 + " && b.y_top > outer_rule.y).expect("denominator '1 + '");
    let inner_a = boxes.iter().find(|b| b.text == "a").expect("inner numerator 'a'");
    let inner_b = boxes.iter().find(|b| b.text == "b").expect("inner denominator 'b'");
    assert!((den_prefix.font_size - 10.0).abs() < 1e-6);
    assert!((inner_a.font_size - 7.0).abs() < 1e-6, "inner num should scale to Script 7pt, got {}", inner_a.font_size);
    assert!((inner_b.font_size - 7.0).abs() < 1e-6, "inner den should scale to Script 7pt, got {}", inner_b.font_size);
    assert!((inner_rule.y - (den_prefix.baseline_y - 0.34 * 10.0)).abs() < 1e-4);

    // Outer rule bottom clearance over highest element in denominator (`inner_a` top).
    assert!(inner_a.y_top >= outer_rule.y + 0.5 * outer_rule.stroke_w + 3.0 * outer_rule.stroke_w - 1e-6);
    // Inner rule strictly separates `a` and `b` by >= theta_T.
    assert!(inner_a.y_bot <= inner_rule.y - 0.5 * inner_rule.stroke_w - inner_rule.stroke_w + 1e-6);
    assert!(inner_b.y_top >= inner_rule.y + 0.5 * inner_rule.stroke_w + inner_rule.stroke_w - 1e-6);
    assert!(inner_a.x0 >= inner_rule.x0 && inner_b.x1 <= inner_rule.x1);

    // Nested fraction inside an exponent: `e^{-\frac{x}{2}}`
    let mut exp_scene = empty_scene();
    render_tex_equation_box(&mut exp_scene, DocRectPt::new(20.0, 20.0, 0.0, 0.0), r"Y = e^{-\frac{x}{2}}", 10.0, false);
    assert_scene_backend_ready(&exp_scene);
    let exp_boxes = text_boxes(&exp_scene);
    let exp_rules = horizontal_rules(&exp_scene);
    assert_eq!(exp_rules.len(), 1, "expected stacked vinculum inside exponent");
    let e_base = exp_boxes.iter().find(|b| b.text.ends_with('e')).expect("base e");
    let exp_num = exp_boxes.iter().find(|b| b.text == "x").expect("exponent numerator x");
    let exp_den = exp_boxes.iter().find(|b| b.text == "2").expect("exponent denominator 2");
    assert!((exp_num.font_size - 5.0).abs() < 1e-6, "expected ScriptScript 5pt in exponent fraction, got {}", exp_num.font_size);
    assert!(exp_num.y_bot < exp_rules[0].y && exp_den.y_top > exp_rules[0].y);
    assert!(exp_den.y_bot < e_base.baseline_y, "exponent fraction bottom {} must remain above base baseline {}", exp_den.y_bot, e_base.baseline_y);
}

#[test]
fn appendix_g_rule_18_stacked_sub_sup_and_nested_scripts() {
    // Test simultaneous _sub^sup stacking in both orderings (`x_i^2` and `S^n_{j}`)
    let mut scene = empty_scene();
    render_tex_equation_box(&mut scene, DocRectPt::new(30.0, 30.0, 0.0, 0.0), r"x_i^2 + S^n_{j}", 10.0, false);
    assert_scene_backend_ready(&scene);
    let boxes = text_boxes(&scene);

    let x_nuc = boxes.iter().find(|b| b.text == "x").expect("x");
    let x_sup = boxes.iter().find(|b| b.text == "2").expect("2");
    let x_sub = boxes.iter().find(|b| b.text == "i").expect("i");
    assert!((x_sup.font_size - 7.0).abs() < 1e-6);
    assert!((x_sub.font_size - 7.0).abs() < 1e-6);
    assert!(x_sup.x0 >= x_nuc.x1 - 1e-6 && x_sub.x0 >= x_nuc.x1 - 1e-6);
    assert!((x_sup.x0 - x_sub.x0).abs() <= 0.6, "stacked sup and sub must share x column: sup={} sub={}", x_sup.x0, x_sub.x0);
    // Rule 18e: gap >= 4*theta (theta = 0.5pt -> gap >= 2.0pt).
    let gap_x = x_sub.y_top - x_sup.y_bot;
    assert!(gap_x >= 2.0 - 1e-6, "Rule 18e clearance violated for x_i^2: gap={gap_x}");

    let s_nuc = boxes.iter().find(|b| b.text.ends_with('S')).expect("S");
    let s_sup = boxes.iter().find(|b| b.text == "n").expect("n");
    let s_sub = boxes.iter().find(|b| b.text == "j").expect("j");
    assert!((s_sup.x0 - s_sub.x0).abs() <= 0.6);
    assert!(s_sub.y_top - s_sup.y_bot >= 2.0 - 1e-6, "Rule 18e violated for S^n_j");
    assert!(s_sup.x0 >= s_nuc.x1 - 1e-6);

    // Nested subscript inside superscript (`10^{\text{HillSlope} \cdot (\log\text{EC}_{50} - X)}`)
    let mut nested = empty_scene();
    render_tex_equation_box(&mut nested, DocRectPt::new(30.0, 30.0, 0.0, 0.0), r"10^{\text{HillSlope} \cdot (\log\text{EC}_{50} - X)}", 10.0, false);
    assert_scene_backend_ready(&nested);
    let nboxes = text_boxes(&nested);
    let base_10 = nboxes.iter().find(|b| b.text == "10").expect("10");
    let hill = nboxes.iter().find(|b| b.text.contains("HillSlope")).expect("HillSlope");
    let sub_50 = nboxes.iter().find(|b| b.text == "50").expect("nested 50");
    assert!((hill.font_size - 7.0).abs() < 1e-6);
    assert!((sub_50.font_size - 5.0).abs() < 1e-6);
    assert!(sub_50.baseline_y > hill.baseline_y, "50 must be subscripted below EC baseline inside exponent");
    assert!(sub_50.y_bot < base_10.baseline_y, "nested subscript 50 bottom {} must stay above base 10 baseline {}", sub_50.y_bot, base_10.baseline_y);
}

#[test]
fn appendix_g_rule_19_scaled_delimiters_cover_tall_subexpressions() {
    for tex in [
        r"Y = \left(\frac{a + b}{c + d}\right)^2",
        r"Y = \left[\frac{1}{1 + \frac{X}{K_m}}\right]",
        r"Y = \left|\frac{X - \mu}{\sigma}\right|",
        r"Y = (\frac{X}{t_e})^{\frac{t_e}{t_e - t_m}}",
    ] {
        let mut scene = empty_scene();
        render_tex_equation_box(&mut scene, DocRectPt::new(20.0, 20.0, 0.0, 0.0), tex, 10.0, false);
        assert_scene_backend_ready(&scene);

        let boxes = text_boxes(&scene);
        let rules = horizontal_rules(&scene);
        assert!(!rules.is_empty(), "expected stacked fraction rule for `{tex}`");

        // Find non-horizontal-rule delimiter paths (vertical height > 1.5 * base_font).
        let delim_paths: Vec<(f64, f64, f64)> = scene
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } => {
                    let (y0, y1) = path_y_bounds(path)?;
                    let (x0, _x1) = path_x_bounds(path)?;
                    if y1 - y0 > 15.0 { Some((x0, y0, y1)) } else { None }
                }
                _ => None,
            })
            .collect();
        assert_eq!(delim_paths.len(), 2, "expected left & right scaled delimiter paths for `{tex}`, got {delim_paths:?}");

        let (lx, ly0, ly1) = delim_paths[0];
        let (rx, ry0, ry1) = delim_paths[1];
        assert!(lx < rx, "left delimiter must precede right delimiter");
        assert!((ly0 - ry0).abs() < 1e-4 && (ly1 - ry1).abs() < 1e-4, "left/right delimiters must share symmetric vertical bounds");

        // All enclosed boxes inside [lx, rx] must be strictly covered vertically by [ly0, ly1].
        let inner_boxes: Vec<&TextBox> = boxes.iter().filter(|b| b.x0 > lx && b.x1 < rx).collect();
        assert!(!inner_boxes.is_empty());
        let inner_min_y = inner_boxes.iter().map(|b| b.y_top).fold(f64::INFINITY, f64::min);
        let inner_max_y = inner_boxes.iter().map(|b| b.y_bot).fold(f64::NEG_INFINITY, f64::max);
        assert!(ly0 <= inner_min_y && ly1 >= inner_max_y, "delimiter [{ly0}, {ly1}] must cover inner [{inner_min_y}, {inner_max_y}] for `{tex}`");
    }
}

#[test]
fn appendix_g_rule_11_square_root_surd_and_overbar_clearance() {
    for tex in [r"Y = \sqrt{a^2 + b^2}", r"Y = \sqrt{1 + \frac{X}{K_m}}", r"Y = \sqrt[3]{X + \Delta}"] {
        let mut scene = empty_scene();
        render_tex_equation_box(&mut scene, DocRectPt::new(20.0, 20.0, 0.0, 0.0), tex, 10.0, false);
        assert_scene_backend_ready(&scene);

        // Identify surd path (multi-segment polyline) and overbar vinculum (horizontal 2-point line).
        let surd_bounds = scene
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: None } if path.commands.len() == 4 => {
                    let (x0, x1) = path_x_bounds(path)?;
                    let (y0, y1) = path_y_bounds(path)?;
                    Some((x0, x1, y0, y1))
                }
                _ => None,
            })
            .expect("expected 4-point radical surd path");

        let rules = horizontal_rules(&scene);
        // The highest horizontal rule (smallest y in Y-down) that starts at surd's right join x is the overbar!
        let overbar = rules.iter().min_by(|a, b| a.y.total_cmp(&b.y)).copied().expect("expected radical overbar vinculum");
        assert!((overbar.x0 - surd_bounds.1).abs() < 1e-4, "surd join x {} must meet overbar start {}", surd_bounds.1, overbar.x0);

        let boxes = text_boxes(&scene);
        let rad_boxes: Vec<&TextBox> = boxes.iter().filter(|b| b.x0 >= overbar.x0 && b.x1 <= overbar.x1).collect();
        assert!(!rad_boxes.is_empty(), "expected radicand texts under overbar for `{tex}`");
        let min_rad_top = rad_boxes.iter().map(|b| b.y_top).fold(f64::INFINITY, f64::min);
        let max_rad_bot = rad_boxes.iter().map(|b| b.y_bot).fold(f64::NEG_INFINITY, f64::max);

        // Rule 11 clearance: overbar bottom strictly above highest radicand element (>= theta).
        let clearance = min_rad_top - (overbar.y + 0.5 * overbar.stroke_w);
        assert!(clearance >= overbar.stroke_w - 1e-6, "Rule 11 overbar clearance too small ({clearance}) for `{tex}`");
        assert!(surd_bounds.3 >= max_rad_bot, "surd V bottom {} must reach radicand bottom {}", surd_bounds.3, max_rad_bot);
    }
}

#[test]
fn greek_parameters_builtins_polynomials_dsl_and_determinism() {
    let greek_dsl = "Y = alpha + beta * X + gamma * Delta + theta * kappa + lambda * mu + sigma * tau + phi * psi + Omega";
    let mut sheet = ResultSheet::new(
        AnalysisSpec::new(
            "res-greek",
            "ds-1",
            AnalysisKind::NonlinearRegression(NonlinearFitSpec { custom_dsl: Some(greek_dsl.to_owned()), ..NonlinearFitSpec::new("custom") }),
        )
        .unwrap(),
    )
    .unwrap();
    sheet.status = ResultStatus::UpToDate;
    let mut doc = ProjectDocument::new("GreekTest").unwrap();
    doc.result_sheets.push(sheet);

    let params = ModelEquationParams {
        result_sheet_id: &SheetId::new("res-greek"),
        data_set_index: 0,
        mode: EquationDisplayMode::Symbolic,
        bounds_pt: DocRectPt::new(20.0, 20.0, 0.0, 0.0),
        font_size_pt: 10.0,
        bordered: true,
    };
    let mut s1 = empty_scene();
    render_model_equation_annotation(&mut s1, &doc, &params);
    let mut s2 = empty_scene();
    render_model_equation_annotation(&mut s2, &doc, &params);
    assert_scenes_bit_identical(&s1, &s2);
    assert_scene_backend_ready(&s1);

    let joined: String = text_boxes(&s1).into_iter().map(|b| b.text).collect::<Vec<_>>().join(" ");
    for expected in ['α', 'β', 'γ', 'Δ', 'θ', 'κ', 'λ', 'μ', 'σ', 'τ', 'φ', 'ψ', 'Ω'] {
        assert!(joined.contains(expected), "missing Greek character `{expected}` in `{joined}`");
    }

    // Verify every single built-in equation (117+ models) renders deterministically without NaNs,
    // panics, or unexpanded TeX macros in both Symbolic and Substituted modes!
    let catalog = list_builtin_equations();
    assert!(catalog.len() >= 117);
    for entry in &catalog {
        let mut nl_doc = ProjectDocument::new("AllModels").unwrap();
        let mut nl_sheet =
            ResultSheet::new(AnalysisSpec::new("res-all", "ds-1", AnalysisKind::NonlinearRegression(NonlinearFitSpec::new(&entry.id))).unwrap())
                .unwrap();
        nl_sheet.status = ResultStatus::UpToDate;
        nl_sheet.scalars = entry
            .param_names
            .iter()
            .enumerate()
            .map(|(i, p)| ResultScalarEntry { key: p.clone(), data_set_index: Some(0), value: 2.5 + (i as f64) * 1.25, units: None })
            .collect();
        nl_doc.result_sheets.push(nl_sheet);

        for mode in [EquationDisplayMode::Symbolic, EquationDisplayMode::Substituted] {
            let p = ModelEquationParams {
                result_sheet_id: &SheetId::new("res-all"),
                data_set_index: 0,
                mode,
                bounds_pt: DocRectPt::new(20.0, 20.0, 280.0, 64.0),
                font_size_pt: 10.0,
                bordered: true,
            };
            let mut a = empty_scene();
            render_model_equation_annotation(&mut a, &nl_doc, &p);
            let mut b = empty_scene();
            render_model_equation_annotation(&mut b, &nl_doc, &p);
            assert_scenes_bit_identical(&a, &b);
            assert_scene_backend_ready(&a);
        }
    }
}

#[test]
fn wf49_live_coefficient_refresh_on_upstream_table_edits_across_models() {
    let mut doc = ProjectDocument::new("WF49LiveRefresh").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 8).unwrap();
    let pts: [(f64, f64); 8] =
        [(0.0, 100.0), (1.0, 81.108), (2.0, 66.555), (4.0, 46.270), (6.0, 33.966), (8.0, 26.503), (12.0, 19.232), (16.0, 16.557)];
    for (r, (x, y)) in pts.into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let ds = DataSheet::new("xy-decay", "Decay", TableArchetype::Xy(xy)).unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();

    let nl_spec = AnalysisSpec::new("res-decay", "xy-decay", AnalysisKind::NonlinearRegression(NonlinearFitSpec::new("one_phase_decay"))).unwrap();
    let res_before = execute_analysis(&nl_spec, &ds, &HookContext::default()).unwrap();
    assert_eq!(res_before.status, ResultStatus::UpToDate);
    doc.add_result_sheet(res_before).unwrap();

    let lin_spec = AnalysisSpec::new("res-lin", "xy-decay", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap();
    let lin_before = execute_analysis(&lin_spec, &ds, &HookContext::default()).unwrap();
    doc.add_result_sheet(lin_before).unwrap();

    let mut graph = GraphSheet::new_uninitialized_for_data("g-decay", doc.data_sheet(&SheetId::new("xy-decay")).unwrap()).unwrap();
    graph.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-decay"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: DocRectPt::new(80.0, 30.0, 240.0, 44.0),
        font_size_pt: 10.0,
        bordered: true,
    });
    graph.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-lin"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: DocRectPt::new(80.0, 82.0, 200.0, 30.0),
        font_size_pt: 10.0,
        bordered: false,
    });

    let scene_v1 = compile_graph(&graph, &doc).unwrap();
    let scene_v1_repeat = compile_graph(&graph, &doc).unwrap();
    assert_scenes_bit_identical(&scene_v1, &scene_v1_repeat);
    assert_scene_backend_ready(&scene_v1);
    let texts_v1: Vec<String> = text_boxes(&scene_v1).into_iter().map(|b| b.text).collect();
    assert!(texts_v1.join(" ").contains("100"), "expected Y0~100 in initial fit: {texts_v1:?}");
    let coalesced_lines: Vec<String> = scene_v1
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect();
    assert!(
        coalesced_lines.iter().any(|line| line.contains("Y = ")),
        "expected space-preserving coalesced linear equation run (`Y = ...`), got: {coalesced_lines:?}"
    );

    // Mutate upstream XY cell (Y(t=0): 100 -> 220) and re-execute fits -> equation boxes refresh!
    if let TableArchetype::Xy(xy_mut) = &mut doc.data_sheet_mut(&SheetId::new("xy-decay")).unwrap().archetype {
        xy_mut.data_sets[0].cells[0][0] = Cell::number(220.0);
    }
    let ds_updated = doc.data_sheet(&SheetId::new("xy-decay")).unwrap().clone();
    let res_after = execute_analysis(&nl_spec, &ds_updated, &HookContext::default()).unwrap();
    let lin_after = execute_analysis(&lin_spec, &ds_updated, &HookContext::default()).unwrap();
    doc.result_sheets[0] = res_after;
    doc.result_sheets[1] = lin_after;

    let scene_v2 = compile_graph(&graph, &doc).unwrap();
    assert_scene_backend_ready(&scene_v2);
    let texts_v2: Vec<String> = text_boxes(&scene_v2).into_iter().map(|b| b.text).collect();
    assert_ne!(texts_v1, texts_v2, "ModelEquation annotations must refresh when upstream data changes");
}

#[test]
fn unstable_parameters_never_leak_to_equation_box_hooks_or_fit_summary() {
    let render_eq_joined = |doc: &ProjectDocument, res_id: &str| {
        let mut s = ChartScene::new("eq-unstable", "Test", 480.0, 320.0, None);
        render_model_equation_annotation(
            &mut s,
            doc,
            &ModelEquationParams {
                result_sheet_id: &SheetId::new(res_id),
                data_set_index: 0,
                mode: EquationDisplayMode::Substituted,
                bounds_pt: DocRectPt::new(20.0, 20.0, 0.0, 0.0),
                font_size_pt: 10.0,
                bordered: true,
            },
        );
        scene_texts(&s).join(" ")
    };

    // 1. Live collinear custom DSL fit under IdentifyUnstableParameters leaves unstable params symbolic & unexpanded.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 8).expect("xy");
    xy.data_sets[0].title = String::from("Assay");
    for r in 0..8 {
        let x = (r + 1) as f64;
        xy.set_x_cell(r, Cell::number(x)).expect("x");
        xy.data_sets[0].cells[r][0] = Cell::number(3.0 * x + 5.0);
    }
    let ds = DataSheet::new("xy-collinear", "Collinear", TableArchetype::Xy(xy)).expect("ds");
    let mut nl = NonlinearFitSpec::new("custom_collinear");
    nl.custom_dsl = Some(String::from("Y = A * X + B + C * X"));
    nl.identifiability_mode = Some(IdentifiabilityMode::IdentifyUnstableParameters);
    nl.identify_unstable_parameters = true;
    let res_live = execute_analysis(
        &AnalysisSpec::new("res-unstable-live", "xy-collinear", AnalysisKind::NonlinearRegression(nl)).expect("spec"),
        &ds,
        &HookContext::default(),
    )
    .expect("execute");
    assert_eq!(res_live.status, ResultStatus::UpToDate);
    let param_tab = res_live.tabs.iter().find(|t| t.id == "nonlinear_parameters").expect("nonlinear_parameters tab");
    let unstable_names: Vec<String> = param_tab
        .row_labels
        .iter()
        .zip(&param_tab.rows)
        .filter(|(_, row)| matches!(row.first(), Some(ResultCell::Text(s)) if s.eq_ignore_ascii_case("Unstable")))
        .map(|(lbl, _)| lbl.strip_suffix("(Unstable)").unwrap_or(lbl).trim().to_owned())
        .collect();
    assert!(!unstable_names.is_empty(), "expected unstable parameter: {:?}", param_tab.row_labels);

    let mut doc = ProjectDocument::new("UnstableGuard").expect("doc");
    doc.add_data_sheet(ds.clone()).expect("add ds");
    doc.add_result_sheet(res_live).expect("add res_live");
    let live_tex = resolve_model_equation_tex(&doc, &SheetId::new("res-unstable-live"), 0, EquationDisplayMode::Substituted).expect("live TeX");
    for uname in &unstable_names {
        let hook = format!("{{{{result:res-unstable-live:0:{uname}}}}}");
        assert_eq!(resolve_template_hooks(&hook, &doc, Some(&ds.id)), hook);
        assert!(live_tex.contains(uname.as_str()), "omitted unstable `{uname}` should remain symbolic in `{live_tex}`");
    }

    // 2. Legacy pre-Wave-1 ResultSheet with raw non-identifiable float `1.234e7` in scalars still masked in eq box, hooks, and fit summary.
    let mk_4pl_unstable = |id: &str| {
        let nl_4pl = NonlinearFitSpec {
            identifiability_mode: Some(IdentifiabilityMode::IdentifyUnstableParameters),
            identify_unstable_parameters: true,
            ..NonlinearFitSpec::new("log_agonist_vs_response_4pl")
        };
        let mut r = ResultSheet::new(AnalysisSpec::new(id, "xy-collinear", AnalysisKind::NonlinearRegression(nl_4pl)).expect("spec")).expect("res");
        r.status = ResultStatus::UpToDate;
        r
    };
    let mut legacy = mk_4pl_unstable("res-unstable-legacy");
    legacy.tabs.push(ResultTab {
        id: String::from("nonlinear_parameters"),
        title: String::from("Best-fit values & confidence intervals"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![String::from("Best-fit value")],
        row_labels: vec![String::from("Bottom"), String::from("Top (Unstable)"), String::from("LogEC50"), String::from("HillSlope")],
        rows: vec![
            vec![ResultCell::Number { value: 10.5, prefix: None, units: None }],
            vec![ResultCell::Text(String::from("Unstable"))],
            vec![ResultCell::Number { value: -6.25, prefix: None, units: None }],
            vec![ResultCell::Number { value: 1.45, prefix: None, units: None }],
        ],
        footnotes: Vec::new(),
    });
    legacy.scalars = [("Bottom", 10.5), ("Top", 1.234e7), ("LogEC50", -6.25), ("HillSlope", 1.45)]
        .into_iter()
        .map(|(k, value)| ResultScalarEntry { key: String::from(k), data_set_index: Some(0), value, units: None })
        .collect();
    legacy.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("log_agonist_vs_response_4pl"),
        converged: true,
        ambiguous: true,
        points: vec![
            CurveSamplePoint { x: 1.0, y: 10.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 8.0, y: 90.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    doc.add_result_sheet(legacy).expect("add legacy");

    let eq_joined = render_eq_joined(&doc, "res-unstable-legacy");
    assert!(!eq_joined.contains("1.234") && eq_joined.contains("10.5") && eq_joined.contains("Top"), "eq_joined={eq_joined}");
    assert_eq!(
        resolve_template_hooks("Top={{result:res-unstable-legacy:0:Top}}, Bottom={{result:res-unstable-legacy:0:Bottom}}", &doc, Some(&ds.id)),
        "Top={{result:res-unstable-legacy:0:Top}}, Bottom=10.5"
    );
    assert_eq!(resolve_template_hooks("{{result:res-unstable-legacy:Top}}", &doc, Some(&ds.id)), "{{result:res-unstable-legacy:Top}}");

    let mut graph = GraphSheet::new_uninitialized_for_data("g-legacy-unstable", &ds).expect("graph");
    graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-unstable-legacy"),
        sample_segments: 256,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: true,
    });
    let summary = extract_fit_summary_entries(&graph, &doc, 6);
    assert_eq!(summary.len(), 1);
    assert!(summary[0].metrics.iter().all(|m| m.label != "Top" && !m.formatted_value.contains("1.234")));

    // 3. All parameters omitted renders graceful unavailable placeholder.
    doc.add_result_sheet(mk_4pl_unstable("res-all-unstable")).expect("add all_omitted");
    let ph_text = render_eq_joined(&doc, "res-all-unstable");
    assert!(ph_text.contains("Fit parameters unavailable"), "got: {ph_text}");
}

#[test]
fn linear_fixed_point_custom_dsl_branch_b_and_spline_equation_suppression() {
    let mut doc = ProjectDocument::new("EqEdgeCases").expect("doc");

    // 1. fixed_point takes precedence over force_through_origin -> Y = 2*X + 5 preserves Intercept and `+ 5`.
    let mut xy_lin = XyTable::new(SubcolumnMode::Single, 1, 5).expect("xy lin");
    for (r, (x, y)) in [(0.0, 5.0), (5.0, 15.0), (10.0, 25.0), (15.0, 35.0), (20.0, 45.0)].into_iter().enumerate() {
        xy_lin.set_x_cell(r, Cell::number(x)).expect("x");
        xy_lin.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let lin_ds = DataSheet::new("xy-fp", "FixedPoint", TableArchetype::Xy(xy_lin)).expect("ds");
    let fp_spec = AnalysisSpec::new(
        "res-fp",
        "xy-fp",
        AnalysisKind::LinearRegression(LinearRegressionSpec {
            force_through_origin: true,
            fixed_point: Some((10.0, 25.0)),
            ..LinearRegressionSpec::default()
        }),
    )
    .expect("fp spec");
    let fp_res = execute_analysis(&fp_spec, &lin_ds, &HookContext::default()).expect("fp fit");
    doc.add_data_sheet(lin_ds).expect("add lin_ds");
    doc.add_result_sheet(fp_res).expect("add fp_res");
    let fp_sym = resolve_model_equation_tex(&doc, &SheetId::new("res-fp"), 0, EquationDisplayMode::Symbolic).expect("fp sym");
    let fp_sub = resolve_model_equation_tex(&doc, &SheetId::new("res-fp"), 0, EquationDisplayMode::Substituted).expect("fp sub");
    assert!(fp_sym.contains("Intercept"), "fp_sym={fp_sym}");
    assert!(fp_sub.contains('2') && fp_sub.contains("+ 5"), "fp_sub={fp_sub}");

    // 2. Two-branch custom DSL: DS1 renders `<B>` branch (`NS * X`), never `<A>` branch.
    let mut xy_dsl = XyTable::new(SubcolumnMode::Single, 2, 8).expect("xy dsl");
    xy_dsl.data_sets[0].title = String::from("Total");
    xy_dsl.data_sets[1].title = String::from("Nonspecific");
    for (r, x) in [0.5, 1.0, 2.0, 4.0, 8.0, 12.0, 16.0, 20.0].into_iter().enumerate() {
        xy_dsl.set_x_cell(r, Cell::number(x)).expect("x");
        xy_dsl.data_sets[0].cells[r][0] = Cell::number(100.0 * x / (2.0 + x) + 1.5 * x);
        xy_dsl.data_sets[1].cells[r][0] = Cell::number(1.5 * x);
    }
    let dsl_ds = DataSheet::new("xy-dsl", "Binding", TableArchetype::Xy(xy_dsl)).expect("dsl ds");
    let mut nl_dsl = NonlinearFitSpec::new("custom_two_branch");
    nl_dsl.custom_dsl = Some(String::from("<A> Y = Bmax * X / (Kd + X) + NS * X\n<B> Y = NS * X"));
    nl_dsl.parameter_rules = vec![ParameterRule {
        name: String::from("NS"),
        scope: ParameterScope::SharedGlobal,
        initial_override: Some(1.0),
        lower_bound: None,
        upper_bound: None,
    }];
    let dsl_res = execute_analysis(
        &AnalysisSpec::new("res-dsl-ab", "xy-dsl", AnalysisKind::NonlinearRegression(nl_dsl)).expect("spec"),
        &dsl_ds,
        &HookContext::default(),
    )
    .expect("dsl fit");
    doc.add_data_sheet(dsl_ds).expect("add dsl_ds");
    doc.add_result_sheet(dsl_res).expect("add dsl_res");
    let sym_a = resolve_model_equation_tex(&doc, &SheetId::new("res-dsl-ab"), 0, EquationDisplayMode::Symbolic).expect("sym A");
    let sym_b = resolve_model_equation_tex(&doc, &SheetId::new("res-dsl-ab"), 1, EquationDisplayMode::Symbolic).expect("sym B");
    let sub_b = resolve_model_equation_tex(&doc, &SheetId::new("res-dsl-ab"), 1, EquationDisplayMode::Substituted).expect("sub B");
    assert!(sym_a.contains("Bmax") && sym_a.contains("Kd") && sym_a.contains("NS"), "sym_a={sym_a}");
    assert!(sym_b.contains("NS") && !sym_b.contains("Bmax") && !sym_b.contains("Kd"), "sym_b={sym_b}");
    assert!(sub_b.contains("1.5") && !sub_b.contains("100") && !sub_b.contains("\\frac"), "sub_b={sub_b}");

    // 3. Model-free FitSplineLowess returns None and renders zero primitives for Symbolic & Substituted.
    let spline_kind = AnalysisKind::FitSplineLowess(SplineLowessSpec::default());
    assert!(!is_parametric_equation_analysis(&spline_kind));
    let mut spline_res = ResultSheet::new(AnalysisSpec::new("res-spline", "xy-fp", spline_kind).expect("spec")).expect("res");
    spline_res.status = ResultStatus::UpToDate;
    spline_res.scalars = [("n_points", 10.0), ("distinct_x", 10.0), ("segments", 200.0)]
        .into_iter()
        .map(|(k, value)| ResultScalarEntry { key: String::from(k), data_set_index: Some(0), value, units: None })
        .collect();
    spline_res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("cubic_spline"),
        converged: true,
        ambiguous: false,
        points: vec![
            CurveSamplePoint { x: 0.0, y: 5.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
            CurveSamplePoint { x: 20.0, y: 45.0, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None },
        ],
    });
    doc.add_result_sheet(spline_res).expect("add spline_res");
    for mode in [EquationDisplayMode::Symbolic, EquationDisplayMode::Substituted] {
        assert_eq!(resolve_model_equation_tex(&doc, &SheetId::new("res-spline"), 0, mode), None);
        let mut s = ChartScene::new("eq-spline", "Test", 480.0, 320.0, None);
        render_model_equation_annotation(
            &mut s,
            &doc,
            &ModelEquationParams {
                result_sheet_id: &SheetId::new("res-spline"),
                data_set_index: 0,
                mode,
                bounds_pt: DocRectPt::new(20.0, 20.0, 200.0, 40.0),
                font_size_pt: 10.0,
                bordered: true,
            },
        );
        assert!(s.primitives.is_empty(), "FitSplineLowess must render zero primitives, got {:?}", scene_texts(&s));
    }
}

#[test]
fn sigmoid_curve_overlay_and_equation_box_compile_cleanly() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 12).expect("xy");
    let pts = [
        (0.5, 0.0),
        (1.0, 0.0),
        (1.5, 0.0),
        (2.0, 1.0),
        (2.5, 0.0),
        (3.0, 1.0),
        (3.5, 0.0),
        (4.0, 1.0),
        (4.5, 1.0),
        (5.0, 1.0),
        (5.5, 1.0),
        (6.0, 1.0),
    ];
    for (r, (x, y)) in pts.into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    let sheet = DataSheet::new("xy-1", "Binary Dose", TableArchetype::Xy(xy)).expect("sheet");
    let sl_spec = SimpleLogisticSpec {
        emit_row_classification: true,
        confidence_bands: true,
        classification_cutoff: 0.5,
        plot_x_min: Some(0.0),
        plot_x_max: Some(7.0),
        plot_segments: Some(80),
    };
    let spec = AnalysisSpec::new("res-sl", "xy-1", AnalysisKind::SimpleLogisticRegression(sl_spec)).expect("spec");
    let result = run_analysis(&sheet, &spec).expect("run_analysis");

    let mut graph = GraphSheet::new_uninitialized_for_data("graph-1", &sheet).expect("graph");
    graph.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::try_new("res-sl").expect("sheet id"),
        sample_segments: 256,
        show_confidence_band: true,
        show_prediction_band: false,
        shaded_ribbon: true,
    });
    graph.spec.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::try_new("res-sl").expect("sheet id"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(80.0, 40.0, 220.0, 40.0),
        font_size_pt: 10.0,
        bordered: true,
    });

    let mut doc = ProjectDocument::new("Logistic Chart").expect("doc");
    doc.data_sheets.push(sheet);
    doc.result_sheets.push(result);
    doc.graph_sheets.push(graph.clone());

    let scene = compile_graph(&graph, &doc).expect("compile_graph");
    assert!(scene.warnings.is_empty(), "expected zero chart warnings, got {:?}", scene.warnings);
    assert!(!scene.primitives.is_empty());
}

#[test]
fn simple_logistic_and_glm_roc_overlay_parity_and_no_raw_xy_fabrication() {
    let rows: [(f64, f64, f64); 12] = [
        (-5.0, 0.0, 0.0),
        (-4.0, 0.0, 1.0),
        (-3.0, 0.0, 0.0),
        (-2.0, 0.0, 0.0),
        (-1.0, 1.0, 1.0),
        (0.0, 0.0, 0.0),
        (1.0, 1.0, 1.0),
        (2.0, 1.0, 0.0),
        (3.0, 1.0, 1.0),
        (4.0, 1.0, 1.0),
        (5.0, 1.0, 1.0),
        (5.5, 1.0, 0.0),
    ];
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 12).expect("xy");
    xy.data_sets[0].title = String::from("DrugA");
    xy.data_sets[1].title = String::from("DrugB");
    for (r, (x, y0, y1)) in rows.into_iter().enumerate() {
        xy.set_x_cell(r, Cell::number(x)).expect("x");
        xy.data_sets[0].cells[r][0] = Cell::number(y0);
        xy.data_sets[1].cells[r][0] = Cell::number(y1);
    }
    let xy_ds = DataSheet::new("xy-roc-sl", "Binary Dose", TableArchetype::Xy(xy)).expect("ds");
    let sl_res = run_analysis(
        &xy_ds,
        &AnalysisSpec::new("res-sl", "xy-roc-sl", AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default())).expect("spec"),
    )
    .expect("run simple logistic");
    let (auc_ds0, auc_ds1) = (sl_res.lookup_scalar("ROC_AUC", Some(0)).expect("DS0 AUC"), sl_res.lookup_scalar("ROC_AUC", Some(1)).expect("DS1 AUC"));
    assert!((auc_ds0 - auc_ds1).abs() > 0.05);
    let lin_res = execute_analysis(
        &AnalysisSpec::new("res-lin", "xy-roc-sl", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).expect("lin spec"),
        &xy_ds,
        &HookContext::default(),
    )
    .expect("linear fit");

    let mut doc = ProjectDocument::new("LogisticRocParity").expect("doc");
    doc.add_data_sheet(xy_ds.clone()).expect("add xy");
    doc.add_result_sheet(lin_res).expect("add lin first");
    doc.add_result_sheet(sl_res.clone()).expect("add sl");

    // 1. SimpleLogistic ROC overlay parity across res-sl (DS0/DS1) and xy-roc-sl (skipping res-lin).
    for (target_id, ds_idx, expected_auc) in [("res-sl", 0usize, auc_ds0), ("res-sl", 1, auc_ds1), ("xy-roc-sl", 0, auc_ds0)] {
        let mut g = GraphSheet::new_uninitialized_for_data(format!("g-roc-{target_id}-{ds_idx}"), &xy_ds).expect("g");
        g.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve);
        g.spec.primary_source_sheet_id = SheetId::new(target_id);
        g.spec.series.truncate(1);
        g.spec.series[0].data_set_index = ds_idx;
        let scene = compile_graph(&g, &doc).expect("compile roc");
        assert!(scene.warnings.is_empty(), "warnings={:?}", scene.warnings);
        let expected_lbl = format!("AUC = {expected_auc:.3}");
        assert!(scene_texts(&scene).iter().any(|t| t.contains(&expected_lbl)), "missing `{expected_lbl}`");
    }

    // 2. Logistic GLM ROC curve matches DeLong AUC parity.
    let mut mv = MultipleVariablesTable::new(3, 12).expect("mv");
    for (i, title) in ["Outcome", "Dose", "Age"].into_iter().enumerate() {
        mv.variables[i].title = String::from(title);
    }
    for (r, (x, y0, _)) in rows.into_iter().enumerate() {
        mv.variables[0].cells[r] = Cell::number(y0);
        mv.variables[1].cells[r] = Cell::number(x);
        mv.variables[2].cells[r] = Cell::number(30.0 + (r as f64) * 2.5);
    }
    let mv_ds = DataSheet::new("mv-glm", "GLM Cohort", TableArchetype::MultipleVariables(mv)).expect("mv ds");
    let glm_res = run_analysis(
        &mv_ds,
        &AnalysisSpec::new(
            "res-glm-logit",
            "mv-glm",
            AnalysisKind::GeneralizedLinearModel(GlmSpec {
                family: GlmFamily::Logistic,
                response_column: 0,
                predictor_columns: vec![1, 2],
                reference_levels: Vec::new(),
                compute_vif: false,
                ..GlmSpec::default()
            }),
        )
        .expect("glm spec"),
    )
    .expect("run glm logistic");
    let glm_auc = glm_res.lookup_scalar("ROC AUC", None).expect("GLM ROC AUC");
    doc.add_data_sheet(mv_ds.clone()).expect("add mv");
    doc.add_result_sheet(glm_res).expect("add glm");
    let mut g_glm = GraphSheet::new_uninitialized_for_data("g-roc-glm", &mv_ds).expect("g glm");
    g_glm.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve);
    g_glm.spec.primary_source_sheet_id = SheetId::new("res-glm-logit");
    let glm_scene = compile_graph(&g_glm, &doc).expect("compile glm roc");
    assert!(glm_scene.warnings.is_empty(), "warnings={:?}", glm_scene.warnings);
    assert!(scene_texts(&glm_scene).iter().any(|t| t.contains(&format!("AUC = {glm_auc:.3}"))));

    // 3. Missing ROC overlay must never fabricate bogus AUC from raw XY (Dose, {0,1}).
    let mut doc_no_roc = ProjectDocument::new("NoRoc").expect("doc no roc");
    doc_no_roc.add_data_sheet(xy_ds.clone()).expect("add xy");
    let mut stripped = sl_res;
    stripped.fitted_curves.retain(|fc| !fc.equation_id.eq_ignore_ascii_case("ROC"));
    doc_no_roc.add_result_sheet(stripped).expect("add stripped");
    for target_id in ["res-sl", "xy-roc-sl"] {
        let mut g = GraphSheet::new_uninitialized_for_data(format!("g-noroc-{target_id}"), &xy_ds).expect("g");
        g.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::RocCurve);
        g.spec.primary_source_sheet_id = SheetId::new(target_id);
        let scene = compile_graph(&g, &doc_no_roc).expect("compile stripped roc");
        assert!(scene_texts(&scene).iter().all(|t| !t.contains("AUC =")), "fabricated AUC for `{target_id}`");
        assert!(scene.warnings.iter().any(|w| w.code == "missing_roc_overlay") && scene.warnings.iter().any(|w| w.code == "empty_roc"));
    }

    // 4. XY graph with SimpleLogistic overlay renders sigmoid (not ROC) cleanly.
    let mut g_xy = GraphSheet::new_uninitialized_for_data("g-xy-sl", &xy_ds).expect("g xy");
    g_xy.spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("res-sl"),
        sample_segments: 256,
        show_confidence_band: true,
        show_prediction_band: false,
        shaded_ribbon: true,
    });
    assert!(compile_graph(&g_xy, &doc).expect("compile xy sigmoid").warnings.is_empty());
}

#[test]
fn simple_logistic_multidataset_equation_box_sig_figs_and_hooks() {
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 12).expect("xy");
    xy.data_sets[0].title = String::from("DrugA");
    xy.data_sets[1].title = String::from("DrugB");
    let xs = [0.0, 1e5, 2e5, 3e5, 4e5, 5e5, 6e5, 7e5, 8e5, 9e5, 1e6, 1.1e6];
    let y0s = [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let y1s = [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0];
    for r in 0..12 {
        xy.set_x_cell(r, Cell::number(xs[r])).expect("x");
        xy.data_sets[0].cells[r][0] = Cell::number(y0s[r]);
        xy.data_sets[1].cells[r][0] = Cell::number(y1s[r]);
    }
    let ds = DataSheet::new("xy-sl-multi", "Large-Scale Binary", TableArchetype::Xy(xy)).expect("ds");
    let res = run_analysis(
        &ds,
        &AnalysisSpec::new("res-sl-multi", "xy-sl-multi", AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default())).expect("spec"),
    )
    .expect("run simple logistic");
    let b1_ds0 = res.lookup_scalar("Beta1", Some(0)).expect("DS0 Beta1");
    let _b1_ds1 = res.lookup_scalar("Beta1", Some(1)).expect("DS1 Beta1");
    let (x50_ds0, x50_ds1) = (res.lookup_scalar("X50", Some(0)).expect("DS0 X50"), res.lookup_scalar("X50", Some(1)).expect("DS1 X50"));
    assert!(b1_ds0.abs() > 0.0 && b1_ds0.abs() < 1e-4);
    assert!((x50_ds0 - x50_ds1).abs() > 1e5);

    let mut doc = ProjectDocument::new("LogisticSigFigs").expect("doc");
    doc.add_data_sheet(ds.clone()).expect("add ds");
    doc.add_result_sheet(res).expect("add res");

    let tex0 = resolve_model_equation_tex(&doc, &SheetId::new("res-sl-multi"), 0, EquationDisplayMode::Substituted).expect("DS0 tex");
    let tex1 = resolve_model_equation_tex(&doc, &SheetId::new("res-sl-multi"), 1, EquationDisplayMode::Substituted).expect("DS1 tex");
    assert_ne!(tex0, tex1);
    for tex in [&tex0, &tex1] {
        assert!(!tex.contains("0.0000") && tex.contains("\\times 10^{"), "tex={tex}");
    }

    let mut scene = ChartScene::new("sl-eq", "Test", 480.0, 320.0, None);
    render_model_equation_annotation(
        &mut scene,
        &doc,
        &ModelEquationParams {
            result_sheet_id: &SheetId::new("res-sl-multi"),
            data_set_index: 1,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: RectPt::new(20.0, 20.0, 0.0, 0.0),
            font_size_pt: 10.0,
            bordered: true,
        },
    );
    let rendered = scene_texts(&scene).join(" ");
    assert!(!rendered.contains("Fit parameters unavailable") && !rendered.contains("0.0000") && !rendered.contains("\\times"));

    let hook0 = resolve_template_hooks("{{result:res-sl-multi:0:Beta1}} | {{result:res-sl-multi:0:X50}}", &doc, Some(&ds.id));
    let hook1 = resolve_template_hooks("{{result:res-sl-multi:1:Beta1}} | {{result:res-sl-multi:1:X50}}", &doc, Some(&ds.id));
    assert!(!hook0.contains("{{") && !hook0.contains("0.0000") && !hook1.contains("{{") && !hook1.contains("0.0000") && hook0 != hook1);

    // Legacy pre-Wave-1 fallback (`data_set_index: None`, `"DrugB.Beta0"` / `"DrugB.Beta1"` / `"DrugB.X50"`).
    let mut legacy = ResultSheet::new(
        AnalysisSpec::new("res-sl-legacy", "xy-sl-multi", AnalysisKind::SimpleLogisticRegression(SimpleLogisticSpec::default())).expect("spec"),
    )
    .expect("legacy");
    legacy.status = ResultStatus::UpToDate;
    legacy.scalars = [("DrugA.Beta0", -2.0), ("DrugA.Beta1", 4.0e-6), ("DrugB.Beta0", -3.5), ("DrugB.Beta1", 5.0e-6), ("DrugB.X50", 7.0e5)]
        .into_iter()
        .map(|(k, value)| ResultScalarEntry { key: String::from(k), data_set_index: None, value, units: None })
        .collect();
    doc.add_result_sheet(legacy).expect("add legacy");
    let legacy_tex = resolve_model_equation_tex(&doc, &SheetId::new("res-sl-legacy"), 1, EquationDisplayMode::Substituted).expect("legacy tex");
    assert!(legacy_tex.contains("-3.5") && legacy_tex.contains("5 \\times 10^{-6}"), "legacy_tex={legacy_tex}");
    assert_eq!(resolve_template_hooks("{{result:res-sl-legacy:1:X50}}", &doc, Some(&ds.id)), "7.000e5");
}

#[test]
fn r2_s08_01_model_equation_never_fabricates_defaults_or_uses_summary_scalars() -> TestResult {
    let mut doc = ProjectDocument::new("EqSafety")?;
    let ds_id = SheetId::new("xy-1");

    // 1. LinearRegression where dataset 0 converged and dataset 1 has NO scalars (plus shared R2/RSS).
    let lin_spec = AnalysisSpec::new(SheetId::new("res-lin"), ds_id.clone(), AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
    let mut lin_res = ResultSheet::new(lin_spec)?;
    lin_res.status = ResultStatus::UpToDate;
    lin_res.scalars = vec![
        ResultScalarEntry { key: String::from("Slope"), data_set_index: Some(0), value: 3.25, units: None },
        ResultScalarEntry { key: String::from("YIntercept"), data_set_index: Some(0), value: 4.5, units: None },
        ResultScalarEntry { key: String::from("R2"), data_set_index: None, value: 0.991, units: None },
        ResultScalarEntry { key: String::from("RSS"), data_set_index: None, value: 0.42, units: None },
    ];
    let lin_id = lin_res.id.clone();
    doc.result_sheets.push(lin_res);

    let mut lin_ds1_scene = ChartScene::new("s-lin-1", "LinDS1", 320.0, 200.0, Some(Rgba8::WHITE));
    render_model_equation_annotation(
        &mut lin_ds1_scene,
        &doc,
        &ModelEquationParams {
            result_sheet_id: &lin_id,
            data_set_index: 1,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: DocRectPt::new(20.0, 20.0, 0.0, 0.0),
            font_size_pt: 10.0,
            bordered: true,
        },
    );
    let lin_texts = scene_texts(&lin_ds1_scene).join(" | ");
    assert!(lin_texts.contains("unavailable"), "expected missing-dataset placeholder, got: {lin_texts}");
    assert!(!lin_texts.contains("1 · X") && !lin_texts.contains("+ 0"), "must never fabricate 1.0/0.0: {lin_texts}");
    assert!(!lin_texts.contains("0.991") && !lin_texts.contains("0.42"), "must never leak R2/RSS: {lin_texts}");

    // 2. Pending (`Dirty`) LinearRegression must render a pending placeholder rather than fabricated 1.0 / 0.0.
    let dirty_spec = AnalysisSpec::new(SheetId::new("res-dirty"), ds_id.clone(), AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
    let dirty_res = ResultSheet::new(dirty_spec)?;
    let dirty_id = dirty_res.id.clone();
    doc.result_sheets.push(dirty_res);

    let mut dirty_scene = ChartScene::new("s-dirty", "Dirty", 320.0, 200.0, Some(Rgba8::WHITE));
    render_model_equation_annotation(
        &mut dirty_scene,
        &doc,
        &ModelEquationParams {
            result_sheet_id: &dirty_id,
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: DocRectPt::new(20.0, 20.0, 0.0, 0.0),
            font_size_pt: 10.0,
            bordered: false,
        },
    );
    let dirty_texts = scene_texts(&dirty_scene).join(" | ");
    assert!(dirty_texts.contains("pending"), "expected pending placeholder, got: {dirty_texts}");
    assert!(!dirty_texts.contains("1 · X"), "must not fabricate Slope=1.0 on dirty sheet: {dirty_texts}");

    // 3. Polynomial (`polynomial_2`) with only shared GOF scalars (`R2`, `RSS`) or partial params must NOT substitute R2/RSS or 0.0.
    let poly_spec =
        AnalysisSpec::new(SheetId::new("res-poly"), ds_id.clone(), AnalysisKind::NonlinearRegression(NonlinearFitSpec::new("polynomial_2")))?;
    let mut poly_res = ResultSheet::new(poly_spec)?;
    poly_res.status = ResultStatus::UpToDate;
    poly_res.scalars = vec![
        ResultScalarEntry { key: String::from("R2"), data_set_index: None, value: 0.876, units: None },
        ResultScalarEntry { key: String::from("RSS"), data_set_index: None, value: 12.34, units: None },
    ];
    let poly_id = poly_res.id.clone();
    doc.result_sheets.push(poly_res);

    let mut poly_scene = ChartScene::new("s-poly", "Poly", 320.0, 200.0, Some(Rgba8::WHITE));
    render_model_equation_annotation(
        &mut poly_scene,
        &doc,
        &ModelEquationParams {
            result_sheet_id: &poly_id,
            data_set_index: 0,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: DocRectPt::new(20.0, 20.0, 0.0, 0.0),
            font_size_pt: 10.0,
            bordered: true,
        },
    );
    let poly_texts = scene_texts(&poly_scene).join(" | ");
    assert!(poly_texts.contains("unavailable"), "expected unavailable placeholder for GOF-only polynomial: {poly_texts}");
    assert!(!poly_texts.contains("0.876") && !poly_texts.contains("12.34"), "R2/RSS leaked into polynomial: {poly_texts}");

    // 4. Nonlinear multi-dataset with overlay on dataset 0 + global parameter `Plateau` must not bleed onto missing/unconverged dataset 1.
    let nl_spec = AnalysisSpec::new(SheetId::new("res-nl"), ds_id, AnalysisKind::NonlinearRegression(NonlinearFitSpec::new("one_phase_decay")))?;
    let mut nl_res = ResultSheet::new(nl_spec)?;
    nl_res.status = ResultStatus::UpToDate;
    nl_res.scalars = vec![
        ResultScalarEntry { key: String::from("Y0"), data_set_index: Some(0), value: 100.0, units: None },
        ResultScalarEntry { key: String::from("K"), data_set_index: Some(0), value: 0.5, units: None },
        ResultScalarEntry { key: String::from("Plateau"), data_set_index: None, value: 10.0, units: None },
    ];
    nl_res.fitted_curves = vec![FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("one_phase_decay"),
        converged: true,
        ambiguous: false,
        points: Vec::new(),
    }];
    let nl_id = nl_res.id.clone();
    doc.result_sheets.push(nl_res);

    let mut nl_ds1_scene = ChartScene::new("s-nl-1", "NLDS1", 320.0, 200.0, Some(Rgba8::WHITE));
    render_model_equation_annotation(
        &mut nl_ds1_scene,
        &doc,
        &ModelEquationParams {
            result_sheet_id: &nl_id,
            data_set_index: 1,
            mode: EquationDisplayMode::Substituted,
            bounds_pt: DocRectPt::new(20.0, 20.0, 0.0, 0.0),
            font_size_pt: 10.0,
            bordered: true,
        },
    );
    let nl_texts = scene_texts(&nl_ds1_scene).join(" | ");
    assert!(nl_texts.contains("unavailable"), "missing overlay on ds 1 must render placeholder: {nl_texts}");
    assert!(!nl_texts.contains("100") && !nl_texts.contains("10"), "ds 0 / global scalar leaked to ds 1: {nl_texts}");
    Ok(())
}

#[test]
fn r2_s11_16_equation_box_single_axis_overflow_pushes_clip() {
    let eq = r"$Y = \text{Bottom} + \frac{\text{Top} - \text{Bottom}}{1 + 10^{X}}$";

    // Auto-sized (`0 x 0`): must NOT push clip.
    let mut sc_auto = ChartScene::new("auto", "Auto", 400.0, 260.0, Some(Rgba8::WHITE));
    render_tex_equation_box(&mut sc_auto, DocRectPt::new(30.0, 30.0, 0.0, 0.0), eq, 10.0, true);
    assert!(!sc_auto.primitives.iter().any(|p| matches!(p, ScenePrimitive::PushClip { .. })), "0x0 auto box should not clip");

    // Width-constrained (`44 x 0`): fraction wider than 44 pt must push PushClip + PopClip.
    let mut sc_x_clip = ChartScene::new("xclip", "XClip", 400.0, 260.0, Some(Rgba8::WHITE));
    render_tex_equation_box(&mut sc_x_clip, DocRectPt::new(30.0, 30.0, 44.0, 0.0), eq, 10.0, true);
    let x_pushes = sc_x_clip.primitives.iter().filter(|p| matches!(p, ScenePrimitive::PushClip { .. })).count();
    let x_pops = sc_x_clip.primitives.iter().filter(|p| matches!(p, ScenePrimitive::PopClip)).count();
    assert!(x_pushes >= 1 && x_pushes == x_pops, "expected balanced PushClip/PopClip for narrow w=44 x 0 box");

    // Height-constrained (`0 x 14`): stacked fraction taller than 14 pt must push PushClip + PopClip.
    let mut sc_y_clip = ChartScene::new("yclip", "YClip", 400.0, 260.0, Some(Rgba8::WHITE));
    render_tex_equation_box(&mut sc_y_clip, DocRectPt::new(30.0, 30.0, 0.0, 14.0), eq, 10.0, true);
    let y_pushes = sc_y_clip.primitives.iter().filter(|p| matches!(p, ScenePrimitive::PushClip { .. })).count();
    let y_pops = sc_y_clip.primitives.iter().filter(|p| matches!(p, ScenePrimitive::PopClip)).count();
    assert!(y_pushes >= 1 && y_pushes == y_pops, "expected balanced PushClip/PopClip for shallow 0 x h=14 box");
}

// ============================================================================
// FA-SEC09-01: equation_box.rs TeX script parser infinite loop & OOM
// ============================================================================

#[test]
fn sec09_01_equation_box_malformed_scripts_terminate_without_oom() {
    let deeply_chained = format!("y = x{}", "^2".repeat(120));
    let deeply_nested = format!("{}x^2{}", "{".repeat(120), "}".repeat(120));
    let cases = ["x^", "x_ ", "y = ^", "y = ^{unclosed", "^}", "_}", "x^1^2^3", deeply_chained.as_str(), deeply_nested.as_str()];

    for tex in cases {
        let mut scene = ChartScene::new("eq", "Eq", 320.0, 200.0, Some(Rgba8::WHITE));
        render_tex_equation_box(&mut scene, RectPt::new(10.0, 10.0, 260.0, 44.0), tex, 10.0, true);
        assert!(!scene.primitives.is_empty(), "expected primitives for {tex:?}");
        assert!(scene.primitives.len() < 5_000, "primitive count exploded for {tex:?}: {}", scene.primitives.len());
    }

    let mut caret_scene = ChartScene::new("eq", "Eq", 320.0, 200.0, Some(Rgba8::WHITE));
    render_tex_equation_box(&mut caret_scene, RectPt::new(10.0, 10.0, 260.0, 44.0), "y = ^", 10.0, false);
    let rendered = scene_texts(&caret_scene).join("");
    assert!(rendered.contains('^'), "dangling ^ should render literally: {rendered:?}");

    let mut brace_scene = ChartScene::new("eq", "Eq", 320.0, 200.0, Some(Rgba8::WHITE));
    render_tex_equation_box(&mut brace_scene, RectPt::new(10.0, 10.0, 260.0, 44.0), "^}", 10.0, false);
    let rendered_brace = scene_texts(&brace_scene).join("");
    assert!(rendered_brace.contains('^'), "unmatched ^}} should consume ^ literally: {rendered_brace:?}");
}
