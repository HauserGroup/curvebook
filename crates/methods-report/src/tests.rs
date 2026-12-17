use curvebook_doc::{
    AnalysisSpec, Cell, ChecklistItem, ChecklistStatus, CiBound, ColumnDesignHint, ColumnTable, DescriptiveSpec, MultiplicityMethod,
    MultiplicitySpec, NonlinearFitSpec, OneWayAnovaSpec, OneWayMethod, ResultCell, ResultScalarEntry, ResultTab, ResultTabKind, SubcolumnMode,
    WeightingScheme, WeightingSource,
};

use super::describe_groups::{append_welch_posthoc_runs, describe_dunn_multiplicity_runs, describe_multiplicity_runs};
use super::describe_models::describe_survival_pairwise_runs;
use super::render::append_md_text;
use super::*;

fn dual_fnv1a(bytes: &[u8]) -> (usize, u64, u64) {
    let mut h1: u64 = 0xcbf2_9ce4_8422_2325;
    let mut h2: u64 = 0xaf63_bd4c_8601_b7df;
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
                ReportBlock::Paragraph(describe_survival_pairwise_runs(&spec, ds_ref)),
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
    assert_eq!(digest, (77_362, 16_982_877_394_643_375_806, 12_527_040_766_211_463_826));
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
        title: String::from("Best-fit values"),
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
        assert!(full_default.contains("exact P values"), "{fmt:?} default FullReport must use continuous-evidence prose:\n{full_default}");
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
            methods_default.contains("exact P values") && !methods_default.contains("nominal significance threshold"),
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
        for b in 0..4 {
            for r in 0..3 {
                nested.groups[g_idx].cells[r][b] = Cell::number(base + (b as f64) * 2.0 + (r as f64) * 0.2);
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
            cap_width_pt: 6.0,
            stroke_width_pt: 1.25,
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
