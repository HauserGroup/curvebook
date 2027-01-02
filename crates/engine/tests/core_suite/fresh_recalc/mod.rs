//! Class-wide automated guard for `fresh-recalc` (`docs/audit/classes.md`).
//!
//! Rule: After any edit to data, exclusions, info constants, hooks, transforms, specs, or linked
//! external files, every live dependent result, graph, hook, and recalculation failure report
//! matches a fresh recalculation from scratch. Frozen results stay untouched and readable with a
//! stale indicator, clones never inherit frozen state, and refreshing an unchanged external link
//! is a no-op.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod dag_oracle;
mod frozen_and_clone;
mod links_and_hooks;
mod mutations_and_reports;

use crate::prelude::*;
use curvebook_chart::{ChartScene, ScenePrimitive, compile_graph};

/// Compare `session.document()` after incremental recalculation against a brand-new from-scratch
/// recalculation of the same document (with an empty fingerprint cache and all non-frozen,
/// non-imported `ResultSheet`s cleared and marked `Dirty`).
pub(super) fn assert_matches_fresh_recalc(session: &Session, label: &str) {
    let inc_doc = session.document();
    let mut fresh_doc = inc_doc.clone();
    for rs in &mut fresh_doc.result_sheets {
        if !rs.frozen && !rs.is_imported() && !matches!(rs.status, ResultStatus::Imported | ResultStatus::ImportedStale) {
            rs.clear_computed_outputs();
            rs.status = ResultStatus::Dirty;
        }
    }
    let mut fresh_session = Session::from_document(fresh_doc);
    fresh_session
        .execute("project.recalculate", json!({ "include_external_links": false }))
        .unwrap_or_else(|e| panic!("[{label}] fresh project.recalculate failed: {e}"));
    let fresh_doc = fresh_session.document();

    // 1. Every DataSheet archetype (including calculated variables and internal linked regions).
    assert_eq!(inc_doc.data_sheets.len(), fresh_doc.data_sheets.len(), "[{label}] data_sheets len mismatch");
    for (inc_ds, fr_ds) in inc_doc.data_sheets.iter().zip(&fresh_doc.data_sheets) {
        assert_eq!(inc_ds.id, fr_ds.id, "[{label}] data sheet id mismatch");
        assert_eq!(inc_ds.frozen, fr_ds.frozen, "[{label}] data sheet `{}` frozen flag mismatch", inc_ds.id);
        assert_eq!(inc_ds.archetype, fr_ds.archetype, "[{label}] data sheet `{}` archetype diverged from fresh recalc", inc_ds.id);
    }

    // 2. Every ResultSheet status, scalars, tabs, fitted curves, analyzable_data, checklist, bootstrap.
    assert_eq!(inc_doc.result_sheets.len(), fresh_doc.result_sheets.len(), "[{label}] result_sheets len mismatch");
    for (inc_rs, fr_rs) in inc_doc.result_sheets.iter().zip(&fresh_doc.result_sheets) {
        let rid = inc_rs.id.as_str();
        assert_eq!(inc_rs.id, fr_rs.id, "[{label}] result sheet id mismatch");
        assert_eq!(inc_rs.frozen, fr_rs.frozen, "[{label}] result `{rid}` frozen flag mismatch");
        assert_status_matches(&inc_rs.status, &fr_rs.status, label, rid);
        assert_scalars_match(&inc_rs.scalars, &fr_rs.scalars, label, rid);
        assert_eq!(inc_rs.tabs, fr_rs.tabs, "[{label}] result `{rid}` tabs diverged from fresh recalc");
        assert_eq!(inc_rs.fitted_curves.len(), fr_rs.fitted_curves.len(), "[{label}] result `{rid}` fitted_curves len diverged");
        for (idx, (ic, fc)) in inc_rs.fitted_curves.iter().zip(&fr_rs.fitted_curves).enumerate() {
            assert_eq!(ic.converged, fc.converged, "[{label}] result `{rid}` curve[{idx}] converged diverged");
            assert_eq!(ic.points.len(), fc.points.len(), "[{label}] result `{rid}` curve[{idx}] points len diverged");
            for (p_idx, (ip, fp)) in ic.points.iter().zip(&fc.points).enumerate() {
                assert!(
                    floats_close(ip.x, fp.x, 1e-9) && floats_close(ip.y, fp.y, 1e-9),
                    "[{label}] result `{rid}` curve[{idx}].points[{p_idx}] diverged: inc=({},{}) vs fresh=({},{})",
                    ip.x,
                    ip.y,
                    fp.x,
                    fp.y
                );
            }
        }
        assert_eq!(
            inc_rs.analyzable_data.as_ref().map(|d| &d.archetype),
            fr_rs.analyzable_data.as_ref().map(|d| &d.archetype),
            "[{label}] result `{rid}` analyzable_data diverged from fresh recalc"
        );
        assert_eq!(inc_rs.checklist, fr_rs.checklist, "[{label}] result `{rid}` checklist diverged from fresh recalc");
        assert_eq!(
            inc_rs.bootstrap_distributions, fr_rs.bootstrap_distributions,
            "[{label}] result `{rid}` bootstrap_distributions diverged from fresh recalc"
        );
    }

    // 3. Every GraphSheet compiled scene & warnings.
    assert_eq!(inc_doc.graph_sheets.len(), fresh_doc.graph_sheets.len(), "[{label}] graph_sheets len mismatch");
    for (inc_g, fr_g) in inc_doc.graph_sheets.iter().zip(&fresh_doc.graph_sheets) {
        let gid = inc_g.id.as_str();
        let inc_scene = compile_graph(inc_g, inc_doc).unwrap_or_else(|e| panic!("[{label}] compile_graph inc `{gid}` failed: {e}"));
        let fr_scene = compile_graph(fr_g, fresh_doc).unwrap_or_else(|e| panic!("[{label}] compile_graph fresh `{gid}` failed: {e}"));
        assert_eq!(inc_scene.warnings, fr_scene.warnings, "[{label}] graph `{gid}` warnings diverged from fresh recalc");
        assert_eq!(inc_scene.primitives, fr_scene.primitives, "[{label}] graph `{gid}` primitives diverged from fresh recalc");
    }
}

fn assert_status_matches(inc: &ResultStatus, fresh: &ResultStatus, label: &str, rid: &str) {
    match (inc, fresh) {
        (ResultStatus::UpToDate, ResultStatus::UpToDate)
        | (ResultStatus::Dirty, ResultStatus::Dirty)
        | (ResultStatus::FrozenStale, ResultStatus::FrozenStale)
        | (ResultStatus::Imported, ResultStatus::Imported)
        | (ResultStatus::ImportedStale, ResultStatus::ImportedStale) => {}
        (ResultStatus::Failed { code: c1, .. }, ResultStatus::Failed { code: c2, .. }) if c1 == c2 => {}
        _ => panic!("[{label}] result `{rid}` status diverged: inc={inc:?} vs fresh={fresh:?}"),
    }
}

fn assert_scalars_match(inc: &[ResultScalarEntry], fresh: &[ResultScalarEntry], label: &str, rid: &str) {
    assert_eq!(inc.len(), fresh.len(), "[{label}] result `{rid}` scalar count diverged: inc={} vs fresh={}", inc.len(), fresh.len());
    for (i, (a, b)) in inc.iter().zip(fresh).enumerate() {
        assert_eq!(a.key, b.key, "[{label}] result `{rid}` scalar[{i}] key diverged");
        assert_eq!(a.data_set_index, b.data_set_index, "[{label}] result `{rid}` scalar[{i}] dataset diverged");
        assert!(
            floats_close(a.value, b.value, 1e-9),
            "[{label}] result `{rid}` scalar `{}` ({:?}) diverged: inc={} vs fresh={}",
            a.key,
            a.data_set_index,
            a.value,
            b.value
        );
    }
}

pub(super) fn floats_close(a: f64, b: f64, tol: f64) -> bool {
    if a.is_nan() && b.is_nan() {
        return true;
    }
    if a.is_infinite() && b.is_infinite() {
        return a.is_sign_positive() == b.is_sign_positive();
    }
    let scale = a.abs().max(b.abs()).max(1.0);
    (a - b).abs() <= tol * scale
}

pub(super) fn scene_texts(scene: &ChartScene) -> Vec<String> {
    scene
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Text(t) => Some(t.rich.plain_text()),
            _ => None,
        })
        .collect()
}

pub(super) fn failed_ids_in_outcome(out: &CommandOutcome) -> Vec<String> {
    out.payload
        .get("failed_result_sheets")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|item| item.get("sheet_id").and_then(Value::as_str).map(str::to_owned)).collect())
        .unwrap_or_default()
}

pub(super) fn session_with_info(info_id: &str, info_title: &str) -> Session {
    let mut doc = ProjectDocument::new("FreshRecalc").unwrap();
    let info = InfoSheet::new_preseeded(info_id, info_title).unwrap();
    doc.add_info_sheet(info).unwrap();
    Session::from_document(doc)
}

pub(super) fn link_info_to_sheet(s: &mut Session, info_id: &str, data_id: &str) {
    if s.execute("info.linkToDataSheet", json!({ "info_sheet_id": info_id, "data_sheet_id": data_id })).is_err() {
        let mut doc = s.document().clone();
        if let Some(ds) = doc.data_sheet_mut(&SheetId::new(data_id)) {
            ds.info_sheet_id = Some(SheetId::new(info_id));
        }
        *s = Session::from_document(doc);
    }
}
