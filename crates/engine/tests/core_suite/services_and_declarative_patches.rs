//! Regression tests for shared `curvebook_engine::services` (artifact export, project/sheet
//! inspection, atomic batch execution with eviction-safe rollback) and declarative serde enum
//! aliases + strict `#[serde(deny_unknown_fields)]` patch structs in `cmd::{analysis,graph}`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CldOrdering, ClusterDistance, ClusterLinkage, ConstantValue, CoxTieMethod, CurveSamplePoint, DataSheet,
    ErrorBarMetric, ErrorCode, ErrorPropagationMode, FittedCurveOverlay, FramePreset, GlmFamily, HookSource, InfoSheet, LinearRegressionSpec,
    MathTransformPreset, NormalizeAnchor, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SourceCellId,
    SubcolumnMode, TableArchetype, TickDirection, TransformAnalysisSpec, WeightingScheme, XyTable,
};
use curvebook_engine::services::{
    DocumentExportFormat, EmfSheetKind, ExportArtifactFormat, ExportArtifactRequest, ExportOptionsSpec, ExportTarget, RasterSizingPolicy,
    export_document_artifact, inspect_project_summary, inspect_sheet_detail,
};
use curvebook_engine::{BatchCommandStep, Caller, MAX_UNDO_ENTRIES, Session};
use curvebook_format::CsvOptions;
use curvebook_pdf::PdfExportOptions;
use curvebook_render::MAX_RASTER_DIM_PX;
use curvebook_svg::SvgExportOptions;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::common::{assert_bad_input, col_sheet, ok_cmd, run_cmds, session_with};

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
        },
        None,
        "test.csv.tidy_conflict",
    )
    .unwrap_err();
    assert_eq!(tidy_err.code, ErrorCode::BadInput);

    let project_json = export_document_artifact(
        session.document(),
        &ExportArtifactRequest { target: ExportTarget::AutoOrExplicit(None), format: ExportArtifactFormat::Json { pretty: false } },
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

    // CB-1259: UserEquationLibrary list/get use read root and save/delete use write root under disjoint SplitRoots.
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
    let del_out =
        session.execute("fit.deleteUserEquation", json!({ "id": "custom_split_eq" })).expect("deleteUserEquation under disjoint split roots");
    assert_eq!(del_out.payload["deleted"], json!(true));

    let _ = std::fs::remove_dir_all(&base);
}
