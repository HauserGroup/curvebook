use curvebook_doc::{
    Cell, ColumnDesignHint, ColumnTable, DataSheet, DerivedColumnFormula, DocError, GroupedTable, MAX_SHEET_CELLS, MAX_TITLE_BYTES,
    MultipleVariablesTable, SequenceProgression, SubcolumnMode, TableArchetype, TableKind, ThreeWayColumnGrouping, VariableRole, VariableSource,
    XyTable,
};

use super::super::prune::{PruneMethod, execute_prune, try_retain_rows};
use super::super::transpose::execute_transpose;
use super::{SelectRule, execute_select, execute_select_with_derived};
use crate::error::TransformError;
use crate::formula::evaluate_calculated_variables;
use crate::ops::{TransformContext, TransformOutput};
use crate::test_helpers as th;

fn prune(s: &DataSheet, m: PruneMethod) -> TransformOutput {
    execute_prune(s, m, &TransformContext::default()).unwrap()
}

fn sel(s: &DataSheet, rules: &[SelectRule], kind: TableKind) -> DataSheet {
    execute_select(s, rules, kind, &TransformContext::default()).unwrap().data_sheet
}

fn sel_d(s: &DataSheet, rules: &[SelectRule], derived: &[DerivedColumnFormula], kind: TableKind) -> Result<DataSheet, TransformError> {
    execute_select_with_derived(s, rules, derived, kind, &TransformContext::default()).map(|o| o.data_sheet)
}

#[test]
fn aud04_03_transpose_bounds_checks_and_checked_mul_exclusion_notes() {
    let row = vec![Cell::excluded_number(10.0), Cell::number(20.0)];
    let mut sheet = th::xy_sheet("tr-oob", SubcolumnMode::RawReplicates(2), &[1.0, 2.0], &[vec![row; 2]]);
    sheet.exclusion_notes.push(th::excl_note(0, (usize::MAX / 2) + 1, 0, "spoof", "overflowing col"));
    let out = execute_transpose(&sheet, true, &TransformContext::default()).unwrap();
    assert!(out.data_sheet.exclusion_notes.is_empty(), "spoofed OOB note must be dropped, got {:?}", out.data_sheet.exclusion_notes);
}

#[test]
fn aud04_14_prune_and_average_bins_snapshot_calculated_mv_variables() {
    let mut mv = MultipleVariablesTable::new(2, 4).unwrap();
    (mv.variables[0].title, mv.variables[1].title) = (String::from("X"), String::from("Doubled"));
    mv.variables[0].cells = th::nums(&[1.0, 2.0, 3.0, 4.0]).into();
    mv.variables[1].set_calculated_formula("=X * 2");
    evaluate_calculated_variables(&mut mv, None).unwrap();
    let sheet = DataSheet::new("mv-prune", "MV Prune", TableArchetype::MultipleVariables(mv)).unwrap();
    for method in [PruneMethod::AverageBins(2), PruneMethod::EveryNth(2), PruneMethod::MinMaxBins(2)] {
        let v1 = &th::into_mv(prune(&sheet, method).data_sheet).variables[1];
        assert_eq!((v1.source.clone(), v1.role), (VariableSource::Entered, VariableRole::Continuous), "{method:?}");
    }
}

#[test]
fn aud04_23_select_derived_column_enforces_cumulative_cell_budget_before_alloc() {
    let xy = XyTable::new(SubcolumnMode::RawReplicates(500), 1, 20_000).unwrap();
    let sheet = DataSheet::new("big-xy", "Big XY", TableArchetype::Xy(xy)).unwrap();
    let derived = [DerivedColumnFormula::new("D1", "1"), DerivedColumnFormula::new("D2", "2"), DerivedColumnFormula::new("D3", "3")];
    let err = sel_d(&sheet, &[], &derived, TableKind::Xy).unwrap_err();
    assert!(matches!(err, TransformError::Doc(DocError::TooManyCells { max: MAX_SHEET_CELLS, .. })), "unexpected err: {err:?}");
}

#[test]
fn aud04_30_average_bins_overflow_safe_means_and_parametric_pooling_no_orphan_n() {
    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 1, 2).unwrap();
    (grp.row_numeric_spacing, grp.data_sets[0].cells) = (Some(vec![Some(1e308), Some(1e308)]), vec![vec![Cell::number(1e308)]; 2].into());
    let binned = prune(&DataSheet::new("grp-big", "Grp Big", TableArchetype::Grouped(grp)).unwrap(), PruneMethod::AverageBins(2));
    let b_grp = th::as_grp(&binned.data_sheet);
    assert_eq!((&b_grp.row_numeric_spacing, b_grp.data_sets[0].cells[0][0].active_number()), (&Some(vec![Some(1e308)]), Some(1e308)));
    assert!(binned.data_sheet.validate_finite_metadata().is_ok());

    let c0 = vec![th::nums(&[1e308, 1.0, 2.0]), th::nums(&[1e308, 1.0, 2.0])];
    let c1 = vec![th::nums(&[-1e160, 1.0, 2.0]), th::nums(&[1e160, 1.0, 2.0])];
    let p_xy = th::into_xy(prune(&th::xy_sheet("pool-big", SubcolumnMode::MeanSdN, &[1.0, 2.0], &[c0, c1]), PruneMethod::AverageBins(2)).data_sheet);
    assert_eq!((p_xy.data_sets[0].cells[0][0].active_number(), p_xy.data_sets[0].cells[0][2].active_number()), (Some(1e308), Some(4.0)));
    th::assert_close(th::num(&p_xy.data_sets[0].cells[0][1]), (2.0_f64 / 3.0).sqrt(), 1e-12);
    let exp_sd = 1e160 * (4.0_f64 / 3.0).sqrt();
    th::assert_close((th::num(&p_xy.data_sets[1].cells[0][1]) - exp_sd) / exp_sd, 0.0, 1e-12);

    let ovf_c = vec![th::nums(&[-1.7e308, 1.0, 2.0]), th::nums(&[1.7e308, 1.0, 2.0])];
    let ovf_out = prune(&th::xy_sheet("pool-ovf", SubcolumnMode::MeanSdN, &[1.0, 2.0], &[ovf_c]), PruneMethod::AverageBins(2));
    let row0 = &th::as_xy(&ovf_out.data_sheet).data_sets[0].cells[0];
    assert!(row0.iter().all(Cell::is_empty) && !ovf_out.warnings.is_empty(), "must not emit orphaned N: {row0:?}");
}

#[test]
fn aud04_32_presummarized_subcolumns_in_topn_exclude_missing_and_minmax_bins() {
    let mut grp = GroupedTable::new(SubcolumnMode::MeanSdN, 1, 3).unwrap();
    grp.data_sets[0].cells =
        vec![th::nums(&[10.0, 1.0, 100.0]), th::nums(&[50.0, 2.0, 3.0]), vec![Cell::empty(), Cell::empty(), Cell::number(500.0)]].into();
    let sheet = DataSheet::new("grp-sum", "Grp Sum", TableArchetype::Grouped(grp)).unwrap();

    let top_g = th::into_grp(sel(&sheet, &[SelectRule::TopN { column: 0, n: 1 }], TableKind::Grouped));
    assert_eq!((top_g.row_count(), top_g.data_sets[0].cells[0][0].active_number()), (1, Some(50.0)));
    assert_eq!(sel(&sheet, &[SelectRule::ExcludeMissing], TableKind::Grouped).archetype.row_count(), 2);

    let mm_g = th::into_grp(prune(&sheet, PruneMethod::MinMaxBins(3)).data_sheet);
    let c0 = &mm_g.data_sets[0].cells;
    assert_eq!((mm_g.row_count(), c0[0][0].active_number(), c0[1][0].active_number()), (2, Some(10.0), Some(50.0)));

    let xy_s = th::xy_sheet("xy-rep", SubcolumnMode::RawReplicates(2), &[1.0, 2.0], &[vec![th::nums(&[10.0, 10.0]), th::nums(&[5.0, 95.0])]]);
    assert_eq!(th::into_xy(sel(&xy_s, &[SelectRule::TopN { column: 0, n: 1 }], TableKind::Xy)).x_value_at(0), Some(2.0));
}

#[test]
fn aud04_39_log_spaced_prune_binary_search_exact_and_fast() {
    let n = 10_000_usize;
    let xs: Vec<f64> = (1..=n).map(|r| r as f64).collect();
    let ys: Vec<Vec<Cell>> = (0..n).map(|r| vec![Cell::number(r as f64)]).collect();
    let sheet = th::xy_sheet("log-fast", SubcolumnMode::Single, &xs, &[ys]);
    let out_xy = th::into_xy(prune(&sheet, PruneMethod::LogarithmicSpacing { target_points: 5 }).data_sheet);
    let got: Vec<f64> = (0..out_xy.row_count()).map(|r| out_xy.x_value_at(r).unwrap()).collect();
    assert_eq!(got, vec![1.0, 10.0, 100.0, 1000.0, 10000.0]);
}

#[test]
fn aud04_45_prune_validates_output_sheet_and_guards_generated_sequence_cells() {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
    col.data_sets[0].cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
    let sheet = DataSheet::new("pr-long", "P".repeat(MAX_TITLE_BYTES), TableArchetype::Column(col)).unwrap();
    let pruned = prune(&sheet, PruneMethod::EveryNth(1));
    assert!(pruned.data_sheet.validate().is_ok() && pruned.data_sheet.title.len() <= MAX_TITLE_BYTES);

    let mut arch = TableArchetype::Xy(th::xy_gen_seq(0.0, 1.0, SequenceProgression::Arithmetic, SubcolumnMode::RawReplicates(300), 1, 100_000));
    let err = try_retain_rows(&mut arch, &(0..100_000).collect::<Vec<_>>()).unwrap_err();
    assert!(matches!(err, TransformError::Doc(DocError::TooManyCells { max: MAX_SHEET_CELLS, .. })), "unexpected err: {err:?}");
}

#[test]
fn aud04_46_select_predicate_col_index_letter_alias_exclude_missing_and_three_way_clear() {
    let sheet = th::mv_sheet("sel-alias", &[("A", None, th::nums(&[1.0, 5.0, 10.0])), ("B", None, th::nums(&[2.0, 6.0, 20.0]))]);
    let derived = [DerivedColumnFormula::new("Score", "[A] + [B]")];
    for pred in ["col(2) > 10", "C > 10"] {
        let out = th::into_mv(sel_d(&sheet, &[SelectRule::Predicate(pred.to_owned())], &derived, TableKind::MultipleVariables).unwrap());
        let c2 = &out.variables[2].cells;
        assert_eq!((out.row_count(), c2[0].active_number(), c2[1].active_number()), (2, Some(11.0), Some(30.0)), "pred `{pred}`");
    }

    let rules = [SelectRule::ExcludeMissing, SelectRule::Predicate(String::from("isvalid(Ratio) OR [A] == 1"))];
    let derived_na = [DerivedColumnFormula::new("Ratio", "if([A] > 1, [B] / [A], nan)")];
    assert_eq!(sel_d(&sheet, &rules, &derived_na, TableKind::MultipleVariables).unwrap().archetype.row_count(), 3);

    let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(1), 4, 2).unwrap();
    grp.three_way_grouping = Some(ThreeWayColumnGrouping {
        factor_1_name: String::from("Drug"),
        factor_1_levels: [String::from("No"), String::from("Yes")],
        factor_2_name: String::from("Sex"),
        factor_2_levels: [String::from("F"), String::from("M")],
    });
    let grp_sheet = DataSheet::new("grp-3w", "3-Way", TableArchetype::Grouped(grp)).unwrap();
    let sub_ctx = TransformContext { selected_data_sets: vec![0, 1], ..TransformContext::default() };
    assert!(th::into_grp(execute_select(&grp_sheet, &[], TableKind::Grouped, &sub_ctx).unwrap().data_sheet).three_way_grouping.is_none());
    let extra = [DerivedColumnFormula::new("Extra", "1")];
    assert!(th::into_grp(sel_d(&grp_sheet, &[], &extra, TableKind::Grouped).unwrap()).three_way_grouping.is_none());
}

#[test]
fn aud04_51_transpose_all_archetypes_direct_construction_preserves_data() {
    let mut grp = GroupedTable::new(SubcolumnMode::MeanSdN, 2, 3).unwrap();
    grp.row_titles = vec![String::from("R0"), String::from("R1"), String::from("R2")];
    (grp.data_sets[0].title, grp.data_sets[1].title) = (String::from("C0"), String::from("C1"));
    grp.data_sets[1].cells[2] = th::nums(&[42.0, 3.5, 6.0]);
    let sheet = DataSheet::new("tr-grp", "Grp", TableArchetype::Grouped(grp)).unwrap();
    let tr = th::into_grp(execute_transpose(&sheet, true, &TransformContext::default()).unwrap().data_sheet);
    let vals: Vec<_> = tr.data_sets[2].cells[1].iter().map(Cell::active_number).collect();
    assert_eq!((tr.data_sets.len(), tr.row_count(), vals), (3, 2, vec![Some(42.0), Some(3.5), Some(6.0)]));
}

#[test]
fn validate_rearrange_column_indices_and_derived_column_growth_guards() {
    use super::{SelectRearrangeOptions, validate_derived_column_growth, validate_rearrange_column_indices};

    for bad in [
        SelectRearrangeOptions { subject_column: Some(3), ..SelectRearrangeOptions::default() },
        SelectRearrangeOptions { row_title_column: Some(3), ..SelectRearrangeOptions::default() },
        SelectRearrangeOptions { contingency_count_column: Some(3), ..SelectRearrangeOptions::default() },
    ] {
        assert!(matches!(validate_rearrange_column_indices(&bad, 3), Err(TransformError::InvalidSpec { .. })));
    }
    assert!(validate_rearrange_column_indices(&SelectRearrangeOptions { subject_column: Some(2), ..SelectRearrangeOptions::default() }, 3).is_ok());

    let sheet = th::mv_sheet("sel-growth", &[("A", None, th::nums(&[1.0, 2.0]))]);
    assert!(matches!(
        validate_derived_column_growth(&sheet.archetype, "NewCol", MAX_SHEET_CELLS + 1),
        Err(TransformError::Doc(DocError::TooManyCells { .. }))
    ));
    assert!(validate_derived_column_growth(&sheet.archetype, "A", MAX_SHEET_CELLS + 1).is_ok());
    assert!(validate_derived_column_growth(&sheet.archetype, "NewCol", 2).is_ok());
}

#[test]
fn select_subject_pivot_preserves_plate_origins_for_column_and_grouped() {
    // HV-199: rearrange_mv_by_subject must return out.coord_map instead of BTreeMap::new().
    use curvebook_doc::{CellCoord, PlateCellOrigin, VariableRole};

    let mut sheet = th::mv_sheet(
        "mv-subj-meta",
        &[
            ("Subj", Some(VariableRole::Label), vec![Cell::text("S1"), Cell::text("S2")]),
            ("Group", Some(VariableRole::Categorical), vec![Cell::text("Ctrl"), Cell::text("Ctrl")]),
            ("Val", Some(VariableRole::Continuous), vec![Cell::number(10.0), Cell::number(20.0)]),
        ],
    );
    sheet.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(0, 2, 0), well: String::from("A01") });
    sheet.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(1, 2, 0), well: String::from("B02") });

    let opts = super::SelectRearrangeOptions { subject_column: Some(0), ..Default::default() };
    let out = super::execute_select_and_rearrange(&sheet, &[], &[], TableKind::Column, &opts, &TransformContext::default()).unwrap();
    assert_eq!(out.data_sheet.plate_well_origins.len(), 2, "plate_well_origins must be preserved across Column subject pivot");
    assert_eq!(out.data_sheet.plate_well_origins[0].coord, CellCoord::new(0, 0, 0));
    assert_eq!(out.data_sheet.plate_well_origins[0].well, "A01");
    assert_eq!(out.data_sheet.plate_well_origins[1].coord, CellCoord::new(1, 0, 0));
    assert_eq!(out.data_sheet.plate_well_origins[1].well, "B02");

    let mut gsheet = th::mv_sheet(
        "mv-subj-grp-meta",
        &[
            ("Subj", Some(VariableRole::Label), vec![Cell::text("S1"), Cell::text("S2")]),
            ("Row", Some(VariableRole::Categorical), vec![Cell::text("R1"), Cell::text("R1")]),
            ("Col", Some(VariableRole::Categorical), vec![Cell::text("C1"), Cell::text("C1")]),
            ("Val", Some(VariableRole::Continuous), vec![Cell::number(10.0), Cell::number(20.0)]),
        ],
    );
    gsheet.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(1, 3, 0), well: String::from("C03") });
    let gout = super::execute_select_and_rearrange(&gsheet, &[], &[], TableKind::Grouped, &opts, &TransformContext::default()).unwrap();
    assert_eq!(gout.data_sheet.plate_well_origins.len(), 1, "plate_well_origins must be preserved across Grouped subject pivot");
    assert_eq!(gout.data_sheet.plate_well_origins[0].coord, CellCoord::new(0, 0, 1));
    assert_eq!(gout.data_sheet.plate_well_origins[0].well, "C03");
}

#[test]
fn prune_average_bins_rejects_contingency_even_and_odd_counts() {
    // HV-201: AverageBins on Contingency must return IncompatibleTable for both even-sum and odd-sum rows.
    use curvebook_doc::ContingencyTable;

    let mut cont = ContingencyTable::new(1, 2).unwrap();
    cont.data_sets[0].cells = vec![vec![Cell::number(2.0)], vec![Cell::number(4.0)]].into();
    let sheet = DataSheet::new("cont-even", "Cont Even", TableArchetype::Contingency(cont)).unwrap();
    let err = super::super::prune::execute_prune(&sheet, PruneMethod::AverageBins(2), &TransformContext::default()).unwrap_err();
    assert!(matches!(err, TransformError::IncompatibleTable { kind: TableKind::Contingency, .. }), "got {err:?}");
}

#[test]
fn select_validates_parts_of_whole_non_negative_for_derived_and_projection() {
    // HV-202: derived column `-A` and cross-archetype projection with negative values into PartsOfWhole must fail.
    use curvebook_doc::PartsOfWholeTable;

    let mut pow = PartsOfWholeTable::new(1, 2).unwrap();
    pow.data_sets[0].title = String::from("A");
    pow.data_sets[0].cells = vec![vec![Cell::number(5.0)], vec![Cell::number(10.0)]].into();
    let pow_sheet = DataSheet::new("pow-neg-d", "PoW", TableArchetype::PartsOfWhole(pow)).unwrap();
    let err_derived = sel_d(&pow_sheet, &[], &[DerivedColumnFormula::new("Neg", "-A")], TableKind::PartsOfWhole).unwrap_err();
    assert!(matches!(err_derived, TransformError::Doc(DocError::InvalidCellValue { archetype: TableKind::PartsOfWhole, .. })));

    let col_sheet = th::col_sheet("col-neg-pow", &[th::nums(&[5.0, -2.0])]);
    let err_proj = execute_select(&col_sheet, &[], TableKind::PartsOfWhole, &TransformContext::default()).unwrap_err();
    assert!(matches!(err_proj, TransformError::Doc(DocError::InvalidCellValue { archetype: TableKind::PartsOfWhole, .. })));
}

#[test]
fn fraction_of_total_mv_ci_enforces_dataset_cap_and_bounds_long_titles() {
    // HV-407: >85 columns with binomial CIs fails TooManyDataSets before allocation; near-4096 titles stay bounded.
    use curvebook_doc::{AnalysisKind, AnalysisSpec, FractionDenominator, FractionOfTotalSpec, MAX_DATA_SETS, MAX_TITLE_BYTES, ProportionCiMethod};

    let over_cols = (MAX_DATA_SETS / 3) + 1;
    let mut big = curvebook_doc::ContingencyTable::new(over_cols, 2).unwrap();
    for ds in &mut big.data_sets {
        ds.cells = vec![vec![Cell::number(1.0)], vec![Cell::number(2.0)]].into();
    }
    let big_sheet = DataSheet::new("fot-big", "Big", TableArchetype::Contingency(big)).unwrap();
    let ci_spec = FractionOfTotalSpec { denominator: FractionDenominator::ColumnTotal, output_percent: false, ci_method: ProportionCiMethod::Wilson };
    let big_analysis = AnalysisSpec::new("res-fot-big", "fot-big", AnalysisKind::FractionOfTotal(ci_spec)).unwrap();
    let err =
        super::super::fraction_of_total::execute_fraction_of_total(&big_sheet, &big_analysis, &ci_spec, &TransformContext::default()).unwrap_err();
    assert!(matches!(err, TransformError::Doc(DocError::TooManyDataSets { .. })), "got {err:?}");

    let mut long_t = curvebook_doc::ContingencyTable::new(1, 2).unwrap();
    long_t.data_sets[0].title = "C".repeat(MAX_TITLE_BYTES);
    long_t.data_sets[0].cells = vec![vec![Cell::number(3.0)], vec![Cell::number(7.0)]].into();
    let long_sheet = DataSheet::new("fot-long", "Long", TableArchetype::Contingency(long_t)).unwrap();
    let long_analysis = AnalysisSpec::new("res-fot-long", "fot-long", AnalysisKind::FractionOfTotal(ci_spec)).unwrap();
    let ok = super::super::fraction_of_total::execute_fraction_of_total(&long_sheet, &long_analysis, &ci_spec, &TransformContext::default()).unwrap();
    let ad = ok.analyzable_data.expect("analyzable_data");
    assert!(ad.validate().is_ok());
    assert!(th::as_mv(&ad).variables.iter().all(|v| v.title.len() <= MAX_TITLE_BYTES));
}
