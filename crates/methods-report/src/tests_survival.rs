use super::{ReportFormat, ReportScope, generate_methods_report_with_scope};
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, ResultSheet, ResultStatus, ResultTab, ResultTabKind,
    SheetId, TableArchetype,
};

#[test]
fn cox_non_nested_lrt_omission_is_honest() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{ModelFormulaSpec, SurvivalAnalysisSpec};
    let mut doc = ProjectDocument::new("Survival Sibling Honesty")?;
    let ds = DataSheet::new("col-1", "Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4)?))?;
    doc.add_data_sheet(ds)?;
    let mut cox_rs = ResultSheet::new(AnalysisSpec::new(
        "r-cox",
        "col-1",
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![0, 1],
            reference_levels: Vec::new(),
            tie_method: curvebook_doc::CoxTieMethod::Efron,
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: Some(ModelFormulaSpec::default()),
            emit_cox_snell_residuals: false,
            ci_method: curvebook_doc::RegressionCiMethod::Wald,
            treat_other_as: Default::default(),
            status_codes: None,
        }),
    )?)?;
    cox_rs.status = ResultStatus::UpToDate;
    cox_rs.tabs.push(ResultTab {
        id: String::from("cox-nested-comparison"),
        title: String::from("Nested Cox"),
        kind: ResultTabKind::ModelComparison,
        column_headers: vec![String::from("Value")],
        row_labels: Vec::new(),
        rows: Vec::new(),
        footnotes: vec![String::from("Nested Cox LRT omitted because models are not nested.")],
    });
    doc.add_result_sheet(cox_rs)?;
    let cox_txt = generate_methods_report_with_scope(&doc, &SheetId::new("r-cox"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(
        cox_txt.contains("omitted because the candidate models were not nested") && !cox_txt.contains("evaluated a partial-likelihood ratio test"),
        "{cox_txt}"
    );
    Ok(())
}

/// `CB-2138`: the reference sentence appears only when the reference sets the hazard ratio's direction.
#[test]
fn km_reference_sentence_needs_a_hazard_ratio_it_directs() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{MultiplicitySpec, StableGroupRef, SurvivalAnalysisSpec};
    for (tab_id, pairs, expected) in [
        ("hazard-ratio", None, true),
        ("survival-pairwise", None, true),
        ("survival-pairwise", Some(vec![(0, 1)]), false),
        ("km-summary", None, false),
    ] {
        let mut doc = ProjectDocument::new("KM reference")?;
        let mut table = curvebook_doc::SurvivalTable::new(3, 2)?;
        table.cohorts[0].title = String::from("Vehicle");
        doc.add_data_sheet(DataSheet::new("s-1", "Data", TableArchetype::Survival(table))?)?;
        let kind = SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: MultiplicitySpec { selected_pairs: pairs.clone(), ..MultiplicitySpec::default() },
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            status_codes: None,
            treat_other_as: Default::default(),
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: Some(StableGroupRef::Column { index: 0 }),
            display_metric: None,
        };
        let mut rs = ResultSheet::new(AnalysisSpec::new("r-km", "s-1", AnalysisKind::Survival(kind))?)?;
        rs.status = ResultStatus::UpToDate;
        rs.tabs.push(ResultTab {
            id: String::from(tab_id),
            title: String::from(tab_id),
            kind: ResultTabKind::MainSummary,
            column_headers: vec![String::from("Value")],
            row_labels: Vec::new(),
            rows: Vec::new(),
            footnotes: Vec::new(),
        });
        doc.add_result_sheet(rs)?;
        let text = generate_methods_report_with_scope(&doc, &SheetId::new("r-km"), ReportFormat::PlainText, ReportScope::Methods)?;
        assert_eq!(text.contains("Hazard ratios use Vehicle as the reference"), expected, "{tab_id} {pairs:?}: {text}");
    }
    Ok(())
}
