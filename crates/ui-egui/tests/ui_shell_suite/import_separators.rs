#![forbid(unsafe_code)]

//! Delimiter and decimal-separator choices in the import wizard and the file import preview.

use crate::common::open_import_wizard;
use crate::prelude::*;
use curvebook_ui_egui::{SpreadsheetImportRequest, SpreadsheetImportTrigger};

const DECIMAL_COMMA_COLUMN: &str = "1,5\n2,5\n3,5";

fn separators(driver: &EguiHumanPathDriver<'_, ShellTestState>) -> (char, char) {
    let st = &driver.state().app.grid.import;
    (st.delimiter, st.decimal_separator)
}

fn column_doc() -> Result<ProjectDocument, String> {
    let table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 1).map_err(|e| e.to_string())?;
    let ds = DataSheet::new("ds-col", "Target", TableArchetype::Column(table)).map_err(|e| e.to_string())?;
    Ok(ShellFixture::new("Separators").with_data_sheet(ds).with_active_sheet("ds-col").into_doc())
}

#[test]
fn saved_preset_separators_survive_an_edit_of_the_source_box() -> TestRes {
    let mut driver = ShellFixture::from_doc(column_doc()?).into_human_driver();
    let _ = open_import_wizard(&mut driver, ImportOriginKind::Clipboard, false, Some("ds-col"));
    driver.click_widget_id("import_paste.delim.semi")?;
    driver.click_widget_id("import_paste.decimal.comma")?;
    driver.click_widget_id("import_paste.tab.notes")?;
    driver.click_widget_id("import_paste.btn.save_default")?;
    driver.click_widget_id("modal.cancel")?;

    let _ = open_import_wizard(&mut driver, ImportOriginKind::Clipboard, false, Some("ds-col"));
    assert_eq!(separators(&driver), (';', ','));
    set_textbox(&mut driver, "import_paste.input.csv", "1.5,2.5\n3.5,4.5")?;
    assert_eq!(separators(&driver), (';', ','), "the active preset must outlive typed text");
    Ok(())
}

#[test]
fn file_preview_decimal_comma_replaces_the_detected_comma_delimiter() -> TestRes {
    let dir = temp_dir("cb-import-separators")?;
    let path = dir.path().join("single_column.csv");
    std::fs::write(&path, DECIMAL_COMMA_COLUMN).map_err(|e| e.to_string())?;
    let mut driver = ShellFixture::from_doc(column_doc()?).into_human_driver();
    push_and_commit_intent(
        &mut driver,
        UiIntent::RequestSpreadsheetImport(SpreadsheetImportRequest::choose_file(SpreadsheetImportTrigger::MenuOrCommand)),
    )?;
    set_textbox(&mut driver, "import_preview.input.path", &path.to_string_lossy())?;
    driver.click_widget_id("import_preview.btn.load_path")?;
    assert_eq!(separators(&driver), (',', '.'));
    driver.click_widget_id("import_preview.dec.comma")?;
    assert_eq!(separators(&driver), ('\t', ','));
    let shown: Vec<String> = (0..3).map(|r| widget_label(&driver, &format!("import_preview.cell.{r}.0"))).collect::<Result<_, _>>()?;
    assert_eq!(shown, ["1.5", "2.5", "3.5"]);
    // A header count picked by the user stays when a separator changes.
    driver.click_widget_id("import_preview.header_rows.1")?;
    driver.click_widget_id("import_preview.delim.semicolon")?;
    assert_eq!(driver.state().app.grid.import.header_rows, 1);
    Ok(())
}
