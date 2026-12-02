//! Microplate grid builders & `plate_well_origins` lifecycle, tidy long-to-wide pivots,
//! archetype conversions, replicate-slot preservation, and cell/title-length budgets.

use std::error::Error;

use curvebook_doc::{
    BaselineOperation, Cell, CellCoord, ColumnDesignHint, ColumnEqualsFilter, ColumnTable, DataSheet, DerivedColumnFormula, DocError,
    ErrorPropagationMode, GroupedTable, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, MAX_TITLE_BYTES, MultipleVariablesTable,
    NormalizeAnchor, PlacementMode, PlateCellOrigin, SequenceProgression, SubcolumnMode, TableArchetype, TableKind, VariableRole, XColumnMode,
    XyTable,
};
use curvebook_transform::import::MAX_IMPORT_CELLS;
use curvebook_transform::{
    BaselineKind, ImportPipelineOptions, ImportSourcePayload, MathTransformOp, PlateGeometry, PlateGridBuildOptions, PlateKineticReducer,
    PlateMapTemplate, PlateSourceExtraction, PlateWellMatchMode, PlateWellRole, PruneMethod, RowSampleConfig, SelectRule, TargetArchetypeKind,
    TidyColumnMapping, TransformContext, TransformError, apply_import_link_pipeline, build_plate_template_from_grids, convert_datasheet_archetype,
    execute_math_op, execute_normalize, execute_prune, execute_remove_baseline_kind, execute_select_with_derived, execute_transpose,
    extract_plate_grid_from_datasheet, extract_plate_values_from_analyzable_sheet, extract_plate_x_grid_from_datasheet, map_plate_to_datasheet,
    map_plate_to_datasheet_with_origins, pivot_tidy_long_to_datasheet, preview_datasheet_conversion, random_sample_rows,
};

use crate::common::{
    as_col, as_contingency, as_grouped, as_mv, as_xy, assert_approx, assert_lossy_convert, empty, excl, excl_txt, grouped_sheet, mv_sheet,
    mv_sheet_inferred, mv_table, num, raw_sheet, sheet, str_rows, str_vec, txt, xy_3sub_clean, xy_single,
};

type TestResult = Result<(), Box<dyn Error>>;

fn empty_grid(rows: usize, cols: usize) -> Vec<Vec<String>> {
    vec![vec![String::new(); cols]; rows]
}

fn empty_x_grid(rows: usize, cols: usize) -> Vec<Vec<Option<f64>>> {
    vec![vec![None; cols]; rows]
}

fn make_origin_column_sheet() -> Result<DataSheet, Box<dyn Error>> {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4)?;
    col.data_sets[0].title = String::from("DrugA");
    col.data_sets[1].title = String::from("DrugB");
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64 * 10.0);
        col.data_sets[1].cells[r][0] = Cell::number((r + 1) as f64 * 100.0);
    }
    let mut sheet = DataSheet::new("orig-col", "Plate Col", TableArchetype::Column(col))?;
    sheet.plate_well_origins = vec![
        PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("A01") },
        PlateCellOrigin { coord: CellCoord::new(1, 0, 0), well: String::from("B01") },
        PlateCellOrigin { coord: CellCoord::new(2, 0, 0), well: String::from("G12") },
        PlateCellOrigin { coord: CellCoord::new(3, 0, 0), well: String::from("H12") },
        PlateCellOrigin { coord: CellCoord::new(0, 1, 0), well: String::from("A02") },
        PlateCellOrigin { coord: CellCoord::new(2, 1, 0), well: String::from("C02") },
    ];
    sheet.plate_well_origins.sort_by_key(|o| o.coord);
    sheet.set_excluded_with_reason(CellCoord::new(2, 0, 0), "outlier", "well G12 bubble", "")?;
    Ok(sheet)
}

#[test]
fn import_pipeline_row_match_filtering_drop_keep_numeric_and_oob() -> TestResult {
    // Delimited kinetic multi-channel payload with padded discriminator column at col 1 after col_window.
    let csv = "DropMe,Channel,Time,Signal\n\
               x, Ch1 ,0,10.0\n\
               x,Ch2,0,90.0\n\
               x,Ch1,10,20.0\n\
               x,Ch1,20,30.0\n\
               x,Ch2,10,80.0\n\
               x,Ch1,30,40.0";

    let mut target = DataSheet::new("dst-rm", "Filtered", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 1)?))?;
    let spec = ImportLinkSpec {
        source: LinkSource::Clipboard,
        filter: ImportFilterSpec {
            row_window: Some((1, 6)),
            col_window: Some((1, 3)),
            row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("  Ch1  "), drop_column: true }),
            decimate_every_k: Some(2),
            ..ImportFilterSpec::default()
        },
        placement: ImportPlacementSpec::default(),
    };
    let report = apply_import_link_pipeline(
        &mut target,
        &spec,
        ImportSourcePayload::DelimitedText { text: csv, delimiter: ',', decimal_separator: '.' },
        &ImportPipelineOptions::default(),
        None,
    )?;

    // 4 Ch1 rows kept, decimated by 2 -> rows at Time=0 and Time=20; discriminator dropped -> 2 cols.
    assert_eq!(report.rows_placed, 2);
    assert_eq!(report.cols_placed, 2);
    assert_eq!(target.cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number), Some(0.0));
    assert_eq!(target.cell(CellCoord::new(0, 1, 0)).and_then(Cell::active_number), Some(10.0));
    assert_eq!(target.cell(CellCoord::new(1, 0, 0)).and_then(Cell::active_number), Some(20.0));
    assert_eq!(target.cell(CellCoord::new(1, 1, 0)).and_then(Cell::active_number), Some(30.0));

    // Compact numeric matching + drop_column == false preserves column.
    let num_csv = "450,1.5\n520,2.5\n450,3.5";
    let mut num_target =
        DataSheet::new("dst-num", "NumMatch", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 1)?))?;
    let num_spec = ImportLinkSpec {
        source: LinkSource::Clipboard,
        filter: ImportFilterSpec {
            row_match: Some(ColumnEqualsFilter { column: 0, equals: String::from("450"), drop_column: false }),
            ..ImportFilterSpec::default()
        },
        placement: ImportPlacementSpec::default(),
    };
    let num_report = apply_import_link_pipeline(
        &mut num_target,
        &num_spec,
        ImportSourcePayload::DelimitedText { text: num_csv, delimiter: ',', decimal_separator: '.' },
        &ImportPipelineOptions::default(),
        None,
    )?;
    assert_eq!(num_report.rows_placed, 2);
    assert_eq!(num_report.cols_placed, 2);
    assert_eq!(num_target.cell(CellCoord::new(0, 0, 0)).and_then(Cell::active_number), Some(450.0));
    assert_eq!(num_target.cell(CellCoord::new(1, 1, 0)).and_then(Cell::active_number), Some(3.5));

    // Out-of-bounds column on non-empty grid returns TransformError::InvalidSpec.
    let oob_spec = ImportLinkSpec {
        source: LinkSource::Clipboard,
        filter: ImportFilterSpec { row_match: Some(ColumnEqualsFilter::new(5, "450")), ..ImportFilterSpec::default() },
        placement: ImportPlacementSpec::default(),
    };
    let err = apply_import_link_pipeline(
        &mut num_target,
        &oob_spec,
        ImportSourcePayload::DelimitedText { text: num_csv, delimiter: ',', decimal_separator: '.' },
        &ImportPipelineOptions::default(),
        None,
    );
    assert!(matches!(err, Err(TransformError::InvalidSpec { .. })));
    Ok(())
}

#[test]
fn build_plate_template_from_grids_validation_zero_based_replicates_and_literal_labels() -> TestResult {
    // 9x13 and 17x25 rejected with explicit header-exclusion hint.
    let grid_9x13 = empty_grid(9, 13);
    let err_9x13 = build_plate_template_from_grids(&grid_9x13, None, &PlateGridBuildOptions::default());
    let Err(TransformError::InvalidSpec { message: msg_9x13 }) = err_9x13 else {
        return Err("expected InvalidSpec for 9x13".into());
    };
    assert!(msg_9x13.contains("9x13") && msg_9x13.contains("header"), "unexpected 9x13 message: {msg_9x13}");

    let grid_17x25 = empty_grid(17, 25);
    let err_17x25 = build_plate_template_from_grids(&grid_17x25, None, &PlateGridBuildOptions::default());
    let Err(TransformError::InvalidSpec { message: msg_17x25 }) = err_17x25 else {
        return Err("expected InvalidSpec for 17x25".into());
    };
    assert!(msg_17x25.contains("17x25") && msg_17x25.contains("header"), "unexpected 17x25 message: {msg_17x25}");

    // 8x12 with literal labels, case-insensitive blanks/controls, empty excluded, zero-based replicates.
    let mut labels = empty_grid(8, 12);
    labels[0][0] = String::from("  BUFFER ");
    labels[0][1] = String::from("buffer");
    labels[0][2] = String::from(" Pos Ctrl ");
    // Literal label containing bracketed concentration syntax must NOT be inline-parsed.
    labels[1][0] = String::from("Compound [10 uM]");
    labels[1][1] = String::from("Compound [10 uM]");
    labels[2][0] = String::from("Compound [10 uM]");

    let opts_col = PlateGridBuildOptions {
        name: String::from("Screen 96"),
        x_title: String::from("LogConc"),
        blank_labels: vec![String::from("Buffer")],
        positive_control_labels: vec![String::from("pos ctrl")],
        target_kind: TargetArchetypeKind::Column,
    };
    let (tpl_col, warns_col) = build_plate_template_from_grids(&labels, None, &opts_col)?;
    assert_eq!(tpl_col.geometry, PlateGeometry::Wells96);
    assert!(warns_col.is_empty());
    assert_eq!(tpl_col.well(0, 0)?, &PlateWellRole::Blank);
    assert_eq!(tpl_col.well(0, 1)?, &PlateWellRole::Blank);
    assert_eq!(tpl_col.well(0, 2)?, &PlateWellRole::PositiveControl);
    assert_eq!(tpl_col.well(0, 3)?, &PlateWellRole::Excluded);
    assert_eq!(tpl_col.well(1, 0)?, &PlateWellRole::Treatment { group_name: String::from("Compound [10 uM]"), dilution_x: 0.0, replicate: 0 });
    assert_eq!(tpl_col.well(1, 1)?, &PlateWellRole::Treatment { group_name: String::from("Compound [10 uM]"), dilution_x: 0.0, replicate: 1 });
    assert_eq!(tpl_col.well(2, 0)?, &PlateWellRole::Treatment { group_name: String::from("Compound [10 uM]"), dilution_x: 0.0, replicate: 2 });

    // Omitting x_grid for Xy/Grouped emits non-blocking structural warning.
    let opts_xy = PlateGridBuildOptions { target_kind: TargetArchetypeKind::Xy, ..opts_col.clone() };
    let (_, warns_xy) = build_plate_template_from_grids(&labels, None, &opts_xy)?;
    assert!(!warns_xy.is_empty());

    // Supplying x_grid: Blank/PositiveControl/Excluded may have None; Treatment with None or NaN fails naming well + label.
    let mut x_grid = empty_x_grid(8, 12);
    x_grid[1][0] = Some(-6.0);
    x_grid[1][1] = Some(-6.0);
    x_grid[2][0] = None; // missing at C01!
    let err_missing_x = build_plate_template_from_grids(&labels, Some(&x_grid), &opts_xy);
    let Err(TransformError::InvalidInput { message: msg_missing }) = err_missing_x else {
        return Err("expected InvalidInput for missing x_grid on Treatment well".into());
    };
    assert!(msg_missing.contains("C01") && msg_missing.contains("Compound [10 uM]"), "unexpected msg: {msg_missing}");

    x_grid[2][0] = Some(f64::NAN);
    let err_nan_x = build_plate_template_from_grids(&labels, Some(&x_grid), &opts_xy);
    let Err(TransformError::InvalidInput { message: msg_nan }) = err_nan_x else {
        return Err("expected InvalidInput for NaN x_grid on Treatment well".into());
    };
    assert!(msg_nan.contains("C01") && msg_nan.contains("Compound [10 uM]"), "unexpected msg: {msg_nan}");

    x_grid[2][0] = Some(-7.0);
    let (tpl_with_x, warns_with_x) = build_plate_template_from_grids(&labels, Some(&x_grid), &opts_xy)?;
    assert!(warns_with_x.is_empty());
    assert_eq!(tpl_with_x.well(1, 0)?, &PlateWellRole::Treatment { group_name: String::from("Compound [10 uM]"), dilution_x: -6.0, replicate: 0 });
    assert_eq!(tpl_with_x.well(1, 1)?, &PlateWellRole::Treatment { group_name: String::from("Compound [10 uM]"), dilution_x: -6.0, replicate: 1 });
    assert_eq!(tpl_with_x.well(2, 0)?, &PlateWellRole::Treatment { group_name: String::from("Compound [10 uM]"), dilution_x: -7.0, replicate: 0 });

    // Geometry mismatch between 8x12 label_grid and 16x24 x_grid is rejected.
    let x_384 = empty_x_grid(16, 24);
    assert!(matches!(build_plate_template_from_grids(&labels, Some(&x_384), &opts_xy), Err(TransformError::InvalidSpec { .. })));

    // 384-well 16x24 grid succeeds cleanly.
    let mut labels_384 = empty_grid(16, 24);
    labels_384[15][23] = String::from("Lead-384");
    let (tpl_384, _) = build_plate_template_from_grids(&labels_384, None, &opts_col)?;
    assert_eq!(tpl_384.geometry, PlateGeometry::Wells384);
    assert_eq!(tpl_384.well(15, 23)?, &PlateWellRole::Treatment { group_name: String::from("Lead-384"), dilution_x: 0.0, replicate: 0 });
    Ok(())
}

#[test]
fn extract_plate_grid_from_datasheet_reads_data_cells_only_and_checks_geometry() -> TestResult {
    // 1. MultipleVariables 8x12 text layout sheet with non-empty column & row titles.
    let mut mv = MultipleVariablesTable::new(12, 8)?;
    for c in 0..12 {
        mv.variables[c].title = format!("ColHeader{}", c + 1);
    }
    mv.row_titles = (0..8).map(|r| format!("RowHeader{r}")).collect();
    mv.variables[0].cells[0] = Cell::text("Buffer");
    mv.variables[11].cells[7] = Cell::text("Compound-Z");
    let mv_sheet = DataSheet::new("layout-mv", "Layout", TableArchetype::MultipleVariables(mv))?;
    let (geom, grid) = extract_plate_grid_from_datasheet(&mv_sheet)?;
    assert_eq!(geom, PlateGeometry::Wells96);
    assert_eq!(grid.len(), 8);
    assert_eq!(grid[0].len(), 12);
    assert_eq!(grid[0][0], "Buffer");
    assert_eq!(grid[7][11], "Compound-Z");
    // Column & row titles must NOT leak into grid cells.
    assert!(!grid.iter().flatten().any(|s| s.contains("Header")));

    // 2. Numeric 8x12 imported as XY (1 X column + 11 Y columns = 12 data columns total).
    let mut xy = XyTable::new(SubcolumnMode::Single, 11, 8)?;
    xy.x_title = String::from("IgnoreTitle");
    for r in 0..8 {
        xy.x_cells[r][0] = Cell::number(-6.0 - (r as f64));
        for c in 0..11 {
            xy.data_sets[c].cells[r][0] = Cell::number(-6.0 - (r as f64) - 0.1 * ((c + 1) as f64));
        }
    }
    let xy_sheet = DataSheet::new("x-grid-xy", "X Grid", TableArchetype::Xy(xy))?;
    let (x_geom, x_grid) = extract_plate_x_grid_from_datasheet(&xy_sheet)?;
    assert_eq!(x_geom, PlateGeometry::Wells96);
    assert_approx(x_grid[0][0].ok_or("x[0][0]")?, -6.0, 1e-12);
    assert_approx(x_grid[7][11].ok_or("x[7][11]")?, -14.1, 1e-12);

    // 3. 9x13 sheet fails with explicit header-exclusion hint.
    let mv_9x13 = MultipleVariablesTable::new(13, 9)?;
    let sheet_9x13 = DataSheet::new("bad-9x13", "With Headers", TableArchetype::MultipleVariables(mv_9x13))?;
    let err_9x13 = extract_plate_grid_from_datasheet(&sheet_9x13);
    let Err(TransformError::InvalidSpec { message }) = err_9x13 else {
        return Err("expected InvalidSpec for 9x13 datasheet".into());
    };
    assert!(message.contains("9x13") && message.contains("header"), "unexpected message: {message}");
    Ok(())
}

#[test]
fn extract_plate_values_well_per_row_shuffled_missing_excluded_and_collisions() -> TestResult {
    // Simulated AreaUnderCurve analyzable_data MultipleVariables table:
    // shuffled wells, delimiter-prefixed IDs, missing G11, excluded B02, non-well row "Summary".
    let rows = vec![
        ("H12", Some(88.0), false),
        ("G12 - Drug B", Some(77.0), false),
        ("A01 - Sample X1", Some(10.0), false),
        ("A2_rep1", Some(12.0), false),
        ("B01:ch1", Some(21.0), false),
        ("B02", Some(999.0), true),   // excluded -> skipped -> None
        ("C01", None, false),         // unavailable -> None
        ("A100", Some(500.0), false), // NOT a valid 96-well ID -> ignored with warning
        ("Summary", Some(42.0), false),
    ];
    let mut mv = MultipleVariablesTable::new(3, rows.len())?;
    mv.variables[0].title = String::from("Series");
    mv.variables[1].title = String::from("Positive Area");
    mv.variables[2].title = String::from("Net Area");
    for (r, (series, val, excl_flag)) in rows.iter().enumerate() {
        mv.variables[0].cells[r] = Cell::text(*series);
        mv.variables[1].cells[r] = Cell::number(1.0);
        mv.variables[2].cells[r] = match (*val, *excl_flag) {
            (Some(v), true) => Cell::excluded_number(v),
            (Some(v), false) => Cell::number(v),
            (None, _) => Cell::empty(),
        };
    }
    let sheet = DataSheet::new("auc-data", "AUC Output", TableArchetype::MultipleVariables(mv))?;

    let extracted = extract_plate_values_from_analyzable_sheet(
        &sheet,
        PlateGeometry::Wells96,
        &PlateSourceExtraction::WellPerRow { value_column: String::from("  net area ") },
        PlateWellMatchMode::ByWellId,
    )?;
    assert_eq!(extracted.values.len(), 96);
    assert_eq!(extracted.values[PlateGeometry::Wells96.well_index(0, 0)?], Some(10.0)); // A01
    assert_eq!(extracted.values[PlateGeometry::Wells96.well_index(0, 1)?], Some(12.0)); // A02
    assert_eq!(extracted.values[PlateGeometry::Wells96.well_index(1, 0)?], Some(21.0)); // B01
    assert_eq!(extracted.values[PlateGeometry::Wells96.well_index(1, 1)?], None); // B02 excluded
    assert_eq!(extracted.values[PlateGeometry::Wells96.well_index(2, 0)?], None); // C01 empty
    assert_eq!(extracted.values[PlateGeometry::Wells96.well_index(0, 9)?], None); // A10 must NOT match A100
    assert_eq!(extracted.values[PlateGeometry::Wells96.well_index(6, 10)?], None); // G11 missing
    assert_eq!(extracted.values[PlateGeometry::Wells96.well_index(6, 11)?], Some(77.0)); // G12
    assert_eq!(extracted.values[PlateGeometry::Wells96.well_index(7, 11)?], Some(88.0)); // H12
    assert!(extracted.warnings.iter().any(|w| w.contains("missing")));
    assert!(extracted.warnings.iter().any(|w| w.contains("B02")));
    assert!(extracted.warnings.iter().any(|w| w.contains("A100")));

    // Duplicate well-ID collision ("A01" + "A1 - dup") fails cleanly.
    let mut dup_mv = MultipleVariablesTable::new(2, 2)?;
    dup_mv.variables[0].title = String::from("Well");
    dup_mv.variables[1].title = String::from("Net Area");
    dup_mv.variables[0].cells[0] = Cell::text("A01");
    dup_mv.variables[1].cells[0] = Cell::number(1.0);
    dup_mv.variables[0].cells[1] = Cell::text("A1 - dup");
    dup_mv.variables[1].cells[1] = Cell::number(2.0);
    let dup_sheet = DataSheet::new("dup-mv", "Dup", TableArchetype::MultipleVariables(dup_mv))?;
    let dup_err = extract_plate_values_from_analyzable_sheet(
        &dup_sheet,
        PlateGeometry::Wells96,
        &PlateSourceExtraction::WellPerRow { value_column: String::from("Net Area") },
        PlateWellMatchMode::ByWellId,
    );
    let Err(TransformError::InvalidInput { message }) = dup_err else {
        return Err("expected duplicate well collision error".into());
    };
    assert!(message.contains("A01"), "unexpected duplicate error: {message}");

    // Column sheet WellPerRow using row_titles + dataset title, and Positional mode.
    let mut col_tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?;
    col_tbl.data_sets[0].title = String::from("Signal");
    col_tbl.row_titles = vec![String::from("H12"), String::from("A01")];
    col_tbl.data_sets[0].cells[0][0] = Cell::number(55.0);
    col_tbl.data_sets[0].cells[1][0] = Cell::number(11.0);
    let col_sheet = DataSheet::new("col-wpr", "ColWpr", TableArchetype::Column(col_tbl))?;

    let by_id = extract_plate_values_from_analyzable_sheet(
        &col_sheet,
        PlateGeometry::Wells96,
        &PlateSourceExtraction::WellPerRow { value_column: String::from("signal") },
        PlateWellMatchMode::ByWellId,
    )?;
    assert_eq!(by_id.values[95], Some(55.0));
    assert_eq!(by_id.values[0], Some(11.0));

    let pos = extract_plate_values_from_analyzable_sheet(
        &col_sheet,
        PlateGeometry::Wells96,
        &PlateSourceExtraction::WellPerRow { value_column: String::from("Signal") },
        PlateWellMatchMode::Positional,
    )?;
    assert_eq!(pos.values[0], Some(55.0));
    assert_eq!(pos.values[1], Some(11.0));
    Ok(())
}

#[test]
fn extract_plate_values_well_per_column_kinetic_reducers_skip_excluded_cells() -> TestResult {
    // Kinetic XY sheet with times 0, 10, 20, 30, 40 and shuffled well columns + excluded artifacts.
    let mut xy = XyTable::new(SubcolumnMode::Single, 4, 5)?;
    let times = [0.0, 10.0, 20.0, 30.0, 40.0];
    for (r, &t) in times.iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(t);
    }
    xy.data_sets[0].title = String::from("H12");
    xy.data_sets[0].cells = vec![
        vec![Cell::number(10.0)],
        vec![Cell::number(20.0)],
        vec![Cell::excluded_number(999_999.0)], // excluded spike must be skipped by Mean, Max, RowIndex
        vec![Cell::number(40.0)],
        vec![Cell::excluded_number(-500.0)], // excluded trough must be skipped by Min
    ];
    xy.data_sets[1].title = String::from("A01 - Agonist");
    xy.data_sets[1].cells =
        vec![vec![Cell::number(5.0)], vec![Cell::number(15.0)], vec![Cell::number(25.0)], vec![Cell::number(35.0)], vec![Cell::number(45.0)]];
    xy.data_sets[2].title = String::from("G12_rep");
    xy.data_sets[2].cells =
        vec![vec![Cell::number(2.0)], vec![Cell::number(4.0)], vec![Cell::number(6.0)], vec![Cell::number(8.0)], vec![Cell::number(10.0)]];
    xy.data_sets[3].title = String::from("ReferenceMean"); // non-well column -> ignored with warning
    xy.data_sets[3].cells = vec![vec![Cell::number(1.0)]; 5];

    let sheet = DataSheet::new("kin-xy", "Kinetic", TableArchetype::Xy(xy))?;

    // XWindowMean [10.0, 30.0]: H12 averages (20 + 40) / 2 = 30.0 (row 2 excluded); A01 averages (15 + 25 + 35) / 3 = 25.0.
    let win = extract_plate_values_from_analyzable_sheet(
        &sheet,
        PlateGeometry::Wells96,
        &PlateSourceExtraction::WellPerColumn { reducer: PlateKineticReducer::XWindowMean { x_min: 10.0, x_max: 30.0 } },
        PlateWellMatchMode::ByWellId,
    )?;
    assert_approx(win.values[95].ok_or("H12")?, 30.0, 1e-12);
    assert_approx(win.values[0].ok_or("A01")?, 25.0, 1e-12);
    assert_approx(win.values[83].ok_or("G12")?, 6.0, 1e-12);
    assert_eq!(win.values[82], None); // G11 missing

    // RowIndex(2): H12 excluded -> None; A01 -> 25.0.
    let row2 = extract_plate_values_from_analyzable_sheet(
        &sheet,
        PlateGeometry::Wells96,
        &PlateSourceExtraction::WellPerColumn { reducer: PlateKineticReducer::RowIndex(2) },
        PlateWellMatchMode::ByWellId,
    )?;
    assert_eq!(row2.values[95], None);
    assert_eq!(row2.values[0], Some(25.0));

    // Min & Max skip excluded cells.
    let mins = extract_plate_values_from_analyzable_sheet(
        &sheet,
        PlateGeometry::Wells96,
        &PlateSourceExtraction::WellPerColumn { reducer: PlateKineticReducer::Min },
        PlateWellMatchMode::ByWellId,
    )?;
    assert_eq!(mins.values[95], Some(10.0));
    assert_eq!(mins.values[0], Some(5.0));

    let maxs = extract_plate_values_from_analyzable_sheet(
        &sheet,
        PlateGeometry::Wells96,
        &PlateSourceExtraction::WellPerColumn { reducer: PlateKineticReducer::Max },
        PlateWellMatchMode::ByWellId,
    )?;
    assert_eq!(maxs.values[95], Some(40.0));
    assert_eq!(maxs.values[0], Some(45.0));

    // Invalid XWindowMean bounds and XWindowMean on Column table rejected cleanly.
    assert!(matches!(
        extract_plate_values_from_analyzable_sheet(
            &sheet,
            PlateGeometry::Wells96,
            &PlateSourceExtraction::WellPerColumn { reducer: PlateKineticReducer::XWindowMean { x_min: 30.0, x_max: 10.0 } },
            PlateWellMatchMode::ByWellId,
        ),
        Err(TransformError::InvalidSpec { .. })
    ));
    let mut col_tbl = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?;
    col_tbl.data_sets[0].title = String::from("A01");
    col_tbl.data_sets[0].cells[0][0] = Cell::number(3.0);
    col_tbl.data_sets[0].cells[1][0] = Cell::number(9.0);
    let col_sheet = DataSheet::new("col-kin", "ColKin", TableArchetype::Column(col_tbl))?;
    assert!(matches!(
        extract_plate_values_from_analyzable_sheet(
            &col_sheet,
            PlateGeometry::Wells96,
            &PlateSourceExtraction::WellPerColumn { reducer: PlateKineticReducer::XWindowMean { x_min: 0.0, x_max: 10.0 } },
            PlateWellMatchMode::ByWellId,
        ),
        Err(TransformError::IncompatibleTable { .. })
    ));
    let col_max = extract_plate_values_from_analyzable_sheet(
        &col_sheet,
        PlateGeometry::Wells96,
        &PlateSourceExtraction::WellPerColumn { reducer: PlateKineticReducer::Max },
        PlateWellMatchMode::ByWellId,
    )?;
    assert_eq!(col_max.values[0], Some(9.0));
    Ok(())
}

#[test]
fn plate_map_populates_origins_and_well_cell_map_across_all_four_archetypes() -> TestResult {
    let mut tpl = PlateMapTemplate::new("CRC Plate", PlateGeometry::Wells96, "LogConc")?;
    let mut vals = vec![None; 96];

    // Blank at A01, PositiveControl at A02, Excluded with value at A07, Excluded empty at A08.
    tpl.set_well(0, 0, PlateWellRole::Blank)?;
    vals[PlateGeometry::Wells96.well_index(0, 0)?] = Some(10.0);
    tpl.set_well(0, 1, PlateWellRole::PositiveControl)?;
    vals[PlateGeometry::Wells96.well_index(0, 1)?] = Some(200.0);
    tpl.set_well(0, 6, PlateWellRole::Excluded)?;
    vals[PlateGeometry::Wells96.well_index(0, 6)?] = Some(999.0);
    tpl.set_well(0, 7, PlateWellRole::Excluded)?;
    vals[PlateGeometry::Wells96.well_index(0, 7)?] = None;

    // Treatment arm "Agonist": G11 missing (None), G12 populated (rep 1 at x=-6), H12 populated (rep 0 at x=-7).
    tpl.set_well(6, 10, PlateWellRole::Treatment { group_name: String::from("Agonist"), dilution_x: -6.0, replicate: 0 })?;
    vals[PlateGeometry::Wells96.well_index(6, 10)?] = None; // G11 missing!
    tpl.set_well(6, 11, PlateWellRole::Treatment { group_name: String::from("Agonist"), dilution_x: -6.0, replicate: 1 })?;
    vals[PlateGeometry::Wells96.well_index(6, 11)?] = Some(120.0);
    tpl.set_well(7, 11, PlateWellRole::Treatment { group_name: String::from("Agonist"), dilution_x: -7.0, replicate: 0 })?;
    vals[PlateGeometry::Wells96.well_index(7, 11)?] = Some(80.0);

    // 1. XY: rows sorted ascending by X (-7 at row 0, -6 at row 1); G12 at (1, 0, 1), H12 at (0, 0, 0).
    let xy_out = map_plate_to_datasheet_with_origins("XY", PlateGeometry::Wells96, &vals, &tpl, TargetArchetypeKind::Xy, false)?;
    assert_eq!(xy_out.sheet.plate_well_origin(CellCoord::new(0, 0, 0)), Some("H12"));
    assert_eq!(xy_out.sheet.plate_well_origin(CellCoord::new(1, 0, 1)), Some("G12"));
    assert_eq!(xy_out.sheet.plate_well_origin(CellCoord::new(1, 0, 0)), None); // G11 missing
    assert_eq!(xy_out.well_cell_map.len(), 2);
    xy_out.sheet.validate()?;

    // 2. Grouped: same treatment grid layout as XY.
    let grp_out = map_plate_to_datasheet_with_origins("Grouped", PlateGeometry::Wells96, &vals, &tpl, TargetArchetypeKind::Grouped, false)?;
    assert_eq!(grp_out.sheet.plate_well_origin(CellCoord::new(0, 0, 0)), Some("H12"));
    assert_eq!(grp_out.sheet.plate_well_origin(CellCoord::new(1, 0, 1)), Some("G12"));
    grp_out.sheet.validate()?;

    // 3. Column (subtract_blank_mean = false): Agonist (col 0: H12, G12), Positive Control (col 1: A02), Blank (col 2: A01), Excluded (col 3: A07).
    let col_out = map_plate_to_datasheet_with_origins("Col", PlateGeometry::Wells96, &vals, &tpl, TargetArchetypeKind::Column, false)?;
    assert_eq!(col_out.sheet.plate_well_origin(CellCoord::new(0, 0, 0)), Some("H12"));
    assert_eq!(col_out.sheet.plate_well_origin(CellCoord::new(1, 0, 0)), Some("G12"));
    assert_eq!(col_out.sheet.plate_well_origin(CellCoord::new(0, 1, 0)), Some("A02"));
    assert_eq!(col_out.sheet.plate_well_origin(CellCoord::new(0, 2, 0)), Some("A01"));
    assert_eq!(col_out.sheet.plate_well_origin(CellCoord::new(0, 3, 0)), Some("A07"));
    assert_eq!(col_out.well_cell_map.len(), 5);
    col_out.sheet.validate()?;

    // 4. MultipleVariables: Value column col=7 carries origins for every populated/excluded-with-value well (not empty wells).
    let mv_out = map_plate_to_datasheet_with_origins("MV", PlateGeometry::Wells96, &vals, &tpl, TargetArchetypeKind::MultipleVariables, false)?;
    assert_eq!(mv_out.sheet.plate_well_origin(CellCoord::new(0, 7, 0)), Some("A01"));
    assert_eq!(mv_out.sheet.plate_well_origin(CellCoord::new(1, 7, 0)), Some("A02"));
    assert_eq!(mv_out.sheet.plate_well_origin(CellCoord::new(6, 7, 0)), Some("A07"));
    assert_eq!(mv_out.sheet.plate_well_origin(CellCoord::new(7, 7, 0)), None); // A08 empty
    assert_eq!(mv_out.sheet.plate_well_origin(CellCoord::new(82, 7, 0)), None); // G11 empty
    assert_eq!(mv_out.sheet.plate_well_origin(CellCoord::new(83, 7, 0)), Some("G12"));
    assert_eq!(mv_out.sheet.plate_well_origin(CellCoord::new(95, 7, 0)), Some("H12"));
    assert_eq!(mv_out.well_cell_map.len(), 5);
    mv_out.sheet.validate()?;
    Ok(())
}

#[test]
fn plate_well_origins_lifecycle_import_exclude_and_convert() -> TestResult {
    let sheet = make_origin_column_sheet()?;
    // Excluding G12 preserves its plate well origin.
    assert_eq!(sheet.plate_well_origin(CellCoord::new(2, 0, 0)), Some("G12"));

    // PlacementMode::InsertRows at row 1 (inserts 2 rows): row 0 stays at 0, row 2 (G12) shifts to row 4.
    let mut inserted = sheet.clone();
    let insert_spec = ImportLinkSpec {
        source: LinkSource::Clipboard,
        filter: ImportFilterSpec::default(),
        placement: ImportPlacementSpec { mode: PlacementMode::InsertRows, anchor: CellCoord::new(1, 0, 0), ..ImportPlacementSpec::default() },
    };
    apply_import_link_pipeline(
        &mut inserted,
        &insert_spec,
        ImportSourcePayload::DelimitedText { text: "1,2\n3,4", delimiter: ',', decimal_separator: '.' },
        &ImportPipelineOptions::default(),
        None,
    )?;
    assert_eq!(inserted.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A01"));
    assert_eq!(inserted.plate_well_origin(CellCoord::new(1, 0, 0)), None);
    assert_eq!(inserted.plate_well_origin(CellCoord::new(3, 0, 0)), Some("B01"));
    assert_eq!(inserted.plate_well_origin(CellCoord::new(4, 0, 0)), Some("G12"));
    assert_eq!(inserted.plate_well_origin(CellCoord::new(5, 0, 0)), Some("H12"));
    assert_eq!(inserted.plate_well_origin(CellCoord::new(4, 1, 0)), Some("C02"));
    inserted.validate()?;

    // PlacementMode::Overwrite removes overwritten origin while preserving untouched origins.
    let mut overwritten = sheet.clone();
    let ov_spec = ImportLinkSpec {
        source: LinkSource::Clipboard,
        filter: ImportFilterSpec::default(),
        placement: ImportPlacementSpec { mode: PlacementMode::Overwrite, anchor: CellCoord::new(0, 0, 0), ..ImportPlacementSpec::default() },
    };
    apply_import_link_pipeline(
        &mut overwritten,
        &ov_spec,
        ImportSourcePayload::DelimitedText { text: "999", delimiter: ',', decimal_separator: '.' },
        &ImportPipelineOptions::default(),
        None,
    )?;
    assert_eq!(overwritten.plate_well_origin(CellCoord::new(0, 0, 0)), None);
    assert_eq!(overwritten.plate_well_origin(CellCoord::new(2, 0, 0)), Some("G12"));
    overwritten.validate()?;

    // convert_datasheet_archetype: Column -> Grouped preserves all origins; Column -> Xy drops col 0 cleanly without inflating lossy.
    let (as_grouped, grp_prev) = convert_datasheet_archetype(&sheet, TargetArchetypeKind::Grouped, false)?;
    assert!(!grp_prev.lossy);
    assert_eq!(as_grouped.plate_well_origin(CellCoord::new(2, 0, 0)), Some("G12"));
    assert_eq!(as_grouped.plate_well_origin(CellCoord::new(2, 1, 0)), Some("C02"));
    as_grouped.validate()?;

    let mut clean_col_sheet = sheet.clone();
    clean_col_sheet.set_excluded(CellCoord::new(2, 0, 0), false)?;
    let (as_xy, xy_prev) = convert_datasheet_archetype(&clean_col_sheet, TargetArchetypeKind::Xy, false)?;
    assert!(!xy_prev.lossy, "unmapped plate_well_origins on col 0 moved to X must not inflate dropped_notes/lossy");
    assert_eq!(as_xy.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A02"));
    assert_eq!(as_xy.plate_well_origin(CellCoord::new(2, 0, 0)), Some("C02"));
    assert_eq!(as_xy.plate_well_origins.len(), 2);
    as_xy.validate()?;
    Ok(())
}

#[test]
fn plate_well_origins_lifecycle_transpose_prune_select_and_sample() -> TestResult {
    let sheet = make_origin_column_sheet()?;
    let mut clean_col_sheet = sheet.clone();
    clean_col_sheet.set_excluded(CellCoord::new(2, 0, 0), false)?;
    let (as_xy, _) = convert_datasheet_archetype(&clean_col_sheet, TargetArchetypeKind::Xy, false)?;
    let ctx = TransformContext::default();

    // Transpose: Column (row=2, col=0) -> (row=0, col=2), plus XY RawReplicates(2) transpose.
    let tx = execute_transpose(&sheet, true, &ctx)?;
    assert_eq!(tx.data_sheet.plate_well_origin(CellCoord::new(0, 2, 0)), Some("G12"));
    assert_eq!(tx.data_sheet.plate_well_origin(CellCoord::new(1, 2, 0)), Some("C02"));
    tx.data_sheet.validate()?;

    let mut xy_rep = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 2)?;
    xy_rep.x_cells[0][0] = Cell::number(1.0);
    xy_rep.x_cells[1][0] = Cell::number(2.0);
    xy_rep.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(11.0)];
    xy_rep.data_sets[0].cells[1] = vec![Cell::number(20.0), Cell::number(21.0)];
    let mut xy_rep_sheet = DataSheet::new("xy-rep", "XY Rep", TableArchetype::Xy(xy_rep))?;
    xy_rep_sheet.plate_well_origins = vec![
        PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("A01") },
        PlateCellOrigin { coord: CellCoord::new(0, 0, 1), well: String::from("A02") },
        PlateCellOrigin { coord: CellCoord::new(1, 0, 1), well: String::from("B02") },
    ];
    let tx_xy_rep = execute_transpose(&xy_rep_sheet, true, &ctx)?;
    assert_eq!(tx_xy_rep.data_sheet.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A01"));
    assert_eq!(tx_xy_rep.data_sheet.plate_well_origin(CellCoord::new(1, 0, 0)), Some("A02"));
    assert_eq!(tx_xy_rep.data_sheet.plate_well_origin(CellCoord::new(1, 1, 0)), Some("B02"));
    tx_xy_rep.data_sheet.validate()?;

    // Prune: EveryNth(2), LogarithmicSpacing, MinMaxBins remap; AverageBins(2) clears origins.
    let nth = execute_prune(&sheet, PruneMethod::EveryNth(2), &ctx)?;
    assert_eq!(nth.data_sheet.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A01"));
    assert_eq!(nth.data_sheet.plate_well_origin(CellCoord::new(1, 0, 0)), Some("G12"));
    assert_eq!(nth.data_sheet.plate_well_origin(CellCoord::new(1, 1, 0)), Some("C02"));
    assert_eq!(nth.data_sheet.plate_well_origin(CellCoord::new(0, 1, 0)), Some("A02"));
    nth.data_sheet.validate()?;

    let log_pruned = execute_prune(&as_xy, PruneMethod::LogarithmicSpacing { target_points: 2 }, &ctx)?;
    assert_eq!(log_pruned.data_sheet.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A02"));
    log_pruned.data_sheet.validate()?;

    let minmax_pruned = execute_prune(&sheet, PruneMethod::MinMaxBins(2), &ctx)?;
    assert_eq!(minmax_pruned.data_sheet.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A01"));
    minmax_pruned.data_sheet.validate()?;

    let avg = execute_prune(&sheet, PruneMethod::AverageBins(2), &ctx)?;
    assert!(avg.data_sheet.plate_well_origins.is_empty(), "AverageBins must clear plate_well_origins");
    avg.data_sheet.validate()?;

    // SelectAndTransform: row/col subset + new/overwritten derived column + cross-archetype projection.
    let sel_ctx = TransformContext { selected_data_sets: vec![1, 0], ..TransformContext::default() };
    let sel = execute_select_with_derived(
        &sheet,
        &[SelectRule::RowRange(1, 3)],
        &[DerivedColumnFormula { title: String::from("Calc"), formula: String::from("[DrugA] * 2") }],
        TableKind::Column,
        &sel_ctx,
    )?;
    assert_eq!(sel.data_sheet.plate_well_origin(CellCoord::new(1, 0, 0)), Some("C02"));
    assert_eq!(sel.data_sheet.plate_well_origin(CellCoord::new(1, 1, 0)), Some("G12"));
    assert_eq!(sel.data_sheet.plate_well_origin(CellCoord::new(1, 2, 0)), None);
    sel.data_sheet.validate()?;

    let col_to_xy_sel = execute_select_with_derived(&sheet, &[], &[], TableKind::Xy, &ctx)?;
    assert_eq!(col_to_xy_sel.data_sheet.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A02"));
    assert_eq!(col_to_xy_sel.data_sheet.plate_well_origin(CellCoord::new(2, 0, 0)), Some("C02"));
    assert_eq!(col_to_xy_sel.data_sheet.plate_well_origins.len(), 2);
    col_to_xy_sel.data_sheet.validate()?;

    let xy_to_col_sel = execute_select_with_derived(&as_xy, &[], &[], TableKind::Column, &ctx)?;
    assert_eq!(xy_to_col_sel.data_sheet.plate_well_origin(CellCoord::new(0, 1, 0)), Some("A02"));
    assert_eq!(xy_to_col_sel.data_sheet.plate_well_origin(CellCoord::new(2, 1, 0)), Some("C02"));
    xy_to_col_sel.data_sheet.validate()?;

    let overwrite_derived = execute_select_with_derived(
        &sheet,
        &[],
        &[DerivedColumnFormula { title: String::from("DrugA"), formula: String::from("[DrugA] + 1") }],
        TableKind::Column,
        &ctx,
    )?;
    assert_eq!(overwrite_derived.data_sheet.plate_well_origin(CellCoord::new(2, 0, 0)), None);
    assert_eq!(overwrite_derived.data_sheet.plate_well_origin(CellCoord::new(2, 1, 0)), Some("C02"));
    overwrite_derived.data_sheet.validate()?;

    // RandomSample remaps kept row origins accurately.
    let sampled = random_sample_rows(
        &sheet,
        &RowSampleConfig { seed: 42, sample_size: 2, stratify_column: None, proportional_allocation: false, output_id: None, output_title: None },
    )?;
    assert!(!sampled.plate_well_origins.is_empty());
    assert!(sampled.plate_well_origins.iter().all(|o| o.coord.row < 2));
    sampled.validate()?;
    Ok(())
}

#[test]
fn plate_well_origins_lifecycle_math_normalize_and_baseline_error_swap() -> TestResult {
    let ctx = TransformContext::default();
    let mut err_grp = GroupedTable::new(SubcolumnMode::UpperLowerLimits, 1, 2)?;
    err_grp.data_sets[0].title = String::from("Limits");
    err_grp.data_sets[0].cells[0] = vec![Cell::number(10.0), Cell::number(8.0), Cell::number(12.0)];
    err_grp.data_sets[0].cells[1] = vec![Cell::number(-5.0), Cell::number(-7.0), Cell::number(-3.0)];
    let mut err_sheet = DataSheet::new("err-grp", "ErrBounds", TableArchetype::Grouped(err_grp))?;
    err_sheet.plate_well_origins = vec![
        PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("A01") },
        PlateCellOrigin { coord: CellCoord::new(0, 0, 1), well: String::from("A02") },
        PlateCellOrigin { coord: CellCoord::new(0, 0, 2), well: String::from("A03") },
        PlateCellOrigin { coord: CellCoord::new(1, 0, 0), well: String::from("B01") },
    ];

    // Negating flips lower (8 -> -8) and upper (12 -> -12), swapping subcol 1 <-> 2.
    let neg_math = execute_math_op(&err_sheet, &MathTransformOp::MultiplyByConstant(-1.0), ErrorPropagationMode::ReplicateEndpoints, &ctx)?;
    assert_eq!(neg_math.data_sheet.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A01"));
    assert_eq!(neg_math.data_sheet.plate_well_origin(CellCoord::new(0, 0, 1)), Some("A03"));
    assert_eq!(neg_math.data_sheet.plate_well_origin(CellCoord::new(0, 0, 2)), Some("A02"));
    neg_math.data_sheet.validate()?;

    // Ln on row 1 (-5.0) blanks cell -> origin for B01 pruned, while A01..A03 preserved.
    let ln_math = execute_math_op(&err_sheet, &MathTransformOp::Ln, ErrorPropagationMode::ReplicateEndpoints, &ctx)?;
    assert_eq!(ln_math.data_sheet.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A01"));
    assert_eq!(ln_math.data_sheet.plate_well_origin(CellCoord::new(1, 0, 0)), None);
    ln_math.data_sheet.validate()?;

    // Decreasing Normalize (zero=100, hundred=0) reverses bounds -> swaps subcol 1 <-> 2 origins.
    let norm = execute_normalize(&err_sheet, &NormalizeAnchor::FixedValue(100.0), &NormalizeAnchor::FixedValue(0.0), true, false, &ctx)?;
    assert_eq!(norm.data_sheet.plate_well_origin(CellCoord::new(0, 0, 1)), Some("A03"));
    assert_eq!(norm.data_sheet.plate_well_origin(CellCoord::new(0, 0, 2)), Some("A02"));
    norm.data_sheet.validate()?;

    // RemoveBaseline Ratio with negative constant baseline (-2.0) reverses bounds -> swaps subcol 1 <-> 2 origins.
    let base = execute_remove_baseline_kind(&err_sheet, &BaselineKind::Constant(-2.0), BaselineOperation::Ratio, &ctx)?;
    assert_eq!(base.data_sheet.plate_well_origin(CellCoord::new(0, 0, 1)), Some("A03"));
    assert_eq!(base.data_sheet.plate_well_origin(CellCoord::new(0, 0, 2)), Some("A02"));
    base.data_sheet.validate()?;
    Ok(())
}

#[test]
fn r2_s04_02_mv_to_column_and_grouped_respect_excluded() {
    let s = mv_sheet("mv1", &[("Group", &[txt("Ctrl"), excl_txt("Ctrl"), txt("Drug")]), ("Value", &[num(10.0), num(99.0), num(20.0)])]);
    for target in [TargetArchetypeKind::Column, TargetArchetypeKind::Grouped] {
        let (converted, prev) = assert_lossy_convert(&s, target);
        assert_eq!(prev.dropped_cells, 2, "{target:?}: {prev:?}");
        match &converted.archetype {
            TableArchetype::Column(col) => {
                assert_eq!((col.data_sets.len(), col.active_column_values(0), col.active_column_values(1)), (2, vec![10.0], vec![20.0]));
            }
            TableArchetype::Grouped(grp) => {
                let active: Vec<f64> = grp.data_sets.iter().flat_map(|ds| ds.cells.iter().flatten().filter_map(Cell::active_number)).collect();
                assert_eq!(active, vec![10.0, 20.0]);
            }
            other => panic!("unexpected archetype {other:?}"),
        }
    }
}

#[test]
fn r2_s04_02_mv_two_way_and_xy_respect_excluded_and_negative_zero() {
    let sheet_two = mv_sheet(
        "mv2",
        &[
            ("Dose", &[txt("1mg"), txt("1mg"), txt("2mg")]),
            ("Arm", &[txt("A"), excl_txt("A"), txt("B")]),
            ("Response", &[num(5.0), num(99.0), num(8.0)]),
        ],
    );
    let (grp_two, _) = assert_lossy_convert(&sheet_two, TargetArchetypeKind::Grouped);
    let active_two: Vec<f64> =
        as_grouped(&grp_two).data_sets.iter().flat_map(|ds| ds.cells.iter().flatten().filter_map(Cell::active_number)).collect();
    assert_eq!(active_two, vec![5.0, 8.0]);

    let sheet_xy = mv_sheet(
        "mv_xy",
        &[("X", &[num(1.0), num(1.0), num(-0.0)]), ("Series", &[txt("S1"), excl_txt("S1"), txt("S1")]), ("Y", &[num(10.0), num(99.0), num(15.0)])],
    );
    let (xy_out, _) = assert_lossy_convert(&sheet_xy, TargetArchetypeKind::Xy);
    assert_eq!(as_xy(&xy_out).active_xy_pairs(0), vec![(0.0, 15.0), (1.0, 10.0)]);
}

#[test]
fn r2_s04_03_long_to_xy_x_exclusion_isolated_per_observation() {
    let s = mv_sheet(
        "mv_x_ex",
        &[
            ("Dose", &[excl(10.0), num(10.0), excl(20.0), excl(20.0)]),
            ("Compound", &[txt("CompoundA"), txt("CompoundB"), txt("CompoundA"), txt("CompoundB")]),
            ("Response", &[num(50.0), num(85.0), num(40.0), num(60.0)]),
        ],
    );
    let (xy_sheet, preview) = convert_datasheet_archetype(&s, TargetArchetypeKind::Xy, false).unwrap();
    assert!(!preview.lossy);

    let headers = str_vec(&["X", "Group", "Value"]);
    let rows = str_rows(&[&["*10", "CompoundA", "50"], &["10", "CompoundB", "85"], &["*20", "CompoundA", "40"], &["*20", "CompoundB", "60"]]);
    let mapping = TidyColumnMapping { x_col: Some(0), group_col: 1, replicate_col: None, value_col: 2, excluded_col: None };
    let tidy_xy = pivot_tidy_long_to_datasheet("Tidy X Ex", &headers, &rows, &mapping, TargetArchetypeKind::Xy, '.').unwrap();

    for (label, out_sheet) in [("MV->XY", &xy_sheet), ("Tidy->XY", &tidy_xy)] {
        let xy = as_xy(out_sheet);
        assert!(!xy.x_cells[0][0].excluded && xy.x_cells[1][0].excluded, "{label} X exclusions");
        assert!(xy.data_sets[0].cells[0][0].excluded && !xy.data_sets[1].cells[0][0].excluded, "{label} Y exclusions");
        assert_eq!(xy.active_xy_pairs(0), vec![], "{label} series 0");
        assert_eq!(xy.active_xy_pairs(1), vec![(10.0, 85.0)], "{label} series 1");
    }
}

#[test]
fn r2_s04_04_grouped_mv_roundtrip_roles_and_row_numeric_spacing() {
    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::RawReplicates(2), 2, 3).unwrap();
    xy.data_sets[0].title = String::new();
    xy.data_sets[1].title = String::from("Treated");
    for (r, x) in [1.0, 10.0, 100.0].into_iter().enumerate() {
        xy.set_x_cell(r, num(x)).unwrap();
        xy.data_sets[0].cells[r] = vec![num(10.0 + x), num(11.0 + x)];
        xy.data_sets[1].cells[r] = vec![num(20.0 + x), num(21.0 + x)];
    }
    let (grp_sheet, p1) = convert_datasheet_archetype(&sheet("xy_src", TableArchetype::Xy(xy)), TargetArchetypeKind::Grouped, false).unwrap();
    let (mv_sheet, p2) = convert_datasheet_archetype(&grp_sheet, TargetArchetypeKind::MultipleVariables, false).unwrap();
    assert!(!p1.lossy && !p2.lossy);

    let mv = as_mv(&mv_sheet);
    assert_eq!(
        (mv.variables[0].role, mv.variables[0].role_inferred, mv.variables[1].role, mv.variables[1].role_inferred),
        (VariableRole::Categorical, false, VariableRole::Categorical, false)
    );
    assert!(mv.variables[1].cells.iter().any(|c| c.active_text() == Some("A")));

    let (grp_rt, p3) = convert_datasheet_archetype(&mv_sheet, TargetArchetypeKind::Grouped, false).unwrap();
    assert!(!p3.lossy);
    assert_eq!(as_grouped(&grp_rt).row_numeric_spacing, Some(vec![Some(1.0), Some(10.0), Some(100.0)]));

    let (xy_rt, p4) = convert_datasheet_archetype(&grp_rt, TargetArchetypeKind::Xy, false).unwrap();
    assert!(!p4.lossy);
    let xrt = as_xy(&xy_rt);
    assert_eq!(xrt.active_xy_pairs(0), vec![(1.0, 11.0), (1.0, 12.0), (10.0, 20.0), (10.0, 21.0), (100.0, 110.0), (100.0, 111.0)]);
    assert_eq!(xrt.active_xy_pairs(1), vec![(1.0, 21.0), (1.0, 22.0), (10.0, 30.0), (10.0, 31.0), (100.0, 120.0), (100.0, 121.0)]);
}

#[test]
fn r2_s04_05_presummarized_conversions_lossy_and_valid_schema() {
    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::MeanSemN, 1, 2).unwrap();
    col.data_sets[0].title = String::from("Drug");
    col.data_sets[0].cells = vec![vec![num(12.0), num(0.8), num(6.0)], vec![num(18.0), num(1.2), num(6.0)]];
    let col_sheet = sheet("col_sem", TableArchetype::Column(col));

    let (mv_col, col_prev) = assert_lossy_convert(&col_sheet, TargetArchetypeKind::MultipleVariables);
    assert!(!col_prev.warnings.is_empty());
    let mvc = as_mv(&mv_col);
    assert_eq!(mvc.variables.len(), 3);
    assert_eq!((0..3).map(|c| mvc.variables[c].cells[0].active_number()).collect::<Vec<_>>(), vec![Some(12.0), Some(0.8), Some(6.0)]);

    let xy_sheet = xy_3sub_clean(
        "xy_sem",
        SubcolumnMode::MeanSemN,
        &[1.0, 2.0],
        &[
            ("A", &[[Some(10.0), Some(0.5), Some(3.0)], [Some(20.0), Some(1.0), Some(3.0)]]),
            ("B", &[[Some(30.0), Some(1.5), Some(4.0)], [Some(40.0), Some(2.0), Some(4.0)]]),
        ],
    );
    let _ = assert_lossy_convert(&xy_sheet, TargetArchetypeKind::MultipleVariables);
    let (col_from_xy, _) = assert_lossy_convert(&xy_sheet, TargetArchetypeKind::Column);
    let cxy = as_col(&col_from_xy);
    cxy.validate().unwrap();
    assert_eq!((cxy.data_sets.len(), cxy.row_titles.as_slice()), (2, [String::from("1"), String::from("2")].as_slice()));
    assert!(cxy.summarized_point(0, 0).unwrap().is_some() && cxy.summarized_point(1, 1).unwrap().is_some());

    let mut xy_match =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN }, SubcolumnMode::MeanSdN, 1, 1).unwrap();
    xy_match.x_cells[0] = vec![num(5.0), num(0.2), num(3.0)];
    xy_match.data_sets[0].cells[0] = vec![num(15.0), num(1.0), num(3.0)];
    let (match_col, match_prev) =
        convert_datasheet_archetype(&sheet("xy_sd", TableArchetype::Xy(xy_match)), TargetArchetypeKind::Column, false).unwrap();
    assert!(!match_prev.lossy);
    let mc = as_col(&match_col);
    assert_eq!(mc.data_sets.len(), 2);
    assert!(mc.summarized_point(0, 0).unwrap().is_some() && mc.summarized_point(0, 1).unwrap().is_some());
}

#[test]
fn r2_s04_06_parse_exclusion_flag_sentinels_and_zeros() {
    let headers = str_vec(&["Group", "Value", "Excl"]);
    let non_excluded = ["0", "0.0", "-0.0", "0,0", "+0.00", "", "   ", "null", "NULL", "n/a", "N/A", "na", "NaN", "nil", "false", "no"];
    let excluded = ["1", "true", "yes", "x", "outlier", "hemolyzed"];
    let mut rows: Vec<Vec<String>> =
        non_excluded.iter().enumerate().map(|(i, t)| vec![String::from("Active"), format!("{}", i + 1), (*t).to_owned()]).collect();
    rows.extend(excluded.iter().enumerate().map(|(i, t)| vec![String::from("Flagged"), format!("{}", 100 + i), (*t).to_owned()]));

    let mapping = TidyColumnMapping { x_col: None, group_col: 0, replicate_col: None, value_col: 1, excluded_col: Some(2) };
    let out = pivot_tidy_long_to_datasheet("Excl Flags", &headers, &rows, &mapping, TargetArchetypeKind::Column, '.').unwrap();
    let col = as_col(&out);
    assert_eq!(col.data_sets[0].cells.iter().filter(|r| r[0].excluded).count(), 0);
    assert_eq!(col.active_column_values(0).len(), non_excluded.len());
    assert_eq!(col.data_sets[1].cells[..excluded.len()].iter().filter(|r| !r[0].excluded).count(), 0);
}

#[test]
fn r2_s04_07_mv_wide_pivot_cell_budgets() {
    let (tall_rows, extra_groups) = (10_000_usize, 1_005_usize);
    let mut mv_unstack = MultipleVariablesTable::new(2, tall_rows + extra_groups).unwrap();
    mv_unstack.variables[0].title = String::from("Group");
    mv_unstack.variables[1].title = String::from("Value");
    for r in 0..tall_rows {
        mv_unstack.variables[0].cells[r] = txt("G0");
        mv_unstack.variables[1].cells[r] = num(1.0);
    }
    for g in 0..extra_groups {
        mv_unstack.variables[0].cells[tall_rows + g] = txt(&format!("G{}", g + 1));
        mv_unstack.variables[1].cells[tall_rows + g] = num(1.0);
    }
    assert!(
        convert_datasheet_archetype(&sheet("mv_big_col", TableArchetype::MultipleVariables(mv_unstack)), TargetArchetypeKind::Column, true).is_err()
    );

    let mut mv_2way = MultipleVariablesTable::new(3, 2_010).unwrap();
    for (i, t) in ["RowF", "ColF", "Val"].into_iter().enumerate() {
        mv_2way.variables[i].title = String::from(t);
    }
    for i in 0..1_000 {
        mv_2way.variables[0].cells[i] = txt(&format!("R{i}"));
        mv_2way.variables[1].cells[i] = txt("C0");
        mv_2way.variables[2].cells[i] = num(1.0);
        mv_2way.variables[0].cells[1_000 + i] = txt("R0");
        mv_2way.variables[1].cells[1_000 + i] = txt(&format!("C{i}"));
        mv_2way.variables[2].cells[1_000 + i] = num(2.0);
    }
    for rep in 0..10 {
        mv_2way.variables[0].cells[2_000 + rep] = txt("R0");
        mv_2way.variables[1].cells[2_000 + rep] = txt("C0");
        mv_2way.variables[2].cells[2_000 + rep] = num(3.0);
    }
    assert!(
        convert_datasheet_archetype(&sheet("mv_big_2way", TableArchetype::MultipleVariables(mv_2way)), TargetArchetypeKind::Grouped, true).is_err()
    );
}

#[test]
#[allow(deprecated)]
fn r2_s04_08_title_length_validation_across_plate_tidy_and_convert() {
    let over = "A".repeat(MAX_TITLE_BYTES + 1);
    let is_too_long = |err: TransformError| matches!(err, TransformError::Doc(DocError::TitleTooLong { .. }));

    assert!(is_too_long(PlateMapTemplate::new(&over, PlateGeometry::Wells96, "Conc").unwrap_err()));
    assert!(is_too_long(PlateMapTemplate::new("Valid", PlateGeometry::Wells96, &over).unwrap_err()));

    let mut tpl = PlateMapTemplate::new("Valid", PlateGeometry::Wells96, "Conc").unwrap();
    assert!(is_too_long(tpl.set_well(0, 0, PlateWellRole::Treatment { group_name: over.clone(), dilution_x: 1.0, replicate: 0 }).unwrap_err()));

    let mut bad_wells = vec![PlateWellRole::Blank; 96];
    bad_wells[0] = PlateWellRole::Treatment { group_name: over.clone(), dilution_x: 1.0, replicate: 0 };
    assert!(is_too_long(PlateMapTemplate::from_wells("Valid", PlateGeometry::Wells96, "Conc", bad_wells.clone()).unwrap_err()));
    let raw_over =
        PlateMapTemplate { name: String::from("Valid"), geometry: PlateGeometry::Wells96, x_title: String::from("Conc"), wells: bad_wells };
    assert!(is_too_long(raw_over.validate().unwrap_err()));
    assert!(is_too_long(PlateMapTemplate::from_cbtemplate_json(&raw_over.to_cbtemplate_json().unwrap()).unwrap_err()));

    let ok_tpl = PlateMapTemplate::new("Valid", PlateGeometry::Wells96, "Conc").unwrap();
    assert!(is_too_long(
        map_plate_to_datasheet(&over, PlateGeometry::Wells96, &vec![Some(1.0); 96], &ok_tpl, TargetArchetypeKind::Column, false).unwrap_err()
    ));

    let headers = str_vec(&["X", "Group", "Val"]);
    let map = TidyColumnMapping { x_col: Some(0), group_col: 1, replicate_col: None, value_col: 2, excluded_col: None };
    for (title, row, target) in [
        (over.as_str(), ["cond", "Ctrl", "1.0"], TargetArchetypeKind::Column),
        ("Valid", ["cond", over.as_str(), "1.0"], TargetArchetypeKind::Column),
        ("Valid", [over.as_str(), "Ctrl", "1.0"], TargetArchetypeKind::Grouped),
    ] {
        assert!(is_too_long(pivot_tidy_long_to_datasheet(title, &headers, &str_rows(&[&row]), &map, target, '.').unwrap_err()));
    }

    let d_long = "D".repeat(2_500);
    let r_long = "R".repeat(2_500);
    let grp_sheet =
        grouped_sheet("grp_long", SubcolumnMode::RawReplicates(2), &[&r_long, "R2"], &[(&d_long, &[&[num(1.0), num(2.0)], &[num(3.0), num(4.0)]])]);
    assert!(is_too_long(preview_datasheet_conversion(&grp_sheet, TargetArchetypeKind::Column).unwrap_err()));
    assert!(is_too_long(convert_datasheet_archetype(&grp_sheet, TargetArchetypeKind::Column, true).unwrap_err()));
}

#[test]
fn r2_s04_11_ragged_xy_table_no_oob_panic_on_convert() {
    for mode in [SubcolumnMode::Single, SubcolumnMode::RawReplicates(2), SubcolumnMode::MeanSdN, SubcolumnMode::MeanLowHigh] {
        let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, mode, 2, 5).unwrap();
        let k = mode.subcolumn_count().max(1);
        for r in 0..5 {
            xy.set_x_cell(r, num((r + 1) as f64)).unwrap();
            xy.data_sets[0].cells[r] = vec![num(10.0 * (r + 1) as f64); k];
            xy.data_sets[1].cells[r] = vec![num(100.0 + r as f64); k];
        }
        xy.data_sets[0].title = String::from("Short");
        xy.data_sets[1].title = String::from("Long");
        xy.data_sets[0].cells.truncate(2);
        xy.row_titles = str_vec(&["r0", "r1", "r2"]);
        let s = raw_sheet("ragged_xy", TableArchetype::Xy(xy));

        let (col_sheet, _) = convert_datasheet_archetype(&s, TargetArchetypeKind::Column, true).unwrap();
        let col = as_col(&col_sheet);
        assert_eq!((col.row_count(), col.data_sets.last().unwrap().cells[4][0].active_number()), (5, Some(104.0)));

        let (grp_sheet, _) = convert_datasheet_archetype(&s, TargetArchetypeKind::Grouped, true).unwrap();
        let grp = as_grouped(&grp_sheet);
        assert_eq!((grp.row_count(), grp.data_sets[1].cells[4][0].active_number(), grp.row_titles[4].as_str()), (5, Some(104.0), "5"));
    }

    let mut seq_xy = XyTable::new_with_x_mode(
        XColumnMode::GeneratedSequence { start: 0.0, step: 10.0, progression: SequenceProgression::Arithmetic },
        SubcolumnMode::Single,
        2,
        5,
    )
    .unwrap();
    for r in 0..5 {
        seq_xy.data_sets[0].cells[r] = vec![num(1.0)];
        seq_xy.data_sets[1].cells[r] = vec![num((r * 10 + 1) as f64)];
    }
    seq_xy.data_sets[0].cells.truncate(2);
    seq_xy.x_cells.clear();
    let (seq_col, _) = convert_datasheet_archetype(&raw_sheet("ragged_seq", TableArchetype::Xy(seq_xy)), TargetArchetypeKind::Column, true).unwrap();
    let sc = as_col(&seq_col);
    assert_eq!(sc.active_column_values(0), vec![0.0, 10.0, 20.0, 30.0, 40.0]);
    assert_eq!(sc.data_sets[2].cells[4][0].active_number(), Some(41.0));
}

#[test]
#[allow(deprecated)]
fn r2_s04_13_plate_arm_collision_and_template_empty_name_json_guards() {
    let mut tpl = PlateMapTemplate::new("Collision Plate", PlateGeometry::Wells96, "Conc").unwrap();
    for (c, role) in [
        PlateWellRole::Treatment { group_name: String::from("Blank"), dilution_x: 1.0, replicate: 0 },
        PlateWellRole::Treatment { group_name: String::from("Positive Control"), dilution_x: 1.0, replicate: 0 },
        PlateWellRole::Treatment { group_name: String::from("Excluded"), dilution_x: 1.0, replicate: 0 },
        PlateWellRole::Blank,
        PlateWellRole::PositiveControl,
        PlateWellRole::Excluded,
    ]
    .into_iter()
    .enumerate()
    {
        tpl.set_well(0, c, role).unwrap();
    }
    let mut values = vec![None; 96];
    for (i, v) in [100.0, 200.0, 300.0, 10.0, 50.0, 999.0].into_iter().enumerate() {
        values[i] = Some(v);
    }

    let col_sub = as_col(&map_plate_to_datasheet("Plate", PlateGeometry::Wells96, &values, &tpl, TargetArchetypeKind::Column, true).unwrap()).clone();
    assert_eq!(
        col_sub.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(),
        vec!["Blank", "Positive Control", "Excluded", "Plate Positive Control", "Plate Excluded"]
    );
    assert_eq!((0..4).map(|c| col_sub.active_column_values(c)).collect::<Vec<_>>(), vec![vec![90.0], vec![190.0], vec![290.0], vec![40.0]]);
    assert!(col_sub.data_sets[4].cells[0][0].excluded);

    let col_raw =
        as_col(&map_plate_to_datasheet("Plate Raw", PlateGeometry::Wells96, &values, &tpl, TargetArchetypeKind::Column, false).unwrap()).clone();
    assert_eq!(
        col_raw.data_sets.iter().map(|d| d.title.as_str()).collect::<Vec<_>>(),
        vec!["Blank", "Positive Control", "Excluded", "Plate Positive Control", "Plate Blank", "Plate Excluded"]
    );
    assert_eq!((col_raw.active_column_values(0), col_raw.active_column_values(4)), (vec![100.0], vec![10.0]));
    assert!(col_raw.data_sets[5].cells[0][0].excluded);

    let mut clean_tpl = PlateMapTemplate::new("Clean Plate", PlateGeometry::Wells96, "Conc").unwrap();
    clean_tpl.set_well(0, 0, PlateWellRole::Treatment { group_name: String::from("Drug"), dilution_x: 1.0, replicate: 0 }).unwrap();
    clean_tpl.set_well(0, 1, PlateWellRole::PositiveControl).unwrap();
    let mut clean_vals = vec![None; 96];
    (clean_vals[0], clean_vals[1]) = (Some(25.0), Some(50.0));
    let clean_col =
        as_col(&map_plate_to_datasheet("Clean", PlateGeometry::Wells96, &clean_vals, &clean_tpl, TargetArchetypeKind::Column, false).unwrap())
            .clone();
    assert_eq!(clean_col.data_sets[1].title, "Positive Control");

    assert!(matches!(PlateMapTemplate::new("  ", PlateGeometry::Wells96, "Conc"), Err(TransformError::InvalidSpec { .. })));
    assert!(matches!(
        PlateMapTemplate::from_wells("", PlateGeometry::Wells96, "Conc", vec![PlateWellRole::Blank; 96]),
        Err(TransformError::InvalidSpec { .. })
    ));
    let mut raw_tpl = PlateMapTemplate::new("Valid", PlateGeometry::Wells96, "Conc").unwrap();
    raw_tpl.name = String::from("  ");
    assert!(matches!(raw_tpl.validate(), Err(TransformError::InvalidSpec { .. })));
    assert!(matches!(PlateMapTemplate::from_cbtemplate_json(&raw_tpl.to_cbtemplate_json().unwrap()), Err(TransformError::InvalidSpec { .. })));

    let huge_wells = format!(
        "{{\"name\":\"Huge\",\"geometry\":\"Wells96\",\"x_title\":\"X\",\"wells\":[{}]}}",
        std::iter::repeat_n("\"Blank\"", 385).collect::<Vec<_>>().join(",")
    );
    assert!(PlateMapTemplate::from_cbtemplate_json(&huge_wells).is_err());
    assert!(matches!(PlateMapTemplate::from_cbtemplate_json(&" ".repeat((4 * 1024 * 1024) + 1)), Err(TransformError::InvalidInput { .. })));
}

#[test]
#[allow(deprecated)]
fn fa_sec03_08_json_parser_linear_on_large_non_ascii_template() {
    let label = "µg_αβγ_".repeat(16);
    let wells =
        (0..384).map(|i| PlateWellRole::Treatment { group_name: format!("{label}{i}"), dilution_x: (i + 1) as f64, replicate: i % 4 }).collect();
    let tpl = PlateMapTemplate::from_wells("NonASCII Plate", PlateGeometry::Wells384, "Conc (µM)", wells).unwrap();
    let json = tpl.to_cbtemplate_json().unwrap();
    assert!(json.len() > 60_000);
    let parsed = PlateMapTemplate::from_cbtemplate_json(&json).unwrap();
    assert_eq!((parsed.wells.len(), &parsed), (384, &tpl));
}

#[test]
fn fa_sec03_09_tidy_exclusions_decimal_comma_replicates_and_collisions() {
    let headers = str_vec(&["X", "Group", "Rep", "Val"]);
    let rows = str_rows(&[&["*10,0*", "Drug", "1,5", "*42,5*"], &["10,0", "Drug", "1,5", "99,0"], &["20,0", "Drug", "2,0", "50,0"]]);
    let map = TidyColumnMapping { x_col: Some(0), group_col: 1, replicate_col: Some(2), value_col: 3, excluded_col: None };

    let mv_sheet = pivot_tidy_long_to_datasheet("MV Tidy", &headers, &rows, &map, TargetArchetypeKind::MultipleVariables, ',').unwrap();
    let mv = as_mv(&mv_sheet);
    assert!(mv.variables[0].cells[0].excluded && mv.variables[3].cells[0].excluded);
    assert_approx(mv.variables[0].cells[0].value.finite_f64().unwrap(), 10.0, 1e-12);
    assert_approx(mv.variables[3].cells[0].value.finite_f64().unwrap(), 42.5, 1e-12);
    assert_approx(mv.variables[2].cells[0].active_number().unwrap(), 1.5, 1e-12);
    assert!(mv_sheet.exclusion_notes.iter().any(|n| n.coord == CellCoord::new(0, 0, 0)), "{:?}", mv_sheet.exclusion_notes);

    for target in [TargetArchetypeKind::Xy, TargetArchetypeKind::Grouped] {
        let out = pivot_tidy_long_to_datasheet("Collide Tidy", &headers, &rows, &map, target, ',').unwrap();
        assert!(out.floating_notes.iter().any(|n| n.body_markdown.contains("collision")), "{target:?}: {:?}", out.floating_notes);
    }
}

#[test]
fn fa_sec03_10_and_16_archetype_convert_budgets_row_titles_dropped_reps_and_empty_summary() {
    // 1. Grouped -> MV preserves row_titles without breaking non-lossy roundtrip.
    let grp_s = grouped_sheet(
        "grp-rt",
        SubcolumnMode::RawReplicates(2),
        &["Control", "Treated"],
        &[("Batch1", &[&[num(1.0), num(2.0)], &[num(3.0), num(4.0)]])],
    );
    let (mv_from_grp, grp_prev) = convert_datasheet_archetype(&grp_s, TargetArchetypeKind::MultipleVariables, false).unwrap();
    assert!(!grp_prev.lossy);
    assert_eq!(as_mv(&mv_from_grp).row_titles, vec!["Control", "Control", "Treated", "Treated"]);

    // 2. XY(RawReplicates) -> MV preserves xy.row_titles.
    let mut xy_rep = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 1).unwrap();
    xy_rep.set_x_cell(0, num(5.0)).unwrap();
    xy_rep.row_titles = vec![String::from("SampleA")];
    xy_rep.row_titles_expanded = true;
    xy_rep.data_sets[0].cells[0] = vec![num(10.0), num(20.0)];
    let (mv_from_xy, _) =
        convert_datasheet_archetype(&sheet("xy-rt", TableArchetype::Xy(xy_rep)), TargetArchetypeKind::MultipleVariables, false).unwrap();
    assert_eq!(as_mv(&mv_from_xy).row_titles, vec!["SampleA", "SampleA"]);

    // 3. MV with non-numeric/excluded Replicate marks dropped_cells + lossy + warning for XY & Grouped pivots.
    let mut mv_bad = mv_table(&[
        ("Time", &[num(1.0), num(1.0)]),
        ("Group", &[txt("G1"), txt("G1")]),
        ("Replicate", &[txt("repA"), num(2.0)]),
        ("Value", &[num(10.0), num(20.0)]),
    ]);
    for v in &mut mv_bad.variables {
        v.refresh_inferred_role();
    }
    mv_bad.variables[2].lock_role(VariableRole::Continuous);
    let (_, xy_prev) =
        convert_datasheet_archetype(&sheet("mv-rep-bad", TableArchetype::MultipleVariables(mv_bad.clone())), TargetArchetypeKind::Xy, true).unwrap();
    assert!(xy_prev.lossy && xy_prev.dropped_cells >= 1 && xy_prev.warnings.iter().any(|w| w.contains("Non-numeric or excluded replicate")));

    mv_bad.variables[0].lock_role(VariableRole::Categorical);
    mv_bad.variables[2].cells[0] = excl(1.0);
    let (_, grp_rep_prev) =
        convert_datasheet_archetype(&sheet("mv-rep-bad-g", TableArchetype::MultipleVariables(mv_bad)), TargetArchetypeKind::Grouped, true).unwrap();
    assert!(
        grp_rep_prev.lossy
            && grp_rep_prev.dropped_cells >= 1
            && grp_rep_prev.warnings.iter().any(|w| w.contains("Non-numeric or excluded replicate"))
    );

    // 4. Empty MV summary Grouped pivot returns Err(InvalidInput).
    let mut mv_esum = MultipleVariablesTable::new(5, 1).unwrap();
    for (i, t) in ["RowF", "ColF", "Mean", "SD", "N"].into_iter().enumerate() {
        mv_esum.variables[i].title = String::from(t);
    }
    mv_esum.variables[0].lock_role(VariableRole::Categorical);
    mv_esum.variables[1].lock_role(VariableRole::Categorical);
    assert!(matches!(
        convert_datasheet_archetype(&sheet("mv-esum", TableArchetype::MultipleVariables(mv_esum)), TargetArchetypeKind::Grouped, true),
        Err(TransformError::InvalidInput { .. })
    ));

    // 5. Xy(-0.0) -> Grouped and Contingency normalize "-0" -> "0".
    let nz_sheet = xy_single("xy-nz", &[-0.0], &[&[4.0], &[5.0]]);
    assert_eq!(as_grouped(&convert_datasheet_archetype(&nz_sheet, TargetArchetypeKind::Grouped, true).unwrap().0).row_titles, vec!["0"]);
    assert_eq!(as_contingency(&convert_datasheet_archetype(&nz_sheet, TargetArchetypeKind::Contingency, true).unwrap().0).row_titles, vec!["0"]);

    // 6. Column -> MultipleVariables rejects exceeding MAX_IMPORT_CELLS before allocation.
    let mut wide_col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1_000, 11_000).unwrap();
    wide_col.data_sets[0].cells[0][0] = num(1.0);
    const { assert!(MAX_IMPORT_CELLS < 1_000 * 11_000) };
    assert!(convert_datasheet_archetype(&sheet("col-oom", TableArchetype::Column(wide_col)), TargetArchetypeKind::MultipleVariables, true).is_err());
}

#[test]
fn audit_56_grouped_xy_mv_roundtrips_preserve_replicate_slots_and_warn_presummarized() {
    // 1. Grouped(RawReplicates(3)) preserves leading/middle empty replicate slots via MV round-trip.
    let grp_sheet = grouped_sheet(
        "grp-slots",
        SubcolumnMode::RawReplicates(3),
        &["R0", "R1"],
        &[("Drug", &[&[empty(), num(42.0), empty()], &[num(11.0), empty(), num(33.0)]])],
    );
    let (mv_g, _) = convert_datasheet_archetype(&grp_sheet, TargetArchetypeKind::MultipleVariables, false).unwrap();
    let (grp_back, _) = convert_datasheet_archetype(&mv_g, TargetArchetypeKind::Grouped, false).unwrap();
    let gb = as_grouped(&grp_back);
    assert_eq!(gb.subcolumn_mode, SubcolumnMode::RawReplicates(3));
    assert_eq!(
        gb.data_sets[0].cells.iter().map(|r| r.iter().map(|c| c.active_number()).collect::<Vec<_>>()).collect::<Vec<_>>(),
        vec![vec![None, Some(42.0), None], vec![Some(11.0), None, Some(33.0)]]
    );

    // 2. Xy(RawReplicates(3)) preserves leading empty replicate slots via MV round-trip.
    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::RawReplicates(3), 1, 2).unwrap();
    xy.x_title = String::from("Conc");
    xy.data_sets[0].title = String::from("Signal");
    xy.set_x_cell(0, num(1.0)).unwrap();
    xy.set_x_cell(1, num(2.0)).unwrap();
    xy.data_sets[0].cells = vec![vec![empty(), num(15.0), empty()], vec![num(5.0), empty(), num(25.0)]];
    let (mv_x, _) = convert_datasheet_archetype(&sheet("xy-slots", TableArchetype::Xy(xy)), TargetArchetypeKind::MultipleVariables, false).unwrap();
    let (xy_back, _) = convert_datasheet_archetype(&mv_x, TargetArchetypeKind::Xy, false).unwrap();
    let xb = as_xy(&xy_back);
    assert_eq!(xb.y_subcolumn_mode, SubcolumnMode::RawReplicates(3));
    assert!(xb.data_sets[0].cells[0][0].is_empty());
    assert_eq!((xb.data_sets[0].cells[0][1].active_number(), xb.data_sets[0].cells[1][2].active_number()), (Some(15.0), Some(25.0)));

    // 3. MV one-factor -> Grouped keeps same source row paired in same replicate slot across columns.
    let mv1_sheet = mv_sheet_inferred(
        "mv1",
        &[("Media", &[txt("DMEM"), txt("DMEM")]), ("MeasureA", &[num(10.0), num(20.0)]), ("MeasureB", &[empty(), num(200.0)])],
    );
    let (grp1_sheet, _) = convert_datasheet_archetype(&mv1_sheet, TargetArchetypeKind::Grouped, false).unwrap();
    let g1 = as_grouped(&grp1_sheet);
    assert_eq!(g1.subcolumn_mode, SubcolumnMode::RawReplicates(2));
    assert!(g1.data_sets[1].cells[0][0].is_empty());
    assert_eq!(g1.data_sets[1].cells[0][1].active_number(), Some(200.0));
}

#[test]
fn audit_56_presummarized_grouped_warns_and_sparse_explicit_replicate_slots() {
    // 4. Grouped(MeanSdN) -> MultipleVariables flags schema_lossy + emits warning.
    let grp_sum = grouped_sheet("grp-sum", SubcolumnMode::MeanSdN, &[], &[("A", &[&[num(10.0), num(1.0), num(4.0)]])]);
    let (_, conv_prev) = assert_lossy_convert(&grp_sum, TargetArchetypeKind::MultipleVariables);
    assert!(!conv_prev.warnings.is_empty());

    // 5. Direct MV -> XY and MV two-way -> Grouped with sparse explicit Replicate = 2, 4 preserves slots 1 and 3.
    let mut mv_sparse = mv_table(&[
        ("Time", &[num(1.0), num(1.0)]),
        ("Group", &[txt("Ctrl"), txt("Ctrl")]),
        ("Replicate", &[num(2.0), num(4.0)]),
        ("Value", &[num(12.0), num(14.0)]),
    ]);
    for v in &mut mv_sparse.variables {
        v.refresh_inferred_role();
    }
    let expected_slots = vec![None, Some(12.0), None, Some(14.0)];

    let (xy_sp, _) =
        convert_datasheet_archetype(&sheet("mv-sparse-rep", TableArchetype::MultipleVariables(mv_sparse.clone())), TargetArchetypeKind::Xy, false)
            .unwrap();
    let xsp = as_xy(&xy_sp);
    assert_eq!(xsp.y_subcolumn_mode, SubcolumnMode::RawReplicates(4));
    assert_eq!(xsp.data_sets[0].cells[0].iter().map(|c| c.active_number()).collect::<Vec<_>>(), expected_slots);

    mv_sparse.variables[0].lock_role(VariableRole::Categorical);
    let (grp_sp, _) =
        convert_datasheet_archetype(&sheet("mv-grp-sparse-rep", TableArchetype::MultipleVariables(mv_sparse)), TargetArchetypeKind::Grouped, false)
            .unwrap();
    let gsp = as_grouped(&grp_sp);
    assert_eq!(gsp.subcolumn_mode, SubcolumnMode::RawReplicates(4));
    assert_eq!(gsp.data_sets[0].cells[0].iter().map(|c| c.active_number()).collect::<Vec<_>>(), expected_slots);
}

#[test]
fn audit_59_tidy_grouped_preserves_blank_numeric_x_records_in_missing_row() {
    let headers = str_vec(&["Dose", "Group", "Response"]);
    let rows = str_rows(&[&["1.0", "A", "10.0"], &["", "A", "42.0"], &["2.0", "B", "20.0"]]);
    let mapping = TidyColumnMapping { x_col: Some(0), group_col: 1, replicate_col: None, value_col: 2, excluded_col: None };
    let out = pivot_tidy_long_to_datasheet("Blank Numeric X", &headers, &rows, &mapping, TargetArchetypeKind::Grouped, '.').unwrap();
    let grp = as_grouped(&out);
    assert_eq!(grp.row_titles, vec!["1.0", "2.0", "(Missing)"]);
    assert_eq!(grp.data_sets[0].cells[2][0].active_number(), Some(42.0));
}

#[test]
fn wave4_mv_to_contingency_with_zero_label_columns_does_not_panic() {
    // Regression for `archetype_convert.rs` eager `label_cols[0]` evaluation when `label_cols` is empty.
    let s = mv_sheet("mv-cont-nolabel", &[("Alive", &[num(12.0), num(8.0)]), ("Dead", &[num(3.0), num(15.0)])]);
    let (converted, _) = convert_datasheet_archetype(&s, TargetArchetypeKind::Contingency, false).unwrap();
    let cont = as_contingency(&converted);
    assert_eq!((cont.data_sets.len(), cont.row_count()), (2, 2));
    assert_eq!((cont.data_sets[0].cells[0][0].active_number(), cont.data_sets[1].cells[1][0].active_number()), (Some(12.0), Some(15.0)));

    // Non-crosstab 1 Categorical + 2 Numeric MV with 0 Label columns returns a typed error instead of panicking.
    let mut mixed_mv =
        mv_table(&[("Group", &[txt("Control"), txt("Treated")]), ("CountA", &[num(5.0), num(9.0)]), ("CountB", &[num(7.0), num(4.0)])]);
    mixed_mv.variables[0].role = VariableRole::Categorical;
    let mixed_err = convert_datasheet_archetype(
        &sheet("mv-cont-mixed-nolabel", TableArchetype::MultipleVariables(mixed_mv)),
        TargetArchetypeKind::Contingency,
        false,
    )
    .unwrap_err();
    assert!(matches!(mixed_err, TransformError::Doc(_)));
}
