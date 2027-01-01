//! Template hook resolution (`{{info:...}}`, `{{result:...}}`, and `{{file:...}}`) and compact scalar formatting.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use curvebook_doc::{FileConstantKind, ProjectDocument, SheetId};
use curvebook_text::expand_template_hooks;

use super::trim_decimal_str;

thread_local! {
    static ACTIVE_FILE_HOOK_PATH: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static ACTIVE_FILE_HOOK_SAVE_DATE: RefCell<Option<String>> = const { RefCell::new(None) };
    static ACTIVE_FILE_HOOK_SHEET_NAME: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Run `f` with `path` as the project file that `{{file:name}}` and `{{file:stem}}` refer to on this thread.
///
/// Hosts wrap scene compilation and export in this scope. With `None` the enclosing scope (if any)
/// stays in effect; outside every scope the two tokens remain literal, because the project has no file.
pub fn with_file_hook_path<R>(path: Option<&Path>, f: impl FnOnce() -> R) -> R {
    let Some(path) = path else {
        return f();
    };
    let _guard = core::mem::DropGuard::new(ACTIVE_FILE_HOOK_PATH.replace(Some(path.to_path_buf())), |prev| {
        ACTIVE_FILE_HOOK_PATH.set(prev);
    });
    f()
}

/// Run `f` with `save_date` (an ISO 8601 date string supplied by `curvebook-platform` or the caller)
/// bound to `{{file:save_date}}` on this thread.
///
/// Core crates stay strictly OS-free and never read the wall clock. With `None` or a blank string,
/// the enclosing scope (if any) stays in effect; outside every scope `{{file:save_date}}` remains literal.
pub fn with_file_hook_save_date<R>(save_date: Option<&str>, f: impl FnOnce() -> R) -> R {
    let Some(trimmed) = save_date.map(str::trim).filter(|s| !s.is_empty()) else {
        return f();
    };
    let _guard = core::mem::DropGuard::new(ACTIVE_FILE_HOOK_SAVE_DATE.replace(Some(trimmed.to_owned())), |prev| {
        ACTIVE_FILE_HOOK_SAVE_DATE.set(prev);
    });
    f()
}

/// Run `f` with `sheet_name` as the title of the currently rendered graph, layout, or exported sheet
/// that `{{file:sheet_name}}` refers to on this thread.
///
/// With `None` or an empty string, the enclosing scope (if any) stays in effect; outside every scope
/// `{{file:sheet_name}}` remains literal.
pub fn with_file_hook_sheet_name<R>(sheet_name: Option<&str>, f: impl FnOnce() -> R) -> R {
    let Some(name) = sheet_name.filter(|s| !s.is_empty()) else {
        return f();
    };
    let _guard = core::mem::DropGuard::new(ACTIVE_FILE_HOOK_SHEET_NAME.replace(Some(name.to_owned())), |prev| {
        ACTIVE_FILE_HOOK_SHEET_NAME.set(prev);
    });
    f()
}

fn active_file_name_part(part: impl Fn(&Path) -> Option<&OsStr>) -> Option<String> {
    ACTIVE_FILE_HOOK_PATH.with_borrow(|path| path.as_deref().and_then(part).map(|name| name.to_string_lossy().into_owned())).filter(|s| !s.is_empty())
}

fn active_save_date() -> Option<String> {
    ACTIVE_FILE_HOOK_SAVE_DATE.with_borrow(|date| date.clone()).filter(|s| !s.is_empty())
}

fn active_sheet_name() -> Option<String> {
    ACTIVE_FILE_HOOK_SHEET_NAME.with_borrow(|name| name.clone()).filter(|s| !s.is_empty())
}

pub(in crate::scales) fn resolve_paired_info_id<'a>(doc: &'a ProjectDocument, primary_or_info_id: Option<&'a SheetId>) -> Option<&'a SheetId> {
    primary_or_info_id.and_then(|id| doc.paired_info_sheet_id(id).or_else(|| doc.info_sheet(id).map(|s| &s.id)))
}

/// Resolve `{{info:...}}`, `{{result:...}}`, and `{{file:...}}` template hooks using `doc` and an
/// optional primary `DataSheet` (or direct `InfoSheet`) identifier.
#[must_use]
pub fn resolve_template_hooks(template: &str, doc: &ProjectDocument, primary_data_id: Option<&SheetId>) -> String {
    let paired_info_id = resolve_paired_info_id(doc, primary_data_id);
    resolve_template_hooks_with_info(template, doc, paired_info_id)
}

/// Fall back to a project's sole [`curvebook_doc::InfoSheet`] ONLY when it is not paired to any
/// `DataSheet` (so unpairing/deleting one sheet's InfoSheet never silently resolves against
/// another data sheet's paired InfoSheet).
fn fallback_unpaired_info(doc: &ProjectDocument) -> Option<&curvebook_doc::InfoSheet> {
    if doc.info_sheets.len() != 1 {
        return None;
    }
    let only = doc.info_sheets.first()?;
    let paired_to_any_data = !only.linked_data_sheets.is_empty() || doc.data_sheets.iter().any(|ds| ds.info_sheet_id.as_ref() == Some(&only.id));
    (!paired_to_any_data).then_some(only)
}

/// Resolve template hooks using `doc` and an already-resolved `paired_info_id` (`InfoSheet` identifier).
pub(crate) fn resolve_template_hooks_with_info(template: &str, doc: &ProjectDocument, paired_info_id: Option<&SheetId>) -> String {
    if !template.contains("{{") {
        return template.to_owned();
    }
    let paired_info = match paired_info_id {
        Some(id) => doc.info_sheet(id),
        None => fallback_unpaired_info(doc),
    };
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
            FileConstantKind::FileName => active_file_name_part(Path::file_name),
            FileConstantKind::FileStem => active_file_name_part(Path::file_stem),
            FileConstantKind::CurveBookVersion => Some(env!("CARGO_PKG_VERSION").to_owned()),
            FileConstantKind::DataSheetCount => Some(doc.data_sheets.len().to_string()),
            FileConstantKind::GraphSheetCount => Some(doc.graph_sheets.len().to_string()),
            FileConstantKind::SaveDate => active_save_date(),
            FileConstantKind::SheetName => active_sheet_name(),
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
    use std::path::Path;

    use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};

    use super::{resolve_template_hooks, with_file_hook_path, with_file_hook_save_date, with_file_hook_sheet_name};

    #[test]
    fn file_constant_hooks_expand_inside_the_file_scope_only() {
        let mut doc = ProjectDocument::new("qPCR Study").unwrap();
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 3).unwrap();
        doc.add_data_sheet(DataSheet::new("ds-1", "dCt", TableArchetype::Column(col)).unwrap()).unwrap();
        let expand = |template: &str| resolve_template_hooks(template, &doc, None);

        let rendered = with_file_hook_path(Some(Path::new("/lab/qpcr_run3.curvebook")), || {
            let nested = with_file_hook_path(Some(Path::new("other.curvebook")), || expand("{{file:stem}}"));
            assert_eq!(nested, "other");
            // A host without a path of its own keeps the enclosing scope.
            assert_eq!(with_file_hook_path(None, || expand("{{file:stem}}")), "qpcr_run3");
            expand("{{file:name}} | {{file:stem}} | {{file:version}} | {{file:data_sheets}} | {{file:graphs}}")
        });
        assert_eq!(rendered, format!("qpcr_run3.curvebook | qpcr_run3 | {} | 1 | 0", env!("CARGO_PKG_VERSION")));

        // An unsaved project has no file name or save date: both stay literal while count/version resolve.
        assert_eq!(
            expand("{{file:name}} / {{file:save_date}} / {{file:sheet_name}} / {{file:data_sheets}}"),
            "{{file:name}} / {{file:save_date}} / {{file:sheet_name}} / 1"
        );

        // SaveDate and SheetName expand only when explicitly supplied in scope, and restore cleanly on drop.
        let scoped = with_file_hook_save_date(Some("2026-04-15"), || {
            with_file_hook_sheet_name(Some("Figure 1"), || {
                let inner = with_file_hook_sheet_name(Some("Panel A"), || expand("{{file:sheet_name}} @ {{file:save_date}}"));
                assert_eq!(inner, "Panel A @ 2026-04-15");
                // Blank or None keeps enclosing scope.
                assert_eq!(with_file_hook_save_date(Some("   "), || expand("{{file:save_date}}")), "2026-04-15");
                assert_eq!(with_file_hook_sheet_name(None, || expand("{{file:sheet_name}}")), "Figure 1");
                expand("{{file:sheet_name}} | {{file:save_date}}")
            })
        });
        assert_eq!(scoped, "Figure 1 | 2026-04-15");
        assert_eq!(expand("{{file:save_date}} | {{file:sheet_name}}"), "{{file:save_date}} | {{file:sheet_name}}");
    }

    #[test]
    fn unscoped_info_hook_does_not_fall_back_to_another_sheets_paired_info() {
        use curvebook_doc::{ConstantValue, InfoSheet, SheetId};

        let mut doc = ProjectDocument::new("Info Pairing Isolation").unwrap();
        let mut d0 =
            DataSheet::new("d0", "D0", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
        let d1 = DataSheet::new("d1", "D1", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
        let mut info1 = InfoSheet::new_preseeded("info-1", "Info 1").unwrap();
        info1.set_constant("Kd", ConstantValue::Number(1.0), None).unwrap();
        info1.linked_data_sheets.push(SheetId::new("d0"));
        d0.info_sheet_id = Some(SheetId::new("info-1"));
        doc.add_data_sheet(d0).unwrap();
        doc.add_data_sheet(d1).unwrap();
        doc.add_info_sheet(info1).unwrap();

        // Paired d0 resolves its own info-1, while unpaired d1 stays unresolved (never steals d0's info-1).
        assert_eq!(resolve_template_hooks("Kd={{info:Kd}}", &doc, Some(&SheetId::new("d0"))), "Kd=1");
        assert_eq!(resolve_template_hooks("Kd={{info:Kd}}", &doc, Some(&SheetId::new("d1"))), "Kd={{info:Kd}}");

        // When a second info sheet is added (even unpaired), unscoped hooks on unpaired sheets remain unresolved.
        let mut info2 = InfoSheet::new_preseeded("info-2", "Info 2").unwrap();
        info2.set_constant("Kd", ConstantValue::Number(99.0), None).unwrap();
        doc.add_info_sheet(info2).unwrap();
        assert_eq!(resolve_template_hooks("Kd={{info:Kd}}", &doc, Some(&SheetId::new("d1"))), "Kd={{info:Kd}}");

        // A project with a single truly unpaired InfoSheet still resolves unscoped hooks.
        let mut single = ProjectDocument::new("Single Unpaired Info").unwrap();
        let ds = DataSheet::new("d0", "D0", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap())).unwrap();
        let mut info = InfoSheet::new_preseeded("info-only", "Only").unwrap();
        info.set_constant("Kd", ConstantValue::Number(42.0), None).unwrap();
        single.add_data_sheet(ds).unwrap();
        single.add_info_sheet(info).unwrap();
        assert_eq!(resolve_template_hooks("Kd={{info:Kd}}", &single, Some(&SheetId::new("d0"))), "Kd=42");
    }
}
