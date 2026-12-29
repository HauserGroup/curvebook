//! Generated registry of import/export formats, JSON Schemas (with defaults), and supported UI locales.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use curvebook_format::registry::{DESC_PLATE_MAP, FormatDescriptor, FormatKind, FormatRegistry};
use curvebook_ui_egui::i18n::LOCALES;

use super::super::markdown::{escape_html as eh, github_slug};
use super::{AzEntry, ExpectedCoverage, PageBuilder, RegistryPageSpec, code, format_json_default, kebab_id};

pub(super) fn build_formats_page(root: &Path, az: &mut Vec<AzEntry>, expected: &mut ExpectedCoverage) -> Result<RegistryPageSpec, String> {
    let reg = FormatRegistry::default_registry();
    let (mut import_ids, mut export_ids, mut seen, mut merged) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new(), Vec::<FormatDescriptor>::new());
    for (list, is_imp) in [(reg.supported_import_formats(), true), (reg.supported_export_formats(), false)] {
        for d in list {
            (if is_imp { &mut import_ids } else { &mut export_ids }).insert(d.id);
            if seen.insert(d.id) {
                merged.push(d);
            }
        }
    }
    if seen.insert(DESC_PLATE_MAP.id) {
        import_ids.insert(DESC_PLATE_MAP.id);
        export_ids.insert(DESC_PLATE_MAP.id);
        merged.push(DESC_PLATE_MAP);
    }
    let mut p = PageBuilder::new(
        "registry/formats.html",
        "Formats, schemas and locales registry",
        "Registered import/export file formats, JSON Schemas (preferences, batch-v1, document, archive, journal, plate-map), and supported locales.",
        24_576,
        az,
    );
    let _ = writeln!(
        p.body,
        "<p class=\"lead\">Import/export format descriptors compiled from <code>FormatRegistry::default_registry()</code> and <code>DESC_PLATE_MAP</code> (<strong>{}</strong> formats) alongside persisted JSON Schemas and supported UI locales.</p>",
        merged.len()
    );
    p.heading(2, "formats", "Registered Import & Export Formats");
    p.table(&["Format ID", "Label", "Extensions", "Category", "Import", "Export"], |p| {
        for d in &merged {
            let anchor = p.record(&mut expected.formats, format!("format-{}", kebab_id(d.id)), d.label, "File Format");
            let exts: Vec<String> = d.extensions.iter().map(|e| format!(".{e}")).collect();
            let kind_label = if d.id == DESC_PLATE_MAP.id {
                "Plate Map Layout"
            } else {
                match d.kind {
                    FormatKind::Archive => "Project Archive",
                    FormatKind::Template => "Project Template",
                    FormatKind::ProjectDir => "Unpacked Project Directory",
                    FormatKind::DelimitedText => "Delimited Text",
                    FormatKind::ForeignProject => "External Project Interchange",
                    FormatKind::ResultTable => "Structured Result Export",
                    FormatKind::FigureVector => "Vector Publication Figure",
                    FormatKind::FigureRaster => "Raster Publication Figure",
                }
            };
            p.tr(
                Some(&anchor),
                &[
                    &code(d.id),
                    &eh(d.label),
                    &code(&exts.join(", ")),
                    &eh(kind_label),
                    if import_ids.contains(d.id) { "yes" } else { "no" },
                    if export_ids.contains(d.id) { "yes" } else { "no" },
                ],
            );
        }
    });
    for (file, anchor, title, prefix) in [
        ("preferences.schema.json", "schema-preferences", "Preferences File Schema", Some("pref-")),
        ("batch-v1.schema.json", "schema-batch-v1", "Batch Manifest Schema (curvebook.batch.v1)", None),
        ("document.schema.json", "schema-document", "Project Document Schema", None),
        ("archive-manifest.schema.json", "schema-archive-manifest", "Archive Manifest Schema", None),
        ("journal-record.schema.json", "schema-journal-record", "Autosave Journal Record Schema", None),
        ("plate-map.schema.json", "schema-plate-map", "Plate Map Layout Schema (.cbplate)", None),
    ] {
        let raw = std::fs::read_to_string(root.join("docs/schemas").join(file)).map_err(|e| format!("read docs/schemas/{file}: {e}"))?;
        let val: serde_json::Value = serde_json::from_str(&raw).map_err(|e| format!("parse docs/schemas/{file}: {e}"))?;
        p.heading(2, anchor, title);
        if let Some(desc) = val.get("description").and_then(serde_json::Value::as_str) {
            let _ = writeln!(p.body, "<p>{}</p>", eh(desc));
        }
        if let Some(props) = val.get("properties").and_then(serde_json::Value::as_object) {
            p.table(&["Property Key", "Default", "Schema Type / Details"], |p| {
                for (key, pv) in props {
                    let row_id = prefix.map(|pfx| {
                        let pid = format!("{pfx}{}", github_slug(key));
                        if file == "preferences.schema.json" {
                            p.record(&mut expected.preference_keys, pid.clone(), format!("preference: {key}"), "Setting Key");
                        }
                        eh(&pid)
                    });
                    let def_cell = pv.get("default").map(format_json_default).unwrap_or_else(|| String::from("—"));
                    p.tr(row_id.as_deref(), &[&code(key), &def_cell, &code(&serde_json::to_string(pv).unwrap_or_else(|_| String::from("{}")))]);
                }
            });
        }
        let _ = writeln!(p.body, "<pre><code class=\"language-json\">{}</code></pre>", eh(&serde_json::to_string_pretty(&val).unwrap_or(raw)));
    }
    p.heading(2, "locales", "Supported Interface Locales (LOCALES)");
    let locales_html = LOCALES.iter().map(|t| code(t)).collect::<Vec<_>>().join(", ");
    let _ = writeln!(
        p.body,
        "<p>Registered locale tags compiled in <code>curvebook_ui_egui::i18n::LOCALES</code> (<strong>{}</strong> entries):</p>\n<p>{locales_html}</p>",
        LOCALES.len()
    );
    Ok(p.finish())
}
