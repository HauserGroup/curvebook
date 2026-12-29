//! Typed registry reference generators for the CurveBook static manual (`R12.1`, `R12.4`).

mod commands;
mod defaults;
mod equations;
mod formats;
mod graphs;
mod tables;

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use curvebook_doc::analysis::ALL_ANALYSIS_DESCRIPTORS;

use super::markdown::{TocHeading, escape_html as eh};

#[path = "../../../../apps/curvebook-cli/src/cli_catalog.rs"]
#[allow(dead_code)]
pub(crate) mod cli_catalog;

pub(crate) use graphs::axis_scale_doc_labels;

#[derive(Debug, Clone)]
pub struct RegistryPageSpec {
    pub title: String,
    pub description: String,
    pub rel_path: String,
    pub h1: String,
    pub toc_headings: Vec<TocHeading>,
    pub body_html: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AzEntry {
    pub term: String,
    pub category: String,
    pub rel_href: String,
}

#[derive(Debug, Clone, Default)]
pub struct ExpectedCoverage {
    pub engine_commands: Vec<String>,
    pub ui_commands: Vec<String>,
    pub ui_shortcuts: Vec<String>,
    pub mcp_tools: Vec<String>,
    pub mcp_prompts: Vec<String>,
    pub cli_commands: Vec<String>,
    pub analysis_kinds: Vec<String>,
    pub fit_equations: Vec<String>,
    pub graph_kinds: Vec<String>,
    pub graph_options: Vec<String>,
    pub table_kinds: Vec<String>,
    pub formats: Vec<String>,
    pub preference_keys: Vec<String>,
    pub default_rationales: Vec<String>,
}

pub struct RegistryBundle {
    pub pages: Vec<RegistryPageSpec>,
    pub az_entries: Vec<AzEntry>,
    pub expected: ExpectedCoverage,
}

pub fn generate_registry_pages(root: &Path, defined_analysis_anchors: &BTreeMap<String, String>) -> Result<RegistryBundle, String> {
    let (mut az, mut expected) = (Vec::new(), ExpectedCoverage::default());
    let pages = vec![
        commands::build_cli_page(&mut az, &mut expected),
        commands::build_commands_page(&mut az, &mut expected),
        defaults::build_defaults_page(root, &mut az, &mut expected)?,
        equations::build_equations_page(&mut az, &mut expected),
        formats::build_formats_page(root, &mut az, &mut expected)?,
        graphs::build_graphs_page(&mut az, &mut expected),
        commands::build_mcp_page(&mut az, &mut expected),
        commands::build_shortcuts_page(&mut az, &mut expected),
        tables::build_tables_page(defined_analysis_anchors, &mut az, &mut expected),
    ];
    Ok(RegistryBundle { pages, az_entries: az, expected })
}

#[must_use]
pub fn all_analysis_kinds_meta() -> Vec<(&'static str, &'static str, &'static str)> {
    ALL_ANALYSIS_DESCRIPTORS.iter().map(|d| (d.slug, d.title, d.description)).collect()
}

#[must_use]
pub(crate) fn cli_subcommand_ids() -> Vec<&'static str> {
    cli_catalog::CLI_COMMANDS.iter().map(|c| c.id).collect()
}

pub(super) fn kebab_id(raw: &str) -> String {
    let (mut out, mut prev_dash) = (String::with_capacity(raw.len()), false);
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    out.trim_matches('-').to_owned()
}

pub(super) fn write_tr(out: &mut String, id: Option<&str>, cells_html: &[&str]) {
    match id {
        Some(i) => {
            let _ = write!(out, "<tr id=\"{i}\" tabindex=\"-1\">");
        }
        None => out.push_str("<tr>"),
    }
    for c in cells_html {
        let _ = write!(out, "<td>{c}</td>");
    }
    out.push_str("</tr>\n");
}

pub(super) fn code(s: &str) -> String {
    format!("<code>{}</code>", eh(s))
}

pub(super) fn format_json_default(val: &serde_json::Value) -> String {
    match serde_json::to_string(val) {
        Ok(s) => code(&s),
        Err(_) => String::from("—"),
    }
}

pub(super) fn escape_inline_backticks(raw: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(raw.len() + 16), raw);
    while let Some((before, after)) = rest.split_once('`') {
        out.push_str(&eh(before));
        if let Some((c, tail)) = after.split_once('`') {
            let _ = write!(out, "<code>{}</code>", eh(c));
            rest = tail;
        } else {
            out.push('`');
            rest = after;
        }
    }
    out.push_str(&eh(rest));
    out
}

pub(super) struct PageBuilder<'a> {
    pub(super) rel_path: &'static str,
    pub(super) title: &'static str,
    pub(super) description: &'static str,
    pub(super) toc: Vec<TocHeading>,
    pub(super) body: String,
    pub(super) az: &'a mut Vec<AzEntry>,
}

impl<'a> PageBuilder<'a> {
    pub(super) fn new(rel_path: &'static str, title: &'static str, description: &'static str, cap: usize, az: &'a mut Vec<AzEntry>) -> Self {
        Self { rel_path, title, description, toc: Vec::new(), body: String::with_capacity(cap), az }
    }

    pub(super) fn heading(&mut self, level: u8, id: &str, text: &str) {
        self.toc.push(TocHeading { level, id: id.to_owned(), text: text.to_owned() });
        let _ = writeln!(self.body, "<h{level} id=\"{}\" tabindex=\"-1\">{}</h{level}>", eh(id), eh(text));
    }

    pub(super) fn table(&mut self, headers: &[&str], rows: impl FnOnce(&mut Self)) {
        self.body.push_str("<div class=\"table-wrap\"><table>\n<thead><tr>");
        headers.iter().for_each(|h| {
            let _ = write!(self.body, "<th>{h}</th>");
        });
        self.body.push_str("</tr></thead>\n<tbody>\n");
        rows(self);
        self.body.push_str("</tbody>\n</table></div>\n");
    }

    pub(super) fn tr(&mut self, id: Option<&str>, cells_html: &[&str]) {
        write_tr(&mut self.body, id, cells_html);
    }

    pub(super) fn az(&mut self, term: impl Into<String>, category: impl Into<String>, anchor: &str) {
        self.az.push(AzEntry { term: term.into(), category: category.into(), rel_href: format!("{}#{anchor}", self.rel_path) });
    }

    pub(super) fn record(&mut self, bucket: &mut Vec<String>, anchor: String, term: impl Into<String>, category: impl Into<String>) -> String {
        self.az(term, category, &anchor);
        bucket.push(anchor.clone());
        anchor
    }

    pub(super) fn finish(self) -> RegistryPageSpec {
        RegistryPageSpec {
            title: self.title.to_owned(),
            description: self.description.to_owned(),
            rel_path: self.rel_path.to_owned(),
            h1: self.title.to_owned(),
            toc_headings: self.toc,
            body_html: self.body,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn registries_cover_tables_equations_graphs_formats_and_defaults() {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let (mut az, mut exp) = (Vec::new(), ExpectedCoverage::default());

        let tables = tables::build_tables_page(&BTreeMap::new(), &mut az, &mut exp);
        assert!(
            tables.body_html.contains("<td>Transform &amp; Derive</td>")
                && tables.body_html.contains("<td>XY &amp; Regression</td>")
                && !tables.body_html.contains("<td>Transform & Derive</td>")
        );

        assert_eq!(
            (equations::format_bound_f64(0.0), equations::format_bound_f64(1e-30), equations::format_bound_f64(0.05)),
            (String::from("0"), String::from("1e-30"), String::from("0.05"))
        );
        let eq = equations::build_equations_page(&mut az, &mut exp);
        assert!(eq.body_html.contains("1e-30") && !eq.body_html.contains("0.000000000000000000000000000001"));

        let graphs = graphs::build_graphs_page(&mut az, &mut exp);
        assert!(
            graphs.body_html.contains("id=\"palette-curvebook\"")
                && graphs.body_html.contains("<span class=\"badge\">default</span>")
                && graphs.body_html.contains("id=\"frame-open-l\"")
                && graphs.body_html.contains("id=\"scale-linear\"")
        );

        let formats = formats::build_formats_page(workspace, &mut az, &mut exp).unwrap();
        assert!(formats.body_html.contains("<th>Default</th>") && formats.body_html.contains("<code>&quot;en&quot;</code>"));

        let defs = defaults::build_defaults_page(workspace, &mut az, &mut exp).unwrap();
        assert_eq!(exp.default_rationales.len(), curvebook_doc::ALL_STATISTICAL_DEFAULT_RATIONALES.len());
        assert!(
            defs.body_html.contains("id=\"default-welch_unpaired\"")
                && defs.body_html.contains("252 × 180 pt")
                && defs.body_html.contains("174 × 120 mm")
                && defs.body_html.contains("preferences.schema.json")
                && defs.body_html.contains("batch-v1.schema.json")
        );
    }
}
