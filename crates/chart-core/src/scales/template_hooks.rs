//! Template hook resolution (`{{info:...}}` and `{{result:...}}`) and compact scalar formatting.

use curvebook_doc::{ProjectDocument, SheetId};
use curvebook_text::expand_template_hooks;

use super::trim_decimal_str;

pub(in crate::scales) fn resolve_paired_info_id<'a>(doc: &'a ProjectDocument, primary_or_info_id: Option<&'a SheetId>) -> Option<&'a SheetId> {
    primary_or_info_id.and_then(|id| doc.paired_info_sheet_id(id).or_else(|| doc.info_sheet(id).map(|s| &s.id)))
}

/// Resolve `{{info:...}}` and `{{result:...}}` template hooks using `doc` and an optional primary
/// `DataSheet` (or direct `InfoSheet`) identifier.
#[must_use]
pub fn resolve_template_hooks(template: &str, doc: &ProjectDocument, primary_data_id: Option<&SheetId>) -> String {
    let paired_info_id = resolve_paired_info_id(doc, primary_data_id);
    resolve_template_hooks_with_info(template, doc, paired_info_id)
}

/// Resolve `{{info:...}}` and `{{result:...}}` template hooks using `doc` and an already-resolved
/// `paired_info_id` (`InfoSheet` identifier).
pub(crate) fn resolve_template_hooks_with_info(template: &str, doc: &ProjectDocument, paired_info_id: Option<&SheetId>) -> String {
    if !template.contains("{{") {
        return template.to_owned();
    }
    let paired_info = paired_info_id.and_then(|id| doc.info_sheet(id)).or_else(|| doc.info_sheets.first());
    expand_template_hooks(template, |token| resolve_single_hook(token, doc, paired_info))
}

fn resolve_single_hook(token: &str, doc: &ProjectDocument, paired_info: Option<&curvebook_doc::InfoSheet>) -> Option<String> {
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
            if !res.is_computed_up_to_date() {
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
            if !res.is_computed_up_to_date() {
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
