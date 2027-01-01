use std::path::PathBuf;

use curvebook_doc::{
    Cell, DataSheet, GraphSheet, LayoutItem, LayoutSheet, LayoutSpec, ProjectDocument, RectPt, SheetId, SubcolumnMode, TableArchetype, XyTable,
};
use curvebook_format::{is_unpacked_project_dir, save_project_file};
use curvebook_pdf::PdfVersion;

use super::{
    DocumentExportFormat, ExportFormat, detect_export_format_from_path, load_project_from_path, parse_convert_args, parse_export_format,
    parse_pdf_version, run_convert, run_export,
};
use crate::cmd_info;
use crate::cmd_run_batch;
use crate::error::CliError;

fn unique_temp_dir(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let dir = std::env::temp_dir().join(format!("cb-cli-convert-{label}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn build_sample_doc_with_graph_and_layout() -> Result<ProjectDocument, Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::new("CLI Unpacked & EMF Study")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3)?;
    xy.x_cells[0][0] = Cell::number(1.0);
    xy.x_cells[1][0] = Cell::number(2.0);
    xy.x_cells[2][0] = Cell::number(3.0);
    xy.data_sets[0].cells[0][0] = Cell::number(2.5);
    xy.data_sets[0].cells[1][0] = Cell::number(5.0);
    xy.data_sets[0].cells[2][0] = Cell::number(7.5);
    let ds = DataSheet::new("data-1", "Dose Response", TableArchetype::Xy(xy))?;

    let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &ds)?;
    graph.title = String::from("Response Plot");
    graph.initialized = true;

    doc.add_data_sheet(ds)?;
    doc.add_graph_sheet(graph)?;

    let mut layout_spec = LayoutSpec::default();
    layout_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("item-1"),
        graph_sheet_id: SheetId::new("graph-1"),
        bounds_pt: RectPt::new(24.0, 24.0, 220.0, 160.0),
        scale_percent: 100.0,
        badge_override: None,
    });
    let layout = LayoutSheet::new("layout-1", "Figure 1", layout_spec)?;
    doc.add_layout_sheet(layout)?;
    Ok(doc)
}

/// `R19.5`: a graph whose fit is pending recalculation exports without the cached curve and
/// `convert` reports the omission as a figure warning.
#[test]
fn export_reports_pending_fit_as_figure_warning() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CurveSamplePoint, FittedCurveOverlay, NonlinearFitSpec, RegressionOverlaySpec, ResultSheet, ResultStatus,
    };

    let mut doc = build_sample_doc_with_graph_and_layout().unwrap();
    let spec = AnalysisSpec::new("fit-1", "data-1", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear")))).unwrap();
    let mut res = ResultSheet::new(spec).unwrap();
    res.status = ResultStatus::Dirty;
    let pt = |x: f64, y: f64| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None };
    res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: vec![pt(1.0, 2.5), pt(3.0, 7.5)],
    });
    doc.add_result_sheet(res).unwrap();
    doc.graph_sheet_mut(&SheetId::new("graph-1")).unwrap().spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-1"),
        sample_segments: 20,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });

    let dir = unique_temp_dir("pending-fit");
    let out_path = dir.join("figure.svg");
    let summary = super::export_from_document(&super::ExportRequest {
        doc: &doc,
        out_path: &out_path,
        format: ExportFormat::Document(DocumentExportFormat::Svg),
        sheet: Some("graph-1"),
        dpi: None,
        pretty: true,
        tab_index: None,
        pdf_version: PdfVersion::default(),
        embedded_truetype_font: None,
        experimental: false,
        advanced: super::AdvancedExportOptions::default(),
        cancelled: None,
    })
    .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        summary.warnings.iter().any(|w| w.starts_with("pending_regression_result: ")),
        "expected a pending-fit figure warning, got {:?}",
        summary.warnings
    );
}

fn assert_emf_magic(bytes: &[u8]) {
    assert!(bytes.len() >= 88, "EMF header shorter than 88 bytes ({})", bytes.len());
    let record_type = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    assert_eq!(record_type, 1, "expected EMR_HEADER record type 1");
    let magic = u32::from_le_bytes([bytes[40], bytes[41], bytes[42], bytes[43]]);
    assert_eq!(magic, 0x464D_4520, "expected EMF header signature 0x464D4520, got {magic:#010X}");
}

#[test]
fn parse_pdf_version_accepts_1_4_and_1_7_only() {
    assert_eq!(parse_pdf_version("1.4").unwrap(), PdfVersion::Pdf14);
    assert_eq!(parse_pdf_version("1.7").unwrap(), PdfVersion::Pdf17);
    assert_eq!(parse_pdf_version(" 1.4 ").unwrap(), PdfVersion::Pdf14);
    assert!(matches!(parse_pdf_version("1.5"), Err(CliError::Usage(_))));
}

#[test]
fn parse_convert_args_handles_pdf_version_and_ttf_font_flags() {
    let defaults = parse_convert_args(&[String::from("in.curvebook"), String::from("out.pdf")]).unwrap();
    assert_eq!(defaults.pdf_version, PdfVersion::Pdf17);
    assert!(defaults.ttf_font.is_none());

    let custom = parse_convert_args(&[
        String::from("in.curvebook"),
        String::from("out.pdf"),
        String::from("--pdf-version"),
        String::from("1.4"),
        String::from("--ttf-font=fonts/sans.ttf"),
    ])
    .unwrap();
    assert_eq!(custom.pdf_version, PdfVersion::Pdf14);
    assert_eq!(custom.ttf_font.as_deref(), Some("fonts/sans.ttf"));
}

#[test]
fn format_detection_handles_unpacked_dirs_and_emf() {
    assert_eq!(parse_export_format("emf").unwrap(), ExportFormat::Document(DocumentExportFormat::Emf));
    assert_eq!(parse_export_format("curvebook.d").unwrap(), ExportFormat::CurveBookDir);
    assert_eq!(detect_export_format_from_path(std::path::Path::new("figure.emf")).unwrap(), ExportFormat::Document(DocumentExportFormat::Emf));
    assert_eq!(detect_export_format_from_path(std::path::Path::new("study.curvebook.d")).unwrap(), ExportFormat::CurveBookDir);
    assert_eq!(parse_export_format("tif").unwrap(), ExportFormat::Document(DocumentExportFormat::Tiff));
    assert_eq!(parse_export_format("jpeg").unwrap(), ExportFormat::Document(DocumentExportFormat::Jpg));
    assert_eq!(parse_export_format("pptx").unwrap(), ExportFormat::Document(DocumentExportFormat::Pptx));
    assert_eq!(parse_export_format("docx").unwrap(), ExportFormat::Document(DocumentExportFormat::Docx));
    assert_eq!(parse_export_format("pzfx").unwrap(), ExportFormat::Pzfx);
    assert_eq!(parse_export_format(super::DESC_PRISM.id).unwrap(), ExportFormat::ExternalArchive);
    assert_eq!(parse_export_format(".prism").unwrap(), ExportFormat::ExternalArchive);
    assert_eq!(ExportFormat::Document(DocumentExportFormat::Jpg).as_str(), "jpg");
}

#[test]
fn unpacked_dir_round_trip_and_emf_export_work_end_to_end() -> Result<(), Box<dyn std::error::Error>> {
    let dir = unique_temp_dir("emf-unpacked");
    let doc = build_sample_doc_with_graph_and_layout()?;
    let src_zip = dir.join("source.curvebook");
    save_project_file(&src_zip, &doc)?;

    // 1. Convert archive -> `.curvebook.d` unpacked directory, inspect with `info`, then convert back to `.curvebook`.
    let unpacked_dir = dir.join("study.curvebook.d");
    run_convert(&[src_zip.display().to_string(), unpacked_dir.display().to_string(), String::from("--json")])?;
    assert!(is_unpacked_project_dir(&unpacked_dir));
    assert!(unpacked_dir.join("manifest.json").is_file());

    cmd_info::run_info(&[unpacked_dir.display().to_string(), String::from("--json")])?;
    let (reloaded, size_bytes) = load_project_from_path(&unpacked_dir, false)?;
    assert_eq!(reloaded.format_tag, "curvebook.d");
    assert_eq!(reloaded.doc.title, doc.title);
    assert_eq!(reloaded.doc.data_sheets.len(), 1);
    assert!(size_bytes > 0);

    let repacked_zip = dir.join("repacked.curvebook");
    run_convert(&[unpacked_dir.display().to_string(), repacked_zip.display().to_string()])?;
    let (repacked_loaded, _) = load_project_from_path(&repacked_zip, false)?;
    assert_eq!(repacked_loaded.doc.title, doc.title);
    assert_eq!(repacked_loaded.doc.graph_sheets.len(), 1);

    // 2. Direct `curvebook-cli export` to `.emf` from the unpacked directory using positional and `--out` forms.
    let graph_emf = dir.join("graph-1.emf");
    run_export(&[
        unpacked_dir.display().to_string(),
        graph_emf.display().to_string(),
        String::from("--sheet"),
        String::from("graph-1"),
        String::from("--json"),
    ])?;
    assert_emf_magic(&std::fs::read(&graph_emf)?);

    let layout_emf = dir.join("layout-1.emf");
    run_export(&[
        unpacked_dir.display().to_string(),
        String::from("--out"),
        layout_emf.display().to_string(),
        String::from("--sheet"),
        String::from("layout-1"),
    ])?;
    assert_emf_magic(&std::fs::read(&layout_emf)?);

    // 3. Scripted engine `graph.exportEmf` & `layout.exportEmf` via `curvebook-cli run` from `.curvebook.d` base.
    let script_graph_emf = dir.join("script_graph.emf");
    let script_layout_emf = dir.join("script_layout.emf");
    let script_path = dir.join("export_emf.jsonl");
    let script_lines = format!(
        "{}\n{}\n{}\n",
        serde_json::json!({ "id": "c1", "cmd": "project.open", "params": { "path": unpacked_dir.display().to_string() } }),
        serde_json::json!({ "id": "c2", "cmd": "graph.exportEmf", "params": { "sheet_id": "graph-1", "path": script_graph_emf.display().to_string() } }),
        serde_json::json!({ "id": "c3", "cmd": "layout.exportEmf", "params": { "sheet_id": "layout-1", "path": script_layout_emf.display().to_string() } }),
    );
    std::fs::write(&script_path, script_lines)?;
    cmd_run_batch::run_script(&[script_path.display().to_string(), String::from("--json")])?;
    assert_emf_magic(&std::fs::read(&script_graph_emf)?);
    assert_emf_magic(&std::fs::read(&script_layout_emf)?);

    let _ = std::fs::remove_dir_all(&dir);
    Ok(())
}

#[test]
#[allow(clippy::panic)]
fn run_guarded_cli_converts_panic_into_internal_panic_cli_error() {
    let err =
        super::run_guarded_cli::<(), _>("cli.test_export", || panic!("simulated svg panic")).expect_err("panic must be caught by run_guarded_cli");
    assert_eq!(err.exit_code(), 1);
    let env = err.to_json_envelope();
    assert_eq!(env.error.code, curvebook_doc::ErrorCode::InternalPanic);
    assert!(env.error.message.contains("simulated svg panic"));

    let usage = super::run_guarded_cli::<(), _>("cli.test_usage", || Err(crate::error::CliError::Usage(String::from("bad flag"))))
        .expect_err("non-panic CliError must pass through unchanged");
    assert_eq!(usage.exit_code(), 2);
}

#[test]
fn r2_s12_02_unpacked_path_rejects_dot_and_arbitrary_dirs() {
    let base = std::env::temp_dir().join(format!("cb_r2_s12_02_unit_{}", std::process::id()));
    let plain = base.join("workspace");
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&plain).unwrap();

    assert!(!super::is_unpacked_project_path(std::path::Path::new(".")));
    assert!(!super::is_unpacked_project_path(&plain));
    assert!(super::detect_export_format_from_path(&plain).is_err());

    let suffixed = base.join("study.curvebook.d");
    assert!(super::is_unpacked_project_path(&suffixed));
    assert_eq!(super::detect_export_format_from_path(&suffixed).unwrap(), super::ExportFormat::CurveBookDir);

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn gap_01_03_cli_convert_recalculates_dirty_analysis_and_warns_on_direct_dirty_tabular_export() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, DescriptiveSpec, EmbeddedTableStyle, GraphAnnotation, RectPt as DocRectPt, ResultCell, ResultSheet, ResultStatus,
        ResultTab, ResultTabKind,
    };

    let mut doc = build_sample_doc_with_graph_and_layout().unwrap();
    let spec = AnalysisSpec::new("res-desc", "data-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let mut res = ResultSheet::new(spec).unwrap();
    res.status = ResultStatus::Dirty;
    res.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Value")],
        row_labels: vec![String::from("Stale")],
        rows: vec![vec![ResultCell::Text(String::from("STALECACHED999"))]],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(res).unwrap();
    doc.graph_sheet_mut(&SheetId::new("graph-1")).unwrap().spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
        result_sheet_id: SheetId::new("res-desc"),
        tab_id: None,
        bounds_pt: DocRectPt::new(180.0, 20.0, 140.0, 220.0),
        selected_rows: None,
        selected_cols: None,
        style: EmbeddedTableStyle::default(),
    });

    let dir = unique_temp_dir("gap-01-03-dirty-convert");
    // 1. Direct `export_from_document` on Dirty doc: SVG omits stale table with `pending_embedded_result_table`,
    //    and CSV warns `pending_result_sheet`.
    let direct_svg = dir.join("direct.svg");
    let svg_summary = super::export_from_document(&super::ExportRequest {
        doc: &doc,
        out_path: &direct_svg,
        format: ExportFormat::Document(DocumentExportFormat::Svg),
        sheet: Some("graph-1"),
        dpi: None,
        pretty: true,
        tab_index: None,
        pdf_version: PdfVersion::default(),
        embedded_truetype_font: None,
        experimental: false,
        advanced: super::AdvancedExportOptions::default(),
        cancelled: None,
    })
    .unwrap();
    assert!(svg_summary.warnings.iter().any(|w| w.starts_with("pending_embedded_result_table: ")), "warnings: {:?}", svg_summary.warnings);
    let direct_svg_text = std::fs::read_to_string(&direct_svg).unwrap();
    assert!(!direct_svg_text.contains("STALECACHED999"), "stale cached cell leaked into SVG");

    let direct_csv = dir.join("direct.csv");
    let csv_summary = super::export_from_document(&super::ExportRequest {
        doc: &doc,
        out_path: &direct_csv,
        format: ExportFormat::Document(DocumentExportFormat::Csv),
        sheet: Some("res-desc"),
        dpi: None,
        pretty: true,
        tab_index: None,
        pdf_version: PdfVersion::default(),
        embedded_truetype_font: None,
        experimental: false,
        advanced: super::AdvancedExportOptions::default(),
        cancelled: None,
    })
    .unwrap();
    assert!(csv_summary.warnings.iter().any(|w| w.starts_with("pending_result_sheet: ")), "csv warnings: {:?}", csv_summary.warnings);

    // 2. `run_convert` on a saved archive with Dirty `res-desc` recalculates before exporting SVG,
    //    so the exported SVG replaces `STALECACHED999` with freshly computed DescriptiveStats values.
    let src_archive = dir.join("dirty_study.curvebook");
    save_project_file(&src_archive, &doc).unwrap();
    let converted_svg = dir.join("recalculated.svg");
    run_convert(&[src_archive.display().to_string(), converted_svg.display().to_string(), String::from("--sheet"), String::from("graph-1")]).unwrap();
    let converted_svg_text = std::fs::read_to_string(&converted_svg).unwrap();
    assert!(
        !direct_svg_text.contains("Number of values") && !direct_svg_text.contains("Mean"),
        "direct dirty SVG must omit pending embedded stats table"
    );
    assert!(!converted_svg_text.contains("STALECACHED999"), "recalculated convert SVG must not contain stale cached text");
    assert!(
        converted_svg_text.contains("Number of values")
            && converted_svg_text.contains("Minimum")
            && converted_svg_text.contains("Mean")
            && converted_svg_text.contains("2.5")
            && converted_svg_text.contains("7.5"),
        "recalculated convert SVG must render fresh DescriptiveStats rows (N=3, Min=2.5, Mean=5, Max=7.5)"
    );

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn r0_36_recalculation_failed_warning_wording_matches_export_kind() {
    let data = super::recalculation_failed_warning(ExportFormat::Document(DocumentExportFormat::Csv), &"boom");
    assert!(data.ends_with("exported data may be stale"), "{data}");
    assert!(!data.contains("omitted"), "{data}");
    let fig = super::recalculation_failed_warning(ExportFormat::Document(DocumentExportFormat::Svg), &"boom");
    assert!(fig.ends_with("stale results omitted"), "{fig}");
}

#[test]
fn confined_detect_export_format_and_load_project_reject_escapes_and_allow_unpacked() {
    use curvebook_doc::{ErrorCode, ProjectDocument};
    use curvebook_engine::ExternalPathPolicy;
    use curvebook_format::save_project_unpacked_dir;

    use crate::error::CliError;

    let root = std::env::temp_dir().join(format!("curvebook_convert_confined_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let workdir = root.join("workdir");
    let outside = root.join("outside");
    let plain_dir = workdir.join("plain");
    let unpacked = workdir.join("study.curvebook.d");
    std::fs::create_dir_all(&plain_dir).unwrap();
    std::fs::create_dir_all(&outside).unwrap();

    let doc = ProjectDocument::new("Convert Policy Test").unwrap();
    save_project_unpacked_dir(&doc, &unpacked).unwrap();
    let outside_proj = outside.join("secret.curvebook");
    save_project_file(&outside_proj, &doc).unwrap();

    let policy = ExternalPathPolicy::workdir(&workdir).unwrap();
    assert_eq!(super::detect_export_format_from_path_with_policy(&policy, "study.curvebook.d").unwrap(), ExportFormat::CurveBookDir);
    assert_eq!(
        super::detect_export_format_from_path_with_policy(&policy, "nested/new.svg").unwrap(),
        ExportFormat::Document(DocumentExportFormat::Svg)
    );
    assert!(matches!(super::detect_export_format_from_path_with_policy(&policy, "plain"), Err(CliError::Usage(_))));
    let (loaded, bytes) = super::load_project_from_path_with_policy(&policy, "study.curvebook.d", false, None).unwrap();
    assert_eq!(loaded.format_tag, "curvebook.d");
    assert!(bytes > 0);

    let is_escape = |err: &CliError| {
        matches!(err, CliError::PathEscape(_)) || matches!(err, CliError::Engine(engine_err) if engine_err.code == ErrorCode::PathEscape)
    };
    assert!(is_escape(&super::detect_export_format_from_path_with_policy(&ExternalPathPolicy::RejectExternal, "out.csv").unwrap_err()));
    assert!(is_escape(
        &super::load_project_from_path_with_policy(&ExternalPathPolicy::RejectExternal, "study.curvebook.d", false, None).unwrap_err()
    ));

    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;

        let sym_dir = workdir.join("sym_outside");
        let sym_proj = workdir.join("sym_secret.curvebook");
        symlink(&outside, &sym_dir).unwrap();
        symlink(&outside_proj, &sym_proj).unwrap();

        assert!(is_escape(&super::detect_export_format_from_path_with_policy(&policy, "sym_outside/out.csv").unwrap_err()));
        assert!(is_escape(&super::detect_export_format_from_path_with_policy(&policy, "sym_secret.curvebook").unwrap_err()));
        assert!(is_escape(&super::load_project_from_path_with_policy(&policy, "sym_secret.curvebook", false, None).unwrap_err()));
    }

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn parse_convert_args_supports_advanced_export_flags() {
    use curvebook_pdf::PdfColorSpace;
    use curvebook_render::TiffCompression;

    let args: Vec<String> = [
        "in.curvebook",
        "out.png",
        "--transparent-bg",
        "--grayscale",
        "--jpeg-quality",
        "85",
        "--tiff-compression",
        "lzw",
        "--width-px",
        "1200",
        "--height-px",
        "800",
        "--pdf-color-space",
        "cmyk",
        "--svg-precision",
        "4",
        "--svg-outline-text",
        "--pdf-outline-text",
        "--no-tidy",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let parsed = super::parse_convert_args(&args).unwrap();
    assert!(parsed.advanced.transparent_bg);
    assert!(parsed.advanced.grayscale);
    assert_eq!(parsed.advanced.jpeg_quality, Some(85));
    assert_eq!(parsed.advanced.tiff_compression, Some(TiffCompression::Lzw));
    assert_eq!(parsed.advanced.width_px, Some(1200));
    assert_eq!(parsed.advanced.height_px, Some(800));
    assert_eq!(parsed.advanced.pdf_color_space, Some(PdfColorSpace::Cmyk));
    assert_eq!(parsed.advanced.svg_precision, Some(4));
    assert!(parsed.advanced.svg_outline_text);
    assert!(parsed.advanced.pdf_outline_text);
    assert_eq!(parsed.advanced.tidy, Some(false));

    let tidy_args: Vec<String> = ["in.curvebook", "out.csv", "--tidy"].into_iter().map(String::from).collect();
    assert_eq!(super::parse_convert_args(&tidy_args).unwrap().advanced.tidy, Some(true));
}

#[test]
fn parse_convert_args_supports_posix_double_dash_separator() {
    let args = |xs: &[&str]| xs.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
    let parsed = super::parse_convert_args(&args(&["--format", "svg", "--", "-in.curvebook", "-out.svg"])).unwrap();
    assert_eq!(parsed.input_path, "-in.curvebook");
    assert_eq!(parsed.output_path, "-out.svg");
    assert_eq!(parsed.format, Some(ExportFormat::Document(DocumentExportFormat::Svg)));
    assert!(!parsed.json);

    // Flags appearing after `--` must be treated as positional paths, not options.
    let literal_flag = super::parse_convert_args(&args(&["-o", "out.svg", "--", "--json"])).unwrap();
    assert_eq!(literal_flag.input_path, "--json");
    assert_eq!(literal_flag.output_path, "out.svg");
    assert!(!literal_flag.json);

    assert!(super::parse_convert_args(&args(&["-in.curvebook", "out.svg"])).is_err());
}

#[test]
fn export_from_document_honors_cooperative_cancellation_flag() {
    use std::sync::atomic::AtomicBool;

    let mut doc = ProjectDocument::new("Cancel Export").unwrap();
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 2).unwrap();
    xy.x_cells[0][0] = Cell::number(1.0);
    xy.x_cells[1][0] = Cell::number(2.0);
    xy.data_sets[0].cells[0][0] = Cell::number(10.0);
    xy.data_sets[0].cells[1][0] = Cell::number(20.0);
    let ds = DataSheet::new("xy-1", "XY", TableArchetype::Xy(xy)).unwrap();
    let mut graph = GraphSheet::new_uninitialized_for_data(SheetId::new("graph-1"), &ds).unwrap();
    graph.initialized = true;
    doc.add_data_sheet(ds).unwrap();
    doc.add_graph_sheet(graph).unwrap();

    let dir = unique_temp_dir("cancel-export");
    let out_path = dir.join("cancelled.svg");
    let cancelled = AtomicBool::new(true);
    let err = super::export_from_document(&super::ExportRequest {
        doc: &doc,
        out_path: &out_path,
        format: ExportFormat::Document(DocumentExportFormat::Svg),
        sheet: Some("graph-1"),
        dpi: None,
        pretty: true,
        tab_index: None,
        pdf_version: PdfVersion::default(),
        embedded_truetype_font: None,
        experimental: false,
        advanced: super::AdvancedExportOptions::default(),
        cancelled: Some(&cancelled),
    })
    .unwrap_err();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        matches!(err, CliError::Interrupted(ref msg) if msg.contains("cli.export_from_document")),
        "expected Interrupted cancellation error, got {err:?}"
    );
    assert_eq!(err.exit_code(), crate::error::EXIT_INTERRUPTED);
    assert!(!out_path.exists(), "cancelled export must not write output file");
}

#[test]
fn pre_export_recalculation_propagates_cancellation_instead_of_warning() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, Instant};

    use curvebook_doc::{AnalysisKind, AnalysisSpec, DescriptiveSpec, ErrorCode, ResultSheet, ResultStatus};

    let mut doc = build_sample_doc_with_graph_and_layout().unwrap();
    let spec = AnalysisSpec::new("res-cancel", "data-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let mut res = ResultSheet::new(spec).unwrap();
    res.status = ResultStatus::Dirty;
    doc.add_result_sheet(res).unwrap();

    // Pre-cancelled budget must return CliError::Engine(Cancelled) rather than pushing a warning.
    let budget = crate::cmd_run_batch::RunBudget::with_parts(Instant::now() + Duration::from_secs(60), Arc::new(AtomicBool::new(true)), 1024 * 1024);
    let mut warnings = Vec::new();
    let err = super::recalculate_dirty_for_export(
        &mut doc,
        &[SheetId::new("res-cancel")],
        ExportFormat::Document(DocumentExportFormat::Csv),
        &budget,
        &mut warnings,
    )
    .unwrap_err();
    assert!(matches!(err, CliError::Engine(ref e) if e.code == ErrorCode::Cancelled), "expected CliError::Engine(Cancelled), got {err:?}");
    assert!(warnings.is_empty(), "cancellation must not be downgraded to a warning: {warnings:?}");

    // Expired deadline budget must also return CliError::Engine(Cancelled).
    let expired = crate::cmd_run_batch::RunBudget::with_parts(Instant::now(), Arc::new(AtomicBool::new(false)), 1024 * 1024);
    let err_expired = super::recalculate_dirty_for_export(
        &mut doc,
        &[SheetId::new("res-cancel")],
        ExportFormat::Document(DocumentExportFormat::Csv),
        &expired,
        &mut warnings,
    )
    .unwrap_err();
    assert!(
        matches!(err_expired, CliError::Engine(ref e) if e.code == ErrorCode::Cancelled),
        "expected CliError::Engine(Cancelled) on deadline expiry, got {err_expired:?}"
    );
    assert!(warnings.is_empty());
}

#[test]
fn cli_strict_flag_parses_succeeds_when_clean_and_refuses_degraded_exports_without_writing_bytes() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, CurveSamplePoint, ErrorCode, FittedCurveOverlay, NonlinearFitSpec, RegressionOverlaySpec, ResultSheet,
        ResultStatus,
    };

    let defaults = parse_convert_args(&[String::from("in.curvebook"), String::from("out.svg")]).unwrap();
    assert!(!defaults.advanced.strict);
    let parsed_strict = parse_convert_args(&[String::from("in.curvebook"), String::from("out.svg"), String::from("--strict")]).unwrap();
    assert!(parsed_strict.advanced.strict);

    let dir = unique_temp_dir("strict-cli");
    let clean_doc = build_sample_doc_with_graph_and_layout().unwrap();
    let clean_in = dir.join("clean.curvebook");
    let clean_out = dir.join("clean.svg");
    save_project_file(&clean_in, &clean_doc).unwrap();

    // 1. Clean export via `run_export --strict` succeeds and writes valid SVG.
    run_export(&[
        clean_in.to_string_lossy().into_owned(),
        clean_out.to_string_lossy().into_owned(),
        String::from("--sheet"),
        String::from("graph-1"),
        String::from("--strict"),
    ])
    .expect("clean --strict export must succeed");
    assert!(clean_out.exists() && std::fs::read_to_string(&clean_out).unwrap().contains("<svg"));

    // 2. Degraded export (pending fitted curve): non-strict succeeds, strict refuses with zero bytes written.
    let mut degraded_doc = clean_doc;
    let spec = AnalysisSpec::new("fit-1", "data-1", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear")))).unwrap();
    let mut res = ResultSheet::new(spec).unwrap();
    res.status = ResultStatus::Dirty;
    let pt = |x: f64, y: f64| CurveSamplePoint { x, y, ci_lower: None, ci_upper: None, pred_lower: None, pred_upper: None };
    res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: vec![pt(1.0, 2.5), pt(3.0, 7.5)],
    });
    degraded_doc.add_result_sheet(res).unwrap();
    degraded_doc.graph_sheet_mut(&SheetId::new("graph-1")).unwrap().spec.series[0].regression_overlay = Some(RegressionOverlaySpec {
        result_sheet_id: SheetId::new("fit-1"),
        sample_segments: 20,
        show_confidence_band: false,
        show_prediction_band: false,
        shaded_ribbon: false,
    });

    let refused_svg = dir.join("refused.svg");
    let strict_adv = super::AdvancedExportOptions { strict: true, ..Default::default() };
    let err = super::export_from_document(&super::ExportRequest {
        doc: &degraded_doc,
        out_path: &refused_svg,
        format: ExportFormat::Document(DocumentExportFormat::Svg),
        sheet: Some("graph-1"),
        dpi: None,
        pretty: true,
        tab_index: None,
        pdf_version: PdfVersion::default(),
        embedded_truetype_font: None,
        experimental: false,
        advanced: strict_adv.clone(),
        cancelled: None,
    })
    .expect_err("--strict must refuse export with omitted fitted curve");
    assert!(
        matches!(err, CliError::Engine(ref e) if e.code == ErrorCode::Conflict && e.message().contains("pending_regression_result")),
        "expected Conflict error mentioning pending_regression_result, got {err:?}"
    );
    assert!(!refused_svg.exists(), "strict refusal must write zero bytes to disk");

    // Existing file must remain intact on strict refusal.
    let sentinel_svg = dir.join("sentinel.svg");
    std::fs::write(&sentinel_svg, b"KEEP-ME").unwrap();
    let _ = super::export_from_document(&super::ExportRequest {
        doc: &degraded_doc,
        out_path: &sentinel_svg,
        format: ExportFormat::Document(DocumentExportFormat::Svg),
        sheet: Some("graph-1"),
        dpi: None,
        pretty: true,
        tab_index: None,
        pdf_version: PdfVersion::default(),
        embedded_truetype_font: None,
        experimental: false,
        advanced: strict_adv.clone(),
        cancelled: None,
    })
    .expect_err("strict refusal must fail");
    assert_eq!(std::fs::read(&sentinel_svg).unwrap(), b"KEEP-ME");

    // 3. Stale dirty result sheet CSV export under `strict: true` refuses before writing any bytes.
    let refused_csv = dir.join("stale.csv");
    let csv_err = super::export_from_document(&super::ExportRequest {
        doc: &degraded_doc,
        out_path: &refused_csv,
        format: ExportFormat::Document(DocumentExportFormat::Csv),
        sheet: Some("fit-1"),
        dpi: None,
        pretty: true,
        tab_index: None,
        pdf_version: PdfVersion::default(),
        embedded_truetype_font: None,
        experimental: false,
        advanced: strict_adv,
        cancelled: None,
    })
    .expect_err("--strict must refuse stale dirty result CSV export");
    assert!(
        matches!(csv_err, CliError::Engine(ref e) if e.code == ErrorCode::Conflict && e.message().contains("pending_result_sheet")),
        "expected Conflict error mentioning pending_result_sheet, got {csv_err:?}"
    );
    assert!(!refused_csv.exists(), "strict CSV refusal must write zero bytes to disk");

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn strict_refuses_interchange_files_that_would_lose_content() {
    let dir = unique_temp_dir("strict-interchange");
    let with_graph = build_sample_doc_with_graph_and_layout().unwrap();
    let mut data_only = curvebook_doc::ProjectDocument::new("Data only").unwrap();
    data_only.add_data_sheet(with_graph.data_sheets.first().unwrap().clone()).unwrap();

    for (name, input) in [("graph", &with_graph), ("data", &data_only)] {
        let source = dir.join(format!("{name}.curvebook"));
        save_project_file(&source, input).unwrap();
        for ext in ["pzfx", "prism"] {
            let out = dir.join(format!("{name}.{ext}"));
            let args = [source.to_string_lossy().into_owned(), out.to_string_lossy().into_owned(), String::from("--strict")];
            let res = run_export(&args);
            if name == "data" {
                res.unwrap_or_else(|err| panic!("{ext}: nothing is lost, got {err:?}"));
                assert!(out.exists(), "{ext}");
            } else {
                let err = res.expect_err("the graph is dropped");
                assert!(matches!(err, CliError::Engine(ref e) if e.code == curvebook_doc::ErrorCode::Conflict), "{ext}: {err:?}");
                assert!(!out.exists(), "{ext}: a refused export writes nothing");
                run_export(&args[..2]).expect("allowed without --strict");
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_rejects_inapplicable_xlsx_and_sheet_flags() {
    let dir = unique_temp_dir("inapplicable-flags");
    let doc = build_sample_doc_with_graph_and_layout().unwrap();
    let archive = dir.join("study.curvebook");
    save_project_file(&archive, &doc).unwrap();
    let csv = dir.join("input.csv");
    std::fs::write(&csv, "X,Y\n1,2\n3,4\n").unwrap();

    // 1. `--xlsx-*` on non-XLSX input returns Usage error (`CB-1975`).
    let out_cbk = dir.join("from_csv.curvebook");
    let err_xlsx = run_convert(&[csv.display().to_string(), out_cbk.display().to_string(), String::from("--xlsx-no-header")])
        .expect_err("--xlsx-* on CSV must fail with Usage");
    assert!(matches!(err_xlsx, CliError::Usage(_)), "got {err_xlsx:?}");
    assert!(!out_cbk.exists());

    // 2. `--sheet` on whole-project output formats returns Usage error (`CB-1975`).
    for out_name in ["whole.curvebook", "whole.pzfx", "whole.prism", "whole.cbtemplate", "whole.curvebook.d"] {
        let out = dir.join(out_name);
        let err_sheet = run_convert(&[archive.display().to_string(), out.display().to_string(), String::from("--sheet"), String::from("data-1")])
            .expect_err("--sheet on whole-project output must fail with Usage");
        assert!(matches!(err_sheet, CliError::Usage(_)), "{out_name}: got {err_sheet:?}");
        assert!(!out.exists(), "{out_name} must not be created");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn convert_export_and_batch_refuse_inapplicable_format_options() {
    let dir = unique_temp_dir("inapplicable-export-opts");
    let doc = build_sample_doc_with_graph_and_layout().unwrap();
    let archive = dir.join("study.curvebook");
    save_project_file(&archive, &doc).unwrap();

    // 1. CLI `convert`/`export` refuses inapplicable format options before writing any bytes.
    let cli_cases: [(&str, &[&str], &str); 12] = [
        ("fig.svg", &["--jpeg-quality", "80"], "jpeg_quality"),
        ("fig.svg", &["--dpi", "300"], "dpi"),
        ("fig.png", &["--svg-precision", "4"], "svg_precision"),
        ("fig.png", &["--svg-outline-text"], "svg_outline_text"),
        ("fig.png", &["--pdf-version", "1.4"], "pdf_version"),
        ("fig.png", &["--pdf-color-space", "cmyk"], "pdf_color_space"),
        ("fig.png", &["--pdf-outline-text"], "pdf_outline_text"),
        ("fig.png", &["--ttf-font", "nonexistent.ttf"], "ttf_font"),
        ("fig.pdf", &["--width-px", "640"], "width_px"),
        ("data.csv", &["--tiff-compression", "lzw"], "tiff_compression"),
        ("fig.svg", &["--experimental"], "experimental"),
        ("out.pzfx", &["--experimental"], "experimental"),
    ];
    for (out_name, extra_flags, expected_opt) in cli_cases {
        let out = dir.join(out_name);
        let mut args = vec![archive.display().to_string(), out.display().to_string()];
        args.extend(extra_flags.iter().map(|s| (*s).to_owned()));
        let err = run_export(&args).expect_err(&format!("{out_name} with {extra_flags:?} must fail"));
        assert!(
            matches!(err, CliError::Usage(ref msg) if msg.contains(expected_opt)),
            "{out_name}/{expected_opt}: expected Usage mentioning `{expected_opt}`, got {err:?}"
        );
        assert!(!out.exists(), "{out_name} must not be written when options are inapplicable");
    }

    // 2. Batch manifest `exports[]` refuses inapplicable format options with Schema (`BadInput`).
    let batch_cases = [
        ("out.svg", "svg", serde_json::json!({ "dpi": 300 }), "dpi"),
        ("out.png", "png", serde_json::json!({ "pretty": false }), "pretty"),
        ("out.png", "png", serde_json::json!({ "pdf_version": "1.7" }), "pdf_version"),
        ("out.pdf", "pdf", serde_json::json!({ "height_px": 400 }), "height_px"),
        ("out.svg", "svg", serde_json::json!({ "tab_index": 0 }), "tab_index"),
        ("out.pzfx", "pzfx", serde_json::json!({ "jpeg_quality": 90 }), "jpeg_quality"),
        ("out.svg", "svg", serde_json::json!({ "experimental": true }), "experimental"),
        ("out.pzfx", "pzfx", serde_json::json!({ "experimental": true }), "experimental"),
    ];
    for (idx, (out_name, fmt, extra, expected_opt)) in batch_cases.into_iter().enumerate() {
        let manifest_path = dir.join(format!("batch_{idx}.json"));
        let mut export_entry = serde_json::json!({ "format": fmt, "out": out_name });
        if let (Some(dst), Some(src)) = (export_entry.as_object_mut(), extra.as_object()) {
            for (k, v) in src {
                dst.insert(k.clone(), v.clone());
            }
        }
        let manifest = serde_json::json!({
            "schema": "curvebook.batch.v1",
            "project": archive.file_name().unwrap().to_string_lossy(),
            "exports": [export_entry],
        });
        std::fs::write(&manifest_path, serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
        let err = crate::cmd_run_batch::run_batch(&[manifest_path.display().to_string(), String::from("--workdir"), dir.display().to_string()])
            .expect_err(&format!("batch {fmt}/{expected_opt} must fail"));
        assert_eq!(err.to_json_envelope().error.code, curvebook_doc::ErrorCode::BadInput, "batch {fmt}/{expected_opt}: got {err:?}");
        assert!(err.to_string().contains(expected_opt), "batch {fmt}/{expected_opt}: got {err}");
        assert!(!dir.join(out_name).exists(), "batch {out_name} must not be written");
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn export_csv_cli_excluded_mode_and_no_column_titles_match_engine() {
    use super::{AdvancedExportOptions, ExportRequest, export_from_document};
    use curvebook_doc::{Cell, ColumnDesignHint, ColumnTable, DataSetColumn, DataSheet, SubcolumnMode, TableArchetype};
    use curvebook_engine::Session;
    use curvebook_format::ExcludedExportMode;

    let mut doc = ProjectDocument::new("CLI CSV Export").unwrap();
    let mut ds_a = DataSetColumn::new("Dose, \"mg\"", 3, 1).unwrap();
    ds_a.cells = vec![vec![Cell::number(0.0)], vec![Cell::excluded_number(12.345_678_901_234)], vec![Cell::empty()]].into();
    let mut ds_b = DataSetColumn::new("Notes", 3, 1).unwrap();
    ds_b.cells = vec![vec![Cell::text("ok")], vec![Cell::excluded_text("QC_FAIL")], vec![Cell::text("tail")]].into();
    doc.data_sheets.push(
        DataSheet::new(
            SheetId::new("ds-mix"),
            "Mix",
            TableArchetype::Column(ColumnTable {
                subcolumn_mode: SubcolumnMode::Single,
                data_sets: vec![ds_a, ds_b],
                row_titles: Vec::new(),
                row_titles_expanded: false,
                design_hint: ColumnDesignHint::default(),
            }),
        )
        .unwrap(),
    );

    let dir = std::env::temp_dir().join(format!("curvebook_cli_csv_r39_3_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let archive = dir.join("mix.curvebook");
    curvebook_format::save_project_file(&archive, &doc).unwrap();

    let mut session = Session::from_document(doc.clone());
    for (name, cli_mode, engine_mode, include_titles, expect_warn) in [
        ("marked.csv", ExcludedExportMode::Marked, "marked", true, false),
        ("blank.csv", ExcludedExportMode::Blank, "blank", true, true),
        ("plain_no_hdr.csv", ExcludedExportMode::PlainValue, "plain_value", false, true),
    ] {
        let out_path = dir.join(name);
        let summary = export_from_document(&ExportRequest {
            doc: &doc,
            out_path: &out_path,
            format: ExportFormat::Document(DocumentExportFormat::Csv),
            sheet: Some("ds-mix"),
            dpi: None,
            pretty: true,
            tab_index: None,
            pdf_version: PdfVersion::Pdf17,
            embedded_truetype_font: None,
            experimental: false,
            advanced: AdvancedExportOptions {
                excluded_mode: Some(cli_mode),
                include_column_titles: Some(include_titles),
                ..AdvancedExportOptions::default()
            },
            cancelled: None,
        })
        .unwrap();
        let cli_csv = std::fs::read_to_string(&out_path).unwrap();
        let eng = session
            .execute(
                "table.exportCsv",
                serde_json::json!({
                    "sheet_id": "ds-mix",
                    "excluded_mode": engine_mode,
                    "include_column_titles": include_titles,
                }),
            )
            .unwrap();
        assert_eq!(cli_csv, eng.payload["csv"].as_str().unwrap(), "CLI vs engine mismatch for {name}");
        assert_eq!(summary.excluded_mode, Some(engine_mode));
        assert_eq!(summary.excluded_cells_count, 2);
        assert_eq!(summary.warnings.iter().any(|w| w.contains("excluded_flags_dropped")), expect_warn, "warning mismatch for {name}");
    }

    // CLI parser handles new flags and refuses invalid / conflicting / inapplicable combinations.
    let parsed = parse_convert_args(&[
        archive.display().to_string(),
        dir.join("p.csv").display().to_string(),
        String::from("--excluded-mode"),
        String::from("plain_value"),
        String::from("--no-column-titles"),
    ])
    .unwrap();
    assert_eq!(parsed.advanced.excluded_mode, Some(ExcludedExportMode::PlainValue));
    assert_eq!(parsed.advanced.include_column_titles, Some(false));

    let bad_mode = parse_convert_args(&[
        archive.display().to_string(),
        dir.join("bad.csv").display().to_string(),
        String::from("--excluded-mode"),
        String::from("bogus"),
    ]);
    assert!(matches!(bad_mode, Err(CliError::Usage(_))));

    let conflict = parse_convert_args(&[
        archive.display().to_string(),
        dir.join("c.csv").display().to_string(),
        String::from("--include-column-titles"),
        String::from("--no-column-titles"),
    ]);
    assert!(matches!(conflict, Err(CliError::Usage(_))));

    let svg_err = run_export(&[
        archive.display().to_string(),
        dir.join("bad.svg").display().to_string(),
        String::from("--excluded-mode"),
        String::from("blank"),
    ]);
    assert!(matches!(svg_err, Err(CliError::Usage(ref m)) if m.contains("excluded_mode")));

    let png_err = run_export(&[archive.display().to_string(), dir.join("bad.png").display().to_string(), String::from("--no-column-titles")]);
    assert!(matches!(png_err, Err(CliError::Usage(ref m)) if m.contains("include_column_titles")));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn export_result_delimited_cli_omits_titles_without_losing_rows() {
    let dir = unique_temp_dir("result-header");
    let archive = dir.join("source.curvebook");
    let mut session = curvebook_engine::Session::from_document(build_sample_doc_with_graph_and_layout().unwrap());
    session.execute("stats.run", serde_json::json!({ "sheet_id": "result", "source_sheet_id": "data-1", "kind": "descriptive" })).unwrap();
    save_project_file(&archive, session.document()).unwrap();

    for ext in ["csv", "tsv"] {
        for tab in [None, Some("0")] {
            let export = |label: &str, include_header| {
                let output = dir.join(format!("{label}.{ext}"));
                let mut args = vec![archive.display().to_string(), output.display().to_string(), "--sheet".into(), "result".into()];
                if let Some(tab_index) = tab {
                    args.extend(["--tab-index".into(), String::from(tab_index)]);
                }
                if !include_header {
                    args.push("--no-column-titles".into());
                }
                run_export(&args).unwrap();
                std::fs::read_to_string(output).unwrap()
            };
            let full = export("full", true);
            let body = export("body", false);
            let (_, rows) = full.split_once('\n').expect("header followed by result rows");
            assert!(!rows.is_empty(), "expected populated {ext} result for tab {tab:?}");
            assert_eq!(body, rows, "{ext} with tab {tab:?}: only the header should be omitted");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}
