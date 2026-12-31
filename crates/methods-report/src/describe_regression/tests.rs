use curvebook_doc::{
    AnalysisKind, AnalysisSpec, Cell, ChecklistItem, ChecklistStatus, CiBound, CurveContrastFamily, CurveParameterContrastSpec, DataSheet,
    IdentifiabilityMode, NonlinearFitSpec, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTab, ResultTabKind, SheetId, SubcolumnMode,
    TableArchetype, XyTable,
};
use curvebook_fit::{HookContext, execute_analysis};
use curvebook_testkit::metamorphic::check_methods_report_honesty;

use crate::{ReportFormat, ReportScope, generate_methods_report, generate_methods_report_with_scope};

#[test]
fn nonlinear_methods_report_surfaces_omitted_contrasts_for_excluded_control() -> Result<(), Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::new("FitExcludedCtrl")?;
    doc.add_data_sheet(DataSheet::new("xy-1", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 3, 2)?))?)?;
    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.parameter_contrasts =
        Some(CurveParameterContrastSpec { family: CurveContrastFamily::VsControl { control_dataset_index: 0 }, ..Default::default() });
    let mut fit_rs = ResultSheet::new(AnalysisSpec::new("fit-1", "xy-1", AnalysisKind::NonlinearRegression(Box::new(nl)))?)?;
    fit_rs.status = ResultStatus::UpToDate;
    fit_rs.checklist.push(ChecklistItem {
        assumption: "Parameter contrasts (excluded control)".into(),
        status: ChecklistStatus::Warn,
        diagnostic_metric: None,
        explanation: "Pairwise parameter contrasts against control group `Vehicle` were omitted.".into(),
        remediation: None,
    });
    doc.add_result_sheet(fit_rs)?;
    let fit_txt = generate_methods_report(&doc, &SheetId::new("fit-1"), ReportFormat::PlainText)?;
    assert!(fit_txt.contains("Vehicle") && fit_txt.contains("omitted"), "{fit_txt}");
    Ok(())
}

fn xy_const_sheet(id: &str, xs: &[f64], ys: &[f64]) -> DataSheet {
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, xs.len()).expect("xy");
    xy.x_title = String::from("X");
    xy.data_sets[0].title = String::from("Y");
    for (r, (&x, &y)) in xs.iter().zip(ys).enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    DataSheet::new(SheetId::new(id), "XY", TableArchetype::Xy(xy)).expect("ds")
}

#[test]
fn wald_nonlinear_report_discloses_omitted_cis_on_constant_y_and_ambiguous_fits() {
    let ds_const = xy_const_sheet("xy-const-4pl", &[-9.0, -8.0, -7.0, -6.0, -5.0, -4.0], &[5.0; 6]);
    let ds_collinear = xy_const_sheet("xy-collinear", &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], &[2.1, 4.0, 6.2, 7.9, 10.1, 12.0]);

    let mut doc = ProjectDocument::new("F53 Nonlinear CI Honesty").expect("doc");
    doc.add_data_sheet(ds_const.clone()).expect("add const");
    doc.add_data_sheet(ds_collinear.clone()).expect("add collinear");

    // 1. Constant Y on 4PL with default Wald CIs (`profile_likelihood_ci == false`).
    let mut nl_4pl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_4pl.profile_likelihood_ci = false;
    let spec_4pl = AnalysisSpec::new("res-const-4pl", "xy-const-4pl", AnalysisKind::NonlinearRegression(Box::new(nl_4pl))).expect("spec");
    let res_4pl = execute_analysis(&spec_4pl, &ds_const, &HookContext::default()).expect("fit 4pl");
    doc.add_result_sheet(res_4pl.clone()).expect("add res");

    // 2. Ambiguous collinear custom model `Y = (A + B) * X` with Wald CIs (both IdentifyUnstableParameters & IdentifyAmbiguousFits).
    for (id, mode) in
        [("res-ambig-unstable", IdentifiabilityMode::IdentifyUnstableParameters), ("res-ambig-flag", IdentifiabilityMode::IdentifyAmbiguousFits)]
    {
        let mut nl = NonlinearFitSpec::new("custom_collinear");
        nl.custom_dsl = Some(String::from("Y = (A + B) * X"));
        nl.profile_likelihood_ci = false;
        nl.identifiability_mode = Some(mode);
        let spec = AnalysisSpec::new(id, "xy-collinear", AnalysisKind::NonlinearRegression(Box::new(nl))).expect("spec");
        let res = execute_analysis(&spec, &ds_collinear, &HookContext::default()).expect("fit ambig");
        doc.add_result_sheet(res).expect("add ambig");
    }

    // 3. Synthetic Status: Ambiguous sheet with all Unavailable / Empty / Unstable CI cells.
    let mut nl_syn = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    nl_syn.profile_likelihood_ci = false;
    let mut res_syn =
        ResultSheet::new(AnalysisSpec::new("res-syn-ambig", "xy-const-4pl", AnalysisKind::NonlinearRegression(Box::new(nl_syn))).expect("spec"))
            .expect("rs");
    res_syn.status = ResultStatus::UpToDate;
    res_syn.tabs.push(ResultTab {
        id: String::from("nonlinear_parameters"),
        title: String::from("Best-Fit Values & Confidence Intervals"),
        kind: ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![String::from("Best-fit value"), String::from("Std. Error"), String::from("95% Confidence Interval")],
        row_labels: vec![String::from("Bottom"), String::from("Top"), String::from("LogEC50")],
        rows: vec![
            vec![ResultCell::Text(String::from("Unstable")), ResultCell::Text(String::from("Unstable")), ResultCell::Text(String::from("Unstable"))],
            vec![
                ResultCell::Number { value: 5.0, prefix: Some(String::from("~")), units: None },
                ResultCell::Empty,
                ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable },
            ],
            vec![ResultCell::Empty, ResultCell::Empty, ResultCell::Empty],
        ],
        footnotes: vec![String::from("Status: Ambiguous \u{00b7} R\u{00b2} = N/A \u{00b7} DF = 2 \u{00b7} Sy.x = 0 \u{00b7} RSS = 0")],
    });
    doc.add_result_sheet(res_syn).expect("add syn");

    for id in ["res-const-4pl", "res-ambig-flag", "res-syn-ambig"] {
        let sid = SheetId::new(id);
        let sheet = doc.result_sheet(&sid).expect("sheet");
        let full = generate_methods_report(&doc, &sid, ReportFormat::PlainText).expect("full");
        let methods = generate_methods_report_with_scope(&doc, &sid, ReportFormat::PlainText, ReportScope::Methods).expect("methods");
        for (scope, txt) in [("full", full.as_str()), ("methods", methods.as_str())] {
            assert!(
                !txt.contains("Jacobian covariance matrix"),
                "{id}[{scope}] must not claim Wald CIs were computed when all CIs are unavailable/unstable:\n{txt}"
            );
            assert!(
                txt.contains("omitted") && (txt.contains("unavailable") || txt.contains("unstable") || txt.contains("ambiguous")),
                "{id}[{scope}] must disclose omitted/unavailable CIs:\n{txt}"
            );
            let violations = check_methods_report_honesty(sheet, txt);
            assert!(violations.is_empty(), "{id}[{scope}] honesty violations: {violations:?}");
        }
    }

    // 4. Partial identifiability (`Y = (A + B) * X` and `Y = A * X + 0 * B`, Wald, IdentifyUnstableParameters):
    // A has a finite CI while B is unstable -> must honestly state Wald CIs for identifiable parameters and omit unavailable/unstable ones.
    let mut nl_part = NonlinearFitSpec::new("custom_partial");
    nl_part.custom_dsl = Some(String::from("Y = A * X + 0 * B"));
    nl_part.profile_likelihood_ci = false;
    nl_part.identifiability_mode = Some(IdentifiabilityMode::IdentifyUnstableParameters);
    let spec_part = AnalysisSpec::new("res-partial", "xy-collinear", AnalysisKind::NonlinearRegression(Box::new(nl_part))).expect("spec");
    let res_part = execute_analysis(&spec_part, &ds_collinear, &HookContext::default()).expect("fit partial");
    doc.add_result_sheet(res_part).expect("add partial");
    for id in ["res-ambig-unstable", "res-partial"] {
        let sid = SheetId::new(id);
        let sheet = doc.result_sheet(&sid).expect("sheet");
        let part_methods = generate_methods_report_with_scope(&doc, &sid, ReportFormat::PlainText, ReportScope::Methods).expect("partial methods");
        assert!(part_methods.contains("Jacobian covariance matrix"), "{id}: must name Jacobian covariance for identifiable A: {part_methods}");
        assert!(part_methods.contains("unavailable/unstable"), "{id}: must note omitted unstable intervals: {part_methods}");
        let part_violations = check_methods_report_honesty(sheet, &part_methods);
        assert!(part_violations.is_empty(), "{id}: partial honesty violations: {part_violations:?}");
    }

    // 5. Constant-Y on straight_line (zero residual variance, Status: Converged, all CIs Unavailable)
    // must disclose omitted CIs under BOTH Wald and profile-likelihood specs.
    for (id, profile_ci) in [("res-const-line-wald", false), ("res-const-line-prof", true)] {
        let mut nl_line = NonlinearFitSpec::new("straight_line");
        nl_line.profile_likelihood_ci = profile_ci;
        let spec_line = AnalysisSpec::new(id, "xy-const-4pl", AnalysisKind::NonlinearRegression(Box::new(nl_line))).expect("spec");
        let res_line = execute_analysis(&spec_line, &ds_const, &HookContext::default()).expect("fit line");
        doc.add_result_sheet(res_line.clone()).expect("add line");
        let txt = generate_methods_report_with_scope(&doc, &SheetId::new(id), ReportFormat::PlainText, ReportScope::Methods).expect("methods");
        assert!(!txt.contains("Jacobian covariance matrix"), "{id} must not claim Wald CIs were computed: {txt}");
        assert!(!txt.contains("Venzon-Moolgavkar"), "{id} must not claim profile CIs were computed: {txt}");
        assert!(txt.contains("omitted"), "{id} must disclose omitted CIs: {txt}");
        assert!(check_methods_report_honesty(&res_line, &txt).is_empty());
    }
}

#[test]
fn f25_nonlinear_report_names_contrast_controls_mv_y_columns_per_dataset_constants_and_scalar_hooks() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{Cell, HookSource, LinearRegressionSpec, MultipleVariablesTable, ParameterRule, ParameterScope, ResultScalarEntry};

    use crate::{ReportScope, generate_methods_report_with_scope};

    // 12b + 12e: XY contrast control, PerDatasetConstant, and ResultScalar hooked constant use dataset names.
    let mut doc = ProjectDocument::new("FitNaming")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 2, 4)?;
    xy.data_sets[0].title = "Vehicle".into();
    xy.data_sets[1].title = "DrugX".into();
    doc.add_data_sheet(DataSheet::new("xy-1", "DoseResponse", TableArchetype::Xy(xy))?)?;
    let mut lin_spec = AnalysisSpec::new("lin-1", "xy-1", AnalysisKind::LinearRegression(LinearRegressionSpec::default()))?;
    lin_spec.custom_title = Some("Linear Fit".into());
    let mut lin_rs = ResultSheet::new(lin_spec)?;
    lin_rs.status = ResultStatus::UpToDate;
    doc.add_result_sheet(lin_rs)?;

    let mut nl = NonlinearFitSpec::new("straight_line");
    nl.parameter_contrasts =
        Some(CurveParameterContrastSpec { family: CurveContrastFamily::VsControl { control_dataset_index: 1 }, ..Default::default() });
    nl.parameter_rules = vec![
        ParameterRule {
            name: "Slope".into(),
            scope: ParameterScope::PerDatasetConstant(vec![(0, 1.5), (1, 2.5)]),
            lower_bound: None,
            upper_bound: None,
            initial_override: None,
        },
        ParameterRule {
            name: "YIntercept".into(),
            scope: ParameterScope::HookedConstant(HookSource::ResultScalar {
                result_sheet_id: SheetId::new("lin-1"),
                parameter_key: "YIntercept".into(),
                data_set_index: Some(1),
            }),
            lower_bound: None,
            upper_bound: None,
            initial_override: None,
        },
    ];
    let fit_rs = ResultSheet::new(AnalysisSpec::new("fit-xy", "xy-1", AnalysisKind::NonlinearRegression(Box::new(nl)))?)?;
    doc.add_result_sheet(fit_rs)?;
    for scope in [ReportScope::FullReport, ReportScope::Methods] {
        let txt = generate_methods_report_with_scope(&doc, &SheetId::new("fit-xy"), ReportFormat::PlainText, scope)?;
        assert!(txt.contains("versus control DrugX"), "12b ({scope:?}) must name control DrugX: {txt}");
        assert!(txt.contains("Vehicle = 1.5, DrugX = 2.5"), "12e XY PerDatasetConstant must name datasets ({scope:?}): {txt}");
        assert!(
            txt.contains("fitted scalar 'YIntercept' (DrugX) from 'Linear Fit'"),
            "12e ({scope:?}) must resolve ResultScalar dataset label & title: {txt}"
        );
    }

    // 12e (Column table): PerDatasetConstant prints column dataset titles rather than positional DS1/DS2.
    let mut col_tbl = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 2, 4)?;
    col_tbl.data_sets[0].title = "Placebo".into();
    col_tbl.data_sets[1].title = "Treated".into();
    doc.add_data_sheet(DataSheet::new("col-1", "ColResp", TableArchetype::Column(col_tbl))?)?;
    let mut nl_col = NonlinearFitSpec::new("straight_line");
    nl_col.parameter_rules = vec![ParameterRule {
        name: "Slope".into(),
        scope: ParameterScope::PerDatasetConstant(vec![(0, -6.0), (1, -4.0)]),
        lower_bound: None,
        upper_bound: None,
        initial_override: None,
    }];
    doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("fit-col", "col-1", AnalysisKind::NonlinearRegression(Box::new(nl_col)))?)?)?;
    for scope in [ReportScope::FullReport, ReportScope::Methods] {
        let txt = generate_methods_report_with_scope(&doc, &SheetId::new("fit-col"), ReportFormat::PlainText, scope)?;
        assert!(txt.contains("Placebo = -6, Treated = -4"), "12e Column PerDatasetConstant must name columns ({scope:?}): {txt}");
    }

    // 12c: MV NonlinearRegression single mv_y_column and multi mv_y_columns use Y variable titles (never X col 0 or "Group 1").
    let mut mv = MultipleVariablesTable::new(3, 4)?;
    mv.variables[0].title = "Dose".into();
    mv.variables[1].title = "Binding".into();
    mv.variables[2].title = "Inhibition".into();
    for r in 0..4 {
        mv.variables[0].cells[r] = Cell::number((r + 1) as f64);
        mv.variables[1].cells[r] = Cell::number((r + 2) as f64);
        mv.variables[2].cells[r] = Cell::number((r + 5) as f64);
    }
    doc.add_data_sheet(DataSheet::new("mv-nl", "MvNl", TableArchetype::MultipleVariables(mv))?)?;

    let mut nl_single = NonlinearFitSpec::new("straight_line");
    nl_single.mv_x_columns = vec![0];
    nl_single.mv_y_column = Some(1);
    let mut rs_single = ResultSheet::new(AnalysisSpec::new("fit-mv-single", "mv-nl", AnalysisKind::NonlinearRegression(Box::new(nl_single)))?)?;
    rs_single.status = ResultStatus::UpToDate;
    rs_single.scalars.push(ResultScalarEntry { key: "Slope".into(), value: 1.0, units: None, data_set_index: Some(0) });
    doc.add_result_sheet(rs_single)?;
    let txt_single = generate_methods_report(&doc, &SheetId::new("fit-mv-single"), ReportFormat::PlainText)?;
    assert!(txt_single.contains("[Binding]"), "12c single mv_y_column must label scalar as [Binding]: {txt_single}");
    assert!(!txt_single.contains("[Dose]"), "12c single mv_y_column must never label curve 0 as X col [Dose]: {txt_single}");

    let mut nl_multi = NonlinearFitSpec::new("straight_line");
    nl_multi.mv_x_columns = vec![0];
    nl_multi.mv_y_columns = vec![1, 2];
    nl_multi.parameter_contrasts =
        Some(CurveParameterContrastSpec { family: CurveContrastFamily::VsControl { control_dataset_index: 1 }, ..Default::default() });
    nl_multi.parameter_rules = vec![ParameterRule {
        name: "Slope".into(),
        scope: ParameterScope::PerDatasetConstant(vec![(0, 3.0), (1, 4.0)]),
        lower_bound: None,
        upper_bound: None,
        initial_override: None,
    }];
    let rs_multi = ResultSheet::new(AnalysisSpec::new("fit-mv-multi", "mv-nl", AnalysisKind::NonlinearRegression(Box::new(nl_multi)))?)?;
    doc.add_result_sheet(rs_multi)?;
    let txt_multi = generate_methods_report(&doc, &SheetId::new("fit-mv-multi"), ReportFormat::PlainText)?;
    assert!(txt_multi.contains("versus control Inhibition"), "12c multi mv_y_columns must name Inhibition: {txt_multi}");
    assert!(txt_multi.contains("Binding = 3, Inhibition = 4"), "12c/12e multi mv_y_columns PerDatasetConstant: {txt_multi}");
    assert!(!txt_multi.contains("Group 1") && !txt_multi.contains("Group 2"), "must not emit raw Group 1/2: {txt_multi}");
    Ok(())
}

#[test]
fn methods_report_discloses_persisted_fit_precision_classes() -> Result<(), Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::new("Fit Precision Report")?;
    let mut xy = curvebook_doc::XyTable::new(curvebook_doc::SubcolumnMode::Single, 2, 4)?;
    xy.data_sets[0].title = "ExactSeries".into();
    xy.data_sets[1].title = "SatSeries".into();
    doc.add_data_sheet(DataSheet::new("xy-fp", "XY", TableArchetype::Xy(xy))?)?;
    let nl = NonlinearFitSpec::new("straight_line");
    let mut rs = ResultSheet::new(AnalysisSpec::new("fit-fp", "xy-fp", AnalysisKind::NonlinearRegression(Box::new(nl)))?)?;
    rs.status = ResultStatus::UpToDate;
    rs.fit_precision_classes = vec![
        curvebook_doc::DatasetFitPrecision { data_set_index: 0, precision_class: curvebook_doc::FitPrecisionClass::ExactZeroResidual },
        curvebook_doc::DatasetFitPrecision { data_set_index: 1, precision_class: curvebook_doc::FitPrecisionClass::SaturatedZeroDf },
    ];
    doc.add_result_sheet(rs)?;
    let txt = generate_methods_report(&doc, &SheetId::new("fit-fp"), ReportFormat::PlainText)?;
    assert!(txt.contains("ExactSeries: exact zero-residual fit (df > 0)"), "got: {txt}");
    assert!(txt.contains("SatSeries: saturated fit (df = 0; not labeled exact)"), "got: {txt}");
    assert!(txt.contains("zero df alone does not imply an exact fit"), "got: {txt}");

    let lin_an = AnalysisSpec::new("lin-fp", "xy-fp", AnalysisKind::LinearRegression(curvebook_doc::LinearRegressionSpec::default()))?;
    let mut lin_rs = ResultSheet::new(lin_an)?;
    lin_rs.status = ResultStatus::UpToDate;
    lin_rs.fit_precision_classes =
        vec![curvebook_doc::DatasetFitPrecision { data_set_index: 1, precision_class: curvebook_doc::FitPrecisionClass::ExactZeroResidual }];
    doc.add_result_sheet(lin_rs)?;
    let lin_txt = generate_methods_report(&doc, &SheetId::new("lin-fp"), ReportFormat::PlainText)?;
    assert!(lin_txt.contains("SatSeries: exact zero-residual fit (df > 0)"), "linear report must use real column title from source_ds: {lin_txt}");

    let ki_an = AnalysisSpec::new("ki-rep", "xy-fp", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("one_site_fit_ki"))))?;
    let mut ki_rs = ResultSheet::new(ki_an)?;
    ki_rs.status = ResultStatus::UpToDate;
    doc.add_result_sheet(ki_rs)?;
    let ki_txt = generate_methods_report(&doc, &SheetId::new("ki-rep"), ReportFormat::PlainText)?;
    assert!(
        ki_txt.contains("log10 Ki scale")
            && ki_txt.contains("asymmetric confidence interval endpoints")
            && ki_txt.contains("Cheng & Prusoff 1973")
            && ki_txt.contains("Christopoulos 1998"),
        "got: {ki_txt}"
    );

    let mut ki_rob_spec = NonlinearFitSpec::new("one_site_fit_ki");
    ki_rob_spec.method = curvebook_doc::FitMethod::RobustCauchy;
    let mut ki_rob_rs = ResultSheet::new(AnalysisSpec::new("ki-rob", "xy-fp", AnalysisKind::NonlinearRegression(Box::new(ki_rob_spec)))?)?;
    ki_rob_rs.status = ResultStatus::UpToDate;
    doc.add_result_sheet(ki_rob_rs)?;
    let ki_rob_txt = generate_methods_report(&doc, &SheetId::new("ki-rob"), ReportFormat::PlainText)?;
    assert!(
        ki_rob_txt.contains("Confidence intervals were not reported") && !ki_rob_txt.contains("profile-likelihood limits"),
        "robust Ki report must not claim profile CIs: {ki_rob_txt}"
    );

    let mut ki_prof_spec = NonlinearFitSpec::new("one_site_fit_ki");
    ki_prof_spec.profile_likelihood_ci = true;
    let mut ki_prof_rs = ResultSheet::new(AnalysisSpec::new("ki-prof", "xy-fp", AnalysisKind::NonlinearRegression(Box::new(ki_prof_spec)))?)?;
    ki_prof_rs.status = ResultStatus::UpToDate;
    doc.add_result_sheet(ki_prof_rs)?;
    let ki_prof_txt = generate_methods_report(&doc, &SheetId::new("ki-prof"), ReportFormat::PlainText)?;
    assert!(ki_prof_txt.contains("preserving open profile-likelihood limits"), "got: {ki_prof_txt}");

    let mut ki_omit_rs = ResultSheet::new(AnalysisSpec::new(
        "ki-omit",
        "xy-fp",
        AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("one_site_fit_ki"))),
    )?)?;
    ki_omit_rs.status = ResultStatus::UpToDate;
    ki_omit_rs.tabs.push(curvebook_doc::ResultTab {
        id: String::from("nonlinear_parameters"),
        title: String::from("Best-Fit Values"),
        kind: curvebook_doc::ResultTabKind::ParametersAndConfidenceIntervals,
        column_headers: vec![String::from("Best-fit value")],
        row_labels: vec![String::from("LogKi")],
        rows: vec![vec![curvebook_doc::ResultCell::Empty]],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(ki_omit_rs)?;
    let ki_omit_txt = generate_methods_report(&doc, &SheetId::new("ki-omit"), ReportFormat::PlainText)?;
    assert!(ki_omit_txt.contains("natural-scale Ki was omitted"), "got: {ki_omit_txt}");
    Ok(())
}
