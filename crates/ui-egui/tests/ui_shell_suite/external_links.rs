//! Linked source files: when the "file changed on disk" banner shows, when it stays away, and
//! which linked range Unlink and Relink act on.
#![forbid(unsafe_code)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::prelude::*;

/// Column sheet with one live CSV range per `(file, first column)`.
fn linked_sheet(app: &mut UiApp, title: &str, ranges: &[(&Path, usize)]) -> SheetId {
    let created = app.execute_command("sheet.createData", json!({ "kind": "column", "title": title, "cols": 3, "rows": 2 })).expect("create sheet");
    let id = created.payload["sheet_id"].as_str().expect("sheet id").to_owned();
    for (path, col) in ranges {
        app.execute_command(
            "table.importCsv",
            json!({ "sheet_id": id, "path": path.display().to_string(), "link": true, "has_header": false, "anchor": { "row": 0, "col": col } }),
        )
        .expect("linked import");
    }
    SheetId::new(id)
}

fn region_columns(app: &UiApp, sheet: &SheetId) -> Vec<usize> {
    app.document().data_sheet(sheet).unwrap().linked_regions.iter().map(|r| r.target_range.start.col).collect()
}

#[test]
fn changed_file_banner_survives_saving_and_importing_another_file() -> TestRes {
    let dir = temp_dir("link-banner")?;
    let (a, b) = (dir.path().join("a.csv"), dir.path().join("b.csv"));
    std::fs::write(&a, "1\n2\n").unwrap();
    std::fs::write(&b, "3\n4\n").unwrap();
    let mut app = UiApp::new();
    linked_sheet(&mut app, "First", &[(&a, 0)]);
    assert!(!app.probe_authorized_external_links_on_focus(), "nothing changed since the import");

    std::fs::write(&a, "10\n20\n").unwrap();
    let project = dir.path().join("p.curvebook");
    app.execute_command("project.save", json!({ "path": project.display().to_string() })).expect("save");
    // Importing another linked file also clears the probe's five-second throttle.
    linked_sheet(&mut app, "Second", &[(&b, 0)]);
    assert!(app.probe_authorized_external_links_on_focus(), "a.csv is still out of date");

    app.execute_command("project.recalculate", json!({ "include_external_links": true })).expect("refresh");
    assert!(!app.probe_authorized_external_links_on_focus(), "refreshing read the new contents");
    Ok(())
}

#[test]
fn dismissed_banner_returns_only_when_the_file_changes_again() -> TestRes {
    let dir = temp_dir("link-dismiss")?;
    let (a, b) = (dir.path().join("a.csv"), dir.path().join("b.csv"));
    std::fs::write(&a, "1\n2\n").unwrap();
    std::fs::write(&b, "3\n4\n").unwrap();
    let mut app = UiApp::new();
    linked_sheet(&mut app, "First", &[(&a, 0)]);

    std::fs::write(&a, "10\n20\n").unwrap();
    assert!(app.probe_authorized_external_links_on_focus());
    app.dismiss_external_file_changed_banner();
    linked_sheet(&mut app, "Second", &[(&b, 0)]);
    assert!(!app.probe_authorized_external_links_on_focus(), "the dismissed change must stay dismissed");

    std::fs::write(&a, "100\n200\n").unwrap();
    linked_sheet(&mut app, "Third", &[(&b, 0)]);
    assert!(app.probe_authorized_external_links_on_focus(), "a further change is announced");
    Ok(())
}

#[test]
fn unlink_acts_on_the_selected_range_and_never_on_another_sheet() -> TestRes {
    let dir = temp_dir("link-unlink")?;
    let (a, b) = (dir.path().join("a.csv"), dir.path().join("b.csv"));
    std::fs::write(&a, "1\n2\n").unwrap();
    std::fs::write(&b, "3\n4\n").unwrap();
    let mut app = UiApp::new();
    let two = linked_sheet(&mut app, "Two ranges", &[(&a, 0), (&b, 2)]);
    let plain = linked_sheet(&mut app, "No links", &[]);

    app.execute_command("sheet.select", json!({ "sheet_id": plain.as_str() })).expect("activate");
    let done = dispatch_ui_command(&mut app, "ui.links.unlinkRegion", &json!({})).expect("nothing to unlink on the active sheet");
    assert_eq!(done, Some(json!({ "unlinked": false })));
    assert_eq!(region_columns(&app, &two), vec![0, 2], "links on another sheet stay");

    app.execute_command("sheet.select", json!({ "sheet_id": two.as_str() })).expect("activate");
    app.grid.select_single_for_sheet(&two, GridCellCoord { row: 0, col: 1, subcol: 0 });
    let err = dispatch_ui_command(&mut app, "ui.links.unlinkRegion", &json!({})).expect_err("ambiguous target");
    assert!(err.contains("2 linked regions"), "{err}");
    assert_eq!(region_columns(&app, &two), vec![0, 2], "a refused unlink changes nothing");

    app.grid.select_single_for_sheet(&two, GridCellCoord { row: 1, col: 2, subcol: 0 });
    dispatch_ui_command(&mut app, "ui.links.unlinkRegion", &json!({}))?;
    assert_eq!(region_columns(&app, &two), vec![0], "only the selected range is unlinked");
    let kept = app.document().data_sheet(&two).unwrap().archetype.data_cell(CellCoord::new(1, 2, 0)).unwrap();
    assert_eq!(kept.value, CellValue::Number(4.0), "its values stay");
    Ok(())
}
