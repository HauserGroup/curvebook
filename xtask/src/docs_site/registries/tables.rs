//! Generated registry of table archetypes, subcolumn modes, analysis kinds, info keys, and error codes.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use curvebook_doc::{ErrorCode, STANDARD_INFO_KEYS, SubcolumnMode, TableKind};
use curvebook_stats::power::PowerTestFamily;
use curvebook_ui_egui::dialogs_canvas::ANALYSIS_CATALOG;

use super::super::markdown::escape_html as eh;
use super::{AzEntry, ExpectedCoverage, PageBuilder, RegistryPageSpec, all_analysis_kinds_meta, code};

pub(super) fn build_tables_page(
    defined_analysis_anchors: &BTreeMap<String, String>,
    az: &mut Vec<AzEntry>,
    expected: &mut ExpectedCoverage,
) -> RegistryPageSpec {
    let (mut p, analysis_meta) = (
        PageBuilder::new(
            "registry/tables.html",
            "Tables, analyses and error codes registry",
            "Registry of CurveBook table archetypes, subcolumn modes, analysis kinds, info keys, and error codes.",
            24_576,
            az,
        ),
        all_analysis_kinds_meta(),
    );
    let submodes = [
        (SubcolumnMode::Single, "single"),
        (SubcolumnMode::RawReplicates(3), "raw_replicates"),
        (SubcolumnMode::MeanSd, "mean_sd"),
        (SubcolumnMode::MeanSem, "mean_sem"),
        (SubcolumnMode::MeanSdN, "mean_sd_n"),
        (SubcolumnMode::MeanSemN, "mean_sem_n"),
        (SubcolumnMode::MeanCvN, "mean_cv_n"),
        (SubcolumnMode::MeanLowHigh, "mean_low_high"),
        (SubcolumnMode::UpperLowerLimits, "upper_lower_limits"),
        (SubcolumnMode::MedianIqr, "median_iqr"),
    ];
    let _ = writeln!(
        p.body,
        "<p class=\"lead\">Typed definitions from <code>curvebook-doc</code> and <code>curvebook-stats</code>: <strong>{}</strong> table archetypes, <strong>{}</strong> subcolumn modes, <strong>{}</strong> analysis kinds, <strong>{}</strong> info keys, and <strong>{}</strong> canonical engine error codes.</p>",
        TableKind::ALL.len(),
        submodes.len(),
        analysis_meta.len(),
        STANDARD_INFO_KEYS.len(),
        ErrorCode::ALL.len()
    );
    p.heading(2, "table-archetypes", "Table Archetypes (TableKind)");
    p.table(&["Kind ID", "Display Label", "Supported Subcolumn Modes"], |p| {
        for kind in TableKind::ALL {
            let slug = match kind {
                TableKind::Xy => "xy",
                TableKind::Column => "column",
                TableKind::Grouped => "grouped",
                TableKind::Contingency => "contingency",
                TableKind::Survival => "survival",
                TableKind::PartsOfWhole => "parts_of_whole",
                TableKind::MultipleVariables => "multiple_variables",
                TableKind::Nested => "nested",
            };
            let anchor = p.record(&mut expected.table_kinds, format!("table-{slug}"), format!("{} table", kind.label()), "Table Archetype");
            let allowed: Vec<&str> = submodes.iter().filter(|(m, _)| kind.allows_subcolumn_mode(*m)).map(|(_, id)| *id).collect();
            p.tr(Some(&anchor), &[&code(slug), &eh(kind.label()), &eh(&allowed.join(", "))]);
        }
    });
    p.heading(2, "subcolumn-modes", "Subcolumn Modes (SubcolumnMode)");
    p.table(&["Mode", "Subcolumns", "Pre-summarized", "Parametric Moments", "Headers"], |p| {
        for (mode, id) in submodes {
            let (n, pre, pm) =
                (mode.subcolumn_count().to_string(), mode.is_pre_summarized().to_string(), mode.supports_parametric_moments().to_string());
            p.tr(Some(&format!("subcolumn-{id}")), &[&code(id), &n, &pre, &pm, &eh(&mode.subcolumn_labels().join(", "))]);
        }
    });
    p.heading(2, "analysis-kinds", "Analysis Kinds (AnalysisKind)");
    p.table(&["Analysis Kind", "Reference Link", "Scope Summary"], |p| {
        for (slug, title, summary) in analysis_meta {
            let (reg_a, doc_a) = (format!("analysis-kind-{slug}"), format!("analysis-{slug}"));
            let target_page = defined_analysis_anchors.get(&doc_a);
            expected.analysis_kinds.push((*slug).to_owned());
            p.az.push(AzEntry {
                term: title.to_owned(),
                category: String::from("Analysis Kind"),
                rel_href: target_page.map_or_else(|| format!("registry/tables.html#{reg_a}"), |pg| format!("{pg}#{doc_a}")),
            });
            let cell_href = target_page.map_or_else(|| format!("#{reg_a}"), |pg| format!("../{pg}#{doc_a}"));
            p.tr(Some(&reg_a), &[&code(slug), &format!("<a href=\"{cell_href}\">{}</a>", eh(title)), &eh(summary)]);
        }
    });
    p.heading(2, "analysis-catalog", "Interactive Analysis Catalog Entries");
    p.table(&["Catalog ID", "Label", "Category", "Summary"], |p| {
        for item in ANALYSIS_CATALOG {
            p.tr(None, &[&code(item.id), &eh(item.label), &eh(item.category().label()), &eh(item.summary)]);
        }
    });
    p.heading(2, "power-families", "Statistical Power Test Families");
    p.table(&["Family", "Default Standardized Effect Size"], |p| {
        for fam in PowerTestFamily::ALL {
            p.tr(None, &[&eh(fam.label()), &code(fam.default_effect_label())]);
        }
    });
    p.heading(2, "info-keys", "Standard Info Sheet Keys");
    p.body.push_str("<ul>\n");
    STANDARD_INFO_KEYS.iter().for_each(|k| {
        let _ = writeln!(p.body, "  <li><code>{}</code></li>", eh(k));
    });
    p.body.push_str("</ul>\n");
    p.heading(2, "error-codes", "Engine Error Codes (ErrorCode)");
    p.table(&["Code", "Category"], |p| {
        for code_v in ErrorCode::ALL {
            let id = format!("error-{}", code_v.as_str());
            p.az(code_v.as_str(), format!("ErrorCode ({})", code_v.category().as_str()), &id);
            p.tr(Some(&id), &[&code(code_v.as_str()), &code(code_v.category().as_str())]);
        }
    });
    p.finish()
}
