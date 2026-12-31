//! Regression tests for verified scientific-chart gap audit findings (`GAP-02-01`..`GAP-02-13` and `GAP-06-03`).
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use curvebook_chart::compile_graph;
use curvebook_chart::scene::ScenePrimitive;
use curvebook_doc::{Cell, DataSheet, GraphSheet, GraphicalDataObject, ProjectDocument, SheetId, SurvivalTable, TableArchetype};

use super::common::TestResult;

#[test]
fn cb_740_km_ci_band_clamps_under_zoomed_y_and_extends_to_trailing_censor() -> TestResult {
    let mut doc = ProjectDocument::new("CB-740")?;
    let mut surv = SurvivalTable::new(1, 5)?;
    // Events at t=1,2,3 (CI dips below 0.5) plus a trailing censor at t=10.
    let rows = [(1.0, 1.0), (2.0, 1.0), (3.0, 1.0), (5.0, 0.0), (10.0, 0.0)];
    for (r, &(t, st)) in rows.iter().enumerate() {
        if let Some(tc) = surv.times.get_mut(r) {
            *tc = Cell::number(t);
        }
        if let Some(sc) = surv.cohorts.first_mut().and_then(|c| c.cells.get_mut(r)).and_then(|row| row.first_mut()) {
            *sc = Cell::number(st);
        }
    }
    doc.add_data_sheet(DataSheet::new(SheetId::new("surv-740"), "Surv", TableArchetype::Survival(surv))?)?;
    let ds_ref = doc.data_sheet(&SheetId::new("surv-740")).ok_or("missing surv-740")?;
    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-740"), ds_ref)?;
    if let Some(seg) = gs.spec.y_axis.segments.first_mut() {
        seg.min = Some(50.0);
        seg.max = Some(100.0);
    }
    if let Some(s) = gs.spec.series.first_mut()
        && let GraphicalDataObject::KaplanMeierStep { ref mut show_greenwood_ci, ref mut ci_dashed, .. } = s.gdo
    {
        *show_greenwood_ci = true;
        *ci_dashed = false;
    }
    let sc = compile_graph(&gs, &doc)?;
    let r = sc.plot_rect_pt;
    // Find the filled semi-transparent CI ribbon polygon and verify it extends to t=10 (near r.right()).
    let ci_max_x = sc
        .primitives
        .iter()
        .filter_map(|p| match p {
            ScenePrimitive::Path { path, fill: Some(f), stroke: None, .. } if f.color.a > 0 && f.color.a < 255 => path
                .commands
                .iter()
                .filter_map(|c| match *c {
                    curvebook_chart::PathCmd::MoveTo(pt) | curvebook_chart::PathCmd::LineTo(pt) => Some(pt.x),
                    _ => None,
                })
                .reduce(f64::max),
            _ => None,
        })
        .reduce(f64::max);
    let max_x = ci_max_x.ok_or("expected KM CI ribbon polygon under zoomed Y=[0.5, 1.0]")?;
    assert!(max_x >= r.x + 0.85 * r.width, "KM CI ribbon must extend to trailing censor at t=10 (max_x={max_x}, plot_right={})", r.right());
    Ok(())
}
