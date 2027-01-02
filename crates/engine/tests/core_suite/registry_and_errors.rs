//! Integration tests verifying `CommandSpec` registry completeness, `docs/command-ids.md` parity,
//! RFC-6901 parameter validation errors, exhaustive `EngineError` mappings, and deterministic replay.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use crate::prelude::*;
use std::collections::BTreeSet;
use std::sync::atomic::AtomicBool;

use curvebook_chart::ChartError;
use curvebook_engine::cmd::{CommandGroup, Effects};
use curvebook_engine::{ErrorCode, cmd};
use curvebook_fit::FitError;
use curvebook_format::{FormatError, MemoryJournalBackend};
use curvebook_math::MathError;
use curvebook_pdf::PdfError;
use curvebook_platform::{PlatformError, TimeoutKind};
use curvebook_render::RenderError;
use curvebook_stats::StatsError;
use curvebook_svg::SvgError;
use curvebook_transform::TransformError;

fn is_valid_command_id_format(id: &str) -> bool {
    const AREAS: &[&str] = &[
        "project",
        "file",
        "edit",
        "sheet",
        "table",
        "info",
        "analyze",
        "transform",
        "stats",
        "fit",
        "analysis",
        "result",
        "graph",
        "layout",
        "export",
    ];
    let Some((area, action)) = id.split_once('.') else { return false };
    let mut chars = action.bytes();
    let Some(first) = chars.next() else { return false };
    !action.contains('.')
        && !area.is_empty()
        && area.bytes().all(|b| b.is_ascii_lowercase())
        && AREAS.contains(&area)
        && first.is_ascii_lowercase()
        && chars.all(|b| b.is_ascii_alphanumeric())
}

#[test]
fn registry_matches_command_id_category_effect_and_schema_spec() {
    let built = cmd::build_registry().expect("registry build must succeed with zero duplicates");
    let reg = cmd::registry();
    assert_eq!(built.len(), 154, "expected 154 registered commands");
    assert_eq!(reg.len(), 154);

    let built_ids: BTreeSet<&str> = built.specs().map(|s| s.id).collect();
    let reg_ids: BTreeSet<&str> = reg.specs().map(|s| s.id).collect();
    assert_eq!(built_ids, reg_ids, "cmd::build_registry() IDs must match cmd::registry() 1:1");
    assert_eq!(reg_ids.len(), 154, "command IDs must be unique across all 154 commands");

    let mut group_total = 0usize;
    for &group in CommandGroup::all() {
        assert!(!group.as_str().trim().is_empty() && !group.title().trim().is_empty());
        let group_specs = reg.specs_by_group(group);
        assert!(!group_specs.is_empty(), "group `{}` has zero commands", group.as_str());
        group_total += group_specs.len();
    }
    assert_eq!(group_total, 154, "CommandGroup::all() partition must sum to 154");

    let markdown = cmd::render_commands_markdown();
    assert!(markdown.starts_with("# CurveBook Command Reference\n"));

    for spec in reg.specs() {
        assert!(!spec.label.trim().is_empty() && !spec.summary.trim().is_empty(), "{}", spec.id);
        if matches!(spec.id, "project.inspect" | "project.audit" | "table.simulateXy") {
            assert!(spec.menu_path.is_empty(), "headless-only `{}` must not advertise a non-existent menu path", spec.id);
        } else {
            assert!(!spec.menu_path.trim().is_empty(), "{}", spec.id);
        }
        assert!(is_valid_command_id_format(spec.id), "command `{}` violates docs/command-ids.md canonical syntax", spec.id);
        assert_eq!(spec.effects.bits(), Effects::from_bits_truncate(spec.effects.bits()).bits(), "{}", spec.id);
        assert_eq!(spec.effects.flag_names().len() as u32, spec.effects.bits().count_ones(), "{}", spec.id);
        if spec.effects.contains(Effects::MAY_DISCARD_DATA) {
            assert!(spec.effects.intersects(Effects::MUTATES_DOCUMENT | Effects::WRITES_FILESYSTEM), "{}", spec.id);
        }

        let schema = (spec.input_schema)();
        let obj = schema.as_object().unwrap_or_else(|| panic!("schema for `{}` must be a JSON object", spec.id));
        let schema_type = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        assert!(!schema_type.is_empty(), "schema for `{}` must declare non-empty string `type`", spec.id);
        if schema_type == "object" {
            assert!(obj.get("properties").is_none_or(|p| p.is_object()), "schema `properties` for `{}` must be object", spec.id);
        }
        assert!(markdown.contains(spec.id), "markdown documentation missing command `{}`", spec.id);
    }
}

#[test]
fn bad_params_emit_structured_bad_input_with_rfc6901_pointer() {
    let mut session = Session::new();
    run_cmds(
        &mut session,
        &[
            (
                "sheet.createData",
                json!({ "sheet_id": "d1", "title": "Dose", "kind": "column", "cols": 2, "rows": 3, "auto_info": true, "info_sheet_id": "i1", "auto_graph": true, "graph_sheet_id": "g1" }),
            ),
            ("table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }] })),
            ("layout.create", json!({ "sheet_id": "l1", "title": "Layout" })),
            ("stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "descriptive" })),
        ],
    );

    for (cmd_id, params, ptr) in [
        ("sheet.createData", json!({ "title": 123 }), "/title"),
        ("sheet.rename", json!({ "title": "Renamed" }), "/sheet_id"),
        ("info.create", json!({ "title": 123 }), "/title"),
        ("info.linkToDataSheet", json!({ "info_sheet_id": "i1" }), "/data_sheet_id"),
        ("info.setNote", json!({ "sheet_id": "d1" }), "/text"),
        ("info.setConstant", json!({ "sheet_id": "d1", "value": 1 }), "/name"),
        ("table.setCells", json!({ "sheet_id": "d1", "edits": [{ "row": "bad", "col": 0, "value": 1.0 }] }), "/edits/0/row"),
        ("table.setCell", json!({ "sheet_id": "d1", "row": -1, "col": 0, "value": 1.0 }), "/row"),
        ("table.sortRows", json!({ "sheet_id": "d1", "by": "invalid" }), "/by"),
        ("table.setRowTitlesExpanded", json!({ "sheet_id": "d1", "expanded": "yes" }), "/expanded"),
        ("table.setColumnDesignHint", json!({ "sheet_id": "d1", "design_hint": "PrecomputedError" }), "/design_hint"),
        ("table.setXyMode", json!({ "sheet_id": "d1", "x_mode": "bogus" }), "/x_mode"),
        ("table.setGroupedStructure", json!({ "sheet_id": "d1", "row_numeric_spacing": [1.0, 2.0, 3.0] }), "/sheet_id"),
        ("sheet.addFloatingNote", json!({ "sheet_id": "d1", "bounds_pt": "bad" }), "/bounds_pt"),
        ("analysis.updateParams", json!({}), "/sheet_id"),
        ("graph.setKind", json!({ "sheet_id": "g1" }), "/kind"),
        ("layout.addPanel", json!({ "sheet_id": "l1", "row": -2 }), "/row"),
        ("export.png", json!({ "sheet_id": "g1", "dpi": "300" }), "/dpi"),
    ] {
        assert_bad_pointer(&mut session, cmd_id, params, ptr);
    }
}

fn check_mapped<E: Into<EngineError>>(err: E, expected: ErrorCode) {
    let eng = err.into();
    assert_eq!(eng.code, expected);
    assert_eq!(eng.category, expected.category());
    assert!(!eng.message().is_empty());
}

fn expected_doc_code(err: &DocError) -> ErrorCode {
    match err {
        DocError::EmptyIdentifier
        | DocError::InvalidIdentifier { .. }
        | DocError::InvalidSubcolumnCount { .. }
        | DocError::IncompatibleSubcolumnMode { .. }
        | DocError::CellOutOfBounds { .. }
        | DocError::InvalidCellValue { .. }
        | DocError::InvalidGraphSpec { .. }
        | DocError::InvalidLayoutSpec { .. }
        | DocError::InvalidResultSheet { .. }
        | DocError::InvalidImageAsset { .. }
        | DocError::InvalidInfoSheet { .. }
        | DocError::InvalidFloatingNote { .. }
        | DocError::InvalidAnalysisSpec { .. }
        | DocError::SheetIndexOutOfBounds { .. }
        | DocError::InvalidConfidenceLevel { .. }
        | DocError::InvalidAxisSegments { .. }
        | DocError::InvalidAxisSegmentOrder { .. }
        | DocError::IncompatibleRetargetTable { .. } => ErrorCode::BadInput,
        DocError::TooManyRows { .. }
        | DocError::TooManyDataSets { .. }
        | DocError::TooManySubcolumns { .. }
        | DocError::TooManyCells { .. }
        | DocError::ProjectCellTextTooLarge { .. }
        | DocError::TooManyLayoutItems { .. }
        | DocError::TooManySheets { .. }
        | DocError::TooManyImageAssets { .. }
        | DocError::ImageAssetsTooLarge { .. }
        | DocError::TitleTooLong { .. } => ErrorCode::ResourceLimit,
        DocError::SheetFrozen { .. } => ErrorCode::FrozenSheet,
        DocError::SheetNotFound { .. } => ErrorCode::NotFound,
        DocError::DuplicateSheetId { .. } => ErrorCode::AlreadyExists,
    }
}

fn expected_summary_point_code(err: &SummaryPointError) -> ErrorCode {
    match err {
        SummaryPointError::NotParametricSummaryMode { .. } | SummaryPointError::NegativeSpread { .. } | SummaryPointError::SpreadOverflow { .. } => {
            ErrorCode::BadInput
        }
        SummaryPointError::MissingSpread | SummaryPointError::MissingSampleSize | SummaryPointError::SampleSizeBelowOne { .. } => {
            ErrorCode::InsufficientData
        }
    }
}

fn expected_math_code(err: &MathError) -> ErrorCode {
    match err {
        MathError::EmptyInput => ErrorCode::InsufficientData,
        MathError::DimensionMismatch { .. } | MathError::InvalidParameter { .. } | MathError::DomainError { .. } => ErrorCode::BadInput,
        MathError::SingularMatrix { .. } | MathError::NotPositiveDefinite { .. } | MathError::NotConverged { .. } => ErrorCode::SolverFailed,
    }
}

#[test]
fn exhaustive_error_mappings_cover_all_nine_domain_enums() {
    let s = SheetId::new("d1");
    for err in [
        DocError::EmptyIdentifier,
        DocError::TooManyRows { count: 10, max: 5 },
        DocError::TooManyDataSets { count: 10, max: 5 },
        DocError::TooManySubcolumns { count: 10, max: 5 },
        DocError::TooManyCells { count: 50_000_000, max: 30_000_000 },
        DocError::ProjectCellTextTooLarge { total_bytes: 300_000_000, max_bytes: 268_435_456 },
        DocError::TooManyLayoutItems { count: 65, max: 64 },
        DocError::TooManySheets { count: 10, max: 5 },
        DocError::TooManyImageAssets { count: 257, max: 256 },
        DocError::ImageAssetsTooLarge { total_bytes: 200_000_000, max_bytes: 134_217_728 },
        DocError::TitleTooLong { byte_len: 300, max: 128 },
        DocError::InvalidSubcolumnCount { count: 0 },
        DocError::IncompatibleSubcolumnMode { archetype: TableKind::Column, mode: SubcolumnMode::Single },
        DocError::SheetFrozen { sheet_id: s.clone() },
        DocError::CellOutOfBounds { row: 1, col: 2, subcol: 0 },
        DocError::InvalidCellValue { archetype: TableKind::Column, row: 0, col: 0, reason: "bad" },
        DocError::InvalidGraphSpec { field: "axis.stroke_width_pt", reason: "must be >= 0" },
        DocError::InvalidLayoutSpec { reason: "width must be > 0" },
        DocError::InvalidResultSheet { reason: "result.scalars.value" },
        DocError::InvalidImageAsset { reason: "pixel_size must be > 0" },
        DocError::InvalidInfoSheet { reason: "info_constant.value" },
        DocError::InvalidFloatingNote { reason: "bounds_pt must be finite" },
        DocError::InvalidAnalysisSpec { reason: "non-finite float" },
        DocError::SheetNotFound { sheet_id: s.clone() },
        DocError::SheetIndexOutOfBounds { folder: SheetFolderKind::Data, index: 3, len: 1 },
        DocError::DuplicateSheetId { sheet_id: s },
        DocError::InvalidConfidenceLevel { percent: 101.0 },
        DocError::InvalidAxisSegments { count: 4 },
        DocError::InvalidAxisSegmentOrder { first_index: 0, second_index: 1 },
        DocError::IncompatibleRetargetTable { analysis_title: String::from("Fit"), target_kind: TableKind::Column },
    ] {
        let code = expected_doc_code(&err);
        check_mapped(err, code);
    }

    for err in [
        FormatError::Io(String::from("io")),
        FormatError::Json(String::from("json")),
        FormatError::Doc(DocError::EmptyIdentifier),
        FormatError::InvalidZip { reason: String::from("zip") },
        FormatError::CorruptCrc { entry: String::from("doc.json"), expected: 1, actual: 2 },
        FormatError::UnsupportedCompression { entry: String::from("doc.json"), method: 99 },
        FormatError::ZipBomb { reason: String::from("ratio") },
        FormatError::FileTooLarge { path: String::from("big.csv"), actual_bytes: Some(2048), limit_bytes: 1024 },
        FormatError::UnsafePath { path: String::from("../x") },
        FormatError::DuplicateEntry { path: String::from("doc.json") },
        FormatError::MissingArchiveEntry { path: String::from("doc.json") },
        FormatError::UnsupportedSchemaVersion { version: 99, max_supported: 3 },
        FormatError::InvalidArchiveKind { expected: "project", found: "template" },
        FormatError::DependencyCycle { cycle: vec![SheetId::new("a"), SheetId::new("b")] },
        FormatError::NonFiniteFloat { location: String::from("y[0]") },
        FormatError::CsvParse { line: 3, reason: String::from("quote") },
        FormatError::XmlParse { offset: 12, reason: String::from("eof") },
        FormatError::XmlLimitExceeded { offset: 12, reason: String::from("DOM heap budget exceeded") },
        FormatError::XmlDepthExceeded { depth: 200, max: 128 },
        FormatError::UnsupportedFormat { reason: String::from("unknown") },
        FormatError::InvalidPipeline { reason: String::from("bad") },
        FormatError::ExportRefused { reason: String::from("failed result") },
        FormatError::InvalidJournal { reason: String::from("bad seq") },
        FormatError::JournalLimitExceeded { reason: String::from("cap") },
        FormatError::WorksheetRangeExceeded {
            sheet_name: String::from("Sheet1"),
            cell: String::from("A1048576"),
            detail: String::from("exceeds limit"),
        },
        FormatError::ReadOnlyTarget { path: String::from("locked.curvebook.d") },
        FormatError::ModifiedExternally { path: String::from("shared.curvebook.d") },
    ] {
        let code = match &err {
            FormatError::Io(_) => ErrorCode::IoError,
            FormatError::Json(_)
            | FormatError::InvalidZip { .. }
            | FormatError::CorruptCrc { .. }
            | FormatError::MissingArchiveEntry { .. }
            | FormatError::NonFiniteFloat { .. }
            | FormatError::CsvParse { .. }
            | FormatError::XmlParse { .. } => ErrorCode::CorruptData,
            FormatError::Doc(inner) => expected_doc_code(inner),
            FormatError::LeaseContention { .. } | FormatError::ReadOnlyTarget { .. } | FormatError::ModifiedExternally { .. } => ErrorCode::Conflict,
            FormatError::UnsupportedZip64 { .. }
            | FormatError::UnsupportedCompression { .. }
            | FormatError::InvalidArchiveKind { .. }
            | FormatError::UnsupportedFormat { .. } => ErrorCode::UnsupportedFormat,
            FormatError::ZipBomb { .. }
            | FormatError::FileTooLarge { .. }
            | FormatError::XmlLimitExceeded { .. }
            | FormatError::XmlDepthExceeded { .. }
            | FormatError::JournalLimitExceeded { .. }
            | FormatError::WorksheetRangeExceeded { .. } => ErrorCode::ResourceLimit,
            FormatError::UnsafePath { .. } => ErrorCode::PathEscape,
            FormatError::DuplicateEntry { .. } => ErrorCode::AlreadyExists,
            FormatError::UnsupportedSchemaVersion { .. } => ErrorCode::UnsupportedVersion,
            FormatError::DependencyCycle { .. } => ErrorCode::CycleDetected,
            FormatError::InvalidPipeline { .. } | FormatError::ExportRefused { .. } | FormatError::InvalidJournal { .. } => ErrorCode::BadInput,
        };
        check_mapped(err, code);
    }

    for err in [
        TransformError::Doc(DocError::EmptyIdentifier),
        TransformError::Math(MathError::EmptyInput),
        TransformError::SummaryPoint(SummaryPointError::MissingSpread),
        TransformError::CircularDependency { cycle: vec![String::from("a"), String::from("b")] },
        TransformError::ParseError { position: 2, message: String::from("syntax") },
        TransformError::EvalError { message: String::from("div0") },
        TransformError::UnknownVariable { name: String::from("x") },
        TransformError::UnknownFunction { name: String::from("foo") },
        TransformError::ArityMismatch { function: String::from("log"), expected: String::from("1"), actual: 2 },
        TransformError::InvalidSpec { message: String::from("bad") },
        TransformError::IncompatibleTable { operation: "row_means", kind: TableKind::Xy },
        TransformError::UnsupportedSubcolumnMode {
            operation: "Transpose",
            table_kind: TableKind::Column,
            mode: SubcolumnMode::MeanSdN,
            reason: "pre-summarized column transpose",
        },
        TransformError::MissingHook { description: String::from("c1") },
        TransformError::UnknownEquation { equation_id: String::from("eq") },
        TransformError::InvalidInput { message: String::from("nan") },
        TransformError::FormulaWorkLimitExceeded { ops: 60_000_000, limit: 50_000_000 },
        TransformError::Cancelled,
    ] {
        let code = match &err {
            TransformError::Doc(e) => expected_doc_code(e),
            TransformError::Math(e) => expected_math_code(e),
            TransformError::SummaryPoint(e) => expected_summary_point_code(e),
            TransformError::CircularDependency { .. } => ErrorCode::CycleDetected,
            TransformError::ParseError { .. }
            | TransformError::UnknownVariable { .. }
            | TransformError::UnknownFunction { .. }
            | TransformError::ArityMismatch { .. }
            | TransformError::InvalidSpec { .. }
            | TransformError::IncompatibleTable { .. }
            | TransformError::UnsupportedSubcolumnMode { .. }
            | TransformError::InvalidInput { .. } => ErrorCode::BadInput,
            TransformError::EvalError { .. } => ErrorCode::SolverFailed,
            TransformError::MissingHook { .. } | TransformError::UnknownEquation { .. } => ErrorCode::NotFound,
            TransformError::FormulaWorkLimitExceeded { .. } => ErrorCode::ResourceLimit,
            TransformError::Cancelled => ErrorCode::Cancelled,
        };
        check_mapped(err, code);
    }

    for err in [
        StatsError::EmptyInput,
        StatsError::InsufficientSampleSize { context: "anova", required: 3, actual: 1 },
        StatsError::InvalidParameter { name: "alpha", value: 2.0 },
        StatsError::DimensionMismatch { expected: 4, actual: 2 },
        StatsError::RequiresRawReplicates,
        StatsError::UnsupportedSubcolumnMode {
            analysis: "Two-group t-test",
            table_kind: TableKind::Column,
            mode: SubcolumnMode::MeanSd,
            reason: "missing N",
        },
        StatsError::IncompatibleTable { analysis: "one_way_anova", actual: TableKind::Xy },
        StatsError::IncompatibleAnalysisSpec { expected: "t_test" },
        StatsError::ZeroVariance { context: "col" },
        StatsError::ZeroVarianceGroups { context: "welch", groups: vec![String::from("Control")] },
        StatsError::MissingColumn { index: 5 },
        StatsError::ReferenceLevelWithoutData { level: String::from("Vehicle") },
        StatsError::DuplicateSubjectGroupEntry { subject_id: String::from("S1"), group: String::from("Pre"), count: 2 },
        StatsError::NotConverged { algorithm: "reml" },
        StatsError::SummaryPoint(SummaryPointError::MissingSampleSize),
        StatsError::Math(MathError::DomainError { name: "x", value: -1.0 }),
        StatsError::Doc(DocError::SheetNotFound { sheet_id: SheetId::new("d1") }),
    ] {
        let code = match &err {
            StatsError::EmptyInput
            | StatsError::InsufficientSampleSize { .. }
            | StatsError::ZeroVariance { .. }
            | StatsError::ZeroVarianceGroups { .. }
            | StatsError::ReferenceLevelWithoutData { .. } => ErrorCode::InsufficientData,
            StatsError::InvalidParameter { .. }
            | StatsError::DimensionMismatch { .. }
            | StatsError::RequiresRawReplicates
            | StatsError::UnsupportedSubcolumnMode { .. }
            | StatsError::IncompatibleTable { .. }
            | StatsError::IncompatibleAnalysisSpec { .. }
            | StatsError::MissingColumn { .. }
            | StatsError::DuplicateSubjectGroupEntry { .. } => ErrorCode::BadInput,
            StatsError::NotConverged { .. } => ErrorCode::SolverFailed,
            StatsError::SummaryPoint(e) => expected_summary_point_code(e),
            StatsError::Math(e) => expected_math_code(e),
            StatsError::Doc(e) => expected_doc_code(e),
        };
        check_mapped(err, code);
    }

    for err in [
        FitError::EmptyInput,
        FitError::InsufficientData { required: 4, actual: 2 },
        FitError::InsufficientNumericColumns { required: 2, actual: 1 },
        FitError::UnknownEquation { id: String::from("bad_eq") },
        FitError::InvalidParameter { name: "top", reason: String::from("nan") },
        FitError::InvalidConstant { name: "HotKd_nM", reason: String::from("must be > 0") },
        FitError::IncompatibleTable { kind: TableKind::Column },
        FitError::ImpossibleWeights { reason: String::from("y=0") },
        FitError::RequiresRawReplicates { analysis: "Deming regression" },
        FitError::UnsupportedSubcolumnMode {
            analysis: "Nonlinear regression",
            table_kind: TableKind::Xy,
            mode: SubcolumnMode::MeanSd,
            reason: "missing N",
        },
        FitError::BadInitialValues { reason: String::from("neg") },
        FitError::DslCompileError { message: String::from("tok"), line: 1, column: 3 },
        FitError::DslEvalError { message: String::from("domain") },
        FitError::ExplicitVmBudgetExceeded { limit: 1_000 },
        FitError::Cancelled,
        FitError::OdeIntegrationFailed { reason: String::from("stiff") },
        FitError::ImplicitSolveFailed { reason: String::from("bracket") },
        FitError::HookResolutionError { message: String::from("missing") },
        FitError::Math(MathError::SingularMatrix { rank: 1, expected_rank: 2 }),
        FitError::Doc(DocError::SheetFrozen { sheet_id: SheetId::new("d1") }),
    ] {
        let code = match &err {
            FitError::EmptyInput | FitError::InsufficientData { .. } | FitError::InsufficientNumericColumns { .. } => ErrorCode::InsufficientData,
            FitError::UnknownEquation { .. } | FitError::HookResolutionError { .. } => ErrorCode::NotFound,
            FitError::InvalidParameter { .. }
            | FitError::InvalidConstant { .. }
            | FitError::IncompatibleTable { .. }
            | FitError::ImpossibleWeights { .. }
            | FitError::RequiresRawReplicates { .. }
            | FitError::UnsupportedSubcolumnMode { .. }
            | FitError::BadInitialValues { .. }
            | FitError::DslCompileError { .. } => ErrorCode::BadInput,
            FitError::DslEvalError { .. } | FitError::OdeIntegrationFailed { .. } | FitError::ImplicitSolveFailed { .. } => ErrorCode::SolverFailed,
            FitError::ExplicitVmBudgetExceeded { .. } => ErrorCode::ResourceLimit,
            FitError::Cancelled => ErrorCode::Cancelled,
            FitError::Math(e) => expected_math_code(e),
            FitError::Doc(e) => expected_doc_code(e),
        };
        check_mapped(err, code);
    }

    for (err, code) in [
        (ChartError::SheetNotFound { sheet_id: String::from("g1") }, ErrorCode::NotFound),
        (ChartError::InvalidSpec { message: String::from("neg") }, ErrorCode::BadInput),
        (ChartError::ResourceLimit { message: String::from("budget") }, ErrorCode::ResourceLimit),
        (ChartError::CompileFailed { message: String::from("fail") }, ErrorCode::InternalError),
    ] {
        check_mapped(err, code);
    }
    for (err, code) in [
        (SvgError::InvalidScene { message: String::from("bad") }, ErrorCode::BadInput),
        (SvgError::ValidationFailed { message: String::from("xml") }, ErrorCode::InternalError),
    ] {
        check_mapped(err, code);
    }
    for (err, code) in [
        (PdfError::EmptyDocument, ErrorCode::BadInput),
        (PdfError::InvalidScene { message: String::from("bad") }, ErrorCode::BadInput),
        (PdfError::ResourceLimit { message: String::from("cap") }, ErrorCode::ResourceLimit),
        (PdfError::CompressionFailed { message: String::from("zlib") }, ErrorCode::InternalError),
    ] {
        check_mapped(err, code);
    }
    for (err, code) in [
        (RenderError::InvalidTarget { message: String::from("0x0") }, ErrorCode::BadInput),
        (RenderError::BufferSizeMismatch { expected: 16, actual: 4 }, ErrorCode::BadInput),
        (RenderError::EncodingFailed { message: String::from("png") }, ErrorCode::InternalError),
    ] {
        check_mapped(err, code);
    }
    check_mapped(PlatformError::TimedOut { program: String::from("rscript"), kind: TimeoutKind::Idle, limit_ms: 250 }, ErrorCode::IoError);
}

#[test]
fn deterministic_replay_parity_between_live_wal_and_batch_v1() {
    let batch_manifest = json!({
        "schema": "curvebook.batch.v1",
        "commands": [
            { "cmd": "project.new", "params": { "title": "Replay Parity Study" } },
            { "cmd": "sheet.createData", "params": { "sheet_id": "d1", "title": "Dose", "kind": "column", "cols": 2, "rows": 3, "auto_info": true, "info_sheet_id": "i1" } },
            { "cmd": "info.setConstant", "params": { "sheet_id": "d1", "name": "Unit", "value": "uM" } },
            { "cmd": "table.setCells", "params": { "sheet_id": "d1", "edits": [{ "row": 0, "col": 0, "value": 10.0 }, { "row": 1, "col": 0, "value": 20.0 }, { "row": 2, "col": 0, "value": 30.0 }, { "row": 0, "col": 1, "value": 25.0 }, { "row": 1, "col": 1, "value": 35.0 }, { "row": 2, "col": 1, "value": 45.0 }] } },
            { "cmd": "table.setGroupTitles", "params": { "sheet_id": "d1", "titles": ["Control", "Treated"] } },
            { "cmd": "stats.run", "params": { "sheet_id": "r1", "source_sheet_id": "d1", "kind": "unpaired_t" } },
            { "cmd": "graph.create", "params": { "sheet_id": "g1", "data_sheet_id": "d1", "kind": "column" } },
            { "cmd": "graph.setAdditionalTicks", "params": { "sheet_id": "g1", "axis": "y", "ticks": [{ "value": 25.0, "label": "Cutoff25", "draw_gridline": true }] } },
            { "cmd": "layout.create", "params": { "sheet_id": "l1", "title": "Figure 1" } }
        ]
    });
    let commands = batch_manifest["commands"].as_array().expect("batch commands array");

    // 1. Live execution recording every mutating step to CrashRecoveryJournal WAL.
    let (mut live, mut journal, init_report) =
        Session::open_with_recovery(MemoryJournalBackend::new(), "live-client", 5_000, 1_000).expect("open WAL");
    assert!(init_report.recovered_commands.is_empty());
    for entry in commands {
        let cmd_id = entry["cmd"].as_str().expect("cmd id");
        live.execute_and_record(&mut journal, cmd_id, entry["params"].clone()).unwrap_or_else(|e| panic!("live `{cmd_id}` failed: {e:?}"));
    }

    // 2. WAL replay onto a clean session from abandoned journal state.
    let web_json = journal.abandon().to_web_storage_json().expect("serialize WAL storage");
    let restored = MemoryJournalBackend::from_web_storage_json(&web_json).expect("restore WAL storage");
    let (wal_replayed, j2, rec_report) = Session::open_with_recovery(restored, "replay-client", 5_000, 7_000).expect("WAL replay");
    assert_eq!(rec_report.recovered_commands.len(), commands.len());
    drop(j2);

    // 3. Sequential execution of the curvebook.batch.v1 manifest via Caller::Cli.
    let mut batch_session = Session::new();
    let cancelled = AtomicBool::new(false);
    for entry in commands {
        let cmd_id = entry["cmd"].as_str().expect("cmd id");
        batch_session
            .execute_with_caller(cmd_id, entry["params"].clone(), Caller::Cli, &cancelled)
            .unwrap_or_else(|e| panic!("batch `{cmd_id}` failed: {e:?}"));
    }

    let live_json = serde_json::to_value(live.document()).expect("serialize live doc");
    assert_eq!(serde_json::to_value(wal_replayed.document()).expect("WAL doc"), live_json, "WAL replay diverged from live session");
    assert_eq!(serde_json::to_value(batch_session.document()).expect("batch doc"), live_json, "batch replay diverged from live session");
}

fn assert_no_unresolved_schema_refs(val: &Value, cmd_id: &str) {
    match val {
        Value::Object(map) => {
            assert!(!map.contains_key("$ref"), "command `{cmd_id}` schema contains unresolved `$ref`");
            assert!(!map.contains_key("$defs"), "command `{cmd_id}` schema contains uninlined `$defs`");
            assert!(!map.contains_key("definitions"), "command `{cmd_id}` schema contains uninlined `definitions`");
            for child in map.values() {
                assert_no_unresolved_schema_refs(child, cmd_id);
            }
        }
        Value::Array(items) => {
            for item in items {
                assert_no_unresolved_schema_refs(item, cmd_id);
            }
        }
        _ => {}
    }
}

fn schema_allows_null(prop: &Value) -> bool {
    if let Some(arr) = prop.get("type").and_then(Value::as_array)
        && arr.iter().any(|t| t.as_str() == Some("null"))
    {
        return true;
    }
    if let Some(any_of) = prop.get("anyOf").and_then(Value::as_array)
        && any_of.iter().any(|b| b.get("type").and_then(Value::as_str) == Some("null"))
    {
        return true;
    }
    // Unconstrained schema (only description or empty object) accepts any JSON value including null.
    prop.as_object().is_some_and(|obj| !obj.contains_key("type") && !obj.contains_key("anyOf") && !obj.contains_key("oneOf"))
}

#[test]
fn registry_schemars_contracts_nullable_open_maps_and_deprecated_aliases() {
    let reg = cmd::registry();
    for spec in reg.specs() {
        let schema = (spec.input_schema)();
        assert_eq!(schema.get("type").and_then(Value::as_str), Some("object"), "`{}` must be an object schema", spec.id);
        assert!(schema.get("properties").and_then(Value::as_object).is_some(), "`{}` must declare `properties`", spec.id);
        assert_no_unresolved_schema_refs(&schema, spec.id);
    }

    // 1. Omitted vs explicit `null` fields must be optional (not required) and accept JSON `null`.
    for (cmd_id, prop_name) in [
        ("graph.setAxes", "y2_axis"),
        ("graph.setCompactLetterDisplay", "alpha_override"),
        ("graph.formatSelectedPoints", "color"),
        ("graph.insertImage", "border"),
        ("graph.updateImage", "border"),
        ("analysis.run", "title"),
        ("analysis.updateParams", "title"),
    ] {
        let schema = (reg.get(cmd_id).expect("registered command").input_schema)();
        let required = schema.get("required").and_then(Value::as_array);
        assert!(
            !required.is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some(prop_name))),
            "`{cmd_id}.{prop_name}` must be optional so omitted != null"
        );
        let prop = schema.pointer(&format!("/properties/{prop_name}")).unwrap_or_else(|| panic!("missing `{cmd_id}.{prop_name}`"));
        assert!(schema_allows_null(prop), "`{cmd_id}.{prop_name}` must allow explicit JSON null: {prop}");
    }

    // 2. Open parameter maps must preserve `additionalProperties: true`.
    for cmd_id in [
        "transform.run",
        "stats.run",
        "fit.run",
        "analysis.add",
        "analysis.run",
        "analysis.updateParams",
        "stats.pvalueStack",
        "graph.setSpec",
        "graph.setAxes",
        "graph.setSeries",
        "graph.addAnnotation",
    ] {
        let schema = (reg.get(cmd_id).expect("registered command").input_schema)();
        assert_eq!(
            schema.get("additionalProperties"),
            Some(&Value::Bool(true)),
            "`{cmd_id}` must preserve open parameter map (`additionalProperties: true`)"
        );
    }

    // 3. Closed parameter structs must enforce `additionalProperties: false`.
    for cmd_id in ["analyze.run", "graph.create", "graph.formatSelectedPoints", "analysis.retargetData", "fit.saveUserEquation"] {
        let schema = (reg.get(cmd_id).expect("registered command").input_schema)();
        assert_eq!(schema.get("additionalProperties"), Some(&Value::Bool(false)), "`{cmd_id}` must keep `additionalProperties: false`");
    }

    // 4. No command schema may emit retired `x-aliases` or `x-deprecated-aliases`.
    for spec in reg.specs() {
        let schema = (spec.input_schema)();
        assert!(schema.get("x-aliases").is_none(), "`{}` must not emit `x-aliases`", spec.id);
        assert!(schema.get("x-deprecated-aliases").is_none(), "`{}` must not emit `x-deprecated-aliases`", spec.id);
    }
}

#[test]
fn supports_preview_only_commands_declare_schema_and_leave_document_byte_identical() {
    let reg = cmd::registry();
    let preview_specs: Vec<_> = reg.specs().filter(|s| s.effects.contains(Effects::SUPPORTS_PREVIEW_ONLY)).collect();
    let preview_ids: BTreeSet<&str> = preview_specs.iter().map(|s| s.id).collect();
    assert!(preview_ids.contains("table.convertArchetype"), "table.convertArchetype must carry SUPPORTS_PREVIEW_ONLY");
    assert!(preview_ids.contains("table.setSubcolumnMode"), "table.setSubcolumnMode must carry SUPPORTS_PREVIEW_ONLY");

    for spec in &preview_specs {
        let schema = (spec.input_schema)();
        let prop = schema
            .pointer("/properties/preview_only")
            .unwrap_or_else(|| panic!("command `{}` marked SUPPORTS_PREVIEW_ONLY must declare `preview_only` in input_schema", spec.id));
        let is_bool = prop.get("type").and_then(Value::as_str) == Some("boolean")
            || prop.get("type").and_then(Value::as_array).is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("boolean")))
            || prop
                .get("anyOf")
                .and_then(Value::as_array)
                .is_some_and(|arr| arr.iter().any(|b| b.get("type").and_then(Value::as_str) == Some("boolean")));
        assert!(is_bool, "command `{}` `preview_only` schema property must accept boolean: {prop}", spec.id);
    }

    let mut session = Session::new();
    run_cmds(
        &mut session,
        &[
            ("sheet.createData", json!({ "sheet_id": "xy-prev", "title": "XY Preview", "kind": "xy", "cols": 2, "rows": 3, "replicates": 2 })),
            (
                "table.setCells",
                json!({ "sheet_id": "xy-prev", "edits": [{ "row": 0, "col": 0, "subcol": 0, "value": 10.0 }, { "row": 0, "col": 0, "subcol": 1, "value": 12.0 }] }),
            ),
            ("sheet.freeze", json!({ "sheet_id": "xy-prev" })),
        ],
    );
    // Start a fresh clean session from the frozen document so we can verify zero undo & clean state.
    let mut clean = Session::from_document(session.document().clone());
    let before_bytes = serde_json::to_vec(clean.document()).expect("serialize document before preview");
    assert!(!clean.is_dirty());
    assert_eq!(clean.undo_depth(), 0);

    for spec in &preview_specs {
        let params = match spec.id {
            "table.convertArchetype" => json!({ "sheet_id": "xy-prev", "target_kind": "Column", "preview_only": true }),
            "table.setSubcolumnMode" => json!({ "sheet_id": "xy-prev", "subcolumn_mode": "single", "preview_only": true }),
            other => panic!("add preview_only byte-identity test payload for newly marked command `{other}`"),
        };
        let outcome =
            clean.execute(spec.id, params).unwrap_or_else(|e| panic!("preview_only invocation of `{}` on frozen sheet must succeed: {e:?}", spec.id));
        assert!(!outcome.mutated, "`{}` preview_only must report mutated == false", spec.id);
        let after_bytes = serde_json::to_vec(clean.document()).expect("serialize document after preview");
        assert_eq!(before_bytes, after_bytes, "`{}` preview_only must leave ProjectDocument byte-identical", spec.id);
        assert!(!clean.is_dirty(), "`{}` preview_only must leave session clean", spec.id);
        assert_eq!(clean.undo_depth(), 0, "`{}` preview_only must push zero undo entries", spec.id);
    }
}

mod closed_command_schemas {

    use crate::prelude::*;

    fn pointer_of(err: &curvebook_engine::EngineError) -> Option<&str> {
        err.details.as_ref()?.get("pointer")?.as_str()
    }

    #[test]
    fn rv16_closed_command_schemas_and_deserializer_reject_unknown_fields_with_rfc6901_pointers() -> Result<(), Box<dyn std::error::Error>> {
        let mut doc = ProjectDocument::new("RV-16 Check")?;
        doc.add_info_sheet(InfoSheet::new_preseeded("info-1", "Info")?)?;
        let mut session = Session::from_document(doc);
        session.execute("sheet.createData", json!({ "sheet_id": "xy-1", "title": "Dose", "kind": "xy", "cols": 2, "rows": 4 }))?;
        session.execute("graph.create", json!({ "sheet_id": "g-1", "data_sheet_id": "xy-1", "kind": "xy" }))?;

        // Closed schemas in project, info, graph, sheet, and table reject misspelled/unknown fields with exact RFC-6901 pointers.
        let cases: [(&str, Value, &str); 8] = [
            ("project.new", json!({ "title": "Valid", "titel": "Typo" }), "/titel"),
            ("project.inspect", json!({ "sheet_id": "xy-1", "verbose": true }), "/verbose"),
            ("info.setNote", json!({ "sheet_id": "info-1", "text": "ok", "apend": true }), "/apend"),
            ("graph.setKind", json!({ "sheet_id": "g-1", "kind": "xy", "unknown_flag": 1 }), "/unknown_flag"),
            ("sheet.createData", json!({ "sheet_id": "xy-2", "kind": "xy", "rowz": 10 }), "/rowz"),
            ("table.setTitles", json!({ "sheet_id": "xy-1", "x_title": "Time", "bogus_titles": ["Y"] }), "/bogus_titles"),
            (
                "table.randomizeGroups",
                json!({
                    "n_subjectz": 6,
                    "seed": 42,
                    "groups": [{ "label": "Control", "weight": 1 }, { "label": "Treated", "weight": 1 }]
                }),
                "/n_subjectz",
            ),
            (
                "graph.setAdditionalTicks",
                json!({
                    "sheet_id": "g-1",
                    "axis": "x",
                    "ticks": [{ "value": 10.0, "extra_nested": true }]
                }),
                "/ticks/0/extra_nested",
            ),
        ];

        for (command_id, bad_params, expected_ptr) in cases {
            let before = session.clone();
            let err = session.execute(command_id, bad_params).expect_err(&format!("`{command_id}` must reject unknown field at `{expected_ptr}`"));
            assert_eq!(err.code, ErrorCode::BadInput, "`{command_id}` wrong error code: {err}");
            assert_eq!(pointer_of(&err), Some(expected_ptr), "`{command_id}` wrong RFC-6901 pointer: {err:?}");
            assert_eq!(session, before, "`{command_id}` must leave session unchanged on BadInput");
        }

        // Canonical closed commands (`table.setTitles`, `analyze.run`) and intentional open patch commands (`graph.setAxes`) continue to succeed;
        // `analyze.run` rejects unexpected parameters with BadInput.
        let analyze_err = session.execute("analyze.run", json!({ "sheet_id": "xy-1" })).expect_err("`analyze.run` must reject unknown params");
        assert_eq!(analyze_err.code, ErrorCode::BadInput);
        assert_eq!(pointer_of(&analyze_err), Some("/sheet_id"));
        session.execute("table.setTitles", json!({ "sheet_id": "xy-1", "x_title": "Dose", "titles": ["Resp A", "Resp B"] }))?;
        session.execute("graph.setAxes", json!({ "sheet_id": "g-1", "axis": "x", "min": 0.0, "max": 100.0 }))?;
        session.execute("analyze.run", json!({}))?;

        Ok(())
    }
}

mod retired_alias_rejection {

    use crate::prelude::*;

    fn make_da02_col(id: &str, cols: usize, rows: usize) -> DataSheet {
        let data: Vec<(String, Vec<f64>)> =
            (0..cols).map(|c| (format!("G{c}"), (0..rows).map(|r| 10.0 + (c as f64) * 3.0 + (r as f64) * 0.5).collect())).collect();
        let refs: Vec<(&str, &[f64])> = data.iter().map(|(n, v)| (n.as_str(), v.as_slice())).collect();
        col_sheet(id, "Columns", &refs)
    }

    fn make_dose_xy(id: &str) -> DataSheet {
        xy_sheet(id, "Dose", "X", &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0, -3.0, -2.0], &[("Y", &[10.0, 12.0, 22.0, 52.0, 84.0, 96.0, 99.0, 100.0])])
    }

    fn make_da02_mv(id: &str) -> DataSheet {
        let t: Vec<Cell> = (0..8).map(|r| Cell::number((r + 1) as f64 * 2.0)).collect();
        let st: Vec<Cell> = (0..8).map(|r| Cell::number(if r % 2 == 0 { 1.0 } else { 0.0 })).collect();
        let x1: Vec<Cell> = (0..8).map(|r| Cell::number(5.0 + (r as f64) * 1.3 + if r % 3 == 0 { 0.4 } else { -0.2 })).collect();
        let grp: Vec<Cell> = (0..8).map(|r| Cell::text(if r < 4 { "A" } else { "B" })).collect();
        mv_sheet(
            id,
            "MV",
            &[],
            &[
                ("Time", Some(VariableRole::Continuous), &t),
                ("Status", Some(VariableRole::Continuous), &st),
                ("X1", Some(VariableRole::Continuous), &x1),
                ("Group", Some(VariableRole::Categorical), &grp),
            ],
        )
    }

    #[test]
    fn da02_01_retired_aliases_rejected_and_overrides_applied() {
        let mut session = session_with(
            "DA-02-01",
            vec![
                make_da02_col("col3", 3, 6),
                col_sheet("pvals", "PValues", &[("P", &[0.001, 0.015, 0.04, 0.2, 0.6])]),
                make_dose_xy("xy1"),
                make_da02_mv("mv1"),
            ],
        );

        // 1. Pruned retired aliases across analysis families must fail with BadInput instead of silently defaulting.
        assert_bad_inputs(
            &mut session,
            &[
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "one_way_anova", "threshold": 0.01 })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "one_way_anova", "post_hoc": "tukey" })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "one_way_anova", "multiplicity_method": "tukey" })),
                ("stats.run", json!({ "source_sheet_id": "pvals", "kind": "pvalue_stack", "alpha": 0.01 })),
                ("stats.run", json!({ "source_sheet_id": "pvals", "kind": "pvalue_stack", "q": 0.01 })),
                ("stats.run", json!({ "source_sheet_id": "pvals", "kind": "pvalue_stack", "fdr_q": 0.01 })),
                ("stats.run", json!({ "source_sheet_id": "pvals", "kind": "pvalue_stack", "pvalue_stack_threshold": 0.01 })),
                ("stats.run", json!({ "source_sheet_id": "pvals", "kind": "pvalue_stack", "pvalue_stack_method": "bonferroni" })),
                ("stats.run", json!({ "source_sheet_id": "pvals", "kind": "pvalue_stack", "multiplicity_method": "bonferroni" })),
                ("stats.run", json!({ "source_sheet_id": "pvals", "kind": "pvalue_stack", "multiplicity": "bonferroni" })),
                ("stats.run", json!({ "source_sheet_id": "pvals", "kind": "pvalue_stack", "pvalue_stack_column": 0 })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "one_sample_t", "hypothetical_mean": 5.0 })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "unpaired_t", "group_column": 3 })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "unpaired_t", "response_column": 2 })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "kaplan_meier", "log_rank": false })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "kaplan_meier", "gehan": true })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "kaplan_meier", "time_column": 0 })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "kaplan_meier", "status_column": 1 })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "kaplan_meier", "group_column": 3 })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "cox_ph", "cox_covariate_columns": [2] })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "glm", "glm_family": "linear" })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "power", "n": 20 })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "power", "n2": 20 })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "power", "standardized_effect": 0.5 })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "power", "df": 2 })),
                ("stats.run", json!({ "source_sheet_id": "col3", "kind": "power", "anova_groups": 3 })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "correlation_matrix", "correlation_all_pairs": true })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "correlation_matrix", "correlation_heatmap": true })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "clustering", "distance_metric": "euclidean" })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "clustering", "linkage_method": "ward" })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "multiple_imputation", "m": 5 })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "multiple_imputation", "num_imputations": 5 })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "multiple_imputation", "iterations": 5 })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "multiple_imputation", "target_column": 0 })),
                ("stats.run", json!({ "source_sheet_id": "mv1", "kind": "multiple_imputation", "predictors": [2] })),
                ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "4pl", "fit_method": "rout" })),
                ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "4pl", "model_comparison": "aicc" })),
                ("fit.run", json!({ "source_sheet_id": "xy1", "kind": "4pl", "normality_tests": true })),
                (
                    "fit.run",
                    json!({ "source_sheet_id": "xy1", "kind": "4pl", "comparison": "aicc", "alternative_equation_id": "log_agonist_vs_response_3pl", "alternative_model": "3pl" }),
                ),
                ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "math", "preset": "log10" })),
                ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "math", "operation": "log10" })),
                ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "math", "propagate_error": "delta" })),
                ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "normalize", "zero": "smallest" })),
                ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "normalize", "hundred": "largest" })),
                ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "prune_rows", "step": 2 })),
                ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "prune_rows", "average_dropped": true })),
                ("transform.run", json!({ "source_sheet_id": "mv1", "kind": "select_and_transform", "derived": [] })),
                ("transform.run", json!({ "source_sheet_id": "mv1", "kind": "select_and_transform", "column_formulas": [] })),
                ("transform.run", json!({ "source_sheet_id": "mv1", "kind": "select_and_transform", "formulas": [] })),
                ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "simulate", "n_points": 20 })),
                ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "simulate", "params": { "Top": 100.0 } })),
                ("transform.run", json!({ "source_sheet_id": "xy1", "kind": "random_sample", "n_samples": 4 })),
            ],
        );

        // 2. Nonlinear ROUT Q: both `fdr_q_percent` and `q_percent` apply; conflicts fail.
        ok_cmd(
            &mut session,
            "fit.run",
            json!({ "sheet_id": "nl-rout", "source_sheet_id": "xy1", "kind": "4pl", "method": "rout", "fdr_q_percent": 5.0 }),
        );
        assert!(
            matches!(rs(&session, "nl-rout").analysis.kind, AnalysisKind::NonlinearRegression(ref nl) if matches!(nl.method, FitMethod::RoutOutlierElimination { fdr_q_percent } if (fdr_q_percent - 5.0).abs() < 1e-12))
        );
        ok_cmd(&mut session, "analysis.updateParams", json!({ "sheet_id": "nl-rout", "fdr_q_percent": 3.5 }));
        assert!(
            matches!(rs(&session, "nl-rout").analysis.kind, AnalysisKind::NonlinearRegression(ref nl) if matches!(nl.method, FitMethod::RoutOutlierElimination { fdr_q_percent } if (fdr_q_percent - 3.5).abs() < 1e-12))
        );
        assert_bad_input(&mut session, "analysis.updateParams", json!({ "sheet_id": "nl-rout", "q_percent": 2.0, "fdr_q_percent": 4.0 }));

        // 3. `analysis.updateParams` updates `hypothetical` and `geisser_greenhouse`, rejects retired metadata inside `params`.
        run_cmds(
            &mut session,
            &[
                ("stats.run", json!({ "sheet_id": "os-t", "source_sheet_id": "col3", "kind": "one_sample_t", "hypothetical": 1.0 })),
                ("analysis.updateParams", json!({ "sheet_id": "os-t", "hypothetical": 12.5 })),
                ("stats.run", json!({ "sheet_id": "rm-anova", "source_sheet_id": "col3", "kind": "rm_one_way_anova", "geisser_greenhouse": true })),
                ("analysis.updateParams", json!({ "sheet_id": "rm-anova", "geisser_greenhouse": false })),
                ("stats.run", json!({ "sheet_id": "corr-1", "source_sheet_id": "mv1", "kind": "correlation_matrix" })),
            ],
        );
        assert!(
            matches!(rs(&session, "os-t").analysis.kind, AnalysisKind::TwoGroupComparison(ref tg) if matches!(tg.method, TwoGroupMethod::OneSampleT { hypothetical } if (hypothetical - 12.5).abs() < 1e-12))
        );
        assert!(
            matches!(rs(&session, "rm-anova").analysis.kind, AnalysisKind::OneWayAnova(ref spec) if spec.method == OneWayMethod::RepeatedMeasures && spec.sphericity_correction == curvebook_doc::RmSphericityCorrection::None)
        );

        assert_bad_inputs(
            &mut session,
            &[
                ("analysis.updateParams", json!({ "sheet_id": "os-t", "params": { "confidence_level": 90.0 } })),
                ("analysis.updateParams", json!({ "sheet_id": "os-t", "params": { "custom_title": "X" } })),
                ("analysis.updateParams", json!({ "sheet_id": "os-t", "params": { "selected_columns": [0] } })),
                ("analysis.updateParams", json!({ "sheet_id": "os-t", "params": { "columns": [0] } })),
                ("analysis.updateParams", json!({ "sheet_id": "corr-1", "correlation_all_pairs": true, "correlation_heatmap": false })),
                ("analysis.updateParams", json!({ "sheet_id": "corr-1", "correlation_heatmap": "yes" })),
                ("analysis.updateParams", json!({ "sheet_id": "corr-1", "params": { "correlation_heatmap": true } })),
            ],
        );

        // 4. Error/remediation text references canonical `source_sheet_id`, never retired `source_sheet`.
        let missing_res = err_cmd(&mut session, "analysis.run", json!({ "sheet_id": "does-not-exist" }));
        assert!(missing_res.message().contains("source_sheet_id") && !missing_res.message().contains("`source_sheet`"));
    }
}

mod sheet_schemas_closed {
    use crate::prelude::*;
    use std::error::Error;

    use curvebook_engine::cmd;

    use crate::common::{assert_bad_pointer, ds, try_cmd as ok_cmd};

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn fa_sec11_08_all_sheet_schemas_publish_additional_properties_false_and_reject_unknown_keys() -> TestResult {
        let sheet_specs: Vec<_> = cmd::registry().specs().filter(|s| s.id.starts_with("sheet.")).collect();
        assert_eq!(sheet_specs.len(), 17);
        for spec in &sheet_specs {
            assert_eq!((spec.input_schema)().get("additionalProperties"), Some(&json!(false)), "`{}`", spec.id);
        }

        let mut session = Session::new();
        for (c, p) in [
            ("sheet.createData", json!({ "sheet_id": "s1", "title": "Base", "kind": "xy", "rows": 2, "cols": 1 })),
            ("table.setCell", json!({ "sheet_id": "s1", "row": 0, "col": 0, "value": 1.0 })),
            ("table.setCell", json!({ "sheet_id": "s1", "row": 1, "col": 0, "value": 2.0 })),
            ("sheet.createData", json!({ "sheet_id": "s2", "title": "Second", "kind": "xy", "rows": 2, "cols": 1 })),
            ("stats.run", json!({ "source_sheet_id": "s1", "sheet_id": "r1", "kind": "descriptive_stats" })),
        ] {
            ok_cmd(&mut session, c, p)?;
        }

        let payloads = [
            ("sheet.createData", json!({ "sheet_id": "s-new", "bogus": 1 })),
            ("sheet.rename", json!({ "sheet_id": "s1", "title": "Renamed", "bogus": 1 })),
            ("sheet.delete", json!({ "sheet_id": "s2", "bogus": 1 })),
            ("sheet.duplicate", json!({ "sheet_id": "s1", "bogus": 1 })),
            ("sheet.duplicateFamily", json!({ "sheet_id": "s1", "bogus": 1 })),
            ("sheet.clonePipeline", json!({ "sheet_id": "s1", "bogus": 1 })),
            ("sheet.applyPipeline", json!({ "donor_sheet_id": "s1", "sheet_id": "s2", "bogus": 1 })),
            ("sheet.freeze", json!({ "sheet_id": "s1", "bogus": 1 })),
            ("sheet.unfreeze", json!({ "sheet_id": "s1", "bogus": 1 })),
            ("sheet.setColorTag", json!({ "sheet_id": "s1", "color": "#FF4D4F", "bogus": 1 })),
            ("sheet.reorder", json!({ "sheet_id": "s1", "index": 0, "bogus": 1 })),
            ("sheet.select", json!({ "sheet_id": "s1", "bogus": 1 })),
            ("sheet.extractResultTab", json!({ "result_sheet_id": "r1", "bogus": 1 })),
            ("sheet.clearOrigin", json!({ "sheet_id": "s1", "bogus": 1 })),
            ("sheet.addFloatingNote", json!({ "sheet_id": "s1", "bogus": 1 })),
            ("sheet.updateFloatingNote", json!({ "sheet_id": "s1", "note_id": "note-1", "minimized": true, "bogus": 1 })),
            ("sheet.deleteFloatingNote", json!({ "sheet_id": "s1", "note_id": "note-1", "bogus": 1 })),
        ];
        assert_eq!(payloads.len(), sheet_specs.len());
        for (cmd_id, params) in payloads {
            assert_bad_pointer(&mut session, cmd_id, params, "/bogus");
        }

        assert_bad_pointer(&mut session, "sheet.rename", json!({ "id": "s1", "new_title": "Aliased" }), "/sheet_id");
        let renamed = ok_cmd(&mut session, "sheet.rename", json!({ "sheet_id": "s1", "title": "Canonical" }))?;
        assert!(renamed.warnings.is_empty() && ds(&session, "s1").title == "Canonical");
        Ok(())
    }
}

mod table_schemas_closed {
    use crate::prelude::*;
    use curvebook_engine::cmd::table;
    use std::collections::BTreeSet;
    use std::error::Error;

    use crate::common::{assert_bad_inputs, col_sheet, mv_sheet, session_with, try_err_cmd as err_cmd};

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn fa_sec12_07_all_30_table_schemas_closed_and_flatten_commands_reject_unknown_keys() -> TestResult {
        let specs = table::specs();
        assert_eq!(specs.len(), 47);
        let ids: BTreeSet<&str> = specs
            .iter()
            .map(|s| {
                assert_eq!((s.input_schema)().get("additionalProperties"), Some(&Value::Bool(false)), "`{}`", s.id);
                s.id
            })
            .collect();
        assert_eq!(ids.len(), 47);

        let mut session = session_with(
            "SEC12-07",
            vec![
                seed_xy_sheet("xy1", "XY", 2, SubcolumnMode::Single, 3)?,
                mv_sheet(
                    "mv1",
                    "MV",
                    &[],
                    &[("Group", None, &[Cell::text("A"), Cell::text("B")]), ("Score", None, &[Cell::number(1.0), Cell::number(2.0)])],
                ),
                col_sheet("col1", "Col", &[("A", &[]), ("B", &[])]),
                DataSheet::new("nest1", "Nested", TableArchetype::Nested(NestedTable::new(1, 2, 2)?))?,
            ],
        );
        let probes = [
            ("table.setCell", json!({ "sheet_id": "col1", "row": 0, "col": 0, "value": 1.0, "bogus": 1 })),
            ("table.setCells", json!({ "sheet_id": "col1", "edits": [{ "row": 0, "col": 0, "value": 1.0 }], "bogus": 1 })),
            ("table.setXCells", json!({ "sheet_id": "xy1", "row": 0, "value": 1.0, "bogus": 1 })),
            ("table.setRowTitles", json!({ "sheet_id": "col1", "row": 0, "title": "R0", "bogus": 1 })),
            ("table.setGroupTitles", json!({ "sheet_id": "col1", "col": 0, "title": "G0", "bogus": 1 })),
            ("table.insertRows", json!({ "sheet_id": "col1", "count": 1, "bogus": 1 })),
            ("table.deleteRows", json!({ "sheet_id": "col1", "start_row": 0, "bogus": 1 })),
            ("table.insertColumn", json!({ "sheet_id": "col1", "title": "New", "bogus": 1 })),
            ("table.deleteColumns", json!({ "sheet_id": "col1", "col": 0, "bogus": 1 })),
            ("table.duplicateColumn", json!({ "sheet_id": "col1", "col": 0, "title": "Copy", "bogus": 1 })),
            (
                "table.fillSeries",
                json!({ "sheet_id": "col1", "target": { "kind": "row_titles" }, "start_row": 0, "count": 2, "start_value": 1.0, "step": 1.0, "bogus": 1 }),
            ),
            ("table.setTitles", json!({ "sheet_id": "col1", "col": 0, "title": "G0", "bogus": 1 })),
            ("table.setSubcolumnTitles", json!({ "sheet_id": "nest1", "subcol": 0, "title": "S0", "bogus": 1 })),
            ("table.setDisplayDecimals", json!({ "sheet_id": "col1", "decimals": 2, "bogus": 1 })),
            ("table.excludeCells", json!({ "sheet_id": "col1", "row": 0, "col": 0, "bogus": 1 })),
            ("table.excludeCellsWithReason", json!({ "sheet_id": "col1", "row": 0, "col": 0, "reason_tag": "Outlier", "bogus": 1 })),
            ("table.exclusionAuditReport", json!({ "sheet_id": "col1", "bogus": 1 })),
            ("table.clearCells", json!({ "sheet_id": "col1", "all": true, "bogus": 1 })),
            ("table.paste", json!({ "sheet_id": "col1", "text": "1\n2\n", "bogus": 1 })),
            ("table.pasteTranspose", json!({ "sheet_id": "col1", "text": "1\n2\n", "bogus": 1 })),
            ("table.sortRows", json!({ "sheet_id": "col1", "bogus": 1 })),
            ("table.reverseRows", json!({ "sheet_id": "col1", "bogus": 1 })),
            ("table.pasteLink", json!({ "target_sheet_id": "col1", "source_sheet_id": "xy1", "bogus": 1 })),
            ("table.relinkSource", json!({ "sheet_id": "col1", "region_id": "r1", "bogus": 1 })),
            ("table.importCsv", json!({ "csv": "1,2\n3,4\n", "bogus": 1 })),
            ("table.exportCsv", json!({ "sheet_id": "col1", "bogus": 1 })),
            ("table.importPrism", json!({ "bytes_base64": "QQ==", "bogus": 1 })),
            ("table.importPzfx", json!({ "xml": "<xml/>", "bogus": 1 })),
            ("table.importXlsx", json!({ "bytes_base64": "QQ==", "bogus": 1 })),
            ("table.setVariableRole", json!({ "sheet_id": "mv1", "col": 1, "role": "continuous", "bogus": 1 })),
            ("table.recodeLevels", json!({ "sheet_id": "mv1", "col": 0, "mappings": { "A": "Alpha" }, "bogus": 1 })),
            ("table.setCategoricalOrder", json!({ "sheet_id": "mv1", "col": 0, "order": "alphabetical", "bogus": 1 })),
            ("table.setCalculatedVariable", json!({ "sheet_id": "mv1", "title": "Calc", "formula": "2", "bogus": 1 })),
            ("table.unlinkCalculatedVariable", json!({ "sheet_id": "mv1", "col": 1, "bogus": 1 })),
            ("table.simulateXy", json!({ "row_count": 5, "bogus": 1 })),
            ("table.convertArchetype", json!({ "sheet_id": "xy1", "target_kind": "Column", "bogus": 1 })),
            ("table.setSubcolumnMode", json!({ "sheet_id": "xy1", "subcolumn_mode": "raw_replicates", "replicates": 2, "bogus": 1 })),
            ("table.setRowTitlesExpanded", json!({ "sheet_id": "xy1", "expanded": true, "bogus": 1 })),
            ("table.setStudyDesign", json!({ "sheet_id": "xy1", "study_design": null, "bogus": 1 })),
            ("table.setColumnDesignHint", json!({ "sheet_id": "col1", "design_hint": "PairedRepeatedMeasures", "bogus": 1 })),
            ("table.setXyMode", json!({ "sheet_id": "xy1", "x_mode": "numbers", "bogus": 1 })),
            ("table.setGroupedStructure", json!({ "sheet_id": "xy1", "row_numeric_spacing": [1.0], "bogus": 1 })),
            ("table.importPlateMap", json!({ "geometry": 96, "values": vec![1.0; 96], "bogus": 1 })),
            ("table.importTidyLong", json!({ "headers": ["G", "V"], "rows": [["A", 1.0]], "group_col": "G", "value_col": "V", "bogus": 1 })),
            ("table.randomizeGroups", json!({ "groups": ["A", "B"], "subject_count": 4, "bogus": 1 })),
            ("table.randomSampleRows", json!({ "source_sheet_id": "col1", "sample_size": 2, "bogus": 1 })),
            (
                "table.simulateDistributions",
                json!({ "n_rows": 3, "columns": [{ "name": "C", "distribution": "gaussian", "mean": 0.0, "sd": 1.0 }], "bogus": 1 }),
            ),
        ];
        let mut probed = BTreeSet::new();
        for (cmd_id, payload) in probes {
            probed.insert(cmd_id);
            let err = err_cmd(&mut session, cmd_id, payload)?;
            assert!(err.code == ErrorCode::BadInput && err.to_string().contains("unknown field"), "`{cmd_id}`: {err}");
        }
        assert_eq!(probed, ids);

        assert_bad_inputs(
            &mut session,
            &[
                ("table.setCells", json!({ "sheet_id": "col1", "edits": [{ "row": 0, "col": 0, "value": 1.0, "bogus": 1 }] })),
                ("table.setCells", json!({ "sheet_id": "col1", "rows": [[{ "value": "1.5", "bogus": 1 }]] })),
                ("table.setXCells", json!({ "sheet_id": "xy1", "edits": [{ "row": 0, "value": 1.0, "bogus": 1 }] })),
                ("table.setCell", json!({ "sheet_id": "col1", "coord": { "coord": { "row": 0, "col": 0, "bogus": 1 } }, "value": 1.0 })),
                ("table.paste", json!({ "sheet_id": "col1", "text": "1\n", "filter": { "row_start": 0, "bogus": 1 } })),
                (
                    "table.pasteLink",
                    json!({ "target_sheet_id": "col1", "source_sheet_id": "xy1", "baseline": { "col": 0, "op": "difference", "bogus": 1 } }),
                ),
                (
                    "table.importTidyLong",
                    json!({ "headers": ["G", "V"], "rows": [["A", 1.0]], "mapping": { "group_col": "G", "value_col": "V", "bogus": 1 } }),
                ),
                (
                    "table.simulateDistributions",
                    json!({ "n_rows": 3, "columns": [{ "name": "C", "distribution": "gaussian", "mean": 0.0, "sd": 1.0, "bogus": 1 }] }),
                ),
            ],
        );
        Ok(())
    }
}

mod sheet_id_validation {
    use crate::common::{ok_payload as ok_cmd, try_err_cmd as err_cmd};
    use crate::prelude::*;
    use std::error::Error;

    type TestResult = Result<(), Box<dyn Error>>;

    #[test]
    fn rv89_sheet_id_rejects_hook_delimiters_whitespace_control_and_overlong() -> TestResult {
        let mut session = Session::new();
        let long_id = "s".repeat(257);
        for bad_id in ["fit:1", "bad}}id", "bad{{id", "has space", "ctrl\nchar", long_id.as_str()] {
            let err = err_cmd(&mut session, "sheet.createData", json!({ "sheet_id": bad_id, "kind": "column" }))?;
            assert_eq!(err.code, ErrorCode::BadInput, "expected BadInput for sheet_id `{bad_id}`");
        }
        ok_cmd(&mut session, "sheet.createData", json!({ "sheet_id": "valid_sheet-1.ok", "kind": "column" }))?;
        assert!(session.document().data_sheet(&SheetId::new("valid_sheet-1.ok")).is_some());
        Ok(())
    }

    #[test]
    fn registry_effects_declare_checkpoints_assets_and_wal_checkpoint_flags() {
        use curvebook_engine::cmd::{Effects, registry};

        let reg = registry();
        assert!(reg.get("project.renameCheckpoint").is_none(), "stale command ID must not exist");

        for id in [
            "file.new",
            "project.new",
            "project.open",
            "project.instantiateTemplate",
            "project.createCheckpoint",
            "project.deleteCheckpoint",
            "project.restoreCheckpoint",
            "table.importPrism",
            "table.importPzfx",
            "table.importXlsx",
        ] {
            let spec = reg.get(id).unwrap_or_else(|| panic!("missing command `{id}`"));
            assert!(spec.effects.contains(Effects::MODIFIES_CHECKPOINTS), "`{id}` must declare MODIFIES_CHECKPOINTS");
        }
        for id in [
            "file.new",
            "project.new",
            "project.open",
            "project.merge",
            "project.instantiateTemplate",
            "project.restoreCheckpoint",
            "edit.pasteImage",
            "graph.insertImage",
            "layout.insertImage",
            "table.importPrism",
            "table.importPzfx",
            "table.importXlsx",
        ] {
            let spec = reg.get(id).unwrap_or_else(|| panic!("missing command `{id}`"));
            assert!(spec.effects.contains(Effects::MODIFIES_IMAGE_ASSETS), "`{id}` must declare MODIFIES_IMAGE_ASSETS");
        }
        for id in ["edit.undo", "edit.redo", "project.createCheckpoint", "table.excludeCellsWithReason"] {
            let spec = reg.get(id).unwrap_or_else(|| panic!("missing command `{id}`"));
            assert!(spec.effects.contains(Effects::REQUIRES_WAL_CHECKPOINT), "`{id}` must declare REQUIRES_WAL_CHECKPOINT");
            assert!(Session::command_requires_wal_checkpoint(id), "`{id}` must require WAL checkpoint");
        }
    }
}
