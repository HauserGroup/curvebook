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
            TwoGroupMethod::UnpairedT => unpaired_t_test(&b, &a, true, conf90)?.ci,
            TwoGroupMethod::WelchT => welch_t_test(&b, &a, true, conf90)?.ci,
            TwoGroupMethod::PairedT => paired_t_test(&b, &a, true, conf90)?.ci,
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
            let ref_res = paired_t_test(drug, &ctrl, true, conf).expect("paired t");
            assert!((ref_res.mean_of_differences - expected_mean).abs() < 1e-12);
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
