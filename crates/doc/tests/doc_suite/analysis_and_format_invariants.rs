//! Analysis spec, result sheet, validation, and document format invariants.

use curvebook_doc::{
    AdditionalTick, AnalysisKind, AnnotationShapeKind, AxisSegment, AxisSpec, AxisThreshold, BlandAltmanSpec, BreakOrnament, Cell, CellCoord,
    CellValue, CloneDataSheetOptions, ColorChannelMapping, ColumnDesignHint, ColumnTable, ColumnTitleHookError, ContingencyMethod, ContingencySpec,
    CorrelationPowerMethod, DataSheet, DocError, EquationDisplayMode, ErrorBarDirection, ErrorBarMetric, ErrorBarSpec, ErrorCode,
    ExplicitErrorBounds, FloatingNote, FramePreset, GraphAnnotation, GraphSheet, GraphSpec, GraphicalDataObject, GroupedTable, JournalWidthPreset,
    JsonSchema, KappaWeighting, LayoutItem, LayoutSheet, LayoutSpec, MultivariateGraphEncoding, MultivariatePlotMode, PairwiseBracketSpec,
    PointStyleOverride, PowerAnalysisSpec, PowerEffectSpec, PowerOneSidedDirection, PowerSolveTarget, PowerTailMode, PowerTestFamily,
    ProjectDocument, RectPt, SeriesSpec, SheetId, SizeChannelMapping, SizePt, SubcolumnMode, SummarizedPoint, SummaryMeasure, SummaryPointError,
    TableArchetype, TransformAnalysisSpec, TwoProportionsMethod, XyTable, parse_column_title_numeric_hook, project_document_schema,
};
use curvebook_palette::{ColorRamp, ColorStop, LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, PaletteId, Rgba8};
use serde_json::json;

#[test]
fn bland_altman_xy_compare_mode_serde_and_defaults() {
    let def = BlandAltmanSpec::default();
    assert_eq!(def.xy_compare_x_vs_y, None);
    assert_eq!(def.xy_y_column, None);
    assert_eq!(def.effective_xy_y_column(), 0);

    // Default omits `xy_compare_x_vs_y` and `xy_y_column` cleanly and legacy payloads deserialize as `None`.
    let json_def = serde_json::to_string(&def).unwrap();
    assert!(!json_def.contains("xy_compare_x_vs_y"), "default JSON unexpectedly serialized None field: {json_def}");
    assert!(!json_def.contains("xy_y_column"), "default JSON unexpectedly serialized None field: {json_def}");
    let legacy = r#"{"column_a":0,"column_b":1,"percent_difference":false}"#;
    assert_eq!(serde_json::from_str::<BlandAltmanSpec>(legacy).unwrap(), def);

    for mode in [None, Some(true), Some(false)] {
        for y_col in [None, Some(0), Some(2)] {
            let spec = BlandAltmanSpec { xy_compare_x_vs_y: mode, xy_y_column: y_col, ..BlandAltmanSpec::default() };
            assert_eq!(spec.effective_xy_y_column(), y_col.unwrap_or(0));
            let rt: BlandAltmanSpec = serde_json::from_str(&serde_json::to_string(&spec).unwrap()).unwrap();
            assert_eq!(rt, spec);
        }
    }
}

#[test]
fn column_title_numeric_hook_accepts_valid_forms_and_rejects_ambiguous_titles() {
    // 1. Standalone finite numbers.
    for (title, expected) in [
        ("0", 0.0),
        ("-0.0", 0.0),
        ("10", 10.0),
        ("+10", 10.0),
        ("-2.5", -2.5),
        (".5", 0.5),
        ("-.25", -0.25),
        ("1e-7", 1e-7),
        ("  25.0  ", 25.0),
        ("007", 7.0),
    ] {
        let parsed = parse_column_title_numeric_hook(title).unwrap_or_else(|e| panic!("expected `{title}` to parse, got {e}"));
        assert!((parsed - expected).abs() <= 1e-15 * expected.abs().max(1.0), "`{title}` -> {parsed} vs {expected}");
        assert!(!parsed.is_sign_negative() || expected < 0.0);
    }

    // 2. Finite numbers with trailing unit.
    for (title, expected) in [
        ("10 nM", 10.0),
        ("25.0 uM", 25.0),
        ("1e-6 M", 1e-6),
        ("-7.5 logM", -7.5),
        ("10 ng/mL", 10.0),
        ("5%", 5.0),
        ("5 %", 5.0),
        ("100 U/mL", 100.0),
        ("12.5 µM", 12.5),
    ] {
        let parsed = parse_column_title_numeric_hook(title).unwrap_or_else(|e| panic!("expected `{title}` to parse, got {e}"));
        assert!((parsed - expected).abs() <= 1e-15 * expected.abs().max(1.0), "`{title}` -> {parsed} vs {expected}");
    }

    // 3. Explicit assignment `[name] = value [unit]` or `name = value [unit]`.
    for (title, expected) in [
        ("[I] = 10 nM", 10.0),
        ("I = 10 nM", 10.0),
        ("[AntagConc] = 1e-7 M", 1e-7),
        ("[B]=3.5 uM", 3.5),
        ("Conc = -6.5", -6.5),
        ("[O2] = 5%", 5.0),
        ("[IL-6] = 10 ng/mL", 10.0),
    ] {
        let parsed = parse_column_title_numeric_hook(title).unwrap_or_else(|e| panic!("expected `{title}` to parse, got {e}"));
        assert!((parsed - expected).abs() <= 1e-15 * expected.abs().max(1.0), "`{title}` -> {parsed} vs {expected}");
    }

    // 4. Reject embedded hyphens/digits inside identifiers, ranges, multi-number strings, and non-finite inputs.
    for bad in [
        "",
        "   ",
        "Inhibitor-10 nM",
        "IL-6 10 ng/mL",
        "CO2 5%",
        "Hot1.5",
        "Group A",
        "10-20 nM",
        "10-fold",
        "10 20",
        "10 nM 20 uM",
        "10 - 5",
        "10,5 nM",
        "NaN",
        "NaN nM",
        "inf",
        "-inf M",
        "999e999 nM",
        "= 10 nM",
        "5 = 10",
        "-1 = 10",
        "[10] = 5",
        "[I = 10 nM",
        "[I] = ",
        "[I] = Inhibitor-10 nM",
        "[I] = 10 = 20",
        "5%%",
    ] {
        let err = parse_column_title_numeric_hook(bad).unwrap_err();
        assert!(!err.to_string().is_empty(), "empty error message for `{bad}`");
    }

    assert!(matches!(parse_column_title_numeric_hook("  "), Err(ColumnTitleHookError::EmptyTitle)));
    assert!(matches!(parse_column_title_numeric_hook("Inhibitor-10 nM"), Err(ColumnTitleHookError::MissingNumericValue { .. })));
    assert!(matches!(parse_column_title_numeric_hook("IL-6 10 ng/mL"), Err(ColumnTitleHookError::MissingNumericValue { .. })));
    assert!(matches!(parse_column_title_numeric_hook("CO2 5%"), Err(ColumnTitleHookError::MissingNumericValue { .. })));
    assert!(matches!(parse_column_title_numeric_hook("NaN"), Err(ColumnTitleHookError::NonFiniteValue { .. })));
    assert!(matches!(parse_column_title_numeric_hook("5 = 10"), Err(ColumnTitleHookError::InvalidAssignment { .. })));
    assert!(matches!(parse_column_title_numeric_hook("10 20"), Err(ColumnTitleHookError::InvalidTrailingUnit { .. })));
}

#[test]
fn reconstruct_rejects_impossible_moments_and_overflows() -> Result<(), SummaryPointError> {
    let r1 = SummarizedPoint::reconstruct(SubcolumnMode::MeanSdN, &[Cell::number(10.0), Cell::number(1e155), Cell::number(3.0)]);
    assert!(matches!(r1, Err(SummaryPointError::SpreadOverflow { .. })), "overflowing ss_within must return SpreadOverflow, got {r1:?}");

    let r2 = SummarizedPoint::reconstruct(SubcolumnMode::MeanSemN, &[Cell::number(10.0), Cell::number(1e200), Cell::number(1e250)]);
    assert!(r2.is_err(), "overflowing sd in MeanSemN must return Err");

    let r2b = SummarizedPoint::reconstruct(SubcolumnMode::MeanSdN, &[Cell::number(10.0), Cell::number(1e200), Cell::number(1.0)]);
    assert!(
        matches!(r2b, Err(SummaryPointError::SpreadOverflow { .. })),
        "overflowing sd^2 at N=1 must return SpreadOverflow instead of silently evaluating 0*inf, got {r2b:?}"
    );

    for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN] {
        let frac = SummarizedPoint::reconstruct(mode, &[Cell::number(10.0), Cell::number(2.0), Cell::number(2.5)]);
        assert!(matches!(frac, Err(SummaryPointError::SampleSizeBelowOne { n }) if (n - 2.5).abs() < 1e-12));

        // Huge integer N above u32::MAX must be rejected rather than saturating downstream `as usize`.
        for huge_n in [(u32::MAX as f64) + 1.0, 5e9, 1e25] {
            let err = SummarizedPoint::reconstruct(mode, &[Cell::number(10.0), Cell::number(0.0), Cell::number(huge_n)]);
            assert!(matches!(err, Err(SummaryPointError::SampleSizeBelowOne { n }) if n == huge_n), "mode={mode:?} huge_n={huge_n}: {err:?}");
        }
    }
    // Boundary: u32::MAX with zero spread is exact and accepted.
    let max_n = SummarizedPoint::reconstruct(SubcolumnMode::MeanSdN, &[Cell::number(10.0), Cell::number(0.0), Cell::number(u32::MAX as f64)])?
        .ok_or(SummaryPointError::MissingSpread)?;
    assert_eq!(max_n.n, u32::MAX as f64);

    let zero_cv_nz = SummarizedPoint::reconstruct(SubcolumnMode::MeanCvN, &[Cell::number(0.0), Cell::number(20.0), Cell::number(5.0)]);
    assert_eq!(zero_cv_nz, Err(SummaryPointError::MissingSpread));
    let zero_cv_z = SummarizedPoint::reconstruct(SubcolumnMode::MeanCvN, &[Cell::number(0.0), Cell::number(0.0), Cell::number(5.0)]);
    assert_eq!(zero_cv_z, Err(SummaryPointError::MissingSpread));

    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let c = Cell { value: CellValue::Number(bad), excluded: false };
        assert!(!matches!(SummarizedPoint::reconstruct(SubcolumnMode::MeanSdN, &[c.clone(), Cell::number(1.0), Cell::number(3.0)]), Ok(Some(_))));
        assert!(SummarizedPoint::reconstruct(SubcolumnMode::MeanSdN, &[Cell::number(1.0), c.clone(), Cell::number(3.0)]).is_err());
        assert!(SummarizedPoint::reconstruct(SubcolumnMode::MeanSdN, &[Cell::number(1.0), Cell::number(1.0), c]).is_err());
    }

    let valid_n1 = SummarizedPoint::reconstruct(SubcolumnMode::MeanSdN, &[Cell::number(10.0), Cell::number(5.0), Cell::number(1.0)])?
        .ok_or(SummaryPointError::MissingSpread)?;
    assert_eq!(valid_n1.df_within, 0.0);
    assert_eq!(valid_n1.ss_within, 0.0);

    let valid_cv = SummarizedPoint::reconstruct(SubcolumnMode::MeanCvN, &[Cell::number(10.0), Cell::number(20.0), Cell::number(5.0)])?
        .ok_or(SummaryPointError::MissingSpread)?;
    assert!((valid_cv.sd - 2.0).abs() < 1e-12);
    assert!((valid_cv.df_within - 4.0).abs() < 1e-12);
    assert!((valid_cv.ss_within - 16.0).abs() < 1e-12);
    Ok(())
}

#[test]
fn explicit_bounds_rejects_zero_mean_cv_and_overflow() {
    assert_eq!(SubcolumnMode::MeanCvN.explicit_bounds(&[Cell::number(0.0), Cell::number(20.0), Cell::number(5.0)]), None);
    assert_eq!(
        SubcolumnMode::MeanCvN.explicit_bounds(&[Cell::number(10.0), Cell::number(20.0), Cell::number(5.0)]),
        Some(ExplicitErrorBounds { center: 10.0, lower: 8.0, upper: 12.0 })
    );
    assert_eq!(SubcolumnMode::MeanSdN.explicit_bounds(&[Cell::number(f64::MAX), Cell::number(f64::MAX), Cell::number(3.0)]), None);
    assert_eq!(SubcolumnMode::MeanLowHigh.explicit_bounds(&[Cell::number(f64::MAX), Cell::number(1.0), Cell::number(f64::MAX)]), None);
}

fn sample_marker() -> MarkerStyle {
    MarkerStyle {
        shape: MarkerShape::Circle,
        size_pt: 5.0,
        stroke_width_pt: 1.0,
        fill_color: Rgba8::BLACK,
        stroke_color: Rgba8::BLACK,
        fill_mode: MarkerFillMode::Filled,
    }
}

fn sample_error_bars() -> ErrorBarSpec {
    ErrorBarSpec {
        metric: ErrorBarMetric::Sd,
        direction: ErrorBarDirection::Both,
        dash_style: Some(LineDashStyle::Solid),
        stroke_width_pt: Some(1.0),
        cap_width_pt: Some(4.0),
        color: None,
        small_n: Default::default(),
    }
}

fn sample_data_sheet() -> Result<DataSheet, DocError> {
    let tbl = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2)?;
    DataSheet::new("data-1", "Data", TableArchetype::Grouped(tbl))
}

#[test]
fn axis_graph_and_layout_validate_reject_nonfinite_floats() -> Result<(), DocError> {
    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let mut ax = AxisSpec::linear("X");
        ax.gap_width_pt = bad;
        assert!(matches!(ax.validate(), Err(DocError::InvalidGraphSpec { .. })));
        assert!(!ax.validate().unwrap_err().to_string().contains("InvalidCellValue"));

        let mut ax = AxisSpec::linear("X");
        ax.tick_angle_deg = bad;
        assert!(ax.validate().is_err());

        let mut ax = AxisSpec::linear("X");
        ax.stroke_width_pt = bad;
        assert!(ax.validate().is_err());

        let mut ax = AxisSpec::linear("X");
        ax.segments[0] = AxisSegment { min: Some(bad), ..AxisSegment::default() };
        assert!(ax.validate().is_err());

        let mut ax = AxisSpec::linear("X");
        ax.segments[0].major_tick_interval = Some(bad);
        assert!(ax.validate().is_err());

        let mut ax = AxisSpec::linear("X");
        ax.thresholds.push(AxisThreshold {
            value: bad,
            shade_to: Some(1.0),
            color: Rgba8::BLACK,
            dash_style: LineDashStyle::Solid,
            stroke_width_pt: 1.0,
            label: None,
        });
        assert!(ax.validate().is_err());

        let mut ax = AxisSpec::linear("X");
        ax.additional_ticks.push(AdditionalTick { value: bad, label: None, draw_gridline: false });
        assert!(ax.validate().is_err());
    }

    let ds = sample_data_sheet()?;
    let base_graph = GraphSheet::new_uninitialized_for_data("g1", &ds)?;
    assert!(base_graph.validate().is_ok());

    let mut g = base_graph.clone();
    g.spec.canvas_size_pt = SizePt { width: f64::NAN, height: 100.0 };
    assert!(g.spec.validate().is_err());
    assert!(g.validate().is_err());

    let mut g = base_graph.clone();
    g.spec.series.push(SeriesSpec {
        source_sheet_id: SheetId::new("data-1"),
        data_set_index: 0,
        legend_label: None,
        bind_to_right_y2: false,
        gdo: GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::BLACK,
            border_color: Rgba8::BLACK,
            border_width_pt: f64::INFINITY,
            replicate_overlay: None,
        },
        y_error_bars: Some(sample_error_bars()),
        x_error_bars: None,
        regression_overlay: None,
        offset: curvebook_doc::SeriesOffsetSpec::default(),
        bar_width_override_pt: None,
        show_raw_data: true,
        direct_label_offset_pt: None,
        palette_slot: None,
        fill_pattern: curvebook_palette::FillPattern::Solid,
        style_overrides: curvebook_doc::SeriesStyleOverrideFlags::default(),
        violin_show_all_points: false,
        replicate_spread: curvebook_doc::ReplicateOverlayStyle::AlignedColumn,
    });
    assert!(g.spec.validate().is_err());

    let mut g = base_graph.clone();
    g.spec.multivariate = Some(MultivariateGraphEncoding {
        plot_mode: MultivariatePlotMode::CategoricalSummary {
            gdo: GraphicalDataObject::AlignedDotPlot { summary: SummaryMeasure::Mean, marker: sample_marker(), show_crossbar: true },
            y_error_bars: None,
        },
        x_column: 0,
        y_column: 1,
        color: ColorChannelMapping::continuous(2, ColorRamp::Custom { stops: vec![ColorStop { position: f64::NAN, color: Rgba8::BLACK }] }, None),
        size: SizeChannelMapping::Constant { radius_pt: 4.0 },
        label_column: None,
        x_level_order_override: None,
        show_convex_hulls: false,
        show_confidence_ellipses: false,
    });
    assert!(g.spec.validate().is_err());

    let mut g = base_graph.clone();
    g.spec.comparisons.push(PairwiseBracketSpec {
        result_sheet_id: SheetId::new("r1"),
        group_a: 0,
        group_b: 1,
        style: Default::default(),
        label_mode: Default::default(),
        hide_if_non_significant: false,
        stroke_width_pt: 1.0,
        font_size_pt: 10.0,
        bracket_step_pt: Some(f64::NEG_INFINITY),
        cells: None,
    });
    assert!(g.spec.validate().is_err());

    let mut g = base_graph.clone();
    g.spec.annotations.push(GraphAnnotation::LineOrArrow {
        start_pt: (0.0, 0.0),
        end_pt: (f64::NAN, 10.0),
        arrowhead: true,
        dash: LineDashStyle::Solid,
        color: Rgba8::BLACK,
        width_pt: None,
    });
    assert!(g.spec.validate().is_err());

    let mut g = base_graph.clone();
    g.spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 0,
        color: None,
        symbol: None,
        size_pt: Some(f64::INFINITY),
        border_width_pt: None,
        fill_color: None,
        fill_mode: None,
        hidden: false,
        ..PointStyleOverride::default()
    });
    assert!(g.spec.validate().is_err());

    let mut g = base_graph.clone();
    g.spec.legend.position_pt = Some((10.0, f64::NAN));
    assert!(g.spec.validate().is_err());

    let mut g = base_graph;
    g.floating_notes.push(FloatingNote::new("n1", RectPt { x: f64::NAN, y: 0.0, width: 10.0, height: 10.0 }, "bad note"));
    assert!(g.validate().is_err());

    let mut bad_lspec = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
    bad_lspec.width = f64::NAN;
    assert!(bad_lspec.validate().is_err());
    assert!(LayoutSheet::new("l1", "L1", bad_lspec).is_err());

    let mut bad_item_spec = LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm);
    bad_item_spec.items.push(LayoutItem::LiveGraph {
        id: String::from("p1"),
        graph_sheet_id: SheetId::new("g1"),
        bounds_pt: RectPt::new(0.0, 0.0, 100.0, 100.0),
        scale_percent: f64::INFINITY,
        badge_override: None,
    });
    assert!(LayoutSheet::new("l1", "L1", bad_item_spec).is_err());

    let mut lsheet = LayoutSheet::new("l1", "L1", LayoutSpec::from_preset(JournalWidthPreset::SingleColumn85Mm))?;
    lsheet.floating_notes.push(FloatingNote::new("ln1", RectPt { x: 0.0, y: f64::NEG_INFINITY, width: 20.0, height: 20.0 }, "note"));
    assert!(lsheet.validate().is_err());
    Ok(())
}

fn sample_column_sheet(id: &str) -> DataSheet {
    let table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
    DataSheet::new(id, "Observations", TableArchetype::Column(table)).unwrap()
}

#[test]
fn set_cell_and_clone_structure_prune_stale_exclusion_notes() {
    let mut table = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4).unwrap();
    table.data_sets[0].cells[0][0] = Cell::number(10.0);
    table.data_sets[1].cells[1][0] = Cell::number(20.0);
    let mut sheet = DataSheet::new("ds-ex", "Observations", TableArchetype::Column(table)).unwrap();

    let c0 = CellCoord::new(0, 0, 0);
    let c1 = CellCoord::new(1, 1, 0);
    sheet.set_excluded_with_reason(c0, "outlier", "Instrument spike", "2026-11-16T00:00:00Z").unwrap();
    sheet.set_excluded_with_reason(c1, "qc_fail", "Hemolyzed sample", "2026-11-16T00:01:00Z").unwrap();
    assert_eq!(sheet.exclusion_notes.len(), 2);

    // Overwriting an excluded cell with an active cell removes its stale exclusion note.
    sheet.set_cell(c0, Cell::number(11.0)).unwrap();
    assert!(!sheet.archetype.data_cell(c0).unwrap().excluded);
    assert_eq!(sheet.exclusion_note(c0), None);
    assert_eq!(sheet.exclusion_notes.len(), 1);
    assert_eq!(sheet.exclusion_notes[0].coord, c1);

    // Writing an already-excluded cell preserves its exclusion note.
    sheet.set_cell(c1, Cell { value: Cell::number(25.0).value, excluded: true }).unwrap();
    assert_eq!(sheet.exclusion_notes.len(), 1);
    assert_eq!(sheet.exclusion_notes[0].coord, c1);

    // Cloning structure with clear_y_values clears cells (and exclusions), pruning stale exclusion notes.
    let clear_opts = CloneDataSheetOptions {
        title: String::from("Cloned Cleared"),
        keep_x_values: true,
        clear_y_values: true,
        clear_column_titles: false,
        clear_row_titles: false,
        override_replicates: None,
        override_subcolumn_mode: None,
    };
    let cleared_clone = sheet.clone_structure("ds-ex-clone-clear", &clear_opts).unwrap();
    assert!(cleared_clone.exclusion_notes.is_empty(), "cleared clone must not retain orphaned exclusion notes");

    // Cloning XY while retaining Y values preserves active exclusion notes, while clearing Y prunes them.
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(1), 1, 3).unwrap();
    xy.x_cells[0][0] = Cell::number(1.0);
    xy.data_sets[0].cells[0][0] = Cell::number(5.0);
    let mut xy_sheet = DataSheet::new("xy-ex", "XY Exclusions", TableArchetype::Xy(xy)).unwrap();
    let y0 = CellCoord::new(0, 0, 0);
    xy_sheet.set_excluded_with_reason(y0, "y_bad", "Bubble", "2026-11-16T00:03:00Z").unwrap();

    let keep_opts = CloneDataSheetOptions { clear_y_values: false, ..clear_opts };
    let xy_kept = xy_sheet.clone_structure("xy-ex-keep", &keep_opts).unwrap();
    assert!(xy_kept.exclusion_note(y0).is_some(), "retained excluded Y cell keeps its exclusion note");

    let xy_cleared = xy_sheet.clone_structure("xy-ex-clear", &CloneDataSheetOptions { clear_y_values: true, ..keep_opts }).unwrap();
    assert!(xy_cleared.exclusion_note(y0).is_none(), "cleared Y cell must drop its exclusion note");
}

#[test]
fn schema_matches_runtime_checkpoints_errors_sheet_id_and_utf8_titles() {
    let schema = project_document_schema();
    assert_eq!(ProjectDocument::json_schema(), schema);
    let val = serde_json::to_value(&schema).unwrap();

    // NamedCheckpoint: created_utc has non-whitespace pattern (no RFC-3339 date-time mismatch with "unix:<secs>"),
    // and id rejects whitespace-only identifiers.
    let cp_props = &val["$defs"]["NamedCheckpoint"]["properties"];
    assert!(cp_props["created_utc"]["format"].is_null(), "created_utc schema must match runtime unix:<secs> strings");
    assert_eq!(cp_props["created_utc"]["minLength"], 1);
    assert_eq!(cp_props["created_utc"]["pattern"], "\\S");
    assert_eq!(cp_props["id"]["minLength"], 1);
    assert_eq!(cp_props["id"]["pattern"], "\\S");

    // SheetId enforces bounded hook-safe pattern matching SheetId::try_new.
    assert_eq!(val["$defs"]["SheetId"]["minLength"], 1);
    assert_eq!(val["$defs"]["SheetId"]["maxLength"], curvebook_doc::error::MAX_SHEET_ID_BYTES);
    assert_eq!(val["$defs"]["SheetId"]["pattern"], r"^(?!.*(?:\{\{|\}\}))[^\s:\x00-\x1f\x7f]{1,256}$");

    // ResultStatus::Failed accepts canonical $defs.ErrorCode and legacy error code strings,
    // while keeping $defs.ErrorCode.enum strictly aligned with ErrorCode::ALL.
    assert_eq!(val["$defs"]["ErrorCode"]["enum"].as_array().unwrap().len(), ErrorCode::ALL.len());
    let variants = val["$defs"]["ResultStatus"]["oneOf"].as_array().unwrap();
    let failed_variant = variants.iter().find(|v| v["properties"]["Failed"].is_object()).expect("Failed variant schema");
    let code_schema = &failed_variant["properties"]["Failed"]["properties"]["code"];
    let any_of = code_schema["anyOf"].as_array().expect("ResultStatus::Failed.code anyOf");
    assert!(any_of.iter().any(|item| item["$ref"] == "#/$defs/ErrorCode"));
    assert!(any_of.iter().any(|item| item["type"] == "string"));

    // UTF-8 byte ceiling description on titles matches runtime MAX_TITLE_BYTES semantics.
    let proj_title = &val["properties"]["title"];
    assert_eq!(proj_title["maxLength"], curvebook_doc::MAX_TITLE_BYTES);
    let desc = proj_title["description"].as_str().unwrap_or_default();
    assert!(desc.contains("UTF-8") || desc.contains("bytes"), "expected UTF-8 byte ceiling note in description: {desc}");
}

#[test]
fn parts_of_whole_rejects_kappa_and_other_contingency_methods() {
    for method in [
        ContingencyMethod::CohenKappa { weighting: KappaWeighting::Unweighted },
        ContingencyMethod::FleissKappa,
        ContingencyMethod::FisherExact,
        ContingencyMethod::BarnardExact,
        ContingencyMethod::LikelihoodRatioG2,
        ContingencyMethod::CochranArmitageTrend,
        ContingencyMethod::McNemarPaired,
    ] {
        let kind = AnalysisKind::Contingency(ContingencySpec { method, ..ContingencySpec::default() });
        assert!(!kind.is_compatible_with(curvebook_doc::TableKind::PartsOfWhole), "{method:?} must be incompatible with PartsOfWhole");
    }

    for allowed in [ContingencyMethod::PearsonChiSquare { yates_continuity: false }, ContingencyMethod::ExactBinomial] {
        let kind = AnalysisKind::Contingency(ContingencySpec { method: allowed, ..ContingencySpec::default() });
        assert!(kind.is_compatible_with(curvebook_doc::TableKind::PartsOfWhole), "{allowed:?} must remain compatible with PartsOfWhole");
    }
}

#[test]
fn apply_style_from_selective_respects_individual_toggles() {
    let ds_target = sample_column_sheet("ds-target");
    let ds_donor = sample_column_sheet("ds-donor");

    let base_target = || {
        let mut g = GraphSpec::default_for_data_sheet(&ds_target);
        g.palette = PaletteId::OkabeIto;
        g.frame_preset = FramePreset::OpenL;
        g.x_axis.stroke_width_pt = 1.0;
        g.x_axis.break_ornament = BreakOrnament::DoubleSlash;
        g.legend.bordered = false;
        g.legend.visible = true;
        g.series[0].y_error_bars = Some(ErrorBarSpec::default());
        g
    };

    let mut donor = GraphSpec::default_for_data_sheet(&ds_donor);
    donor.palette = PaletteId::PaulTolVibrant;
    donor.paper_fill = Some(Rgba8::rgba(240, 240, 240, 255));
    donor.canvas_size_pt = SizePt::new(320.0, 240.0);
    donor.frame_preset = FramePreset::PlainBoxed;
    donor.x_axis.stroke_width_pt = 2.5;
    donor.x_axis.break_ornament = BreakOrnament::Zigzag;
    donor.legend.bordered = true;
    donor.legend.visible = false;
    donor.series[0].y_error_bars = Some(ErrorBarSpec {
        dash_style: Some(LineDashStyle::Dashed),
        stroke_width_pt: Some(2.25),
        cap_width_pt: Some(6.5),
        ..ErrorBarSpec::default()
    });

    // 1. Only palette enabled: frame/axes & error/legend remain unchanged.
    let mut only_palette = base_target();
    let _ = only_palette.apply_style_from_selective(
        &donor,
        curvebook_doc::StyleCopyGroups { palette: true, frame_and_axes: false, error_bars_and_legend: false, marks_and_annotations: false },
    );
    assert_eq!(only_palette.palette, PaletteId::PaulTolVibrant);
    assert_eq!(only_palette.frame_preset, FramePreset::OpenL);
    assert!((only_palette.x_axis.stroke_width_pt - 1.0).abs() < 1e-12);
    assert!(!only_palette.legend.bordered);
    assert_eq!(only_palette.series[0].y_error_bars.unwrap().cap_width_pt, None);

    // 2. Only frame/axes enabled: palette & error/legend remain unchanged.
    let mut only_frame = base_target();
    let _ = only_frame.apply_style_from_selective(
        &donor,
        curvebook_doc::StyleCopyGroups { palette: false, frame_and_axes: true, error_bars_and_legend: false, marks_and_annotations: false },
    );
    assert_eq!(only_frame.palette, PaletteId::OkabeIto);
    assert_eq!(only_frame.frame_preset, FramePreset::PlainBoxed);
    assert_eq!(only_frame.canvas_size_pt, SizePt::new(320.0, 240.0));
    assert!((only_frame.x_axis.stroke_width_pt - 2.5).abs() < 1e-12);
    assert_eq!(only_frame.x_axis.break_ornament, BreakOrnament::Zigzag);
    assert!(!only_frame.legend.bordered);

    // 3. Only error bars / legend enabled on inheriting target: donor error-bar style is copied.
    let mut only_eb_legend = base_target();
    let _ = only_eb_legend.apply_style_from_selective(
        &donor,
        curvebook_doc::StyleCopyGroups { palette: false, frame_and_axes: false, error_bars_and_legend: true, marks_and_annotations: false },
    );
    assert_eq!(only_eb_legend.palette, PaletteId::OkabeIto);
    assert_eq!(only_eb_legend.frame_preset, FramePreset::OpenL);
    assert!(only_eb_legend.legend.bordered);
    assert!(!only_eb_legend.legend.visible);
    let eb = only_eb_legend.series[0].y_error_bars.unwrap();
    assert_eq!(eb.dash_style, Some(LineDashStyle::Dashed));
    assert_eq!(eb.cap_width_pt, Some(6.5));

    // 4. Explicit per-series y_error_bars override is preserved under F6.1 unless reset is requested.
    let mut with_override = base_target();
    with_override.series[0].y_error_bars = Some(ErrorBarSpec { stroke_width_pt: Some(0.75), cap_width_pt: Some(3.0), ..ErrorBarSpec::default() });
    let preserved_out = with_override.apply_style_from_selective(
        &donor,
        curvebook_doc::StyleCopyGroups { palette: false, frame_and_axes: false, error_bars_and_legend: true, marks_and_annotations: false },
    );
    assert!(preserved_out.preserved_override_count >= 1);
    assert_eq!(preserved_out.reset_override_count, 0);
    let preserved_eb = with_override.series[0].y_error_bars.unwrap();
    assert_eq!(preserved_eb.dash_style, None);
    assert_eq!(preserved_eb.stroke_width_pt, Some(0.75));
    assert_eq!(preserved_eb.cap_width_pt, Some(3.0));

    let reset_out = with_override.apply_style_from_with_reset(
        &donor,
        curvebook_doc::StyleCopyGroups { palette: false, frame_and_axes: false, error_bars_and_legend: true, marks_and_annotations: false },
        true,
    );
    assert!(reset_out.reset_override_count >= 1);
    assert_eq!(reset_out.preserved_override_count, 0);
    let reset_eb = with_override.series[0].y_error_bars.unwrap();
    assert_eq!(reset_eb.dash_style, Some(LineDashStyle::Dashed));
    assert_eq!(reset_eb.cap_width_pt, Some(6.5));
}

#[test]
fn power_analysis_spec_serde_validation_and_schema() {
    let spec = PowerAnalysisSpec {
        family: PowerTestFamily::TwoProportions,
        solve_target: PowerSolveTarget::SampleSize,
        tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Greater),
        alpha: 0.025,
        target_power: Some(0.90),
        sample_size: None,
        sample_size_group2: None,
        allocation_ratio: 2.0,
        effect: PowerEffectSpec::TwoProportions { p1: 0.30, p2: 0.55 },
        num_groups: None,
        chi_square_df: 1.0,
        two_proportions_mode: TwoProportionsMethod::PooledNullUnpooledAlt,
        continuity_correction: true,
        correlation_method: CorrelationPowerMethod::FisherZ,
        info_sheet_id: Some(SheetId::new("info-power")),
        ..PowerAnalysisSpec::default()
    };
    spec.validate().expect("valid two-proportions PowerAnalysisSpec");

    let encoded = serde_json::to_value(&spec).unwrap();
    let decoded: PowerAnalysisSpec = serde_json::from_value(encoded).unwrap();
    assert_eq!(decoded, spec);

    // One-sided rejected for F / Chi-square families.
    let bad_tail = PowerAnalysisSpec {
        family: PowerTestFamily::OneWayAnova,
        tail_mode: PowerTailMode::OneSided(PowerOneSidedDirection::Less),
        num_groups: Some(3),
        ..PowerAnalysisSpec::default()
    };
    assert!(bad_tail.validate().is_err());

    // Invalid alpha & probability bounds rejected.
    let bad_alpha = PowerAnalysisSpec { alpha: 1.0, ..PowerAnalysisSpec::default() };
    assert!(bad_alpha.validate().is_err());
    let bad_prop = PowerAnalysisSpec { effect: PowerEffectSpec::TwoProportions { p1: -0.1, p2: 0.5 }, ..spec };
    assert!(bad_prop.validate().is_err());

    let schema_val = serde_json::to_value(PowerAnalysisSpec::json_schema()).unwrap();
    assert_eq!(schema_val["title"], "PowerAnalysisSpec");
    assert!(schema_val["properties"]["family"].is_object());
    assert!(schema_val["properties"]["solve_target"].is_object());

    // First-class AnalysisKind::PowerAnalysis wiring (`R2-S07-10`).
    let mut wired = decoded;
    wired.info_sheet_id = Some(SheetId::new("info-pwr"));
    let kind = AnalysisKind::PowerAnalysis(wired);
    assert!(kind.derive_auto_title().contains("Two proportions"));
    assert!(kind.is_compatible_with(curvebook_doc::TableKind::Xy));
    assert_eq!(kind.upstream_sheet_ids(), vec![SheetId::new("info-pwr")]);
    let kind_json = serde_json::to_value(&kind).unwrap();
    let kind_back: AnalysisKind = serde_json::from_value(kind_json).unwrap();
    assert_eq!(kind_back, kind);

    // Gelman & Carlin (2014) design-analysis fields: optional serde roundtrip & finiteness validation.
    let da_spec = PowerAnalysisSpec {
        family: PowerTestFamily::TwoSampleUnpairedT,
        effect: PowerEffectSpec::Standardized(0.5),
        assumed_true_effect: Some(0.25),
        assumed_true_effect_range: Some([-0.1, 0.4]),
        assumed_effect_source: Some(String::from("Prior literature meta-analysis")),
        ..PowerAnalysisSpec::default()
    };
    da_spec.validate().expect("valid design-analysis PowerAnalysisSpec");
    let da_encoded = serde_json::to_value(&da_spec).unwrap();
    let da_decoded: PowerAnalysisSpec = serde_json::from_value(da_encoded).unwrap();
    assert_eq!(da_decoded, da_spec);

    // Non-finite assumed_true_effect / range and inverted range rejected.
    let bad_nan = PowerAnalysisSpec { assumed_true_effect: Some(f64::NAN), ..da_spec.clone() };
    assert_eq!(bad_nan.first_non_finite_float(), Some("power.assumed_true_effect"));
    assert!(bad_nan.validate_domain().is_err());

    let bad_inf_range = PowerAnalysisSpec { assumed_true_effect_range: Some([0.0, f64::INFINITY]), ..da_spec.clone() };
    assert_eq!(bad_inf_range.first_non_finite_float(), Some("power.assumed_true_effect_range"));
    assert!(bad_inf_range.validate_domain().is_err());

    let bad_order = PowerAnalysisSpec { assumed_true_effect_range: Some([0.5, 0.1]), ..da_spec };
    assert!(bad_order.validate_domain().is_err());
}

#[test]
fn graph_spec_validate_rejects_invalid_model_equation_and_point_overrides() {
    let ds = sample_column_sheet("ds-gval");
    let mut base = GraphSpec::default_for_data_sheet(&ds);
    base.annotations.push(GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-fit"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(10.0, 10.0, 0.0, 0.0), // (0, 0) auto-size sentinel remains valid
        font_size_pt: 10.0,
        bordered: false,
    });
    assert!(base.validate().is_ok(), "auto-sized ModelEquation (w=0, h=0) with valid font size must pass");

    let mut bad_font_zero = base.clone();
    bad_font_zero.annotations[0] = GraphAnnotation::ModelEquation {
        result_sheet_id: SheetId::new("res-fit"),
        data_set_index: 0,
        mode: EquationDisplayMode::Substituted,
        bounds_pt: RectPt::new(10.0, 10.0, 120.0, 40.0),
        font_size_pt: 0.0,
        bordered: false,
    };
    assert!(bad_font_zero.validate().is_err(), "zero ModelEquation font_size_pt must fail");

    let mut bad_font_huge = base.clone();
    if let GraphAnnotation::ModelEquation { font_size_pt, .. } = &mut bad_font_huge.annotations[0] {
        *font_size_pt = 200.0;
    }
    assert!(bad_font_huge.validate().is_err(), ">144pt ModelEquation font_size_pt must fail");

    let mut bad_neg_bounds = base.clone();
    bad_neg_bounds.annotations.push(GraphAnnotation::Shape {
        kind: AnnotationShapeKind::Rectangle,
        bounds_pt: RectPt { x: 0.0, y: 0.0, width: -5.0, height: 10.0 },
        stroke_color: Rgba8::BLACK,
        stroke_width_pt: 1.0,
        dash: LineDashStyle::Solid,
        fill_color: None,
    });
    assert!(bad_neg_bounds.validate().is_err(), "negative shape width must fail");

    let mut bad_pt_size = base.clone();
    bad_pt_size.point_overrides.push(PointStyleOverride { size_pt: Some(0.0), ..PointStyleOverride::default() });
    assert!(bad_pt_size.validate().is_err(), "non-positive PointStyleOverride::size_pt must fail");

    let mut bad_pt_border = base;
    bad_pt_border.point_overrides.push(PointStyleOverride { border_width_pt: Some(-0.5), ..PointStyleOverride::default() });
    assert!(bad_pt_border.validate().is_err(), "negative PointStyleOverride::border_width_pt must fail");
}

#[test]
fn random_sample_proportional_allocation_defaults_to_true() {
    let decoded: TransformAnalysisSpec = serde_json::from_value(json!({
        "RandomSample": { "seed": 42, "sample_size": 10 }
    }))
    .unwrap();
    match decoded {
        TransformAnalysisSpec::RandomSample { proportional_allocation, .. } => {
            assert!(proportional_allocation, "proportional_allocation must default to true when omitted");
        }
        other => panic!("expected RandomSample, got {other:?}"),
    }
}

#[test]
fn point_style_override_subcol_lookup_and_serde() {
    let ds = sample_column_sheet("ds-subcol");
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 1,
        subcol: None,
        symbol: Some(MarkerShape::Circle),
        ..PointStyleOverride::default()
    });
    spec.point_overrides.push(PointStyleOverride {
        series_index: 0,
        point_index: 1,
        subcol: Some(2),
        symbol: Some(MarkerShape::Diamond),
        ..PointStyleOverride::default()
    });

    assert_eq!(spec.point_override_with_subcol(0, 1, Some(2)).and_then(|o| o.symbol), Some(MarkerShape::Diamond));
    assert_eq!(spec.point_override_with_subcol(0, 1, Some(0)).and_then(|o| o.symbol), Some(MarkerShape::Circle));

    let whole_json = serde_json::to_value(&spec.point_overrides[0]).unwrap();
    assert!(whole_json.get("subcol").is_none(), "subcol: None should be omitted on serialization");

    let rep_json = serde_json::to_value(&spec.point_overrides[1]).unwrap();
    assert_eq!(rep_json["subcol"], 2);
}

#[test]
fn graph_spec_error_and_power_tail_mode_aliases() {
    let ds = sample_column_sheet("ds-graph");
    let mut spec = GraphSpec::default_for_data_sheet(&ds);
    spec.canvas_size_pt.width = 0.0;
    let err = spec.validate().unwrap_err();
    assert!(matches!(err, DocError::InvalidGraphSpec { .. }), "expected InvalidGraphSpec, got {err:?}");
    assert!(!err.to_string().contains("Column cell"), "unexpected cell message: {err}");

    let p_two: PowerTailMode = serde_json::from_str("\"two_sided\"").unwrap();
    let p_gt: PowerTailMode = serde_json::from_str("\"one_sided_greater\"").unwrap();
    let p_lt: PowerTailMode = serde_json::from_str("\"one_sided_less\"").unwrap();
    assert_eq!(p_two, PowerTailMode::TwoSided);
    assert_eq!(p_gt, PowerTailMode::ONE_SIDED_GREATER);
    assert_eq!(p_lt, PowerTailMode::ONE_SIDED_LESS);
    assert_eq!(serde_json::from_str::<PowerTailMode>("\"TwoSided\"").unwrap(), PowerTailMode::TwoSided);
    assert_eq!(serde_json::from_str::<PowerTailMode>("{\"OneSided\":\"Less\"}").unwrap(), PowerTailMode::ONE_SIDED_LESS);
}

#[test]
fn canonical_two_group_and_subcolumn_guards() {
    use curvebook_doc::TwoGroupMethod;

    for m in [
        TwoGroupMethod::PairedT,
        TwoGroupMethod::RatioPairedT,
        TwoGroupMethod::WilcoxonSignedRank,
        TwoGroupMethod::PairedSignTest,
        TwoGroupMethod::PairedYuenT,
    ] {
        assert!(m.is_paired(), "{m:?} must be paired");
    }
    for m in [
        TwoGroupMethod::UnpairedT,
        TwoGroupMethod::WelchT,
        TwoGroupMethod::LognormalUnpairedT,
        TwoGroupMethod::LognormalWelchT,
        TwoGroupMethod::MannWhitneyU,
        TwoGroupMethod::BrunnerMunzel,
        TwoGroupMethod::KolmogorovSmirnov,
        TwoGroupMethod::OneSampleT { hypothetical: 0.0 },
        TwoGroupMethod::OneSampleWilcoxon { hypothetical: 0.0 },
        TwoGroupMethod::OneSampleRatioT { hypothetical: 1.0 },
        TwoGroupMethod::ShiftFunction,
        TwoGroupMethod::YuenT,
    ] {
        assert!(!m.is_paired(), "{m:?} must not be paired");
    }
    assert!(TwoGroupMethod::UnpairedT.is_gaussian());
    assert!(TwoGroupMethod::LognormalWelchT.is_gaussian());
    assert!(TwoGroupMethod::PairedYuenT.is_gaussian());
    assert!(!TwoGroupMethod::MannWhitneyU.is_gaussian());
    assert!(!TwoGroupMethod::WilcoxonSignedRank.is_gaussian());
    assert!(!TwoGroupMethod::ShiftFunction.is_gaussian());

    assert!(SubcolumnMode::Single.supports_error_bar_metric(ErrorBarMetric::Sd));
    assert!(!SubcolumnMode::Single.supports_error_bar_metric(ErrorBarMetric::ExplicitSubcolumns));
    assert!(SubcolumnMode::MeanSdN.supports_error_bar_metric(ErrorBarMetric::ConfidenceInterval95));
    assert!(!SubcolumnMode::MeanSdN.supports_error_bar_metric(ErrorBarMetric::InterquartileRange));
    assert!(SubcolumnMode::MeanSd.supports_error_bar_metric(ErrorBarMetric::Sd));
    assert!(!SubcolumnMode::MeanSd.supports_error_bar_metric(ErrorBarMetric::Sem));
    assert!(SubcolumnMode::MeanSem.supports_error_bar_metric(ErrorBarMetric::Sem));
    assert!(!SubcolumnMode::MeanSem.supports_error_bar_metric(ErrorBarMetric::Sd));
    assert!(SubcolumnMode::MedianIqr.supports_error_bar_metric(ErrorBarMetric::InterquartileRange));
    assert!(!SubcolumnMode::MedianIqr.supports_error_bar_metric(ErrorBarMetric::Sd));
    assert!(SubcolumnMode::MeanLowHigh.supports_error_bar_metric(ErrorBarMetric::ExplicitSubcolumns));
}

#[test]
fn result_sheet_clear_computed_outputs_preserves_annotations() {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, ChecklistItem, ChecklistStatus, DescriptiveSpec, FloatingNote, ResultBootstrapDistribution, ResultScalarEntry,
        ResultSheet, ResultStatus, ResultTab, ResultTabKind, RuntimePValueMethod,
    };
    let spec = AnalysisSpec::new("res-clear", SheetId::new("ds-1"), AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    let mut rs = ResultSheet::new(spec).unwrap();
    rs.status = ResultStatus::UpToDate;
    rs.analyzable_data = Some(sample_column_sheet("derived-1"));
    rs.tabs.push(ResultTab {
        id: String::from("t1"),
        title: String::from("Tab"),
        kind: ResultTabKind::MainSummary,
        column_headers: Vec::new(),
        row_labels: Vec::new(),
        rows: Vec::new(),
        footnotes: Vec::new(),
    });
    rs.scalars.push(ResultScalarEntry { key: String::from("mean"), data_set_index: None, value: 1.0, units: None });
    rs.checklist.push(ChecklistItem {
        assumption: String::from("a"),
        status: ChecklistStatus::Info,
        diagnostic_metric: None,
        explanation: String::from("ok"),
        remediation: None,
    });
    rs.p_value_method = Some(RuntimePValueMethod::ExactPermutation { evaluations: 10 });
    rs.bootstrap_distributions.push(ResultBootstrapDistribution {
        metric: String::from("mean_diff"),
        method: curvebook_doc::BootstrapCiMethod::Bca,
        resamples: 200,
        seed: 42,
        confidence_percent: 95.0,
        estimate: 1.0,
        lower: 0.5,
        upper: 1.5,
        bootstrap_se: 0.2,
        support_min: 0.0,
        support_max: 2.0,
        density_points: Vec::new(),
    });
    rs.color_tag = Some(Rgba8::rgb(10, 20, 30));
    rs.floating_notes.push(FloatingNote {
        id: curvebook_doc::NoteId::new("n1"),
        body_markdown: String::from("keep me"),
        bounds_pt: curvebook_doc::RectPt { x: 0.0, y: 0.0, width: 100.0, height: 60.0 },
        fill_color: Rgba8::WHITE,
        minimized: false,
    });

    rs.clear_computed_outputs();
    assert!(rs.analyzable_data.is_none());
    assert!(rs.tabs.is_empty());
    assert!(rs.scalars.is_empty());
    assert!(rs.pairwise_comparisons.is_empty());
    assert!(rs.fitted_curves.is_empty());
    assert!(rs.eliminated_outliers.is_empty());
    assert!(rs.checklist.is_empty());
    assert!(rs.cell_details.is_empty());
    assert!(rs.observation_accounting.is_none());
    assert!(rs.p_value_method.is_none());
    assert!(rs.bootstrap_distributions.is_empty());
    assert_eq!(rs.status, ResultStatus::UpToDate);
    assert_eq!(rs.color_tag, Some(Rgba8::rgb(10, 20, 30)));
    assert_eq!(rs.floating_notes.len(), 1);
}

#[test]
fn analysis_spec_validate_structural_bounds_titles_selections_and_nested_specs() {
    use curvebook_doc::{
        AnalysisSpec, CovariateProfile, CoxTieMethod, DescriptiveSpec, DocError, GlmSpec, LinearRegressionSpec, MonteCarloSpec,
        MonteCarloTrackedScalar, NonlinearFitSpec, RegressionCiMethod, SimpleLogisticSpec, SurvivalAnalysisSpec, SurvivalOtherValuePolicy,
    };

    let mut spec = AnalysisSpec::new("res-1", "ds-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    spec.auto_title = "a".repeat(curvebook_doc::MAX_TITLE_BYTES + 1);
    assert!(matches!(spec.validate_structural(), Err(DocError::TitleTooLong { .. })));

    let mut bad_sel = AnalysisSpec::new("res-2", "ds-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap();
    bad_sel.selected_data_sets = (0..=curvebook_doc::MAX_DATA_SETS).collect();
    assert!(matches!(bad_sel.validate_structural(), Err(DocError::TooManyDataSets { .. })));

    // NonlinearFitSpec oversized custom_dsl and equation_id rejected.
    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.custom_dsl = Some("x".repeat(65_537));
    assert!(AnalysisSpec::new("res-nl", "ds-1", AnalysisKind::NonlinearRegression(Box::new(nl))).is_err());

    // GlmSpec oversized reference level rejected.
    let mut glm = GlmSpec::default();
    glm.reference_levels.push((0, "r".repeat(curvebook_doc::MAX_TITLE_BYTES + 1)));
    assert!(AnalysisSpec::new("res-glm", "ds-1", AnalysisKind::GeneralizedLinearModel(glm)).is_err());

    // CoxProportionalHazards oversized covariate profile label rejected.
    let cox = SurvivalAnalysisSpec::CoxProportionalHazards {
        time_column: 0,
        status_column: 1,
        predictor_columns: vec![2],
        reference_levels: Vec::new(),
        tie_method: CoxTieMethod::Efron,
        formula: None,
        covariate_profiles: vec![CovariateProfile {
            label: "p".repeat(curvebook_doc::MAX_TITLE_BYTES + 1),
            numeric_values: Vec::new(),
            categorical_values: Vec::new(),
        }],
        nested_comparison: None,
        emit_cox_snell_residuals: false,
        ci_method: RegressionCiMethod::Wald,
        event_code: None,
        censored_code: None,
        treat_other_as: SurvivalOtherValuePolicy::default(),
        status_codes: None,
    };
    assert!(AnalysisSpec::new("res-cox", "ds-1", AnalysisKind::Survival(cox)).is_err());

    // MonteCarloSpec exceeding MAX_TRACKED_SCALARS rejected.
    let mut mc = MonteCarloSpec::default();
    for i in 0..=MonteCarloSpec::MAX_TRACKED_SCALARS {
        mc.tracked_scalars.push(MonteCarloTrackedScalar {
            label: format!("s{i}"),
            result_sheet_id: None,
            parameter_key: String::from("p"),
            data_set_index: None,
        });
    }
    assert!(AnalysisSpec::new("res-mc", "ds-1", AnalysisKind::MonteCarloSimulation(mc)).is_err());

    // Shared plot-segment constants stay aligned across LinearRegressionSpec and SimpleLogisticSpec.
    assert_eq!(LinearRegressionSpec::DEFAULT_PLOT_SEGMENTS, SimpleLogisticSpec::DEFAULT_PLOT_SEGMENTS);
    assert_eq!(LinearRegressionSpec::MAX_PLOT_SEGMENTS, SimpleLogisticSpec::MAX_PLOT_SEGMENTS);
}

#[test]
fn survival_status_codes_round_trip_legacy_verbatim_and_reject_invalid_tokens() {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, SurvivalAnalysisSpec, SurvivalOtherValuePolicy, SurvivalStatusCode, SurvivalStatusCodes};

    // 1. Legacy v17 KM payload without `status_codes` preserves numeric codes verbatim and omits `status_codes` on re-serialize.
    let legacy_json = serde_json::json!({
        "KaplanMeier": {
            "log_rank_mantel_cox": true,
            "gehan_breslow_wilcoxon": false,
            "trend_test": false,
            "asymmetrical_greenwood_ci": true,
            "multiplicity": {
                "method": "None",
                "threshold": 0.05,
                "report_confidence_intervals": true
            },
            "event_code": 2.0,
            "censored_code": 1.0
        }
    });
    let parsed: SurvivalAnalysisSpec = serde_json::from_value(legacy_json).expect("legacy KM JSON");
    let re_ser = serde_json::to_value(&parsed).expect("re-serialize legacy KM");
    let km_obj = re_ser.get("KaplanMeier").and_then(|v| v.as_object()).expect("KaplanMeier object");
    assert_eq!(km_obj.get("event_code").and_then(|v| v.as_f64()), Some(2.0));
    assert_eq!(km_obj.get("censored_code").and_then(|v| v.as_f64()), Some(1.0));
    assert!(!km_obj.contains_key("status_codes"), "legacy KM must not inject status_codes when absent");

    // 2. Typed text & numeric status codes round-trip cleanly.
    let typed = SurvivalStatusCodes {
        event: Some(SurvivalStatusCode::Text(String::from("dead"))),
        censored: Some(SurvivalStatusCode::Text(String::from("alive"))),
    };
    let km_typed = SurvivalAnalysisSpec::KaplanMeier {
        log_rank_mantel_cox: true,
        gehan_breslow_wilcoxon: false,
        trend_test: false,
        asymmetrical_greenwood_ci: true,
        multiplicity: curvebook_doc::MultiplicitySpec::default(),
        mv_time_column: Some(0),
        mv_status_column: Some(1),
        mv_group_column: None,
        event_code: None,
        censored_code: None,
        treat_other_as: SurvivalOtherValuePolicy::Exclude,
        status_codes: Some(typed.clone()),
        ratio_median_ci: false,
        mv_status_columns: Vec::new(),
        mv_group_columns: Vec::new(),
        compute_rmst: false,
        rmst_horizon: None,
        reference_group: None,
        display_metric: None,
    };
    let json = serde_json::to_string(&km_typed).expect("serialize typed KM");
    let round: SurvivalAnalysisSpec = serde_json::from_str(&json).expect("deserialize typed KM");
    assert_eq!(round, km_typed);

    // 3. Empty/whitespace text and non-finite numbers are rejected by AnalysisSpec::new.
    for bad in [
        SurvivalStatusCode::Text(String::from("   ")),
        SurvivalStatusCode::Text(String::new()),
        SurvivalStatusCode::Number(f64::NAN),
        SurvivalStatusCode::Number(f64::INFINITY),
    ] {
        let bad_km = SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: curvebook_doc::MultiplicitySpec::default(),
            mv_time_column: Some(0),
            mv_status_column: Some(1),
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            treat_other_as: SurvivalOtherValuePolicy::Exclude,
            status_codes: Some(SurvivalStatusCodes { event: Some(bad), censored: None }),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
            display_metric: None,
        };
        assert!(AnalysisSpec::new("res-bad-km", "ds-1", AnalysisKind::Survival(bad_km)).is_err());
    }

    // 4. Collision detection covers numeric, case-insensitive text, and cross-type pairs.
    assert!(SurvivalStatusCode::Number(1.0).conflicts_with(&SurvivalStatusCode::Number(1.0)));
    assert!(SurvivalStatusCode::Text(String::from("Event")).conflicts_with(&SurvivalStatusCode::Text(String::from(" event "))));
    assert!(SurvivalStatusCode::Number(1.0).conflicts_with(&SurvivalStatusCode::Text(String::from("1.0"))));
    assert!(SurvivalStatusCode::Text(String::from("0")).conflicts_with(&SurvivalStatusCode::Number(-0.0)));
    assert!(!SurvivalStatusCode::Text(String::from("dead")).conflicts_with(&SurvivalStatusCode::Text(String::from("alive"))));
    assert!(!SurvivalStatusCode::Number(2.0).conflicts_with(&SurvivalStatusCode::Number(1.0)));
}
