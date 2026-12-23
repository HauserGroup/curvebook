//! Integration tests verifying R1 budget caps and panic guards across doc, chart, pdf, and engine.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use curvebook_chart::{ChartError, ChartScene, compile_layout, multivariate_layout::MAX_LAYOUT_PRIMITIVES};
use curvebook_engine::{ErrorCode, cmd, guard};
use curvebook_pdf::{MAX_PDF_PAGES, MAX_PDF_TOTAL_PRIMITIVES, PdfError, PdfExportOptions, render_pdf_pages};

fn dense_graph_doc(id: &str, rows: usize, y_scale: f64) -> (ProjectDocument, DataSheet, GraphSheet) {
    let xs: Vec<f64> = (0..rows).map(|r| r as f64).collect();
    let ys: Vec<f64> = xs.iter().map(|&x| x * y_scale).collect();
    let ds = xy_sheet(&format!("d-{id}"), "Dense", "X", &xs, &[("Y", &ys)]);
    let mut g = GraphSheet::new_uninitialized_for_data(format!("g-{id}"), &ds).unwrap();
    g.initialized = true;
    let mut doc = ProjectDocument::new("Budget Test").unwrap();
    doc.add_data_sheet(ds.clone()).unwrap();
    doc.add_graph_sheet(g.clone()).unwrap();
    (doc, ds, g)
}

#[test]
fn s07_05_doc_constructors_and_create_data_reject_oversized_cell_products_without_oom() {
    assert_eq!((MAX_SHEET_CELLS, MAX_PROJECT_CELLS), (30_000_000, 50_000_000));
    assert!(matches!(
        XyTable::new_with_x_mode(XColumnMode::default(), SubcolumnMode::RawReplicates(512), 1_024, 1_000_000),
        Err(DocError::TooManyCells { .. })
    ));
    assert!(matches!(
        XyTable::new_with_x_mode(XColumnMode::default(), SubcolumnMode::RawReplicates(8), 4, 1_000_000),
        Err(DocError::TooManyCells { .. })
    ));
    assert!(matches!(
        ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, 100, 500_000),
        Err(DocError::TooManyCells { .. })
    ));
    assert!(matches!(GroupedTable::new(SubcolumnMode::RawReplicates(40), 100, 10_000), Err(DocError::TooManyCells { .. })));
    assert!(matches!(MultipleVariablesTable::new(100, 500_000), Err(DocError::TooManyCells { .. })));
    assert!(matches!(NestedTable::new(50, 100, 10_000), Err(DocError::TooManyCells { .. })));
    assert_eq!(MultipleVariablesTable::new(260, 100_000).unwrap().variables.len(), 260);

    let mut session = Session::new();
    assert_err_cases(
        &mut session,
        &[
            ("sheet.createData", json!({ "kind": "xy", "rows": 1_000_000, "cols": 1_024, "replicates": 512 }), ErrorCode::ResourceLimit),
            ("sheet.createData", json!({ "kind": "xy", "rows": 1_000_000, "cols": 4, "replicates": 8 }), ErrorCode::ResourceLimit),
        ],
    );
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "mv1", "kind": "multiple_variables", "cols": 200, "rows": 100_000 }));
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "mv2", "kind": "multiple_variables", "cols": 200, "rows": 100_000 }));
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "xy_base", "kind": "xy", "rows": 100_000, "cols": 1, "replicates": 2 }));
    assert_err_cases(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "mv3", "kind": "multiple_variables", "cols": 150, "rows": 100_000 }), ErrorCode::ResourceLimit),
            ("sheet.duplicate", json!({ "sheet_id": "mv1" }), ErrorCode::ResourceLimit),
            ("sheet.clonePipeline", json!({ "sheet_id": "xy_base", "override_replicates": 400 }), ErrorCode::ResourceLimit),
        ],
    );
}

#[test]
fn s07_11_pdf_export_caps_page_count_and_cumulative_primitives() {
    let (doc, _, _) = dense_graph_doc("1", 9_000, 0.5);
    let mut session = Session::from_document(doc);
    assert!(matches!(
        render_pdf_pages(&vec![ChartScene::new("s-empty", "Empty", 100.0, 100.0, None); MAX_PDF_PAGES + 1], &PdfExportOptions::default()),
        Err(PdfError::ResourceLimit { .. })
    ));

    let scene = session.render_sheet_scene(&SheetId::new("g-1")).unwrap();
    assert!(scene.primitives.len() >= 9_000 && 64 * scene.primitives.len() > MAX_PDF_TOTAL_PRIMITIVES);
    assert_err_cases(
        &mut session,
        &[
            ("export.pdf", json!({ "sheet_ids": vec!["g-1"; MAX_PDF_PAGES + 1] }), ErrorCode::ResourceLimit),
            ("export.pdf", json!({ "sheet_ids": vec!["g-1"; MAX_PDF_PAGES] }), ErrorCode::ResourceLimit),
        ],
    );
    assert_eq!(ok_cmd(&mut session, "export.pdf", json!({ "sheet_ids": ["g-1", "g-1"] })).payload["page_count"], json!(2));
}

#[test]
fn x1_01_layout_item_cap_and_primitive_budget_prevent_amplification() {
    let mut spec = LayoutSpec::default();
    let callout = |id: String, md: &str| LayoutItem::TextCallout {
        id,
        markdown: md.into(),
        bounds_pt: RectPt::new(10.0, 10.0, 40.0, 20.0),
        font_size_pt: 10.0,
    };
    for i in 0..MAX_LAYOUT_ITEMS {
        spec.add_item(callout(format!("t-{i}"), "ok")).unwrap();
    }
    let extra = callout("overflow".into(), "no");
    assert_eq!(spec.add_item(extra.clone()).unwrap_err().max, MAX_LAYOUT_ITEMS);
    spec.items.push(extra);
    assert!(matches!(LayoutSheet::new("l-bad", "Too Many", spec), Err(DocError::TooManyLayoutItems { .. })));

    let mut session = Session::new();
    ok_cmd(&mut session, "layout.create", json!({ "sheet_id": "lay1", "grid_template": [8, 8] }));
    let over_items: Vec<_> = (0..=MAX_LAYOUT_ITEMS)
        .map(|i| json!({ "LiveGraph": { "id": format!("p-{i}"), "graph_sheet_id": "missing", "bounds_pt": { "x": 10.0, "y": 10.0, "width": 50.0, "height": 50.0 }, "scale_percent": 100.0, "badge_override": null } }))
        .collect();
    assert_err_code(&mut session, "layout.setSpec", json!({ "sheet_id": "lay1", "spec": { "items": over_items } }), ErrorCode::ResourceLimit);
    for i in 0..MAX_LAYOUT_ITEMS {
        ok_cmd(
            &mut session,
            "layout.addPanel",
            json!({ "sheet_id": "lay1", "kind": "text", "markdown": format!("P{i}"), "bounds_pt": [10.0, 10.0, 40.0, 20.0] }),
        );
    }
    assert_err_code(
        &mut session,
        "layout.addPanel",
        json!({ "sheet_id": "lay1", "kind": "text", "markdown": "overflow", "bounds_pt": [10.0, 10.0, 40.0, 20.0] }),
        ErrorCode::ResourceLimit,
    );

    let (mut doc, _, _) = dense_graph_doc("dense", 9_000, 1.0);
    let mut amp_spec = LayoutSpec::default();
    for i in 0..MAX_LAYOUT_ITEMS {
        amp_spec
            .add_item(LayoutItem::LiveGraph {
                id: format!("lg-{i}"),
                graph_sheet_id: SheetId::new("g-dense"),
                bounds_pt: RectPt::new(10.0, 10.0, 120.0, 90.0),
                scale_percent: 100.0,
                badge_override: None,
            })
            .unwrap();
    }
    let amp_layout = LayoutSheet::new("lay-amp", "Amplified", amp_spec).unwrap();
    doc.add_layout_sheet(amp_layout.clone()).unwrap();
    assert!(matches!(compile_layout(&amp_layout, &doc), Err(ChartError::ResourceLimit { .. })));
    assert_eq!(Session::from_document(doc).render_sheet_scene(&SheetId::new("lay-amp")).unwrap_err().code, ErrorCode::ResourceLimit);

    let mut tbl_spec = LayoutSpec::default();
    for i in 0..30 {
        tbl_spec
            .add_item(LayoutItem::LiveTable {
                id: format!("lt-{i}"),
                source_sheet_id: SheetId::new("d-tbl"),
                tab_id: None,
                bounds_pt: RectPt::new(10.0, 10.0, 300.0, 350.0),
                selected_rows: None,
                selected_cols: None,
                style: EmbeddedTableStyle::default(),
            })
            .unwrap();
    }
    let tbl_layout = LayoutSheet::new("lay-tbl", "Big Table", tbl_spec).unwrap();
    let mut tbl_doc = ProjectDocument::new("LiveTable Amp").unwrap();
    tbl_doc
        .add_data_sheet(
            DataSheet::new("d-tbl", "Wide Table", TableArchetype::MultipleVariables(MultipleVariablesTable::new(1_000, 20).unwrap())).unwrap(),
        )
        .unwrap();
    tbl_doc.add_layout_sheet(tbl_layout.clone()).unwrap();
    assert!(matches!(compile_layout(&tbl_layout, &tbl_doc), Err(ChartError::ResourceLimit { .. })));

    let (mut sm_doc, _, _) = dense_graph_doc("sm", 5, 2.0);
    let mut ok_spec = LayoutSpec::default();
    for i in 0..4 {
        ok_spec
            .add_item(LayoutItem::LiveGraph {
                id: format!("ok-{i}"),
                graph_sheet_id: SheetId::new("g-sm"),
                bounds_pt: RectPt::new(10.0 + (i as f64) * 100.0, 10.0, 90.0, 90.0),
                scale_percent: 100.0,
                badge_override: None,
            })
            .unwrap();
    }
    let ok_layout = LayoutSheet::new("lay-ok", "Small Layout", ok_spec).unwrap();
    sm_doc.add_layout_sheet(ok_layout.clone()).unwrap();
    assert!(compile_layout(&ok_layout, &sm_doc).unwrap().primitives.len() <= MAX_LAYOUT_PRIMITIVES);
}

#[test]
fn s12_04_panic_guard_converts_unwind_to_internal_panic() {
    let err = guard::run_guarded::<(), _>("render_sheet_scene.test", || panic!("simulated chart panic")).unwrap_err();
    assert!(err.code == ErrorCode::InternalPanic && err.message().contains("simulated chart panic"));
    assert_eq!(cmd::helpers::compile_sheet_scene(Session::new().document(), &SheetId::new("missing")).unwrap_err().code, ErrorCode::NotFound);
}

mod base64_cell_limit_and_manifest {
    use crate::prelude::*;
    use std::error::Error;

    use crate::common::{try_cmd as ok_cmd, try_err_cmd as err_cmd};
    use curvebook_engine::cmd::helpers::{decode_base64, decode_base64_capped, encode_base64};
    use curvebook_format::MAX_ARCHIVE_FILE_BYTES;

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn fa_sec11_02_decode_base64_bounded_non_empty_and_raw_guard() -> TestResult {
        for empty in ["", "   \t\r\n  "] {
            assert_eq!(decode_base64(empty).expect_err("empty").code, ErrorCode::BadInput);
            let err = decode_base64_capped(empty, 1024, "/bytes_base64").expect_err("empty capped");
            assert_eq!((err.code, err.details.as_ref().and_then(|d| d.get("pointer"))), (ErrorCode::BadInput, Some(&json!("/bytes_base64"))));
        }
        assert_eq!(decode_base64_capped(&encode_base64(b"abcd"), 4, "/bytes_base64")?, b"abcd");
        let over = decode_base64_capped(&encode_base64(b"abcde"), 4, "/bytes_base64").expect_err("over cap");
        assert_eq!((over.code, over.details.as_ref().and_then(|d| d.get("pointer"))), (ErrorCode::ResourceLimit, Some(&json!("/bytes_base64"))));
        assert!(decode_base64_capped(&format!("{}\n{}", encode_base64(b"hello"), encode_base64(b"world")), 64, "/p").is_err());
        assert_eq!(decode_base64_capped("AA==  \n", 1, "/bytes_base64")?, vec![0]);
        assert_eq!(decode_base64_capped(&" ".repeat(100_000), 16, "/bytes_base64").expect_err("raw guard").code, ErrorCode::ResourceLimit);

        let mut session = Session::new();
        for cmd_id in ["project.open", "project.instantiateTemplate"] {
            for bad in ["", "   \n\t "] {
                assert_eq!(err_cmd(&mut session, cmd_id, json!({ "bytes_base64": bad }))?.code, ErrorCode::BadInput);
            }
        }
        let oversized_archive_b64 = "A".repeat(MAX_ARCHIVE_FILE_BYTES.div_ceil(3).saturating_mul(4) + 4);
        assert_eq!(err_cmd(&mut session, "project.open", json!({ "bytes_base64": oversized_archive_b64 }))?.code, ErrorCode::ResourceLimit);
        Ok(())
    }

    #[test]
    fn fa_sec11_03_extract_result_tab_enforces_max_project_cells() -> TestResult {
        let mut doc = ProjectDocument::new("Cell Budget")?;
        for id in ["big-1", "big-2"] {
            doc.add_data_sheet(DataSheet::new(
                id,
                id,
                TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 25, 998_000)?),
            )?)?;
        }
        let mut r = ResultSheet::new(AnalysisSpec::new("res-big", "big-1", AnalysisKind::DescriptiveStats(Default::default()))?)?;
        r.status = ResultStatus::UpToDate;
        for (id, rows) in [("big-tab", 100_000), ("fit-tab", 50_000)] {
            r.tabs.push(ResultTab {
                id: id.to_owned(),
                title: id.to_owned(),
                kind: ResultTabKind::MainSummary,
                column_headers: vec![String::from("A"), String::from("B")],
                row_labels: Vec::new(),
                rows: vec![vec![ResultCell::Number { value: 1.0, prefix: None, units: None }; 2]; rows],
                footnotes: Vec::new(),
            });
        }
        doc.add_result_sheet(r)?;

        let mut session = Session::from_document(doc);
        assert_eq!(
            err_cmd(&mut session, "sheet.extractResultTab", json!({ "result_sheet_id": "res-big", "tab_id": "big-tab", "sheet_id": "too-big" }))?
                .code,
            ErrorCode::ResourceLimit
        );
        assert!(session.document().data_sheet(&SheetId::new("too-big")).is_none());

        let ok =
            ok_cmd(&mut session, "sheet.extractResultTab", json!({ "result_sheet_id": "res-big", "tab_id": "fit-tab", "sheet_id": "exact-fit" }))?;
        assert_eq!((ok.payload["sheet_id"].as_str(), session.document().total_allocated_cells()?), (Some("exact-fit"), 50_000_000));
        Ok(())
    }

    #[test]
    fn fa_sec11_10_engine_manifest_excludes_unused_tools_crate() {
        assert!(!include_str!("../../Cargo.toml").contains("curvebook-tools"));
    }
}

mod cell_and_payload_budgets {

    use crate::prelude::*;
    use curvebook_format::{MAX_CSV_FILE_BYTES, MAX_XML_OPAQUE_BYTES};
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn fa_sec12_02_project_cell_budget_enforced_across_import_replace_and_generators() -> TestResult {
        let mut doc = ProjectDocument::new("SEC12-02")?;
        for (id, cols, rows) in [("big-1", 25, 1_000_000), ("big-2", 24, 1_000_000), ("big-3", 100, 9_999)] {
            doc.add_data_sheet(DataSheet::new(id, id, TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, cols, rows)?))?)?;
        }
        doc.add_data_sheet(DataSheet::new("mv-small", "MV Small", TableArchetype::MultipleVariables(MultipleVariablesTable::new(1, 20)?))?)?;
        let small_vals: Vec<f64> = (0..70).map(|r| r as f64).collect();
        doc.add_data_sheet(col_sheet("small", "Small", &[("S", &small_vals)]))?;
        assert_eq!(doc.total_allocated_cells()?, MAX_PROJECT_CELLS - 10);

        let mut session = Session::from_document(doc);
        let csv_20: String = (0..20).map(|i| format!("{i},{}\n", i * 2)).collect();
        let csv_45: String = (0..45).map(|i| format!("{i},{}\n", i * 2)).collect();
        let roles96: Vec<Value> = (0..96)
            .map(|i| {
                if i < 4 {
                    json!("Blank")
                } else {
                    json!({ "role": "treatment", "group_name": "G1", "dilution_x": (i % 12 + 1) as f64, "replicate": 1 })
                }
            })
            .collect();
        let plate_vals: Vec<f64> = (0..96).map(|i| i as f64).collect();
        let tidy_rows: Vec<Value> = (0..20).map(|i| json!(["G1", i as f64, 100.0 + i as f64])).collect();
        let info_before = session.document().info_sheets.len();

        assert_err_cases(
            &mut session,
            &[
                ("table.importCsv", json!({ "sheet_id": "new-csv", "csv": csv_20, "archetype": "column" }), ErrorCode::ResourceLimit),
                (
                    "table.importCsv",
                    json!({ "sheet_id": "small", "csv": csv_45, "archetype": "column", "has_header": false, "replace": true }),
                    ErrorCode::ResourceLimit,
                ),
                ("table.importPlateMap", json!({ "geometry": 96, "values": plate_vals, "roles": roles96 }), ErrorCode::ResourceLimit),
                (
                    "table.importTidyLong",
                    json!({ "headers": ["Group", "X", "Val"], "rows": tidy_rows, "group_col": "Group", "value_col": "Val" }),
                    ErrorCode::ResourceLimit,
                ),
                ("table.simulateXy", json!({ "row_count": 10, "replicates": 2 }), ErrorCode::ResourceLimit),
                ("table.simulateXy", json!({ "sheet_id": "small", "row_count": 30, "replicates": 3 }), ErrorCode::ResourceLimit),
                ("table.randomizeGroups", json!({ "groups": ["Ctrl", "Drug"], "subject_count": 12 }), ErrorCode::ResourceLimit),
                ("table.randomSampleRows", json!({ "source_sheet_id": "small", "sample_size": 20 }), ErrorCode::ResourceLimit),
                (
                    "table.simulateDistributions",
                    json!({ "n_rows": 10, "columns": [{ "name": "A", "distribution": "gaussian", "mean": 0.0, "sd": 1.0 }, { "name": "B", "distribution": "gaussian", "mean": 1.0, "sd": 1.0 }] }),
                    ErrorCode::ResourceLimit,
                ),
                ("table.setCalculatedVariable", json!({ "sheet_id": "mv-small", "title": "CalcOver", "formula": "2" }), ErrorCode::ResourceLimit),
                ("table.paste", json!({ "sheet_id": "small", "mode": "append_rows", "text": csv_20 }), ErrorCode::ResourceLimit),
                (
                    "table.pasteLink",
                    json!({ "target_sheet_id": "small", "source_sheet_id": "mv-small", "mode": "append_rows" }),
                    ErrorCode::ResourceLimit,
                ),
            ],
        );
        assert_eq!((session.document().info_sheets.len(), session.document().total_allocated_cells()?), (info_before, MAX_PROJECT_CELLS - 10));
        Ok(())
    }

    #[test]
    fn fa_sec12_03_inline_payload_byte_ceilings_enforced() -> TestResult {
        let mut session = Session::new();
        let big_csv = "a".repeat(MAX_CSV_FILE_BYTES + 1);
        let big_xml = "a".repeat(MAX_XML_OPAQUE_BYTES + 1);
        assert_err_cases(
            &mut session,
            &[
                ("table.importCsv", json!({ "csv": big_csv }), ErrorCode::ResourceLimit),
                ("table.importTidyLong", json!({ "csv": big_csv, "group_col": 0, "value_col": 1 }), ErrorCode::ResourceLimit),
                ("table.importPzfx", json!({ "xml": big_xml }), ErrorCode::ResourceLimit),
            ],
        );
        Ok(())
    }

    #[test]
    fn explicit_dsl_vm_budget_and_cancellation_propagate_through_engine_recalc() -> TestResult {
        use std::sync::atomic::AtomicBool;

        use curvebook_doc::{AnalysisKind, AnalysisSpec, Cell, NonlinearFitSpec, ResultSheet, ResultStatus, SubcolumnMode, TableArchetype, XyTable};
        use curvebook_engine::dag::recalculate_project_with_report_cancellable;
        use curvebook_fit::dsl::enter_explicit_fit_budget_override;

        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 40)?;
        for r in 0..40 {
            let x = r as f64 * 0.2;
            xy.x_cells[r][0] = Cell::number(x);
            xy.data_sets[0].cells[r][0] = Cell::number(10.0 * (-0.3 * x).exp() + 2.0);
        }
        let ds = DataSheet::new("xy-dsl-budget", "DslBudget", TableArchetype::Xy(xy))?;
        let mut nl = NonlinearFitSpec::new("custom_explicit_budget");
        nl.custom_dsl = Some(String::from("Y = A * exp(-K * X) + B"));
        let spec = AnalysisSpec::new("fit-dsl-budget", "xy-dsl-budget", AnalysisKind::NonlinearRegression(Box::new(nl)))?;

        let mut doc = ProjectDocument::new("Explicit DSL Budget Test")?;
        doc.add_data_sheet(ds)?;
        doc.add_result_sheet(ResultSheet::new(spec)?)?;

        // 1. Tight fit-wide explicit VM budget maps to ErrorCode::ResourceLimit on the result sheet.
        let report_limited = {
            let _cap = enter_explicit_fit_budget_override(400);
            recalculate_project_with_report_cancellable(&mut doc, None)?
        };
        assert_eq!(report_limited.failed_result_sheets.len(), 1);
        let rs = doc.result_sheets.first().ok_or("missing result sheet")?;
        assert!(
            matches!(rs.status, ResultStatus::Failed { code: ErrorCode::ResourceLimit, .. }),
            "expected ResultStatus::Failed with ErrorCode::ResourceLimit, got {:?}",
            rs.status
        );

        // 2. Cooperative cancellation propagates from engine recalculation into curvebook-fit.
        let cancelled = AtomicBool::new(true);
        let cancel_err = recalculate_project_with_report_cancellable(&mut doc, Some(&cancelled))
            .expect_err("recalc with cancelled token must return EngineError::Cancelled");
        assert_eq!(cancel_err.code, ErrorCode::Cancelled);
        assert!(cancel_err.retryable);

        // 3. Normal recalculation without cap or cancellation succeeds.
        let active = AtomicBool::new(false);
        let report_ok = recalculate_project_with_report_cancellable(&mut doc, Some(&active))?;
        assert!(report_ok.failed_result_sheets.is_empty());
        let rs_ok = doc.result_sheets.first().ok_or("missing result sheet")?;
        assert_eq!(rs_ok.status, ResultStatus::UpToDate);
        Ok(())
    }

    #[test]
    fn formula_work_budget_and_cancellation_enforced_in_engine() -> TestResult {
        use std::sync::atomic::AtomicBool;

        use curvebook_doc::{Cell, DataSheet, MultipleVariablesTable, TableArchetype};
        use curvebook_engine::{Caller, dag};

        use super::{assert_err_code, ok_cmd};

        // Build a 10,000-row MultipleVariables sheet; a 3,000-term repeated reference (`A + A + ...`)
        // estimates ~59.99M row ops (> MAX_FORMULA_ROW_OPS = 50M) and must fail with ResourceLimit.
        let n = 10_000_usize;
        let mut mv = MultipleVariablesTable::new(1, n)?;
        mv.variables[0].title = String::from("A");
        for (r, cell) in mv.variables[0].cells.iter_mut().enumerate() {
            *cell = Cell::number((r + 1) as f64);
        }
        let ds = DataSheet::new("mv-budget", "MV Budget", TableArchetype::MultipleVariables(mv))?;
        let mut doc = ProjectDocument::new("Formula Budget Test")?;
        doc.add_data_sheet(ds)?;
        let mut session = Session::from_document(doc);

        let oversized_formula = format!("={}", vec!["A"; 3_000].join(" + "));
        assert_err_code(
            &mut session,
            "table.setCalculatedVariable",
            json!({ "sheet_id": "mv-budget", "title": "Explode", "formula": oversized_formula }),
            ErrorCode::ResourceLimit,
        );

        // Cooperative cancellation on `table.setCalculatedVariable` returns `ErrorCode::Cancelled`.
        let cancelled = AtomicBool::new(true);
        let err = session
            .execute_with_caller(
                "table.setCalculatedVariable",
                json!({ "sheet_id": "mv-budget", "title": "Doubled", "formula": "=A + A" }),
                Caller::Cli,
                &cancelled,
            )
            .expect_err("cancelled setCalculatedVariable must fail");
        assert_eq!(err.code, ErrorCode::Cancelled);

        // Install a valid calculated variable and verify DAG recalculation also honors cancellation.
        ok_cmd(&mut session, "table.setCalculatedVariable", json!({ "sheet_id": "mv-budget", "title": "Doubled", "formula": "=A + A" }));
        let mut doc_clone = session.document().clone();
        let recalc_err =
            dag::recalculate_project_with_report_cancellable(&mut doc_clone, Some(&cancelled)).expect_err("cancelled DAG recalculation must fail");
        assert_eq!(recalc_err.code, ErrorCode::Cancelled);
        Ok(())
    }

    #[test]
    fn mcp_project_save_inline_budget_rejects_before_disk_write_and_clean_state() -> TestResult {
        use std::sync::atomic::AtomicBool;

        use curvebook_doc::Cell;
        use curvebook_engine::cmd::helpers::MAX_MCP_INLINE_RETURN_BYTES;
        use curvebook_engine::{Caller, ExternalPathPolicy};

        use crate::common::TempWorkspace;

        // Generate ~10 MiB of deterministic incompressible ASCII text across cells so the
        // deflated `.curvebook` archive exceeds `MAX_MCP_INLINE_RETURN_BYTES` (6 MiB).
        const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let rows = 200_usize;
        let cell_len = 50 * 1024;
        let mut tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, rows)?;
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        for row in 0..rows {
            let mut buf = String::with_capacity(cell_len);
            for _ in 0..cell_len {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                buf.push(char::from(ALPHABET[(state as usize) & 63]));
            }
            tbl.data_sets[0].cells[row][0] = Cell::text(buf);
        }
        let mut doc = ProjectDocument::new("Oversized MCP Save")?;
        doc.add_data_sheet(DataSheet::new("big-text", "Big Text", TableArchetype::Column(tbl))?)?;

        let ws = TempWorkspace::new("mcp-save-budget");
        let mut session = Session::from_document(doc).with_path_policy(ExternalPathPolicy::workdir(&ws.workdir)?);
        let cancel = AtomicBool::new(false);

        // Dirty the session before attempting the save.
        session.execute("table.setCell", json!({ "sheet_id": "big-text", "row": 0, "col": 0, "value": "dirty-marker" }))?;
        assert!(session.is_dirty());
        assert!(session.file_path().is_none());

        // Empty path fails up front with BadInput rather than ResourceLimit.
        let empty_err = session
            .execute_with_caller("project.save", json!({ "path": "   ", "return_bytes": true }), Caller::Mcp, &cancel)
            .expect_err("empty path must fail with BadInput");
        assert_eq!(empty_err.code, ErrorCode::BadInput);

        // 1. Packed save via Caller::Mcp with return_bytes: true fails BEFORE touching disk or clearing dirty.
        let packed_target = ws.workdir.join("oversized.curvebook");
        let mcp_err = session
            .execute_with_caller("project.save", json!({ "path": "oversized.curvebook", "return_bytes": true }), Caller::Mcp, &cancel)
            .expect_err("MCP inline project.save over 6 MiB must fail");
        assert_eq!(mcp_err.code, ErrorCode::ResourceLimit);
        assert!(!packed_target.exists(), "rejected MCP save must not write packed archive to disk");
        assert!(session.is_dirty(), "rejected MCP save must leave session dirty");
        assert!(session.file_path().is_none(), "rejected MCP save must not bind session file_path");

        // 2. Unpacked save via Caller::Mcp with return_bytes: true also fails BEFORE creating directory or clearing dirty.
        let unpacked_target = ws.workdir.join("oversized.curvebook.d");
        let unpacked_err = session
            .execute_with_caller(
                "project.save",
                json!({ "path": "oversized.curvebook.d", "unpacked": true, "return_bytes": true }),
                Caller::Mcp,
                &cancel,
            )
            .expect_err("MCP inline unpacked project.save over 6 MiB must fail");
        assert_eq!(unpacked_err.code, ErrorCode::ResourceLimit);
        assert!(!unpacked_target.exists(), "rejected MCP unpacked save must not create directory");
        assert!(session.is_dirty(), "rejected MCP unpacked save must leave session dirty");

        // 3. Guarded disk save via Caller::Mcp with default return_bytes (false) succeeds and marks session clean.
        let disk_ok = session.execute_with_caller("project.save", json!({ "path": "oversized.curvebook" }), Caller::Mcp, &cancel)?;
        assert!(disk_ok.payload["bytes_base64"].is_null());
        let saved_len = disk_ok.payload["bytes_len"].as_u64().ok_or("missing bytes_len")? as usize;
        assert!(saved_len > MAX_MCP_INLINE_RETURN_BYTES, "fixture archive must exceed 6 MiB budget");
        assert!(packed_target.is_file());
        assert!(!session.is_dirty());
        assert!(session.file_path().is_some());

        // 4. Non-MCP caller (Caller::Ui) may still request inline bytes alongside path.
        let ui_ok = session.execute_with_caller("project.save", json!({ "path": "ui_copy.curvebook", "return_bytes": true }), Caller::Ui, &cancel)?;
        assert!(ui_ok.payload["bytes_base64"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(ws.workdir.join("ui_copy.curvebook").is_file());
        Ok(())
    }

    #[test]
    fn fast_set_cell_enforces_project_cell_text_budget_and_invalidates_cache() -> TestResult {
        use curvebook_doc::{Cell, CellCoord, CellValue, MAX_PROJECT_CELL_TEXT_BYTES, SheetId};

        let mv = MultipleVariablesTable::new(1, 8)?;
        let mut doc = ProjectDocument::new("Fast SetCell Text Budget")?;
        doc.add_data_sheet(DataSheet::new("mv-text", "MV Text", TableArchetype::MultipleVariables(mv))?)?;
        let mut session = Session::from_document(doc);

        // First edit runs slow path and primes `baseline_verified`.
        session.execute("table.setCell", json!({ "sheet_id": "mv-text", "row": 0, "col": 0, "value": 1.0 }))?;

        // Fill four cells with 64 MiB each via fast path -> exact 256 MiB ceiling.
        let chunk = "a".repeat(MAX_PROJECT_CELL_TEXT_BYTES / 4);
        assert_eq!(chunk.len() * 4, MAX_PROJECT_CELL_TEXT_BYTES);
        for row in 1..=4 {
            session.execute("table.setCell", json!({ "sheet_id": "mv-text", "row": row, "col": 0, "value": chunk }))?;
        }
        assert_eq!(session.document().total_cell_text_bytes()?, MAX_PROJECT_CELL_TEXT_BYTES);

        // Growing by even 1 byte via fast path must fail with ResourceLimit without mutating or poisoning doc.
        let over_err = session
            .execute("table.setCell", json!({ "sheet_id": "mv-text", "row": 5, "col": 0, "value": "x" }))
            .expect_err("fast setCell exceeding MAX_PROJECT_CELL_TEXT_BYTES must fail");
        assert_eq!(over_err.code, ErrorCode::ResourceLimit);
        let sheet = session.document().data_sheet(&SheetId::new("mv-text")).ok_or("missing sheet")?;
        assert_eq!(sheet.cell(CellCoord::new(5, 0, 0)), Some(&Cell::empty()));
        assert_eq!(session.document().total_cell_text_bytes()?, MAX_PROJECT_CELL_TEXT_BYTES);

        // Numeric fast-path edit at exact ceiling still succeeds in O(1) without error.
        session.execute("table.setCell", json!({ "sheet_id": "mv-text", "row": 6, "col": 0, "value": 42.0 }))?;

        // Shrinking cell (4, 0) updates cached text bytes in O(1) so subsequent text grows succeed.
        session.execute("table.setCell", json!({ "sheet_id": "mv-text", "row": 4, "col": 0, "value": "small" }))?;
        session.execute("table.setCell", json!({ "sheet_id": "mv-text", "row": 5, "col": 0, "value": "fits-now" }))?;

        // Undo both edits (restoring exact 256 MiB ceiling) -> cache invalidates and rejects +1 byte again.
        assert!(session.undo()?);
        assert!(session.undo()?);
        let after_undo_err = session
            .execute("table.setCell", json!({ "sheet_id": "mv-text", "row": 5, "col": 0, "value": "x" }))
            .expect_err("after undo restores ceiling, +1 byte must fail");
        assert_eq!(after_undo_err.code, ErrorCode::ResourceLimit);

        // Redo the shrink -> cache invalidates and allows growing text again.
        assert!(session.redo()?);
        session.execute("table.setCell", json!({ "sheet_id": "mv-text", "row": 5, "col": 0, "value": "ok-after-redo" }))?;
        let sheet_after = session.document().data_sheet(&SheetId::new("mv-text")).ok_or("missing sheet")?;
        assert_eq!(sheet_after.cell(CellCoord::new(5, 0, 0)).map(|c| &c.value), Some(&CellValue::Text(String::from("ok-after-redo"))));

        // Shrink large chunks first so slow-path snapshot clone stays lightweight, then verify slow-path invalidation.
        for row in 1..=3 {
            session.execute("table.setCell", json!({ "sheet_id": "mv-text", "row": row, "col": 0, "value": "" }))?;
        }
        session.execute("table.setCells", json!({ "sheet_id": "mv-text", "edits": [{ "row": 1, "col": 0, "value": "slow-path-text" }] }))?;
        session.execute("table.setCell", json!({ "sheet_id": "mv-text", "row": 2, "col": 0, "value": "post-slow-path" }))?;
        let expected = "small".len() + "ok-after-redo".len() + "slow-path-text".len() + "post-slow-path".len();
        assert_eq!(session.document().total_cell_text_bytes()?, expected);
        Ok(())
    }

    #[test]
    fn sheet_creation_and_duplication_count_result_sheet_analyzable_data_cells() -> Result<(), Box<dyn std::error::Error>> {
        use curvebook_doc::{
            AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, DescriptiveSpec, ErrorCode, MAX_PROJECT_CELLS, ProjectDocument,
            ResultSheet, ResultStatus, TableArchetype,
        };

        let mut doc = ProjectDocument::new("Budget With Analyzable Data").unwrap();
        let base_ds =
            DataSheet::new("d-src", "Source", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap()))?;
        doc.add_data_sheet(base_ds)?;

        // Split the budget across two result sheets (each below MAX_SHEET_CELLS) so only
        // `ResultSheet::analyzable_data` holds nearly all of MAX_PROJECT_CELLS.
        let big_cols = 500;
        let big_rows = (MAX_PROJECT_CELLS - 4) / (2 * big_cols);
        for (rid, did) in [("r1", "rs-data-1"), ("r2", "rs-data-2")] {
            let analyzable = DataSheet::new(
                did,
                "Analyzable",
                TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, big_cols, big_rows).unwrap()),
            )?;
            let mut rs = ResultSheet::new(AnalysisSpec::new(rid, "d-src", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
            rs.status = ResultStatus::UpToDate;
            rs.analyzable_data = Some(analyzable);
            doc.add_result_sheet(rs)?;
        }

        let remaining = MAX_PROJECT_CELLS.saturating_sub(doc.total_allocated_cells()?);
        let mut session = Session::from_document(doc);
        let err = session
            .execute("sheet.createData", json!({ "kind": "column", "cols": 1, "rows": remaining + 1 }))
            .expect_err("sheet.createData must count ResultSheet::analyzable_data against MAX_PROJECT_CELLS");
        assert_eq!(err.code, ErrorCode::ResourceLimit);
        Ok(())
    }

    #[test]
    fn cb1538_table_paste_propagates_dot_decimal_override_warning_under_comma_locale() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = Session::new();
        session.execute("sheet.createData", json!({ "sheet_id": "d-paste", "kind": "column", "cols": 1, "rows": 5 }))?;
        session.execute("sheet.createData", json!({ "sheet_id": "d-trans", "kind": "column", "cols": 5, "rows": 1 }))?;

        let block = "1.234\n0.567\n12.34\n2.5\n1.250";
        let outcome = session.execute(
            "table.paste",
            json!({
                "sheet_id": "d-paste",
                "text": block,
                "delimiter": ";",
                "decimal_separator": ",",
                "anchor": { "row": 0, "col": 0, "subcol": 0 }
            }),
        )?;
        assert!(
            outcome.warnings.iter().any(|w| w.contains("dot-decimal")),
            "table.paste must propagate dot-decimal override warning, got {:?}",
            outcome.warnings
        );
        let ds = session.document().data_sheet(&SheetId::new("d-paste")).ok_or("missing d-paste")?;
        for (row, expected) in [1.234, 0.567, 12.34, 2.5, 1.25].into_iter().enumerate() {
            assert_eq!(ds.cell(CellCoord::new(row, 0, 0)).and_then(curvebook_doc::Cell::active_number), Some(expected), "row {row}");
        }

        let trans_outcome = session.execute(
            "table.pasteTranspose",
            json!({
                "sheet_id": "d-trans",
                "text": block,
                "delimiter": ";",
                "decimal_separator": ",",
                "anchor": { "row": 0, "col": 0, "subcol": 0 }
            }),
        )?;
        assert!(
            trans_outcome.warnings.iter().any(|w| w.contains("dot-decimal")),
            "table.pasteTranspose must propagate dot-decimal override warning, got {:?}",
            trans_outcome.warnings
        );
        let ds_t = session.document().data_sheet(&SheetId::new("d-trans")).ok_or("missing d-trans")?;
        for (col, expected) in [1.234, 0.567, 12.34, 2.5, 1.25].into_iter().enumerate() {
            assert_eq!(ds_t.cell(CellCoord::new(0, col, 0)).and_then(curvebook_doc::Cell::active_number), Some(expected), "col {col}");
        }
        Ok(())
    }

    #[test]
    fn cb1594_unpacked_project_save_checks_fingerprint_under_write_lock() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        use curvebook_doc::ErrorCode;
        use curvebook_platform::acquire_path_write_lock;

        let dir = TempDir::try_new("cb1594-unpacked-lock")?;
        let unpacked_path = dir.child("race.curvebook.d");

        let mut sess_a = Session::new();
        sess_a.execute("sheet.createData", json!({ "sheet_id": "d1", "kind": "column", "cols": 1, "rows": 2 }))?;
        sess_a.execute("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 1.0 }))?;
        sess_a.execute("project.save", json!({ "path": unpacked_path.to_string_lossy(), "unpacked": true }))?;
        assert!(!sess_a.is_dirty());
        assert!(sess_a.file_fingerprint().is_some());

        let mut sess_ext = Session::new();
        sess_ext.execute("project.open", json!({ "path": unpacked_path.to_string_lossy(), "unpacked": true }))?;
        sess_ext.execute("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 999.0 }))?;

        // Edit in sess_a, then hold the unpacked project write lock while sess_a tries to save.
        sess_a.execute("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 42.0 }))?;
        assert!(sess_a.is_dirty());

        let lock = acquire_path_write_lock(&unpacked_path)?;
        let started = Arc::new(AtomicBool::new(false));
        let started_bg = Arc::clone(&started);
        let save_path_str = unpacked_path.to_string_lossy().into_owned();
        let handle = std::thread::spawn(move || {
            started_bg.store(true, Ordering::SeqCst);
            let res = sess_a.execute("project.save", json!({ "path": save_path_str, "unpacked": true }));
            (sess_a, res)
        });
        while !started.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(40));

        // Mutate the unpacked folder on disk while holding the lock, simulating an external writer
        // or VCS checkout modifying the project before the waiting save acquires the lock.
        let mut ext_doc = sess_ext.document().clone();
        ext_doc.title = String::from("External Checkout");
        let ext_bytes = curvebook_format::save_project_bytes(&ext_doc)?;
        let zip = curvebook_format::ZipArchive::from_bytes(&ext_bytes)?;
        for (rel, bytes) in zip.iter() {
            let dest = unpacked_path.join(rel);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&dest, bytes)?;
        }
        drop(lock);

        let (sess_a, res) = handle.join().map_err(|_| "writer thread panicked")?;
        let err = res.expect_err("waiting unpacked save must observe external edit under lock");
        assert_eq!(err.code, ErrorCode::Conflict);
        assert_eq!(err.details.as_ref().and_then(|d| d.get("conflict_kind")).and_then(|v| v.as_str()), Some("external_modification"));
        assert!(sess_a.is_dirty(), "conflicted unpacked save must preserve dirty flag");

        let reopened = curvebook_format::open_project_unpacked_dir(&unpacked_path)?;
        assert_eq!(reopened.title, "External Checkout");
        let cell_val = reopened
            .data_sheet(&SheetId::new("d1"))
            .and_then(|ds| ds.cell(CellCoord::new(0, 0, 0)))
            .and_then(curvebook_doc::Cell::active_number);
        assert_eq!(cell_val, Some(999.0));
        Ok(())
    }
}
