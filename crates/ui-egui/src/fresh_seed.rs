//! Fresh random seeds for the randomization and row-sampling dialogs.

use curvebook_doc::ErrorCode;
use curvebook_engine::EngineError;

/// Draw a new unpredictable seed for a dialog.
///
/// # Errors
/// Returns [`ErrorCode::IoError`] if the operating system random source fails, as the engine does.
/// Callers must report it and never substitute a fixed seed.
pub(crate) fn fresh_random_seed() -> Result<u64, EngineError> {
    draw().map_err(|err| EngineError::with_code(ErrorCode::IoError, format!("failed to generate a random seed: {err}")))
}

#[cfg(not(test))]
fn draw() -> std::io::Result<u64> {
    curvebook_platform::random_js_safe_seed()
}

#[cfg(test)]
fn draw() -> std::io::Result<u64> {
    if tests::RANDOM_SOURCE_FAILS.get() { Err(std::io::Error::other("no random source")) } else { curvebook_platform::random_js_safe_seed() }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::cell::Cell;

    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ErrorCode, ProjectDocument, SheetId, TableArchetype};
    use serde_json::json;

    use crate::UiApp;
    use crate::dialogs_canvas::ActiveDialog;

    thread_local! {
        /// Makes [`super::fresh_random_seed`] fail on this test thread.
        pub(crate) static RANDOM_SOURCE_FAILS: Cell<bool> = const { Cell::new(false) };
    }

    fn app_with_column_table() -> (UiApp, SheetId) {
        let mut doc = ProjectDocument::new("Seeds").unwrap();
        let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 6).unwrap();
        for (c, ds) in table.data_sets.iter_mut().enumerate() {
            for (r, row) in ds.cells.iter_mut().enumerate() {
                row[0] = curvebook_doc::Cell::number((c * 6 + r) as f64);
            }
        }
        let id = SheetId::new("col-1");
        doc.add_data_sheet(DataSheet::new(id.clone(), "Cohort", TableArchetype::Column(table)).unwrap()).unwrap();
        (UiApp::from_session(curvebook_engine::Session::from_document(doc)), id)
    }

    #[test]
    fn dialogs_report_a_failed_random_source_instead_of_using_a_fixed_seed() {
        RANDOM_SOURCE_FAILS.set(true);
        let (mut app, id) = app_with_column_table();
        for command in ["ui.table.randomizeGroups", "ui.table.randomSampleRows"] {
            let err = crate::dispatch_ui_command(&mut app, command, &json!({ "sheet_id": id.as_str() })).unwrap_err();
            assert!(err.contains("failed to generate a random seed"), "{command}: {err}");
            assert_eq!(app.canvas_dialogs.active_dialog, ActiveDialog::None, "{command} must not open with a fixed seed");
        }
    }

    #[test]
    fn analyze_dialog_reports_a_failed_random_source_for_a_new_row_sample() {
        for run_at_once in [true, false] {
            RANDOM_SOURCE_FAILS.set(false);
            let (mut app, id) = app_with_column_table();
            let snap = app.document().clone();
            assert!(app.canvas_dialogs.open_analyze_dialog(&snap, &id));
            app.canvas_dialogs.analyze.select_catalog_entry("transform.random_sample");
            app.canvas_dialogs.analyze.force_create_new_once = true;
            app.canvas_dialogs.suppress_auto_open_fit_params = run_at_once;
            RANDOM_SOURCE_FAILS.set(true);
            let err = crate::egui_shell::dialog_actions::execute_dialog_button_action(&mut app, "ok").unwrap_err();
            assert_eq!(err.code, ErrorCode::IoError, "{err}");
            assert!(app.canvas_dialogs.edit_params.draft.is_none(), "no analysis is staged with a fixed seed");
            assert!(app.document().result_sheets.is_empty());
        }
    }
}
