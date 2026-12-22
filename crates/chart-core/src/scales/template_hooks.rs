//! Template hook resolution (`{{info:...}}`, `{{result:...}}`, and `{{file:...}}`) and compact scalar formatting.

use curvebook_doc::{FileConstantKind, ProjectDocument, SheetId};
use curvebook_text::expand_template_hooks;

use super::trim_decimal_str;

/// Optional runtime file metadata supplied when expanding `{{file:...}}` template hooks.
#[derive(Debug, Clone, Copy, Default)]
pub struct FileHookContext<'a> {
    /// Active project file basename including extension (e.g. `"qpcr_run3.curvebook"`).
    pub file_name: Option<&'a str>,
    /// Active project file stem without extension (e.g. `"qpcr_run3"`).
    pub file_stem: Option<&'a str>,
    /// Running CurveBook version string (defaults to `env!("CARGO_PKG_VERSION")` when `None`).
    pub curvebook_version: Option<&'a str>,
    /// Last saved UTC date/timestamp when known.
    pub saved_date: Option<&'a str>,
}

pub(in crate::scales) fn resolve_paired_info_id<'a>(doc: &'a ProjectDocument, primary_or_info_id: Option<&'a SheetId>) -> Option<&'a SheetId> {
    primary_or_info_id.and_then(|id| doc.paired_info_sheet_id(id).or_else(|| doc.info_sheet(id).map(|s| &s.id)))
}

/// Resolve `{{info:...}}`, `{{result:...}}`, and `{{file:...}}` template hooks using `doc` and an
/// optional primary `DataSheet` (or direct `InfoSheet`) identifier.
#[must_use]
pub fn resolve_template_hooks(template: &str, doc: &ProjectDocument, primary_data_id: Option<&SheetId>) -> String {
    let paired_info_id = resolve_paired_info_id(doc, primary_data_id);
    resolve_template_hooks_with_info_and_file(template, doc, paired_info_id, None)
}

/// Resolve `{{info:...}}`, `{{result:...}}`, and `{{file:...}}` template hooks using `doc`, an
/// optional primary sheet identifier, and explicit [`FileHookContext`] metadata.
#[must_use]
pub fn resolve_template_hooks_with_context(
    template: &str,
    doc: &ProjectDocument,
    primary_data_id: Option<&SheetId>,
    file_ctx: Option<&FileHookContext<'_>>,
) -> String {
    let paired_info_id = resolve_paired_info_id(doc, primary_data_id);
    resolve_template_hooks_with_info_and_file(template, doc, paired_info_id, file_ctx)
}

/// Resolve template hooks using `doc` and an already-resolved `paired_info_id` (`InfoSheet` identifier).
pub(crate) fn resolve_template_hooks_with_info(template: &str, doc: &ProjectDocument, paired_info_id: Option<&SheetId>) -> String {
    resolve_template_hooks_with_info_and_file(template, doc, paired_info_id, None)
}

pub(crate) fn resolve_template_hooks_with_info_and_file(
    template: &str,
    doc: &ProjectDocument,
    paired_info_id: Option<&SheetId>,
    file_ctx: Option<&FileHookContext<'_>>,
) -> String {
    if !template.contains("{{") {
        return template.to_owned();
    }
    let paired_info = paired_info_id.and_then(|id| doc.info_sheet(id)).or_else(|| doc.info_sheets.first());
    expand_template_hooks(template, |token| resolve_single_hook(token, doc, paired_info, file_ctx))
}

fn resolve_single_hook(
    token: &str,
    doc: &ProjectDocument,
    paired_info: Option<&curvebook_doc::InfoSheet>,
    file_ctx: Option<&FileHookContext<'_>>,
) -> Option<String> {
    let parts: Vec<&str> = token.split(':').map(str::trim).collect();
    match parts.as_slice() {
        ["info", name] if !name.is_empty() => {
            let text = paired_info.and_then(|i| i.get_constant(name)).map(|c| c.value.display_text())?;
            (!text.is_empty()).then_some(text)
        }
        ["info", sheet, name] if !sheet.is_empty() && !name.is_empty() => {
            let text = doc.info_sheet(&SheetId::new(*sheet)).and_then(|i| i.get_constant(name)).map(|c| c.value.display_text())?;
            (!text.is_empty()).then_some(text)
        }
        ["result", sheet, param] if !sheet.is_empty() && !param.is_empty() => {
            let res = doc.result_sheet(&SheetId::new(*sheet))?;
            if !res.is_computed_readable() {
                return None;
            }
            let needle = param.trim();
            let val = res
                .scalars
                .iter()
                .find(|s| {
                    s.key.trim().eq_ignore_ascii_case(needle)
                        && s.value.is_finite()
                        && !crate::equation_box::is_unstable_masked_scalar(res, &s.key, s.data_set_index, Some(doc))
                })
                .or_else(|| {
                    if !matches!(res.analysis.kind, curvebook_doc::AnalysisKind::SimpleLogisticRegression(_)) {
                        return None;
                    }
                    let ds_title = crate::equation_box::dataset_title_for_result(doc, res, 0)?;
                    let prefixed = format!("{ds_title}.{needle}");
                    res.scalars.iter().find(|s| {
                        s.data_set_index.is_none()
                            && s.key.trim().eq_ignore_ascii_case(&prefixed)
                            && s.value.is_finite()
                            && !crate::equation_box::is_unstable_masked_scalar(res, &s.key, Some(0), Some(doc))
                    })
                })
                .map(|s| s.value)?;
            Some(format_scalar_clean(val))
        }
        ["result", sheet, ds_str, param] if !sheet.is_empty() && !param.is_empty() => {
            let ds = ds_str.parse::<usize>().ok()?;
            let res = doc.result_sheet(&SheetId::new(*sheet))?;
            if !res.is_computed_readable() {
                return None;
            }
            let needle = param.trim();
            // Match the exact dataset index first; fall back to sheet-global scalars
            // (`data_set_index == None`) or legacy pre-Wave-1 SimpleLogisticRegression
            // `"{ds_title}.{param}"` scalars, never to a different dataset or an unstable scalar.
            let val = res
                .scalars
                .iter()
                .find(|s| {
                    s.data_set_index == Some(ds)
                        && s.key.trim().eq_ignore_ascii_case(needle)
                        && s.value.is_finite()
                        && !crate::equation_box::is_unstable_masked_scalar(res, &s.key, Some(ds), Some(doc))
                })
                .or_else(|| {
                    res.scalars.iter().find(|s| {
                        s.data_set_index.is_none()
                            && s.key.trim().eq_ignore_ascii_case(needle)
                            && s.value.is_finite()
                            && !crate::equation_box::is_unstable_masked_scalar(res, &s.key, Some(ds), Some(doc))
                    })
                })
                .or_else(|| {
                    if !matches!(res.analysis.kind, curvebook_doc::AnalysisKind::SimpleLogisticRegression(_)) {
                        return None;
                    }
                    let ds_title = crate::equation_box::dataset_title_for_result(doc, res, ds)?;
                    let prefixed = format!("{ds_title}.{needle}");
                    res.scalars.iter().find(|s| {
                        s.data_set_index.is_none()
                            && s.key.trim().eq_ignore_ascii_case(&prefixed)
                            && s.value.is_finite()
                            && !crate::equation_box::is_unstable_masked_scalar(res, &s.key, Some(ds), Some(doc))
                    })
                })
                .map(|s| s.value)?;
            Some(format_scalar_clean(val))
        }
        ["file", key] => match FileConstantKind::from_token(key)? {
            FileConstantKind::FileName => file_ctx.and_then(|c| c.file_name).filter(|s| !s.is_empty()).map(str::to_owned),
            FileConstantKind::FileStem => file_ctx.and_then(|c| c.file_stem).filter(|s| !s.is_empty()).map(str::to_owned),
            FileConstantKind::CurveBookVersion => {
                let ver = file_ctx.and_then(|c| c.curvebook_version).unwrap_or(env!("CARGO_PKG_VERSION"));
                (!ver.is_empty()).then(|| ver.to_owned())
            }
            FileConstantKind::SavedDate => file_ctx.and_then(|c| c.saved_date).filter(|s| !s.is_empty()).map(str::to_owned),
            FileConstantKind::DataSheetCount => Some(doc.data_sheets.len().to_string()),
            FileConstantKind::GraphSheetCount => Some(doc.graph_sheets.len().to_string()),
        },
        _ => None,
    }
}

#[doc(hidden)]
pub fn format_scalar_clean(v: f64) -> String {
    if !v.is_finite() {
        return String::from("NaN");
    }
    let abs = v.abs();
    if abs > 0.0 && !(1e-3..1e5).contains(&abs) { format!("{v:.3e}") } else { trim_decimal_str(format!("{v:.4}")) }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};

    use super::{FileHookContext, resolve_template_hooks, resolve_template_hooks_with_context};

    #[test]
    fn file_constant_hooks_expand_with_context_and_doc_counts() {
        let mut doc = ProjectDocument::new("qPCR Study").unwrap();
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
        doc.add_data_sheet(DataSheet::new("ds-1", "dCt", TableArchetype::Column(col)).unwrap()).unwrap();

        let ctx = FileHookContext {
            file_name: Some("qpcr_run3.curvebook"),
            file_stem: Some("qpcr_run3"),
            curvebook_version: Some("0.3.0-test"),
            saved_date: Some("2026-12-22"),
        };
        let rendered = resolve_template_hooks_with_context(
            "{{file:name}} | {{file:stem}} | {{file:version}} | {{file:saved_date}} | {{file:data_sheets}} | {{file:graphs}}",
            &doc,
            None,
            Some(&ctx),
        );
        assert_eq!(rendered, "qpcr_run3.curvebook | qpcr_run3 | 0.3.0-test | 2026-12-22 | 1 | 0");

        // Without runtime FileHookContext, count & crate version hooks still resolve while path hooks remain literal.
        let no_ctx = resolve_template_hooks("{{file:name}} / {{file:data_sheets}}", &doc, None);
        assert_eq!(no_ctx, "{{file:name}} / 1");
    }
}
