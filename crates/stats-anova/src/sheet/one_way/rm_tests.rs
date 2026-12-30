#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{RmOneWayRemlSummaryOpts, emit_rm_one_way_reml_anova_summary};
use crate::results::FactorialAnovaTerm;
use curvebook_doc::{AnalysisKind, AnalysisSpec, OneWayAnovaSpec, PValueFormat, ResultCell, ResultSheet, SheetId};
use curvebook_math::ConfidenceLevel;

#[test]
fn rm_one_way_reml_summary_omits_f_and_p_when_undefined() {
    let spec = AnalysisSpec::new(SheetId::new("res"), SheetId::new("data"), AnalysisKind::OneWayAnova(OneWayAnovaSpec::default())).unwrap();
    let mut out = ResultSheet::new(spec).unwrap();
    let trt_term = FactorialAnovaTerm {
        name: String::from("Treatment (between columns)"),
        ss: 0.0,
        df: 0.0,
        ms: 0.0,
        f_statistic: None,
        p_value: None,
        den_df: None,
        partial_eta_squared: None,
        partial_eta_squared_ci: None,
        eta_squared: None,
    };
    emit_rm_one_way_reml_anova_summary(
        &mut out,
        &trt_term,
        RmOneWayRemlSummaryOpts {
            sigma2_e: 1.5,
            denom_df: 10.0,
            compute_effect_sizes: true,
            is_lognormal: false,
            is_non_reml_fallback: false,
            unapplied_sphericity_under_cs: None,
            confidence: ConfidenceLevel::DEFAULT_95,
            p_fmt: PValueFormat::default(),
        },
    );
    assert!(out.scalars.iter().all(|s| s.key != "F (treatment)" && s.key != "P value"), "must not fabricate F/P scalars: {:?}", out.scalars);
    let tab = out.tabs.iter().find(|t| t.id == "rm-one-way-anova").expect("rm-one-way-anova tab");
    assert_eq!(tab.rows[0][3], ResultCell::Empty, "F cell must be Empty");
    assert_eq!(tab.rows[0][4], ResultCell::Empty, "P cell must be Empty");
}
