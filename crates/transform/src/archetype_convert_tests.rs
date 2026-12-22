use curvebook_doc::{
    Cell, CellCoord, DataSheet, DocError, GroupedTable, ImportFilterSpec, ImportLinkSpec, ImportPlacementSpec, LinkSource, LinkedDataRegion,
    MAX_SUBCOLUMNS, SequenceProgression, SheetCellRange, SubcolumnMode, TableArchetype, ThreeWayColumnGrouping, VariableRole, XColumnMode, XyTable,
};

use super::{ConversionPreview, TargetArchetypeKind as K, convert_datasheet_archetype as conv, preview_datasheet_conversion as prev};
use crate::error::TransformError;
use crate::test_helpers as th;

fn assert_lossy(p: &ConversionPreview, min_dropped: usize) {
    assert!(p.lossy && p.dropped_cells >= min_dropped && !p.warnings.is_empty(), "{p:?}");
}

#[test]
fn aud_04_11_generated_sequence_x_exclusions_preserved_or_flagged_lossy() {
    let mut xy = th::xy_gen_seq(0.0, 10.0, SequenceProgression::Arithmetic, SubcolumnMode::Single, 1, 3);
    xy.data_sets[0].cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)], vec![Cell::number(3.0)]].into();
    let mut sheet = DataSheet::new("xy-gen-excl", "GenSeq", TableArchetype::Xy(xy)).unwrap();
    sheet.set_x_or_time_excluded(1, 0, true).unwrap();

    for k in [K::Column, K::MultipleVariables] {
        let (out, p) = conv(&sheet, k, false).unwrap();
        assert!(!p.lossy && out.cell(CellCoord::new(1, 0, 0)).unwrap().excluded, "{k:?}");
    }
    for k in [K::Grouped, K::Contingency] {
        assert_lossy(&prev(&sheet, k).unwrap(), 1);
        assert!(matches!(conv(&sheet, k, false), Err(TransformError::InvalidSpec { .. })));
    }
}

#[test]
fn aud_04_29_crosstab_rejects_above_2_to_53_and_sum_overflow() {
    let cat = Some(VariableRole::Categorical);
    let mk = |cnt: &[f64]| {
        th::mv_sheet("mv", &[("RowFac", cat, th::texts(&["A", "A"])), ("ColFac", cat, th::texts(&["X", "X"])), ("Count", None, th::nums(cnt))])
    };
    assert!(matches!(conv(&mk(&[9_007_199_254_740_992.0, 1.0]), K::Contingency, true), Err(TransformError::InvalidInput { .. })));
    assert!(matches!(conv(&mk(&[(1_u128 << 64) as f64, 0.0]), K::Contingency, true), Err(TransformError::Doc(DocError::InvalidCellValue { .. }))));
}

#[test]
fn aud_04_33_xy_reps_blank_title_uses_fallback_and_locks_group_categorical() {
    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::RawReplicates(2), 1, 2).unwrap();
    xy.data_sets[0].title = String::new();
    xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
    xy.data_sets[0].cells = vec![th::nums(&[10.0, 11.0]), th::nums(&[20.0, 21.0])].into();
    let s = DataSheet::new("xy-blank", "BlankTitle", TableArchetype::Xy(xy)).unwrap();
    let (mv_s, p) = conv(&s, K::MultipleVariables, false).unwrap();
    assert!(!p.lossy);
    let mv = th::as_mv(&mv_s);
    assert_eq!((mv.variables[1].role, mv.variables[1].role_inferred), (VariableRole::Categorical, false));
    assert!(mv.variables[1].cells.iter().all(|c| c.active_text() == Some("A")));

    let (xy_rt, rt_p) = conv(&mv_s, K::Xy, false).unwrap();
    assert!(!rt_p.lossy);
    assert_eq!(th::as_xy(&xy_rt).active_xy_pairs(0), vec![(1.0, 10.0), (1.0, 11.0), (2.0, 20.0), (2.0, 21.0)]);
}

#[test]
fn aud_04_34_grouped_three_way_and_spacing_loss_flagged_lossy() {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 4, 2).unwrap();
    (grp.row_titles, grp.row_numeric_spacing) = (vec![String::from("Low"), String::from("High")], Some(vec![Some(1.0), Some(10.0)]));
    grp.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: String::from("Drug"),
        factor_1_levels: [String::from("Vehicle"), String::from("Active")],
        factor_2_name: String::from("Sex"),
        factor_2_levels: [String::from("F"), String::from("M")],
    });
    for ds in &mut grp.data_sets {
        ds.cells = vec![vec![Cell::number(5.0)], vec![Cell::number(6.0)]].into();
    }
    let s = DataSheet::new("grp-3way", "3Way", TableArchetype::Grouped(grp)).unwrap();
    for k in [K::Column, K::Xy, K::MultipleVariables, K::Contingency] {
        assert_lossy(&prev(&s, k).unwrap(), 0);
        assert!(matches!(conv(&s, k, false), Err(TransformError::InvalidSpec { .. })));
    }
}

#[test]
fn aud_04_35_and_44_mv_xy_text_y_consistency_warnings_and_duplicate_rep_ordering() {
    let y = vec![Cell::number(10.0), Cell::text("BLQ")];
    let s = th::mv_sheet("mv-blq", &[("Dose", None, th::nums(&[1.0, 2.0])), ("Response", Some(VariableRole::Continuous), y)]);
    let (xy_s, p) = conv(&s, K::Xy, false).unwrap();
    assert!(!p.lossy && th::as_xy(&xy_s).data_sets[0].cells[1][0].active_text() == Some("BLQ"));

    let mut xy_gen = th::xy_gen_seq(1.0, 2.0, SequenceProgression::Arithmetic, SubcolumnMode::Single, 1, 2);
    xy_gen.data_sets[0].cells = vec![vec![Cell::number(4.0)], vec![Cell::number(9.0)]].into();
    assert_lossy(&prev(&DataSheet::new("xy-gen-cnt", "GenCnt", TableArchetype::Xy(xy_gen)).unwrap(), K::Contingency).unwrap(), 0);

    let cat = Some(VariableRole::Categorical);
    let cols = [
        ("Dose", cat, th::texts(&["1", "1"])),
        ("Arm", cat, th::texts(&["A", "A"])),
        ("Replicate", None, th::nums(&[2.0, 2.0])),
        ("Value", None, th::nums(&[100.0, 200.0])),
    ];
    let mut s_dup = th::mv_sheet("mv-dup-rep", &cols);
    let (grp_dup, dup_p) = conv(&s_dup, K::Grouped, false).unwrap();
    let row0 = &th::as_grp(&grp_dup).data_sets[0].cells[0];
    assert!(row0[0].is_empty() && row0[1].active_number() == Some(100.0) && row0[2].active_number() == Some(200.0));
    assert!(dup_p.warnings.iter().any(|w| w.contains("collision")));

    s_dup.linked_regions.push(LinkedDataRegion {
        id: String::from("l1"),
        spec: ImportLinkSpec { source: LinkSource::Clipboard, filter: ImportFilterSpec::default(), placement: ImportPlacementSpec::default() },
        target_range: SheetCellRange::new(CellCoord::new(0, 0, 0), CellCoord::new(0, 0, 0)),
        provenance_summary: String::from("test"),
        owned_cells: None,
        last_refreshed_at: None,
        source_digest: None,
        record_source_constants: false,
    });
    let lnk_p = prev(&s_dup, K::Grouped).unwrap();
    assert!(!lnk_p.lossy && lnk_p.warnings.iter().any(|w| w.contains("linked data region")));
}

#[test]
fn aud_04_22_grouped_and_xy_to_mv_reject_over_max_rows_before_allocating_tuples() {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(250), 10, 500).unwrap();
    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::RawReplicates(250), 10, 500).unwrap();
    for ds in grp.data_sets.iter_mut().chain(xy.data_sets.iter_mut()) {
        for r in 0..500 {
            ds.cells[r][0] = Cell::number(1.0);
        }
    }
    for arch in [TableArchetype::Grouped(grp), TableArchetype::Xy(xy)] {
        let s = DataSheet::new("big-mv", "Big", arch).unwrap();
        assert!(matches!(prev(&s, K::MultipleVariables), Err(TransformError::Doc(DocError::TooManyRows { .. }))));
    }
}

#[test]
fn aud_04_35_all_drop_paths_emit_non_empty_warnings() {
    let c_g = vec![Cell::text("Ctrl"), Cell::empty()];
    let s_col = th::mv_sheet("mv-drop", &[("Group", Some(VariableRole::Categorical), c_g), ("Val", None, th::nums(&[1.0, 2.0]))]);
    assert_lossy(&prev(&s_col, K::Column).unwrap(), 1);

    let c_x = vec![Cell::number(1.0), Cell::text("bad_x")];
    let s_xy = th::mv_sheet("mv-xy", &[("X", Some(VariableRole::Continuous), c_x), ("Y", None, th::nums(&[10.0, 20.0]))]);
    let p_xy = prev(&s_xy, K::Xy).unwrap();
    assert!(p_xy.lossy && p_xy.dropped_cells == 1 && !p_xy.warnings.is_empty());

    let mut xy_gen = th::xy_gen_seq(1.0, 2.0, SequenceProgression::Arithmetic, SubcolumnMode::Single, 1, 2);
    xy_gen.row_titles = vec![String::from("R1"), String::from("R2")];
    xy_gen.data_sets[0].cells = vec![vec![Cell::number(4.0)], vec![Cell::number(9.0)]].into();
    assert_lossy(&prev(&DataSheet::new("xy-gen-titled", "GenTitled", TableArchetype::Xy(xy_gen)).unwrap(), K::Contingency).unwrap(), 0);
}

#[test]
fn aud_04_11_and_22_overflowing_excluded_generated_sequence_x_with_replicates_no_panic() {
    let mut xy = th::xy_gen_seq(1e308, 10.0, SequenceProgression::Geometric, SubcolumnMode::RawReplicates(2), 1, 3);
    xy.row_titles = vec![String::from("R0"), String::from("R1"), String::from("R2")];
    (xy.data_sets[0].cells[0], xy.data_sets[0].cells[1]) = (th::nums(&[1.0, 2.0]), th::nums(&[10.0, 20.0]));
    let mut sheet = DataSheet::new("xy-gen-ovf", "GenOvf", TableArchetype::Xy(xy)).unwrap();
    sheet.set_x_or_time_excluded(1, 0, true).unwrap();
    sheet.set_x_or_time_excluded(2, 0, true).unwrap();

    let (mv_sheet, p) = conv(&sheet, K::MultipleVariables, false).unwrap();
    assert!(!p.lossy);
    let mv = th::as_mv(&mv_sheet);
    assert_eq!((mv.row_count(), mv.row_titles[4].as_str()), (5, "R2"));
    assert!(mv.variables[0].cells[2].excluded && mv.variables[0].cells[3].excluded && mv.variables[0].cells[4].excluded);
}

#[test]
fn aud_04_44_duplicate_replicate_collisions_fail_fast_at_max_subcolumns() {
    let (n, cat) = (MAX_SUBCOLUMNS + 2_000, Some(VariableRole::Categorical));
    let cols = [
        ("Dose", cat, vec![Cell::text("1"); n]),
        ("Arm", cat, vec![Cell::text("A"); n]),
        ("Replicate", None, vec![Cell::number(1.0); n]),
        ("Value", None, vec![Cell::number(5.0); n]),
    ];
    let err = prev(&th::mv_sheet("mv-dup-ovf", &cols), K::Grouped).unwrap_err();
    assert!(matches!(err, TransformError::Doc(DocError::TooManySubcolumns { .. })), "got {err:?}");
}

#[test]
fn grouped_reps_to_mv_flags_mixed_fixed_and_automatic_decimals_lossy() {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(2), 2, 2).unwrap();
    grp.data_sets[0].title = String::from("G1");
    grp.data_sets[0].display_decimals = Some(2);
    grp.data_sets[0].cells = vec![th::nums(&[1.25, 1.5]), th::nums(&[2.25, 2.5])].into();
    grp.data_sets[1].title = String::from("G2");
    grp.data_sets[1].display_decimals = None;
    grp.data_sets[1].cells = vec![th::nums(&[3.125, 3.375]), th::nums(&[4.125, 4.375])].into();
    let sheet = DataSheet::new("grp-dec", "MixedDec", TableArchetype::Grouped(grp)).unwrap();

    let preview = prev(&sheet, K::MultipleVariables).unwrap();
    assert!(preview.lossy, "mixed fixed + Automatic display_decimals must be lossy");
    assert!(preview.warnings.iter().any(|w| w.contains("display_decimals")), "expected display_decimals warning, got {:?}", preview.warnings);
    assert!(conv(&sheet, K::MultipleVariables, false).is_err(), "allow_lossy=false must reject mixed decimals");

    let (converted, _) = conv(&sheet, K::MultipleVariables, true).unwrap();
    let mv = th::as_mv(&converted);
    assert_eq!(mv.variables[3].display_decimals, None, "Value column must remain Automatic when input precisions differ");
}

#[test]
fn xy_reps_to_mv_flags_same_titled_series_pooling_lossy() {
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 2).unwrap();
    xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
    xy.data_sets[0].title = String::from("Control");
    xy.data_sets[0].cells = vec![th::nums(&[10.0, 12.0]), th::nums(&[20.0, 22.0])].into();
    xy.data_sets[1].title = String::from("Control");
    xy.data_sets[1].cells = vec![th::nums(&[100.0, 102.0]), th::nums(&[200.0, 202.0])].into();
    let sheet = DataSheet::new("xy-dup-title", "DupTitle", TableArchetype::Xy(xy)).unwrap();

    let preview = prev(&sheet, K::MultipleVariables).unwrap();
    assert!(preview.lossy, "same-titled XY series must be marked lossy before pooling into one Group");
    assert!(preview.warnings.iter().any(|w| w.contains("Control")), "expected duplicate title warning, got {:?}", preview.warnings);
    assert!(conv(&sheet, K::MultipleVariables, false).is_err(), "allow_lossy=false must block silent pooling");

    let (converted, _) = conv(&sheet, K::MultipleVariables, true).unwrap();
    let mv = th::as_mv(&converted);
    assert_eq!(mv.row_count(), 8);
}

#[test]
fn xy_reps_to_mv_preserves_shared_y_display_decimals_and_warns_when_mixed() {
    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 2).unwrap();
    xy.x_display_decimals = Some(2);
    xy.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
    xy.data_sets[0].title = String::from("Control");
    xy.data_sets[0].display_decimals = Some(4);
    xy.data_sets[0].cells = vec![th::nums(&[1.1234, 1.2345]), th::nums(&[2.1234, 2.2345])].into();
    xy.data_sets[1].title = String::from("Treated");
    xy.data_sets[1].display_decimals = Some(4);
    xy.data_sets[1].cells = vec![th::nums(&[3.1234, 3.2345]), th::nums(&[4.1234, 4.2345])].into();
    let sheet = DataSheet::new("xy-dec-shared", "SharedDec", TableArchetype::Xy(xy.clone())).unwrap();

    let (converted, preview) = conv(&sheet, K::MultipleVariables, false).unwrap();
    assert!(!preview.lossy, "shared Y display_decimals should convert losslessly");
    let mv = th::as_mv(&converted);
    assert_eq!(mv.variables[0].display_decimals, Some(2));
    assert_eq!(mv.variables[3].display_decimals, Some(4));

    xy.data_sets[1].display_decimals = None;
    let mixed_sheet = DataSheet::new("xy-dec-mixed", "MixedDec", TableArchetype::Xy(xy)).unwrap();
    let mixed_preview = prev(&mixed_sheet, K::MultipleVariables).unwrap();
    assert!(mixed_preview.lossy, "mixed Y display_decimals must be flagged lossy");
    assert!(mixed_preview.warnings.iter().any(|w| w.contains("display_decimals")));
}

#[test]
fn archetype_convert_bounds_synthesized_and_mv_cell_titles_and_rejects_empty_one_factor() {
    //
    // 1. XY with MAX_TITLE_BYTES titles converting to Column and wide MV must succeed with bounded titles.
    use curvebook_doc::{MAX_TITLE_BYTES, MultipleVariablesTable, VariableRole, XColumnMode};

    let long_title = "X".repeat(MAX_TITLE_BYTES);
    let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::MeanSdN }, SubcolumnMode::MeanSdN, 1, 2).unwrap();
    xy.x_title = long_title.clone();
    xy.data_sets[0].title = long_title.clone();
    xy.x_cells = vec![th::nums(&[1.0, 0.1, 3.0]), th::nums(&[2.0, 0.2, 3.0])].into();
    xy.data_sets[0].cells = vec![th::nums(&[10.0, 1.0, 3.0]), th::nums(&[20.0, 2.0, 3.0])].into();
    let xy_sheet = DataSheet::new("xy-long-wide", "XY Long", TableArchetype::Xy(xy)).unwrap();
    let (mv_out, _) = conv(&xy_sheet, K::MultipleVariables, true).unwrap();
    assert!(mv_out.validate().is_ok());
    assert!(th::as_mv(&mv_out).variables.iter().all(|v| v.title.len() <= MAX_TITLE_BYTES));

    let mut xy_rep = XyTable::new(SubcolumnMode::RawReplicates(2), 1, 2).unwrap();
    xy_rep.data_sets[0].title = long_title.clone();
    xy_rep.x_cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
    xy_rep.data_sets[0].cells = vec![th::nums(&[1.0, 2.0]), th::nums(&[3.0, 4.0])].into();
    let xy_rep_sheet = DataSheet::new("xy-rep-long", "XY Rep Long", TableArchetype::Xy(xy_rep)).unwrap();
    let (col_out, _) = conv(&xy_rep_sheet, K::Column, true).unwrap();
    assert!(col_out.validate().is_ok());
    assert!(th::as_col(&col_out).data_sets.iter().all(|ds| ds.title.len() <= MAX_TITLE_BYTES));

    // 2. MV with > MAX_TITLE_BYTES cell token converting to Grouped (one-factor and summary) truncates titles cleanly.
    let over_tok = "L".repeat(MAX_TITLE_BYTES + 200);
    let mut mv_1f = MultipleVariablesTable::new(2, 2).unwrap();
    mv_1f.variables[0].title = String::from("Factor");
    mv_1f.variables[0].role = VariableRole::Categorical;
    mv_1f.variables[0].cells = vec![Cell::text(over_tok.clone()), Cell::text("Short")].into();
    mv_1f.variables[1].title = String::from("Val");
    mv_1f.variables[1].role = VariableRole::Continuous;
    mv_1f.variables[1].cells = vec![Cell::number(1.0), Cell::number(2.0)].into();
    let s_1f = DataSheet::new("mv-1f-long", "MV 1F Long", TableArchetype::MultipleVariables(mv_1f)).unwrap();
    let (grp_1f, _) = conv(&s_1f, K::Grouped, true).unwrap();
    assert!(grp_1f.validate().is_ok());
    assert!(th::as_grp(&grp_1f).row_titles.iter().all(|t| t.len() <= MAX_TITLE_BYTES));

    // 3. One-factor MV whose factor column is all empty/excluded must return InvalidInput (not a 0-row GroupedTable).
    let mut mv_empty_fac = MultipleVariablesTable::new(2, 2).unwrap();
    mv_empty_fac.variables[0].title = String::from("Factor");
    mv_empty_fac.variables[0].role = VariableRole::Categorical;
    mv_empty_fac.variables[0].cells = vec![Cell::empty(), Cell { value: curvebook_doc::CellValue::Text(String::from("A")), excluded: true }].into();
    mv_empty_fac.variables[1].title = String::from("Val");
    mv_empty_fac.variables[1].role = VariableRole::Continuous;
    mv_empty_fac.variables[1].cells = vec![Cell::number(1.0), Cell::number(2.0)].into();
    let s_empty = DataSheet::new("mv-1f-empty", "MV 1F Empty", TableArchetype::MultipleVariables(mv_empty_fac)).unwrap();
    assert!(matches!(conv(&s_empty, K::Grouped, true), Err(TransformError::InvalidInput { .. })));
}
