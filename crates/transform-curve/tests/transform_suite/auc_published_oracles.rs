//! Published worked-example oracles for area under the curve (AUC) with destructive sampling.
//!
//! References:
//! - Bailer, A. J. (1988). Testing for the equality of area under the curves when using
//!   destructive measurement techniques. *Journal of Pharmacokinetics and Biopharmaceutics*
//!   16(3):303–309. <https://doi.org/10.1007/BF01062139>

use curvebook_doc::{AreaUnderCurveSpec, AucBaseline, AucReplicateMode, Cell, DataSheet, SubcolumnMode, TableArchetype, XyTable};
use curvebook_testkit::oracle::{ActualValue, CaseFile};
use curvebook_transform_curve::curve::execute_area_under_curve;

use crate::auc::auc_spec;

const AUC_PUBLISHED_ORACLES: &str = include_str!("../../../transform/tests/oracles/auc_published.json");
const PER_SUBJECT_AUC_ORACLES: &str = include_str!("../../../transform/tests/oracles/per_subject_auc.json");

#[test]
fn bailer_1988_table1_benzene_metabolite_auc_and_se_oracle() {
    let cf = CaseFile::from_json_str("crates/transform/tests/oracles/auc_published.json", AUC_PUBLISHED_ORACLES).unwrap();
    let case_ids = ["bailer_1988_50ppm_6hr", "bailer_1988_150ppm_2hr", "bailer_1988_600ppm_0p5hr"];
    let first_case = cf.case(case_ids[0]).unwrap();
    let times = first_case.input_f64_vec(&cf.file, "times").unwrap();

    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(4), case_ids.len(), times.len()).unwrap();
    for (r, &t) in times.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(t)).unwrap();
    }
    for (c, case_id) in case_ids.iter().enumerate() {
        let case = cf.case(case_id).unwrap();
        xy.data_sets[c].title = case.input_str(&cf.file, "title").unwrap().to_owned();
        let rows = case.input_f64_matrix(&cf.file, "replicates").unwrap();
        for (r, reps) in rows.iter().enumerate() {
            xy.data_sets[c].cells[r] = reps.iter().map(|&v| Cell::number(v)).collect();
        }
    }

    let sheet = DataSheet::new("bailer-1988", "Bailer 1988 Table I", TableArchetype::Xy(xy)).unwrap();
    let spec = AreaUnderCurveSpec { independent_time_points: true, ..AreaUnderCurveSpec::default() };
    let analysis = auc_spec("bailer-1988", spec.clone()).unwrap();
    let res = execute_area_under_curve(&sheet, &analysis, &spec).unwrap();

    for (c, case_id) in case_ids.iter().enumerate() {
        let auc = res.lookup_scalar("NetArea", Some(c)).expect("NetArea scalar");
        let se = res.lookup_scalar("NetAreaSe", Some(c)).expect("Bailer NetAreaSe scalar");
        cf.assert_case(case_id, &[("published_auc", auc.into()), ("published_se", se.into()), ("exact_auc", auc.into()), ("exact_se", se.into())]);
    }
}

#[test]
fn d1_oracle_per_subject_auc_and_missing_timepoints() {
    let cf = CaseFile::from_json_str("crates/transform/tests/oracles/per_subject_auc.json", PER_SUBJECT_AUC_ORACLES).unwrap();

    // 1. Complete 2-group longitudinal PK table (Control vs Drug, 4 subjects each) + analyzable Column output.
    let c1 = cf.case("per_subject_complete_two_group_pk").unwrap();
    let times1 = c1.input_f64_vec(&cf.file, "times").unwrap();
    let ctrl_rows = c1.input_f64_matrix(&cf.file, "control").unwrap();
    let drug_rows = c1.input_f64_matrix(&cf.file, "drug").unwrap();
    let mut xy1 = XyTable::new(SubcolumnMode::RawReplicates(4), 2, times1.len()).unwrap();
    xy1.data_sets[0].title = String::from("Control");
    xy1.data_sets[1].title = String::from("Drug");
    for (r, &t) in times1.iter().enumerate() {
        xy1.set_x_cell(r, Cell::number(t)).unwrap();
        xy1.data_sets[0].cells[r] = ctrl_rows[r].iter().map(|&v| Cell::number(v)).collect();
        xy1.data_sets[1].cells[r] = drug_rows[r].iter().map(|&v| Cell::number(v)).collect();
    }
    let sheet1 = DataSheet::new("pk-2g", "Longitudinal PK", TableArchetype::Xy(xy1)).unwrap();
    let mut spec1 = AreaUnderCurveSpec::default();
    spec1.set_replicate_mode(AucReplicateMode::PerSubject);
    let analysis1 = auc_spec("pk-2g", spec1.clone()).unwrap();
    let res1 = execute_area_under_curve(&sheet1, &analysis1, &spec1).unwrap();

    let derived1 = res1.analyzable_data.as_ref().expect("per-subject AUC must emit analyzable Column sheet");
    let sum_tab1 = res1.tabs.iter().find(|t| t.id == "auc-summary").expect("auc-summary tab");
    assert_eq!(&sum_tab1.column_headers[..5], &["Mean AUC", "95% CI", "N", "SD", "SEM"]);
    let TableArchetype::Column(col1) = &derived1.archetype else {
        panic!("expected Column analyzable_data, got {:?}", derived1.archetype);
    };
    assert_eq!(col1.data_sets.len(), 2);
    assert_eq!(col1.data_sets[0].title, "Control");
    assert_eq!(col1.data_sets[1].title, "Drug");

    let mut actual1: Vec<(String, ActualValue)> = Vec::new();
    for s in 0..4 {
        let ctrl_v = col1.data_sets[0].cells[s][0].active_number().expect("ctrl subject AUC");
        let drug_v = col1.data_sets[1].cells[s][0].active_number().expect("drug subject AUC");
        actual1.push((format!("ctrl_subj_{s}"), ctrl_v.into()));
        actual1.push((format!("drug_subj_{s}"), drug_v.into()));
    }
    for (prefix, ds_idx) in [("ctrl", 0usize), ("drug", 1usize)] {
        actual1.push((format!("{prefix}_n"), res1.lookup_scalar("NSubjects", Some(ds_idx)).unwrap().into()));
        actual1.push((format!("{prefix}_mean"), res1.lookup_scalar("MeanAuc", Some(ds_idx)).unwrap().into()));
        actual1.push((format!("{prefix}_sd"), res1.lookup_scalar("AucSd", Some(ds_idx)).unwrap().into()));
        actual1.push((format!("{prefix}_sem"), res1.lookup_scalar("AucSem", Some(ds_idx)).unwrap().into()));
        actual1.push((format!("{prefix}_ci_lo"), res1.lookup_scalar("AucCiLower", Some(ds_idx)).unwrap().into()));
        actual1.push((format!("{prefix}_ci_hi"), res1.lookup_scalar("AucCiUpper", Some(ds_idx)).unwrap().into()));
    }
    // Downstream Welch t is validated end-to-end in curvebook-engine; assert all 20 AUC + summary oracles here.
    for (name, val) in &actual1 {
        let assertion = c1.assertions.iter().find(|a| a.name == *name).unwrap_or_else(|| panic!("missing oracle {name}"));
        let ActualValue::Float(got) = *val else { panic!("expected float") };
        let curvebook_testkit::oracle::ExpectedValue::Float(exp) = assertion.expected else {
            panic!("expected Float oracle for {name}");
        };
        assert!((got - exp).abs() <= 1e-11 + 1e-11 * exp.abs(), "{name}: got {got}, expected {exp}");
    }

    // 2. Interior missing timepoint bridged (subj 1) + endpoint missing excluded (subj 3).
    let c2 = cf.case("per_subject_missing_interior_and_endpoint").unwrap();
    let times2 = c2.input_f64_vec(&cf.file, "times").unwrap();
    let rows2 = c2.inputs.get("rows").and_then(|v| v.as_array()).unwrap();
    let mut xy2 = XyTable::new(SubcolumnMode::RawReplicates(4), 1, times2.len()).unwrap();
    xy2.data_sets[0].title = String::from("Cohort");
    for (r, &t) in times2.iter().enumerate() {
        xy2.set_x_cell(r, Cell::number(t)).unwrap();
        let row_arr = rows2[r].as_array().unwrap();
        xy2.data_sets[0].cells[r] = row_arr.iter().map(|v| v.as_f64().map_or_else(Cell::empty, Cell::number)).collect();
    }
    let sheet2 = DataSheet::new("pk-miss", "Missing Timepoints", TableArchetype::Xy(xy2)).unwrap();
    let analysis2 = auc_spec("pk-miss", spec1.clone()).unwrap();
    let res2 = execute_area_under_curve(&sheet2, &analysis2, &spec1).unwrap();
    let TableArchetype::Column(col2) = &res2.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected Column analyzable_data");
    };
    assert!(col2.data_sets[0].cells[3][0].active_number().is_none(), "subject missing endpoint must be empty in analyzable_data");
    cf.assert_case(
        "per_subject_missing_interior_and_endpoint",
        &[
            ("subj_0", col2.data_sets[0].cells[0][0].active_number().unwrap().into()),
            ("subj_1_bridged", col2.data_sets[0].cells[1][0].active_number().unwrap().into()),
            ("subj_2", col2.data_sets[0].cells[2][0].active_number().unwrap().into()),
            ("n_subjects", res2.lookup_scalar("NSubjects", Some(0)).unwrap().into()),
            ("omitted_subjects", res2.lookup_scalar("OmittedSubjects", Some(0)).unwrap().into()),
            ("bridged_missing", res2.lookup_scalar("BridgedMissingTimepoints", Some(0)).unwrap().into()),
            ("mean", res2.lookup_scalar("MeanAuc", Some(0)).unwrap().into()),
            ("sd", res2.lookup_scalar("AucSd", Some(0)).unwrap().into()),
            ("sem", res2.lookup_scalar("AucSem", Some(0)).unwrap().into()),
            ("ci_lo", res2.lookup_scalar("AucCiLower", Some(0)).unwrap().into()),
            ("ci_hi", res2.lookup_scalar("AucCiUpper", Some(0)).unwrap().into()),
        ],
    );
    assert!(
        res2.checklist.iter().any(|c| c.assumption.contains("endpoint") || c.explanation.contains("Excluded")),
        "missing-endpoint omission must emit checklist diagnostic"
    );

    // 3. Partial window [1.5, 10.0] with FirstPoint baseline.
    let c3 = cf.case("per_subject_partial_window_first_point").unwrap();
    let times3 = c3.input_f64_vec(&cf.file, "times").unwrap();
    let rows3 = c3.input_f64_matrix(&cf.file, "rows").unwrap();
    let mut xy3 = XyTable::new(SubcolumnMode::RawReplicates(3), 1, times3.len()).unwrap();
    xy3.data_sets[0].title = String::from("Partial");
    for (r, &t) in times3.iter().enumerate() {
        xy3.set_x_cell(r, Cell::number(t)).unwrap();
        xy3.data_sets[0].cells[r] = rows3[r].iter().map(|&v| Cell::number(v)).collect();
    }
    let sheet3 = DataSheet::new("pk-win", "Windowed", TableArchetype::Xy(xy3)).unwrap();
    let mut spec3 = AreaUnderCurveSpec { baseline: AucBaseline::FirstPoint, x_min: Some(1.5), x_max: Some(10.0), ..AreaUnderCurveSpec::default() };
    spec3.set_replicate_mode(AucReplicateMode::PerSubject);
    let analysis3 = auc_spec("pk-win", spec3.clone()).unwrap();
    let res3 = execute_area_under_curve(&sheet3, &analysis3, &spec3).unwrap();
    let TableArchetype::Column(col3) = &res3.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected Column analyzable_data");
    };
    cf.assert_case(
        "per_subject_partial_window_first_point",
        &[
            ("subj_0", col3.data_sets[0].cells[0][0].active_number().unwrap().into()),
            ("subj_1", col3.data_sets[0].cells[1][0].active_number().unwrap().into()),
            ("subj_2", col3.data_sets[0].cells[2][0].active_number().unwrap().into()),
            ("mean", res3.lookup_scalar("MeanAuc", Some(0)).unwrap().into()),
            ("sd", res3.lookup_scalar("AucSd", Some(0)).unwrap().into()),
            ("sem", res3.lookup_scalar("AucSem", Some(0)).unwrap().into()),
            ("ci_lo", res3.lookup_scalar("AucCiLower", Some(0)).unwrap().into()),
            ("ci_hi", res3.lookup_scalar("AucCiUpper", Some(0)).unwrap().into()),
        ],
    );

    // 4. Degenerate & legacy compatibility checks.
    for bad_mode in [SubcolumnMode::Single, SubcolumnMode::RawReplicates(1), SubcolumnMode::MeanSdN] {
        let mut xy_bad = XyTable::new(bad_mode, 1, 3).unwrap();
        for r in 0..3 {
            xy_bad.set_x_cell(r, Cell::number(r as f64)).unwrap();
            xy_bad.data_sets[0].cells[r][0] = Cell::number((r + 1) as f64);
        }
        let s_bad = DataSheet::new("bad", "Bad", TableArchetype::Xy(xy_bad)).unwrap();
        let a_bad = auc_spec("bad", spec1.clone()).unwrap();
        assert!(execute_area_under_curve(&s_bad, &a_bad, &spec1).is_err(), "PerSubject must reject {bad_mode:?}");
    }

    // Legacy `independent_time_points` compat when `replicate_mode: None`.
    let legacy_row = AreaUnderCurveSpec { independent_time_points: false, replicate_mode: None, ..AreaUnderCurveSpec::default() };
    let legacy_bailer = AreaUnderCurveSpec { independent_time_points: true, replicate_mode: None, ..AreaUnderCurveSpec::default() };
    assert_eq!(legacy_row.effective_replicate_mode(), AucReplicateMode::RowMeanOnly);
    assert_eq!(legacy_bailer.effective_replicate_mode(), AucReplicateMode::IndependentCohortsBailer);
}

#[test]
fn per_subject_auc_column_sheet_row_titles_require_cross_dataset_consensus() {
    let make_two_dataset_xy = |titles_a: [&str; 2], titles_b: [&str; 2]| {
        let mut xy = XyTable::new(SubcolumnMode::RawReplicates(2), 2, 3).unwrap();
        xy.data_sets[0].title = String::from("Group A");
        xy.data_sets[1].title = String::from("Group B");
        xy.data_sets[0].subcolumn_titles = titles_a.iter().map(|s| (*s).to_owned()).collect();
        xy.data_sets[1].subcolumn_titles = titles_b.iter().map(|s| (*s).to_owned()).collect();
        for r in 0..3 {
            xy.set_x_cell(r, Cell::number(r as f64)).unwrap();
            for s in 0..2 {
                xy.data_sets[0].cells[r][s] = Cell::number((r + s + 1) as f64);
                xy.data_sets[1].cells[r][s] = Cell::number((r + s + 3) as f64);
            }
        }
        DataSheet::new("xy-titles", "Titles", TableArchetype::Xy(xy)).unwrap()
    };

    let mut spec = AreaUnderCurveSpec::default();
    spec.set_replicate_mode(AucReplicateMode::PerSubject);
    let analysis = auc_spec("xy-titles", spec.clone()).unwrap();

    // Distinct subject titles across datasets -> neutral labels ("Subject 1", "Subject 2").
    let res_diff = execute_area_under_curve(&make_two_dataset_xy(["Mouse A", "Mouse B"], ["Rat 1", "Rat 2"]), &analysis, &spec).unwrap();
    let TableArchetype::Column(col_diff) = &res_diff.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected Column analyzable_data");
    };
    assert_eq!(col_diff.row_titles, vec!["Subject 1", "Subject 2"]);

    // Matching subject titles across all datasets -> preserved verbatim.
    let res_same = execute_area_under_curve(&make_two_dataset_xy(["Donor 1", "Donor 2"], ["Donor 1", "Donor 2"]), &analysis, &spec).unwrap();
    let TableArchetype::Column(col_same) = &res_same.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected Column analyzable_data");
    };
    assert_eq!(col_same.row_titles, vec!["Donor 1", "Donor 2"]);

    // Partial agreement (row 0 matches, row 1 blank in dataset 1) -> row 0 keeps title, row 1 neutral.
    let res_partial = execute_area_under_curve(&make_two_dataset_xy(["Mouse A", "Mouse B"], ["Mouse A", ""]), &analysis, &spec).unwrap();
    let TableArchetype::Column(col_partial) = &res_partial.analyzable_data.as_ref().unwrap().archetype else {
        panic!("expected Column analyzable_data");
    };
    assert_eq!(col_partial.row_titles, vec!["Mouse A", "Subject 2"]);
}
