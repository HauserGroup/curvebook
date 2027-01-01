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
            event_code: None,
            censored_code: None,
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
