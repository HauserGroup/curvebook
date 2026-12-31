use std::sync::atomic::AtomicBool;

use super::*;
use crate::Session;
use crate::cmd::Caller;
use crate::cmd::Ctx;
use crate::cmd::project::merge_imported_document;
use curvebook_doc::TableArchetype;
use curvebook_format::{MAX_ARCHIVE_FILE_BYTES, MAX_EXTERNAL_ARCHIVE_FILE_BYTES};

#[test]
fn sec12_03_import_prism_rejects_oversized_inline_bytes() {
    let import_code = |bytes: Option<Vec<u8>>, bytes_base64: Option<String>| {
        let mut session = Session::new();
        let cancelled = AtomicBool::new(false);
        let mut ctx = Ctx { session: &mut session, caller: Caller::Cli, cancelled: &cancelled };
        import_prism_with_params(&mut ctx, ImportPrismParams { path: None, bytes_base64, bytes, merge: None, merged_at: None }).unwrap_err().code
    };
    assert_eq!(import_code(Some(vec![0u8; MAX_EXTERNAL_ARCHIVE_FILE_BYTES + 1]), None), ErrorCode::ResourceLimit);

    // `.prism` files may be larger than native projects (issue 644), so these fail only as invalid archives.
    let above_native_limit = MAX_ARCHIVE_FILE_BYTES + 3;
    assert_ne!(import_code(Some(vec![0u8; above_native_limit]), None), ErrorCode::ResourceLimit);
    assert_ne!(import_code(None, Some("AAAA".repeat(above_native_limit.div_ceil(3)))), ErrorCode::ResourceLimit);
}

#[test]
fn aud_02_05_merge_imported_document_preserves_images_and_remaps_outliers() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DescriptiveSpec, ImageMimeKind, LayoutItem, LayoutSheet, LayoutSpec,
        ProjectImageAsset, RectPt, SourceCellId,
    };

    let mut dest = ProjectDocument::new("Dest").unwrap();
    let d_dest =
        DataSheet::new("data-1", "Dest Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
    dest.add_data_sheet(d_dest).unwrap();

    let mut imported = ProjectDocument::new("Imported").unwrap();
    let d_imp =
        DataSheet::new("data-1", "Imp Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
    imported.add_data_sheet(d_imp).unwrap();

    let asset = ProjectImageAsset {
        asset_id: String::from("img-0123456789abcdef"),
        media_type: ImageMimeKind::Png,
        pixel_size: (2, 2),
        bytes: vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0],
    };
    imported.upsert_image_asset(asset.clone()).unwrap();

    let mut layout_spec = LayoutSpec::default();
    layout_spec
        .add_item(LayoutItem::EmbeddedImage {
            id: String::from("img-panel"),
            asset_id: asset.asset_id.clone(),
            bounds_pt: RectPt::new(10.0, 10.0, 40.0, 40.0),
            rotation_deg: 0.0,
            lock_aspect_ratio: true,
            crop: curvebook_doc::CropInsetsPt::default(),
            border: None,
            badge_override: None,
        })
        .unwrap();
    imported.add_layout_sheet(LayoutSheet::new("layout-1", "Imp Layout", layout_spec).unwrap()).unwrap();

    let spec = AnalysisSpec::new(SheetId::new("res-1"), SheetId::new("data-1"), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let mut res = ResultSheet::new(spec).unwrap();
    res.eliminated_outliers.push(SourceCellId { sheet_id: SheetId::new("data-1"), row: 0, col: 0, subcol: 0 });
    imported.add_result_sheet(res).unwrap();

    merge_imported_document(&mut dest, imported).unwrap();

    assert!(dest.image_asset(&asset.asset_id).is_some(), "merged document must retain imported image assets");
    let merged_res = dest.result_sheet(&SheetId::new("res-1")).expect("merged result sheet");
    assert_eq!(merged_res.analysis.source_sheet_id.as_ref().map(SheetId::as_str), Some("data-1-2"));
    assert_eq!(merged_res.eliminated_outliers.len(), 1);
    assert_eq!(
        merged_res.eliminated_outliers[0].sheet_id.as_str(),
        "data-1-2",
        "eliminated_outliers.sheet_id must be remapped on sheet ID collision"
    );
}

#[test]
fn issue_647_linked_csv_bom_and_utf16_source_digest_matches_disk_fingerprint() {
    use curvebook_platform::fs::FileFingerprint;
    use curvebook_platform::sha256::digest_to_hex;
    use serde_json::json;

    fn encode_utf16(text: &str, big_endian: bool) -> Vec<u8> {
        let mut out = if big_endian { vec![0xFE, 0xFF] } else { vec![0xFF, 0xFE] };
        for unit in text.encode_utf16() {
            out.extend_from_slice(&if big_endian { unit.to_be_bytes() } else { unit.to_le_bytes() });
        }
        out
    }

    let dir = curvebook_testkit::harness::TempDirGuard::new("issue_647_csv_bom_utf16").unwrap();
    let v1_text = "A,B\n1,2\n3,4\n";
    let v2_text = "A,B\n10,20\n30,40\n";

    let encodings: [(&str, Vec<u8>, Vec<u8>); 3] = [
        ("utf8_bom", [b"\xEF\xBB\xBF".as_slice(), v1_text.as_bytes()].concat(), [b"\xEF\xBB\xBF".as_slice(), v2_text.as_bytes()].concat()),
        ("utf16_le", encode_utf16(v1_text, false), encode_utf16(v2_text, false)),
        ("utf16_be", encode_utf16(v1_text, true), encode_utf16(v2_text, true)),
    ];

    for (label, v1_bytes, v2_bytes) in encodings {
        for replace in [false, true] {
            let csv_path = dir.path().join(format!("{label}_replace_{replace}.csv"));
            std::fs::write(&csv_path, &v1_bytes).unwrap();
            let fp_v1 = FileFingerprint::capture(&csv_path).unwrap().expect("v1 fingerprint");
            let hex_v1 = digest_to_hex(&fp_v1.sha256);

            let mut session = Session::new();
            session.execute("sheet.createData", json!({ "sheet_id": "ds-1", "title": "Linked", "kind": "column", "cols": 2, "rows": 2 })).unwrap();
            session
                .execute(
                    "table.importCsv",
                    json!({
                        "sheet_id": "ds-1",
                        "path": csv_path.display().to_string(),
                        "link": true,
                        "replace": replace,
                        "has_header": true,
                    }),
                )
                .unwrap();

            let ds = session.document().data_sheet(&SheetId::new("ds-1")).unwrap();
            let digest_after_import = ds.linked_regions[0].source_digest.as_deref().expect("source_digest must be recorded");
            assert!(
                hex_v1.starts_with(digest_after_import),
                "{label} (replace={replace}): source_digest `{digest_after_import}` must match raw file SHA-256 `{hex_v1}`"
            );

            // Modify file on disk in the same encoding: fingerprint must now differ until refreshed.
            std::fs::write(&csv_path, &v2_bytes).unwrap();
            let fp_v2 = FileFingerprint::capture(&csv_path).unwrap().expect("v2 fingerprint");
            let hex_v2 = digest_to_hex(&fp_v2.sha256);
            assert!(!hex_v2.starts_with(digest_after_import), "{label} (replace={replace}): edit must invalidate digest");

            session.execute("project.recalculate", json!({ "include_external_links": true })).unwrap();
            let ds_after = session.document().data_sheet(&SheetId::new("ds-1")).unwrap();
            let digest_after_refresh = ds_after.linked_regions[0].source_digest.as_deref().expect("refreshed digest");
            assert!(
                hex_v2.starts_with(digest_after_refresh),
                "{label} (replace={replace}): refreshed digest `{digest_after_refresh}` must match `{hex_v2}`"
            );
            let cell = ds_after.archetype.data_cell(curvebook_doc::CellCoord::new(0, 0, 0)).unwrap();
            assert_eq!(cell.active_number(), Some(10.0), "{label} (replace={replace}): refreshed cell value");
        }

        // Also verify `table.pasteLink` and `table.relinkSource` record raw-byte digests for BOM / UTF-16.
        let p1 = dir.path().join(format!("{label}_paste_v1.csv"));
        let p2 = dir.path().join(format!("{label}_paste_v2.csv"));
        std::fs::write(&p1, &v1_bytes).unwrap();
        std::fs::write(&p2, &v2_bytes).unwrap();
        let hex_p1 = digest_to_hex(&FileFingerprint::capture(&p1).unwrap().unwrap().sha256);
        let hex_p2 = digest_to_hex(&FileFingerprint::capture(&p2).unwrap().unwrap().sha256);

        let mut s_pl = Session::new();
        s_pl.execute("sheet.createData", json!({ "sheet_id": "ds-pl", "title": "PL", "kind": "column", "cols": 2, "rows": 2 })).unwrap();
        s_pl.execute(
            "table.pasteLink",
            json!({ "target_sheet_id": "ds-pl", "source_path": p1.display().to_string(), "propagate_title_header": true }),
        )
        .unwrap();
        let reg_id = {
            let ds = s_pl.document().data_sheet(&SheetId::new("ds-pl")).unwrap();
            let d = ds.linked_regions[0].source_digest.as_deref().unwrap();
            assert!(hex_p1.starts_with(d), "{label} pasteLink digest `{d}` must match `{hex_p1}`");
            ds.linked_regions[0].id.clone()
        };
        s_pl.execute("table.relinkSource", json!({ "sheet_id": "ds-pl", "region_id": reg_id, "path": p2.display().to_string() })).unwrap();
        let ds_rel = s_pl.document().data_sheet(&SheetId::new("ds-pl")).unwrap();
        let d2 = ds_rel.linked_regions[0].source_digest.as_deref().unwrap();
        assert!(hex_p2.starts_with(d2), "{label} relinkSource digest `{d2}` must match `{hex_p2}`");
    }
}

#[test]
fn hybrid_title_matching_for_replace_csv_and_apply_pipeline() {
    use serde_json::json;
    // 1. `table.importCsv` with `replace: true` matches by unique title first when a leading column is inserted.
    let mut s = Session::new();
    s.execute(
        "table.importCsv",
        json!({
            "sheet_id": "d",
            "archetype": "column",
            "csv": "Alfa,Bravo,Carla,Delta\n10,20,30,40\n11,22,31,42\n12,21,33,41\n13,23,32,43\n"
        }),
    )
    .unwrap();
    s.execute(
        "stats.run",
        json!({ "sheet_id": "ctrl", "source_sheet_id": "d", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
    )
    .unwrap();
    s.execute("stats.run", json!({ "sheet_id": "tt", "source_sheet_id": "d", "kind": "unpaired_t", "selected_data_sets": [1, 3] })).unwrap();

    let rep_out = s
        .execute(
            "table.importCsv",
            json!({
                "sheet_id": "d",
                "archetype": "column",
                "replace": true,
                "csv": "Lead,Alfa,Bravo,Carla,Delta\n1,10,20,30,40\n2,11,22,31,42\n3,12,21,33,41\n4,13,23,32,43\n"
            }),
        )
        .unwrap();
    assert!(
        rep_out.warnings.iter().any(|w| w.contains("Lead") && w.contains("4 to 5")),
        "expected count-change warning, got: {:?}",
        rep_out.warnings
    );
    let ctrl_rs = s.document().result_sheet(&SheetId::new("ctrl")).unwrap();
    assert!(ctrl_rs.pairwise_comparisons.iter().all(|c| c.label_b == "Bravo"), "control must stay Bravo: {:?}", ctrl_rs.pairwise_comparisons);
    let tt_rs = s.document().result_sheet(&SheetId::new("tt")).unwrap();
    assert_eq!(tt_rs.analysis.selected_data_sets, vec![2, 4], "t-test must stay on Bravo (2) vs Delta (4)");

    // Positional fallback when titles do not match emits an explicit warning naming old -> new titles.
    let fb_out = s
        .execute(
            "table.importCsv",
            json!({
                "sheet_id": "d",
                "archetype": "column",
                "replace": true,
                "csv": "G0,G1,G2,G3,G4\n1,10,20,30,40\n2,11,22,31,42\n3,12,21,33,41\n4,13,23,32,43\n"
            }),
        )
        .unwrap();
    assert!(
        fb_out.warnings.iter().any(|w| w.contains("positional") && w.contains("Bravo") && w.contains("G2")),
        "expected positional-fallback warning naming remapped titles, got: {:?}",
        fb_out.warnings
    );

    // 2. `sheet.applyPipeline` on non-MV tables matches by unique title first and falls back positionally with warning.
    let mut sp = Session::new();
    sp.execute(
        "table.importCsv",
        json!({ "sheet_id": "donor", "archetype": "column", "csv": "Alfa,Bravo,Carla,Delta\n10,20,30,40\n11,22,31,42\n12,21,33,41\n" }),
    )
    .unwrap();
    sp.execute(
        "stats.run",
        json!({ "sheet_id": "d-ctrl", "source_sheet_id": "donor", "kind": "one_way_anova", "multiplicity": "bonferroni", "control_column": 1 }),
    )
    .unwrap();
    sp.execute("stats.run", json!({ "sheet_id": "d-tt", "source_sheet_id": "donor", "kind": "unpaired_t", "selected_data_sets": [1, 3] })).unwrap();

    // Target with leading column inserted + reordered titles.
    sp.execute(
        "table.importCsv",
        json!({ "sheet_id": "t-match", "archetype": "column", "csv": "Lead,Delta,Alfa,Bravo,Carla\n1,40,10,20,30\n2,42,11,22,31\n3,41,12,21,33\n" }),
    )
    .unwrap();
    let p_match = sp.execute("sheet.applyPipeline", json!({ "donor_sheet_id": "donor", "sheet_id": "t-match" })).unwrap();
    assert!(p_match.warnings.iter().any(|w| w.contains("Lead")), "expected added column warning: {:?}", p_match.warnings);
    let created_res: Vec<SheetId> =
        p_match.payload["result_sheet_ids"].as_array().unwrap().iter().map(|v| SheetId::new(v.as_str().unwrap())).collect();
    let matched_ctrl = created_res
        .iter()
        .find_map(|id| {
            let rs = sp.document().result_sheet(id)?;
            matches!(rs.analysis.kind, curvebook_doc::AnalysisKind::OneWayAnova(_)).then_some(rs)
        })
        .unwrap();
    assert!(matched_ctrl.pairwise_comparisons.iter().all(|c| c.label_b == "Bravo"));
    let matched_tt = created_res
        .iter()
        .find_map(|id| {
            let rs = sp.document().result_sheet(id)?;
            matches!(rs.analysis.kind, curvebook_doc::AnalysisKind::TwoGroupComparison(_)).then_some(rs)
        })
        .unwrap();
    assert_eq!(matched_tt.analysis.selected_data_sets, vec![3, 1], "Bravo (3) vs Delta (1)");

    // Target with unrelated titles -> positional fallback with explicit warning.
    sp.execute(
        "table.importCsv",
        json!({ "sheet_id": "t-diff", "archetype": "column", "csv": "Ctrl,Low,Mid,High\n10,20,30,40\n11,22,31,42\n12,21,33,41\n" }),
    )
    .unwrap();
    let p_diff = sp.execute("sheet.applyPipeline", json!({ "donor_sheet_id": "donor", "sheet_id": "t-diff" })).unwrap();
    assert!(
        p_diff.warnings.iter().any(|w| w.contains("positional") && w.contains("Bravo") && w.contains("Low")),
        "expected positional-fallback warning, got: {:?}",
        p_diff.warnings
    );

    // Blocking #3: Grouped two-way preselected_pairs fixed point across importCsv(replace: true)
    // (3-col [Alfa, Bravo, Carla] -> 4-col [Alfa, Carla, Bravo, Delta]: (Row1, Carla) = 1*3+2 = 5 -> 1*4+1 = 5).
    let mut sg = Session::new();
    sg.execute(
        "table.importCsv",
        json!({ "sheet_id": "g", "archetype": "grouped", "replicates": 2, "has_row_titles": true, "csv": ",Alfa,Alfa,Bravo,Bravo,Carla,Carla\nR0,10,11,20,21,30,31\nR1,12,13,22,23,32,33\n" }),
    )
    .unwrap();
    sg.execute(
        "stats.run",
        json!({
            "sheet_id": "fa",
            "source_sheet_id": "g",
            "kind": "two_way_anova",
            "multiplicity": "bonferroni",
            "comparison_family_mode": "preselected_pairs",
            "preselected_pairs": [[0, 5]]
        }),
    )
    .unwrap();
    sg.execute(
        "table.importCsv",
        json!({ "sheet_id": "g", "archetype": "grouped", "replicates": 2, "has_row_titles": true, "replace": true, "csv": ",Alfa,Alfa,Carla,Carla,Bravo,Bravo,Delta,Delta\nR0,10,11,30,31,20,21,40,41\nR1,12,13,32,33,22,23,42,43\n" }),
    )
    .unwrap();
    let fa = sg.document().result_sheet(&SheetId::new("fa")).unwrap();
    if let curvebook_doc::AnalysisKind::FactorialAnova(spec) = &fa.analysis.kind {
        assert_eq!(spec.preselected_pairs, vec![(0, 5)], "two-way fixed-point pair (R0,Alfa)-(R1,Carla) must stay (0, 5)");
    } else {
        panic!("expected FactorialAnova");
    }
}

#[test]
fn import_csv_column_roles_validation_commit_and_undo_no_partial_table() {
    use curvebook_doc::{Cell, TableArchetype, VariableRole};
    use serde_json::json;

    let mut s = Session::new();

    // Invalid role overrides must fail before creating any sheet (zero partial table).
    for bad_params in [
        json!({ "sheet_id": "bad1", "archetype": "column", "csv": "A,B\n1,2\n", "column_roles": { "0": "categorical" } }),
        json!({ "sheet_id": "bad2", "archetype": "multiple_variables", "csv": "A,B\n1,2\n", "column_roles": { "0": "calculated" } }),
        json!({ "sheet_id": "bad3", "archetype": "multiple_variables", "csv": "A,B\n1,2\n", "column_roles": { "x": "label" } }),
        json!({ "sheet_id": "bad4", "archetype": "multiple_variables", "csv": "A,B\n1,2\n", "column_roles": { "0": "bogus" } }),
    ] {
        let err = s.execute("table.importCsv", bad_params).expect_err("invalid column_roles must fail");
        assert_eq!(err.code, ErrorCode::BadInput);
        assert!(s.document().data_sheets.is_empty(), "failed import must not leave a partial table");
    }

    // Valid commit preserves overridden literal text without coercion, and undo removes the whole sheet.
    s.execute(
        "table.importCsv",
        json!({
            "sheet_id": "mv1",
            "archetype": "multiple_variables",
            "csv": "Code,Concentration\n00123,1.5\n1e2,oops\nNA,2.5\n*tag,3.5\n",
            "column_roles": { "0": "categorical", "1": "continuous" }
        }),
    )
    .unwrap();
    let TableArchetype::MultipleVariables(mv) = &s.document().data_sheet(&SheetId::new("mv1")).unwrap().archetype else {
        panic!("expected MultipleVariables");
    };
    assert_eq!(mv.variables[0].role, VariableRole::Categorical);
    assert!(!mv.variables[0].role_inferred);
    assert_eq!(mv.variables[0].cells.as_slice(), &[Cell::text("00123"), Cell::text("1e2"), Cell::text("NA"), Cell::text("*tag")]);
    assert_eq!(mv.variables[1].role, VariableRole::Continuous);
    assert_eq!(mv.variables[1].cells[0], Cell::number(1.5));
    assert_eq!(mv.variables[1].cells[1], Cell::text("oops"));

    // Semicolon / decimal-comma locale round-trips identically.
    s.execute(
        "table.importCsv",
        json!({
            "sheet_id": "mv-eu",
            "archetype": "multiple_variables",
            "delimiter": ";",
            "decimal_separator": ",",
            "csv": "Code;Dose\n00123;1,5\n1e2;bad\n",
            "column_roles": { "0": "label", "1": "continuous" }
        }),
    )
    .unwrap();
    let TableArchetype::MultipleVariables(eu) = &s.document().data_sheet(&SheetId::new("mv-eu")).unwrap().archetype else {
        panic!("expected MultipleVariables");
    };
    assert_eq!(eu.variables[0].role, VariableRole::Label);
    assert_eq!(eu.variables[0].cells.as_slice(), &[Cell::text("00123"), Cell::text("1e2")]);
    assert_eq!(eu.variables[1].cells[0], Cell::number(1.5));
    assert_eq!(eu.variables[1].cells[1], Cell::text("bad"));

    s.execute("edit.undo", json!({})).unwrap();
    assert!(s.document().data_sheet(&SheetId::new("mv-eu")).is_none());
    s.execute("edit.undo", json!({})).unwrap();
    assert!(s.document().data_sheet(&SheetId::new("mv1")).is_none());
}

#[test]
fn import_csv_column_roles_rejects_dup_normalized_keys_oob_and_non_replace_existing() {
    use serde_json::json;
    let mut s = Session::new();
    // P1-34: duplicate normalized keys ("0" and " 0 ") must fail.
    let err = s
        .execute(
            "table.importCsv",
            json!({
                "archetype": "multiple_variables",
                "csv": "A,B\n1,2\n",
                "column_roles": { "0": "categorical", " 0 ": "continuous" }
            }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("duplicate `column_roles`"), "unexpected error: {err}");

    // P1-34: out-of-range column index must fail.
    let err = s
        .execute(
            "table.importCsv",
            json!({
                "archetype": "multiple_variables",
                "csv": "A,B\n1,2\n",
                "column_roles": { "5": "label" }
            }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("out of range"), "unexpected error: {err}");

    // P1-08: replace: false on existing sheet with column_roles must fail instead of silently ignoring.
    s.execute("table.importCsv", json!({ "sheet_id": "mv-exist", "archetype": "multiple_variables", "csv": "A,B\n1,2\n" })).unwrap();
    let err = s
        .execute(
            "table.importCsv",
            json!({
                "sheet_id": "mv-exist",
                "archetype": "multiple_variables",
                "replace": false,
                "csv": "A,B\n3,4\n",
                "column_roles": { "0": "categorical" }
            }),
        )
        .unwrap_err();
    assert!(err.to_string().contains("replace: true"), "unexpected error: {err}");
}
