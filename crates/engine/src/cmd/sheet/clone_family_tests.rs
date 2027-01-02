use curvebook_doc::{FloatingNote, RectPt, SheetId};
use serde_json::json;

use crate::Session;

#[test]
fn f20_duplicate_family_preserves_root_floating_notes_and_warns_on_links() {
    let mut s = Session::new();
    s.execute("sheet.createData", json!({ "sheet_id": "src", "kind": "column", "cols": 1, "rows": 2 })).unwrap();
    s.execute("sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "cols": 1, "rows": 2, "auto_info": true })).unwrap();
    s.execute("sheet.createData", json!({ "sheet_id": "child", "kind": "column", "cols": 1, "rows": 2 })).unwrap();
    s.execute("table.pasteLink", json!({ "source_sheet_id": "src", "target_sheet_id": "d1", "link_id": "in-d1" })).unwrap();
    s.execute("table.pasteLink", json!({ "source_sheet_id": "d1", "target_sheet_id": "child", "link_id": "out-child" })).unwrap();
    let old_info = s.document().data_sheet(&SheetId::new("d1")).unwrap().info_sheet_id.clone().unwrap();
    let mut doc = s.document().clone();
    doc.data_sheet_mut(&SheetId::new("d1")).unwrap().floating_notes.push(FloatingNote::new(
        "n1",
        RectPt::new(0.0, 0.0, 80.0, 30.0),
        format!("Kd={{{{info:{}:Kd}}}}", old_info.as_str()),
    ));
    let mut s = Session::from_document(doc);

    let out = s.execute("sheet.duplicateFamily", json!({ "sheet_id": "d1", "prefix": "dup" })).unwrap();
    let new_d = SheetId::new(out.payload["sheet_id"].as_str().unwrap());
    let new_info = out.payload["info_sheet_id"].as_str().unwrap();
    let notes = &s.document().data_sheet(&new_d).unwrap().floating_notes;
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].body_markdown, format!("Kd={{{{info:{new_info}:Kd}}}}"));
    assert!(out.warnings.iter().any(|w| w.contains("in-d1")), "must warn on detached linked_regions: {:?}", out.warnings);
    assert!(out.warnings.iter().any(|w| w.contains("child")), "must warn on omitted linked child sheet: {:?}", out.warnings);
}
