use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CiBound, CurveSamplePoint, DescriptiveSpec, FittedCurveOverlay, PairwiseComparisonRecord, ResultCell,
    ResultCellDetail, ResultScalarEntry, ResultSheet, ResultTab, ResultTabKind,
};

use super::{ResourceError, validate_filtered_result_floats};

fn populated_finite_result_sheet() -> ResultSheet {
    let spec = AnalysisSpec::new("res-1", "xy-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
    let mut sheet = ResultSheet::new(spec).expect("result sheet");
    sheet.scalars.push(ResultScalarEntry { key: String::from("mean"), data_set_index: Some(0), value: 1.5, units: None });
    sheet.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Val"), String::from("CI"), String::from("P")],
        row_labels: vec![String::from("Row 1")],
        rows: vec![vec![
            ResultCell::Number { value: 2.5, prefix: None, units: None },
            ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.5), upper: CiBound::Finite(4.5) },
            ResultCell::PValue { raw: 0.04, formatted: String::from("0.04"), stars: String::from("*") },
        ]],
        footnotes: Vec::new(),
    });
    sheet.pairwise_comparisons.push(PairwiseComparisonRecord {
        group_a: 0,
        group_b: 1,
        label_a: String::from("A"),
        label_b: String::from("B"),
        estimate_diff: Some(1.25),
        raw_p_or_q: 0.02,
        is_fdr_q: false,
        significant: true,
        ci_lower: None,
        ci_upper: None,
        ci_coverage: None,
        standard_error: None,
    });
    sheet.fitted_curves.push(FittedCurveOverlay {
        data_set_index: 0,
        equation_id: String::from("linear"),
        converged: true,
        ambiguous: false,
        points: vec![CurveSamplePoint { x: 1.0, y: 2.0, ci_lower: Some(1.5), ci_upper: Some(2.5), pred_lower: Some(1.0), pred_upper: Some(3.0) }],
    });
    sheet.cell_details.push(ResultCellDetail {
        tab_id: String::from("summary"),
        row: 0,
        col: 0,
        raw_value: Some(2.5),
        detail: String::from("finite iterate"),
    });
    sheet
}

#[test]
fn validate_filtered_result_floats_accepts_all_finite_fields_and_rejects_each_non_finite_field_independently() {
    let base = populated_finite_result_sheet();
    assert!(validate_filtered_result_floats(&base).is_ok(), "all-finite sheet must pass");

    let assert_rejected = |sheet: &ResultSheet, expected_substr: &str, label: &str| {
        let err = validate_filtered_result_floats(sheet).expect_err(label);
        match err {
            ResourceError::Internal(msg) => {
                assert!(msg.contains(expected_substr), "{label}: expected `{expected_substr}` in `{msg}`");
            }
            other => panic!("{label}: expected ResourceError::Internal, got {other:?}"),
        }
    };

    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        // 1. scalars[idx].value
        let mut s = base.clone();
        if let Some(entry) = s.scalars.first_mut() {
            entry.value = bad;
        }
        assert_rejected(&s, "scalars[0]", "non-finite scalar");

        // 2. ResultCell::Number
        let mut s = base.clone();
        if let Some(tab) = s.tabs.first_mut()
            && let Some(row) = tab.rows.first_mut()
            && let Some(cell) = row.first_mut()
        {
            *cell = ResultCell::Number { value: bad, prefix: None, units: None };
        }
        assert_rejected(&s, "tab[summary][0][0]", "non-finite ResultCell::Number");

        // 3. ResultCell::ConfidenceInterval lower only
        let mut s = base.clone();
        if let Some(tab) = s.tabs.first_mut()
            && let Some(row) = tab.rows.first_mut()
            && let Some(cell) = row.get_mut(1)
        {
            *cell = ResultCell::ConfidenceInterval { lower: CiBound::Finite(bad), upper: CiBound::Finite(4.5) };
        }
        assert_rejected(&s, "tab[summary][0][1]", "non-finite CI lower");

        // 4. ResultCell::ConfidenceInterval upper only
        let mut s = base.clone();
        if let Some(tab) = s.tabs.first_mut()
            && let Some(row) = tab.rows.first_mut()
            && let Some(cell) = row.get_mut(1)
        {
            *cell = ResultCell::ConfidenceInterval { lower: CiBound::Finite(0.5), upper: CiBound::Finite(bad) };
        }
        assert_rejected(&s, "tab[summary][0][1]", "non-finite CI upper");

        // 5. ResultCell::PValue
        let mut s = base.clone();
        if let Some(tab) = s.tabs.first_mut()
            && let Some(row) = tab.rows.first_mut()
            && let Some(cell) = row.get_mut(2)
        {
            *cell = ResultCell::PValue { raw: bad, formatted: String::from("0.04"), stars: String::from("*") };
        }
        assert_rejected(&s, "tab[summary][0][2]", "non-finite PValue");

        // 6. pairwise_comparisons raw_p_or_q only
        let mut s = base.clone();
        if let Some(cmp) = s.pairwise_comparisons.first_mut() {
            cmp.raw_p_or_q = bad;
        }
        assert_rejected(&s, "pairwise_comparisons[0]", "non-finite pairwise raw_p_or_q");

        // 7. pairwise_comparisons estimate_diff only
        let mut s = base.clone();
        if let Some(cmp) = s.pairwise_comparisons.first_mut() {
            cmp.estimate_diff = Some(bad);
        }
        assert_rejected(&s, "pairwise_comparisons[0]", "non-finite pairwise estimate_diff");

        // 8-13. fitted_curves[0].points[0] fields independently
        type PointMutator = fn(&mut CurveSamplePoint, f64);
        let point_mutators: [(&str, PointMutator); 6] = [
            ("curve.x", |pt, v| pt.x = v),
            ("curve.y", |pt, v| pt.y = v),
            ("curve.ci_lower", |pt, v| pt.ci_lower = Some(v)),
            ("curve.ci_upper", |pt, v| pt.ci_upper = Some(v)),
            ("curve.pred_lower", |pt, v| pt.pred_lower = Some(v)),
            ("curve.pred_upper", |pt, v| pt.pred_upper = Some(v)),
        ];
        for (label, mutate) in point_mutators {
            let mut s = base.clone();
            if let Some(curve) = s.fitted_curves.first_mut()
                && let Some(pt) = curve.points.first_mut()
            {
                mutate(pt, bad);
            }
            assert_rejected(&s, "fitted_curves[0].points[0]", label);
        }

        // 14. cell_details[0].raw_value
        let mut s = base.clone();
        if let Some(detail) = s.cell_details.first_mut() {
            detail.raw_value = Some(bad);
        }
        assert_rejected(&s, "cell_details[0].raw_value", "non-finite cell_details.raw_value");
    }
}

#[test]
fn headless_sheet_uri_missing_tab_id_returns_not_found() {
    let mut doc = curvebook_doc::ProjectDocument::new("Tab Lookup").expect("valid doc");
    doc.result_sheets.push(populated_finite_result_sheet());

    assert!(super::read_resource(&doc, "sheet://res-1?tab_id=summary").is_ok());
    let err = super::read_resource(&doc, "sheet://res-1?tab_id=typo").expect_err("missing tab_id must return NotFound");
    match err {
        ResourceError::NotFound(msg) => {
            assert!(msg.contains("typo"), "expected missing tab_id in message: {msg}");
            assert!(msg.contains("summary"), "expected available tab_ids in message: {msg}");
        }
        other => panic!("expected ResourceError::NotFound, got {other:?}"),
    }
}
