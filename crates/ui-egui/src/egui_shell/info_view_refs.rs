//! Downstream reference-index construction and template-hook preview resolution for `InfoSheet`s.

use std::collections::HashMap;

use curvebook_doc::{
    AnalysisKind, HookSource, InfoSheet, ParameterScope, ProjectDocument, SheetId, TableArchetype, VariableSource, extract_template_hooks,
};
use curvebook_transform::{DependencyTarget, extract_dependencies, parse_formula};

use crate::i18n::LocalePreset;

use super::format_localized_constant_value;
use crate::egui_shell::trailing_studio::InfoDownstreamRef;

/// Downstream document target referencing an [`curvebook_doc::InfoConstant`] via `HookSource::InfoConstant` or `{{info:...}}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoHookReference {
    pub target_sheet_id: SheetId,
    pub target_title: String,
    pub context: String,
}

/// Unified per-`InfoSheet` downstream-reference index shared between `info_view` and
/// `trailing_studio::metadata_hooks` (`CB-465`, `CB-487`).
#[doc(hidden)]
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InfoSheetRefIndex {
    pub(crate) by_constant: HashMap<String, Vec<InfoHookReference>>,
    pub(crate) downstream_refs: Vec<InfoDownstreamRef>,
}

fn matches_info_sheet_owner(doc: &ProjectDocument, info: &InfoSheet, hook_info_id: Option<&SheetId>, owner_source_data_id: Option<&SheetId>) -> bool {
    match hook_info_id {
        Some(explicit) => explicit == &info.id,
        None => {
            if let Some(ds_id) = owner_source_data_id {
                if let Some(ds) = doc.data_sheet(ds_id)
                    && let Some(bound_info) = ds.info_sheet_id.as_ref()
                {
                    return bound_info == &info.id;
                }
                if info.linked_data_sheets.contains(ds_id) {
                    return true;
                }
            }
            doc.info_sheets.first().is_some_and(|first| first.id == info.id)
        }
    }
}

fn collect_info_data_sheet_refs(doc: &ProjectDocument, info: &InfoSheet, index: &mut InfoSheetRefIndex) {
    for ds_id in &info.linked_data_sheets {
        if let Some(ds) = doc.data_sheet(ds_id) {
            index.downstream_refs.push(InfoDownstreamRef {
                target_sheet_id: ds.id.clone(),
                target_title: ds.title.clone(),
                section_tag: "Data",
                binding_summary: String::from("Paired info table"),
            });
        }
    }

    for ds in &doc.data_sheets {
        if ds.info_sheet_id.as_ref() == Some(&info.id)
            && let TableArchetype::MultipleVariables(mv) = &ds.archetype
        {
            for var in &mv.variables {
                if let VariableSource::Calculated { formula } = &var.source
                    && let Ok(expr) = parse_formula(formula)
                {
                    let info_keys: Vec<String> = extract_dependencies(&expr)
                        .into_iter()
                        .filter_map(|d| match d {
                            DependencyTarget::InfoConstant(k) if info.get_constant(&k).is_some() => Some(k),
                            _ => None,
                        })
                        .collect();
                    if !info_keys.is_empty() {
                        index.downstream_refs.push(InfoDownstreamRef {
                            target_sheet_id: ds.id.clone(),
                            target_title: ds.title.clone(),
                            section_tag: "Data",
                            binding_summary: format!("Formula `{}` uses Info({})", var.title, info_keys.join(", ")),
                        });
                        for k in info_keys {
                            let norm = k.trim().to_ascii_lowercase();
                            if !norm.is_empty() {
                                index.by_constant.entry(norm).or_default().push(InfoHookReference {
                                    target_sheet_id: ds.id.clone(),
                                    target_title: ds.title.clone(),
                                    context: format!("Formula `{}`", var.title),
                                });
                            }
                        }
                    }
                }
            }
        }

        let mut note_counts: HashMap<String, usize> = HashMap::new();
        for note in &ds.floating_notes {
            for hook in extract_template_hooks(&note.body_markdown) {
                if let HookSource::InfoConstant { info_sheet_id: hid, constant_name: cname } = hook
                    && matches_info_sheet_owner(doc, info, hid.as_ref(), Some(&ds.id))
                {
                    let trimmed = cname.trim();
                    if !trimmed.is_empty() {
                        *note_counts.entry(trimmed.to_ascii_lowercase()).or_default() += 1;
                        index.downstream_refs.push(InfoDownstreamRef {
                            target_sheet_id: ds.id.clone(),
                            target_title: ds.title.clone(),
                            section_tag: "Data",
                            binding_summary: format!("Note hook {{{{info:{trimmed}}}}}"),
                        });
                    }
                }
            }
        }
        for (norm, hits) in note_counts {
            index.by_constant.entry(norm).or_default().push(InfoHookReference {
                target_sheet_id: ds.id.clone(),
                target_title: ds.title.clone(),
                context: format!("Data Note ({hits} token{})", if hits == 1 { "" } else { "s" }),
            });
        }
    }
}

fn collect_info_result_sheet_refs(doc: &ProjectDocument, info: &InfoSheet, index: &mut InfoSheetRefIndex) {
    for rs in &doc.result_sheets {
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut emitted_nl_rules = false;
        if let AnalysisKind::NonlinearRegression(nl) = &rs.analysis.kind {
            for rule in &nl.parameter_rules {
                if let ParameterScope::HookedConstant(HookSource::InfoConstant { info_sheet_id: hid, constant_name: cname }) = &rule.scope
                    && matches_info_sheet_owner(doc, info, hid.as_ref(), rs.analysis.source_sheet_id.as_ref())
                {
                    let trimmed = cname.trim();
                    if !trimmed.is_empty() {
                        emitted_nl_rules = true;
                        index.downstream_refs.push(InfoDownstreamRef {
                            target_sheet_id: rs.id.clone(),
                            target_title: rs.title().to_owned(),
                            section_tag: "Result",
                            binding_summary: format!("Constraint `{}` <- {{{{info:{trimmed}}}}}", rule.name),
                        });
                    }
                }
            }
        }
        for hook in rs.analysis.kind.hooked_sources() {
            if let HookSource::InfoConstant { info_sheet_id: hid, constant_name: cname } = &hook
                && matches_info_sheet_owner(doc, info, hid.as_ref(), rs.analysis.source_sheet_id.as_ref())
            {
                let trimmed = cname.trim();
                if !trimmed.is_empty() {
                    *counts.entry(trimmed.to_ascii_lowercase()).or_default() += 1;
                    if !emitted_nl_rules {
                        index.downstream_refs.push(InfoDownstreamRef {
                            target_sheet_id: rs.id.clone(),
                            target_title: rs.title().to_owned(),
                            section_tag: "Result",
                            binding_summary: format!("Analysis hook {{{{info:{trimmed}}}}}"),
                        });
                    }
                }
            }
        }
        for (norm, count) in counts {
            index.by_constant.entry(norm).or_default().push(InfoHookReference {
                target_sheet_id: rs.id.clone(),
                target_title: rs.title().to_owned(),
                context: format!("Analysis ({count} hook{})", if count == 1 { "" } else { "s" }),
            });
        }
    }
}

struct InlineHookTarget<'a> {
    sheet_id: &'a SheetId,
    title: &'a str,
    section_tag: &'static str,
    context_prefix: &'static str,
    owner_data_id: Option<&'a SheetId>,
}

fn record_inline_sheet_hooks(
    doc: &ProjectDocument,
    info: &InfoSheet,
    target: &InlineHookTarget<'_>,
    hooks: impl IntoIterator<Item = (&'static str, HookSource)>,
    index: &mut InfoSheetRefIndex,
) {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (summary_prefix, hook) in hooks {
        if let HookSource::InfoConstant { info_sheet_id: hid, constant_name: cname } = hook
            && matches_info_sheet_owner(doc, info, hid.as_ref(), target.owner_data_id)
        {
            let trimmed = cname.trim();
            if !trimmed.is_empty() {
                *counts.entry(trimmed.to_ascii_lowercase()).or_default() += 1;
                index.downstream_refs.push(InfoDownstreamRef {
                    target_sheet_id: target.sheet_id.clone(),
                    target_title: target.title.to_owned(),
                    section_tag: target.section_tag,
                    binding_summary: format!("{summary_prefix} {{{{info:{trimmed}}}}}"),
                });
            }
        }
    }
    for (norm, hits) in counts {
        index.by_constant.entry(norm).or_default().push(InfoHookReference {
            target_sheet_id: target.sheet_id.clone(),
            target_title: target.title.to_owned(),
            context: format!("{} ({hits} token{})", target.context_prefix, if hits == 1 { "" } else { "s" }),
        });
    }
}

/// Build the unified downstream-reference index for `info` across paired data sheets, MV formulas,
/// all analysis hooks, graph/layout/data inline template hooks, and floating notes (`CB-465`, `CB-487`).
#[must_use]
pub(crate) fn build_info_sheet_ref_index(doc: &ProjectDocument, info: &InfoSheet) -> InfoSheetRefIndex {
    let mut index = InfoSheetRefIndex::default();
    collect_info_data_sheet_refs(doc, info, &mut index);
    collect_info_result_sheet_refs(doc, info, &mut index);

    for gs in &doc.graph_sheets {
        let mut hooks: Vec<(&'static str, HookSource)> = gs.spec.inline_hooks().into_iter().map(|h| ("Text/title hook", h)).collect();
        for note in &gs.floating_notes {
            hooks.extend(extract_template_hooks(&note.body_markdown).into_iter().map(|h| ("Note hook", h)));
        }
        let target = InlineHookTarget {
            sheet_id: &gs.id,
            title: &gs.title,
            section_tag: "Graph",
            context_prefix: "Graph",
            owner_data_id: Some(&gs.spec.primary_source_sheet_id),
        };
        record_inline_sheet_hooks(doc, info, &target, hooks, &mut index);
    }

    for ls in &doc.layout_sheets {
        let mut hooks: Vec<(&'static str, HookSource)> = ls.spec.inline_hooks().into_iter().map(|h| ("Callout hook", h)).collect();
        for note in &ls.floating_notes {
            hooks.extend(extract_template_hooks(&note.body_markdown).into_iter().map(|h| ("Note hook", h)));
        }
        let target = InlineHookTarget { sheet_id: &ls.id, title: &ls.title, section_tag: "Layout", context_prefix: "Layout", owner_data_id: None };
        record_inline_sheet_hooks(doc, info, &target, hooks, &mut index);
    }

    index
}

/// Discover every downstream analysis, MV formula, graph annotation, layout callout, and floating note
/// referencing `constant_name` on `info_sheet_id`.
#[must_use]
pub fn count_constant_hook_references(doc: &ProjectDocument, info_sheet_id: &SheetId, constant_name: &str) -> Vec<InfoHookReference> {
    let needle = constant_name.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return Vec::new();
    }
    let Some(info) = doc.info_sheet(info_sheet_id) else {
        return Vec::new();
    };
    build_info_sheet_ref_index(doc, info).by_constant.remove(&needle).unwrap_or_default()
}

fn format_hook_result_scalar(value: f64, locale_preset: &LocalePreset) -> String {
    let raw = curvebook_math::format::format_adaptive_scalar(value, 4);
    crate::grid_view::localize_decimal_str(raw, locale_preset)
}

/// Resolve `{{info:...}}`, `{{result:...}}`, and `{{file:...}}` template hooks with explicit active
/// project file path metadata.
pub(crate) fn resolve_hook_preview_with_file(
    doc: &ProjectDocument,
    owning_info: Option<&InfoSheet>,
    locale_preset: &LocalePreset,
    file_path: Option<&std::path::Path>,
    token: &str,
) -> Option<String> {
    let trimmed = token.trim();
    if let Some(rest) = trimmed.strip_prefix("info:") {
        let mut parts = rest.splitn(2, ':');
        let first = parts.next()?.trim();
        if let Some(second) = parts.next() {
            return doc
                .info_sheet(&SheetId::new(first))
                .and_then(|s| s.get_constant(second))
                .map(|c| format_localized_constant_value(&c.value, locale_preset));
        }
        return owning_info
            .or_else(|| doc.info_sheets.first())
            .and_then(|s| s.get_constant(first))
            .map(|c| format_localized_constant_value(&c.value, locale_preset));
    }
    if let Some(rest) = trimmed.strip_prefix("result:") {
        let parts: Vec<&str> = rest.split(':').map(str::trim).collect();
        if let [sid, key] = parts.as_slice() {
            return doc
                .result_sheet(&SheetId::new(*sid))
                .and_then(|rs| rs.lookup_scalar(key, None))
                .map(|v| format_hook_result_scalar(v, locale_preset));
        }
        if let [sid, ds, key] = parts.as_slice()
            && let Ok(idx) = ds.parse::<usize>()
        {
            return doc
                .result_sheet(&SheetId::new(*sid))
                .and_then(|rs| rs.lookup_scalar(key, Some(idx)))
                .map(|v| format_hook_result_scalar(v, locale_preset));
        }
    }
    if let Some(rest) = trimmed.strip_prefix("file:") {
        let kind = curvebook_doc::FileConstantKind::from_token(rest)?;
        return match kind {
            curvebook_doc::FileConstantKind::FileName => file_path.and_then(|p| p.file_name()).and_then(|s| s.to_str()).map(str::to_owned),
            curvebook_doc::FileConstantKind::FileStem => file_path.and_then(|p| p.file_stem()).and_then(|s| s.to_str()).map(str::to_owned),
            curvebook_doc::FileConstantKind::CurveBookVersion => Some(env!("CARGO_PKG_VERSION").to_owned()),
            curvebook_doc::FileConstantKind::DataSheetCount => Some(doc.data_sheets.len().to_string()),
            curvebook_doc::FileConstantKind::GraphSheetCount => Some(doc.graph_sheets.len().to_string()),
        };
    }
    None
}

/// Validate strict 10-byte ASCII ISO date shape `YYYY-MM-DD` with per-month max days
/// (`Feb <= 29`, `Apr/Jun/Sep/Nov <= 30`, others `<= 31`; no leap-year arithmetic per `AGENTS.md`).
pub(crate) fn is_valid_iso_date(raw: &str) -> bool {
    let bytes = raw.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    if !bytes[0..4].iter().all(u8::is_ascii_digit) || !bytes[5..7].iter().all(u8::is_ascii_digit) || !bytes[8..10].iter().all(u8::is_ascii_digit) {
        return false;
    }
    let (Some(y_str), Some(m_str), Some(d_str)) = (raw.get(0..4), raw.get(5..7), raw.get(8..10)) else {
        return false;
    };
    let Ok(year) = y_str.parse::<u16>() else { return false };
    let Ok(month) = m_str.parse::<u8>() else { return false };
    let Ok(day) = d_str.parse::<u8>() else { return false };
    let max_day = match month {
        2 => 29,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return false,
    };
    (1..=9999).contains(&year) && (1..=max_day).contains(&day)
}

pub(super) fn render_formatted_markdown_preview(ui: &mut egui::Ui, markdown: &str, tokens: &crate::egui_shell::Tokens) {
    if markdown.trim().is_empty() {
        ui.colored_label(tokens.text_muted, "(No experimental notes recorded yet)");
        return;
    }
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            ui.add_space(4.0);
        } else if let Some(heading) = trimmed.strip_prefix("## ").or_else(|| trimmed.strip_prefix("# ")) {
            ui.label(egui::RichText::new(heading).font(crate::egui_shell::fonts::title_font_id(ui.ctx(), tokens)).color(tokens.text_strong));
        } else if let Some(bullet) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            ui.label(egui::RichText::new(format!("• {bullet}")).color(tokens.text_primary));
        } else if let Some(code) = trimmed.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
            ui.label(egui::RichText::new(code).monospace().color(tokens.text_primary));
        } else {
            ui.label(egui::RichText::new(trimmed).color(tokens.text_primary));
        }
    }
}

pub(super) fn render_file_and_linked_sources_summary(
    ui: &mut egui::Ui,
    app: &crate::UiApp,
    doc: &ProjectDocument,
    info: &InfoSheet,
    tokens: &crate::egui_shell::Tokens,
    enabled: bool,
    meta: &mut crate::egui_shell::FrameInspectMeta,
) {
    let heading = crate::i18n::tr_or_fallback(tokens.locale, "info.file_sources.heading", "File & Linked Sources");
    egui::CollapsingHeader::new(egui::RichText::new(heading).small().strong().color(tokens.text_strong))
        .id_salt(("egui_shell.info.file_sources", info.id.as_str()))
        .default_open(false)
        .show(ui, |ui| {
            let file_name = app.session().file_path().and_then(|p| p.file_name()).and_then(|s| s.to_str()).unwrap_or(crate::i18n::tr_or_fallback(
                tokens.locale,
                "info.file_sources.unsaved",
                "Unsaved project",
            ));
            ui.horizontal_wrapped(|row| {
                row.label(
                    egui::RichText::new(crate::i18n::tr_or_fallback(tokens.locale, "info.file_sources.project_file", "Project file"))
                        .small()
                        .color(tokens.text_muted),
                );
                row.label(egui::RichText::new(file_name).small().strong().color(tokens.text_primary));
                let copy_lbl = crate::i18n::tr_or_fallback(tokens.locale, "info.file_sources.copy_hook", "Copy {{file:name}}");
                let copy_resp = row
                    .add_enabled(enabled, crate::egui_shell::ui_kit::egui_button(row, copy_lbl, crate::egui_shell::ui_kit::ButtonRole::Ghost, false));
                meta.record_response(
                    row,
                    &copy_resp,
                    crate::egui_shell::FrameInspectEntryInput {
                        widget_id: "info.file_sources.copy_name_hook",
                        role: "button",
                        label: copy_lbl,
                        command_id: None,
                        value: None,
                        enabled,
                        disabled_reason: (!enabled).then_some("modal dialog is active"),
                        z_layer: crate::inspect::ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if copy_resp.clicked() && enabled {
                    row.ctx().copy_text(String::from("{{file:name}}"));
                }
            });

            let mut linked_sources: Vec<(String, String)> = Vec::new();
            for ds in &doc.data_sheets {
                if ds.info_sheet_id.as_ref() != Some(&info.id) && !info.linked_data_sheets.contains(&ds.id) {
                    continue;
                }
                for reg in &ds.linked_regions {
                    if let Some(raw_path) = reg.spec.source.external_path() {
                        let base = std::path::Path::new(raw_path).file_name().and_then(|n| n.to_str()).unwrap_or(raw_path);
                        let loc = match &reg.spec.source {
                            curvebook_doc::LinkSource::ExternalXlsx { target, .. } => format!("{base} · {}", target.display_label()),
                            _ => base.to_owned(),
                        };
                        linked_sources.push((ds.title.clone(), loc));
                    }
                }
            }
            if !linked_sources.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(crate::i18n::tr_or_fallback(tokens.locale, "info.file_sources.linked_heading", "Linked external data"))
                        .small()
                        .color(tokens.text_muted),
                );
                for (ds_title, loc) in linked_sources {
                    ui.label(egui::RichText::new(format!("• {ds_title}: {loc}")).small().color(tokens.text_primary));
                }
            }
        });
}
