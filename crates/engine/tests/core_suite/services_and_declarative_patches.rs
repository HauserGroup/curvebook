//! Regression tests for shared `curvebook_engine::services` (artifact export, project/sheet
//! inspection, atomic batch execution with eviction-safe rollback) and declarative serde enum
//! aliases + strict `#[serde(deny_unknown_fields)]` patch structs in `cmd::{analysis,graph}`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use std::sync::atomic::AtomicBool;

use curvebook_engine::services::{
    DocumentExportFormat, EmfSheetKind, ExportArtifactFormat, ExportArtifactRequest, ExportOptionsSpec, ExportTarget, RasterSizingPolicy,
    export_document_artifact, inspect_project_summary, inspect_sheet_detail,
};
use curvebook_engine::{BatchCommandStep, MAX_UNDO_ENTRIES};
use curvebook_format::CsvOptions;
use curvebook_pdf::PdfExportOptions;
use curvebook_render::MAX_RASTER_DIM_PX;
use curvebook_svg::SvgExportOptions;
use serde::Serialize;
use serde::de::DeserializeOwned;

fn build_demo_session() -> Session {
    let mut session = Session::new();
    run_cmds(
        &mut session,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "xy_1", "title": "Dose", "kind": "xy", "rows": 5, "cols": 1, "replicates": 2, "auto_info": true, "auto_graph": true }),
            ),
            ("table.setXCells", json!({ "sheet_id": "xy_1", "values": [1.0, 2.0, 3.0, 4.0, 5.0] })),
            (
                "table.setCells",
                json!({ "sheet_id": "xy_1", "edits": [{ "row": 0, "col": 0, "subcol": 0, "value": 2.1 }, { "row": 0, "col": 0, "subcol": 1, "value": 2.3 }, { "row": 1, "col": 0, "subcol": 0, "value": 4.0 }, { "row": 1, "col": 0, "subcol": 1, "value": 4.2 }, { "row": 2, "col": 0, "subcol": 0, "value": 6.1 }, { "row": 2, "col": 0, "subcol": 1, "value": 5.9 }, { "row": 3, "col": 0, "subcol": 0, "value": 8.2 }, { "row": 3, "col": 0, "subcol": 1, "value": 7.9 }, { "row": 4, "col": 0, "subcol": 0, "value": 10.0 }, { "row": 4, "col": 0, "subcol": 1, "value": 10.2 }] }),
            ),
        ],
    );
    session
}

#[test]
fn atomic_batch_rollback_survives_undo_stack_eviction() {
    let mut session = build_demo_session();
    let (baseline_doc, baseline_undo, baseline_redo, baseline_dirty) =
        (session.document().clone(), session.undo_depth(), session.redo_depth(), session.is_dirty());

    let total_mutations = MAX_UNDO_ENTRIES + 12;
    let mut steps: Vec<BatchCommandStep> = (0..total_mutations)
        .map(|i| {
            BatchCommandStep::new(
                "table.setCells",
                json!({ "sheet_id": "xy_1", "edits": [{ "row": 0, "col": 0, "subcol": 0, "value": 100.0 + i as f64 }] }),
            )
        })
        .collect();
    steps.push(BatchCommandStep::new("table.setCells", json!({ "sheet_id": "missing_sheet", "edits": [{ "row": 0, "col": 0, "value": 1.0 }] })));

    let err = session.execute_batch_atomic(&steps, Caller::Ui, &AtomicBool::new(false)).expect_err("failing batch must roll back");
    assert_eq!(
        (err.failed_index, err.failed_command_id.as_str(), err.error.code, err.completed_before_failure.len()),
        (total_mutations, "table.setCells", ErrorCode::NotFound, total_mutations)
    );
    assert!(err.persisted_filesystem_steps.is_empty());
    assert_eq!(
        (session.document(), session.undo_depth(), session.redo_depth(), session.is_dirty()),
        (&baseline_doc, baseline_undo, baseline_redo, baseline_dirty)
    );
}

#[test]
fn atomic_batch_commit_collapses_undo_readonly_stays_clean_and_cancel_rolls_back() {
    let mut session = Session::from_document(build_demo_session().document().clone());
    let cancel = AtomicBool::new(false);
    let undo_before = session.undo_depth();

    let ro_steps = vec![BatchCommandStep::new("project.inspect", json!({})), BatchCommandStep::new("project.inspect", json!({ "sheet_id": "xy_1" }))];
    assert_eq!(session.execute_batch_atomic(&ro_steps, Caller::Ui, &cancel).unwrap().len(), 2);
    assert!(!session.is_dirty() && session.undo_depth() == undo_before);

    let before_batch_doc = session.document().clone();
    let mut_steps = vec![
        BatchCommandStep::new("sheet.rename", json!({ "sheet_id": "xy_1", "title": "Renamed 1" })),
        BatchCommandStep::new("sheet.rename", json!({ "sheet_id": "xy_1", "title": "Renamed 2" })),
        BatchCommandStep::new("sheet.rename", json!({ "sheet_id": "xy_1", "title": "Renamed 3" })),
    ];
    assert_eq!(session.execute_batch_atomic(&mut_steps, Caller::Ui, &cancel).unwrap().len(), 3);
    assert!(session.is_dirty() && session.undo_depth() == undo_before + 1);
    assert!(session.undo().unwrap() && session.document() == &before_batch_doc);

    let cancel_err = session.execute_batch_atomic(&mut_steps, Caller::Ui, &AtomicBool::new(true)).expect_err("cancelled batch must fail");
    assert_eq!((cancel_err.failed_index, cancel_err.error.code), (0, ErrorCode::Cancelled));
    assert_eq!(session.document(), &before_batch_doc);
}

#[test]
fn export_service_guards_failed_results_caps_rasters_and_exports_all_graphs_pdf() {
    let mut session = build_demo_session();
    run_cmds(
        &mut session,
        &[
            ("analysis.run", json!({ "source_sheet_id": "xy_1", "sheet_id": "res_1", "kind": "linear_regression" })),
            ("graph.create", json!({ "sheet_id": "g_extra", "data_sheet_id": "xy_1", "kind": "xy", "title": "Second Graph" })),
            ("layout.create", json!({ "sheet_id": "lay_1", "title": "Figure 1" })),
        ],
    );
    let graph_id = session.document().graph_sheets[0].id.clone();
    let res_id = SheetId::try_new("res_1").unwrap();

    let pdf_all = export_document_artifact(
        session.document(),
        &ExportArtifactRequest {
            target: ExportTarget::AutoOrExplicit(None),
            format: ExportArtifactFormat::Pdf { options: PdfExportOptions::default(), all_graphs: true, sheet_ids: None },
            strict: false,
        },
        None,
        "test.pdf.all",
    )
    .unwrap();
    assert_eq!((pdf_all.target_id.as_str(), pdf_all.page_count), ("all", 3));
    assert!(pdf_all.bytes.starts_with(b"%PDF-"));

    let svg = export_document_artifact(
        session.document(),
        &ExportArtifactRequest {
            target: ExportTarget::Explicit(graph_id.clone()),
            format: ExportArtifactFormat::Svg { options: SvgExportOptions::default() },
            strict: false,
        },
        None,
        "test.svg",
    )
    .unwrap();
    assert!(svg.into_utf8_string().unwrap().contains("<svg"));

    let emf = export_document_artifact(
        session.document(),
        &ExportArtifactRequest {
            target: ExportTarget::Explicit(graph_id.clone()),
            format: ExportArtifactFormat::Emf { require_kind: Some(EmfSheetKind::Graph) },
            strict: false,
        },
        None,
        "test.emf",
    )
    .unwrap();
    assert!(emf.bytes.len() > 80);

    let strict_err = export_document_artifact(
        session.document(),
        &ExportArtifactRequest {
            target: ExportTarget::Explicit(graph_id.clone()),
            format: ExportArtifactFormat::Png {
                width_px: None,
                height_px: None,
                dpi: Some(3000),
                sizing: RasterSizingPolicy::StrictLimits,
                transparent_bg: false,
                grayscale: false,
            },
            strict: false,
        },
        None,
        "test.png.strict",
    )
    .unwrap_err();
    assert_eq!(strict_err.code, ErrorCode::ResourceLimit);

    let capped = export_document_artifact(
        session.document(),
        &ExportArtifactRequest {
            target: ExportTarget::Explicit(graph_id),
            format: ExportArtifactFormat::Png {
                width_px: None,
                height_px: None,
                dpi: Some(3000),
                sizing: RasterSizingPolicy::CapToLimits { default_dpi: 150 },
                transparent_bg: false,
                grayscale: false,
            },
            strict: false,
        },
        None,
        "test.png.capped",
    )
    .unwrap();
    let meta = capped.raster.unwrap();
    assert!(capped.bytes.starts_with(b"\x89PNG\r\n\x1a\n") && meta.width_px <= MAX_RASTER_DIM_PX && meta.height_px <= MAX_RASTER_DIM_PX);

    let tidy_err = export_document_artifact(
        session.document(),
        &ExportArtifactRequest {
            target: ExportTarget::Explicit(res_id.clone()),
            format: ExportArtifactFormat::Csv { options: CsvOptions::default(), tab_id: Some(String::from("summary")), tab_index: None, tidy: true },
            strict: false,
        },
        None,
        "test.csv.tidy_conflict",
    )
    .unwrap_err();
    assert_eq!(tidy_err.code, ErrorCode::BadInput);

    let project_json = export_document_artifact(
        session.document(),
        &ExportArtifactRequest { target: ExportTarget::AutoOrExplicit(None), format: ExportArtifactFormat::Json { pretty: false }, strict: false },
        None,
        "test.json.project",
    )
    .unwrap();
    assert_eq!(project_json.target_id, "project");
    assert!(serde_json::from_str::<Value>(&project_json.into_utf8_string().unwrap()).unwrap().get("data_sheets").is_some());

    let mut failed_doc = session.document().clone();
    failed_doc.result_sheet_mut(&res_id).unwrap().status =
        ResultStatus::Failed { code: ErrorCode::InternalError, message: String::from("synthetic convergence failure") };
    let failed_csv = export_document_artifact(
        &failed_doc,
        &ExportArtifactRequest {
            target: ExportTarget::Explicit(res_id),
            format: ExportArtifactFormat::Csv { options: CsvOptions::default(), tab_id: None, tab_index: None, tidy: false },
            strict: false,
        },
        None,
        "test.csv.failed",
    )
    .unwrap_err();
    assert_eq!(failed_csv.code, ErrorCode::BadInput);
}

#[test]
fn inspect_services_match_project_inspect_and_sheet_detail() {
    let mut session = build_demo_session();
    let cmd_out = ok_cmd(&mut session, "project.inspect", json!({ "sheet_id": "xy_1" }));
    let focus_id = SheetId::try_new("xy_1").unwrap();
    let summary = inspect_project_summary(session.document(), session.is_dirty(), session.file_path(), Some(&focus_id)).unwrap();
    assert_eq!(summary.to_project_inspect_json(), cmd_out.payload);

    let detail = inspect_sheet_detail(session.document(), &focus_id, true).unwrap();
    assert_eq!((&detail["section"], &detail["id"]), (&json!("Data"), &json!("xy_1")));
    assert!(detail["csv_preview"].as_str().is_some_and(|s| s.contains("2.1")));

    // AUD-02-12: ExportOptionsSpec CSV with tab_index targets ResultSheet even when DataSheet is active.
    let mut s_tab = session_with("TabIdx", vec![col_sheet("col-1", "Groups", &[("A", &[1.0, 2.0, 3.0]), ("B", &[4.0, 5.0, 6.0])])]);
    run_cmds(
        &mut s_tab,
        &[
            ("stats.run", json!({ "sheet_id": "res-1", "source_sheet_id": "col-1", "kind": "descriptive" })),
            ("sheet.select", json!({ "sheet_id": "col-1" })),
        ],
    );
    assert_eq!(s_tab.document().active_sheet_id.as_ref().map(SheetId::as_str), Some("col-1"));
    let mut opts = ExportOptionsSpec::new(DocumentExportFormat::Csv);
    (opts.tidy, opts.tab_index) = (false, Some(0));
    let art = export_document_artifact(s_tab.document(), &opts.into_artifact_request(s_tab.document(), true).unwrap(), None, "test.csv").unwrap();
    assert!(art.target_id == "res-1" && !art.into_utf8_string().unwrap().trim().is_empty());

    // AUD-02-17: project.inspect counts Normalize hooked anchors.
    let mut doc_hk = session_with("Hk", vec![col_sheet("col-1", "G", &[("A", &[10.0, 50.0, 90.0])])]).document().clone();
    let mut info = InfoSheet::new_preseeded(SheetId::new("info-1"), "Anchors").unwrap();
    info.set_constant("Zero", ConstantValue::Number(0.0), None).unwrap();
    info.set_constant("Hundred", ConstantValue::Number(100.0), None).unwrap();
    doc_hk.add_info_sheet(info).unwrap();
    let hk_spec = AnalysisSpec::new(
        "res-norm",
        "col-1",
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
            zero_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant {
                info_sheet_id: Some(SheetId::new("info-1")),
                constant_name: "Zero".into(),
            }),
            hundred_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant {
                info_sheet_id: Some(SheetId::new("info-1")),
                constant_name: "Hundred".into(),
            }),
            output_percent: true,
            per_data_set: true,
        }),
    )
    .unwrap();
    doc_hk.add_result_sheet(ResultSheet::new(hk_spec).unwrap()).unwrap();
    assert_eq!(ok_cmd(&mut Session::from_document(doc_hk), "project.inspect", json!({})).payload["result_sheets"][0]["hook_count"], 2);

    // AUD-13-19: analysis.exportJson and table.exportCsv preserve eliminated_outliers, pred bands, analyzable_data, and footnotes.
    let mut doc_exp = ProjectDocument::new("Export Fidelity").unwrap();
    let raw_ds = DataSheet::new("xy-1", "Raw", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 2).unwrap())).unwrap();
    doc_exp.add_data_sheet(raw_ds.clone()).unwrap();
    let mut res_exp =
        ResultSheet::new(AnalysisSpec::new("res-exp", "xy-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default())).unwrap()).unwrap();
    res_exp.status = ResultStatus::UpToDate;
    res_exp.tabs.push(ResultTab {
        id: "summary".into(),
        title: "Summary".into(),
        kind: ResultTabKind::MainSummary,
        column_headers: vec!["Metric".into(), "Value".into()],
        row_labels: vec!["r0".into()],
        rows: vec![vec![ResultCell::Text("Slope".into()), ResultCell::Number { value: 2.0, prefix: None, units: None }]],
        footnotes: vec!["Footnote: 95% bands included.".into()],
    });
    res_exp.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: "linear".into(),
        converged: true,
        ambiguous: false,
        points: vec![CurveSamplePoint { x: 1.0, y: 2.0, ci_lower: Some(1.8), ci_upper: Some(2.2), pred_lower: Some(1.2), pred_upper: Some(2.8) }],
    });
    res_exp.eliminated_outliers.push(SourceCellId { sheet_id: SheetId::new("xy-1"), row: 1, col: 0, subcol: 0 });
    res_exp.analyzable_data = Some(raw_ds);
    doc_exp.add_result_sheet(res_exp).unwrap();
    let mut s_exp = Session::from_document(doc_exp);
    let parsed: Value =
        serde_json::from_str(ok_cmd(&mut s_exp, "analysis.exportJson", json!({ "sheet_id": "res-exp" })).payload["json"].as_str().unwrap()).unwrap();
    assert_eq!(parsed["eliminated_outliers"].as_array().unwrap().len(), 1);
    assert!(parsed["analyzable_data"].is_object());
    assert_eq!(
        (&parsed["fitted_curves"][0]["points"][0]["pred_lower"], &parsed["fitted_curves"][0]["points"][0]["pred_upper"]),
        (&json!(1.2), &json!(2.8))
    );
    assert_eq!(parsed["tabs"][0]["footnotes"][0], "Footnote: 95% bands included.");
    let csv_str = ok_cmd(&mut s_exp, "table.exportCsv", json!({ "sheet_id": "res-exp" })).payload["csv"].as_str().unwrap().to_owned();
    for needle in ["pred_lower", "pred_upper", "1.2", "2.8", "eliminated_outlier", "Footnote: 95% bands included."] {
        assert!(csv_str.contains(needle), "missing `{needle}` in CSV");
    }
}

fn check_alias<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(val: T, canonical: &str, alias: &str) {
    assert_eq!(serde_json::to_value(&val).unwrap(), json!(canonical));
    assert_eq!(serde_json::from_value::<T>(json!(alias)).unwrap(), val);
}

#[test]
fn doc_enum_aliases_preserve_canonical_serialization_and_graph_patches_reject_unknown_fields() {
    check_alias(FramePreset::OpenL, "OpenL", "open_l");
    check_alias(TickDirection::Inside, "Inside", "inside");
    check_alias(ErrorBarMetric::Sem, "Sem", "sem");
    check_alias(CldOrdering::AscendingMean, "AscendingMean", "ascending");
    check_alias(GlmFamily::Logistic, "Logistic", "logistic");
    check_alias(GlmFamily::NegativeBinomial, "NegativeBinomial", "negative_binomial");
    check_alias(GlmFamily::NegativeBinomial, "NegativeBinomial", "negbin");
    check_alias(GlmFamily::NegativeBinomial, "NegativeBinomial", "nb");
    check_alias(ClusterDistance::Euclidean, "Euclidean", "l2");
    check_alias(ClusterLinkage::Upgma, "Upgma", "average");
    check_alias(CoxTieMethod::Efron, "Efron", "efron");
    check_alias(WeightingScheme::RelativeSquare, "RelativeSquare", "1/y2");
    check_alias(ErrorPropagationMode::ReplicateEndpoints, "ReplicateEndpoints", "asymmetric");
    check_alias(MathTransformPreset::Log10, "Log10", "log10");

    let mut session = build_demo_session();
    let graph_id = session.document().graph_sheets[0].id.as_str().to_owned();
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": &graph_id, "x_axis": { "scale": "log10", "title": "Log Dose" } }));
    let _ = assert_bad_input(&mut session, "graph.setAxes", json!({ "sheet_id": &graph_id, "x_axis": { "nonexistent_axis_key": true } }));
    let _ = assert_bad_input(
        &mut session,
        "graph.setSeries",
        json!({ "sheet_id": &graph_id, "series": [{ "index": 0, "marker": { "shape": "diamond", "bogus_field": 123 } }] }),
    );
}

#[test]
fn r19_7_engine_diagnostics_summary_cell_details_export_and_horizontal_service() {
    let mut doc = ProjectDocument::new("R19.7 Engine Diagnostics").unwrap();
    let model = curvebook_fit::get_builtin_model("log_agonist_vs_response_4pl").unwrap();
    let xs = [-9.0_f64, -8.5, -8.0, -7.5, -7.0, -6.5, -6.0, -5.5];

    let mut xy = XyTable::new(SubcolumnMode::Single, 3, xs.len()).unwrap();
    xy.data_sets[0].title = String::from("ACTIVE");
    xy.data_sets[1].title = String::from("VEHICLE");
    xy.data_sets[2].title = String::from("PARTIAL");

    for (r, &x) in xs.iter().enumerate() {
        let noise = if r % 2 == 0 { 0.25 } else { -0.25 };
        xy.set_x_cell(r, curvebook_doc::Cell::number(x)).unwrap();
        xy.data_sets[0].cells[r][0] = curvebook_doc::Cell::number(model.eval(&[x], &[5.0, 95.0, -7.2, 1.1], 0).unwrap() + noise);
        xy.data_sets[1].cells[r][0] = curvebook_doc::Cell::number(10.0 + if r % 2 == 0 { 0.04 } else { -0.04 });
        let partial_noise = if r % 2 == 0 { 0.05 } else { -0.05 };
        xy.data_sets[2].cells[r][0] = curvebook_doc::Cell::number(model.eval(&[x], &[5.0, 200.0, -4.0, 1.0], 2).unwrap() + partial_noise);
    }
    doc.add_data_sheet(DataSheet::new("xy-r197", "Panel", TableArchetype::Xy(xy)).unwrap()).unwrap();

    let mut session = Session::from_document(doc);
    let run_out = session
        .execute(
            "fit.run",
            json!({
                "sheet_id": "fit-r197",
                "source_sheet_id": "xy-r197",
                "kind": "log_agonist_vs_response_4pl",
                "profile_likelihood_ci": false
            }),
        )
        .unwrap();

    let failing = run_out.payload["failing_datasets"].as_array().expect("failing_datasets array");
    let failing_names: Vec<&str> = failing.iter().filter_map(|v| v.as_str()).collect();
    assert!(failing_names.contains(&"VEHICLE"), "expected VEHICLE in failing_datasets: {failing_names:?}");
    let summary_str = run_out.payload["failing_datasets_summary"].as_str().expect("failing_datasets_summary");
    assert!(summary_str.contains("Ambiguous / unbounded fits in "), "unexpected summary: {summary_str}");
    assert!(summary_str.contains("VEHICLE"), "unexpected summary: {summary_str}");

    let cell_details = run_out.payload["cell_details"].as_array().expect("cell_details with raw solver iterates");
    assert!(!cell_details.is_empty(), "expected raw iterates preserved in payload.cell_details");

    // Verify JSON export also retains `cell_details` cleanly.
    let export_out = session.execute("analysis.exportJson", json!({ "sheet_id": "fit-r197", "pretty": false })).unwrap();
    let exported_json = export_out.payload["json"].as_str().expect("json payload");
    let parsed: serde_json::Value = serde_json::from_str(exported_json).unwrap();
    assert!(parsed["cell_details"].as_array().is_some_and(|arr| !arr.is_empty()));

    // Verify diagnostics-only Compare vs. Horizontal Line service entrypoint.
    let before_doc = session.document().clone();
    let report = curvebook_engine::services::compare_result_vs_horizontal_line(session.document(), &"fit-r197".into()).unwrap();
    assert_eq!(session.document(), &before_doc, "horizontal-line diagnostic must never mutate document or exclude datasets");

    let vehicle = report.per_dataset.iter().find(|d| d.label == "VEHICLE").unwrap();
    assert_eq!(vehicle.classification, curvebook_fit::HorizontalLineClassification::NotDistinguishableFromHorizontalLine);
    let partial = report.per_dataset.iter().find(|d| d.label == "PARTIAL").unwrap();
    assert_eq!(partial.classification, curvebook_fit::HorizontalLineClassification::IncompleteOrUnboundedCurve);
}

#[test]
fn set_series_palette_slot_without_color_recolors_series_to_slot_swatch() {
    let mut session = build_demo_session();
    let graph_id = session.document().graph_sheets[0].id.as_str().to_owned();
    let before = session.document().graph_sheets[0].spec.series[0].clone();
    let palette = session.document().graph_sheets[0].spec.palette;
    assert_ne!(before.palette_slot, Some(3));

    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": &graph_id, "series_index": 0, "palette_slot": 3 }));
    let after = session.document().graph_sheets[0].spec.series[0].clone();
    let mut expected = before.clone();
    expected.bind_palette_slot(palette, 3);
    assert_eq!(after.palette_slot, Some(3));
    assert_ne!(after.gdo, before.gdo, "binding a new slot must repaint the series, not only relabel it");
    assert_eq!(after.gdo, expected.gdo);

    // An explicit colour in the same patch wins over the slot swatch.
    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": &graph_id, "series_index": 0, "color": "#112233", "palette_slot": 1 }));
    let mut custom = after.clone();
    custom.set_custom_color(curvebook_palette::Rgba8::rgb(0x11, 0x22, 0x33));
    let painted = &session.document().graph_sheets[0].spec.series[0];
    assert_eq!((painted.palette_slot, &painted.gdo), (Some(1), &custom.gdo));
}

#[test]
fn split_roots_enforce_directional_host_writes_save_exporter_and_user_equations() {
    use curvebook_engine::{ErrorCode, ExternalPathPolicy, Session};
    use curvebook_format::registry::FormatRegistry;

    let base = std::env::temp_dir().join(format!("cb-split-roots-engine-suite-{}", std::process::id()));
    let read_dir = base.join("raw");
    let write_dir = base.join("out");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&read_dir).unwrap();
    std::fs::create_dir_all(&write_dir).unwrap();

    let policy = ExternalPathPolicy::split_roots(std::slice::from_ref(&read_dir), std::slice::from_ref(&write_dir)).unwrap();
    let mut session = Session::new().with_path_policy(policy.clone());

    // CB-1252: validate_host_write_path must reject read-root paths and accept relative/write-root paths.
    let read_target = read_dir.join("bad.png");
    let err = session.validate_host_write_path(&read_target.to_string_lossy()).unwrap_err();
    assert_eq!(err.code, ErrorCode::PathEscape);
    let ro_session = Session::new().with_path_policy(ExternalPathPolicy::split_roots(std::slice::from_ref(&read_dir), &[]).unwrap());
    assert_eq!(ro_session.validate_host_write_path("rel.png").unwrap_err().code, ErrorCode::PathEscape);
    let ok_write = session.validate_host_write_path("rel.png").unwrap();
    assert!(std::path::Path::new(&ok_write).starts_with(write_dir.canonicalize().unwrap()));

    // CB-1302: resolve_project_save_exporter_with_policy must accept write-root paths without explicit format.
    let reg = FormatRegistry::default_registry();
    let abs_save = write_dir.join("study.curvebook");
    let exp = curvebook_engine::services::resolve_project_save_exporter_with_policy(&policy, &reg, None, &abs_save.to_string_lossy())
        .expect("write-root save path without explicit format must resolve");
    assert_eq!(exp.descriptor().id, "curvebook");
    let bad_exp =
        curvebook_engine::services::resolve_project_save_exporter_with_policy(&policy, &reg, None, &read_dir.join("bad.curvebook").to_string_lossy())
            .err()
            .expect("read-root save path must fail");
    assert_eq!(bad_exp.code, ErrorCode::PathEscape);

    // CB-1259 + CB-1359: UserEquationLibrary shares one canonical default store under disjoint SplitRoots
    // so save -> list -> get -> fit.run -> delete all round-trip against the write-root store.
    let list_out = session.execute("fit.listUserEquations", json!({})).expect("listUserEquations under disjoint split roots");
    assert_eq!(list_out.payload["count"], json!(0));
    let save_out = session
        .execute(
            "fit.saveUserEquation",
            json!({
                "id": "custom_split_eq",
                "name": "Custom Split Eq",
                "dsl_source": "Y = M * X + B"
            }),
        )
        .expect("saveUserEquation under disjoint split roots");
    assert_eq!(save_out.payload["equation"]["id"], json!("custom_split_eq"));
    assert!(write_dir.join("user_equations.json").is_file());
    assert!(!read_dir.join("user_equations.json").exists());

    let list_after = session.execute("fit.listUserEquations", json!({})).expect("listUserEquations must see saved equation");
    assert_eq!(list_after.payload["count"], json!(1));
    let get_out = session.execute("fit.getUserEquation", json!({ "id": "custom_split_eq" })).expect("getUserEquation must see saved equation");
    assert_eq!(get_out.payload["equation"]["id"], json!("custom_split_eq"));

    session.execute("sheet.createData", json!({ "sheet_id": "xy-split", "title": "XY", "kind": "xy" })).unwrap();
    for (r, (x, y)) in [(0.0, 1.0), (1.0, 3.0), (2.0, 5.0), (3.0, 7.0)].into_iter().enumerate() {
        session.execute("table.setXCells", json!({ "sheet_id": "xy-split", "edits": [{ "row": r, "value": x }] })).unwrap();
        session.execute("table.setCell", json!({ "sheet_id": "xy-split", "row": r, "col": 0, "value": y })).unwrap();
    }
    let fit_out = session
        .execute("fit.run", json!({ "sheet_id": "fit-split", "source_sheet_id": "xy-split", "kind": "custom_split_eq" }))
        .expect("fit.run shorthand must resolve user equation under disjoint SplitRoots");
    assert_eq!(fit_out.payload["equation_id"], json!("custom_split_eq"));

    let del_out =
        session.execute("fit.deleteUserEquation", json!({ "id": "custom_split_eq" })).expect("deleteUserEquation under disjoint split roots");
    assert_eq!(del_out.payload["deleted"], json!(true));
    assert_eq!(session.execute("fit.listUserEquations", json!({})).unwrap().payload["count"], json!(0));

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn unpacked_save_reports_nonzero_bytes_len_and_export_targets_and_csv_tab_validation() {
    use curvebook_engine::services::{
        ExportArtifactFormat, ExportArtifactRequest, ExportTarget, export_document_artifact, resolve_json_target_by_name_or_id,
    };
    use curvebook_engine::{ErrorCode, Session};

    let dir = crate::common::TempDir::new("declarative_patch_regression");
    let unpacked_dir = dir.child("study.curvebook.d");
    let mut session = Session::new();
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d1", "title": "Data 1", "kind": "column", "cols": 2, "rows": 4 }));
    for (r, (a, b)) in [(10.0, 20.0), (11.0, 21.0), (12.0, 22.0), (10.5, 20.5)].into_iter().enumerate() {
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 0, "value": a }));
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 1, "value": b }));
    }
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "unpaired_t" }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "title": "Plot Alpha" }));
    ok_cmd(&mut session, "layout.create", json!({ "sheet_id": "l1", "title": "Figure Layout" }));

    // unpacked `.curvebook.d/` save without return_bytes reports real written byte count (> 0).
    let save_out = ok_cmd(&mut session, "project.save", json!({ "path": unpacked_dir.to_string_lossy(), "unpacked": true }));
    assert_eq!(save_out.payload["unpacked"], json!(true));
    assert!(save_out.payload["bytes_len"].as_u64().unwrap_or(0) > 0, "unpacked save must report non-zero bytes_len");

    // empty sheet_ids in PDF export is rejected with BadInput.
    let empty_pdf_req = ExportArtifactRequest {
        format: ExportArtifactFormat::Pdf { options: Default::default(), all_graphs: false, sheet_ids: Some(Vec::new()) },
        target: ExportTarget::AutoOrExplicit(None),
        strict: false,
    };
    let empty_pdf_err = export_document_artifact(session.document(), &empty_pdf_req, None, "test").unwrap_err();
    assert_eq!(empty_pdf_err.code, ErrorCode::BadInput);

    // resolve_json_target_by_name_or_id resolves graph_sheets and layout_sheets by title or ID.
    let (g_target, _) = resolve_json_target_by_name_or_id(session.document(), Some("Plot Alpha")).expect("resolve graph sheet by title");
    assert_eq!(g_target, ExportTarget::Explicit(SheetId::new("g1")));
    let (l_target, _) = resolve_json_target_by_name_or_id(session.document(), Some("Figure Layout")).expect("resolve layout sheet by title");
    assert_eq!(l_target, ExportTarget::Explicit(SheetId::new("l1")));

    // export_csv_artifact rejects both tab_id and tab_index together.
    let dual_tab_req = ExportArtifactRequest {
        format: ExportArtifactFormat::Csv {
            options: curvebook_format::CsvOptions::csv(),
            tab_id: Some(String::from("summary")),
            tab_index: Some(0),
            tidy: false,
        },
        target: ExportTarget::Explicit(SheetId::new("r1")),
        strict: false,
    };
    let dual_err = export_document_artifact(session.document(), &dual_tab_req, None, "test").unwrap_err();
    assert_eq!(dual_err.code, ErrorCode::BadInput);
}

#[test]
fn point_overrides_survive_transient_failed_result_and_graph_series_extend_checks_source() {
    use curvebook_doc::PointStyleOverride;
    use curvebook_engine::{ErrorCode, Session};
    use curvebook_palette::Rgba8;

    let mut session = Session::new();
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d1", "title": "D1", "kind": "column", "cols": 2, "rows": 4 }));
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d2", "title": "D2", "kind": "column", "cols": 2, "rows": 4 }));
    for (r, (a, b)) in [(1.0, 5.0), (2.0, 6.0), (3.0, 7.0), (4.0, 8.0)].into_iter().enumerate() {
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 0, "value": a }));
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 1, "value": b }));
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d2", "row": r, "col": 0, "value": a }));
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d2", "row": r, "col": 1, "value": b }));
    }
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "unpaired_t" }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-res", "data_sheet_id": "r1", "title": "Result Graph" }));
    let mut doc = session.document().clone();
    doc.graph_sheet_mut(&SheetId::new("g-res")).unwrap().spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 0,
        fill_color: Some(Rgba8::rgb(220, 40, 40)),
        ..PointStyleOverride::default()
    });
    // Also create a multi-sheet graph whose series 0 comes from d1 and series 1 comes from d2.
    session = Session::from_document(doc);
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g-multi", "data_sheet_id": "d1", "title": "Multi" }));
    let mut doc2 = session.document().clone();
    doc2.graph_sheet_mut(&SheetId::new("g-multi")).unwrap().spec.series[1].source_sheet_id = SheetId::new("d2");
    session = Session::from_document(doc2);

    // appending a column on d1 must NOT append to g-multi because series[1] comes from d2.
    ok_cmd(&mut session, "table.insertColumn", json!({ "sheet_id": "d1", "title": "Extra" }));
    assert_eq!(session.document().graph_sheet(&SheetId::new("g-multi")).unwrap().spec.series.len(), 2);

    // temporarily break r1 (clear col 1 so unpaired t fails), then restore -> point override survives!
    for r in 0..4 {
        ok_cmd(&mut session, "table.clearCells", json!({ "sheet_id": "d1", "row": r, "col": 1 }));
    }
    assert!(matches!(session.document().result_sheet(&SheetId::new("r1")).unwrap().status, curvebook_doc::ResultStatus::Failed { .. }));
    assert_eq!(
        session.document().graph_sheet(&SheetId::new("g-res")).unwrap().spec.point_overrides.len(),
        1,
        "point override must be preserved while backing ResultSheet is temporarily Failed"
    );

    // excludeCells target validation, nested X coord, and excludeCellsWithReason deduplication.
    let bad_target = session.execute("table.excludeCells", json!({ "sheet_id": "d1", "target": "typo", "row": 0, "col": 0 })).unwrap_err();
    assert_eq!(bad_target.code, ErrorCode::BadInput);

    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "xy1", "title": "XY", "kind": "xy", "cols": 1, "rows": 4 }));
    ok_cmd(&mut session, "table.setXCells", json!({ "sheet_id": "xy1", "edits": [{ "row": 0, "value": 1.0 }] }));
    let nested_x = ok_cmd(&mut session, "table.excludeCells", json!({ "sheet_id": "xy1", "target": "x", "cells": [{ "coord": { "row": 0 } }] }));
    assert_eq!(nested_x.payload["updated_count"], json!(1));

    let dedup = ok_cmd(
        &mut session,
        "table.excludeCellsWithReason",
        json!({
            "sheet_id": "d1",
            "reason_tag": "outlier",
            "coords": [[0, 0], [0, 0], [1, 0]]
        }),
    );
    assert_eq!(dedup.payload["count"], json!(2));
}

#[test]
fn layout_align_oob_and_annotation_threshold_rotation_bounds_and_sheet_ops() {
    use curvebook_doc::{HookSource, MAX_TITLE_BYTES, NormalizeAnchor, ResultStatus, TransformAnalysisSpec};
    use curvebook_engine::{Caller, ErrorCode, Session};

    let mut session = Session::new();
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d1", "title": "D1", "kind": "column", "cols": 2, "rows": 4 }));
    for (r, (a, b)) in [(1.0, 5.0), (2.0, 6.0), (3.0, 7.0), (4.0, 8.0)].into_iter().enumerate() {
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 0, "value": a }));
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 1, "value": b }));
    }
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "title": "G1" }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d1", "title": "G2" }));
    ok_cmd(&mut session, "layout.create", json!({ "sheet_id": "l1", "title": "L1" }));
    // Place two panels so aligning origins shifts panel 1 out of page bounds.
    ok_cmd(
        &mut session,
        "layout.addPanel",
        json!({ "sheet_id": "l1", "kind": "graph", "graph_sheet_id": "g1", "bounds_pt": { "x": 10.0, "y": 10.0, "width": 500.0, "height": 500.0 } }),
    );
    ok_cmd(
        &mut session,
        "layout.addPanel",
        json!({ "sheet_id": "l1", "kind": "graph", "graph_sheet_id": "g2", "bounds_pt": { "x": 450.0, "y": 450.0, "width": 50.0, "height": 50.0 } }),
    );
    let align_out = ok_cmd(&mut session, "layout.alignOrigins", json!({ "sheet_id": "l1", "align": true, "normalize_bounds": true }));
    assert!(
        align_out.warnings.iter().any(|w| w.contains("out_of_bounds") || w.contains("outside")),
        "expected out-of-bounds warning, got {:?}",
        align_out.warnings
    );

    // negative stroke_width_pt on shape & axis threshold and out-of-range image rotation_deg rejected.
    let bad_shape = session.execute("graph.addAnnotation", json!({ "sheet_id": "g1", "kind": "rect", "stroke_width_pt": -1.0 })).unwrap_err();
    assert_eq!(bad_shape.code, ErrorCode::BadInput);
    let bad_thr = session
        .execute("graph.setAxes", json!({ "sheet_id": "g1", "y_axis": { "thresholds": [{ "value": 2.0, "stroke_width_pt": -0.5 }] } }))
        .unwrap_err();
    assert_eq!(bad_thr.code, ErrorCode::BadInput);
    // Tiny valid 1x1 PNG to test image.update rotation_deg bounds.
    let png_1x1 = [
        137u8, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68,
        65, 84, 120, 156, 99, 248, 255, 255, 255, 127, 0, 9, 251, 3, 253, 42, 134, 227, 138, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];
    let b64 = curvebook_platform::base64::encode(&png_1x1);
    let img_out = ok_cmd(&mut session, "graph.insertImage", json!({ "sheet_id": "g1", "bytes_base64": b64 }));
    let ann_idx = img_out.payload["annotation_index"].as_u64().unwrap();
    let bad_rot = session.execute("graph.updateImage", json!({ "sheet_id": "g1", "annotation_index": ann_idx, "rotation_deg": 5000.0 })).unwrap_err();
    assert_eq!(bad_rot.code, ErrorCode::BadInput);

    // stats.pvalueStack rejects kind/spec hijacking and non-boolean allow_failed.
    let hijack_kind = session.execute("stats.pvalueStack", json!({ "source_sheet_id": "d1", "kind": "unpaired_t" })).unwrap_err();
    assert_eq!(hijack_kind.code, ErrorCode::BadInput);
    let hijack_spec = session.execute("stats.pvalueStack", json!({ "source_sheet_id": "d1", "spec": {} })).unwrap_err();
    assert_eq!(hijack_spec.code, ErrorCode::BadInput);
    let bad_allow = session.execute("stats.pvalueStack", json!({ "source_sheet_id": "d1", "allow_failed": "true" })).unwrap_err();
    assert_eq!(bad_allow.code, ErrorCode::BadInput);

    // sheet.unfreeze attaches failed_result_sheets & warnings when recalc fails.
    ok_cmd(&mut session, "stats.run", json!({ "sheet_id": "r-t", "source_sheet_id": "d1", "kind": "unpaired_t" }));
    ok_cmd(&mut session, "sheet.freeze", json!({ "sheet_id": "r-t" }));
    for r in 0..4 {
        ok_cmd(&mut session, "table.clearCells", json!({ "sheet_id": "d1", "row": r, "col": 1 }));
    }
    let unfreeze_out = ok_cmd(&mut session, "sheet.unfreeze", json!({ "sheet_id": "r-t" }));
    assert_eq!(unfreeze_out.payload["failed_count"], json!(1));
    assert!(!unfreeze_out.warnings.is_empty(), "sheet.unfreeze must attach failure warnings");

    // analysis.exportJson/exportCsv/generateReport respect MCP inline return budget & return_bytes.
    for (r, v) in [5.0, 6.0, 7.0, 8.0].into_iter().enumerate() {
        ok_cmd(&mut session, "table.setCell", json!({ "sheet_id": "d1", "row": r, "col": 1, "value": v }));
    }
    let dir_exp = crate::common::TempDir::new("mcp_export");
    let out_json = dir_exp.child("res.json");
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let mcp_disk = session
        .execute_with_caller("analysis.exportJson", json!({ "sheet_id": "r-t", "path": out_json.to_string_lossy() }), Caller::Mcp, &cancel)
        .expect("MCP disk-only exportJson must succeed");
    assert!(mcp_disk.payload.get("json").is_none(), "disk-only exportJson must omit inline json payload by default");

    // sheet.rename on analyzable ResultSheet updates analyzable_data.title and recalculates downstream.
    ok_cmd(&mut session, "transform.run", json!({ "sheet_id": "tr1", "source_sheet_id": "d1", "kind": "normalize" }));
    ok_cmd(&mut session, "sheet.rename", json!({ "sheet_id": "tr1", "title": "Normalized Data" }));
    assert_eq!(session.document().result_sheet(&SheetId::new("tr1")).unwrap().analyzable_data.as_ref().unwrap().title, "Normalized Data");

    // compute_dirty_closure marks Imported ResultSheet ImportedStale when a secondary hook upstream is missing.
    let mut doc_imp = session.document().clone();
    let mut imp_rs = doc_imp.result_sheet(&SheetId::new("r-t")).unwrap().clone();
    imp_rs.id = SheetId::new("r-imp");
    imp_rs.analysis.id = SheetId::new("r-imp");
    imp_rs.producer_revision = None; // an imported result never carries a native revision
    imp_rs.provenance = curvebook_doc::ResultProvenance::Imported {
        source_format: String::from("pzfx"),
        original_kind_label: String::from("Normalize"),
        reason: String::from("imported test snapshot"),
    };
    imp_rs.status = ResultStatus::Imported;
    imp_rs.producer_revision = None;
    imp_rs.legacy_advisory_origin = None;
    imp_rs.analysis.kind = curvebook_doc::AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
        zero_anchor: NormalizeAnchor::Hooked(HookSource::InfoConstant {
            info_sheet_id: Some(SheetId::new("missing-inf-sec")),
            constant_name: String::from("k"),
        }),
        hundred_anchor: NormalizeAnchor::ColumnMax,
        output_percent: true,
        per_data_set: true,
    });
    doc_imp.add_result_sheet(imp_rs).unwrap();
    session = Session::from_document(doc_imp);
    ok_cmd(&mut session, "project.recalculate", json!({}));
    assert_eq!(
        session.document().result_sheet(&SheetId::new("r-imp")).unwrap().status,
        ResultStatus::ImportedStale,
        "missing secondary hook upstream must transition Imported result sheet to ImportedStale"
    );
    // analysis.exportCsv preserves provenance/staleness warnings on ImportedStale result sheets.
    let csv_stale = ok_cmd(&mut session, "analysis.exportCsv", json!({ "sheet_id": "r-imp" }));
    assert!(!csv_stale.warnings.is_empty(), "analysis.exportCsv must preserve provenance/staleness warnings");

    // near-MAX_TITLE_BYTES titles succeed with auto_info, duplicate, and cloneFamily.
    let long_title = "T".repeat(MAX_TITLE_BYTES);
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d-long", "title": long_title, "kind": "column", "auto_info": true }));
    ok_cmd(&mut session, "sheet.duplicate", json!({ "sheet_id": "d-long", "new_sheet_id": "d-long-dup" }));
    ok_cmd(&mut session, "sheet.clonePipeline", json!({ "sheet_id": "d-long", "new_sheet_id": "d-long-clone" }));
}

#[test]
fn wave13_graph_set_spec_linked_axis_series_patch_docx_and_jpg_regressions() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, AxisScale, AxisSegment, FigureStyle, LegendMode, PValueFormat, ResultCell, ResultSheet, ResultStatus, ResultTab,
        ResultTabKind,
    };

    let mut session = Session::new();
    ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "d1", "title": "Data 1", "kind": "column", "cols": 2, "rows": 3 }));
    ok_cmd(
        &mut session,
        "table.setCells",
        json!({
            "sheet_id": "d1",
            "edits": [
                { "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 2, "col": 0, "value": 3.0 },
                { "row": 0, "col": 1, "value": 4.0 }, { "row": 1, "col": 1, "value": 5.0 }, { "row": 2, "col": 1, "value": 6.0 }
            ]
        }),
    );
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1" }));
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g2", "data_sheet_id": "d1" }));

    // full-spec `graph.setSpec` with unchanged `title` does not lock `custom_title = true`, and explicit `custom_title: false` is respected.
    let full_spec = session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.clone();
    assert!(!full_spec.custom_title);
    ok_cmd(&mut session, "graph.setSpec", json!({ "sheet_id": "g1", "spec": full_spec }));
    assert!(!session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.custom_title);
    ok_cmd(&mut session, "graph.setSpec", json!({ "sheet_id": "g1", "spec": { "title": "Explicit Custom" } }));
    assert!(session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.custom_title);
    ok_cmd(&mut session, "graph.setSpec", json!({ "sheet_id": "g1", "spec": { "title": "Reset Auto", "custom_title": false } }));
    assert!(!session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.custom_title);

    // `LegendSpec`, `FigureStyle`, `AxisSpec` skip_serializing_if resets + explicit `null` vs omitted keys.
    ok_cmd(
        &mut session,
        "graph.setSpec",
        json!({
            "sheet_id": "g1",
            "spec": {
                "legend": { "mode": "LegendOnly", "bordered": true },
                "figure_style": { "type_roles": { "tick_pt": 11.0, "axis_title_pt": 13.0 } },
                "x_axis": { "autolimit_margin": [0.05, 0.1] }
            }
        }),
    );
    let mid = &session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec;
    assert_eq!(mid.legend.mode, LegendMode::LegendOnly);
    assert_eq!(mid.figure_style.type_roles.tick_pt, Some(11.0));
    assert_eq!(mid.figure_style.type_roles.axis_title_pt, Some(13.0));
    assert_eq!(mid.x_axis.autolimit_margin, Some((0.05, 0.1)));

    // Explicit null resets `tick_pt` while keeping omitted `axis_title_pt`.
    ok_cmd(&mut session, "graph.setSpec", json!({ "sheet_id": "g1", "spec": { "figure_style": { "type_roles": { "tick_pt": null } } } }));
    let after_null = &session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec;
    assert_eq!(after_null.figure_style.type_roles.tick_pt, None);
    assert_eq!(after_null.figure_style.type_roles.axis_title_pt, Some(13.0));

    // Full serialized `LegendSpec` with default `mode: DirectIfFits`, full `AxisSpec` with `autolimit_margin: None`, and empty `FigureStyle` reset cleanly.
    let mut next_leg = after_null.legend;
    next_leg.mode = LegendMode::DirectIfFits;
    let mut next_x = after_null.x_axis.clone();
    next_x.autolimit_margin = None;
    let next_fs = FigureStyle::default();
    ok_cmd(&mut session, "graph.setSpec", json!({ "sheet_id": "g1", "spec": { "legend": next_leg, "x_axis": next_x, "figure_style": next_fs } }));
    let after_full = &session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec;
    assert_eq!(after_full.legend.mode, LegendMode::DirectIfFits);
    assert_eq!(after_full.x_axis.autolimit_margin, None);
    assert_eq!(after_full.figure_style.type_roles.axis_title_pt, None);

    // `SeriesSpec` with `direct_label_offset_pt` round-trips through `graph.setSeries` and rejects non-finite coordinates.
    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "direct_label_offset_pt": [12.5, -4.0] }));
    let ser = session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.series[0].clone();
    assert_eq!(ser.direct_label_offset_pt, Some((12.5, -4.0)));
    let ser_val = serde_json::to_value(&ser).unwrap();
    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g1", "series": [ser_val] }));
    ok_cmd(&mut session, "graph.setSeries", json!({ "sheet_id": "g1", "series_index": 0, "direct_label_offset_pt": null }));
    assert_eq!(session.document().graph_sheet(&SheetId::new("g1")).unwrap().spec.series[0].direct_label_offset_pt, None);

    // `sync_linked_axis_after_edit` clears stale `manual_limits` after one-sided limits or axis breaks.
    ok_cmd(&mut session, "graph.linkAxes", json!({ "sheet_ids": ["g1", "g2"], "axis": "y" }));
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g1", "y_axis": { "min": 0.0, "max": 10.0 } }));
    assert_eq!(session.document().axis_link_groups[0].manual_limits, Some((0.0, 10.0)));
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g1", "y_axis": { "min": 0.0, "max": null } }));
    assert_eq!(session.document().axis_link_groups[0].manual_limits, None, "one-sided limit must clear stale manual_limits");
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g1", "y_axis": { "min": 0.0, "max": 10.0 } }));
    assert_eq!(session.document().axis_link_groups[0].manual_limits, Some((0.0, 10.0)));
    ok_cmd(
        &mut session,
        "graph.setAxes",
        json!({
            "sheet_id": "g1",
            "propagate_to_link_group": true,
            "y_axis": {
                "segments": [
                    AxisSegment { scale: AxisScale::Linear, min: Some(0.0), max: Some(4.0), major_tick_interval: None, minor_ticks_per_interval: 0, length_share: 0.5, ..AxisSegment::default() },
                    AxisSegment { scale: AxisScale::Linear, min: Some(8.0), max: Some(12.0), major_tick_interval: None, minor_ticks_per_interval: 0, length_share: 0.5, ..AxisSegment::default() }
                ]
            }
        }),
    );
    assert_eq!(session.document().axis_link_groups[0].manual_limits, None, "axis break must clear stale manual_limits");

    // `export.jpg` accepts whole-number float `quality: 85.0`.
    let jpg_out = ok_cmd(&mut session, "export.jpg", json!({ "sheet_id": "g1", "quality": 85.0, "width_px": 160.0, "height_px": 120.0 }));
    assert!(jpg_out.payload["byte_len"].as_u64().unwrap_or(0) > 0);

    // CB-1366: canonical `ProjectDocument::resolve_source_data_sheet` stops on Failed result sheets and resolves analyzable_data.
    ok_cmd(&mut session, "transform.run", json!({ "sheet_id": "tr-ok", "source_sheet_id": "d1", "kind": "normalize" }));
    assert_eq!(session.document().resolve_source_data_sheet(&SheetId::new("tr-ok")).map(|d| d.id.as_str()), Some("tr-ok"));
    let mut doc_cb = session.document().clone();
    let mut failed_rs = ResultSheet::new(AnalysisSpec::new("r-fail", "d1", AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
    failed_rs.status = ResultStatus::Failed { code: ErrorCode::BadInput, message: String::from("boom") };
    doc_cb.add_result_sheet(failed_rs).unwrap();
    assert!(doc_cb.resolve_source_data_sheet(&SheetId::new("r-fail")).is_none());

    // + `.docx` result table respects `show_significance_stars`, pads ragged headers, skips Failed sheets in implicit methods, and deduplicates `result_sheet_ids`.
    let mut rs_ok = ResultSheet::new(AnalysisSpec::new("r-docx", "d1", AnalysisKind::DescriptiveStats(Default::default())).unwrap()).unwrap();
    rs_ok.analysis.show_significance_stars = false;
    rs_ok.analysis.p_value_format = PValueFormat::default();
    rs_ok.status = ResultStatus::UpToDate;
    let tab = ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::default(),
        column_headers: vec![String::from("Metric")],
        row_labels: vec![String::from("Row 1")],
        rows: vec![vec![
            ResultCell::PValue { raw: 0.0005, formatted: String::from("0.0005"), stars: String::from("***") },
            ResultCell::Text(String::from("ExtraCol")),
        ]],
        footnotes: Vec::new(),
    };
    rs_ok.tabs = vec![tab].into();
    doc_cb.add_result_sheet(rs_ok).unwrap();
    let mut s_docx = Session::from_document(doc_cb);
    let docx_out = ok_cmd(
        &mut s_docx,
        "export.docx",
        json!({ "figure_sheet_ids": ["g1"], "result_sheet_ids": ["r-docx", "r-docx"], "include_methods": true, "return_bytes": true }),
    );
    let b64 = docx_out.payload["base64"].as_str().unwrap();
    let docx_bytes = base64_decode_test(b64);
    let doc_xml = extract_docx_document_xml(&docx_bytes);
    assert!(!doc_xml.contains("(***)"), "show_significance_stars=false must omit stars in docx: {doc_xml}");
    // One result table is emitted per requested ID (2), plus exactly ONE methods report (deduplicated from ["r-docx", "r-docx"]).
    let single_docx = ok_cmd(
        &mut s_docx,
        "export.docx",
        json!({ "figure_sheet_ids": ["g1"], "result_sheet_ids": ["r-docx"], "include_methods": true, "return_bytes": true }),
    );
    let single_xml = extract_docx_document_xml(&base64_decode_test(single_docx.payload["base64"].as_str().unwrap()));
    assert_eq!(
        doc_xml.matches("Statistical Methods").count(),
        single_xml.matches("Statistical Methods").count(),
        "duplicate result_sheet_ids must not duplicate methods section"
    );
    assert_eq!(
        doc_xml.matches("All analyses were performed").count(),
        single_xml.matches("All analyses were performed").count(),
        "duplicate result_sheet_ids must emit methods prose only once"
    );
    // First table is the 7-column accessible exact-value companion table (`R38.14`); the result table header row is padded to 3 cells.
    let companion_tbl = doc_xml.split("<w:tbl>").nth(1).expect("expected accessible exact-value companion table");
    let companion_header_tr = companion_tbl.split("<w:tr>").nth(1).expect("expected companion header row");
    assert_eq!(companion_header_tr.matches("<w:tc>").count(), 7, "companion exact-value table has 7 columns");
    let result_tbl = doc_xml.split("<w:tbl>").nth(2).expect("expected docx result table");
    let header_tr = result_tbl.split("<w:tr>").nth(1).expect("expected header row");
    assert_eq!(header_tr.matches("<w:tc>").count(), 3, "header row must be padded to data_col_count + row_labels");

    // Implicit `include_methods: true` with empty `result_sheet_ids` must skip `r-fail` cleanly.
    let implicit_docx = ok_cmd(&mut s_docx, "export.docx", json!({ "figure_sheet_ids": ["g1"], "include_methods": true, "return_bytes": true }));
    assert!(implicit_docx.payload["byte_len"].as_u64().unwrap_or(0) > 0);
}

fn base64_decode_test(s: &str) -> Vec<u8> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = Vec::new();
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in s.bytes() {
        if b == b'=' || b.is_ascii_whitespace() {
            continue;
        }
        let val = TABLE.iter().position(|&c| c == b).expect("valid base64") as u32;
        buf = (buf << 6) | val;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    out
}

fn extract_docx_document_xml(docx_bytes: &[u8]) -> String {
    let reader = curvebook_format::zip::ZipArchive::from_bytes(docx_bytes).expect("valid docx zip");
    reader.get_utf8("word/document.xml").expect("utf8 xml").expect("word/document.xml").to_owned()
}

/// `{{file:…}}` in an axis title must reach the exported file, not only the canvas.
#[test]
fn exported_figures_resolve_file_name_hooks_from_the_open_project() {
    let ws = TempWorkspace::new("file-hook-export");
    let mut s = Session::from_document(ProjectDocument::new("Hooks").unwrap()).with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
    s.execute("sheet.createData", json!({ "sheet_id": "d", "kind": "column", "cols": 2, "rows": 3 })).unwrap();
    s.execute("table.setCells", json!({ "sheet_id": "d", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 0, "col": 1, "value": 3.0 }] })).unwrap();
    s.execute("graph.create", json!({ "data_sheet_id": "d", "title": "Hooks" })).unwrap();
    let graph = s.document().graph_sheets[0].id.clone();
    s.execute("graph.setAxes", json!({ "sheet_id": graph.as_str(), "y_axis": { "title": "Run {{file:stem}}" } })).unwrap();
    let export = |s: &mut Session, name: &str| {
        let out = ws.workdir.join(name);
        s.execute("export.svg", json!({ "sheet_id": graph.as_str(), "path": out.display().to_string() })).unwrap();
        std::fs::read_to_string(out).unwrap()
    };
    assert!(!export(&mut s, "before.svg").contains("assay_7"));
    s.execute("project.save", json!({ "path": ws.workdir.join("assay_7.curvebook").display().to_string() })).unwrap();
    let svg = export(&mut s, "after.svg");
    assert!(svg.contains("assay_7") && !svg.contains("{{file:"), "file name missing from the exported figure");
}

/// `{{file:save_date}}` stays literal when unsaved / unsupplied and expands only when a caller or
/// platform supplies an ISO-8601 date string; `{{file:sheet_name}}` expands to the currently
/// rendered graph or layout sheet's title (including per-panel graph titles inside a layout).
#[test]
fn exported_figures_resolve_save_date_and_sheet_name_tokens() {
    let ws = TempWorkspace::new("file-save-date-sheet-name");
    let mut s =
        Session::from_document(ProjectDocument::new("Provenance").unwrap()).with_path_policy(ExternalPathPolicy::workdir(&ws.workdir).unwrap());
    s.execute("sheet.createData", json!({ "sheet_id": "d", "kind": "column", "cols": 2, "rows": 3 })).unwrap();
    s.execute(
        "table.setCells",
        json!({ "sheet_id": "d", "edits": [{ "row": 0, "col": 0, "value": 1.0 }, { "row": 1, "col": 0, "value": 2.0 }, { "row": 0, "col": 1, "value": 3.0 }] }),
    )
    .unwrap();
    s.execute("graph.create", json!({ "sheet_id": "g-dose", "data_sheet_id": "d", "title": "Dose Response Panel" })).unwrap();
    s.execute("graph.setAxes", json!({ "sheet_id": "g-dose", "y_axis": { "title": "{{file:sheet_name}} [{{file:save_date}}]" } })).unwrap();

    let export_svg = |s: &mut Session, sheet_id: &str, name: &str| {
        let out = ws.workdir.join(name);
        s.execute("export.svg", json!({ "sheet_id": sheet_id, "path": out.display().to_string() })).unwrap();
        std::fs::read_to_string(out).unwrap()
    };

    // Unsaved / no save_date supplied: {{file:sheet_name}} resolves to graph title, {{file:save_date}} stays literal.
    let unsaved_svg = export_svg(&mut s, "g-dose", "unsaved.svg");
    assert!(unsaved_svg.contains("Dose Response Panel"), "graph sheet_name should expand");
    assert!(unsaved_svg.contains("{{file:save_date}}"), "unsaved save_date must stay literal");

    // Supplying an explicit caller/platform ISO-8601 date expands {{file:save_date}}.
    s.set_save_date(Some(String::from("2026-04-15")));
    let dated_svg = export_svg(&mut s, "g-dose", "dated.svg");
    assert!(dated_svg.contains("Dose Response Panel [2026-04-15]"), "save_date + sheet_name should both expand");
    assert!(!dated_svg.contains("{{file:save_date}}"));

    // Layout sheet: layout callout resolves {{file:sheet_name}} to the layout title, while the
    // embedded live graph panel resolves {{file:sheet_name}} to the graph's own title.
    s.execute("layout.create", json!({ "sheet_id": "l-fig1", "title": "Main Figure 1" })).unwrap();
    s.execute(
        "layout.addPanel",
        json!({
            "sheet_id": "l-fig1",
            "kind": "graph",
            "panel_id": "panel-a",
            "graph_sheet_id": "g-dose",
            "bounds_pt": [12.0, 40.0, 200.0, 150.0]
        }),
    )
    .unwrap();
    s.execute(
        "layout.addPanel",
        json!({
            "sheet_id": "l-fig1",
            "kind": "text",
            "panel_id": "hdr",
            "bounds_pt": [12.0, 8.0, 200.0, 24.0],
            "markdown": "Layout={{file:sheet_name}} Date={{file:save_date}}",
            "font_size_pt": 10.0
        }),
    )
    .unwrap();

    let layout_svg = export_svg(&mut s, "l-fig1", "layout.svg");
    assert!(layout_svg.contains("Layout=Main Figure 1 Date=2026-04-15"), "layout callout should resolve layout title + save_date");
    assert!(layout_svg.contains("Dose Response Panel [2026-04-15]"), "embedded graph panel should resolve its own graph title");
}

#[test]
fn palette_change_recolours_series_even_when_the_patch_also_sets_point_overrides() {
    let recoloured = |with_overrides: bool| {
        let mut session =
            session_with("Palette", vec![xy_sheet("d", "D", "X", &[1.0, 2.0, 3.0], &[("S1", &[1.0, 2.0, 3.0]), ("S2", &[2.0, 3.0, 4.0])])]);
        ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "title": "G" }));
        let before = gs(&session, "g").spec.series[0].gdo.clone();
        let mut patch = json!({ "sheet_id": "g", "palette": "PaulTolMuted" });
        if with_overrides {
            patch["point_overrides"] = json!([{ "series_index": 0, "point_index": 1, "size_pt": 9.0 }]);
        }
        ok_cmd(&mut session, "graph.setSpec", patch);
        let after = &gs(&session, "g").spec;
        assert_eq!(after.point_overrides.len(), usize::from(with_overrides));
        assert_ne!(after.series[0].gdo, before, "with_overrides={with_overrides}");
        after.series.iter().map(|s| s.gdo.clone()).collect::<Vec<_>>()
    };
    assert_eq!(recoloured(true), recoloured(false));
}

#[test]
fn inspect_sheet_detail_exposes_figure_description_signed_gaps_and_empty_view() {
    let mut session = session_with(
        "FigureDesc",
        vec![xy_sheet(
            "d",
            "Dose Gap",
            "Dose (nM)",
            &[1.0, 2.0, 4.0, 8.0, 16.0],
            &[("Response A (%)", &[15.0, 30.0, 60.0, 80.0, 95.0]), ("Response B (%)", &[5.0, 15.0, 35.0, 65.0, 85.0])],
        )],
    );
    ok_cmd(&mut session, "graph.create", json!({ "sheet_id": "g", "data_sheet_id": "d", "title": "Dose Gap" }));
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g", "axis": "x", "title": "Dose (nM)" }));
    ok_cmd(&mut session, "graph.setAxes", json!({ "sheet_id": "g", "axis": "y", "title": "Response (%)" }));

    let detail = inspect_sheet_detail(session.document(), &SheetId::new("g"), false).expect("graph detail");
    assert_eq!(detail["is_empty_view"], json!(false));
    assert_eq!(detail["units"], json!({ "x": "nM", "y": "%" }));
    let overview = detail["accessible_overview"].as_str().expect("overview");
    assert!(overview.contains("+25 percentage points at 4 nM (60% vs 35%)"), "{overview}");
    assert_eq!(detail["exact_values"].as_array().expect("exact_values").len(), 10);
    let gaps = detail["signed_comparisons"].as_array().expect("signed_comparisons");
    assert!(gaps.iter().any(|g| g["x"] == json!(4.0) && g["signed_diff"] == json!(25.0)));

    // Empty view (all observations excluded & hidden) still exposes exact source observations.
    let mut empty_session = session_with("EmptyFig", vec![xy_sheet("e", "All Hidden", "Dose", &[1.0, 2.0], &[("Y", &[10.0, 20.0])])]);
    ok_cmd(
        &mut empty_session,
        "table.excludeCells",
        json!({ "sheet_id": "e", "range": { "start": { "row": 0, "col": 0 }, "end": { "row": 1, "col": 0 } } }),
    );
    ok_cmd(&mut empty_session, "graph.create", json!({ "sheet_id": "ge", "data_sheet_id": "e", "title": "Empty Plot" }));
    ok_cmd(&mut empty_session, "graph.setSpec", json!({ "sheet_id": "ge", "hide_excluded_points": true }));
    let edetail = inspect_sheet_detail(empty_session.document(), &SheetId::new("ge"), false).expect("empty graph detail");
    assert_eq!(edetail["is_empty_view"], json!(true));
    assert!(edetail["empty_view_reason"].as_str().is_some_and(|r| r.contains("source observation(s) remain accessible")));
    assert_eq!(edetail["exact_values"].as_array().expect("exact_values").len(), 2);
}
