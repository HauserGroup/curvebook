//! Survival Kaplan-Meier step curves, contingency bars, and parts-of-whole geometry builders,
//! plus shared axis, marker, annotation, and table-grid primitives for `curvebook-chart`.

mod contingency;
mod parts_of_whole;
mod shared;
mod survival;

use curvebook_doc::{GraphKind, GraphSheet, ProjectDocument};
use curvebook_text::ExportTypography;

#[doc(hidden)]
pub use shared::{
    PlotMarginConfig, SegmentedFrameSpec, alpha_fill, draw_empty_open_frame, draw_graph_annotations, fit_names_under_axis,
    layout_and_render_segmented_chrome, normalize_domain_fraction, path_close, path_line, path_move, polygon_path, resolve_graph_text,
    sanitize_range, solid_stroke, text_metrics, update_plot_rect_for_labels,
};

use crate::scene::{ChartError, ChartScene, ChartWarning};

/// Compile a survival, contingency, or parts-of-whole graph sheet into `scene`.
pub fn compile_survival_or_categorical_graph(graph: &GraphSheet, doc: &ProjectDocument, scene: &mut ChartScene) -> Result<(), ChartError> {
    compile_survival_or_categorical_graph_with_typography(graph, doc, scene, ExportTypography::bundled_only())
}

/// Inspect the actual survival cohorts drawn for `spec`, returning the deduplicated confidence
/// levels of drawn CI bands and whether Greenwood SE error bars actually render.
pub(crate) fn survival_drawn_dispersion(spec: &curvebook_doc::GraphSpec, doc: &ProjectDocument) -> (Vec<curvebook_math::ConfidenceLevel>, bool) {
    let cohorts = survival::extract_km_cohorts(spec, doc, &mut Vec::new());
    let mut ci_levels: Vec<curvebook_math::ConfidenceLevel> = Vec::new();
    let mut draws_se = false;
    for cohort in &cohorts {
        if survival::cohort_shows_ci_band(cohort) && !ci_levels.iter().any(|c| (c.percent() - cohort.confidence_level.percent()).abs() < 1e-9) {
            ci_levels.push(cohort.confidence_level);
        }
        if matches!(cohort.error_display, Some(curvebook_doc::ErrorBarMetric::Sem))
            && cohort.steps.iter().any(|st| st.time > 0.0 && st.greenwood_se.is_finite() && st.greenwood_se > 0.0)
        {
            draws_se = true;
        }
    }
    (ci_levels, draws_se)
}

#[doc(hidden)]
pub fn compile_survival_or_categorical_graph_with_typography(
    graph: &GraphSheet,
    doc: &ProjectDocument,
    scene: &mut ChartScene,
    typography: &ExportTypography,
) -> Result<(), ChartError> {
    if doc.data_sheet(&graph.spec.primary_source_sheet_id).is_none() && doc.result_sheet(&graph.spec.primary_source_sheet_id).is_none() {
        scene
            .warnings
            .push(ChartWarning::new("missing_source_sheet", format!("primary data sheet '{}' not found", graph.spec.primary_source_sheet_id)));
    }

    match graph.spec.kind {
        GraphKind::Survival => survival::compile_survival(graph, doc, scene, typography),
        GraphKind::Contingency => contingency::compile_contingency(graph, doc, scene, typography),
        GraphKind::PartsOfWhole => parts_of_whole::compile_parts_of_whole(graph, doc, scene, typography),
        _ => {
            scene.warnings.push(ChartWarning::new("unexpected_graph_kind", "non-categorical kind dispatched to survival_cat"));
            draw_empty_open_frame(scene);
            Ok(())
        }
    }?;

    draw_graph_annotations(scene, &graph.spec.annotations, doc, doc.paired_info_sheet_id(&graph.spec.primary_source_sheet_id), typography)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        ContingencyTable, DataSheet, GraphKind, GraphSheet, GraphSpec, GraphicalDataObject, GroupedArrangement, PartsOfWholeLayout,
        PartsOfWholeTable, ProjectDocument, SheetId, SurvivalTable, TableArchetype,
    };

    use super::compile_survival_or_categorical_graph;
    use crate::scene::{ChartScene, ScenePrimitive};

    #[test]
    fn survival_compiles_curves_censors_ci_and_number_at_risk() {
        let mut surv = SurvivalTable::new(2, 6).expect("surv");
        surv.cohorts[0].title = String::from("Vehicle");
        surv.cohorts[1].title = String::from("Drug");
        for (r, (t, s0, s1)) in
            [(2.0, 1.0, 0.0), (4.0, 1.0, 1.0), (6.0, 0.0, 0.0), (8.0, 1.0, 1.0), (10.0, 1.0, 0.0), (12.0, 1.0, 1.0)].into_iter().enumerate()
        {
            surv.times[r] = curvebook_doc::Cell::number(t);
            surv.cohorts[0].cells[r][0] = curvebook_doc::Cell::number(s0);
            surv.cohorts[1].cells[r][0] = curvebook_doc::Cell::number(s1);
        }
        let ds = DataSheet::new(SheetId::new("surv-1"), "OS", TableArchetype::Survival(surv)).expect("ds");
        let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("g-1"), &ds).expect("gs");
        for series in &mut graph.spec.series {
            if let GraphicalDataObject::KaplanMeierStep { show_greenwood_ci, ci_dashed, .. } = &mut series.gdo {
                *show_greenwood_ci = true;
                *ci_dashed = false;
            }
        }
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add");
        let mut scene = ChartScene::new("g-1", "OS", 420.0, 300.0, None);
        compile_survival_or_categorical_graph(&graph, &doc, &mut scene).expect("compile");

        assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("Number at risk"))));
        assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: Some(_), stroke: None, .. })));
    }

    #[test]
    fn parts_of_whole_donut_pie_and_stacked_bar_compile() {
        let mut pow = PartsOfWholeTable::new(1, 3).expect("pow");
        pow.slice_labels = vec![String::from("Alpha"), String::from("Beta"), String::from("Gamma")];
        for (r, v) in [50.0, 30.0, 20.0].into_iter().enumerate() {
            pow.data_sets[0].cells[r][0] = curvebook_doc::Cell::number(v);
        }
        let ds = DataSheet::new(SheetId::new("pow-1"), "Share", TableArchetype::PartsOfWhole(pow)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add");

        let donut_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-d"), &ds).expect("gs");
        let mut d_scene = ChartScene::new("g-d", "Donut", 420.0, 300.0, None);
        compile_survival_or_categorical_graph(&donut_gs, &doc, &mut d_scene).expect("compile donut");
        assert!(d_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("Total: 100"))));

        let mut pie_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-p"), &ds).expect("gs");
        pie_gs.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Pie, show_center_total: true };
        let mut p_scene = ChartScene::new("g-p", "Pie", 420.0, 300.0, None);
        compile_survival_or_categorical_graph(&pie_gs, &doc, &mut p_scene).expect("compile pie");
        assert!(p_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: Some(_), .. })));
        assert!(!p_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("Total: 100"))));

        let mut bar_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-b"), &ds).expect("gs");
        bar_gs.spec.series[0].gdo = GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::StackedFractionBar, show_center_total: false };
        let mut b_scene = ChartScene::new("g-b", "StackedBar", 420.0, 300.0, None);
        compile_survival_or_categorical_graph(&bar_gs, &doc, &mut b_scene).expect("compile stacked bar");
        assert!(b_scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "100%")));

        let fractions = ds.archetype_fractions_test();
        assert_eq!(fractions.len(), 3);
        let sum: f64 = fractions.iter().map(|s| s.fraction).sum();
        assert!((sum - 1.0).abs() < 1e-12);
    }

    trait PowHelper {
        fn archetype_fractions_test(&self) -> Vec<curvebook_doc::SliceFraction>;
    }
    impl PowHelper for DataSheet {
        fn archetype_fractions_test(&self) -> Vec<curvebook_doc::SliceFraction> {
            match &self.archetype {
                TableArchetype::PartsOfWhole(p) => p.fractions_for_series(0).expect("fractions"),
                _ => Vec::new(),
            }
        }
    }

    #[test]
    fn contingency_stacked_and_proportion_compile() {
        let mut cont = ContingencyTable::new(2, 2).expect("cont");
        cont.row_titles = vec![String::from("Control"), String::from("Treated")];
        cont.data_sets[0].title = String::from("Responder");
        cont.data_sets[1].title = String::from("NonResponder");
        cont.data_sets[0].cells[0][0] = curvebook_doc::Cell::number(10.0);
        cont.data_sets[1].cells[0][0] = curvebook_doc::Cell::number(30.0);
        cont.data_sets[0].cells[1][0] = curvebook_doc::Cell::number(24.0);
        cont.data_sets[1].cells[1][0] = curvebook_doc::Cell::number(16.0);
        let ds = DataSheet::new(SheetId::new("c-1"), "Contingency", TableArchetype::Contingency(cont)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-c"), &ds).expect("gs");
        gs.spec.kind = GraphKind::Contingency;
        gs.spec.grouped_arrangement = GroupedArrangement::Stacked;
        gs.spec.y_axis = GraphSpec::default_for_data_sheet(&ds).y_axis;
        gs.spec.y_axis.title = String::from("Percent (%)");

        let mut scene = ChartScene::new("g-c", "Contingency", 420.0, 300.0, None);
        compile_survival_or_categorical_graph(&gs, &doc, &mut scene).expect("compile");
        assert!(scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text() == "100")));
    }

    #[test]
    fn narrow_and_tiny_canvases_do_not_panic() {
        assert!((crate::clamp_f64_safe(5.0, 11.0, 6.4) - 6.4).abs() < 1e-12);
        assert!((crate::clamp_f64_safe(f64::NAN, 11.0, 6.4) - 6.4).abs() < 1e-12);
        assert!(crate::clamp_f64_safe(f64::NAN, f64::NAN, f64::NAN).abs() < 1e-12);

        let mut cont = ContingencyTable::new(2, 2).expect("cont");
        cont.row_titles = vec![String::from("Control"), String::from("Treated")];
        cont.data_sets[0].title = String::from("A");
        cont.data_sets[1].title = String::from("B");
        cont.data_sets[0].cells[0][0] = curvebook_doc::Cell::number(10.0);
        cont.data_sets[1].cells[0][0] = curvebook_doc::Cell::number(20.0);
        cont.data_sets[0].cells[1][0] = curvebook_doc::Cell::number(15.0);
        cont.data_sets[1].cells[1][0] = curvebook_doc::Cell::number(25.0);
        let ds = DataSheet::new(SheetId::new("c-narrow"), "Contingency", TableArchetype::Contingency(cont)).expect("ds");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds.clone()).expect("add");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-narrow"), &ds).expect("gs");
        gs.spec.kind = GraphKind::Contingency;
        gs.spec.grouped_arrangement = GroupedArrangement::Stacked;
        gs.spec.y_axis = GraphSpec::default_for_data_sheet(&ds).y_axis;
        gs.spec.y_axis.title = String::from("Count");

        for (w, h) in [(30.0, 200.0), (10.0, 200.0), (200.0, 10.0), (1.0, 1.0)] {
            gs.initialized = true;
            gs.spec = GraphSpec::default_for_data_sheet(&ds);
            gs.spec.y_axis.title = String::from("Count");
            gs.spec.canvas_size_pt = curvebook_doc::SizePt::new(w, h);
            let default_scene = crate::compile_graph(&gs, &doc).expect("narrow default canvas should compile cleanly");
            assert!(!default_scene.primitives.is_empty());

            gs.spec.kind = GraphKind::Contingency;
            gs.spec.grouped_arrangement = GroupedArrangement::Stacked;
            let stacked_scene = crate::compile_graph(&gs, &doc).expect("narrow stacked canvas should compile cleanly");
            assert!(!stacked_scene.primitives.is_empty());
        }
    }

    #[test]
    fn rv31_survival_chart_filters_non_finite_times_before_kaplan_meier() {
        use curvebook_doc::{SurvivalObservation, SurvivalStatus};

        let mixed = [
            SurvivalObservation { row: 0, time: f64::NAN, status: SurvivalStatus::Event },
            SurvivalObservation { row: 1, time: 2.0, status: SurvivalStatus::Event },
            SurvivalObservation { row: 2, time: f64::INFINITY, status: SurvivalStatus::Censored },
            SurvivalObservation { row: 3, time: f64::NEG_INFINITY, status: SurvivalStatus::Event },
            SurvivalObservation { row: 4, time: 5.0, status: SurvivalStatus::Censored },
        ];
        let (n_total, steps) = super::survival::compute_km_steps_guarded("Cohort A", &mixed).expect("valid finite subset");
        assert_eq!(n_total, 2);
        assert!(steps.iter().all(|s| s.time.is_finite() && s.survival.is_finite()));

        let all_non_finite = [
            SurvivalObservation { row: 0, time: f64::NAN, status: SurvivalStatus::Event },
            SurvivalObservation { row: 1, time: f64::INFINITY, status: SurvivalStatus::Censored },
        ];
        assert!(super::survival::compute_km_steps_guarded("Bad", &all_non_finite).is_none());
    }

    #[test]
    fn km_broken_y_ci_ribbon_greenwood_se_and_small_donut_total_render_accurately() {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, AxisSegment, CurveSamplePoint, ErrorBarMetric, FittedCurveOverlay, ResultCell, ResultSheet, ResultStatus,
            ResultTab, ResultTabKind, SurvivalAnalysisSpec,
        };
        use curvebook_math::{AxisScale, ConfidenceLevel};

        // KM shaded CI ribbon on broken Y axis stays strictly inside each Y segment clip.
        let mut surv = SurvivalTable::new(1, 6).expect("surv");
        surv.cohorts[0].title = String::from("Cohort");
        for (r, t) in [2.0, 4.0, 6.0, 8.0, 10.0, 12.0].into_iter().enumerate() {
            surv.times[r] = curvebook_doc::Cell::number(t);
            surv.cohorts[0].cells[r][0] = curvebook_doc::Cell::number(1.0);
        }
        let ds = DataSheet::new(SheetId::new("surv-brk"), "OS", TableArchetype::Survival(surv)).expect("ds");
        let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-brk"), &ds).expect("gs");
        gs.spec.y_axis.segments = vec![
            AxisSegment { scale: AxisScale::Linear, min: Some(0.0), max: Some(40.0), length_share: 0.45, ..AxisSegment::default() },
            AxisSegment { scale: AxisScale::Linear, min: Some(60.0), max: Some(100.0), length_share: 0.45, ..AxisSegment::default() },
        ];
        if let GraphicalDataObject::KaplanMeierStep { show_greenwood_ci, ci_dashed, .. } = &mut gs.spec.series[0].gdo {
            *show_greenwood_ci = true;
            *ci_dashed = false;
        }
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add");
        let mut sc_km = ChartScene::new("g-brk", "OS", 420.0, 300.0, None);
        compile_survival_or_categorical_graph(&gs, &doc, &mut sc_km).expect("compile broken km");
        let gap_mid_y = sc_km.plot_rect_pt.y + 0.5 * sc_km.plot_rect_pt.height;
        let ribbons: Vec<_> = sc_km
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: Some(f), stroke: None, clip: Some(c) } if f.color.a == 46 => Some((path, *c)),
                _ => None,
            })
            .collect();
        assert!(!ribbons.is_empty(), "expected shaded CI ribbon polygons");
        for (path, clip) in &ribbons {
            assert!(clip.bottom() <= gap_mid_y + 1.0 || clip.y >= gap_mid_y - 1.0, "KM CI ribbon clip spanned Y break gap: {clip:?}");
            if let Some(bb) = path.bbox_pt() {
                assert!(bb.bottom() <= gap_mid_y + 1.0 || bb.y >= gap_mid_y - 1.0, "KM CI ribbon polygon spanned Y break gap: {bb:?}");
            }
        }

        // KM ResultSheet with 99% CI and SEM error bars computes Greenwood SE from NAR schedule & confidence_level (not / 1.96).
        let mut spec = AnalysisSpec::new(
            "res-km99",
            "surv-brk",
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: false,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: curvebook_doc::MultiplicitySpec::default(),
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                event_code: None,
                censored_code: None,
                treat_other_as: curvebook_doc::SurvivalOtherValuePolicy::default(),
                status_codes: None,
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: false,
                rmst_horizon: None,
                reference_group: None,
                display_metric: None,
            }),
        )
        .expect("spec");
        spec.confidence_level = ConfidenceLevel::PERCENT_99;
        let mut res = ResultSheet::new(spec).expect("res");
        res.status = ResultStatus::UpToDate;
        // n=4, d=1 at t=2 => S=0.75, Greenwood SE = 0.75 * sqrt(1 / (4*3)) = 0.21650635...
        let expected_se = 0.75 * (1.0_f64 / 12.0).sqrt();
        // Deliberately store a wide 99% log-log-like CI so dividing by 2*1.96 would give a very different number.
        res.fitted_curves.push(FittedCurveOverlay {
            data_set_index: 0,
            equation_id: String::from("Kaplan-Meier:0"),
            converged: true,
            ambiguous: false,
            points: vec![
                CurveSamplePoint { x: 0.0, y: 1.0, ci_lower: Some(1.0), ci_upper: Some(1.0), pred_lower: None, pred_upper: None },
                CurveSamplePoint { x: 2.0, y: 0.75, ci_lower: Some(0.10), ci_upper: Some(0.99), pred_lower: None, pred_upper: None },
            ],
        });
        res.tabs.push(ResultTab {
            id: String::from("nar"),
            title: String::from("Number at risk"),
            kind: ResultTabKind::NumberAtRisk,
            column_headers: vec![String::from("Cohort"), String::from("Time"), String::from("At risk"), String::from("Events")],
            row_labels: vec![String::from("1")],
            rows: vec![vec![
                ResultCell::Text(String::from("Cohort 1")),
                ResultCell::Number { value: 2.0, prefix: None, units: None },
                ResultCell::Integer(4),
                ResultCell::Integer(1),
            ]],
            footnotes: Vec::new(),
        });
        let mut res_doc = ProjectDocument::default();
        res_doc.add_result_sheet(res.clone()).expect("add res");
        let mut res_gs = gs.clone();
        res_gs.id = SheetId::new("g-km99");
        res_gs.spec.primary_source_sheet_id = SheetId::new("res-km99");
        res_gs.spec.y_axis.segments = vec![AxisSegment { scale: AxisScale::Linear, min: Some(0.0), max: Some(100.0), ..AxisSegment::default() }];
        res_gs.spec.series[0].gdo = GraphicalDataObject::KaplanMeierStep {
            line_color: curvebook_palette::Rgba8::rgb(0, 114, 178),
            stroke_width_pt: 1.8,
            show_censored_ticks: false,
            show_greenwood_ci: false,
            ci_dashed: false,
            display_metric: curvebook_doc::SurvivalDisplayMetric::PercentSurvival,
            staircase: true,
            error_display: Some(ErrorBarMetric::Sem),
        };
        res_gs.spec.series[0].y_error_bars = None;
        res_gs.initialized = true;
        let mut sc_se = ChartScene::new("g-km99", "KM99", 420.0, 300.0, None);
        compile_survival_or_categorical_graph(&res_gs, &res_doc, &mut sc_se).expect("compile km99");
        // Verify vertical SE bar half-height corresponds to expected_se * 100%, not (0.99-0.10)/(2*1.96)*100%.
        let plot_h = sc_se.plot_rect_pt.height;
        let expected_bar_h = 2.0 * expected_se * plot_h;
        let wrong_95_bar_h = 2.0 * ((0.99 - 0.10) / (2.0 * 1.959_963_984_540_054)) * plot_h;
        let vert_heights: Vec<f64> = sc_se
            .primitives
            .iter()
            .filter_map(|p| match p {
                ScenePrimitive::Path { path, fill: None, stroke: Some(_), clip: Some(_) } if path.commands.len() == 2 => {
                    path.bbox_pt().filter(|b| b.width < 1e-3 && b.height > 5.0).map(|b| b.height)
                }
                _ => None,
            })
            .collect();
        assert!(
            vert_heights.iter().any(|&h| (h - expected_bar_h).abs() < 3.0 && (h - wrong_95_bar_h).abs() > 3.0),
            "expected Greenwood SE bar height ~{expected_bar_h:.2} (not 95%-z {wrong_95_bar_h:.2}), got {vert_heights:?}"
        );

        // donut center total < 0.005 formats cleanly instead of collapsing to "Total: 0".
        let mut pow = PartsOfWholeTable::new(1, 2).expect("pow");
        pow.slice_labels = vec![String::from("A"), String::from("B")];
        pow.data_sets[0].cells[0][0] = curvebook_doc::Cell::number(0.001);
        pow.data_sets[0].cells[1][0] = curvebook_doc::Cell::number(0.002);
        let pow_ds = DataSheet::new(SheetId::new("pow-tiny"), "Tiny", TableArchetype::PartsOfWhole(pow)).expect("pow ds");
        let mut pow_doc = ProjectDocument::default();
        pow_doc.add_data_sheet(pow_ds.clone()).expect("add");
        let pow_gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-pow-tiny"), &pow_ds).expect("pow gs");
        let mut sc_pow = ChartScene::new("g-pow-tiny", "Tiny Donut", 360.0, 260.0, None);
        compile_survival_or_categorical_graph(&pow_gs, &pow_doc, &mut sc_pow).expect("compile tiny donut");
        let center_text = sc_pow
            .primitives
            .iter()
            .find_map(|p| match p {
                ScenePrimitive::Text(t) if t.rich.plain_text().starts_with("Total:") => Some(t.rich.plain_text()),
                _ => None,
            })
            .expect("expected donut center total");
        assert_ne!(center_text, "Total: 0", "small donut total must not collapse to 0");
        assert!(center_text.contains("0.003"), "expected 0.003 in center total, got '{center_text}'");
    }
}
