use curvebook_doc::{
    AnalysisSpec, Cell, ChecklistItem, ChecklistStatus, CiBound, ColumnDesignHint, ColumnTable, DescriptiveSpec, MultiplicityMethod,
    MultiplicitySpec, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod, ResultCell, ResultScalarEntry, ResultTab, ResultTabKind, SubcolumnMode,
    TableArchetype, WeightingScheme, WeightingSource,
};

use super::describe_groups::{append_welch_posthoc_runs, describe_dunn_multiplicity_runs, describe_multiplicity_runs};
use super::{describe_models::describe_survival_pairwise_runs, render::append_md_text, *};

fn dual_fnv1a(bytes: &[u8]) -> (usize, u64, u64) {
    let (mut h1, mut h2): (u64, u64) = (0xcbf2_9ce4_8422_2325, 0xaf63_bd4c_8601_b7df);
    for &b in bytes {
        h1 ^= u64::from(b);
        h1 = h1.wrapping_mul(0x0100_0000_01b3);
        h2 = h2.wrapping_mul(0x0100_0000_01b3);
        h2 ^= u64::from(b);
    }
    (bytes.len(), h1, h2)
}

fn all_multiplicity_methods() -> Vec<MultiplicityMethod> {
    vec![
        MultiplicityMethod::None,
        MultiplicityMethod::FisherLsd,
        MultiplicityMethod::Dunnett { control_column: 0 },
        MultiplicityMethod::Bonferroni,
        MultiplicityMethod::Sidak,
        MultiplicityMethod::HolmSidak,
        MultiplicityMethod::TukeyHsd,
        MultiplicityMethod::DunnettT3,
        MultiplicityMethod::GamesHowell,
        MultiplicityMethod::TamhaneT2,
        MultiplicityMethod::NewmanKeuls,
        MultiplicityMethod::DunnRankSum,
        MultiplicityMethod::LinearTrend,
        MultiplicityMethod::BenjaminiHochbergFdr,
        MultiplicityMethod::BenjaminiYekutieliFdr,
        MultiplicityMethod::TwoStageBkyFdr,
    ]
}

fn build_fixture_corpus() -> Result<String, Box<dyn std::error::Error>> {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3)?;
    if let [c0, c1] = col.data_sets.as_mut_slice() {
        c0.title = String::from("Vehicle [Ctrl]");
        c1.title = String::from("Drug | High");
        if let Some(cell) = c0.cells.get_mut(0).and_then(|r| r.first_mut()) {
            *cell = Cell::number(1.0);
        }
        if let Some(cell) = c0.cells.get_mut(1).and_then(|r| r.first_mut()) {
            *cell = Cell { excluded: true, ..Cell::number(99.0) };
        }
    }
    let mut ds = DataSheet::new("ds-1", "Cohort & Drug", TableArchetype::Column(col))?;
    ds.frozen = true;
    let mut doc = ProjectDocument::new("Refactored Byte Parity")?;
    doc.add_data_sheet(ds)?;
    let mut anova = AnalysisSpec::new(
        "res-1",
        "ds-1",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::BrownForsytheAndWelch,
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 0 },
                threshold: 0.05,
                report_confidence_intervals: true,
                control_column: None,
                selected_pairs: None,
            },
            ..OneWayAnovaSpec::default()
        }),
    )?;
    anova.selected_data_sets = vec![0, 1];
    let mut res = ResultSheet::new(anova)?;
    res.status = ResultStatus::UpToDate;
    res.scalars.push(ResultScalarEntry { key: String::from("Welch_W"), value: 4.5, units: Some(String::from("ratio")), data_set_index: Some(1) });
    res.tabs.push(ResultTab {
        id: String::from("tab-main"),
        title: String::from("Summary [Bracket] & Pipe | Table"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Est"), String::from("CI | 95%")],
        row_labels: vec![String::from("[Alpha]"), String::from("Row\nTwo")],
        rows: vec![
            vec![
                ResultCell::Number { value: 1.25, prefix: None, units: None },
                ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.5) },
            ],
            vec![ResultCell::Text(String::from("a | b\nc")), ResultCell::Empty],
        ],
        footnotes: vec![String::from("Footnote [1].")],
    });
    let mut coord_rows = Vec::new();
    let mut coord_labels = Vec::new();
    for i in 0..14 {
        coord_labels.push(format!("R{i}"));
        coord_rows.push(vec![ResultCell::Number { value: f64::from(i), prefix: None, units: None }]);
    }
    res.tabs.push(ResultTab {
        id: String::from("tab-resid"),
        title: String::from("Residuals"),
        kind: ResultTabKind::Residuals,
        column_headers: vec![String::from("Y")],
        row_labels: coord_labels,
        rows: coord_rows,
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(res)?;

    let missing_spec = AnalysisSpec::new("res-missing", "ds-gone", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?;
    let mut missing_res = ResultSheet::new(missing_spec)?;
    missing_res.status = ResultStatus::Dirty;
    doc.add_result_sheet(missing_res)?;

    let nl_res =
        ResultSheet::new(AnalysisSpec::new("res-nl", "ds-1", AnalysisKind::NonlinearRegression(Box::new(NonlinearFitSpec::new("linear"))))?)?;
    doc.add_result_sheet(nl_res)?;

    let mut corpus = String::new();
    let fixed_software = SoftwareAttribution::new("0.0.0-fixture", None);
    for id in ["res-1", "res-missing", "res-nl"] {
        for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
            let report = generate_methods_report_for_software(&doc, &SheetId::new(id), fmt, ReportScope::FullReport, fixed_software)?;
            let _ = writeln!(corpus, "=== {id} / {} ===\n{report}", fmt.as_str());
        }
    }

    let ds_ref = doc.data_sheet(&SheetId::new("ds-1"));
    let res_ref = doc.result_sheet(&SheetId::new("res-1")).ok_or("missing res-1")?;
    for method in all_multiplicity_methods() {
        for ci in [false, true] {
            let spec = MultiplicitySpec { method, threshold: 0.05, report_confidence_intervals: ci, control_column: None, selected_pairs: None };
            let blocks = vec![
                ReportBlock::Paragraph(describe_multiplicity_runs(&spec, ci)),
                ReportBlock::Paragraph(describe_dunn_multiplicity_runs(&spec, ds_ref, "rank-sum")),
                ReportBlock::Paragraph(describe_survival_pairwise_runs(&spec, ds_ref, None)),
                {
                    let mut welch = Vec::new();
                    append_welch_posthoc_runs(&mut welch, &spec, res_ref, ds_ref, ci);
                    ReportBlock::Paragraph(welch)
                },
            ];
            for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
                let rendered = render_blocks(&blocks, fmt);
                let _ = writeln!(corpus, "=== mult / {method:?} / {ci} / {} ===\n{rendered}", fmt.as_str());
            }
        }
    }

    // Cover 0-column Table edge case across all 3 formats.
    let empty_tbl = [ReportBlock::Table(TableBlock { caption: vec![plain("Empty")], headers: Vec::new(), rows: Vec::new(), footnotes: Vec::new() })];
    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        let rendered = render_blocks(&empty_tbl, fmt);
        let _ = writeln!(corpus, "=== empty_tbl / {} ===\n{rendered}", fmt.as_str());
    }
    Ok(corpus)
}

#[test]
fn methods_report_outputs_stay_byte_identical() {
    let corpus = match build_fixture_corpus() {
        Ok(c) => c,
        Err(err) => {
            assert_eq!(err.to_string(), "");
            return;
        }
    };
    let digest = dual_fnv1a(corpus.as_bytes());
    assert_eq!(digest, (77_767, 13_437_451_449_416_683_124, 1_495_167_668_414_056_612));
}

#[test]
fn r20_7_report_scope_parsing_and_methods_vs_full_report() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(ReportScope::from_name("methods"), Some(ReportScope::Methods));
    assert_eq!(ReportScope::from_name("MANUSCRIPT"), Some(ReportScope::Methods));
    assert_eq!(ReportScope::from_name("full"), Some(ReportScope::FullReport));
    assert_eq!(ReportScope::from_name("full_report"), Some(ReportScope::FullReport));
    assert_eq!(ReportScope::from_name("unknown"), None);
    assert_eq!((ReportScope::Methods.as_str(), ReportScope::FullReport.as_str()), ("methods", "full"));

    let mut xy = curvebook_doc::XyTable::new(SubcolumnMode::Single, 2, 4)?;
    xy.data_sets[0].title = String::from("Vehicle");
    xy.data_sets[1].title = String::from("Drug_A");
    for r in 0..4 {
        xy.x_cells[r][0] = Cell::number(-9.0 + r as f64);
        xy.data_sets[0].cells[r][0] = Cell::number(10.0 + r as f64 * 25.0);
        xy.data_sets[1].cells[r][0] = Cell::number(12.0 + r as f64 * 26.0);
    }
    xy.data_sets[1].cells[3][0] = Cell { excluded: true, ..Cell::number(999.0) };
    let mut doc = ProjectDocument::new("Dose Study")?;
    doc.add_data_sheet(DataSheet::new("ds-xy-1", "Dose Table", TableArchetype::Xy(xy))?)?;

    let mut fit_spec = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
    fit_spec.weighting = WeightingScheme::RelativeSquare;
    fit_spec.weighting_source = WeightingSource::PredictedY;
    let mut res = ResultSheet::new(AnalysisSpec::new("res-4pl-1", "ds-xy-1", AnalysisKind::NonlinearRegression(Box::new(fit_spec)))?)?;
    res.status = ResultStatus::UpToDate;
    res.tabs.push(ResultTab {
        id: String::from("best-fit"),
        title: String::from("Best-Fit Values"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Vehicle")],
        row_labels: vec![String::from("LogEC50")],
        rows: vec![vec![ResultCell::Number { value: -7.5, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    res.checklist.push(ChecklistItem {
        assumption: String::from("Residual normality"),
        status: ChecklistStatus::Pass,
        diagnostic_metric: Some(String::from("W = 0.98")),
        explanation: String::from("Residuals passed normality screening."),
        remediation: None,
    });
    doc.add_result_sheet(res)?;

    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        let full = generate_methods_report(&doc, &SheetId::new("res-4pl-1"), fmt)?;
        let full_explicit = generate_methods_report_with_scope(&doc, &SheetId::new("res-4pl-1"), fmt, ReportScope::FullReport)?;
        assert_eq!(full, full_explicit, "generate_methods_report must preserve FullReport default");

        let methods = generate_methods_report_with_scope(&doc, &SheetId::new("res-4pl-1"), fmt, ReportScope::Methods)?;
        let running_tag = CURVEBOOK_CITATION.methods_software_tag(env!("CARGO_PKG_VERSION"));
        assert!(methods.contains(&running_tag), "{fmt:?} methods must include `{running_tag}`:\n{methods}");
        let drug_lbl = if fmt == ReportFormat::Latex { "Drug\\_A (n = 3)" } else { "Drug_A (n = 3)" };
        assert!(methods.contains("Vehicle (n = 4)") && methods.contains(drug_lbl), "{fmt:?} sample sizes:\n{methods}");
        assert!(methods.contains("1 observation(s) were manually excluded prior to analysis."), "{fmt:?} exclusions:\n{methods}");
        for forbidden in [
            "res-4pl-1",
            "ds-xy-1",
            "Study Context and Data Provenance",
            "Recalculation status",
            "Stored Results Summary",
            "Assumption and Quality Diagnostics",
            "Stored summary estimates use exact integer",
            "0 cells masked as excluded",
            "all finite active observations were included",
        ] {
            assert!(!methods.contains(forbidden), "{fmt:?} methods must omit `{forbidden}`:\n{methods}");
        }
        assert!(full.contains("Study Context and Data Provenance") && full.contains("Stored Results Summary"));
    }

    let md_methods = generate_methods_report_with_scope(&doc, &SheetId::new("res-4pl-1"), ReportFormat::Markdown, ReportScope::Methods)?;
    assert!(md_methods.contains("Y = Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - X) * HillSlope))"), "{md_methods}");
    assert!(md_methods.contains("1 / Y_curve^2"), "{md_methods}");
    assert!(!md_methods.contains("| --- |") && !md_methods.contains("\\*") && !md_methods.contains("\\_"));

    let tex_methods = generate_methods_report_with_scope(&doc, &SheetId::new("res-4pl-1"), ReportFormat::Latex, ReportScope::Methods)?;
    assert!(tex_methods.contains("\\frac{\\mathrm{Top} - \\mathrm{Bottom}}") && !tex_methods.contains("\\begin{tabular}"));
    Ok(())
}

#[test]
fn r20_7_markdown_escaping_preserves_benign_prose_and_escapes_hazards() {
    let mut out = String::new();
    let benign = "ns for p > 0.05, * for p <= 0.05, ** for p <= 0.01, *** for p <= 0.001, **** for p <= 0.0001; \
                  Y = Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - X) * HillSlope)); 1 / Y_curve^2; \
                  Benjamini & Hochberg; Brown-Forsythe F* ANOVA; [0.1753, 0.9412]; [PASS]; d_z; $100";
    append_md_text(&mut out, benign, false, true);
    assert_eq!(out, benign, "Benign prose/math must not emit stray backslashes");

    let mut cell_stars = String::new();
    append_md_text(&mut cell_stars, "0.0012 (***)", true, false);
    assert_eq!(cell_stars, "0.0012 (***)");

    let mut cell_pipe = String::new();
    append_md_text(&mut cell_pipe, "Dose | [uM] <script>x</script> *star* _em_ [link](url) `tick` ~wave~ &lt;", true, false);
    assert!(cell_pipe.contains("Dose \\| [uM]"), "{cell_pipe}");
    assert!(cell_pipe.contains("\\<script\\>x\\</script\\>"), "{cell_pipe}");
    assert!(cell_pipe.contains("\\*star\\*") && cell_pipe.contains("\\_em\\_"), "{cell_pipe}");
    assert!(cell_pipe.contains("\\[link\\](url)"), "{cell_pipe}");
    assert!(cell_pipe.contains("\\`tick\\`") && cell_pipe.contains("\\~wave\\~") && cell_pipe.contains("\\&lt;"), "{cell_pipe}");

    let mut leading = String::new();
    append_md_text(&mut leading, "> quote", false, true);
    assert_eq!(leading, "\\> quote");
    let mut heading = String::new();
    append_md_text(&mut heading, "# heading", false, true);
    assert_eq!(heading, "\\# heading");
}

#[test]
fn r14_7_methods_report_version_and_optional_doi_across_formats() -> Result<(), Box<dyn std::error::Error>> {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3)?;
    for r in 0..3 {
        col.data_sets[0].cells[r][0] = Cell::number(1.0 + r as f64);
        col.data_sets[1].cells[r][0] = Cell::number(4.0 + r as f64);
    }
    let mut doc = ProjectDocument::new("Citation Check")?;
    doc.add_data_sheet(DataSheet::new("ds-cite", "Groups", TableArchetype::Column(col))?)?;
    let res = ResultSheet::new(AnalysisSpec::new("res-cite", "ds-cite", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?)?;
    doc.add_result_sheet(res)?;

    let with_doi = SoftwareAttribution::new("1.4.0", Some("10.5281/zenodo.1234567"));
    let without_doi = SoftwareAttribution::new("1.4.0", None);
    for scope in [ReportScope::Methods, ReportScope::FullReport] {
        for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
            let doi_text = generate_methods_report_for_software(&doc, &SheetId::new("res-cite"), fmt, scope, with_doi)?;
            assert!(doi_text.contains("CurveBook 1.4.0 (doi:10.5281/zenodo.1234567)"), "{scope:?}/{fmt:?} missing version + DOI:\n{doi_text}");
            let plain_text = generate_methods_report_for_software(&doc, &SheetId::new("res-cite"), fmt, scope, without_doi)?;
            assert!(plain_text.contains("CurveBook 1.4.0"), "{scope:?}/{fmt:?} missing version:\n{plain_text}");
            assert!(!plain_text.contains("doi:"), "{scope:?}/{fmt:?} must omit DOI when None:\n{plain_text}");
        }
    }
    Ok(())
}

#[test]
fn methods_report_opt_in_significance_stars_controls_preamble_and_pvalue_cells() -> Result<(), Box<dyn std::error::Error>> {
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 4)?;
    col.data_sets[0].title = String::from("Control");
    col.data_sets[1].title = String::from("Treated");
    for r in 0..4 {
        col.data_sets[0].cells[r][0] = Cell::number(1.0 + r as f64);
        col.data_sets[1].cells[r][0] = Cell::number(10.0 + r as f64);
    }
    let mut doc = ProjectDocument::new("Opt-In Stars Report")?;
    doc.add_data_sheet(DataSheet::new("ds-stars", "Groups", TableArchetype::Column(col))?)?;

    let mut default_spec = AnalysisSpec::new("res-default", "ds-stars", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?;
    assert!(!default_spec.show_significance_stars, "AnalysisSpec::show_significance_stars must default to false");
    let mut default_res = ResultSheet::new(default_spec.clone())?;
    default_res.status = ResultStatus::UpToDate;
    default_res.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("P value")],
        row_labels: vec![String::from("Comparison")],
        rows: vec![vec![ResultCell::PValue { raw: 0.0042, formatted: String::from("0.0042"), stars: String::new() }]],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(default_res)?;

    default_spec.id = SheetId::new("res-opt-in");
    default_spec.show_significance_stars = true;
    let mut opt_in_res = ResultSheet::new(default_spec)?;
    opt_in_res.status = ResultStatus::UpToDate;
    opt_in_res.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("P value")],
        row_labels: vec![String::from("Comparison")],
        rows: vec![vec![ResultCell::PValue { raw: 0.0042, formatted: String::from("0.0042"), stars: String::from("**") }]],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(opt_in_res)?;

    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        let full_default = generate_methods_report_with_scope(&doc, &SheetId::new("res-default"), fmt, ReportScope::FullReport)?;
        assert!(
            full_default.contains("confidence intervals and P values"),
            "{fmt:?} default FullReport must use continuous-evidence prose:\n{full_default}"
        );
        assert!(!full_default.contains("exact P values"), "{fmt:?} default FullReport must not claim all P values are exact:\n{full_default}");
        assert!(
            !full_default.contains("nominal significance threshold") && !full_default.contains("significance stars at"),
            "{fmt:?} default FullReport must omit nominal alpha and star legend:\n{full_default}"
        );
        assert!(
            full_default.contains("0.0042") && !full_default.contains("0.0042 (**)"),
            "{fmt:?} default PValue must not re-synthesize stars:\n{full_default}"
        );

        let methods_default = generate_methods_report_with_scope(&doc, &SheetId::new("res-default"), fmt, ReportScope::Methods)?;
        assert!(
            methods_default.contains("confidence intervals and P values")
                && !methods_default.contains("exact P values")
                && !methods_default.contains("nominal significance threshold"),
            "{fmt:?} default Methods:\n{methods_default}"
        );

        let full_opt_in = generate_methods_report_with_scope(&doc, &SheetId::new("res-opt-in"), fmt, ReportScope::FullReport)?;
        assert!(
            full_opt_in.contains("nominal significance threshold") && full_opt_in.contains("significance stars at alpha = 0.05:"),
            "{fmt:?} opt-in FullReport must emit alpha and star legend:\n{full_opt_in}"
        );
        assert!(full_opt_in.contains("0.0042 (**)"), "{fmt:?} opt-in PValue must append stored stars:\n{full_opt_in}");

        let methods_opt_in = generate_methods_report_with_scope(&doc, &SheetId::new("res-opt-in"), fmt, ReportScope::Methods)?;
        assert!(methods_opt_in.contains("nominal significance threshold of"), "{fmt:?} opt-in Methods:\n{methods_opt_in}");
    }

    Ok(())
}

#[test]
fn pvalue_stack_report_uses_analysis_threshold_and_preserves_stored_stars() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{PValueStackMethod, PValueStackSpec};

    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2)?;
    col.data_sets[0].title = String::from("P values");
    col.data_sets[0].cells[0][0] = Cell::number(0.02);
    col.data_sets[0].cells[1][0] = Cell::number(0.04);

    let mut doc = ProjectDocument::new("P-Value Stack Alpha Report")?;
    doc.add_data_sheet(DataSheet::new("ds-pstack", "P Stack", TableArchetype::Column(col))?)?;

    let ps = PValueStackSpec { method: PValueStackMethod::Bonferroni, threshold: 0.01, column: None };
    let mut spec = AnalysisSpec::new("res-pstack", "ds-pstack", AnalysisKind::PValueStack(ps))?;
    spec.show_significance_stars = true;

    let ds = doc.data_sheet(&SheetId::new("ds-pstack")).ok_or("missing data sheet")?;
    let mut res = curvebook_stats::pvalue_stack::run_pvalue_stack_analysis(ds, &spec, &ps)?;
    res.status = ResultStatus::UpToDate;
    doc.add_result_sheet(res)?;

    for fmt in [ReportFormat::PlainText, ReportFormat::Markdown, ReportFormat::Latex] {
        let full = generate_methods_report_with_scope(&doc, &SheetId::new("res-pstack"), fmt, ReportScope::FullReport)?;
        assert!(
            full.contains("alpha = 0.01") || full.contains("\\alpha = 0.01"),
            "{fmt:?} PValueStack report must declare configured alpha = 0.01:\n{full}"
        );
        assert!(
            !full.contains("alpha = 0.05") && !full.contains("\\alpha = 0.05"),
            "{fmt:?} PValueStack report must not fall back to alpha = 0.05:\n{full}"
        );
        assert!(full.contains("0.0200 (ns)"), "{fmt:?} raw P = 0.02 must preserve stored (ns):\n{full}");
        assert!(full.contains("0.0400 (ns)"), "{fmt:?} adjusted P = 0.04 must preserve stored (ns):\n{full}");
        assert!(
            !full.contains("0.0200 (*)") && !full.contains("0.0400 (*)"),
            "{fmt:?} report must not synthesize (*) contradicting stored ns:\n{full}"
        );
    }

    Ok(())
}

#[test]
fn nested_methods_report_states_unit_count_and_linked_graph_summary() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DataSheet, ErrorBarDirection, ErrorBarMetric, ErrorBarSpec, GraphSheet, GraphicalDataObject,
        NestedAnalysisSpec, NestedTable, ProjectDocument, ReplicateOverlayStyle, ResultSheet, SummaryMeasure, TableArchetype,
    };
    use curvebook_palette::Rgba8;

    let mut nested = NestedTable::new(2, 4, 3)?;
    nested.row_titles = vec![String::from("Well 1"), String::from("Well 2"), String::from("Well 3")];
    nested.groups[0].title = String::from("Control");
    nested.groups[1].title = String::from("Treated");
    for (g_idx, base) in [(0_usize, 10.0_f64), (1_usize, 20.0_f64)] {
        nested.groups[g_idx].subcolumn_titles = (1..=4).map(|i| format!("Mouse {i}")).collect();
        for (r, row) in nested.groups[g_idx].cells.iter_mut().enumerate() {
            for (b, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number(base + (b as f64) * 2.0 + (r as f64) * 0.2);
            }
        }
    }

    let mut doc = ProjectDocument::default();
    let ds = DataSheet::new(SheetId::new("ds-nested-mr"), "NestedMice", TableArchetype::Nested(nested))?;
    doc.add_data_sheet(ds.clone())?;

    let mut gs = GraphSheet::new_uninitialized_for_data(SheetId::new("g-nested-mr"), &ds)?;
    for s in &mut gs.spec.series {
        s.gdo = GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: Rgba8::rgba(0x44, 0x77, 0xAA, 0xFF),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        };
        s.y_error_bars = Some(ErrorBarSpec {
            metric: ErrorBarMetric::ConfidenceInterval95,
            direction: ErrorBarDirection::Both,
            cap_width_pt: Some(6.0),
            stroke_width_pt: Some(1.25),
            ..ErrorBarSpec::default()
        });
    }
    doc.add_graph_sheet(gs)?;

    let spec = AnalysisSpec::new(SheetId::new("res-nested-mr"), ds.id.clone(), AnalysisKind::NestedComparison(NestedAnalysisSpec::default()))?;
    let res = curvebook_stats::run_analysis(&ds, &spec)?;
    assert!(matches!(res, ResultSheet { .. }));
    doc.add_result_sheet(res)?;

    let report = generate_methods_report_with_scope(&doc, &SheetId::new("res-nested-mr"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(report.contains("Control (n = 4 mice; 12 wells)"), "expected true experimental-unit n for Control in methods report:\n{report}");
    assert!(report.contains("Treated (n = 4 mice; 12 wells)"), "expected true experimental-unit n for Treated in methods report:\n{report}");
    assert!(
        report.contains("Nested graph summary: n = 4 mice/group (from wells); points are unit means; bars show 95% CI of unit means."),
        "expected nested graph summary line in methods report:\n{report}"
    );
    Ok(())
}

#[test]
fn f45_manuscript_methods_report_emits_linked_figure_error_bar_and_whisker_metrics() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, ErrorBarMetric, ErrorBarSpec, GraphSheet, GraphicalDataObject, WhiskerMethod};
    use curvebook_palette::Rgba8;

    let mut doc = ProjectDocument::default();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 5)?;
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Tx");
    for (c, vals) in [[1.0, 2.0, 3.0, 4.0, 5.0], [5.0, 6.0, 7.0, 8.0, 9.0]].into_iter().enumerate() {
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds = DataSheet::new(SheetId::new("f45-ds"), "Groups", TableArchetype::Column(col))?;
    doc.add_data_sheet(ds.clone())?;

    let mut eb_graph = GraphSheet::new_uninitialized_for_data(SheetId::new("f45-g-eb"), &ds)?;
    eb_graph.title = String::from("Bar Summary");
    for s in &mut eb_graph.spec.series {
        s.y_error_bars = Some(ErrorBarSpec { metric: ErrorBarMetric::Sem, ..ErrorBarSpec::default() });
    }
    doc.add_graph_sheet(eb_graph)?;

    let mut box_graph = GraphSheet::new_uninitialized_for_data(SheetId::new("f45-g-box"), &ds)?;
    box_graph.title = String::from("Box Summary");
    for s in &mut box_graph.spec.series {
        s.y_error_bars = None;
        s.gdo = GraphicalDataObject::BoxAndWhisker {
            whiskers: WhiskerMethod::Percentile10To90,
            fill_color: Rgba8::rgb(180, 190, 200),
            stroke_color: Rgba8::BLACK,
            show_outliers: true,
            show_all_points: false,
        };
    }
    doc.add_graph_sheet(box_graph)?;

    let spec = AnalysisSpec::new(SheetId::new("f45-res"), ds.id.clone(), AnalysisKind::DescriptiveStats(Default::default()))?;
    let res = curvebook_stats::run_analysis(&ds, &spec)?;
    doc.add_result_sheet(res)?;

    let report = generate_methods_report_with_scope(&doc, &SheetId::new("f45-res"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(report.contains("error bars represent SEM"), "expected SEM error-bar disclosure in manuscript methods report:\n{report}");
    assert!(
        report.contains("box-plot whiskers represent 10\u{2013}90th percentile"),
        "expected box-plot whisker disclosure in manuscript methods report:\n{report}"
    );
    Ok(())
}

#[test]
fn pvalue_stack_lead_omits_cis_and_uses_q_for_fdr_vs_alpha_for_fwer() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, PValueStackMethod, PValueStackSpec};

    let mut doc = ProjectDocument::default();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 4)?;
    col.data_sets[0].title = String::from("RawP");
    for (r, p) in [0.001, 0.02, 0.04, 0.5].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(p);
    }
    let ds = DataSheet::new(SheetId::new("pv-ds"), "Pvals", TableArchetype::Column(col))?;
    doc.add_data_sheet(ds.clone())?;

    // FDR (Benjamini-Hochberg at Q = 0.10) with stars enabled: no fabricated CIs, Q = 0.1 (not alpha = 0.1).
    let mut fdr_spec = AnalysisSpec::new(
        SheetId::new("pv-fdr"),
        ds.id.clone(),
        AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::BenjaminiHochberg, threshold: 0.10, column: Some(0) }),
    )?;
    fdr_spec.show_significance_stars = true;
    let fdr_res = curvebook_stats::run_analysis(&ds, &fdr_spec)?;
    doc.add_result_sheet(fdr_res)?;
    let fdr_full = generate_methods_report_with_scope(&doc, &SheetId::new("pv-fdr"), ReportFormat::PlainText, ReportScope::FullReport)?;
    let fdr_methods = generate_methods_report_with_scope(&doc, &SheetId::new("pv-fdr"), ReportFormat::PlainText, ReportScope::Methods)?;
    for txt in [&fdr_full, &fdr_methods] {
        assert!(!txt.contains("confidence intervals"), "PValueStack must not claim confidence intervals:\n{txt}");
        assert!(txt.contains("Q = 0.1"), "FDR PValueStack lead must cite Q = 0.1:\n{txt}");
        assert!(!txt.contains("alpha = 0.1"), "FDR PValueStack lead must not call Q alpha:\n{txt}");
    }

    // FWER (Holm-Bonferroni at alpha = 0.05) with stars disabled: no fabricated CIs.
    let mut fwer_spec = AnalysisSpec::new(
        SheetId::new("pv-fwer"),
        ds.id.clone(),
        AnalysisKind::PValueStack(PValueStackSpec { method: PValueStackMethod::HolmBonferroni, threshold: 0.05, column: Some(0) }),
    )?;
    fwer_spec.show_significance_stars = false;
    let fwer_res = curvebook_stats::run_analysis(&ds, &fwer_spec)?;
    doc.add_result_sheet(fwer_res)?;
    let fwer_full = generate_methods_report_with_scope(&doc, &SheetId::new("pv-fwer"), ReportFormat::PlainText, ReportScope::FullReport)?;
    assert!(!fwer_full.contains("confidence intervals"), "PValueStack FWER must not claim confidence intervals:\n{fwer_full}");
    assert!(fwer_full.contains("adjusted P values"), "expected adjusted P values lead:\n{fwer_full}");
    Ok(())
}

#[test]
fn survival_scoped_posthoc_and_contingency_and_trimmed_means_reports_match_executed_methods() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{
        ColumnDesignHint, ColumnTable, ContingencyMethod, ContingencySpec, ContingencyTable, GroupedTable, MultiplicityMethod, MultiplicitySpec,
        OneWayAnovaSpec, OneWayMethod, PartsOfWholeTable, SurvivalAnalysisSpec, SurvivalTable,
    };

    // 1. KM SelectedPairs and ControlVsAll with ANOVA-only / None methods report Bonferroni FWER adjustment.
    let mut surv = SurvivalTable::new(3, 6)?;
    for (r, time_cell) in surv.times.iter_mut().enumerate() {
        *time_cell = Cell::number((r + 1) as f64);
    }
    for (c, cohort) in surv.cohorts.iter_mut().enumerate() {
        cohort.title = format!("Arm{c}");
        for (r, row) in cohort.cells.iter_mut().enumerate() {
            row[0] = Cell::number(if (r + c) % 2 == 0 { 1.0 } else { 0.0 });
        }
    }
    let surv_ds = DataSheet::new(SheetId::new("surv-ds"), "Survival", TableArchetype::Survival(surv))?;
    let mk_km_spec = |id: &str, mult: MultiplicitySpec| -> Result<AnalysisSpec, Box<dyn std::error::Error>> {
        Ok(AnalysisSpec::new(
            SheetId::new(id),
            surv_ds.id.clone(),
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: mult,
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
                status_codes: None,
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: false,
                rmst_horizon: None,
                reference_group: None,
            }),
        )?)
    };
    for (method, expected) in [
        (MultiplicityMethod::TukeyHsd, "Bonferroni FWER adjustment"),
        (MultiplicityMethod::GamesHowell, "Bonferroni FWER adjustment"),
        (MultiplicityMethod::Scheffe, "Bonferroni FWER adjustment"),
        (MultiplicityMethod::None, "without multiplicity adjustment"),
    ] {
        for mult in [
            MultiplicitySpec { method, selected_pairs: Some(vec![(0, 1), (0, 2)]), ..MultiplicitySpec::default() },
            MultiplicitySpec { method, control_column: Some(0), ..MultiplicitySpec::default() },
        ] {
            let mut doc = ProjectDocument::default();
            doc.add_data_sheet(surv_ds.clone())?;
            let spec = mk_km_spec("km-res", mult)?;
            doc.add_result_sheet(ResultSheet::new(spec)?)?;
            let report = generate_methods_report_with_scope(&doc, &SheetId::new("km-res"), ReportFormat::PlainText, ReportScope::Methods)?;
            assert!(report.contains(expected), "Scoped survival with {method:?} must report `{expected}`:\n{report}");
        }
    }
    // Live executed KM ControlVsAll with Dunnett confirms Bonferroni fallback parity.
    let mut doc_km_live = ProjectDocument::default();
    doc_km_live.add_data_sheet(surv_ds.clone())?;
    let live_km_spec =
        mk_km_spec("km-live", MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..MultiplicitySpec::default() })?;
    doc_km_live.add_result_sheet(curvebook_stats::run_analysis(&surv_ds, &live_km_spec)?)?;
    let live_km_report = generate_methods_report_with_scope(&doc_km_live, &SheetId::new("km-live"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(live_km_report.contains("Bonferroni FWER adjustment"), "live KM Dunnett must report Bonferroni:\n{live_km_report}");

    // 2. PartsOfWhole + LikelihoodRatioG2 reports 1D G-squared GOF without phi/Cramer's V;
    //    2D Contingency ignores leftover expected_proportions.
    let mut pow = PartsOfWholeTable::new(1, 3)?;
    for (r, v) in [20.0, 30.0, 50.0].into_iter().enumerate() {
        pow.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let pow_ds = DataSheet::new(SheetId::new("pow-ds"), "Slices", TableArchetype::PartsOfWhole(pow))?;
    let mut doc_pow = ProjectDocument::default();
    doc_pow.add_data_sheet(pow_ds.clone())?;
    let pow_spec = AnalysisSpec::new(
        SheetId::new("pow-g2"),
        pow_ds.id.clone(),
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::LikelihoodRatioG2, ..ContingencySpec::default() }),
    )?;
    doc_pow.add_result_sheet(curvebook_stats::run_analysis(&pow_ds, &pow_spec)?)?;
    let pow_report = generate_methods_report_with_scope(&doc_pow, &SheetId::new("pow-g2"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(pow_report.contains("one-way likelihood-ratio G-squared goodness-of-fit test"), "expected 1D G2 GOF:\n{pow_report}");
    assert!(!pow_report.contains("Cramer's V"), "1D PartsOfWhole G2 must not claim phi/Cramer's V:\n{pow_report}");

    let mut cont = ContingencyTable::new(2, 2)?;
    cont.data_sets[0].cells[0][0] = Cell::number(12.0);
    cont.data_sets[0].cells[1][0] = Cell::number(8.0);
    cont.data_sets[1].cells[0][0] = Cell::number(5.0);
    cont.data_sets[1].cells[1][0] = Cell::number(15.0);
    let cont_ds = DataSheet::new(SheetId::new("cont-ds"), "2x2", TableArchetype::Contingency(cont))?;
    let mut doc_cont = ProjectDocument::default();
    doc_cont.add_data_sheet(cont_ds.clone())?;
    let cont_spec = AnalysisSpec::new(
        SheetId::new("cont-2d"),
        cont_ds.id.clone(),
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::PearsonChiSquare { yates_continuity: false },
            expected_proportions: Some(vec![0.5, 0.5]),
            ..ContingencySpec::default()
        }),
    )?;
    doc_cont.add_result_sheet(curvebook_stats::run_analysis(&cont_ds, &cont_spec)?)?;
    let cont_report = generate_methods_report_with_scope(&doc_cont, &SheetId::new("cont-2d"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(!cont_report.contains("One-way goodness-of-fit"), "2D Contingency must not claim one-way GOF expected counts:\n{cont_report}");

    // 3. Grouped factorial ANOVA with Dunnett { control_column: 0 } and control_factor: None identifies the control row-factor level.
    let mut grp = GroupedTable::new(curvebook_doc::SubcolumnMode::RawReplicates(3), 2, 2)?;
    grp.row_titles = vec![String::from("Vehicle"), String::from("Drug")];
    grp.data_sets[0].title = String::from("WT");
    grp.data_sets[1].title = String::from("KO");
    for (c, ds) in grp.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            for (s, cell) in row.iter_mut().enumerate() {
                *cell = Cell::number((1 + r * 3 + c * 2 + s) as f64);
            }
        }
    }
    let grp_ds = DataSheet::new(SheetId::new("grp-ds"), "Grouped", TableArchetype::Grouped(grp))?;
    let mut doc_grp = ProjectDocument::default();
    doc_grp.add_data_sheet(grp_ds.clone())?;
    let fact_spec = AnalysisSpec::new(
        SheetId::new("fact-res"),
        grp_ds.id.clone(),
        AnalysisKind::FactorialAnova(curvebook_doc::FactorialAnovaSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 0 }, ..MultiplicitySpec::default() },
            control_factor: None,
            ..Default::default()
        }),
    )?;
    doc_grp.add_result_sheet(curvebook_stats::run_analysis(&grp_ds, &fact_spec)?)?;
    let fact_report = generate_methods_report_with_scope(&doc_grp, &SheetId::new("fact-res"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(
        fact_report.contains("Control row-factor level for post-hoc comparisons: Vehicle"),
        "expected resolved row-factor control label when control_factor is None:\n{fact_report}"
    );

    // 4. CB-1353: TrimmedMeansAnova describes pairwise Yuen trimmed-mean contrasts and Dunnett's T3 fallback.
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 6)?;
    for (c, vals) in [[1.0, 2.0, 3.0, 4.0, 5.0, 6.0], [3.0, 4.0, 5.0, 6.0, 7.0, 8.0], [7.0, 8.0, 9.0, 10.0, 11.0, 12.0]].into_iter().enumerate() {
        col.data_sets[c].title = format!("G{}", c + 1);
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let col_ds = DataSheet::new(SheetId::new("trim-ds"), "Trimmed", TableArchetype::Column(col))?;
    let mut doc_tr = ProjectDocument::default();
    doc_tr.add_data_sheet(col_ds.clone())?;
    let tr_spec = AnalysisSpec::new(
        SheetId::new("tr-tukey"),
        col_ds.id.clone(),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::TrimmedMeansAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::TukeyHsd, ..MultiplicitySpec::default() },
            ..Default::default()
        }),
    )?;
    doc_tr.add_result_sheet(curvebook_stats::run_analysis(&col_ds, &tr_spec)?)?;
    let tr_report = generate_methods_report_with_scope(&doc_tr, &SheetId::new("tr-tukey"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(tr_report.contains("Pairwise Yuen trimmed-mean contrasts"), "expected Yuen post-hoc description:\n{tr_report}");
    assert!(tr_report.contains("Dunnett's T3"), "expected Dunnett's T3 fallback for TukeyHsd on TrimmedMeansAnova:\n{tr_report}");
    Ok(())
}

#[test]
fn exclusion_reasons_include_xy_x_and_survival_time_and_small_n_omits_figure_dispersion() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, GraphSheet, PassingBablokSpec, SubcolumnMode, SurvivalAnalysisSpec, SurvivalTable, XyTable};

    // Excluded X cell in XY table and excluded Time cell in Survival table appear in exclusion reasons.
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 6)?;
    xy.x_title = String::from("Dose");
    for r in 0..6 {
        xy.x_cells[r][0] = if r == 0 { Cell::excluded_number(1.0) } else { Cell::number((r + 1) as f64) };
        xy.data_sets[0].cells[r][0] = Cell::number(((r + 1) * 2) as f64);
    }
    let xy_ds = DataSheet::new(SheetId::new("xy-ex"), "XY Excl", TableArchetype::Xy(xy))?;
    let mut doc_xy = ProjectDocument::default();
    doc_xy.add_data_sheet(xy_ds.clone())?;
    let pb_spec =
        AnalysisSpec::new(SheetId::new("pb-ex"), xy_ds.id.clone(), AnalysisKind::PassingBablok(PassingBablokSpec { x_column: 0, y_column: 1 }))?;
    doc_xy.add_result_sheet(curvebook_stats::run_analysis(&xy_ds, &pb_spec)?)?;
    let xy_report = generate_methods_report_with_scope(&doc_xy, &SheetId::new("pb-ex"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(xy_report.contains("Dose (1: no reason recorded)"), "expected X exclusion entry:\n{xy_report}");
    assert!(!xy_report.contains("No per-group exclusion reasons were recorded"), "must not say no per-group reasons:\n{xy_report}");

    let mut surv = SurvivalTable::new(2, 5)?;
    surv.time_title = String::from("Days");
    for r in 0..5 {
        surv.times[r] = if r == 0 { Cell::excluded_number(1.0) } else { Cell::number((r + 1) as f64) };
        surv.cohorts[0].cells[r][0] = Cell::number(1.0);
        surv.cohorts[1].cells[r][0] = Cell::number(if r % 2 == 0 { 1.0 } else { 0.0 });
    }
    let surv_ds = DataSheet::new(SheetId::new("surv-ex"), "Surv Excl", TableArchetype::Survival(surv))?;
    let mut doc_surv = ProjectDocument::default();
    doc_surv.add_data_sheet(surv_ds.clone())?;
    let km_spec = AnalysisSpec::new(
        SheetId::new("km-ex"),
        surv_ds.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox: true,
            gehan_breslow_wilcoxon: false,
            trend_test: false,
            asymmetrical_greenwood_ci: true,
            multiplicity: Default::default(),
            mv_time_column: None,
            mv_status_column: None,
            mv_group_column: None,
            event_code: None,
            censored_code: None,
            treat_other_as: Default::default(),
            status_codes: None,
            ratio_median_ci: false,
            mv_status_columns: Vec::new(),
            mv_group_columns: Vec::new(),
            compute_rmst: false,
            rmst_horizon: None,
            reference_group: None,
        }),
    )?;
    doc_surv.add_result_sheet(curvebook_stats::run_analysis(&surv_ds, &km_spec)?)?;
    let surv_report = generate_methods_report_with_scope(&doc_surv, &SheetId::new("km-ex"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(surv_report.contains("Days (1: no reason recorded)"), "expected Time exclusion entry:\n{surv_report}");

    // CB-1336: Default UnifiedV1 column bar+replicates graph with n = 3 replicates omits error bars, so methods report must not claim them.
    let mut doc_n3 = ProjectDocument::default();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3)?;
    col.data_sets[0].title = String::from("Ctrl");
    col.data_sets[1].title = String::from("Tx");
    for (c, vals) in [[1.0, 2.0, 3.0], [4.0, 5.0, 6.0]].into_iter().enumerate() {
        for (r, v) in vals.into_iter().enumerate() {
            col.data_sets[c].cells[r][0] = Cell::number(v);
        }
    }
    let ds_n3 = DataSheet::new(SheetId::new("n3-ds"), "SmallN", TableArchetype::Column(col))?;
    doc_n3.add_data_sheet(ds_n3.clone())?;
    let g_n3 = GraphSheet::new_uninitialized_for_data(SheetId::new("n3-graph"), &ds_n3)?;
    doc_n3.add_graph_sheet(g_n3)?;
    let spec_n3 = AnalysisSpec::new(SheetId::new("n3-res"), ds_n3.id.clone(), AnalysisKind::DescriptiveStats(Default::default()))?;
    doc_n3.add_result_sheet(curvebook_stats::run_analysis(&ds_n3, &spec_n3)?)?;
    let n3_report = generate_methods_report_with_scope(&doc_n3, &SheetId::new("n3-res"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(
        !n3_report.contains("error bars represent"),
        "small-n UnifiedV1 bar+replicates figure omits default CI bars so report must not claim them:\n{n3_report}"
    );
    Ok(())
}

#[test]
fn methods_report_fdr_stars_plot_dist_manuscript_backticks_indices_and_md_lists() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{
        BaselineKind, ColumnDesignHint, ColumnTable, DistributionTailShade, FactorialAnovaSpec, MonteCarloSpec, MultiplicityMethod, MultiplicitySpec,
        MultivariateSpec, NonlinearFitSpec, OneWayAnovaSpec, PValueFormat, ResultCell, ResultTab, ResultTabKind, SurvivalAnalysisSpec,
        SurvivalOtherValuePolicy, TableKind, TheoreticalDistributionFamily, TheoreticalDistributionSpec, TransformAnalysisSpec,
    };

    // 1. FDR q value uses Q (0.01 -> ns at 0.03), while Unadjusted P uses default alpha (0.05 -> * at 0.03).
    let mut doc = ProjectDocument::default();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 4)?;
    for (c, ds) in col.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number((c * 5 + r) as f64);
        }
    }
    let ds = DataSheet::new(SheetId::new("fdr-ds"), "FDR", TableArchetype::Column(col))?;
    doc.add_data_sheet(ds.clone())?;
    let mut anova_spec = AnalysisSpec::new(
        SheetId::new("fdr-res"),
        ds.id.clone(),
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::BenjaminiHochbergFdr, threshold: 0.01, ..Default::default() },
            ..Default::default()
        }),
    )?;
    anova_spec.p_value_format = PValueFormat::FourDecimal;
    let mut rs = ResultSheet::new(anova_spec)?;
    rs.status = curvebook_doc::ResultStatus::UpToDate;
    rs.tabs.push(ResultTab {
        id: String::from("posthoc"),
        title: String::from("Multiple comparisons"),
        kind: ResultTabKind::MultipleComparisons,
        column_headers: vec![String::from("Unadjusted P"), String::from("FDR q value")],
        row_labels: vec![String::from("A vs B")],
        rows: vec![vec![
            ResultCell::PValue { raw: 0.03, formatted: String::from("0.0300"), stars: String::from("*") },
            ResultCell::PValue { raw: 0.03, formatted: String::from("0.0300"), stars: String::from("ns") },
        ]],
        footnotes: Vec::new(),
    });
    doc.add_result_sheet(rs)?;
    let full_rep = generate_methods_report_with_scope(&doc, &SheetId::new("fdr-res"), ReportFormat::PlainText, ReportScope::FullReport)?;
    assert!(full_rep.contains("0.0300 (*)"), "Unadjusted P must use default alpha 0.05:\n{full_rep}");
    assert!(full_rep.contains("0.0300 (ns)"), "FDR q value must use Q = 0.01:\n{full_rep}");

    // 2. Manuscript-style report for plot_distribution must not emit fabricated nonlinear regression prose.
    let mut dist_spec = NonlinearFitSpec::new("plot_distribution");
    dist_spec.plot_distribution = Some(TheoreticalDistributionSpec {
        family: TheoreticalDistributionFamily::Normal,
        parameters: vec![0.0, 1.0],
        parameter_hooks: Vec::new(),
        tail_shade: DistributionTailShade::None,
        cumulative: false,
    });
    let dist_an = AnalysisSpec::new(SheetId::new("dist-res"), ds.id.clone(), AnalysisKind::NonlinearRegression(Box::new(dist_spec)))?;
    let mut dist_rs = ResultSheet::new(dist_an)?;
    dist_rs.status = curvebook_doc::ResultStatus::UpToDate;
    doc.add_result_sheet(dist_rs)?;
    let dist_rep = generate_methods_report_with_scope(&doc, &SheetId::new("dist-res"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(dist_rep.contains("Theoretical"), "expected theoretical distribution prose:\n{dist_rep}");
    assert!(!dist_rep.contains("Levenberg-Marquardt"), "must not fabricate regression prose:\n{dist_rep}");
    assert!(!dist_rep.contains("Data were fitted"), "must not claim data were fitted:\n{dist_rep}");

    // 3. describe_monte_carlo emits a real Markdown code span, not escaped backticks.
    let mc_an = AnalysisSpec::new(
        SheetId::new("mc-res"),
        ds.id.clone(),
        AnalysisKind::MonteCarloSimulation(MonteCarloSpec { downstream_result_sheet_id: Some(SheetId::new("down-sheet")), ..Default::default() }),
    )?;
    doc.add_result_sheet(ResultSheet::new(mc_an)?)?;
    let mc_md = generate_methods_report_with_scope(&doc, &SheetId::new("mc-res"), ReportFormat::Markdown, ReportScope::Methods)?;
    assert!(mc_md.contains("`down-sheet`"), "expected Markdown code span:\n{mc_md}");
    assert!(!mc_md.contains("\\`down-sheet\\`"), "must not escape backticks:\n{mc_md}");

    // 4. Cox custom status policy, 1-based PCR outcome column, 1-based Extract columns, 1-based Factorial control level.
    let cox_an = AnalysisSpec::new(
        SheetId::new("cox-res"),
        ds.id.clone(),
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
            time_column: 0,
            status_column: 1,
            predictor_columns: vec![2],
            tie_method: Default::default(),
            formula: None,
            covariate_profiles: Vec::new(),
            nested_comparison: None,
            emit_cox_snell_residuals: false,
            ci_method: Default::default(),
            event_code: None,
            censored_code: None,
            treat_other_as: SurvivalOtherValuePolicy::Censor,
            status_codes: None,
            reference_levels: Default::default(),
        }),
    )?;
    doc.add_result_sheet(ResultSheet::new(cox_an)?)?;
    let cox_rep = generate_methods_report_with_scope(&doc, &SheetId::new("cox-res"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(cox_rep.contains("(other values treated as right-censored)"), "Cox must include treat_other_as policy:\n{cox_rep}");

    let pcr_an = AnalysisSpec::new(
        SheetId::new("pcr-res"),
        ds.id.clone(),
        AnalysisKind::Multivariate(MultivariateSpec::Pca {
            standardize: true,
            retention_rule: Default::default(),
            parallel_analysis_seed: None,
            pcr_outcome_column: Some(0),
            emit_extra_matrices: false,
        }),
    )?;
    doc.add_result_sheet(ResultSheet::new(pcr_an)?)?;
    let pcr_rep = generate_methods_report_with_scope(&doc, &SheetId::new("pcr-res"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(pcr_rep.contains("(column 1)"), "PCR must print 1-based column number:\n{pcr_rep}");
    assert!(!pcr_rep.contains("(column 0)"), "PCR must not print 0-based column number:\n{pcr_rep}");

    let fac_an = AnalysisSpec::new(
        SheetId::new("fac-res"),
        ds.id.clone(),
        AnalysisKind::FactorialAnova(FactorialAnovaSpec {
            control_factor: Some(2),
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::Dunnett { control_column: 0 },
                control_column: Some(0),
                ..Default::default()
            },
            ..Default::default()
        }),
    )?;
    doc.add_result_sheet(ResultSheet::new(fac_an)?)?;
    let fac_rep = generate_methods_report_with_scope(&doc, &SheetId::new("fac-res"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(fac_rep.contains("Control level 1 targeted factor 3."), "Factorial control level must be 1-based:\n{fac_rep}");

    let ext_an = AnalysisSpec::new(
        SheetId::new("ext-res"),
        ds.id.clone(),
        AnalysisKind::Transform(TransformAnalysisSpec::SelectAndTransform {
            filter_formula: None,
            target_archetype: TableKind::Column,
            derived_columns: Vec::new(),
            complete_rows_only: false,
            subject_column: Some(0),
            row_title_column: Some(1),
            contingency_count_column: Some(2),
            include_variable_name_prefixes: false,
            roles: None,
        }),
    )?;
    doc.add_result_sheet(ResultSheet::new(ext_an)?)?;
    let ext_rep = generate_methods_report_with_scope(&doc, &SheetId::new("ext-res"), ReportFormat::PlainText, ReportScope::Methods)?;
    assert!(!ext_rep.contains("subject/block column 0"), "must not print raw 0-based subject column:\n{ext_rep}");
    assert!(!ext_rep.contains("row-title column 1"), "must not print raw 0-based row-title column:\n{ext_rep}");
    assert!(!ext_rep.contains("contingency count column 2"), "must not print raw 0-based count column:\n{ext_rep}");

    // 5. describe_baseline_source prints 1-based rows and column titles instead of raw Debug arrays.
    let range_str = crate::describe::describe_baseline_source(&[], Some(&BaselineKind::RowRangeMean { start_row: 0, end_row: 2 }), None);
    assert_eq!(range_str, "per-column mean across rows 1..=3");
    let cols_str = crate::describe::describe_baseline_source(&[0, 2], None, None);
    assert_eq!(cols_str, "baseline column(s) 'Column 1', 'Column 3'");

    // 6. Markdown renderer escapes CommonMark ordered-list markers at line start without breaking benign decimals.
    let blocks = vec![
        ReportBlock::Paragraph(vec![plain("1. Control group")]),
        ReportBlock::Paragraph(vec![plain("2) Treated group")]),
        ReportBlock::Paragraph(vec![plain("  123456789. Nine digits")]),
        ReportBlock::Paragraph(vec![plain("1.")]),
        ReportBlock::Paragraph(vec![plain("3.14 is pi and 1234567890. ten digits stay plain")]),
        ReportBlock::Paragraph(vec![plain("Group 1. Control mid-line stays plain")]),
    ];
    let md = render::render_blocks(&blocks, ReportFormat::Markdown);
    assert!(md.contains("1\\. Control group"), "expected escaped dot marker:\n{md}");
    assert!(md.contains("2\\) Treated group"), "expected escaped paren marker:\n{md}");
    assert!(md.contains("  123456789\\. Nine digits"), "expected escaped 9-digit marker:\n{md}");
    assert!(md.contains("1\\.\n"), "expected escaped EOL marker:\n{md}");
    assert!(md.contains("3.14 is pi and 1234567890. ten digits stay plain"), "benign decimal / 10-digit must stay unescaped:\n{md}");
    assert!(md.contains("Group 1. Control mid-line stays plain"), "mid-line marker must stay unescaped:\n{md}");
    Ok(())
}

#[test]
fn frozen_stale_result_preserves_executed_runtime_metadata_in_report() -> Result<(), Box<dyn std::error::Error>> {
    let mut doc = ProjectDocument::default();
    let mut col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5)?;
    for (r, v) in [1.0, 2.0, 3.0, 4.0, 5.0].into_iter().enumerate() {
        col.data_sets[0].cells[r][0] = Cell::number(v);
    }
    let ds = DataSheet::new("ds-mr-fs", "Sample", TableArchetype::Column(col))?;
    let spec = AnalysisSpec::new("res-mr-fs", "ds-mr-fs", AnalysisKind::DescriptiveStats(DescriptiveSpec::default()))?;
    let mut res = ResultSheet::new(spec)?;
    res.status = ResultStatus::UpToDate;
    res.scalars.push(ResultScalarEntry { key: String::from("MadUnscaled"), value: 1.0, units: None, data_set_index: Some(0) });
    res.tabs.push(ResultTab {
        id: String::from("summary"),
        title: String::from("Summary"),
        kind: ResultTabKind::MainSummary,
        column_headers: vec![String::from("Value")],
        row_labels: vec![String::from("Mean")],
        rows: vec![vec![ResultCell::Number { value: 3.0, prefix: None, units: None }]],
        footnotes: Vec::new(),
    });
    doc.add_data_sheet(ds)?;
    doc.add_result_sheet(res.clone())?;
    let rid = SheetId::new("res-mr-fs");
    let fresh = generate_methods_report(&doc, &rid, ReportFormat::Markdown)?;

    res.frozen = true;
    res.status = ResultStatus::FrozenStale;
    *doc.result_sheet_mut(&rid).expect("rs") = res;
    let frozen = generate_methods_report(&doc, &rid, ReportFormat::Markdown)?;
    assert!(
        frozen.contains("Recalculation status:** Frozen snapshot — upstream data changed while frozen"),
        "FrozenStale report must record its frozen-stale status"
    );
    let normalized_frozen = frozen.replace("Frozen snapshot — upstream data changed while frozen", "Up to date");
    assert_eq!(normalized_frozen, fresh, "FrozenStale report must preserve the same executed-method description as UpToDate");
    Ok(())
}

#[test]
fn methods_report_honestly_describes_r34_7_d1_options() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{DiagnosticCiMethod, LinearRegressionSpec, OneWayMethod, RmSphericityCorrection, SubcolumnMode, XyTable};

    let mut doc = ProjectDocument::new("R34.7 Report")?;
    let mut xy = XyTable::new(SubcolumnMode::Single, 1, 4)?;
    for (r, (x, y)) in [(1.0, 2.0), (2.0, 4.0), (3.0, 6.0), (4.0, 8.0)].into_iter().enumerate() {
        xy.x_cells[r][0] = Cell::number(x);
        xy.data_sets[0].cells[r][0] = Cell::number(y);
    }
    doc.add_data_sheet(DataSheet::new("ds-xy", "XY", TableArchetype::Xy(xy))?)?;
    let mut col = ColumnTable::new(ColumnDesignHint::PairedRepeatedMeasures, 3, 4)?;
    for (c, ds) in col.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate() {
            row[0] = Cell::number((r + c + 1) as f64);
        }
    }
    doc.add_data_sheet(DataSheet::new("ds-col", "Col", TableArchetype::Column(col))?)?;
    let mut ct = curvebook_doc::ContingencyTable::new(2, 2)?;
    ct.data_sets[0].cells[0][0] = Cell::number(20.0);
    ct.data_sets[1].cells[0][0] = Cell::number(5.0);
    ct.data_sets[0].cells[1][0] = Cell::number(3.0);
    ct.data_sets[1].cells[1][0] = Cell::number(22.0);
    doc.add_data_sheet(DataSheet::new("ds-ct", "CT", TableArchetype::Contingency(ct))?)?;

    // 1. Working-Hotelling bands reported when confidence_bands && working_hotelling_bands, omitted when confidence_bands == false.
    let spec_wh = AnalysisSpec::new(
        "r-wh",
        "ds-xy",
        AnalysisKind::LinearRegression(LinearRegressionSpec {
            confidence_bands: true,
            working_hotelling_bands: true,
            ..LinearRegressionSpec::default()
        }),
    )?;
    doc.add_result_sheet(ResultSheet::new(spec_wh)?)?;
    let md_wh = generate_methods_report(&doc, &SheetId::new("r-wh"), ReportFormat::Markdown)?;
    assert!(md_wh.contains("Working-Hotelling (1929) simultaneous confidence bands"), "{md_wh}");

    let spec_wh_off = AnalysisSpec::new(
        "r-wh-off",
        "ds-xy",
        AnalysisKind::LinearRegression(LinearRegressionSpec {
            confidence_bands: false,
            working_hotelling_bands: true,
            ..LinearRegressionSpec::default()
        }),
    )?;
    doc.add_result_sheet(ResultSheet::new(spec_wh_off)?)?;
    let md_wh_off = generate_methods_report(&doc, &SheetId::new("r-wh-off"), ReportFormat::Markdown)?;
    assert!(!md_wh_off.contains("Working-Hotelling"), "must not claim WH bands when confidence_bands is false: {md_wh_off}");

    // 2. Deming duplicate-pair repeatability reports executed SD_X, SD_Y, lambda.
    let spec_dem = AnalysisSpec::new(
        "r-dem",
        "ds-xy",
        AnalysisKind::LinearRegression(LinearRegressionSpec {
            deming_model_ii: true,
            deming_error_from_duplicates: true,
            ..LinearRegressionSpec::default()
        }),
    )?;
    let mut rs_dem = ResultSheet::new(spec_dem)?;
    rs_dem.status = ResultStatus::UpToDate;
    rs_dem.scalars.push(ResultScalarEntry { key: String::from("DemingRepeatabilitySdX"), value: 0.75, units: None, data_set_index: Some(0) });
    rs_dem.scalars.push(ResultScalarEntry { key: String::from("DemingRepeatabilitySdY"), value: 0.25, units: None, data_set_index: Some(0) });
    rs_dem.scalars.push(ResultScalarEntry { key: String::from("DemingLambda"), value: 9.0, units: None, data_set_index: Some(0) });
    doc.add_result_sheet(rs_dem)?;
    let md_dem = generate_methods_report(&doc, &SheetId::new("r-dem"), ReportFormat::Markdown)?;
    assert!(md_dem.contains("Dahlberg") && md_dem.contains("SD_X = 0.75") && md_dem.contains("lambda = 9"), "{md_dem}");

    // CB-1531: Multi-dataset Deming duplicate-pair repeatability lists each dataset's SD_X, SD_Y, lambda.
    let spec_dem2 = AnalysisSpec::new(
        "r-dem2",
        "ds-xy",
        AnalysisKind::LinearRegression(LinearRegressionSpec {
            deming_model_ii: true,
            deming_error_from_duplicates: true,
            ..LinearRegressionSpec::default()
        }),
    )?;
    let mut rs_dem2 = ResultSheet::new(spec_dem2)?;
    rs_dem2.status = ResultStatus::UpToDate;
    for (ds_i, (sx, sy, l)) in [(0_usize, (0.75, 0.25, 9.0)), (1_usize, (0.5, 1.0, 0.25))] {
        rs_dem2.scalars.push(ResultScalarEntry { key: String::from("DemingRepeatabilitySdX"), value: sx, units: None, data_set_index: Some(ds_i) });
        rs_dem2.scalars.push(ResultScalarEntry { key: String::from("DemingRepeatabilitySdY"), value: sy, units: None, data_set_index: Some(ds_i) });
        rs_dem2.scalars.push(ResultScalarEntry { key: String::from("DemingLambda"), value: l, units: None, data_set_index: Some(ds_i) });
    }
    doc.add_result_sheet(rs_dem2)?;
    let md_dem2 = generate_methods_report(&doc, &SheetId::new("r-dem2"), ReportFormat::Markdown)?;
    assert!(
        md_dem2.contains("data set 1: SD_X = 0.75, SD_Y = 0.25, lambda = 9") && md_dem2.contains("data set 2: SD_X = 0.5, SD_Y = 1, lambda = 0.25"),
        "expected per-dataset Deming repeatability parameters: {md_dem2}"
    );

    // CB-1555: Grouped factorial ANOVA with 2 filled rows, 1 blank third row, 3 columns, and
    // Dunnett { control_column: 2 } with control_factor = None:
    // - Uncomputed sheet must omit guessed control clause (never name BlankRowC).
    // - Computed sheet must report the actual resolved column control `Col3`, never `BlankRowC`.
    let mut gt_ctrl = curvebook_doc::GroupedTable::new(SubcolumnMode::RawReplicates(2), 3, 3)?;
    gt_ctrl.row_titles = vec![String::from("RowA"), String::from("RowB"), String::from("BlankRowC")];
    gt_ctrl.data_sets[0].title = String::from("Col1");
    gt_ctrl.data_sets[1].title = String::from("Col2");
    gt_ctrl.data_sets[2].title = String::from("Col3");
    for (c, ds) in gt_ctrl.data_sets.iter_mut().enumerate() {
        for (r, row) in ds.cells.iter_mut().enumerate().take(2) {
            row[0] = Cell::number(10.0 + (r as f64) * 2.0 + (c as f64) * 3.0);
            row[1] = Cell::number(10.5 + (r as f64) * 2.0 + (c as f64) * 3.0);
        }
    }
    let ds_grp_ctrl = DataSheet::new("ds-grp-ctrl", "Grouped Ctrl", TableArchetype::Grouped(gt_ctrl))?;
    doc.add_data_sheet(ds_grp_ctrl.clone())?;
    let spec_fac_none = AnalysisSpec::new(
        "r-fac-none",
        "ds-grp-ctrl",
        AnalysisKind::FactorialAnova(curvebook_doc::FactorialAnovaSpec {
            control_factor: None,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::Dunnett { control_column: 2 }, ..MultiplicitySpec::default() },
            ..curvebook_doc::FactorialAnovaSpec::default()
        }),
    )?;
    doc.add_result_sheet(ResultSheet::new(spec_fac_none.clone())?)?;
    let md_fac_none = generate_methods_report(&doc, &SheetId::new("r-fac-none"), ReportFormat::Markdown)?;
    assert!(!md_fac_none.contains("BlankRowC"), "must not misidentify BlankRowC when uncomputed: {md_fac_none}");
    assert!(!md_fac_none.contains("Control row-factor level"), "must omit guessed control clause when uncomputed: {md_fac_none}");
    let spec_fac_run = AnalysisSpec::new("r-fac-run", "ds-grp-ctrl", spec_fac_none.kind.clone())?;
    doc.add_result_sheet(curvebook_stats::run_analysis(&ds_grp_ctrl, &spec_fac_run)?)?;
    let md_fac_run = generate_methods_report(&doc, &SheetId::new("r-fac-run"), ReportFormat::Markdown)?;
    assert!(!md_fac_run.contains("`BlankRowC`") && !md_fac_run.contains("Control row-factor level"), "misidentified BlankRowC: {md_fac_run}");
    assert!(
        md_fac_run.contains("Control column-factor level for post-hoc comparisons: `Col3`."),
        "computed report must name resolved column control Col3: {md_fac_run}"
    );

    // 3. Contingency Clopper-Pearson diagnostic CIs.
    use curvebook_doc::ContingencySpec;
    let spec_cp = AnalysisSpec::new(
        "r-cp",
        "ds-ct",
        AnalysisKind::Contingency(ContingencySpec {
            compute_sensitivity_specificity: true,
            diagnostic_ci_method: DiagnosticCiMethod::ClopperPearson,
            ..ContingencySpec::default()
        }),
    )?;
    doc.add_result_sheet(ResultSheet::new(spec_cp)?)?;
    let md_cp = generate_methods_report(&doc, &SheetId::new("r-cp"), ReportFormat::Markdown)?;
    assert!(md_cp.contains("Clopper-Pearson (1934)"), "{md_cp}");

    // 4. RM-ANOVA Huynh-Feldt primary correction.
    let spec_hf = AnalysisSpec::new(
        "r-hf",
        "ds-col",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::RepeatedMeasures { geisser_greenhouse: false },
            sphericity_correction: Some(RmSphericityCorrection::HuynhFeldt),
            ..OneWayAnovaSpec::default()
        }),
    )?;
    doc.add_result_sheet(ResultSheet::new(spec_hf)?)?;
    let md_hf = generate_methods_report(&doc, &SheetId::new("r-hf"), ReportFormat::Markdown)?;
    assert!(md_hf.contains("Huynh-Feldt (1976) sphericity correction"), "{md_hf}");

    // 5. XY Descriptive include_x_column reported on XY tables, omitted on Column tables.
    let spec_dx =
        AnalysisSpec::new("r-dx", "ds-xy", AnalysisKind::DescriptiveStats(DescriptiveSpec { include_x_column: true, ..DescriptiveSpec::default() }))?;
    doc.add_result_sheet(ResultSheet::new(spec_dx)?)?;
    let md_dx = generate_methods_report(&doc, &SheetId::new("r-dx"), ReportFormat::Markdown)?;
    assert!(md_dx.contains("independent X column was included"), "{md_dx}");

    let spec_dc = AnalysisSpec::new(
        "r-dc",
        "ds-col",
        AnalysisKind::DescriptiveStats(DescriptiveSpec { include_x_column: true, ..DescriptiveSpec::default() }),
    )?;
    doc.add_result_sheet(ResultSheet::new(spec_dc)?)?;
    let md_dc = generate_methods_report(&doc, &SheetId::new("r-dc"), ReportFormat::Markdown)?;
    assert!(!md_dc.contains("independent X column"), "must not claim X column on non-XY table: {md_dc}");

    Ok(())
}

#[test]
fn methods_report_wave2_custom_dsl_plot_only_lsd_bf_contingency_and_p_method() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{
        ChecklistItem, ChecklistStatus, ColumnDesignHint, ColumnTable, ContingencyMethod, ContingencySpec, ContingencyTable, DataSheet,
        MultiplicityMethod, MultiplicitySpec, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod, ProjectDocument, ResultSheet, ResultStatus,
        RuntimePValueMethod, SubcolumnMode, TableArchetype, TwoGroupMethod, TwoGroupSpec, XyTable,
    };

    let mut doc = ProjectDocument::new("Wave2 Methods")?;
    let xy = DataSheet::new("xy", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4)?))?;
    let col_presum = DataSheet::new(
        "col-pre",
        "PreSum",
        TableArchetype::Column(ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::MeanSdN, 3, 1)?),
    )?;
    let ct23 = DataSheet::new("ct23", "CT23", TableArchetype::Contingency(ContingencyTable::new(3, 2)?))?;
    doc.add_data_sheet(xy)?;
    doc.add_data_sheet(col_presum)?;
    doc.add_data_sheet(ct23)?;

    // CB-1686: custom_dsl with built-in equation_id must be named as custom, never 4PL.
    let mut nl_custom = NonlinearFitSpec::new("log_inhibitor_vs_response_4pl");
    nl_custom.custom_dsl = Some(String::from("Y = A*X + B"));
    let mut rs_custom = ResultSheet::new(AnalysisSpec::new("r-custom", "xy", AnalysisKind::NonlinearRegression(Box::new(nl_custom)))?)?;
    rs_custom.status = ResultStatus::UpToDate;
    doc.add_result_sheet(rs_custom)?;
    let txt_custom = generate_methods_report(&doc, &SheetId::new("r-custom"), ReportFormat::PlainText)?;
    assert!(txt_custom.contains("Custom equation (custom_dsl)") && txt_custom.contains("Y = A*X + B"), "{txt_custom}");
    assert!(!txt_custom.contains("four-parameter"), "must not name replaced builtin in methods text: {txt_custom}");

    // CB-1857: plot_function_only describes plotted curve without fitting.
    let mut nl_plot = NonlinearFitSpec::new("michaelis_menten");
    nl_plot.plot_function_only = true;
    let rs_plot = ResultSheet::new(AnalysisSpec::new("r-plot", "xy", AnalysisKind::NonlinearRegression(Box::new(nl_plot)))?)?;
    doc.add_result_sheet(rs_plot)?;
    let md_plot = generate_methods_report(&doc, &SheetId::new("r-plot"), ReportFormat::Markdown)?;
    assert!(md_plot.contains("without fitting to data") && md_plot.contains("no parameters were estimated"), "{md_plot}");
    assert!(!md_plot.contains("Data were fitted"), "{md_plot}");

    // CB-1858: Fisher's LSD must not claim familywise alpha control.
    let spec_lsd = AnalysisSpec::new(
        "r-lsd",
        "col-pre",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec {
            method: OneWayMethod::WelchAnova,
            multiplicity: MultiplicitySpec { method: MultiplicityMethod::FisherLsd, ..MultiplicitySpec::default() },
            ..OneWayAnovaSpec::default()
        }),
    )?;
    doc.add_result_sheet(ResultSheet::new(spec_lsd)?)?;
    let md_lsd = generate_methods_report(&doc, &SheetId::new("r-lsd"), ReportFormat::Markdown)?;
    assert!(md_lsd.contains("without multiplicity correction") && !md_lsd.contains("familywise alpha"), "{md_lsd}");

    // CB-1859: Ordinary ANOVA on pre-summarized Mean/SD/N must not claim Brown-Forsythe ran.
    let mut rs_bf = ResultSheet::new(AnalysisSpec::new(
        "r-bf",
        "col-pre",
        AnalysisKind::OneWayAnova(OneWayAnovaSpec { method: OneWayMethod::OrdinaryAnova, ..OneWayAnovaSpec::default() }),
    )?)?;
    rs_bf.status = ResultStatus::UpToDate;
    doc.add_result_sheet(rs_bf)?;
    let md_bf = generate_methods_report(&doc, &SheetId::new("r-bf"), ReportFormat::Markdown)?;
    assert!(!md_bf.contains("Brown-Forsythe"), "pre-summarized ordinary ANOVA must not claim BF ran: {md_bf}");

    // CB-1856: Mann-Whitney reports exact vs asymptotic P-value method.
    let mut rs_mw = ResultSheet::new(AnalysisSpec::new(
        "r-mw",
        "col-pre",
        AnalysisKind::TwoGroupComparison(TwoGroupSpec { method: TwoGroupMethod::MannWhitneyU, ..TwoGroupSpec::default() }),
    )?)?;
    rs_mw.status = ResultStatus::UpToDate;
    rs_mw.p_value_method = Some(RuntimePValueMethod::AsymptoticNormal);
    doc.add_result_sheet(rs_mw)?;
    let md_mw = generate_methods_report(&doc, &SheetId::new("r-mw"), ReportFormat::Markdown)?;
    assert!(md_mw.contains("asymptotic normal P-value approximation") && !md_mw.contains("exact P values"), "{md_mw}");

    // CB-1860: 2x3 Fisher fallback must not claim N > 1,000,000, and 2x3 chi-square omits Yates.
    let mut rs_f23 = ResultSheet::new(AnalysisSpec::new(
        "r-f23",
        "ct23",
        AnalysisKind::Contingency(ContingencySpec { method: ContingencyMethod::FisherExact, ..ContingencySpec::default() }),
    )?)?;
    rs_f23.status = ResultStatus::UpToDate;
    rs_f23.p_value_method = Some(RuntimePValueMethod::AsymptoticChiSquare);
    rs_f23.checklist.push(ChecklistItem {
        assumption: String::from("Fisher exact large-N fallback"),
        status: ChecklistStatus::Info,
        diagnostic_metric: Some(String::from("N = 60000 > 50,000")),
        explanation: String::from(
            "Total count N exceeds 50,000 for an R x C table; Fisher's exact test automatically fell back to asymptotic Pearson chi-square.",
        ),
        remediation: None,
    });
    doc.add_result_sheet(rs_f23)?;
    let md_f23 = generate_methods_report(&doc, &SheetId::new("r-f23"), ReportFormat::Markdown)?;
    assert!(md_f23.contains("N > 50,000") && !md_f23.contains("1,000,000"), "{md_f23}");

    let rs_yates = ResultSheet::new(AnalysisSpec::new(
        "r-yates",
        "ct23",
        AnalysisKind::Contingency(ContingencySpec {
            method: ContingencyMethod::PearsonChiSquare { yates_continuity: true },
            ..ContingencySpec::default()
        }),
    )?)?;
    doc.add_result_sheet(rs_yates)?;
    let md_yates = generate_methods_report(&doc, &SheetId::new("r-yates"), ReportFormat::Markdown)?;
    assert!(!md_yates.contains("Yates"), "2x3 chi-square must not mention Yates: {md_yates}");

    Ok(())
}

#[test]
fn drawn_only_curve_reports_the_values_it_was_drawn_with() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{NonlinearFitSpec, ParameterRule, ParameterScope, ResultScalarEntry, ResultStatus, SubcolumnMode, XyTable};

    let rule =
        |name: &str, scope, init, lo, hi| ParameterRule { name: String::from(name), scope, initial_override: init, lower_bound: lo, upper_bound: hi };
    let mut doc = ProjectDocument::new("Drawn")?;
    doc.add_data_sheet(DataSheet::new("xy", "XY", TableArchetype::Xy(XyTable::new(SubcolumnMode::Single, 1, 4)?))?)?;
    let mut add = |id: &str, rules: Vec<ParameterRule>, scalars: &[(&str, f64)]| -> Result<[String; 2], Box<dyn std::error::Error>> {
        let mut nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
        nl.plot_function_only = true;
        nl.parameter_rules = rules;
        let mut rs = ResultSheet::new(AnalysisSpec::new(id, "xy", AnalysisKind::NonlinearRegression(Box::new(nl)))?)?;
        rs.status = ResultStatus::UpToDate;
        rs.scalars =
            scalars.iter().map(|&(key, value)| ResultScalarEntry { key: String::from(key), data_set_index: Some(0), value, units: None }).collect();
        doc.add_result_sheet(rs)?;
        let sheet = SheetId::new(id);
        Ok([
            generate_methods_report(&doc, &sheet, ReportFormat::PlainText)?,
            generate_methods_report_with_scope(&doc, &sheet, ReportFormat::PlainText, ReportScope::Methods)?,
        ])
    };

    let typed = add(
        "typed",
        vec![
            rule("Top", ParameterScope::Local, Some(100.0), None, None),
            rule("Bottom", ParameterScope::SharedGlobal, Some(7.5), Some(0.0), Some(20.0)),
            rule("HillSlope", ParameterScope::Constant(1.25), None, None, None),
            rule("LogEC50", ParameterScope::Local, Some(-30.0), Some(-12.0), None),
        ],
        &[],
    )?;
    for text in &typed {
        for value in ["100", "7.5", "1.25", "-12"] {
            assert!(text.contains(value), "missing {value}: {text}");
        }
        assert!(!text.contains("fitted independently") && !text.contains("-30") && !text.contains("automatic"), "{text}");
    }

    let auto = add("auto", vec![rule("Top", ParameterScope::Constant(95.0), None, None, None)], &[("Bottom", 3.25)])?;
    for text in &auto {
        assert!(!text.contains("user-specified") && text.contains("automatic start value"), "{text}");
        assert!(text.contains("95") && text.contains("3.25"), "{text}");
        for name in ["Bottom", "LogEC50", "HillSlope"] {
            assert!(text.contains(name), "missing {name}: {text}");
        }
    }
    Ok(())
}

#[test]
fn a_detectable_effect_plan_does_not_report_a_difference_that_was_not_entered() {
    let text = |mean_diff| {
        describe_power_analysis_spec(&curvebook_doc::PowerAnalysisSpec {
            solve_target: curvebook_doc::PowerSolveTarget::DetectableEffect,
            sample_size: Some(26.0),
            effect: curvebook_doc::PowerEffectSpec::MeanDiffAndSd { mean_diff, sd: 2.0, sd_group2: Some(4.0), within_pair_correlation: None },
            ..Default::default()
        })
    };
    let blank = text(0.0);
    assert!(!blank.contains("mean difference") && blank.contains("SD = 2, group 2 SD = 4"), "{blank}");
    assert!(text(1.0).contains("mean difference = 1, SD = 2"));
}

#[test]
fn descriptive_methods_report_standard_presets_and_custom_subset() -> Result<(), Box<dyn std::error::Error>> {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DescriptiveMetricVisibility, DescriptiveSpec};

    let mut doc = ProjectDocument::new("Desc Presets")?;
    let ds = DataSheet::new("col-1", "Data", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 5)?))?;
    doc.add_data_sheet(ds)?;

    let mut render = |id: &str, desc: DescriptiveSpec| -> Result<String, Box<dyn std::error::Error>> {
        let rs = ResultSheet::new(AnalysisSpec::new(id, "col-1", AnalysisKind::DescriptiveStats(desc))?)?;
        doc.add_result_sheet(rs)?;
        Ok(generate_methods_report(&doc, &SheetId::new(id), ReportFormat::PlainText)?)
    };

    // New 5-group default must not be called a customized metric subset and must not claim geometric mean.
    let new_default_text = render("res-new", DescriptiveSpec::for_new_analysis())?;
    assert!(!new_default_text.contains("customized metric subset"), "{new_default_text}");
    assert!(!new_default_text.contains("geometric mean"), "{new_default_text}");

    // Opting into robust spread on top of the new default still uses the standard preset.
    let with_robust = DescriptiveSpec {
        visible_metrics: DescriptiveMetricVisibility { robust_spread: true, ..DescriptiveMetricVisibility::default_for_new_analysis() },
        ..DescriptiveSpec::for_new_analysis()
    };
    let robust_text = render("res-robust", with_robust)?;
    assert!(!robust_text.contains("customized metric subset"), "{robust_text}");

    // Legacy all-12 preset is also a standard preset (and accurately lists geometric mean).
    let all_text = render("res-all", DescriptiveSpec::default())?;
    assert!(!all_text.contains("customized metric subset"), "{all_text}");
    assert!(all_text.contains("geometric mean"), "{all_text}");

    // A genuine custom subset (e.g., hiding CV% from the new default) is still reported explicitly.
    let custom = DescriptiveSpec {
        visible_metrics: DescriptiveMetricVisibility { cv_percent: false, ..DescriptiveMetricVisibility::default_for_new_analysis() },
        ..DescriptiveSpec::for_new_analysis()
    };
    let custom_text = render("res-custom", custom)?;
    assert!(custom_text.contains("A customized metric subset was displayed (8 metric group(s) hidden)."), "{custom_text}");
    Ok(())
}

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
