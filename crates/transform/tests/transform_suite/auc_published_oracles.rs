//! Published worked-example oracles for area under the curve (AUC) with destructive sampling.
//!
//! References:
//! - Bailer, A. J. (1988). Testing for the equality of area under the curves when using
//!   destructive measurement techniques. *Journal of Pharmacokinetics and Biopharmaceutics*
//!   16(3):303–309. <https://doi.org/10.1007/BF01062139>

use curvebook_doc::{AreaUnderCurveSpec, Cell, DataSheet, SubcolumnMode, TableArchetype, XyTable};
use curvebook_testkit::assert_approx_eq;
use curvebook_transform::curve::execute_area_under_curve;

use crate::r17_7_auc::auc_spec;

const TOL: f64 = 1e-12;

#[test]
fn bailer_1988_table1_benzene_metabolite_auc_and_se_oracle() {
    // Published destructive-sampling oracle: Bailer, A. J. (1988),
    // "Testing for the Equality of Area Under the Curves When Using Destructive Measurement Techniques",
    // J. Pharmacokinet. Biopharm. 16(3):303-309, Table I & II (pp. 307-308).
    // Times: [0, 1.5, 3, 5, 8] hr; Bailer knot weights c = [0.75, 1.5, 1.75, 2.5, 1.5]; n = 4 mice/timepoint.
    let times = [0.0, 1.5, 3.0, 5.0, 8.0];
    let groups: [(&str, [[f64; 4]; 5], f64, f64); 3] = [
        (
            "50 ppm-6 hr",
            [
                [0.0658, 0.0320, 0.0338, 0.0438],
                [0.0059, 0.0030, 0.0084, 0.0080],
                [0.0000, 0.0017, 0.0028, 0.0055],
                [0.0000, 0.0037, 0.0000, 0.0000],
                [0.0000, 0.0000, 0.0000, 0.0000],
            ],
            0.049,
            0.007,
        ),
        (
            "150 ppm-2 hr",
            [
                [0.2287, 0.3824, 0.2402, 0.2373],
                [0.1252, 0.0446, 0.0638, 0.0511],
                [0.0182, 0.0000, 0.0117, 0.0126],
                [0.0000, 0.0440, 0.0039, 0.0040],
                [0.0000, 0.0000, 0.0000, 0.0000],
            ],
            0.362,
            0.047,
        ),
        (
            "600 ppm-0.5 hr",
            [
                [0.4285, 0.5180, 0.3690, 0.5428],
                [0.0983, 0.0928, 0.1128, 0.1157],
                [0.0234, 0.0311, 0.0344, 0.0349],
                [0.0032, 0.0052, 0.0049, 0.0000],
                [0.0000, 0.0000, 0.0000, 0.0000],
            ],
            0.568,
            0.032,
        ),
    ];

    let mut xy = XyTable::new(SubcolumnMode::RawReplicates(4), groups.len(), times.len()).unwrap();
    for (r, &t) in times.iter().enumerate() {
        xy.set_x_cell(r, Cell::number(t)).unwrap();
    }
    for (c, (title, rows, _, _)) in groups.iter().enumerate() {
        xy.data_sets[c].title = (*title).to_owned();
        for (r, reps) in rows.iter().enumerate() {
            xy.data_sets[c].cells[r] = reps.iter().map(|&v| Cell::number(v)).collect();
        }
    }

    let sheet = DataSheet::new("bailer-1988", "Bailer 1988 Table I", TableArchetype::Xy(xy)).unwrap();
    let spec = AreaUnderCurveSpec { independent_time_points: true, ..AreaUnderCurveSpec::default() };
    let analysis = auc_spec("bailer-1988", spec.clone()).unwrap();
    let res = execute_area_under_curve(&sheet, &analysis, &spec).unwrap();

    for (c, (title, _, pub_auc, pub_se)) in groups.iter().enumerate() {
        let auc = res.lookup_scalar("NetArea", Some(c)).expect("NetArea scalar");
        let se = res.lookup_scalar("NetAreaSe", Some(c)).expect("Bailer NetAreaSe scalar");
        assert_approx_eq(auc, *pub_auc, 5e-4, 0.0, &format!("Bailer 1988 published AUC ({title})"));
        assert_approx_eq(se, *pub_se, 5e-4, 0.0, &format!("Bailer 1988 published SE ({title})"));
    }
    // oracle: Bailer (1988) Table I (p. 308) exact eqs. (1)-(2) AUC & SE
    assert_approx_eq(res.lookup_scalar("NetArea", Some(0)).unwrap(), 0.049_062_5, TOL, 0.0, "50 ppm exact AUC");
    assert_approx_eq(res.lookup_scalar("NetArea", Some(1)).unwrap(), 0.361_906_25, TOL, 0.0, "150 ppm exact AUC");
    assert_approx_eq(res.lookup_scalar("NetArea", Some(2)).unwrap(), 0.568_256_25, TOL, 0.0, "600 ppm exact AUC");
    // oracle: Bailer (1988) Table I (p. 308) exact eq. (2) SE
    assert_approx_eq(res.lookup_scalar("NetAreaSe", Some(0)).unwrap(), 0.006_838_672_964_593_838, 1e-12, 0.0, "50 ppm exact SE");
    assert_approx_eq(res.lookup_scalar("NetAreaSe", Some(1)).unwrap(), 0.047_403_421_416_382_666, 1e-12, 0.0, "150 ppm exact SE");
    assert_approx_eq(res.lookup_scalar("NetAreaSe", Some(2)).unwrap(), 0.031_772_117_255_477_84, 1e-12, 0.0, "600 ppm exact SE");
}
