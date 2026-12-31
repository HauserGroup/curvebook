//! Linked estimation-plot source fidelity tests (parametric vs. bootstrap cache suppression,
//! unusable inference disclosure, explicit bootstrap preservation, and asymmetric-variance paired
//! controls feeding forward into multi-group/paired comparison work).

use curvebook_chart::{PathCmd, ScenePrimitive, compile_graph};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BootstrapCiMethod, BootstrapCiSpec, CartesianOrientation, Cell, ColumnDesignHint, ColumnTable, DataSheet,
    DiagnosticPlotKind, EstimationEffectSize, GraphKind, GraphSheet, ProjectDocument, ResultSheet, ResultStatus, SheetId, TableArchetype,
    TwoGroupMethod, TwoGroupSpec,
};
use curvebook_math::ConfidenceLevel;
use curvebook_palette::Rgba8;
use curvebook_stats::two_group::{paired_sign_test, paired_t_test, unpaired_t_test, welch_t_test};

use crate::common::TestResult;

fn two_col_sheet(id: &str, hint: ColumnDesignHint, label_a: &str, a: &[f64], label_b: &str, b: &[f64]) -> DataSheet {
    let mut col = ColumnTable::new(hint, 2, a.len().max(b.len())).expect("column table");
    col.data_sets[0].title = String::from(label_a);
    col.data_sets[1].title = String::from(label_b);
    for (r, &v) in a.iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    for (r, &v) in b.iter().enumerate() {
        col.data_sets[1].cells[r][0] = Cell::number(v);
    }
    DataSheet::new(SheetId::new(id), "Estimation Source", TableArchetype::Column(col)).expect("data sheet")
}

fn count_half_violins(scene: &curvebook_chart::ChartScene) -> usize {
    scene
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path { fill: Some(f), stroke: Some(st), path, .. }
                    if f.color.a == 95 && st.color == Rgba8::BLACK && path.commands.len() >= 4
            )
        })
        .count()
}

fn count_effect_whiskers(scene: &curvebook_chart::ChartScene, orientation: CartesianOrientation) -> usize {
    scene
        .primitives
        .iter()
        .filter(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(st), .. } if st.color == Rgba8::BLACK && (st.width_pt - 2.0).abs() < 0.05 => {
                match path.commands.as_slice() {
                    [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)] => match orientation {
                        CartesianOrientation::Vertical => (p0.x - p1.x).abs() < 1e-6 && (p1.y - p0.y).abs() > 1.0,
                        CartesianOrientation::Horizontal => (p0.y - p1.y).abs() < 1e-6 && (p1.x - p0.x).abs() > 1.0,
                    },
                    _ => false,
                }
            }
            _ => false,
        })
        .count()
}

fn build_estimation_graph(
    id: &str,
    ds: &DataSheet,
    linked_res: Option<&ResultSheet>,
    orientation: CartesianOrientation,
    effect: EstimationEffectSize,
    boot: BootstrapCiSpec,
) -> (ProjectDocument, GraphSheet) {
    let mut doc = ProjectDocument::default();
    doc.add_data_sheet(ds.clone()).expect("add ds");
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new(id), ds).expect("gs");
    gs.spec.kind = GraphKind::Diagnostic(DiagnosticPlotKind::EstimationPlot);
    gs.spec.orientation = orientation;
    gs.spec.estimation.effect_size = effect;
    gs.spec.estimation.show_bootstrap_curve = true;
    gs.spec.estimation.bootstrap = boot;
    if let Some(rs) = linked_res {
        gs.spec.primary_source_sheet_id = rs.id.clone();
        doc.add_result_sheet(rs.clone()).expect("add rs");
    }
    (doc, gs)
}

fn run_two_group(id: &str, ds: &DataSheet, method: TwoGroupMethod, conf: ConfidenceLevel, boot: Option<BootstrapCiSpec>) -> ResultSheet {
    let mut spec = AnalysisSpec::new(
        SheetId::new(id),
        ds.id.clone(),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method, bootstrap_ci: boot, ..TwoGroupSpec::default() }),
    )
    .expect("spec");
    spec.confidence_level = conf;
    curvebook_stats::run_analysis(ds, &spec).expect("run analysis")
}

/// Extract plotted contrast CI bounds from a vertical Gardner-Altman or horizontal Cumming scene
/// by inverting the rendered effect-axis tick labels.
fn extract_cumming_horizontal_ci(scene: &curvebook_chart::ChartScene) -> Option<(f64, f64)> {
    // Tick labels along the bottom axis of the right-hand effect panel sit below the effect whisker.
    let whisker = scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Path { path, stroke: Some(st), clip: Some(clip), .. } if st.color == Rgba8::BLACK && (st.width_pt - 2.0).abs() < 0.05 => {
            match path.commands.as_slice() {
                [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)] if (p0.y - p1.y).abs() < 1e-6 && (p1.x - p0.x).abs() > 1.0 => {
                    Some((p0.x.min(p1.x), p0.x.max(p1.x), *clip))
                }
                _ => None,
            }
        }
        _ => None,
    })?;
    let (wx_lo, wx_hi, clip) = whisker;
    let mut ticks: Vec<(f64, f64)> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if t.rotation_deg == 0.0 && t.anchor_pt.x >= clip.x - 10.0 && t.anchor_pt.x <= clip.right() + 10.0 => {
                let raw = t.rich.plain_text().replace('\u{2212}', "-");
                let v: f64 = raw.trim().parse().ok()?;
                Some((v, t.anchor_pt.x))
            }
            _ => None,
        })
        .collect();
    ticks.sort_by(|a, b| a.1.total_cmp(&b.1));
    let &(v0, x0) = ticks.first()?;
    let &(v1, x1) = ticks.last()?;
    if (x1 - x0).abs() < 1e-6 {
        return None;
    }
    let to_val = |x: f64| v0 + (x - x0) / (x1 - x0) * (v1 - v0);
    Some((to_val(wx_lo), to_val(wx_hi)))
}

#[test]
fn linked_parametric_suppresses_cached_bootstrap_and_matches_ci_on_both_layouts() -> TestResult {
    let conf90 = ConfidenceLevel::from_percent(90.0).map_err(|e| format!("{e}"))?;
    let boot_spec = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 73 };
    let a = [10.0, 12.0, 11.0, 14.0, 13.0, 15.0];
    let b = [14.0, 15.5, 16.0, 18.0, 17.5, 19.0];

    for (tag, hint, method) in [
        ("unpaired", ColumnDesignHint::UnpairedReplicates, TwoGroupMethod::UnpairedT),
        ("welch", ColumnDesignHint::UnpairedReplicates, TwoGroupMethod::WelchT),
        ("paired", ColumnDesignHint::PairedRepeatedMeasures, TwoGroupMethod::PairedT),
    ] {
        let ds = two_col_sheet(&format!("est-src-{tag}"), hint, "Ctrl", &a, "Tx", &b);

        // 1. Warm BOOTSTRAP_DIST_CACHE with an unlinked horizontal render.
        let (doc_unlinked, gs_unlinked) =
            build_estimation_graph("g-warm", &ds, None, CartesianOrientation::Horizontal, EstimationEffectSize::MeanDifference, boot_spec);
        let sc_unlinked = compile_graph(&gs_unlinked, &doc_unlinked)?;
        assert_eq!(count_half_violins(&sc_unlinked), 1, "{tag}: unlinked cache warmer must render 1 half-violin");

        // 2. Link parametric 90% analysis (no bootstrap requested) on both vertical and horizontal layouts.
        let rs = run_two_group(&format!("res-src-{tag}"), &ds, method, conf90, None);
        assert!(rs.bootstrap_distributions.is_empty());
        let expected_ci = match method {
            TwoGroupMethod::UnpairedT => unpaired_t_test(&a, &b, true, conf90)?.ci,
            TwoGroupMethod::WelchT => welch_t_test(&a, &b, true, conf90)?.ci,
            TwoGroupMethod::PairedT => paired_t_test(&a, &b, true, conf90)?.ci,
            _ => return Err("unexpected method".into()),
        };

        for orient in [CartesianOrientation::Vertical, CartesianOrientation::Horizontal] {
            let (doc, gs) = build_estimation_graph(&format!("g-{tag}"), &ds, Some(&rs), orient, EstimationEffectSize::MeanDifference, boot_spec);
            let sc = compile_graph(&gs, &doc)?;
            assert_eq!(count_half_violins(&sc), 0, "{tag}/{orient:?}: linked parametric result must suppress bootstrap density even on cache hit");
            assert_eq!(count_effect_whiskers(&sc, orient), 1, "{tag}/{orient:?}: expected parametric CI whisker");
            if orient == CartesianOrientation::Vertical {
                let has_90 = sc.primitives.iter().any(|p| matches!(p, ScenePrimitive::Text(t) if t.rich.plain_text().contains("90% CI")));
                assert!(has_90, "{tag}/Vertical: expected 90% CI label matching linked result");
            } else {
                let (lo, hi) = extract_cumming_horizontal_ci(&sc).ok_or("missing horizontal CI ticks")?;
                let tol = 0.25; // pixel/tick-interpolation tolerance on 360 pt canvas
                assert!(
                    (lo - expected_ci.0).abs() <= tol && (hi - expected_ci.1).abs() <= tol,
                    "{tag}/Horizontal: plotted CI ({lo:.3}, {hi:.3}) must match linked 90% {method:?} CI ({:.3}, {:.3})",
                    expected_ci.0,
                    expected_ci.1
                );
            }
        }
    }
    Ok(())
}

#[test]
fn linked_paired_sign_test_with_median_effect_keeps_exact_ci_without_bootstrap_density() -> TestResult {
    let conf = ConfidenceLevel::DEFAULT_95;
    let boot_spec = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 31 };
    let a = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
    let b = [3.0, 5.0, 7.0, 9.0, 12.0, 15.0];
    let ds = two_col_sheet("est-sign-src", ColumnDesignHint::PairedRepeatedMeasures, "Pre", &a, "Post", &b);

    // Warm cache unlinked with MedianDifference.
    let (doc_w, gs_w) =
        build_estimation_graph("g-sign-warm", &ds, None, CartesianOrientation::Vertical, EstimationEffectSize::MedianDifference, boot_spec);
    let sc_w = compile_graph(&gs_w, &doc_w)?;
    assert_eq!(count_half_violins(&sc_w), 1, "unlinked MedianDifference warmer must render half-violin");

    // Link exact PairedSignTest (no bootstrap_ci).
    let rs = run_two_group("res-sign-src", &ds, TwoGroupMethod::PairedSignTest, conf, None);
    let expected = paired_sign_test(&b, &a, true, conf)?;
    assert!(expected.ci.is_some());

    for orient in [CartesianOrientation::Vertical, CartesianOrientation::Horizontal] {
        let (doc, gs) = build_estimation_graph("g-sign", &ds, Some(&rs), orient, EstimationEffectSize::MedianDifference, boot_spec);
        let sc = compile_graph(&gs, &doc)?;
        assert_eq!(count_half_violins(&sc), 0, "PairedSignTest/{orient:?}: linked exact sign test must not draw cached bootstrap half-violin");
        assert_eq!(count_effect_whiskers(&sc, orient), 1, "PairedSignTest/{orient:?}: expected exact binomial CI whisker");
    }
    Ok(())
}

#[test]
fn linked_unusable_inference_omits_ci_and_density_and_warns_on_both_layouts() -> TestResult {
    let conf = ConfidenceLevel::DEFAULT_95;
    let boot_spec = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 55 };

    // Case 1: constant paired differences (estimate = +0.1, CI undefined; represent linked sheet
    // directly as `two_group.rs` does since `run_analysis` rejects exact zero-variance diffs).
    let a = [1.0, 2.0, 3.0, 4.0];
    let b = [1.1, 2.1, 3.1, 4.1];
    let ds_const = two_col_sheet("est-pconst-src", ColumnDesignHint::PairedRepeatedMeasures, "Pre", &a, "Post", &b);
    let mut const_spec = AnalysisSpec::new(
        SheetId::new("res-pconst-src"),
        ds_const.id.clone(),
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::PairedT, ..TwoGroupSpec::default() }),
    )
    .expect("spec");
    const_spec.confidence_level = conf;
    let mut rs_const = ResultSheet::new(const_spec).expect("rs");
    rs_const.status = ResultStatus::UpToDate;

    // Warm cache unlinked so we prove cached bootstrap never leaks into degenerate linked results.
    let (doc_w, gs_w) =
        build_estimation_graph("g-pc-warm", &ds_const, None, CartesianOrientation::Horizontal, EstimationEffectSize::MeanDifference, boot_spec);
    let _ = compile_graph(&gs_w, &doc_w)?;

    for orient in [CartesianOrientation::Vertical, CartesianOrientation::Horizontal] {
        let (doc, gs) = build_estimation_graph("g-pc", &ds_const, Some(&rs_const), orient, EstimationEffectSize::MeanDifference, boot_spec);
        let sc = compile_graph(&gs, &doc)?;
        assert_eq!(count_half_violins(&sc), 0, "constant paired/{orient:?}: must suppress bootstrap density");
        assert_eq!(count_effect_whiskers(&sc, orient), 0, "constant paired/{orient:?}: must omit CI whisker");
        assert!(
            sc.warnings.iter().any(|w| w.code == "estimation_plot_ci_unavailable"),
            "constant paired/{orient:?}: expected estimation_plot_ci_unavailable warning, got {:?}",
            sc.warnings
        );
    }

    // Case 2: n=2 exact PairedSignTest (exact CI unavailable; point estimate still finite).
    let ds_n2 = two_col_sheet("est-sign-n2", ColumnDesignHint::PairedRepeatedMeasures, "Pre", &[1.0, 2.0], "Post", &[3.0, 5.0]);
    let rs_n2 = run_two_group("res-sign-n2", &ds_n2, TwoGroupMethod::PairedSignTest, conf, None);
    for orient in [CartesianOrientation::Vertical, CartesianOrientation::Horizontal] {
        let (doc, gs) = build_estimation_graph("g-sn2", &ds_n2, Some(&rs_n2), orient, EstimationEffectSize::MeanDifference, boot_spec);
        let sc = compile_graph(&gs, &doc)?;
        assert_eq!(count_half_violins(&sc), 0, "sign n=2/{orient:?}: must suppress bootstrap density");
        assert_eq!(count_effect_whiskers(&sc, orient), 0, "sign n=2/{orient:?}: must omit CI whisker");
        assert!(
            sc.warnings.iter().any(|w| w.code == "estimation_plot_ci_unavailable"),
            "sign n=2/{orient:?}: expected estimation_plot_ci_unavailable warning, got {:?}",
            sc.warnings
        );
    }
    Ok(())
}

#[test]
fn explicit_linked_bootstrap_still_renders_matching_half_violin_on_both_layouts() -> TestResult {
    let conf = ConfidenceLevel::DEFAULT_95;
    let boot_spec = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 42 };
    let a = [10.0, 12.0, 11.0, 14.0, 13.0, 15.0];
    let b = [14.0, 15.5, 16.0, 18.0, 17.5, 19.0];

    for (tag, hint, method) in [
        ("unpaired", ColumnDesignHint::UnpairedReplicates, TwoGroupMethod::UnpairedT),
        ("paired", ColumnDesignHint::PairedRepeatedMeasures, TwoGroupMethod::PairedT),
    ] {
        let ds = two_col_sheet(&format!("est-boot-ok-{tag}"), hint, "Ctrl", &a, "Tx", &b);
        let rs = run_two_group(&format!("res-boot-ok-{tag}"), &ds, method, conf, Some(boot_spec));
        assert!(!rs.bootstrap_distributions.is_empty(), "{tag}: expected stored bootstrap distribution");

        for orient in [CartesianOrientation::Vertical, CartesianOrientation::Horizontal] {
            let (doc, gs) = build_estimation_graph(&format!("g-boot-{tag}"), &ds, Some(&rs), orient, EstimationEffectSize::MeanDifference, boot_spec);
            let sc = compile_graph(&gs, &doc)?;
            assert_eq!(count_half_violins(&sc), 1, "{tag}/{orient:?}: explicit linked bootstrap must render 1 half-violin");
            assert_eq!(count_effect_whiskers(&sc, orient), 1, "{tag}/{orient:?}: explicit linked bootstrap must render CI whisker");
        }
    }
    Ok(())
}

#[test]
fn asymmetric_paired_variance_controls_keep_distinct_parametric_cis() -> TestResult {
    // Example b asymmetric-variance controls (feeding forward into R38.15 / R38.37):
    // Both drugs share Control = [5, 8, 11, 14, 17, 20], means +2.5 and +4.5,
    // paired-difference variances 0.3 and 9.5 (SEs sqrt(0.3/6) and sqrt(9.5/6), df = 5).
    let conf = ConfidenceLevel::DEFAULT_95;
    let boot_spec = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 11 };
    let ctrl = [5.0, 8.0, 11.0, 14.0, 17.0, 20.0];
    let drug1 = [7.0, 11.0, 13.0, 17.0, 19.0, 23.0]; // diff: [2, 3, 2, 3, 2, 3], mean 2.5, var 0.3
    let drug2 = [6.0, 15.0, 14.0, 19.0, 19.0, 29.0]; // diff: [1, 7, 3, 5, 2, 9], mean 4.5, var 9.5

    let widths: Vec<f64> = [("drug1", &drug1[..], 2.5_f64, 0.3_f64), ("drug2", &drug2[..], 4.5_f64, 9.5_f64)]
        .into_iter()
        .map(|(tag, drug, expected_mean, expected_var)| {
            let ds = two_col_sheet(&format!("est-asym-{tag}"), ColumnDesignHint::PairedRepeatedMeasures, "Control", &ctrl, tag, drug);
            let rs = run_two_group(&format!("res-asym-{tag}"), &ds, TwoGroupMethod::PairedT, conf, None);
            let ref_res = paired_t_test(&ctrl, drug, true, conf).expect("paired t");
            assert!((ref_res.mean_of_differences + expected_mean).abs() < 1e-12);
            assert!((ref_res.sem_of_differences - (expected_var / 6.0).sqrt()).abs() < 1e-12);

            let (doc, gs) = build_estimation_graph(
                &format!("g-asym-{tag}"),
                &ds,
                Some(&rs),
                CartesianOrientation::Horizontal,
                EstimationEffectSize::MeanDifference,
                boot_spec,
            );
            let sc = compile_graph(&gs, &doc).expect("compile");
            assert_eq!(count_half_violins(&sc), 0, "{tag}: no bootstrap violin on linked paired t");
            let (lo, hi) = extract_cumming_horizontal_ci(&sc).expect("horizontal CI");
            assert!(
                (lo - ref_res.ci.0).abs() <= 0.3 && (hi - ref_res.ci.1).abs() <= 0.3,
                "{tag}: plotted CI ({lo:.3}, {hi:.3}) must match paired t CI ({:.3}, {:.3})",
                ref_res.ci.0,
                ref_res.ci.1
            );
            hi - lo
        })
        .collect();

    assert!(widths[1] > widths[0] * 4.0, "Drug 2 CI width ({:.3}) must vastly exceed Drug 1 ({:.3})", widths[1], widths[0]);
    Ok(())
}

// ============================================================================
// R38.15 — Blocked contrasts resolved from a linked OneWayAnova result
// (Workflow 4 reusable fixtures shared downstream with R38.37)
// ============================================================================

/// Canonical Workflow 4 balanced 6-day dish dataset (`Control`, `Drug 1`, `Drug 2`),
/// yielding within-day mean differences `+2.5` and `+4.5` relative to Control.
pub fn workflow4_balanced_blocked_sheet(id: &str, row_order: &[usize], drug1_shift: f64, swap_drug1_rows: Option<(usize, usize)>) -> DataSheet {
    let day_ids = ["Day 1", "Day 2", "Day 3", "Day 4", "Day 5", "Day 6"];
    let ctrl = [5.0, 8.0, 11.0, 14.0, 17.0, 20.0];
    let mut d1 = [7.0, 11.0, 13.0, 17.0, 19.0, 23.0]; // diffs: [2, 3, 2, 3, 2, 3], mean = +2.5
    let d2 = [9.0, 13.0, 15.0, 19.0, 21.0, 25.0]; // diffs: [4, 5, 4, 5, 4, 5], mean = +4.5
    if let Some((i, j)) = swap_drug1_rows {
        d1.swap(i, j);
    }
    build_blocked_sheet(id, &day_ids, [&ctrl, &d1, &d2], row_order, drug1_shift, None)
}

/// Canonical Workflow 4 asymmetric-variance 6-day dish dataset (`Control`, `Drug 1`, `Drug 2`):
/// Control `[5, 8, 11, 14, 17, 20]`, Drug 1 diffs `[2, 3, 2, 3, 2, 3]` (var `0.3`),
/// Drug 2 diffs `[1, 7, 3, 5, 2, 9]` (var `9.5`), with optional excluded `(col, day_idx)`.
pub fn workflow4_asymmetric_blocked_sheet(id: &str, row_order: &[usize], exclude: Option<(usize, usize)>) -> DataSheet {
    let day_ids = ["Day 1", "Day 2", "Day 3", "Day 4", "Day 5", "Day 6"];
    let ctrl = [5.0, 8.0, 11.0, 14.0, 17.0, 20.0];
    let d1 = [7.0, 11.0, 13.0, 17.0, 19.0, 23.0]; // diffs: [2, 3, 2, 3, 2, 3], mean 2.5, var 0.3
    let d2 = [6.0, 15.0, 14.0, 19.0, 19.0, 29.0]; // diffs: [1, 7, 3, 5, 2, 9], mean 4.5, var 9.5
    build_blocked_sheet(id, &day_ids, [&ctrl, &d1, &d2], row_order, 0.0, exclude)
}

fn build_blocked_sheet(
    id: &str,
    day_ids: &[&str; 6],
    series: [&[f64; 6]; 3],
    row_order: &[usize],
    drug1_shift: f64,
    exclude: Option<(usize, usize)>,
) -> DataSheet {
    let [ctrl, d1, d2] = series;
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 6).expect("column table");
    col.data_sets[0].title = String::from("Control");
    col.data_sets[1].title = String::from("Drug 1");
    col.data_sets[2].title = String::from("Drug 2");
    col.row_titles = row_order.iter().map(|&idx| String::from(day_ids[idx])).collect();
    for (r, &day_idx) in row_order.iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(ctrl[day_idx]);
        col.data_sets[1].cells[r][0] = Cell::number(d1[day_idx] + drug1_shift);
        col.data_sets[2].cells[r][0] = Cell::number(d2[day_idx]);
        if let Some((exc_col, exc_day)) = exclude
            && exc_day == day_idx
        {
            col.data_sets[exc_col].cells[r][0].excluded = true;
        }
    }
    DataSheet::new(SheetId::new(id), "Workflow 4 Blocked Dishes", TableArchetype::Column(col)).expect("data sheet")
}

fn run_rm_one_way_control(id: &str, ds: &DataSheet, method: curvebook_doc::MultiplicityMethod, mixed_effects_reml: bool) -> ResultSheet {
    let spec = AnalysisSpec::new(
        SheetId::new(id),
        ds.id.clone(),
        AnalysisKind::OneWayAnova(curvebook_doc::OneWayAnovaSpec {
            method: curvebook_doc::OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            mixed_effects_reml,
            fit_reml_on_missing: mixed_effects_reml,
            multiplicity: curvebook_doc::MultiplicitySpec {
                method,
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: (method != curvebook_doc::MultiplicityMethod::None).then_some(0),
                selected_pairs: None,
            },
            ..Default::default()
        }),
    )
    .expect("spec");
    curvebook_stats::run_analysis(ds, &spec).expect("run blocked analysis")
}

fn extract_horizontal_effect_axis_title(scene: &curvebook_chart::ChartScene) -> Option<String> {
    scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Text(t) if t.rich.plain_text().contains("difference") => Some(t.rich.plain_text()),
        _ => None,
    })
}

fn extract_all_horizontal_cis(scene: &curvebook_chart::ChartScene) -> Vec<(f64, f64)> {
    let Some(clip) = scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Path { path, stroke: Some(st), clip: Some(clip), .. } if st.color == Rgba8::BLACK && (st.width_pt - 2.0).abs() < 0.05 => {
            matches!(path.commands.as_slice(), [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)] if (p0.y - p1.y).abs() < 1e-6 && (p1.x - p0.x).abs() > 1.0)
                .then_some(*clip)
        }
        _ => None,
    }) else {
        return Vec::new();
    };
    let mut ticks: Vec<(f64, f64)> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) if t.rotation_deg == 0.0 && t.anchor_pt.x >= clip.x - 10.0 && t.anchor_pt.x <= clip.right() + 10.0 => {
                let raw = t.rich.plain_text().replace('\u{2212}', "-");
                let v: f64 = raw.trim().parse().ok()?;
                Some((v, t.anchor_pt.x))
            }
            _ => None,
        })
        .collect();
    ticks.sort_by(|a, b| a.1.total_cmp(&b.1));
    let (Some(&(v0, x0)), Some(&(v1, x1))) = (ticks.first(), ticks.last()) else {
        return Vec::new();
    };
    let inv = |x: f64| v0 + (x - x0) * (v1 - v0) / (x1 - x0);
    let mut cis: Vec<(f64, (f64, f64))> = scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, stroke: Some(st), .. } if st.color == Rgba8::BLACK && (st.width_pt - 2.0).abs() < 0.05 => {
                match path.commands.as_slice() {
                    [PathCmd::MoveTo(p0), PathCmd::LineTo(p1)] if (p0.y - p1.y).abs() < 1e-6 && (p1.x - p0.x).abs() > 1.0 => {
                        Some((p0.y, (inv(p0.x.min(p1.x)), inv(p0.x.max(p1.x)))))
                    }
                    _ => None,
                }
            }
            _ => None,
        })
        .collect();
    cis.sort_by(|a, b| a.0.total_cmp(&b.0));
    cis.into_iter().map(|(_, ci)| ci).collect()
}

fn paired_slope_segment_count(scene: &curvebook_chart::ChartScene) -> usize {
    scene
        .primitives
        .iter()
        .filter(|p| {
            matches!(
                p,
                ScenePrimitive::Path { stroke: Some(st), path, .. }
                    if st.color == Rgba8::rgba(95, 105, 118, 155) && (st.width_pt - 0.85).abs() < 0.05 && path.commands.len() == 2
            )
        })
        .count()
}

#[test]
fn blocked_linked_contrasts_bind_estimates_intervals_and_coverage_independently() -> TestResult {
    let boot = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 7 };
    let order_base = [0, 1, 2, 3, 4, 5];
    let order_shuffled = [3, 0, 5, 2, 4, 1];

    // 1. Balanced Workflow 4: +2.5 and +4.5 with Dunnett simultaneous CI, Fisher's LSD marginal CI,
    //    Holm omitted CI, and None missing contrast (no bootstrap fallback).
    let ds = workflow4_balanced_blocked_sheet("wf4-bal", &order_base, 0.0, None);
    let rs_dun = run_rm_one_way_control("r-wf4-dun", &ds, curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 }, false);
    assert_eq!(rs_dun.pairwise_comparisons.len(), 2);
    let d1_rec = rs_dun.pairwise_comparisons.iter().find(|r| r.group_a == 1 && r.group_b == 0).ok_or("missing d1")?;
    let d2_rec = rs_dun.pairwise_comparisons.iter().find(|r| r.group_a == 2 && r.group_b == 0).ok_or("missing d2")?;
    assert!((d1_rec.estimate_diff.ok_or("d1 est")? - 2.5).abs() < 1e-12);
    assert!((d2_rec.estimate_diff.ok_or("d2 est")? - 4.5).abs() < 1e-12);
    assert_eq!(d1_rec.ci_coverage, Some(curvebook_doc::IntervalCoverage::Simultaneous));
    assert!(d1_rec.interval().is_some() && d2_rec.interval().is_some());
    assert!(d1_rec.standard_error.is_some());

    let (doc_dun, gs_dun) =
        build_estimation_graph("g-wf4-dun", &ds, Some(&rs_dun), CartesianOrientation::Horizontal, EstimationEffectSize::MeanDifference, boot);
    let sc_dun = compile_graph(&gs_dun, &doc_dun)?;
    assert_eq!(count_half_violins(&sc_dun), 0, "linked blocked result must suppress bootstrap density");
    assert_eq!(count_effect_whiskers(&sc_dun, CartesianOrientation::Horizontal), 2);
    assert!(extract_horizontal_effect_axis_title(&sc_dun).is_some_and(|t| t.contains("[simultaneous CI]")));
    let plotted_cis = extract_all_horizontal_cis(&sc_dun);
    assert_eq!(plotted_cis.len(), 2);
    let (e1_lo, e1_hi) = d1_rec.interval().ok_or("d1 ci")?;
    let (e2_lo, e2_hi) = d2_rec.interval().ok_or("d2 ci")?;
    assert!(
        plotted_cis.iter().any(|&(lo, hi)| (lo - e1_lo).abs() <= 0.15 && (hi - e1_hi).abs() <= 0.15),
        "Drug 1 CI ({e1_lo:.3}, {e1_hi:.3}) missing from {plotted_cis:?}"
    );
    assert!(
        plotted_cis.iter().any(|&(lo, hi)| (lo - e2_lo).abs() <= 0.15 && (hi - e2_hi).abs() <= 0.15),
        "Drug 2 CI ({e2_lo:.3}, {e2_hi:.3}) missing from {plotted_cis:?}"
    );

    // Marginal CI coverage (Fisher's LSD).
    let rs_lsd = run_rm_one_way_control("r-wf4-lsd", &ds, curvebook_doc::MultiplicityMethod::FisherLsd, false);
    assert_eq!(rs_lsd.pairwise_comparisons[0].ci_coverage, Some(curvebook_doc::IntervalCoverage::Marginal));
    let (doc_lsd, gs_lsd) =
        build_estimation_graph("g-wf4-lsd", &ds, Some(&rs_lsd), CartesianOrientation::Horizontal, EstimationEffectSize::MeanDifference, boot);
    let sc_lsd = compile_graph(&gs_lsd, &doc_lsd)?;
    assert!(extract_horizontal_effect_axis_title(&sc_lsd).is_some_and(|t| t.contains("[marginal CI]")));

    // Omitted CI coverage (Holm-Sidak): zero CI whiskers, explicit unavailable warning.
    let rs_holm = run_rm_one_way_control("r-wf4-holm", &ds, curvebook_doc::MultiplicityMethod::HolmSidak, false);
    assert_eq!(rs_holm.pairwise_comparisons[0].ci_coverage, Some(curvebook_doc::IntervalCoverage::Omitted));
    assert!(rs_holm.pairwise_comparisons[0].interval().is_none());
    let (doc_holm, gs_holm) =
        build_estimation_graph("g-wf4-holm", &ds, Some(&rs_holm), CartesianOrientation::Horizontal, EstimationEffectSize::MeanDifference, boot);
    let sc_holm = compile_graph(&gs_holm, &doc_holm)?;
    assert_eq!(count_half_violins(&sc_holm), 0);
    assert_eq!(count_effect_whiskers(&sc_holm, CartesianOrientation::Horizontal), 0);
    assert!(sc_holm.warnings.iter().any(|w| w.code == "estimation_plot_ci_unavailable"));
    assert!(extract_horizontal_effect_axis_title(&sc_holm).is_some_and(|t| t.contains("[CI omitted]")));

    // None multiplicity: missing contrasts emit explicit warning without falling back to bootstrap.
    let rs_none = run_rm_one_way_control("r-wf4-none", &ds, curvebook_doc::MultiplicityMethod::None, false);
    let (doc_none, gs_none) =
        build_estimation_graph("g-wf4-none", &ds, Some(&rs_none), CartesianOrientation::Horizontal, EstimationEffectSize::MeanDifference, boot);
    let sc_none = compile_graph(&gs_none, &doc_none)?;
    assert_eq!(count_half_violins(&sc_none), 0);
    assert!(sc_none.warnings.iter().any(|w| w.code == "estimation_linked_contrast_missing"));

    // 2. Identifier-preserving shuffle preserves estimates, CIs, and paired trajectory count.
    let ds_shuf = workflow4_balanced_blocked_sheet("wf4-shuf", &order_shuffled, 0.0, None);
    let rs_shuf = run_rm_one_way_control("r-wf4-shuf", &ds_shuf, curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 }, false);
    let (doc_shuf, gs_shuf) =
        build_estimation_graph("g-wf4-shuf", &ds_shuf, Some(&rs_shuf), CartesianOrientation::Horizontal, EstimationEffectSize::MeanDifference, boot);
    let sc_shuf = compile_graph(&gs_shuf, &doc_shuf)?;
    assert_eq!(paired_slope_segment_count(&sc_shuf), paired_slope_segment_count(&sc_dun));
    for (a, b) in rs_dun.pairwise_comparisons.iter().zip(&rs_shuf.pairwise_comparisons) {
        assert!((a.estimate_diff.ok_or("a")? - b.estimate_diff.ok_or("b")?).abs() < 1e-12);
        assert_eq!(a.interval().map(|(lo, hi)| (lo.round(), hi.round())), b.interval().map(|(lo, hi)| (lo.round(), hi.round())));
    }

    // 3. Swapping two unequal Drug 1 day assignments keeps mean diffs (+2.5, +4.5) while changing paired paths.
    let ds_swap = workflow4_balanced_blocked_sheet("wf4-swap", &order_base, 0.0, Some((0, 1)));
    let rs_swap = run_rm_one_way_control("r-wf4-swap", &ds_swap, curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 }, false);
    assert!((rs_swap.pairwise_comparisons[0].estimate_diff.ok_or("swap d1")? - 2.5).abs() < 1e-12);
    assert!((rs_swap.pairwise_comparisons[1].estimate_diff.ok_or("swap d2")? - 4.5).abs() < 1e-12);
    let (doc_swap, gs_swap) =
        build_estimation_graph("g-wf4-swap", &ds_swap, Some(&rs_swap), CartesianOrientation::Horizontal, EstimationEffectSize::MeanDifference, boot);
    let sc_swap = compile_graph(&gs_swap, &doc_swap)?;
    assert_ne!(sc_swap.primitives, sc_dun.primitives, "day swap must change paired trajectories / intervals");

    // 4. Shifting every Drug 1 value by +1.0 moves Drug 1 contrast to +3.5 while keeping Drug 2 fixed at +4.5.
    let ds_shift = workflow4_balanced_blocked_sheet("wf4-shift", &order_base, 1.0, None);
    let rs_shift = run_rm_one_way_control("r-wf4-shift", &ds_shift, curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 }, false);
    assert!((rs_shift.pairwise_comparisons[0].estimate_diff.ok_or("shift d1")? - 3.5).abs() < 1e-12);
    assert!((rs_shift.pairwise_comparisons[1].estimate_diff.ok_or("shift d2")? - 4.5).abs() < 1e-12);
    Ok(())
}

#[test]
fn blocked_complete_five_blocks_vs_reml_17_dishes_and_asymmetric_fixture() -> TestResult {
    let boot = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 13 };
    let order_base = [0, 1, 2, 3, 4, 5];
    let order_shuffled = [4, 2, 5, 0, 3, 1];

    // Exclude Day-6 Drug 2 dish (col 2, day index 5).
    let ds_asym = workflow4_asymmetric_blocked_sheet("wf4-asym", &order_base, Some((2, 5)));
    let ds_asym_shuf = workflow4_asymmetric_blocked_sheet("wf4-asym-shuf", &order_shuffled, Some((2, 5)));

    // Complete-block (listwise): 5 complete blocks.
    let rs_cb = run_rm_one_way_control("r-asym-cb", &ds_asym, curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 }, false);
    let rs_cb_shuf = run_rm_one_way_control("r-asym-cb-s", &ds_asym_shuf, curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 }, false);
    assert_eq!(rs_cb.observation_accounting.as_ref().map(|a| a.analyzed), Some(5));
    assert_eq!(rs_cb_shuf.observation_accounting.as_ref().map(|a| a.analyzed), Some(5));

    // Mixed-effects REML: retains all 17 available dishes across 6 days.
    let rs_reml = run_rm_one_way_control("r-asym-reml", &ds_asym, curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 }, true);
    let rs_reml_shuf = run_rm_one_way_control("r-asym-reml-s", &ds_asym_shuf, curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 }, true);
    assert_eq!(rs_reml.observation_accounting.as_ref().map(|a| a.analyzed), Some(17));
    assert_eq!(rs_reml_shuf.observation_accounting.as_ref().map(|a| a.analyzed), Some(17));

    // Estimates and intervals remain invariant under identifier-preserving day reordering and differ
    // between complete-block (5 blocks) and mixed-effects REML (17 dishes).
    for (rs, rs_s, tag, tol) in [(&rs_cb, &rs_cb_shuf, "complete-block", 1e-12), (&rs_reml, &rs_reml_shuf, "REML", 1e-7)] {
        for (a, b) in rs.pairwise_comparisons.iter().zip(&rs_s.pairwise_comparisons) {
            let (ae, be) = (a.estimate_diff.ok_or("a")?, b.estimate_diff.ok_or("b")?);
            assert!((ae - be).abs() < tol, "{tag}: estimate shifted under reorder: {ae} vs {be}");
            let (alo, ahi) = a.interval().ok_or("a ci")?;
            let (blo, bhi) = b.interval().ok_or("b ci")?;
            assert!((alo - blo).abs() < tol && (ahi - bhi).abs() < tol, "{tag}: CI shifted under reorder: ({alo}, {ahi}) vs ({blo}, {bhi})");
        }
    }
    let cb_d1 = rs_cb.pairwise_comparisons[0].estimate_diff.ok_or("cb d1")?;
    let reml_d1 = rs_reml.pairwise_comparisons[0].estimate_diff.ok_or("reml d1")?;
    // Day 6 Drug 1 diff is 3.0; dropping Day 6 shifts complete-block Drug 1 mean to 2.4 while REML retains Day 6 (+2.5).
    assert!((cb_d1 - 2.4).abs() < 1e-12, "complete-block Drug 1={cb_d1}");
    assert!((reml_d1 - 2.5).abs() < 1e-2, "REML Drug 1={reml_d1}");

    // Linked estimation graphs bind each producer's own interval and render 11 slope segments
    // (Days 1-5 have 2 segments each + Day 6 retains Control->Drug 1 = 11 total segments).
    let (doc_cb, gs_cb) =
        build_estimation_graph("g-asym-cb", &ds_asym, Some(&rs_cb), CartesianOrientation::Horizontal, EstimationEffectSize::MeanDifference, boot);
    let sc_cb = compile_graph(&gs_cb, &doc_cb)?;
    assert_eq!(paired_slope_segment_count(&sc_cb), 11);
    assert_eq!(count_half_violins(&sc_cb), 0);

    let (doc_reml, gs_reml) =
        build_estimation_graph("g-asym-reml", &ds_asym, Some(&rs_reml), CartesianOrientation::Horizontal, EstimationEffectSize::MeanDifference, boot);
    let sc_reml = compile_graph(&gs_reml, &doc_reml)?;
    assert_eq!(paired_slope_segment_count(&sc_reml), 11);
    assert_eq!(count_half_violins(&sc_reml), 0);

    // Separate paired t-test controls retain 6 pairs for Drug 1 (SE = sqrt(0.3/6)) and 5 pairs for Drug 2.
    let ctrl = [5.0, 8.0, 11.0, 14.0, 17.0, 20.0];
    let d1 = [7.0, 11.0, 13.0, 17.0, 19.0, 23.0];
    let d2_5 = [6.0, 15.0, 14.0, 19.0, 19.0];
    let t_d1 = paired_t_test(&d1, &ctrl, true, ConfidenceLevel::DEFAULT_95)?;
    let t_d2 = paired_t_test(&d2_5, &ctrl[..5], true, ConfidenceLevel::DEFAULT_95)?;
    assert!((t_d1.sem_of_differences - (0.3_f64 / 6.0).sqrt()).abs() < 1e-12);
    assert_eq!(t_d1.n_pairs, 6);
    assert_eq!(t_d2.n_pairs, 5);
    assert!(t_d2.ci.1 - t_d2.ci.0 > (t_d1.ci.1 - t_d1.ci.0) * 3.0);
    Ok(())
}

#[test]
fn rank_based_linked_anova_titles_mean_rank_difference_and_respects_effect_size() -> TestResult {
    use curvebook_doc::{MultiplicityMethod, MultiplicitySpec, OneWayAnovaSpec, OneWayMethod};
    use curvebook_stats::anova::run_one_way_anova;

    let boot = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 29 };
    let order = [0, 1, 2, 3, 4, 5];
    let ds = workflow4_asymmetric_blocked_sheet("wf4-rank-eff", &order, None);

    // 1. Kruskal-Wallis Dunn & Friedman title effect axis "Mean rank difference" (not "Mean difference").
    for (tag, method, mult) in [
        ("kw", OneWayMethod::KruskalWallis, MultiplicityMethod::Dunnett { control_column: 0 }),
        ("fried", OneWayMethod::Friedman, MultiplicityMethod::Dunnett { control_column: 0 }),
    ] {
        let cfg = OneWayAnovaSpec {
            method,
            multiplicity: MultiplicitySpec {
                method: mult,
                control_column: Some(0),
                report_confidence_intervals: true,
                ..MultiplicitySpec::default()
            },
            ..OneWayAnovaSpec::default()
        };
        let spec = AnalysisSpec::new(SheetId::new(format!("r-{tag}")), ds.id.clone(), AnalysisKind::OneWayAnova(cfg.clone()))?;
        let rs = run_one_way_anova(&ds, &spec, &cfg)?;
        let (doc, gs) =
            build_estimation_graph(&format!("g-{tag}"), &ds, Some(&rs), CartesianOrientation::Vertical, EstimationEffectSize::MeanDifference, boot);
        let sc = compile_graph(&gs, &doc)?;
        let texts = super::common::scene_texts(&sc);
        assert!(texts.iter().any(|t| t.contains("Mean rank difference")), "{tag}: expected 'Mean rank difference' in {texts:?}");
        assert!(!texts.iter().any(|t| t.starts_with("Mean difference")), "{tag}: must not say 'Mean difference': {texts:?}");
    }

    // 2. Requesting HedgesG / MedianDifference / CliffsDelta on a linked OneWayAnova computes the chosen
    // effect instead of mislabeling the ANOVA's raw mean difference or clamping to ±1.05.
    let rs_rm = run_rm_one_way_control("r-eff-rm", &ds, MultiplicityMethod::Dunnett { control_column: 0 }, false);
    for (eff, expect_label) in [
        (EstimationEffectSize::HedgesG, "Hedges' g"),
        (EstimationEffectSize::MedianDifference, "median difference"),
        (EstimationEffectSize::CliffsDelta, "median difference"), // paired CliffsDelta falls back to paired median diff
    ] {
        let (doc, gs) = build_estimation_graph("g-eff-rm", &ds, Some(&rs_rm), CartesianOrientation::Vertical, eff, boot);
        let sc = compile_graph(&gs, &doc)?;
        let texts = super::common::scene_texts(&sc);
        assert!(
            texts.iter().any(|t| t.to_ascii_lowercase().contains(&expect_label.to_ascii_lowercase())),
            "{eff:?}: expected '{expect_label}' in {texts:?}"
        );
        assert!(!texts.iter().any(|t| t.contains("Mean difference")), "{eff:?}: must not label as Mean difference: {texts:?}");
    }
    Ok(())
}

// ============================================================================
// R38.37 — Paired & independent estimation plots, direction reversal,
// R39.8 ID-matched pairs, median vs Hodges-Lehmann, and asymmetric fixture
// ============================================================================

fn extract_vertical_effect_axis_title(scene: &curvebook_chart::ChartScene) -> Option<String> {
    scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Text(t) if (t.rotation_deg - 90.0).abs() < 1e-6 => Some(t.rich.plain_text()),
        _ => None,
    })
}

fn extract_vertical_delta_label(scene: &curvebook_chart::ChartScene) -> Option<String> {
    scene.primitives.iter().find_map(|p| match p {
        ScenePrimitive::Text(t)
            if t.rotation_deg == 0.0 && (t.rich.plain_text().starts_with('\u{0394}') || t.rich.plain_text().starts_with("Ratio =")) =>
        {
            Some(t.rich.plain_text())
        }
        _ => None,
    })
}

fn parse_label_estimate(lbl: &str) -> Option<f64> {
    let after_eq = lbl.split('=').nth(1)?.trim();
    let num_tok = after_eq.split_whitespace().next()?.replace('\u{2212}', "-");
    num_tok.parse::<f64>().ok()
}

fn mv_paired_subject_sheet(id: &str, rows: &[(&str, &str, Option<f64>)]) -> DataSheet {
    use curvebook_doc::{LevelOrderKind, LevelOrderSpec, MultipleVariablesTable, VariableRole};

    let mut mv = MultipleVariablesTable::new(3, rows.len()).expect("mv table");
    mv.variables[0].title = String::from("Subject");
    mv.variables[0].role = VariableRole::Label;
    mv.variables[1].title = String::from("Condition");
    mv.variables[1].role = VariableRole::Categorical;
    mv.variables[1].level_order =
        LevelOrderSpec { order: LevelOrderKind::Explicit(vec![String::from("Pre"), String::from("Post")]), reversed: false };
    mv.variables[2].title = String::from("Score");
    mv.variables[2].role = VariableRole::Continuous;
    for (r, &(subj, grp, val_opt)) in rows.iter().enumerate() {
        mv.variables[0].cells[r] = if subj.is_empty() { Cell::empty() } else { Cell::text(subj) };
        mv.variables[1].cells[r] = Cell::text(grp);
        mv.variables[2].cells[r] = val_opt.map_or_else(Cell::empty, Cell::number);
    }
    DataSheet::new(SheetId::new(id), "MV Paired", TableArchetype::MultipleVariables(mv)).expect("mv sheet")
}

fn run_two_group_with(id: &str, ds: &DataSheet, selected: Vec<usize>, tg: TwoGroupSpec, conf: ConfidenceLevel) -> ResultSheet {
    let mut spec = AnalysisSpec::new(SheetId::new(id), ds.id.clone(), AnalysisKind::TwoGroupComparison(tg)).expect("spec");
    spec.selected_data_sets = selected;
    spec.confidence_level = conf;
    curvebook_stats::run_analysis(ds, &spec).expect("run analysis")
}

#[test]
fn paired_and_independent_estimand_fidelity_and_direction_roundtrip() -> TestResult {
    use curvebook_doc::DifferenceDirection;

    let conf = ConfidenceLevel::DEFAULT_95;
    let boot = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 91 };
    let a = [4.0, 6.0, 5.0, 7.0, 8.0, 10.0];
    let b = [8.0, 11.0, 9.0, 15.0, 13.0, 22.0]; // skewed diffs so sample median != Hodges-Lehmann

    // 1. Distinguish Hodges-Lehmann (Mann-Whitney / Wilcoxon) from sample median difference.
    let ds_indep = two_col_sheet("r3837-indep", ColumnDesignHint::UnpairedReplicates, "Ctrl", &a, "Tx", &b);
    let ds_pair = two_col_sheet("r3837-pair", ColumnDesignHint::PairedRepeatedMeasures, "Pre", &a, "Post", &b);

    let rs_mw = run_two_group("res-r3837-mw", &ds_indep, TwoGroupMethod::MannWhitneyU, conf, None);
    let (doc_mw, gs_mw) =
        build_estimation_graph("g-mw", &ds_indep, Some(&rs_mw), CartesianOrientation::Vertical, EstimationEffectSize::MeanDifference, boot);
    let sc_mw = compile_graph(&gs_mw, &doc_mw)?;
    assert_eq!(count_half_violins(&sc_mw), 0, "Mann-Whitney must suppress cached bootstrap density");
    assert!(extract_vertical_effect_axis_title(&sc_mw).is_some_and(|t| t.contains("Hodges\u{2013}Lehmann")));
    let mw_est = parse_label_estimate(&extract_vertical_delta_label(&sc_mw).ok_or("mw delta")?).ok_or("mw num")?;
    let mw_ref = curvebook_stats::two_group::mann_whitney_u(&a, &b, true, conf)?;
    assert!((mw_est - mw_ref.hodges_lehmann_diff).abs() < 0.01, "MW est={mw_est}, HL={}", mw_ref.hodges_lehmann_diff);

    // Explicit MedianDifference override on Mann-Whitney renders sample median difference, not HL.
    let (doc_med, gs_med) =
        build_estimation_graph("g-med", &ds_indep, Some(&rs_mw), CartesianOrientation::Vertical, EstimationEffectSize::MedianDifference, boot);
    let sc_med = compile_graph(&gs_med, &doc_med)?;
    assert!(extract_vertical_effect_axis_title(&sc_med).is_some_and(|t| t.contains("Median difference")));

    let rs_wil = run_two_group("res-r3837-wil", &ds_pair, TwoGroupMethod::WilcoxonSignedRank, conf, None);
    let (doc_wil, gs_wil) =
        build_estimation_graph("g-wil", &ds_pair, Some(&rs_wil), CartesianOrientation::Vertical, EstimationEffectSize::MeanDifference, boot);
    let sc_wil = compile_graph(&gs_wil, &doc_wil)?;
    assert_eq!(count_half_violins(&sc_wil), 0, "Wilcoxon must suppress cached bootstrap density");
    assert!(extract_vertical_effect_axis_title(&sc_wil).is_some_and(|t| t.contains("Hodges\u{2013}Lehmann")));
    let wil_est = parse_label_estimate(&extract_vertical_delta_label(&sc_wil).ok_or("wil delta")?).ok_or("wil num")?;
    let wil_ref = curvebook_stats::two_group::wilcoxon_matched_pairs(&a, &b, true, conf, false)?;
    assert!((wil_est - wil_ref.hodges_lehmann_pseudomedian).abs() < 0.01);

    let rs_sign = run_two_group("res-r3837-sign", &ds_pair, TwoGroupMethod::PairedSignTest, conf, None);
    let (doc_sign, gs_sign) =
        build_estimation_graph("g-sign", &ds_pair, Some(&rs_sign), CartesianOrientation::Vertical, EstimationEffectSize::MeanDifference, boot);
    let sc_sign = compile_graph(&gs_sign, &doc_sign)?;
    assert!(extract_vertical_effect_axis_title(&sc_sign).is_some_and(|t| t.contains("Paired median difference")));
    let sign_est = parse_label_estimate(&extract_vertical_delta_label(&sc_sign).ok_or("sign delta")?).ok_or("sign num")?;
    assert!((sign_est - paired_sign_test(&a, &b, true, conf)?.median_difference).abs() < 0.01);

    // 2. Reverse subtraction direction once (sign flip / ratio reciprocal) and twice (round-trip invariance).
    for (tag, ds, g_a, g_b, method, is_ratio) in [
        ("welch", &ds_indep, "Ctrl", "Tx", TwoGroupMethod::WelchT, false),
        ("pooled", &ds_indep, "Ctrl", "Tx", TwoGroupMethod::UnpairedT, false),
        ("paired", &ds_pair, "Pre", "Post", TwoGroupMethod::PairedT, false),
        ("log_unpaired", &ds_indep, "Ctrl", "Tx", TwoGroupMethod::LognormalUnpairedT, true),
        ("log_welch", &ds_indep, "Ctrl", "Tx", TwoGroupMethod::LognormalWelchT, true),
        ("ratio_paired", &ds_pair, "Pre", "Post", TwoGroupMethod::RatioPairedT, true),
    ] {
        let mk_rs = |dir: DifferenceDirection| {
            run_two_group_with(
                &format!("res-dir-{tag}"),
                ds,
                vec![0, 1],
                TwoGroupSpec { method, difference_direction: Some(dir), ..TwoGroupSpec::default() },
                conf,
            )
        };
        let rs_fwd = mk_rs(DifferenceDirection::FirstMinusSecond);
        let rs_rev = mk_rs(DifferenceDirection::SecondMinusFirst);
        let rs_back = mk_rs(DifferenceDirection::FirstMinusSecond);

        for orient in [CartesianOrientation::Vertical, CartesianOrientation::Horizontal] {
            let (d0, g0) = build_estimation_graph("g0", ds, Some(&rs_fwd), orient, EstimationEffectSize::MeanDifference, boot);
            let (d1, g1) = build_estimation_graph("g1", ds, Some(&rs_rev), orient, EstimationEffectSize::MeanDifference, boot);
            let (d2, g2) = build_estimation_graph("g2", ds, Some(&rs_back), orient, EstimationEffectSize::MeanDifference, boot);
            let sc0 = compile_graph(&g0, &d0)?;
            let sc1 = compile_graph(&g1, &d1)?;
            let sc2 = compile_graph(&g2, &d2)?;

            assert_eq!(count_half_violins(&sc0), 0, "{tag}/{orient:?}: no bootstrap density");
            assert_eq!(count_half_violins(&sc1), 0, "{tag}/{orient:?}: no bootstrap density reversed");
            assert_eq!(sc0.primitives, sc2.primitives, "{tag}/{orient:?}: double direction reversal must round-trip identically");

            if orient == CartesianOrientation::Vertical {
                let lbl0 = extract_vertical_delta_label(&sc0).ok_or("e0")?;
                let lbl1 = extract_vertical_delta_label(&sc1).ok_or("e1")?;
                let e0 = parse_label_estimate(&lbl0).ok_or("p0")?;
                let e1 = parse_label_estimate(&lbl1).ok_or("p1")?;
                let (exp_fwd_tok, exp_rev_tok) = if is_ratio {
                    (format!("({g_a} / {g_b}"), format!("({g_b} / {g_a}"))
                } else {
                    (format!("({g_a} \u{2212} {g_b}"), format!("({g_b} \u{2212} {g_a}"))
                };
                assert!(lbl0.contains(&exp_fwd_tok), "{tag}: FirstMinusSecond label must contain '{exp_fwd_tok}', got '{lbl0}'");
                assert!(lbl1.contains(&exp_rev_tok), "{tag}: SecondMinusFirst label must contain '{exp_rev_tok}', got '{lbl1}'");
                if is_ratio {
                    assert!(e0 < 1.0 && e1 > 1.0, "{tag}: Ctrl/Tx must be <1 and Tx/Ctrl >1, got {e0} / {e1}");
                    assert!((e0 * e1 - 1.0).abs() < 0.02, "{tag}: ratio must reciprocate: {e0} * {e1}");
                } else {
                    assert!(e0 < 0.0 && e1 > 0.0, "{tag}: Ctrl-Tx must be <0 and Tx-Ctrl >0, got {e0} / {e1}");
                    assert!((e0 + e1).abs() < 0.02, "{tag}: diff must negate: {e0} + {e1}");
                }
            } else {
                let (lo0, hi0) = extract_cumming_horizontal_ci(&sc0).ok_or("h0")?;
                let (lo1, hi1) = extract_cumming_horizontal_ci(&sc1).ok_or("h1")?;
                if is_ratio {
                    assert!((lo0 * hi1 - 1.0).abs() < 0.15 && (hi0 * lo1 - 1.0).abs() < 0.15, "{tag}/H: ratio CI ({lo0},{hi0}) vs ({lo1},{hi1})");
                } else {
                    assert!((lo0 + hi1).abs() < 0.25 && (hi0 + lo1).abs() < 0.25, "{tag}/H: diff CI ({lo0},{hi0}) vs ({lo1},{hi1})");
                }
            }
        }
    }
    Ok(())
}

#[test]
<<<<<<< HEAD
fn rm_trajectory_breaks_across_missing_middle_condition() -> TestResult {
    let boot = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 31 };
    let order = [0, 1, 2, 3, 4, 5];
    // Exclude Day-6 Drug 1 dish (MIDDLE column 1, row 5), leaving Control (0) and Drug 2 (2).
    let ds = workflow4_asymmetric_blocked_sheet("wf4-mid-gap", &order, Some((1, 5)));
    let rs_reml = run_rm_one_way_control("r-mid-gap", &ds, curvebook_doc::MultiplicityMethod::Dunnett { control_column: 0 }, true);
    let (doc, gs) =
        build_estimation_graph("g-mid-gap", &ds, Some(&rs_reml), CartesianOrientation::Horizontal, EstimationEffectSize::MeanDifference, boot);
    let sc = compile_graph(&gs, &doc)?;
    // Days 1-5 each have 2 adjacent segments = 10 segments. Day 6 has ONLY col 0 and col 2,
    // so NO segment should bridge col 0 -> col 2 across the missing middle condition!
    assert_eq!(paired_slope_segment_count(&sc), 10, "expected 10 segments (no bridge across missing middle condition)");
=======
fn id_matched_mv_pairs_shuffle_partner_removal_and_duplicate_rejection() -> TestResult {
    let conf = ConfidenceLevel::DEFAULT_95;
    let boot = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 29 };

    // Long-format MV dataset where Pre and Post rows sit at disjoint indices (R39.8).
    let base_rows = [
        ("S1", "Pre", Some(5.0)),
        ("S2", "Pre", Some(8.0)),
        ("S3", "Pre", Some(11.0)),
        ("S4", "Pre", Some(14.0)),
        ("S5", "Pre", Some(17.0)),
        ("S1", "Post", Some(7.0)),  // diff +2
        ("S2", "Post", Some(12.0)), // diff +4
        ("S3", "Post", Some(13.0)), // diff +2
        ("S4", "Post", Some(18.0)), // diff +4
        ("S5", "Post", Some(20.0)), // diff +3 -> mean diff = +3.0
    ];
    let shuf_rows = [
        (" S4 ", "Post", Some(18.0)),
        ("S2", "Pre", Some(8.0)),
        ("S5", "Post", Some(20.0)),
        ("S1", "Pre", Some(5.0)),
        ("S3", "Post", Some(13.0)),
        ("S4", "Pre", Some(14.0)),
        ("S2", "Post", Some(12.0)),
        ("S5", "Pre", Some(17.0)),
        ("S3", "Pre", Some(11.0)),
        (" S1 ", "Post", Some(7.0)),
    ];
    let tg_id = TwoGroupSpec {
        method: TwoGroupMethod::PairedT,
        mv_group_column: Some(1),
        mv_response_column: Some(2),
        subject_variable: Some(0),
        ..TwoGroupSpec::default()
    };

    let ds_base = mv_paired_subject_sheet("mv-base", &base_rows);
    let ds_shuf = mv_paired_subject_sheet("mv-shuf", &shuf_rows);
    let rs_base = run_two_group_with("res-mv-base", &ds_base, vec![0, 1, 2], tg_id.clone(), conf);
    let rs_shuf = run_two_group_with("res-mv-shuf", &ds_shuf, vec![0, 1, 2], tg_id.clone(), conf);
    assert_eq!(rs_base.observation_accounting.as_ref().map(|a| a.analyzed), Some(5));
    assert_eq!(rs_shuf.observation_accounting.as_ref().map(|a| a.analyzed), Some(5));

    for orient in [CartesianOrientation::Vertical, CartesianOrientation::Horizontal] {
        let (d0, mut g0) = build_estimation_graph("g-mv-0", &ds_base, Some(&rs_base), orient, EstimationEffectSize::MeanDifference, boot);
        let (d1, mut g1) = build_estimation_graph("g-mv-1", &ds_shuf, Some(&rs_shuf), orient, EstimationEffectSize::MeanDifference, boot);
        g0.spec.estimation.comparison_mode = curvebook_doc::EstimationComparisonMode::PairedRepeated;
        g1.spec.estimation.comparison_mode = curvebook_doc::EstimationComparisonMode::PairedRepeated;
        let sc0 = compile_graph(&g0, &d0)?;
        let sc1 = compile_graph(&g1, &d1)?;
        assert_eq!(count_half_violins(&sc0), 0);
        assert_eq!(count_effect_whiskers(&sc0, orient), 1);
        assert_eq!(count_effect_whiskers(&sc1, orient), 1);
        if orient == CartesianOrientation::Vertical {
            let e0 = parse_label_estimate(&extract_vertical_delta_label(&sc0).ok_or("mv e0")?).ok_or("p0")?;
            let e1 = parse_label_estimate(&extract_vertical_delta_label(&sc1).ok_or("mv e1")?).ok_or("p1")?;
            assert!((e0 + 3.0).abs() < 0.01 && (e1 + 3.0).abs() < 0.01, "expected Pre - Post = -3.0, got {e0} / {e1}");
        } else {
            let (lo0, hi0) = extract_cumming_horizontal_ci(&sc0).ok_or("mv h0")?;
            let (lo1, hi1) = extract_cumming_horizontal_ci(&sc1).ok_or("mv h1")?;
            assert!((lo0 - lo1).abs() < 1e-6 && (hi0 - hi1).abs() < 1e-6, "shuffle changed CI: ({lo0},{hi0}) vs ({lo1},{hi1})");
            assert_eq!(paired_slope_segment_count(&sc0), 5);
            assert_eq!(paired_slope_segment_count(&sc1), 5);
        }
    }

    // Removing S5's Post partner + adding a blank-ID row must strictly omit both (4 complete pairs).
    let missing_rows = [
        ("S1", "Pre", Some(5.0)),
        ("S2", "Pre", Some(8.0)),
        ("S3", "Pre", Some(11.0)),
        ("S4", "Pre", Some(14.0)),
        ("S5", "Pre", Some(17.0)),
        ("", "Pre", Some(99.0)),
        ("S1", "Post", Some(7.0)),
        ("S2", "Post", Some(12.0)),
        ("S3", "Post", Some(13.0)),
        ("S4", "Post", Some(18.0)),
    ];
    let ds_miss = mv_paired_subject_sheet("mv-miss", &missing_rows);
    let rs_miss = run_two_group_with("res-mv-miss", &ds_miss, vec![0, 1, 2], tg_id.clone(), conf);
    assert_eq!(rs_miss.observation_accounting.as_ref().map(|a| a.analyzed), Some(4));
    for orient in [CartesianOrientation::Vertical, CartesianOrientation::Horizontal] {
        let (dm, mut gm) = build_estimation_graph("g-mv-m", &ds_miss, Some(&rs_miss), orient, EstimationEffectSize::MeanDifference, boot);
        gm.spec.estimation.comparison_mode = curvebook_doc::EstimationComparisonMode::PairedRepeated;
        let scm = compile_graph(&gm, &dm)?;
        assert!(
            scm.warnings.iter().any(|w| w.code == "unmatched_mv_paired_observations_omitted"),
            "{orient:?}: expected unmatched_mv_paired_observations_omitted, got {:?}",
            scm.warnings
        );
        if orient == CartesianOrientation::Horizontal {
            assert_eq!(paired_slope_segment_count(&scm), 4);
        }
    }

    // Duplicate active (subject_id, group) must be rejected without silent pairing.
    let dup_rows =
        [("S1", "Pre", Some(5.0)), ("S1", "Pre", Some(6.0)), ("S2", "Pre", Some(8.0)), ("S1", "Post", Some(7.0)), ("S2", "Post", Some(12.0))];
    let ds_dup = mv_paired_subject_sheet("mv-dup", &dup_rows);
    let mut dup_spec = AnalysisSpec::new(SheetId::new("res-mv-dup"), ds_dup.id.clone(), AnalysisKind::TwoGroupComparison(tg_id)).expect("spec");
    dup_spec.selected_data_sets = vec![0, 1, 2];
    assert!(curvebook_stats::run_analysis(&ds_dup, &dup_spec).is_err(), "duplicate (subject, group) must fail stats");
    let mut rs_dup_stub = ResultSheet::new(dup_spec).expect("rs");
    rs_dup_stub.status = ResultStatus::UpToDate;
    for orient in [CartesianOrientation::Vertical, CartesianOrientation::Horizontal] {
        let (dd, gd) = build_estimation_graph("g-mv-d", &ds_dup, Some(&rs_dup_stub), orient, EstimationEffectSize::MeanDifference, boot);
        let scd = compile_graph(&gd, &dd)?;
        assert!(
            scd.warnings.iter().any(|w| w.code == "duplicate_subject_group_entry"),
            "{orient:?}: expected duplicate_subject_group_entry, got {:?}",
            scd.warnings
        );
        assert_eq!(count_effect_whiskers(&scd, orient), 0);
    }
    Ok(())
}

#[test]
fn asymmetric_day_fixture_both_paired_results_keep_distinct_interval_widths() -> TestResult {
    let conf = ConfidenceLevel::DEFAULT_95;
    let boot = BootstrapCiSpec { method: BootstrapCiMethod::Percentile, resamples: 200, seed: 17 };
    let ds = workflow4_asymmetric_blocked_sheet("r3837-asym", &[0, 1, 2, 3, 4, 5], None);
    let ctrl = [5.0, 8.0, 11.0, 14.0, 17.0, 20.0];
    let drug1 = [7.0, 11.0, 13.0, 17.0, 19.0, 23.0];
    let drug2 = [6.0, 15.0, 14.0, 19.0, 19.0, 29.0];
    let ref1 = paired_t_test(&ctrl, &drug1, true, conf)?;
    let ref2 = paired_t_test(&ctrl, &drug2, true, conf)?;

    let rs1 = run_two_group_with("res-asym-p1", &ds, vec![0, 1], TwoGroupSpec { method: TwoGroupMethod::PairedT, ..Default::default() }, conf);
    let rs2 = run_two_group_with("res-asym-p2", &ds, vec![0, 2], TwoGroupSpec { method: TwoGroupMethod::PairedT, ..Default::default() }, conf);

    for orient in [CartesianOrientation::Vertical, CartesianOrientation::Horizontal] {
        let (d1, g1) = build_estimation_graph("g-ap1", &ds, Some(&rs1), orient, EstimationEffectSize::MeanDifference, boot);
        let (d2, g2) = build_estimation_graph("g-ap2", &ds, Some(&rs2), orient, EstimationEffectSize::MeanDifference, boot);
        let sc1 = compile_graph(&g1, &d1)?;
        let sc2 = compile_graph(&g2, &d2)?;
        assert_eq!(count_half_violins(&sc1), 0);
        assert_eq!(count_half_violins(&sc2), 0);
        if orient == CartesianOrientation::Vertical {
            let e1 = parse_label_estimate(&extract_vertical_delta_label(&sc1).ok_or("d1 lbl")?).ok_or("d1 num")?;
            let e2 = parse_label_estimate(&extract_vertical_delta_label(&sc2).ok_or("d2 lbl")?).ok_or("d2 num")?;
            assert!((e1 + 2.5).abs() < 0.01 && (e2 + 4.5).abs() < 0.01, "expected Control - Drug = -2.5 and -4.5, got {e1} and {e2}");
        } else {
            let (lo1, hi1) = extract_cumming_horizontal_ci(&sc1).ok_or("ci1")?;
            let (lo2, hi2) = extract_cumming_horizontal_ci(&sc2).ok_or("ci2")?;
            let (w1, w2) = (hi1 - lo1, hi2 - lo2);
            assert!(
                (lo1 - ref1.ci.0).abs() <= 0.3 && (hi1 - ref1.ci.1).abs() <= 0.3,
                "Drug 1 CI ({lo1:.3}, {hi1:.3}) != ({:.3}, {:.3})",
                ref1.ci.0,
                ref1.ci.1
            );
            assert!(
                (lo2 - ref2.ci.0).abs() <= 0.3 && (hi2 - ref2.ci.1).abs() <= 0.3,
                "Drug 2 CI ({lo2:.3}, {hi2:.3}) != ({:.3}, {:.3})",
                ref2.ci.0,
                ref2.ci.1
            );
            assert!(w2 > w1 * 4.0, "Drug 2 CI width ({w2:.3}) must exceed 4x Drug 1 ({w1:.3}) — swapped widths!");
        }
    }
>>>>>>> 98a0a7027 (Honor direction, subject-ID pairing, and estimands in linked estimation plots (R38.37))
    Ok(())
}
