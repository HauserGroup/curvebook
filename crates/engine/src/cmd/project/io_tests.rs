use curvebook_doc::{AxisLinkGroup, AxisSlot, SheetId};
use curvebook_format::save_project_bytes;
use serde_json::json;

use crate::Session;
use crate::cmd::helpers::encode_base64;

#[test]
fn f22_project_merge_preserves_and_remaps_imported_axis_link_groups() {
    let build = || {
        let mut s = Session::new();
        s.execute("sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "cols": 1, "rows": 2, "auto_graph": false })).unwrap();
        s.execute("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "kind": "xy" })).unwrap();
        s.execute("graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d1", "kind": "xy" })).unwrap();
        let mut doc = s.document().clone();
        doc.axis_link_groups.push(AxisLinkGroup {
            id: String::from("ax-1"),
            name: String::from("Shared Y"),
            axis_slot: AxisSlot::Y,
            members: vec![SheetId::new("g1"), SheetId::new("g2")],
            manual_limits: Some((0.0, 100.0)),
        });
        Session::from_document(doc)
    };
    let mut host = build();
    let imp = build();
    let b64 = encode_base64(&save_project_bytes(imp.document()).unwrap());
    host.execute("project.merge", json!({ "bytes_base64": b64 })).unwrap();
    let groups = &host.document().axis_link_groups;
    assert_eq!(groups.len(), 2, "project.merge must preserve imported axis_link_groups");
    assert_ne!(groups[0].id, groups[1].id, "colliding axis_link_group IDs must be renumbered");
    assert_eq!(groups[1].members, vec![SheetId::new("g1-2"), SheetId::new("g2-2")]);
    assert_eq!(groups[1].manual_limits, Some((0.0, 100.0)));
}
