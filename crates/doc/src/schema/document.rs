//! Draft 2020-12 JSON Schema definitions for [`ProjectDocument`] and its L1 domain types.

use crate::TableKind;
use crate::analysis::{LevelNumbering, PowerAnalysisSpec};
use crate::error::{CURRENT_SCHEMA_VERSION, MAX_SHEET_ID_BYTES, MAX_SHEETS_PER_PROJECT, MAX_TITLE_BYTES};
use crate::ids::{SheetId, SheetOrigin};
use crate::image::MAX_PROJECT_IMAGE_ASSETS;
use crate::layout::MAX_LAYOUT_ITEMS;
use crate::project::{NamedCheckpoint, ProjectDocument, SheetFolderKind};
use crate::result::{ChecklistItem, ChecklistStatus, ComparisonCell, ErrorCategory, ErrorCode, RemediationKind, ResultProvenance, ResultStatus};

use super::{
    DRAFT_2020_12_SCHEMA_URI, JsonSchema, SchemaNode, SchemaType, SchemaTypeSpec, any_of_schema, array_schema, bool_schema, const_string_schema,
    enum_schema, integer_schema, nullable_schema, number_schema, object_schema, one_of_schema, ref_schema, string_schema,
};

/// Canonical `$id` URI for serialized [`ProjectDocument`] payloads.
pub const PROJECT_DOCUMENT_SCHEMA_ID: &str = "https://github.com/HauserGroup/curvebook/blob/main/docs/schemas/document.schema.json";

impl JsonSchema for SheetId {
    fn schema_name() -> &'static str {
        "SheetId"
    }

    fn json_schema() -> SchemaNode {
        string_schema()
            .with_min_length(1)
            .with_max_length(MAX_SHEET_ID_BYTES as u64)
            .with_pattern(r"^(?!.*(?:\{\{|\}\}))[^\s:\x00-\x1f\x7f]{1,256}$")
            .with_title("SheetId")
            .with_description("Non-empty hook-safe sheet identifier (1..=256 bytes, no whitespace, control characters, `:`, `{{`, or `}}`).")
    }
}

impl JsonSchema for ErrorCategory {
    fn schema_name() -> &'static str {
        "ErrorCategory"
    }

    fn json_schema() -> SchemaNode {
        let variants: Vec<&str> = Self::ALL.iter().map(|c| c.as_str()).collect();
        enum_schema(&variants).with_title("ErrorCategory")
    }
}

impl JsonSchema for ErrorCode {
    fn schema_name() -> &'static str {
        "ErrorCode"
    }

    fn json_schema() -> SchemaNode {
        let variants: Vec<&str> = Self::ALL.iter().map(|c| c.as_str()).collect();
        enum_schema(&variants).with_title("ErrorCode")
    }
}

fn enum_schema_from_names<T>(variants: &[T], name_fn: impl Fn(&T) -> &'static str) -> SchemaNode {
    let names: Vec<&'static str> = variants.iter().map(name_fn).collect();
    enum_schema(&names)
}

impl JsonSchema for RemediationKind {
    fn schema_name() -> &'static str {
        "RemediationKind"
    }

    fn json_schema() -> SchemaNode {
        enum_schema_from_names(&Self::ALL, |v| v.serde_name()).with_title("RemediationKind")
    }
}

impl JsonSchema for ChecklistStatus {
    fn schema_name() -> &'static str {
        "ChecklistStatus"
    }

    fn json_schema() -> SchemaNode {
        enum_schema(&["Pass", "Warn", "Violated", "Info"]).with_title("ChecklistStatus")
    }
}

impl JsonSchema for TableKind {
    fn schema_name() -> &'static str {
        "TableKind"
    }

    fn json_schema() -> SchemaNode {
        enum_schema_from_names(&Self::ALL, |v| v.serde_name()).with_title("TableKind")
    }
}

impl JsonSchema for SheetFolderKind {
    fn schema_name() -> &'static str {
        "SheetFolderKind"
    }

    fn json_schema() -> SchemaNode {
        enum_schema(&["Data", "Info", "Results", "Graphs", "Layouts"]).with_title("SheetFolderKind")
    }
}

impl JsonSchema for ResultStatus {
    fn schema_name() -> &'static str {
        "ResultStatus"
    }

    fn json_schema() -> SchemaNode {
        let code_schema = any_of_schema(vec![
            ref_schema(ErrorCode::schema_name()),
            string_schema().with_description(
                "Legacy or historical error code accepted by ErrorCode::from_code_str (normalizes unknown strings to internal_error).",
            ),
        ]);
        let failed_payload = object_schema(vec![("code", code_schema), ("message", string_schema())], &["code", "message"], false);
        let failed_variant = object_schema(vec![("Failed", failed_payload)], &["Failed"], false);
        one_of_schema(vec![
            const_string_schema("Dirty"),
            const_string_schema("UpToDate"),
            const_string_schema("Imported"),
            const_string_schema("ImportedStale"),
            const_string_schema("FrozenStale"),
            failed_variant,
        ])
        .with_title("ResultStatus")
    }
}

impl JsonSchema for ResultProvenance {
    fn schema_name() -> &'static str {
        "ResultProvenance"
    }

    fn json_schema() -> SchemaNode {
        let imported_payload = object_schema(
            vec![
                ("source_format", title_string_schema().with_min_length(1)),
                ("original_kind_label", title_string_schema()),
                ("reason", title_string_schema()),
            ],
            &["source_format", "original_kind_label", "reason"],
            false,
        );
        let imported_variant = object_schema(vec![("Imported", imported_payload)], &["Imported"], false);
        one_of_schema(vec![const_string_schema("Computed"), imported_variant]).with_title("ResultProvenance")
    }
}

impl JsonSchema for SheetOrigin {
    fn schema_name() -> &'static str {
        "SheetOrigin"
    }

    fn json_schema() -> SchemaNode {
        object_schema(
            vec![
                ("source_label", title_string_schema().with_min_length(1).with_pattern(r"^[^/\\\x00]+$")),
                ("source_format", title_string_schema().with_min_length(1)),
                ("merged_at", title_string_schema()),
            ],
            &["source_label", "source_format"],
            false,
        )
        .with_title("SheetOrigin")
    }
}

impl JsonSchema for ChecklistItem {
    fn schema_name() -> &'static str {
        "ChecklistItem"
    }

    fn json_schema() -> SchemaNode {
        object_schema(
            vec![
                ("assumption", string_schema()),
                ("status", ref_schema(ChecklistStatus::schema_name())),
                ("diagnostic_metric", nullable_schema(string_schema())),
                ("explanation", string_schema()),
                ("remediation", nullable_schema(ref_schema(RemediationKind::schema_name()))),
            ],
            &["assumption", "status", "diagnostic_metric", "explanation"],
            false,
        )
        .with_title("ChecklistItem")
    }
}

impl JsonSchema for NamedCheckpoint {
    fn schema_name() -> &'static str {
        "NamedCheckpoint"
    }

    fn json_schema() -> SchemaNode {
        object_schema(
            vec![
                ("id", string_schema().with_min_length(1).with_max_length(MAX_SHEET_ID_BYTES as u64).with_pattern(r"\S")),
                ("name", title_string_schema()),
                ("note", title_string_schema()),
                (
                    "created_utc",
                    string_schema()
                        .with_min_length(1)
                        .with_pattern(r"\S")
                        .with_description("Creation timestamp string (RFC 3339 UTC or `unix:<seconds>`)."),
                ),
                ("snapshot_json", string_schema().with_min_length(1)),
            ],
            &["id", "name", "note", "created_utc", "snapshot_json"],
            false,
        )
        .with_title("NamedCheckpoint")
    }
}

pub(crate) fn title_string_schema() -> SchemaNode {
    string_schema()
        .with_max_length(MAX_TITLE_BYTES as u64)
        .with_description(
            "Title text capped at 4,096 UTF-8 bytes by runtime validate_title (JSON Schema maxLength bounds code points; multi-byte characters also count toward the 4,096 UTF-8 byte ceiling).",
        )
}

fn rgba8_schema() -> SchemaNode {
    let channel = integer_schema().with_minimum_i64(0).with_maximum_i64(255);
    object_schema(vec![("r", channel.clone()), ("g", channel.clone()), ("b", channel.clone()), ("a", channel)], &["r", "g", "b", "a"], false)
        .with_title("Rgba8")
}

fn size_pt_schema() -> SchemaNode {
    object_schema(
        vec![("width", number_schema().with_minimum_f64(0.0)), ("height", number_schema().with_minimum_f64(0.0))],
        &["width", "height"],
        false,
    )
    .with_title("SizePt")
}

fn rect_pt_schema() -> SchemaNode {
    object_schema(
        vec![
            ("x", number_schema()),
            ("y", number_schema()),
            ("width", number_schema().with_minimum_f64(0.0)),
            ("height", number_schema().with_minimum_f64(0.0)),
        ],
        &["x", "y", "width", "height"],
        false,
    )
    .with_title("RectPt")
}

fn floating_note_schema() -> SchemaNode {
    object_schema(
        vec![
            ("id", string_schema().with_min_length(1).with_max_length(MAX_SHEET_ID_BYTES as u64).with_pattern(r"\S")),
            ("fill_color", ref_schema("Rgba8")),
            ("bounds_pt", ref_schema("RectPt")),
            ("minimized", bool_schema()),
            ("body_markdown", string_schema().with_max_length(crate::ids::MAX_FLOATING_NOTE_BODY_BYTES as u64)),
        ],
        &["id", "fill_color", "bounds_pt", "minimized", "body_markdown"],
        false,
    )
    .with_title("FloatingNote")
}

fn floating_notes_array_schema() -> SchemaNode {
    SchemaNode { max_items: Some(crate::ids::MAX_FLOATING_NOTES_PER_SHEET as u64), ..array_schema(ref_schema("FloatingNote")) }
}

fn cell_coord_schema() -> SchemaNode {
    let idx = integer_schema().with_minimum_i64(0);
    object_schema(vec![("row", idx.clone()), ("col", idx.clone()), ("subcol", idx)], &["row", "col", "subcol"], false).with_title("CellCoord")
}

fn cell_exclusion_note_schema() -> SchemaNode {
    object_schema(
        vec![("coord", ref_schema("CellCoord")), ("reason_tag", string_schema()), ("note", string_schema()), ("timestamp_utc", string_schema())],
        &["coord", "reason_tag", "note", "timestamp_utc"],
        false,
    )
    .with_title("CellExclusionNote")
}

fn plate_cell_origin_schema() -> SchemaNode {
    object_schema(vec![("coord", ref_schema("CellCoord")), ("well", title_string_schema().with_min_length(1))], &["coord", "well"], false)
        .with_title("PlateCellOrigin")
}

fn linked_data_region_schema() -> SchemaNode {
    let range = object_schema(vec![("start", ref_schema("CellCoord")), ("end", ref_schema("CellCoord"))], &["start", "end"], false);
    let link_spec = SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::Object)), ..SchemaNode::default() };
    object_schema(
        vec![
            ("id", string_schema().with_min_length(1)),
            ("spec", link_spec),
            ("target_range", range),
            ("provenance_summary", string_schema()),
            ("owned_cells", nullable_schema(array_schema(ref_schema("CellCoord")))),
            ("source_digest", nullable_schema(title_string_schema())),
            ("record_source_constants", bool_schema()),
        ],
        &["id", "spec", "target_range", "provenance_summary"],
        false,
    )
    .with_title("LinkedDataRegion")
}

fn table_archetype_schema() -> SchemaNode {
    let table_body = SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::Object)), ..SchemaNode::default() };
    let variants = TableKind::ALL
        .iter()
        .map(|k| {
            let tag = k.serde_name();
            object_schema(vec![(tag, table_body.clone())], &[tag], false)
        })
        .collect();
    one_of_schema(variants).with_title("TableArchetype")
}

fn info_constant_schema() -> SchemaNode {
    let value_schema = one_of_schema(vec![
        const_string_schema("Empty"),
        object_schema(vec![("Number", number_schema())], &["Number"], false),
        object_schema(vec![("Text", string_schema())], &["Text"], false),
        object_schema(vec![("Date", string_schema())], &["Date"], false),
    ]);
    object_schema(
        vec![("name", title_string_schema().with_min_length(1)), ("value", value_schema), ("units", nullable_schema(title_string_schema()))],
        &["name", "value", "units"],
        false,
    )
    .with_title("InfoConstant")
}

fn analysis_spec_schema() -> SchemaNode {
    let kind_obj = SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::Object)), ..SchemaNode::default() };
    let power_variant = object_schema(vec![("PowerAnalysis", ref_schema(PowerAnalysisSpec::schema_name()))], &["PowerAnalysis"], false);
    let other_kind = object_schema(
        crate::analysis::ALL_ANALYSIS_DESCRIPTORS
            .iter()
            .filter(|desc| desc.id != crate::analysis::AnalysisKindId::PowerAnalysis)
            .map(|desc| (desc.serde_variant, kind_obj.clone()))
            .collect(),
        &[],
        false,
    );
    let kind_schema = any_of_schema(vec![power_variant, other_kind]);
    let custom_pf = object_schema(
        vec![
            ("decimals", integer_schema().with_minimum_i64(1).with_maximum_i64(15)),
            ("scientific_below", nullable_schema(number_schema().with_minimum_f64(0.0))),
        ],
        &["decimals", "scientific_below"],
        false,
    );
    let p_value_format = one_of_schema(vec![
        const_string_schema("FourDecimal"),
        const_string_schema("Apa"),
        const_string_schema("Nejm"),
        object_schema(vec![("Custom", custom_pf)], &["Custom"], false),
    ]);
    object_schema(
        vec![
            ("id", ref_schema(SheetId::schema_name())),
            ("source_sheet_id", nullable_schema(ref_schema(SheetId::schema_name()))),
            ("selected_data_sets", array_schema(integer_schema().with_minimum_i64(0))),
            ("auto_title", string_schema()),
            ("custom_title", nullable_schema(title_string_schema())),
            ("confidence_level", number_schema().with_minimum_f64(0.01).with_maximum_f64(99.99)),
            ("p_value_format", p_value_format),
            ("show_significance_stars", bool_schema()),
            ("experimental_unit", nullable_schema(title_string_schema())),
            ("target_estimand", nullable_schema(title_string_schema())),
            ("study_intent", nullable_schema(enum_schema(&["PreSpecified", "Exploratory"]))),
            ("level_numbering", array_schema(LevelNumbering::schema())),
            ("kind", kind_schema),
        ],
        &["id", "source_sheet_id", "selected_data_sets", "auto_title", "custom_title", "confidence_level", "p_value_format", "kind"],
        false,
    )
    .with_title("AnalysisSpec")
}

fn result_tab_schema() -> SchemaNode {
    let cell = SchemaNode { schema_type: Some(SchemaTypeSpec::Multiple(vec![SchemaType::String, SchemaType::Object])), ..SchemaNode::default() };
    let tab_kind = enum_schema(&[
        "MainSummary",
        "AnovaTable",
        "MultipleComparisons",
        "ParametersAndConfidenceIntervals",
        "ModelComparison",
        "Residuals",
        "DescriptiveSummary",
        "InterpolatedUnknowns",
        "CurveCoordinates",
        "NumberAtRisk",
        "Diagnostics",
        "CovarianceMatrix",
        "NormalQq",
        "BaselineSurvival",
        "LogMinusLog",
    ]);
    object_schema(
        vec![
            ("id", string_schema().with_min_length(1)),
            ("title", title_string_schema()),
            ("kind", tab_kind),
            ("column_headers", array_schema(string_schema())),
            ("row_labels", array_schema(string_schema())),
            ("rows", array_schema(array_schema(cell))),
            ("footnotes", array_schema(string_schema())),
        ],
        &["id", "title", "kind", "column_headers", "row_labels", "rows", "footnotes"],
        false,
    )
    .with_title("ResultTab")
}

fn result_scalar_entry_schema() -> SchemaNode {
    object_schema(
        vec![
            ("key", string_schema().with_min_length(1)),
            ("data_set_index", nullable_schema(integer_schema().with_minimum_i64(0))),
            ("value", number_schema()),
            ("units", nullable_schema(string_schema())),
        ],
        &["key", "data_set_index", "value", "units"],
        false,
    )
    .with_title("ResultScalarEntry")
}

fn pairwise_comparison_record_schema() -> SchemaNode {
    object_schema(
        vec![
            ("group_a", integer_schema().with_minimum_i64(0)),
            ("group_b", integer_schema().with_minimum_i64(0)),
            ("label_a", string_schema()),
            ("label_b", string_schema()),
            ("estimate_diff", nullable_schema(number_schema())),
            ("raw_p_or_q", number_schema().with_minimum_f64(0.0).with_maximum_f64(1.0)),
            ("is_fdr_q", bool_schema()),
            ("significant", bool_schema()),
            ("ci_lower", nullable_schema(number_schema())),
            ("ci_upper", nullable_schema(number_schema())),
            ("ci_coverage", nullable_schema(enum_schema(&["Simultaneous", "Marginal", "Omitted"]))),
            ("standard_error", nullable_schema(number_schema().with_minimum_f64(0.0))),
        ],
        &["group_a", "group_b", "label_a", "label_b", "estimate_diff", "raw_p_or_q", "is_fdr_q", "significant"],
        false,
    )
    .with_title("PairwiseComparisonRecord")
}

fn fitted_curve_overlay_schema() -> SchemaNode {
    let pt = object_schema(
        vec![
            ("x", number_schema()),
            ("y", number_schema()),
            ("ci_lower", nullable_schema(number_schema())),
            ("ci_upper", nullable_schema(number_schema())),
            ("pred_lower", nullable_schema(number_schema())),
            ("pred_upper", nullable_schema(number_schema())),
        ],
        &["x", "y", "ci_lower", "ci_upper", "pred_lower", "pred_upper"],
        false,
    );
    object_schema(
        vec![
            ("data_set_index", integer_schema().with_minimum_i64(0)),
            ("equation_id", string_schema()),
            ("converged", bool_schema()),
            ("ambiguous", bool_schema()),
            ("points", array_schema(pt)),
        ],
        &["data_set_index", "equation_id", "converged", "ambiguous", "points"],
        false,
    )
    .with_title("FittedCurveOverlay")
}

fn axis_spec_schema() -> SchemaNode {
    object_schema(
        vec![
            ("title", title_string_schema()),
            ("segments", SchemaNode { min_items: Some(1), max_items: Some(3), ..array_schema(crate::graph::axis_segment_schema()) }),
            ("stroke_width_pt", number_schema().with_minimum_f64(0.0)),
        ],
        &["title", "segments", "stroke_width_pt"],
        true,
    )
    .with_title("AxisSpec")
}

fn graph_spec_schema() -> SchemaNode {
    object_schema(
        vec![
            ("primary_source_sheet_id", ref_schema(SheetId::schema_name())),
            ("canvas_size_pt", ref_schema("SizePt")),
            ("paper_fill", nullable_schema(ref_schema("Rgba8"))),
            ("title", title_string_schema()),
            ("x_axis", ref_schema("AxisSpec")),
            ("y_axis", ref_schema("AxisSpec")),
            ("y2_axis", nullable_schema(ref_schema("AxisSpec"))),
            ("estimation", SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::Object)), ..SchemaNode::default() }),
            ("volcano", SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::Object)), ..SchemaNode::default() }),
            ("figure_style", ref_schema("FigureStyle")),
            ("comparison_selection_rule", nullable_schema(string_schema())),
            ("residual_x_axis", nullable_schema(enum_schema(&["FittedValue", "Predictor"]))),
            ("residual_y_kind", nullable_schema(enum_schema(&["Raw", "Weighted"]))),
            ("forest_family_tab_id", nullable_schema(string_schema())),
            ("rasterize_dense_scatter_threshold", nullable_schema(integer_schema().with_minimum_i64(0))),
            ("caption", nullable_schema(ref_schema("FigureCaptionSpec"))),
        ],
        &[
            "kind",
            "primary_source_sheet_id",
            "palette",
            "canvas_size_pt",
            "paper_fill",
            "title",
            "frame_preset",
            "x_axis",
            "y_axis",
            "series",
            "legend",
        ],
        true,
    )
    .with_title("GraphSpec")
}

fn layout_spec_schema() -> SchemaNode {
    let item = SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::Object)), ..SchemaNode::default() };
    let grid = SchemaNode { min_items: Some(2), max_items: Some(2), ..array_schema(integer_schema().with_minimum_i64(1).with_maximum_i64(255)) };
    object_schema(
        vec![
            ("width", number_schema().with_minimum_f64(f64::MIN_POSITIVE)),
            ("height", number_schema().with_minimum_f64(f64::MIN_POSITIVE)),
            ("unit", enum_schema(&["Millimeters", "Centimeters", "Inches", "Points"])),
            ("orientation", enum_schema(&["Portrait", "Landscape"])),
            ("grid_template", nullable_schema(grid)),
            ("row_gutter_pt", number_schema().with_minimum_f64(0.0)),
            ("col_gutter_pt", number_schema().with_minimum_f64(0.0)),
            ("align_plot_origins", bool_schema()),
            ("panel_badges", enum_schema(&["UpperCaseLetters", "LowerCaseLetters", "None"])),
            ("background_fill", nullable_schema(ref_schema("Rgba8"))),
            ("items", SchemaNode { max_items: Some(MAX_LAYOUT_ITEMS as u64), ..array_schema(item) }),
            ("style_profile", enum_schema(&["UnifiedV1", "LegacyV1"])),
            ("share_linked_grid_labels", bool_schema()),
            ("row_labels", SchemaNode { max_items: Some(MAX_LAYOUT_ITEMS as u64), ..array_schema(title_string_schema()) }),
            ("col_labels", SchemaNode { max_items: Some(MAX_LAYOUT_ITEMS as u64), ..array_schema(title_string_schema()) }),
            ("keep_own_axis_label_panel_ids", SchemaNode { max_items: Some(MAX_LAYOUT_ITEMS as u64), ..array_schema(title_string_schema()) }),
            ("protrusion_grid", crate::layout_grid::protrusion_grid_schema()),
            ("shared_legend", crate::layout_grid::shared_legend_schema()),
        ],
        &["width", "height", "unit", "orientation", "grid_template", "align_plot_origins", "panel_badges", "background_fill", "items"],
        false,
    )
    .with_title("LayoutSpec")
}

fn data_sheet_schema() -> SchemaNode {
    object_schema(
        vec![
            ("id", ref_schema(SheetId::schema_name())),
            ("title", title_string_schema()),
            ("archetype", ref_schema("TableArchetype")),
            ("frozen", bool_schema()),
            ("info_sheet_id", nullable_schema(ref_schema(SheetId::schema_name()))),
            ("linked_regions", array_schema(ref_schema("LinkedDataRegion"))),
            ("floating_notes", floating_notes_array_schema()),
            ("color_tag", nullable_schema(ref_schema("Rgba8"))),
            ("exclusion_notes", array_schema(ref_schema("CellExclusionNote"))),
            ("plate_well_origins", array_schema(ref_schema("PlateCellOrigin"))),
            ("origin", nullable_schema(ref_schema(SheetOrigin::schema_name()))),
            ("format_metadata", nullable_schema(ref_schema("TableFormatMetadata"))),
            ("study_design", nullable_schema(ref_schema("StudyDeclaration"))),
        ],
        &["id", "title", "archetype", "frozen", "info_sheet_id", "linked_regions", "floating_notes", "color_tag"],
        false,
    )
    .with_title("DataSheet")
}

fn info_sheet_schema() -> SchemaNode {
    object_schema(
        vec![
            ("id", ref_schema(SheetId::schema_name())),
            ("title", title_string_schema()),
            ("linked_data_sheets", array_schema(ref_schema(SheetId::schema_name()))),
            ("constants", array_schema(ref_schema("InfoConstant"))),
            ("notes_markdown", string_schema()),
            ("floating_notes", floating_notes_array_schema()),
            ("color_tag", nullable_schema(ref_schema("Rgba8"))),
            ("origin", nullable_schema(ref_schema(SheetOrigin::schema_name()))),
            ("alert_text", nullable_schema(string_schema().with_max_length(crate::ids::MAX_FLOATING_NOTE_BODY_BYTES as u64))),
        ],
        &["id", "title", "linked_data_sheets", "constants", "notes_markdown", "floating_notes", "color_tag"],
        false,
    )
    .with_title("InfoSheet")
}

fn source_cell_id_schema() -> SchemaNode {
    object_schema(
        vec![
            ("sheet_id", ref_schema(SheetId::schema_name())),
            ("row", integer_schema().with_minimum_i64(0)),
            ("col", integer_schema().with_minimum_i64(0)),
            ("subcol", integer_schema().with_minimum_i64(0)),
        ],
        &["sheet_id", "row", "col", "subcol"],
        false,
    )
    .with_title("SourceCellId")
}

fn result_cell_detail_schema() -> SchemaNode {
    object_schema(
        vec![
            ("tab_id", string_schema().with_min_length(1)),
            ("row", integer_schema().with_minimum_i64(0)),
            ("col", integer_schema().with_minimum_i64(0)),
            ("raw_value", nullable_schema(number_schema())),
            ("detail", string_schema()),
        ],
        &["tab_id", "row", "col", "detail"],
        false,
    )
    .with_title("ResultCellDetail")
}

fn observation_accounting_kind_schema() -> SchemaNode {
    enum_schema(&["paired", "listwise_anova", "mixed_effects_anova", "regression", "survival", "unpaired"]).with_title("ObservationAccountingKind")
}

fn observation_accounting_schema() -> SchemaNode {
    let non_neg = || integer_schema().with_minimum_i64(0);
    object_schema(
        vec![
            ("kind", ref_schema("ObservationAccountingKind")),
            ("analyzed", non_neg()),
            ("events", nullable_schema(non_neg())),
            ("censored", nullable_schema(non_neg())),
            ("omitted_excluded", non_neg()),
            ("omitted_non_numeric", non_neg()),
            ("omitted_invalid", non_neg()),
            ("omitted_missing", non_neg()),
            ("omitted_out_of_range", non_neg()),
            ("ignored_non_numeric_cells", non_neg()),
            ("excluded_cells", non_neg()),
        ],
        &["kind", "analyzed"],
        false,
    )
    .with_title("ObservationAccounting")
}

fn runtime_p_value_method_schema() -> SchemaNode {
    let unit = |kind: &str| object_schema(vec![("kind", const_string_schema(kind))], &["kind"], false);
    let non_neg = || integer_schema().with_minimum_i64(0);
    SchemaNode {
        title: Some("RuntimePValueMethod".into()),
        one_of: vec![
            unit("exact_conditional_permutation"),
            unit("exact_signed_rank"),
            unit("exact_smirnov"),
            unit("exact_hypergeometric"),
            object_schema(vec![("kind", const_string_schema("exact_permutation")), ("evaluations", non_neg())], &["kind", "evaluations"], false),
            object_schema(
                vec![("kind", const_string_schema("monte_carlo_permutation")), ("evaluations", non_neg()), ("seed", nullable_schema(non_neg()))],
                &["kind", "evaluations"],
                false,
            ),
            unit("asymptotic_normal"),
            unit("asymptotic_chi_square"),
            unit("asymptotic_kolmogorov"),
            unit("asymptotic_student_t"),
            unit("satterthwaite_t"),
            unit("de_long_z"),
            unit("hanley_mc_neil_z"),
            unit("newcombe_score"),
            unit("exact_mann_whitney_rank"),
            unit("asymptotic_mann_whitney_rank"),
            unit("mixed_exact_and_asymptotic"),
        ],
        ..SchemaNode::default()
    }
}

fn producer_revision_schema() -> SchemaNode {
    object_schema(
        vec![
            ("app_version", string_schema().with_min_length(1)),
            ("schema_version", integer_schema().with_minimum_i64(0)),
            ("revision_id", nullable_schema(string_schema().with_min_length(1))),
        ],
        &["app_version", "schema_version"],
        false,
    )
}

fn legacy_advisory_origin_schema() -> SchemaNode {
    one_of_schema(vec![
        object_schema(vec![("kind", const_string_schema("confirmed")), ("revision", ref_schema("ProducerRevision"))], &["kind", "revision"], false),
        object_schema(vec![("kind", const_string_schema("unknown_origin"))], &["kind"], false),
    ])
    .with_title("LegacyAdvisoryOrigin")
}

fn result_sheet_schema() -> SchemaNode {
    object_schema(
        vec![
            ("id", ref_schema(SheetId::schema_name())),
            ("analysis", ref_schema("AnalysisSpec")),
            ("status", ref_schema(ResultStatus::schema_name())),
            ("frozen", bool_schema()),
            ("provenance", ref_schema(ResultProvenance::schema_name())),
            ("analyzable_data", nullable_schema(ref_schema("DataSheet"))),
            ("tabs", array_schema(ref_schema("ResultTab"))),
            ("scalars", array_schema(ref_schema("ResultScalarEntry"))),
            ("pairwise_comparisons", array_schema(ref_schema("PairwiseComparisonRecord"))),
            ("comparison_cells", array_schema(ComparisonCell::schema())),
            ("fitted_curves", array_schema(ref_schema("FittedCurveOverlay"))),
            ("eliminated_outliers", array_schema(ref_schema("SourceCellId"))),
            (
                "fit_precision_classes",
                array_schema(object_schema(
                    vec![
                        ("data_set_index", integer_schema().with_minimum_i64(0)),
                        ("precision_class", enum_schema_from_names(&crate::FitPrecisionClass::ALL, |c| c.serde_name())),
                        ("secondary_classes", array_schema(enum_schema_from_names(&crate::FitPrecisionClass::ALL, |c| c.serde_name()))),
                    ],
                    &["data_set_index", "precision_class"],
                    false,
                )),
            ),
            (
                "fitted_curve_support",
                array_schema(object_schema(
                    vec![
                        ("data_set_index", integer_schema().with_minimum_i64(0)),
                        (
                            "observed_x_range",
                            nullable_schema(SchemaNode {
                                schema_type: Some(SchemaTypeSpec::Single(SchemaType::Array)),
                                items: Some(Box::new(number_schema())),
                                min_items: Some(2),
                                max_items: Some(2),
                                ..SchemaNode::default()
                            }),
                        ),
                        ("band_kind", nullable_schema(enum_schema_from_names(&crate::FitBandKind::ALL, |k| k.serde_name()))),
                        (
                            "extrapolated_midpoints",
                            array_schema(object_schema(
                                vec![("name", string_schema()), ("x", number_schema()), ("y", nullable_schema(number_schema()))],
                                &["name", "x"],
                                false,
                            )),
                        ),
                    ],
                    &["data_set_index"],
                    false,
                )),
            ),
            ("checklist", array_schema(ref_schema(ChecklistItem::schema_name()))),
            ("cell_details", array_schema(ref_schema("ResultCellDetail"))),
            ("observation_accounting", nullable_schema(ref_schema("ObservationAccounting"))),
            ("p_value_method", nullable_schema(ref_schema("RuntimePValueMethod"))),
            ("producer_revision", nullable_schema(ref_schema("ProducerRevision"))),
            ("legacy_advisory_origin", nullable_schema(ref_schema("LegacyAdvisoryOrigin"))),
            (
                "bootstrap_distributions",
                array_schema(SchemaNode { schema_type: Some(SchemaTypeSpec::Single(SchemaType::Object)), ..SchemaNode::default() }),
            ),
            ("floating_notes", floating_notes_array_schema()),
            ("color_tag", nullable_schema(ref_schema("Rgba8"))),
            ("origin", nullable_schema(ref_schema(SheetOrigin::schema_name()))),
        ],
        &[
            "id",
            "analysis",
            "status",
            "analyzable_data",
            "tabs",
            "scalars",
            "pairwise_comparisons",
            "fitted_curves",
            "checklist",
            "floating_notes",
            "color_tag",
        ],
        false,
    )
    .with_title("ResultSheet")
}

fn graph_sheet_schema() -> SchemaNode {
    object_schema(
        vec![
            ("id", ref_schema(SheetId::schema_name())),
            ("title", title_string_schema()),
            ("initialized", bool_schema()),
            ("spec", ref_schema("GraphSpec")),
            ("floating_notes", floating_notes_array_schema()),
            ("color_tag", nullable_schema(ref_schema("Rgba8"))),
            ("origin", nullable_schema(ref_schema(SheetOrigin::schema_name()))),
        ],
        &["id", "title", "initialized", "spec", "floating_notes", "color_tag"],
        false,
    )
    .with_title("GraphSheet")
}

fn layout_sheet_schema() -> SchemaNode {
    object_schema(
        vec![
            ("id", ref_schema(SheetId::schema_name())),
            ("title", title_string_schema()),
            ("spec", ref_schema("LayoutSpec")),
            ("floating_notes", floating_notes_array_schema()),
            ("color_tag", nullable_schema(ref_schema("Rgba8"))),
            ("origin", nullable_schema(ref_schema(SheetOrigin::schema_name()))),
        ],
        &["id", "title", "spec", "floating_notes", "color_tag"],
        false,
    )
    .with_title("LayoutSheet")
}

fn figure_style_schema() -> SchemaNode {
    let pos_obj = |keys: &[&str]| object_schema(keys.iter().map(|&k| (k, number_schema().with_minimum_f64(f64::MIN_POSITIVE))).collect(), &[], false);
    let marker_shape_schema = enum_schema(&[
        "Circle",
        "Square",
        "TriangleUp",
        "TriangleDown",
        "Diamond",
        "Cross",
        "Plus",
        "Star",
        "Hexagon",
        "HorizontalBar",
        "VerticalBar",
    ]);
    let marker_role_schema = object_schema(
        vec![
            ("diameter_pt", number_schema().with_minimum_f64(f64::MIN_POSITIVE)),
            ("outline_pt", number_schema().with_minimum_f64(f64::MIN_POSITIVE)),
            ("shape_cycle", SchemaNode { min_items: Some(1), max_items: Some(16), ..array_schema(marker_shape_schema) }),
        ],
        &[],
        false,
    );
    let stroke_keys = "axis_pt tick_length_pt error_bar_pt error_cap_width_pt data_line_pt fit_curve_pt reference_pt grid_pt arrow_pt leader_pt";
    let mut stroke_props: Vec<(&str, SchemaNode)> = stroke_keys.split(' ').map(|k| (k, number_schema().with_minimum_f64(0.001))).collect();
    stroke_props.insert(4, ("error_bar_dash", enum_schema(&["Solid", "Dashed", "Dotted", "DashDot"])));
    object_schema(
        vec![
            ("profile", enum_schema(&["UnifiedV1", "LegacyV1"])),
            ("type_roles", pos_obj(&["title_pt", "axis_title_pt", "tick_pt", "legend_pt", "annotation_pt", "dense_pt", "badge_pt"])),
            ("stroke_roles", object_schema(stroke_props, &[], false)),
            ("marker_role", marker_role_schema),
            ("spacing", pos_obj(&["xs_pt", "sm_pt", "md_pt", "lg_pt", "xl_pt"])),
        ],
        &[],
        false,
    )
    .with_title("FigureStyle")
}

fn project_image_asset_schema() -> SchemaNode {
    let pixel_size_schema = SchemaNode { min_items: Some(2), max_items: Some(2), ..array_schema(integer_schema().with_minimum_i64(1)) };
    object_schema(
        vec![
            ("asset_id", string_schema().with_min_length(4).with_pattern(r"^img-[0-9a-f]{16}$")),
            ("media_type", enum_schema(&["Png", "Jpeg", "Tiff"])),
            ("pixel_size", pixel_size_schema),
            ("bytes", string_schema()),
        ],
        &["asset_id", "media_type", "pixel_size"],
        false,
    )
    .with_title("ProjectImageAsset")
}

impl JsonSchema for ProjectDocument {
    fn schema_name() -> &'static str {
        "ProjectDocument"
    }

    fn json_schema() -> SchemaNode {
        project_document_schema()
    }
}

/// Construct the canonical JSON Schema (Draft 2020-12) for [`ProjectDocument`].
#[must_use]
pub fn project_document_schema() -> SchemaNode {
    let max_sheets = Some(MAX_SHEETS_PER_PROJECT as u64);
    object_schema(
        vec![
            ("schema_version", integer_schema().with_minimum_i64(1).with_maximum_i64(i64::from(CURRENT_SCHEMA_VERSION))),
            ("title", title_string_schema()),
            ("data_sheets", SchemaNode { max_items: max_sheets, ..array_schema(ref_schema("DataSheet")) }),
            ("info_sheets", SchemaNode { max_items: max_sheets, ..array_schema(ref_schema("InfoSheet")) }),
            ("result_sheets", SchemaNode { max_items: max_sheets, ..array_schema(ref_schema("ResultSheet")) }),
            ("graph_sheets", SchemaNode { max_items: max_sheets, ..array_schema(ref_schema("GraphSheet")) }),
            ("layout_sheets", SchemaNode { max_items: max_sheets, ..array_schema(ref_schema("LayoutSheet")) }),
            ("active_sheet_id", nullable_schema(ref_schema(SheetId::schema_name()))),
            ("family_anchor_sheet_id", nullable_schema(ref_schema(SheetId::schema_name()))),
            ("checkpoints", array_schema(ref_schema(NamedCheckpoint::schema_name()))),
            ("image_assets", SchemaNode { max_items: Some(MAX_PROJECT_IMAGE_ASSETS as u64), ..array_schema(ref_schema("ProjectImageAsset")) }),
            (
                "legacy_unverified_links",
                array_schema(object_schema(
                    vec![("sheet_id", ref_schema(SheetId::schema_name())), ("region_id", string_schema().with_min_length(1))],
                    &["sheet_id", "region_id"],
                    false,
                )),
            ),
            ("figure_style", nullable_schema(ref_schema("FigureStyle"))),
            ("axis_link_groups", SchemaNode { max_items: Some(crate::MAX_AXIS_LINK_GROUPS as u64), ..array_schema(ref_schema("AxisLinkGroup")) }),
        ],
        &[
            "schema_version",
            "title",
            "data_sheets",
            "info_sheets",
            "result_sheets",
            "graph_sheets",
            "layout_sheets",
            "active_sheet_id",
            "family_anchor_sheet_id",
        ],
        false,
    )
    .with_schema_uri(DRAFT_2020_12_SCHEMA_URI)
    .with_id(PROJECT_DOCUMENT_SCHEMA_ID)
    .with_title("ProjectDocument")
    .with_description("Canonical CurveBook L1 ProjectDocument JSON schema (Draft 2020-12).")
    .with_def(SheetId::schema_name(), SheetId::json_schema())
    .with_def(ErrorCategory::schema_name(), ErrorCategory::json_schema())
    .with_def(ErrorCode::schema_name(), ErrorCode::json_schema())
    .with_def(RemediationKind::schema_name(), RemediationKind::json_schema())
    .with_def(ChecklistStatus::schema_name(), ChecklistStatus::json_schema())
    .with_def(ChecklistItem::schema_name(), ChecklistItem::json_schema())
    .with_def(ResultStatus::schema_name(), ResultStatus::json_schema())
    .with_def(ResultProvenance::schema_name(), ResultProvenance::json_schema())
    .with_def(SheetOrigin::schema_name(), SheetOrigin::json_schema())
    .with_def(TableKind::schema_name(), TableKind::json_schema())
    .with_def(SheetFolderKind::schema_name(), SheetFolderKind::json_schema())
    .with_def(NamedCheckpoint::schema_name(), NamedCheckpoint::json_schema())
    .with_def(PowerAnalysisSpec::schema_name(), PowerAnalysisSpec::json_schema())
    .with_def("Rgba8", rgba8_schema())
    .with_def("SizePt", size_pt_schema())
    .with_def("RectPt", rect_pt_schema())
    .with_def("FloatingNote", floating_note_schema())
    .with_def("CellCoord", cell_coord_schema())
    .with_def("CellExclusionNote", cell_exclusion_note_schema())
    .with_def("PlateCellOrigin", plate_cell_origin_schema())
    .with_def("TableFormatMetadata", crate::table_format::table_format_metadata_schema())
    .with_def("StudyDeclaration", crate::study_design::study_declaration_schema())
    .with_def("FigureCaptionSpec", crate::graph::figure_caption_spec_schema())
    .with_def("LinkedDataRegion", linked_data_region_schema())
    .with_def("TableArchetype", table_archetype_schema())
    .with_def("InfoConstant", info_constant_schema())
    .with_def("AnalysisSpec", analysis_spec_schema())
    .with_def("ResultTab", result_tab_schema())
    .with_def("ResultScalarEntry", result_scalar_entry_schema())
    .with_def("PairwiseComparisonRecord", pairwise_comparison_record_schema())
    .with_def("FittedCurveOverlay", fitted_curve_overlay_schema())
    .with_def("AxisSpec", axis_spec_schema())
    .with_def("FigureStyle", figure_style_schema())
    .with_def(
        "AxisLinkGroup",
        object_schema(
            vec![
                ("id", title_string_schema().with_min_length(1)),
                ("name", title_string_schema()),
                ("axis_slot", enum_schema(&["X", "Y"])),
                ("members", SchemaNode { max_items: max_sheets, ..array_schema(ref_schema(SheetId::schema_name())) }),
                ("manual_limits", nullable_schema(SchemaNode { min_items: Some(2), max_items: Some(2), ..array_schema(number_schema()) })),
            ],
            &["id", "name", "axis_slot"],
            false,
        )
        .with_title("AxisLinkGroup"),
    )
    .with_def("GraphSpec", graph_spec_schema())
    .with_def("LayoutSpec", layout_spec_schema())
    .with_def("DataSheet", data_sheet_schema())
    .with_def("InfoSheet", info_sheet_schema())
    .with_def("SourceCellId", source_cell_id_schema())
    .with_def("ResultCellDetail", result_cell_detail_schema())
    .with_def("ObservationAccountingKind", observation_accounting_kind_schema())
    .with_def("ObservationAccounting", observation_accounting_schema())
    .with_def("RuntimePValueMethod", runtime_p_value_method_schema())
    .with_def("ProducerRevision", producer_revision_schema())
    .with_def("LegacyAdvisoryOrigin", legacy_advisory_origin_schema())
    .with_def("ResultSheet", result_sheet_schema())
    .with_def("GraphSheet", graph_sheet_schema())
    .with_def("LayoutSheet", layout_sheet_schema())
    .with_def("ProjectImageAsset", project_image_asset_schema())
}
