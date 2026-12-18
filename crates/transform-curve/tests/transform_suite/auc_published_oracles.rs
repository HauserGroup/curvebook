//! Published worked-example oracles for area under the curve (AUC) with destructive sampling.
//!
//! References:
//! - Bailer, A. J. (1988). Testing for the equality of area under the curves when using
//!   destructive measurement techniques. *Journal of Pharmacokinetics and Biopharmaceutics*
//!   16(3):303–309. <https://doi.org/10.1007/BF01062139>

use curvebook_doc::{AreaUnderCurveSpec, Cell, DataSheet, SubcolumnMode, TableArchetype, XyTable};
use curvebook_testkit::oracle::CaseFile;
use curvebook_transform_curve::curve::execute_area_under_curve;

use crate::auc::auc_spec;

const AUC_PUBLISHED_ORACLES: &str = include_str!("../../../transform/tests/oracles/auc_published.json");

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
