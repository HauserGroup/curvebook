//! Full-codebase `undo-and-rollback` desktop host guard (`docs/audit/classes.md`).
//!
//! Guards:
//! - `CB-1882`: failed OS clipboard write during `cut_selection` must leave cells untouched, and
//!   cutting discontiguous cell blocks must commit as a SINGLE undo step.

#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use curvebook::desktop_host::{DesktopHostConfig, DesktopHostRuntime, OsClipboardAdapter};
use curvebook_doc::{CellCoord, SheetId};
use curvebook_engine::Session;
use curvebook_ui_egui::interaction::ViewportMetrics;
use curvebook_ui_egui::{ClipboardBundle, GridCellCoord, OsAdapterAvailability, OsAdapterStatus, UiOsError};
use serde_json::json;

use crate::common::build_col_doc;

#[derive(Debug)]
struct FailingWriteClipboard;

impl OsClipboardAdapter for FailingWriteClipboard {
    fn write_text(&self, _text: &str) -> Result<OsAdapterStatus, UiOsError> {
        Err(UiOsError::Clipboard(String::from("simulated clipboard write failure")))
    }

    fn write_bundle(&self, _bundle: &ClipboardBundle) -> Result<OsAdapterStatus, UiOsError> {
        Err(UiOsError::Clipboard(String::from("simulated clipboard write failure")))
    }

    fn read_text(&self) -> Result<OsAdapterStatus, UiOsError> {
        Ok(OsAdapterStatus::unavailable("mock", "no clipboard"))
    }
}

#[derive(Debug)]
struct SucceedingClipboard;

impl OsClipboardAdapter for SucceedingClipboard {
    fn write_text(&self, _text: &str) -> Result<OsAdapterStatus, UiOsError> {
        Ok(OsAdapterStatus {
            available: true,
            availability: OsAdapterAvailability::Submitted,
            backend: String::from("mock"),
            detail: String::from("ok"),
            text: None,
            job_id: None,
        })
    }

    fn write_bundle(&self, _bundle: &ClipboardBundle) -> Result<OsAdapterStatus, UiOsError> {
        Ok(OsAdapterStatus {
            available: true,
            availability: OsAdapterAvailability::Submitted,
            backend: String::from("mock"),
            detail: String::from("ok"),
            text: None,
            job_id: None,
        })
    }

    fn read_text(&self) -> Result<OsAdapterStatus, UiOsError> {
        Ok(OsAdapterStatus {
            available: true,
            availability: OsAdapterAvailability::Read,
            backend: String::from("mock"),
            detail: String::from("ok"),
            text: None,
            job_id: None,
        })
    }
}

#[test]
fn desktop_cut_failure_preserves_cells_and_discontiguous_cut_is_single_undo_step() {
    // 1. Failing OS clipboard write must leave cells completely untouched (`CB-1882`).
    let mut rt_fail = DesktopHostRuntime::new(DesktopHostConfig::default());
    rt_fail.set_clipboard_adapter(Box::new(FailingWriteClipboard));
    let wid = rt_fail
        .open_window_with_session(
            Session::from_document(build_col_doc("col-cut", "Cut Data", &[("A", &[10.0, 20.0, 30.0])]).expect("doc")),
            ViewportMetrics::default(),
            false,
        )
        .expect("open window");
    {
        let win = rt_fail.window_mut(wid).expect("window");
        win.app_mut().nav.welcome.open = false;
        win.app_mut().egui_views.launcher_open = false;
        win.app_mut().grid.set_selected_coords_for_sheet(
            &SheetId::new("col-cut"),
            vec![GridCellCoord::new(0, 0, 0), GridCellCoord::new(1, 0, 0)],
        );
    }
    let before_doc = rt_fail.window(wid).expect("window").app().document().clone();
    let before_undo = rt_fail.window(wid).expect("window").app().session().undo_depth();

    let _ = rt_fail.cut_selection(wid);

    assert_eq!(
        rt_fail.window(wid).expect("window").app().document(),
        &before_doc,
        "CB-1882: failed clipboard write during Cut must never clear cells"
    );
    assert_eq!(
        rt_fail.window(wid).expect("window").app().session().undo_depth(),
        before_undo,
        "CB-1882: failed clipboard write during Cut must not push undo entries"
    );

    // 2. Succeeding Cut across two discontiguous blocks must collapse into ONE undo step (`CB-1882`).
    let mut rt_ok = DesktopHostRuntime::new(DesktopHostConfig::default());
    rt_ok.set_clipboard_adapter(Box::new(SucceedingClipboard));
    let wid2 = rt_ok
        .open_window_with_session(
            Session::from_document(build_col_doc("col-cut-multi", "Cut Multi", &[("A", &[10.0, 20.0, 30.0, 40.0])]).expect("doc")),
            ViewportMetrics::default(),
            false,
        )
        .expect("open window");
    {
        let win = rt_ok.window_mut(wid2).expect("window");
        win.app_mut().nav.welcome.open = false;
        win.app_mut().egui_views.launcher_open = false;
        win.app_mut().grid.set_selected_coords_for_sheet(
            &SheetId::new("col-cut-multi"),
            vec![GridCellCoord::new(0, 0, 0), GridCellCoord::new(2, 0, 0)],
        );
    }
    let before_multi = rt_ok.window(wid2).expect("window").app().document().clone();
    let undo_0 = rt_ok.window(wid2).expect("window").app().session().undo_depth();

    let out = rt_ok.cut_selection(wid2).expect("cut_selection");
    assert!(out.handled, "cut_selection should succeed with working clipboard: {out:?}");
    let after_multi = rt_ok.window(wid2).expect("window").app().document().clone();
    assert_ne!(after_multi, before_multi, "cut_selection should clear selected cells");
    assert_eq!(
        rt_ok.window(wid2).expect("window").app().session().undo_depth(),
        undo_0 + 1,
        "CB-1882: discontiguous Cut must collapse into 1 undo step"
    );

    // Single Undo restores BOTH discontiguous blocks.
    rt_ok.window_mut(wid2).expect("window").app_mut().execute_command("edit.undo", json!({})).expect("undo");
    assert_eq!(
        rt_ok.window(wid2).expect("window").app().document(),
        &before_multi,
        "CB-1882: 1 Undo after discontiguous Cut must restore all cleared blocks"
    );
    let ds = rt_ok.window(wid2).expect("window").app().document().data_sheet(&SheetId::new("col-cut-multi")).expect("sheet");
    assert!(ds.cell(CellCoord::new(0, 0, 0)).and_then(|c| c.active_number()).is_some());
    assert!(ds.cell(CellCoord::new(2, 0, 0)).and_then(|c| c.active_number()).is_some());
}
