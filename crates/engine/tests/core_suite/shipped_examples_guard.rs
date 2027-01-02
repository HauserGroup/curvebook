#![forbid(unsafe_code)]
//! Shipped-examples guard (`docs/audit/classes.md#shipped-examples`).
//!
//! Enforces CurveBook's statistical and visualisation philosophy (`SP1`–`SP8`, `VP1`–`VP8`)
//! across both:
//! 1. All built-in [`EXAMPLE_PROJECTS`] recipes in `crates/engine/src/examples.rs`.
//! 2. All committed `examples/*.curvebook` archives shipped in the repository.

use std::path::PathBuf;

use curvebook_doc::{
    AnalysisKind, BracketLabelMode, CURRENT_SCHEMA_VERSION, ChecklistStatus, GraphAxisScale, GraphKind, GraphicalDataObject, LineConnectionKind,
    MultiplicityMethod, MultivariatePlotMode, OneWayMethod, ProjectDocument, ResultStatus, TableArchetype,
};
use curvebook_engine::examples::{EXAMPLE_PROJECTS, ExampleOpenMode, ExampleProjectId, build_example_session_with_mode};
use curvebook_engine::services::load_project_from_path;

fn audit_results_philosophy(label: &str, doc: &ProjectDocument, violations: &mut Vec<String>) {
    for rs in &doc.result_sheets {
        if !matches!(rs.status, ResultStatus::UpToDate) {
            violations.push(format!("{label}: result sheet `{}` has non-UpToDate status {:?}", rs.title(), rs.status));
        }
        for item in &rs.checklist {
            if item.status == ChecklistStatus::Pass {
                violations.push(format!(
                    "{label}: result sheet `{}` checklist item `{}` uses deprecated ChecklistStatus::Pass (SP7.3)",
                    rs.title(),
                    item.assumption
                ));
            }
        }
        if let AnalysisKind::OneWayAnova(spec) = &rs.analysis.kind {
            if spec.method == OneWayMethod::OrdinaryAnova {
                violations.push(format!("{label}: result sheet `{}` uses OrdinaryAnova instead of WelchAnova default (SP4.2)", rs.title()));
            }
            if spec.method == OneWayMethod::WelchAnova && spec.multiplicity.method == MultiplicityMethod::TukeyHsd {
                violations.push(format!(
                    "{label}: result sheet `{}` pairs WelchAnova with equal-variance TukeyHsd instead of GamesHowell (SP8.4)",
                    rs.title()
                ));
            }
        }
    }
}

fn audit_graphs_philosophy(label: &str, doc: &ProjectDocument, violations: &mut Vec<String>) {
    for gs in &doc.graph_sheets {
        let primary_archetype = doc.data_sheet(&gs.spec.primary_source_sheet_id).map(|ds| &ds.archetype);

        for (idx, b) in gs.spec.comparisons.iter().enumerate() {
            if b.label_mode == BracketLabelMode::SummaryStars {
                violations
                    .push(format!("{label}: graph `{}` bracket #{idx} uses SummaryStars instead of numeric P/q values (SP1.5/VP4.8)", gs.title));
            }
            if b.hide_if_non_significant && gs.spec.comparison_selection_rule.is_none() {
                violations.push(format!(
                    "{label}: graph `{}` bracket #{idx} sets hide_if_non_significant without comparison_selection_rule disclosure (SP8.6/VP4.9)",
                    gs.title
                ));
            }
        }
        if !gs.spec.comparisons.is_empty()
            && let Some(first_res_id) = gs.spec.comparisons.first().map(|b| &b.result_sheet_id)
            && let Some(rs) = doc.result_sheet(first_res_id)
            && gs.spec.comparisons.len() < rs.pairwise_comparisons.len()
            && gs.spec.comparison_selection_rule.is_none()
        {
            violations.push(format!(
                "{label}: graph `{}` shows {} of {} pairwise brackets without comparison_selection_rule disclosure (SP8.6/VP4.9)",
                gs.title,
                gs.spec.comparisons.len(),
                rs.pairwise_comparisons.len()
            ));
        }

        let allows_count_bars = matches!(gs.spec.kind, GraphKind::Contingency | GraphKind::Histogram | GraphKind::PartsOfWhole);
        if !allows_count_bars {
            for (s_idx, s) in gs.spec.series.iter().enumerate() {
                if matches!(s.gdo, GraphicalDataObject::BarWithReplicates { .. }) {
                    violations.push(format!(
                        "{label}: graph `{}` series #{s_idx} uses BarWithReplicates on continuous {:?} graph (SP2.2/VP1.1)",
                        gs.title, gs.spec.kind
                    ));
                }
            }
            if let Some(mv) = &gs.spec.multivariate
                && let MultivariatePlotMode::CategoricalSummary { gdo, .. } = &mv.plot_mode
                && matches!(gdo, GraphicalDataObject::BarWithReplicates { .. })
            {
                violations.push(format!(
                    "{label}: graph `{}` multivariate CategoricalSummary uses BarWithReplicates instead of points + summary crossbar (SP2.2/VP1.1)",
                    gs.title
                ));
            }
        }

        if matches!(primary_archetype, Some(TableArchetype::Nested(_))) && gs.spec.kind == GraphKind::Grouped {
            violations
                .push(format!("{label}: graph `{}` plots a Nested table as GraphKind::Grouped instead of nested unit view (SP2.3/VP1.5)", gs.title));
        }

        if gs.spec.kind == GraphKind::Survival && !gs.spec.survival_number_at_risk {
            violations.push(format!("{label}: survival graph `{}` disables survival_number_at_risk (SP1.1/VP4.6)", gs.title));
        }

        if gs.spec.kind == GraphKind::Xy {
            for (s_idx, s) in gs.spec.series.iter().enumerate() {
                if s.regression_overlay.is_some()
                    && let GraphicalDataObject::ScatterAndLine { line: Some(line), .. } = &s.gdo
                    && line.kind == LineConnectionKind::PointToPoint
                {
                    violations
                        .push(format!("{label}: XY graph `{}` series #{s_idx} combines PointToPoint line with regression_overlay (VP8.3)", gs.title));
                }
            }
        }

        if !matches!(gs.spec.kind, GraphKind::PartsOfWhole) {
            if gs.spec.x_axis.title.trim().is_empty() {
                violations.push(format!("{label}: graph `{}` has empty X-axis title (VP8.4)", gs.title));
            }
            if gs.spec.y_axis.title.trim().is_empty() {
                violations.push(format!("{label}: graph `{}` has empty Y-axis title (VP8.4)", gs.title));
            }
        }
    }
}

fn audit_document_philosophy(label: &str, doc: &ProjectDocument, violations: &mut Vec<String>) {
    audit_results_philosophy(label, doc, violations);
    audit_graphs_philosophy(label, doc, violations);
}

#[test]
fn shipped_builtin_examples_adhere_to_statistical_and_visualisation_philosophy() -> Result<(), Box<dyn std::error::Error>> {
    let mut violations = Vec::new();

    for spec in EXAMPLE_PROJECTS {
        let session = build_example_session_with_mode(spec.id, ExampleOpenMode::CompleteProject)?;
        let doc = session.document();
        audit_document_philosophy(spec.slug, doc, &mut violations);

        // Example-specific philosophy invariants:
        if spec.id == ExampleProjectId::QpcrTidyCalculated {
            let rs = doc.result_sheets.first().ok_or("QpcrTidyCalculated missing result sheet")?;
            if let AnalysisKind::TwoGroupComparison(tg) = &rs.analysis.kind {
                if tg.mv_response_column != Some(4) {
                    violations.push(format!(
                        "qpcr-tidy-calculated: Welch t-test targets column {:?} instead of col 4 (dCt) (EX-21/SPA18)",
                        tg.mv_response_column
                    ));
                }
            } else {
                violations.push(String::from("qpcr-tidy-calculated: expected TwoGroupComparison analysis"));
            }
            let gs = doc.graph_sheets.first().ok_or("QpcrTidyCalculated missing graph sheet")?;
            let y_scale = gs.spec.y_axis.segments.first().map(|seg| seg.scale);
            if !matches!(y_scale, Some(GraphAxisScale::Log2 | GraphAxisScale::Log10 | GraphAxisScale::Ln)) {
                violations.push(format!("qpcr-tidy-calculated: fold-change Y-axis uses {:?} instead of a logarithmic scale (EX-22/VP3.2)", y_scale));
            }
        }

        if spec.id == ExampleProjectId::ContingencyAndRoc {
            let roc_rs = doc
                .result_sheets
                .iter()
                .find(|rs| matches!(rs.analysis.kind, AnalysisKind::RocCurve(_)))
                .ok_or("ContingencyAndRoc missing ROC result sheet")?;
            if let AnalysisKind::RocCurve(roc) = &roc_rs.analysis.kind
                && roc.prespecified_cutpoint.is_none()
            {
                violations.push(String::from("contingency-and-roc: ROC spec should supply a prespecified_cutpoint (EX-23/SP3.2)"));
            }
        }
    }

    assert!(violations.is_empty(), "Built-in EXAMPLE_PROJECTS philosophy violations ({}):\n{}", violations.len(), violations.join("\n"));
    Ok(())
}

#[test]
fn committed_curvebook_archives_adhere_to_philosophy_and_current_schema() -> Result<(), Box<dyn std::error::Error>> {
    let examples_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    let mut archive_paths: Vec<PathBuf> = std::fs::read_dir(&examples_dir)?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("curvebook"))
        .collect();
    archive_paths.sort();

    assert!(!archive_paths.is_empty(), "expected committed .curvebook archives under {}", examples_dir.display());

    let mut violations = Vec::new();
    for path in archive_paths {
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("unknown.curvebook").to_owned();
        let (loaded, _bytes) = load_project_from_path(&path, false)?;
        if loaded.doc.schema_version != CURRENT_SCHEMA_VERSION {
            violations.push(format!(
                "{file_name}: schema_version is {} (expected CURRENT_SCHEMA_VERSION = {CURRENT_SCHEMA_VERSION}) (EX-01)",
                loaded.doc.schema_version
            ));
        }
        audit_document_philosophy(&file_name, &loaded.doc, &mut violations);
    }

    assert!(violations.is_empty(), "Committed examples/*.curvebook philosophy violations ({}):\n{}", violations.len(), violations.join("\n"));
    Ok(())
}
