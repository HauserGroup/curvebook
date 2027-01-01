//! Consolidated sheet-ID remapping across all typed [`SheetId`] references and inline template
//! hooks (`{{info:...}}`, `{{result:...}}`, `{{scalar:...}}`) in a [`ProjectDocument`].
//!
//! Used both by external archive import sanitization and by project-merge collision renumbering
//! so every `SheetId`-bearing field in the document model is handled in one canonical place.

use std::collections::{BTreeMap, BTreeSet};

use crate::analysis::AnalysisKind;
use crate::graph::{GraphAnnotation, GraphSheet, GraphSpec};
use crate::ids::{FloatingNote, HookSource, ParsedHookToken, SheetId, extract_template_hooks, parse_hook_token_borrowed};
use crate::layout::{LayoutItem, LayoutSheet, LayoutSpec};
use crate::links::{DataSheet, LinkSource};
use crate::project::ProjectDocument;

/// Remap every top-level sheet `.id` AND every typed or text-embedded [`SheetId`] reference
/// across `doc` according to `remap`.
///
/// Sheet IDs not present in `remap` are left unchanged.
pub fn remap_document_sheet_ids(doc: &mut ProjectDocument, remap: &BTreeMap<SheetId, SheetId>) {
    if remap.is_empty() {
        return;
    }
    for ds in &mut doc.data_sheets {
        apply_sheet_remap(&mut ds.id, remap);
    }
    for info in &mut doc.info_sheets {
        apply_sheet_remap(&mut info.id, remap);
    }
    for rs in &mut doc.result_sheets {
        apply_sheet_remap(&mut rs.id, remap);
    }
    for gs in &mut doc.graph_sheets {
        apply_sheet_remap(&mut gs.id, remap);
    }
    for ls in &mut doc.layout_sheets {
        apply_sheet_remap(&mut ls.id, remap);
    }
    remap_document_sheet_references(doc, remap);
}

/// Remap every typed and text-embedded [`SheetId`] reference across `doc` according to `remap`,
/// leaving top-level sheet `.id` fields as-is (for callers that already assigned sanitized IDs
/// while constructing `remap`).
///
/// Note: nested `rs.analysis.id` and `rs.analyzable_data.id` ARE updated to stay synchronized
/// with their owning [`crate::ResultSheet`].
pub fn remap_document_sheet_references(doc: &mut ProjectDocument, remap: &BTreeMap<SheetId, SheetId>) {
    if remap.is_empty() {
        return;
    }
    apply_opt_sheet_remap(&mut doc.active_sheet_id, remap);
    apply_opt_sheet_remap(&mut doc.family_anchor_sheet_id, remap);
    for legacy in &mut doc.legacy_unverified_links {
        apply_sheet_remap(&mut legacy.sheet_id, remap);
    }

    for ds in &mut doc.data_sheets {
        remap_data_sheet_references(ds, remap);
    }

    for info in &mut doc.info_sheets {
        for linked in &mut info.linked_data_sheets {
            apply_sheet_remap(linked, remap);
        }
        remap_inline_hook_tokens(&mut info.notes_markdown, remap);
        visit_floating_notes_mut(&mut info.floating_notes, |text| remap_inline_hook_tokens(text, remap));
    }

    for rs in &mut doc.result_sheets {
        apply_sheet_remap(&mut rs.analysis.id, remap);
        apply_opt_sheet_remap(&mut rs.analysis.source_sheet_id, remap);
        remap_analysis_kind_references(&mut rs.analysis.kind, remap);
        if let Some(ref mut derived) = rs.analyzable_data {
            apply_sheet_remap(&mut derived.id, remap);
            remap_data_sheet_references(derived, remap);
        }
        for cell_id in &mut rs.eliminated_outliers {
            apply_sheet_remap(&mut cell_id.sheet_id, remap);
        }
        visit_floating_notes_mut(&mut rs.floating_notes, |text| remap_inline_hook_tokens(text, remap));
    }

    for gs in &mut doc.graph_sheets {
        remap_graph_sheet_references(gs, remap);
    }

    for ls in &mut doc.layout_sheets {
        remap_layout_sheet_references(ls, remap);
    }

    for group in &mut doc.axis_link_groups {
        for member in &mut group.members {
            apply_sheet_remap(member, remap);
        }
    }
}

/// Remap all internal [`SheetId`] references and inline template hook tokens inside a [`GraphSpec`].
pub fn remap_graph_spec_references(spec: &mut GraphSpec, remap: &BTreeMap<SheetId, SheetId>) {
    if remap.is_empty() {
        return;
    }
    apply_sheet_remap(&mut spec.primary_source_sheet_id, remap);
    for series in &mut spec.series {
        apply_sheet_remap(&mut series.source_sheet_id, remap);
        if let Some(ref mut ov) = series.regression_overlay {
            apply_sheet_remap(&mut ov.result_sheet_id, remap);
        }
    }
    for cmp in &mut spec.comparisons {
        apply_sheet_remap(&mut cmp.result_sheet_id, remap);
    }
    if let Some(ref mut cld) = spec.compact_letter_display {
        apply_sheet_remap(&mut cld.result_sheet_id, remap);
    }
    for ann in &mut spec.annotations {
        match ann {
            GraphAnnotation::EmbeddedResultTable { result_sheet_id, .. } | GraphAnnotation::ModelEquation { result_sheet_id, .. } => {
                apply_sheet_remap(result_sheet_id, remap);
            }
            GraphAnnotation::TextBox { .. }
            | GraphAnnotation::LineOrArrow { .. }
            | GraphAnnotation::Shape { .. }
            | GraphAnnotation::EmbeddedImage { .. } => {}
        }
    }
    if let Some(ref mut caption) = spec.caption {
        caption.remap_sheet_ids(remap);
    }
    spec.visit_text_fields_mut(|text| remap_inline_hook_tokens(text, remap));
}

/// Remap all internal [`SheetId`] references and inline template hook tokens inside a [`LayoutSpec`].
pub fn remap_layout_spec_references(spec: &mut LayoutSpec, remap: &BTreeMap<SheetId, SheetId>) {
    if remap.is_empty() {
        return;
    }
    for item in &mut spec.items {
        match item {
            LayoutItem::LiveGraph { graph_sheet_id, .. } => apply_sheet_remap(graph_sheet_id, remap),
            LayoutItem::LiveTable { source_sheet_id, .. } => apply_sheet_remap(source_sheet_id, remap),
            LayoutItem::TextCallout { .. } | LayoutItem::EmbeddedImage { .. } => {}
        }
    }
    visit_layout_spec_text_fields_mut(spec, |text| remap_inline_hook_tokens(text, remap));
}

fn rewrite_inline_hooks(text: &mut String, mut rewrite: impl FnMut(&str) -> Option<String>) {
    if !text.contains("{{") {
        return;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    let mut changed = false;

    while let Some((before, after_open)) = rest.split_once("{{") {
        out.push_str(before);
        let Some((raw_inner, after_close)) = after_open.split_once("}}") else {
            out.push_str("{{");
            out.push_str(after_open);
            rest = "";
            break;
        };
        if let Some(rewritten) = rewrite(raw_inner) {
            out.push_str(&rewritten);
            changed = true;
        } else {
            out.push_str("{{");
            out.push_str(raw_inner);
            out.push_str("}}");
        }
        rest = after_close;
    }
    out.push_str(rest);
    if changed {
        *text = out;
    }
}

/// Rewrite inline `{{info:<sheet>:<key>}}`, `{{result:<sheet>:[<ds>:]<key>}}`, and
/// `{{scalar:<sheet>:<rest>}}` template hooks inside `text` according to `remap`.
///
/// Supports legacy sheet IDs containing `:` via longest-prefix matching against `remap`.
pub fn remap_inline_hook_tokens(text: &mut String, remap: &BTreeMap<SheetId, SheetId>) {
    if remap.is_empty() {
        return;
    }
    rewrite_inline_hooks(text, |raw_inner| rewrite_hook_token(raw_inner, remap));
}

fn visit_layout_spec_text_fields_mut(spec: &mut LayoutSpec, f: impl FnMut(&mut String)) {
    spec.visit_text_fields_mut(f);
}

fn visit_floating_notes_mut(notes: &mut [FloatingNote], mut f: impl FnMut(&mut String)) {
    for note in notes {
        f(&mut note.body_markdown);
    }
}

fn apply_sheet_remap(id: &mut SheetId, remap: &BTreeMap<SheetId, SheetId>) {
    if let Some(mapped) = remap.get(id) {
        *id = mapped.clone();
    }
}

fn apply_opt_sheet_remap(id: &mut Option<SheetId>, remap: &BTreeMap<SheetId, SheetId>) {
    if let Some(inner) = id {
        apply_sheet_remap(inner, remap);
    }
}

/// Remap all [`SheetId`] and [`HookSource`] references stored inside an [`AnalysisKind`].
pub fn remap_analysis_kind_references(kind: &mut AnalysisKind, remap: &BTreeMap<SheetId, SheetId>) {
    if remap.is_empty() {
        return;
    }
    kind.visit_sheet_ids_mut(|id| apply_sheet_remap(id, remap));
}

fn remap_data_sheet_references(ds: &mut DataSheet, remap: &BTreeMap<SheetId, SheetId>) {
    apply_opt_sheet_remap(&mut ds.info_sheet_id, remap);
    if let Some(sd) = &mut ds.study_design {
        sd.remap_sheet_ids(remap);
    }
    for region in &mut ds.linked_regions {
        if let LinkSource::InternalSheet { ref mut sheet_id, .. } = region.spec.source {
            apply_sheet_remap(sheet_id, remap);
        }
    }
    visit_floating_notes_mut(&mut ds.floating_notes, |text| remap_inline_hook_tokens(text, remap));
}

fn remap_graph_sheet_references(gs: &mut GraphSheet, remap: &BTreeMap<SheetId, SheetId>) {
    remap_graph_spec_references(&mut gs.spec, remap);
    visit_floating_notes_mut(&mut gs.floating_notes, |text| remap_inline_hook_tokens(text, remap));
}

fn remap_layout_sheet_references(ls: &mut LayoutSheet, remap: &BTreeMap<SheetId, SheetId>) {
    remap_layout_spec_references(&mut ls.spec, remap);
    visit_floating_notes_mut(&mut ls.floating_notes, |text| remap_inline_hook_tokens(text, remap));
}

fn find_longest_remapped_prefix<'a>(after_kind: &'a str, remap: &'a BTreeMap<SheetId, SheetId>) -> Option<(&'a SheetId, &'a str)> {
    remap
        .iter()
        .filter_map(|(old_id, new_id)| {
            let rest = after_kind.strip_prefix(old_id.as_str())?;
            let after_colon = rest.strip_prefix(':')?;
            Some((old_id.as_str().len(), new_id, after_colon))
        })
        .max_by_key(|(len, _, _)| *len)
        .map(|(_, new_id, rest)| (new_id, rest))
}

fn lookup_remap_str<'a>(sheet: &str, remap: &'a BTreeMap<SheetId, SheetId>) -> Option<&'a SheetId> {
    remap.iter().find_map(|(old_id, new_id)| (old_id.as_str() == sheet).then_some(new_id))
}

fn rewrite_hook_token(raw_inner: &str, remap: &BTreeMap<SheetId, SheetId>) -> Option<String> {
    if let Some(parsed) = parse_hook_token_borrowed(raw_inner) {
        let rewritten = match parsed {
            ParsedHookToken::InfoScoped { sheet, name } => lookup_remap_str(sheet, remap).map(|new_id| format!("{{{{info:{new_id}:{name}}}}}")),
            ParsedHookToken::ResultScalar { sheet, data_set_index, param } => lookup_remap_str(sheet, remap).map(|new_id| {
                if let Some(ds) = data_set_index {
                    format!("{{{{result:{new_id}:{ds}:{param}}}}}")
                } else {
                    format!("{{{{result:{new_id}:{param}}}}}")
                }
            }),
            ParsedHookToken::InfoUnscoped { .. } | ParsedHookToken::FileConstant(_) => None,
        };
        if rewritten.is_some() {
            return rewritten;
        }
    }

    let trimmed = raw_inner.trim();
    if let Some(after_info) = trimmed.strip_prefix("info:") {
        let after_info = after_info.trim_start();
        if let Some((new_id, rest)) = find_longest_remapped_prefix(after_info, remap) {
            let name = rest.trim();
            if !name.is_empty() {
                return Some(format!("{{{{info:{new_id}:{name}}}}}"));
            }
        }
    } else if let Some(after_res) = trimmed.strip_prefix("result:") {
        let after_res = after_res.trim_start();
        if let Some((new_id, rest)) = find_longest_remapped_prefix(after_res, remap) {
            if let Some((ds_str, param)) = rest.split_once(':')
                && let Ok(ds) = ds_str.trim().parse::<usize>()
                && !param.trim().is_empty()
            {
                return Some(format!("{{{{result:{new_id}:{ds}:{}}}}}", param.trim()));
            }
            let param = rest.trim();
            if !param.is_empty() {
                return Some(format!("{{{{result:{new_id}:{param}}}}}"));
            }
        }
    } else if let Some(after_scalar) = trimmed.strip_prefix("scalar:") {
        let after_scalar = after_scalar.trim_start();
        if let Some((new_id, rest)) = find_longest_remapped_prefix(after_scalar, remap) {
            let tail = rest.trim();
            if !tail.is_empty() {
                return Some(format!("{{{{scalar:{new_id}:{tail}}}}}"));
            }
        }
    }
    None
}

/// Split the curve number off a key such as `Slope [DS2]`, counting from zero.
fn split_curve_suffix(key: &str) -> Option<(&str, usize)> {
    let (name, number) = key.trim().strip_suffix(']')?.rsplit_once(" [DS")?;
    Some((name, number.parse::<usize>().ok()?.checked_sub(1)?))
}

/// Move the data-set number of a result value, and the same number inside a key such as `Slope [DS2]`.
pub fn renumber_scalar_reference(key: &mut String, data_set_index: &mut Option<usize>, mut to: impl FnMut(usize) -> usize) {
    if let Some(number) = data_set_index {
        *number = to(*number);
    }
    if let Some((name, number)) = split_curve_suffix(key) {
        *key = format!("{name} [DS{}]", to(number).saturating_add(1));
    }
}

/// Lowercase scalar keys of `rs` that exist only with an explicit `data_set_index` (never
/// sheet-global `None`). Unindexed hooks (`{{result:id:Key}}`, `data_set_index: None`) for
/// these keys resolve to dataset `0` and must be bound to `to(0)` whenever dataset `0` moves.
#[must_use]
pub fn per_dataset_only_scalar_keys_for_result(rs: &crate::ResultSheet) -> BTreeSet<String> {
    let mut indexed = BTreeSet::new();
    let mut global = BTreeSet::new();
    for s in &rs.scalars {
        let k = s.key.trim().to_ascii_lowercase();
        if k.is_empty() {
            continue;
        }
        if s.data_set_index.is_some() {
            indexed.insert(k);
        } else {
            global.insert(k);
        }
    }
    indexed.retain(|k| !global.contains(k));
    indexed
}

fn per_dataset_only_scalar_keys(doc: &ProjectDocument, id: &SheetId) -> BTreeSet<String> {
    doc.result_sheet(id).map(per_dataset_only_scalar_keys_for_result).unwrap_or_default()
}

fn renumber_scalar_reference_for_result(
    key: &mut String,
    data_set_index: &mut Option<usize>,
    per_dataset_keys: &BTreeSet<String>,
    to: &impl Fn(usize) -> usize,
) {
    if data_set_index.is_none() && split_curve_suffix(key).is_none() && per_dataset_keys.contains(&key.trim().to_ascii_lowercase()) {
        let moved = to(0);
        if moved != 0 {
            *data_set_index = Some(moved);
        }
        return;
    }
    renumber_scalar_reference(key, data_set_index, to);
}

/// Data-set numbers that texts and analysis settings use to quote values of result `id`.
#[must_use]
pub fn quoted_data_set_numbers(doc: &ProjectDocument, id: &SheetId) -> BTreeSet<usize> {
    let per_dataset_keys = per_dataset_only_scalar_keys(doc, id);
    let mut numbers = BTreeSet::new();
    let mut add = |hooks: Vec<HookSource>| {
        for hook in hooks {
            if let HookSource::ResultScalar { result_sheet_id, parameter_key, data_set_index } = hook
                && result_sheet_id == *id
            {
                let suffix_idx = split_curve_suffix(&parameter_key).map(|(_, number)| number);
                numbers.extend(data_set_index);
                numbers.extend(suffix_idx);
                if data_set_index.is_none() && suffix_idx.is_none() && per_dataset_keys.contains(&parameter_key.trim().to_ascii_lowercase()) {
                    numbers.insert(0);
                }
            }
        }
    };
    let data_notes = doc.data_sheets.iter().map(|s| &s.floating_notes);
    let info_notes = doc.info_sheets.iter().map(|s| &s.floating_notes);
    let result_notes = doc.result_sheets.iter().map(|s| &s.floating_notes);
    let derived_notes = doc.result_sheets.iter().filter_map(|s| s.analyzable_data.as_ref()).map(|d| &d.floating_notes);
    let graph_notes = doc.graph_sheets.iter().map(|s| &s.floating_notes);
    let layout_notes = doc.layout_sheets.iter().map(|s| &s.floating_notes);
    for note in data_notes.chain(info_notes).chain(result_notes).chain(derived_notes).chain(graph_notes).chain(layout_notes).flatten() {
        add(extract_template_hooks(&note.body_markdown));
    }
    doc.info_sheets.iter().for_each(|s| add(extract_template_hooks(&s.notes_markdown)));
    doc.graph_sheets.iter().for_each(|s| add(s.spec.inline_hooks()));
    doc.layout_sheets.iter().for_each(|s| add(s.spec.inline_hooks()));
    doc.result_sheets.iter().for_each(|s| add(s.analysis.kind.hooked_sources()));
    for gs in &doc.graph_sheets {
        for ann in &gs.spec.annotations {
            if let crate::GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, .. } = ann
                && result_sheet_id == id
            {
                numbers.insert(*data_set_index);
            }
        }
    }
    for rs in &doc.result_sheets {
        if let crate::AnalysisKind::MonteCarloSimulation(mc) = &rs.analysis.kind {
            for scalar in &mc.tracked_scalars {
                if scalar.result_sheet_id.as_ref().or(mc.downstream_result_sheet_id.as_ref()) == Some(id) {
                    let suffix_idx = split_curve_suffix(&scalar.parameter_key).map(|(_, number)| number);
                    numbers.extend(scalar.data_set_index);
                    numbers.extend(suffix_idx);
                    if scalar.data_set_index.is_none()
                        && suffix_idx.is_none()
                        && per_dataset_keys.contains(&scalar.parameter_key.trim().to_ascii_lowercase())
                    {
                        numbers.insert(0);
                    }
                }
            }
        }
    }
    numbers
}

/// Move the data-set numbers that texts and analysis settings use to quote values of result `id`.
pub fn renumber_result_quotes(doc: &mut ProjectDocument, id: &SheetId, to: impl Fn(usize) -> usize) {
    let per_dataset_keys = per_dataset_only_scalar_keys(doc, id);
    renumber_result_quotes_with_keys(doc, id, &per_dataset_keys, to);
}

/// Move the data-set numbers that texts and analysis settings use to quote values of result `id`,
/// using precomputed `per_dataset_keys` (for example from a donor result sheet before `clear_results`
/// clears `scalars` during `sheet.applyPipeline`, `F35`).
pub fn renumber_result_quotes_with_keys(doc: &mut ProjectDocument, id: &SheetId, per_dataset_keys: &BTreeSet<String>, to: impl Fn(usize) -> usize) {
    let in_text = |text: &mut String| {
        rewrite_inline_hooks(text, |raw_inner| match parse_hook_token_borrowed(raw_inner) {
            Some(ParsedHookToken::ResultScalar { sheet, mut data_set_index, param }) if sheet == id.as_str() => {
                let mut key = param.to_owned();
                renumber_scalar_reference_for_result(&mut key, &mut data_set_index, per_dataset_keys, &to);
                let number = data_set_index.map(|n| format!("{n}:")).unwrap_or_default();
                Some(format!("{{{{result:{id}:{number}{key}}}}}"))
            }
            _ => None,
        });
    };
    for ds in &mut doc.data_sheets {
        visit_floating_notes_mut(&mut ds.floating_notes, in_text);
    }
    for info in &mut doc.info_sheets {
        in_text(&mut info.notes_markdown);
        visit_floating_notes_mut(&mut info.floating_notes, in_text);
    }
    for rs in &mut doc.result_sheets {
        visit_floating_notes_mut(&mut rs.floating_notes, in_text);
        if let Some(ref mut derived) = rs.analyzable_data {
            visit_floating_notes_mut(&mut derived.floating_notes, in_text);
        }
        rs.analysis.kind.visit_hooks_mut(|hook| {
            if let HookSource::ResultScalar { result_sheet_id, parameter_key, data_set_index } = hook
                && result_sheet_id == id
            {
                renumber_scalar_reference_for_result(parameter_key, data_set_index, per_dataset_keys, &to);
            }
        });
        if let crate::AnalysisKind::MonteCarloSimulation(mc) = &mut rs.analysis.kind {
            let downstream = mc.downstream_result_sheet_id.clone();
            for scalar in &mut mc.tracked_scalars {
                if scalar.result_sheet_id.as_ref().or(downstream.as_ref()) == Some(id) {
                    renumber_scalar_reference_for_result(&mut scalar.parameter_key, &mut scalar.data_set_index, per_dataset_keys, &to);
                }
            }
        }
    }
    for gs in &mut doc.graph_sheets {
        gs.spec.visit_text_fields_mut(in_text);
        visit_floating_notes_mut(&mut gs.floating_notes, in_text);
    }
    for ls in &mut doc.layout_sheets {
        visit_layout_spec_text_fields_mut(&mut ls.spec, in_text);
        visit_floating_notes_mut(&mut ls.floating_notes, in_text);
    }
}

/// Move `GraphAnnotation::ModelEquation::data_set_index` entries bound to result `id`.
pub fn renumber_result_model_equations(doc: &mut ProjectDocument, id: &SheetId, to: impl Fn(usize) -> usize) {
    for gs in &mut doc.graph_sheets {
        for ann in &mut gs.spec.annotations {
            if let crate::GraphAnnotation::ModelEquation { result_sheet_id, data_set_index, .. } = ann
                && result_sheet_id == id
            {
                *data_set_index = to(*data_set_index);
            }
        }
    }
}

fn pin_unscoped_info_tokens(text: &mut String, default_info_id: &SheetId) {
    rewrite_inline_hooks(text, |raw_inner| match parse_hook_token_borrowed(raw_inner) {
        Some(ParsedHookToken::InfoUnscoped { name }) => Some(format!("{{{{info:{default_info_id}:{name}}}}}")),
        _ => None,
    });
}

/// Before merging `doc` into another project, pin unscoped `{{info:Name}}` tokens and hooks on
/// sheets without a paired [`crate::InfoSheet`] to `doc.info_sheets[0]` so host Info sheets cannot shadow them.
pub fn pin_unscoped_info_hooks_in_document(doc: &mut ProjectDocument) {
    let Some(default_info_id) = doc.info_sheets.first().map(|info| info.id.clone()) else {
        return;
    };
    pin_unscoped_info_hooks_with_id(doc, &default_info_id);
}

/// Pin unscoped `{{info:Name}}` tokens and [`HookSource::InfoConstant`] hooks on unpaired sheets
/// in `doc` to `fallback_info_id` (which may be a real `InfoSheet` or a reserved non-existent sentinel
/// [`SheetId`] preserving unresolved tokens across project merges).
pub fn pin_unscoped_info_hooks_with_id(doc: &mut ProjectDocument, fallback_info_id: &SheetId) {
    let default_info_id = fallback_info_id.clone();
    let (ds_unpaired, rs_unpaired, gs_unpaired) = {
        let index = doc.sheet_index();
        let has_valid_info = |info_id: Option<&SheetId>| info_id.is_some_and(|iid| index.info_sheet(iid).is_some());
        let ds_flags: Vec<bool> = doc.data_sheets.iter().map(|ds| !has_valid_info(ds.info_sheet_id.as_ref())).collect();
        let rs_flags: Vec<bool> = doc.result_sheets.iter().map(|rs| !has_valid_info(index.paired_info_sheet_id(&rs.id))).collect();
        let gs_flags: Vec<bool> =
            doc.graph_sheets.iter().map(|gs| !has_valid_info(index.paired_info_sheet_id(&gs.spec.primary_source_sheet_id))).collect();
        (ds_flags, rs_flags, gs_flags)
    };

    for (ds, unpaired) in doc.data_sheets.iter_mut().zip(ds_unpaired) {
        if unpaired {
            visit_floating_notes_mut(&mut ds.floating_notes, |text| pin_unscoped_info_tokens(text, &default_info_id));
        }
    }
    for info in &mut doc.info_sheets {
        pin_unscoped_info_tokens(&mut info.notes_markdown, &info.id);
        visit_floating_notes_mut(&mut info.floating_notes, |text| pin_unscoped_info_tokens(text, &info.id));
    }
    for (rs, unpaired) in doc.result_sheets.iter_mut().zip(rs_unpaired) {
        if unpaired {
            visit_floating_notes_mut(&mut rs.floating_notes, |text| pin_unscoped_info_tokens(text, &default_info_id));
            if let Some(ref mut derived) = rs.analyzable_data {
                visit_floating_notes_mut(&mut derived.floating_notes, |text| pin_unscoped_info_tokens(text, &default_info_id));
            }
            rs.analysis.kind.visit_hooks_mut(|hook| {
                if let HookSource::InfoConstant { info_sheet_id, .. } = hook
                    && info_sheet_id.is_none()
                {
                    *info_sheet_id = Some(default_info_id.clone());
                }
            });
        }
    }
    for (gs, unpaired) in doc.graph_sheets.iter_mut().zip(gs_unpaired) {
        if !unpaired {
            continue;
        }
        gs.spec.visit_text_fields_mut(|text| pin_unscoped_info_tokens(text, &default_info_id));
        visit_floating_notes_mut(&mut gs.floating_notes, |text| pin_unscoped_info_tokens(text, &default_info_id));
    }
    for ls in &mut doc.layout_sheets {
        visit_layout_spec_text_fields_mut(&mut ls.spec, |text| pin_unscoped_info_tokens(text, &default_info_id));
        visit_floating_notes_mut(&mut ls.floating_notes, |text| pin_unscoped_info_tokens(text, &default_info_id));
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use crate::{
        AnalysisKind, AnalysisSpec, DescriptiveSpec, InfoSheet, LayoutSheet, LayoutSpec, MonteCarloSpec, MonteCarloTrackedScalar, NormalizeAnchor,
        ResultScalarEntry, ResultSheet, TransformAnalysisSpec,
    };

    #[test]
    fn layout_row_col_labels_and_shared_legend_title_participate_in_hook_remapping() {
        let mut doc = ProjectDocument::new("Layout Hooks").unwrap();
        let info = InfoSheet::new_preseeded(SheetId::new("info-1"), "Info 1").unwrap();
        doc.add_info_sheet(info).unwrap();

        let mut res =
            ResultSheet::new(AnalysisSpec::new("res-1", "data-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
        res.scalars.push(ResultScalarEntry { key: String::from("Mean"), data_set_index: Some(0), value: 12.0, units: None });
        doc.add_result_sheet(res).unwrap();

        let mut lspec = LayoutSpec {
            row_labels: vec![String::from("Row {{result:res-1:0:Mean}} ({{info:Kd}})")],
            col_labels: vec![String::from("Col {{result:res-1:0:Mean}}")],
            ..LayoutSpec::default()
        };
        lspec.shared_legend.title = Some(String::from("Legend {{result:res-1:0:Mean}} {{info:Kd}}"));
        doc.add_layout_sheet(LayoutSheet::new("lay-1", "Layout 1", lspec).unwrap()).unwrap();

        let hooks = doc.layout_sheets[0].spec.inline_hooks();
        assert_eq!(hooks.len(), 5, "inline_hooks must collect row_labels, col_labels, and shared_legend.title: {hooks:?}");

        let quoted = quoted_data_set_numbers(&doc, &SheetId::new("res-1"));
        assert!(quoted.contains(&0));

        renumber_result_quotes(&mut doc, &SheetId::new("res-1"), |n| n + 1);
        assert_eq!(doc.layout_sheets[0].spec.row_labels[0], "Row {{result:res-1:1:Mean}} ({{info:Kd}})");
        assert_eq!(doc.layout_sheets[0].spec.col_labels[0], "Col {{result:res-1:1:Mean}}");
        assert_eq!(doc.layout_sheets[0].spec.shared_legend.title.as_deref(), Some("Legend {{result:res-1:1:Mean}} {{info:Kd}}"));

        pin_unscoped_info_hooks_in_document(&mut doc);
        assert_eq!(doc.layout_sheets[0].spec.row_labels[0], "Row {{result:res-1:1:Mean}} ({{info:info-1:Kd}})");
        assert_eq!(doc.layout_sheets[0].spec.shared_legend.title.as_deref(), Some("Legend {{result:res-1:1:Mean}} {{info:info-1:Kd}}"));

        let remap = BTreeMap::from([(SheetId::new("res-1"), SheetId::new("res-9")), (SheetId::new("info-1"), SheetId::new("info-9"))]);
        remap_document_sheet_references(&mut doc, &remap);
        assert_eq!(doc.layout_sheets[0].spec.row_labels[0], "Row {{result:res-9:1:Mean}} ({{info:info-9:Kd}})");
        assert_eq!(doc.layout_sheets[0].spec.col_labels[0], "Col {{result:res-9:1:Mean}}");
        assert_eq!(doc.layout_sheets[0].spec.shared_legend.title.as_deref(), Some("Legend {{result:res-9:1:Mean}} {{info:info-9:Kd}}"));
    }

    #[test]
    fn unindexed_per_dataset_result_hooks_bind_on_shift_while_global_scalars_stay_unindexed() {
        let mut doc = ProjectDocument::new("Unindexed Hooks").unwrap();
        let mut res =
            ResultSheet::new(AnalysisSpec::new("res-1", "data-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
        res.scalars.push(ResultScalarEntry { key: String::from("Mean"), data_set_index: Some(0), value: 10.0, units: None });
        res.scalars.push(ResultScalarEntry { key: String::from("Mean"), data_set_index: Some(1), value: 20.0, units: None });
        res.scalars.push(ResultScalarEntry { key: String::from("P value"), data_set_index: None, value: 0.01, units: None });
        doc.add_result_sheet(res).unwrap();

        let norm = ResultSheet::new(
            AnalysisSpec::new(
                "res-norm",
                "data-1",
                AnalysisKind::Transform(TransformAnalysisSpec::Normalize {
                    zero_anchor: NormalizeAnchor::Hooked(HookSource::ResultScalar {
                        result_sheet_id: SheetId::new("res-1"),
                        parameter_key: String::from("Mean"),
                        data_set_index: None,
                    }),
                    hundred_anchor: NormalizeAnchor::Hooked(HookSource::ResultScalar {
                        result_sheet_id: SheetId::new("res-1"),
                        parameter_key: String::from("P value"),
                        data_set_index: None,
                    }),
                    output_percent: true,
                    per_data_set: true,
                }),
            )
            .unwrap(),
        )
        .unwrap();
        doc.add_result_sheet(norm).unwrap();

        let mc_spec = MonteCarloSpec {
            downstream_result_sheet_id: Some(SheetId::new("res-1")),
            tracked_scalars: vec![
                MonteCarloTrackedScalar {
                    label: String::from("Mean"),
                    result_sheet_id: None,
                    parameter_key: String::from("Mean"),
                    data_set_index: None,
                },
                MonteCarloTrackedScalar {
                    label: String::from("P"),
                    result_sheet_id: None,
                    parameter_key: String::from("P value"),
                    data_set_index: None,
                },
            ],
            ..MonteCarloSpec::default()
        };
        doc.add_result_sheet(ResultSheet::new(AnalysisSpec::new("res-mc", "data-1", AnalysisKind::MonteCarloSimulation(mc_spec)).unwrap()).unwrap())
            .unwrap();

        let lspec = LayoutSpec { col_labels: vec![String::from("M={{result:res-1:Mean}} P={{result:res-1:P value}}")], ..LayoutSpec::default() };
        doc.add_layout_sheet(LayoutSheet::new("lay-1", "Layout 1", lspec).unwrap()).unwrap();

        assert!(quoted_data_set_numbers(&doc, &SheetId::new("res-1")).contains(&0));

        renumber_result_quotes(&mut doc, &SheetId::new("res-1"), |n| n + 1);
        assert_eq!(doc.layout_sheets[0].spec.col_labels[0], "M={{result:res-1:1:Mean}} P={{result:res-1:P value}}");
        if let AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) =
            &doc.result_sheet(&SheetId::new("res-norm")).unwrap().analysis.kind
        {
            assert_eq!(
                *zero_anchor,
                NormalizeAnchor::Hooked(HookSource::ResultScalar {
                    result_sheet_id: SheetId::new("res-1"),
                    parameter_key: String::from("Mean"),
                    data_set_index: Some(1),
                })
            );
            assert_eq!(
                *hundred_anchor,
                NormalizeAnchor::Hooked(HookSource::ResultScalar {
                    result_sheet_id: SheetId::new("res-1"),
                    parameter_key: String::from("P value"),
                    data_set_index: None,
                })
            );
        }
        if let AnalysisKind::MonteCarloSimulation(mc) = &doc.result_sheet(&SheetId::new("res-mc")).unwrap().analysis.kind {
            assert_eq!(mc.tracked_scalars[0].data_set_index, Some(1));
            assert_eq!(mc.tracked_scalars[1].data_set_index, None);
        }
    }

    #[test]
    fn quoted_data_set_numbers_includes_derived_analyzable_floating_notes_and_with_keys_rebinds() {
        use crate::{ColumnDesignHint, ColumnTable, DataSheet, FloatingNote, RectPt, TableArchetype};

        let mut doc = ProjectDocument::new("Derived Notes").unwrap();
        let mut res =
            ResultSheet::new(AnalysisSpec::new("res-1", "data-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).unwrap()).unwrap();
        res.scalars.push(ResultScalarEntry { key: String::from("Mean"), data_set_index: Some(0), value: 5.0, units: None });
        let donor_keys = per_dataset_only_scalar_keys_for_result(&res);
        // Simulate `clear_results: true` clearing `scalars` before `renumber_result_quotes_with_keys`.
        res.scalars.clear();
        let mut derived =
            DataSheet::new("derived", "Derived", TableArchetype::Column(ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 2, 2).unwrap()))
                .unwrap();
        derived.floating_notes.push(FloatingNote::new("n1", RectPt::new(0.0, 0.0, 100.0, 40.0), "{{result:res-1:2:Mean}} and {{result:res-1:Mean}}"));
        res.analyzable_data = Some(derived);
        doc.add_result_sheet(res).unwrap();

        let quoted = quoted_data_set_numbers(&doc, &SheetId::new("res-1"));
        assert!(quoted.contains(&2), "must scan rs.analyzable_data.floating_notes: {quoted:?}");

        renumber_result_quotes_with_keys(&mut doc, &SheetId::new("res-1"), &donor_keys, |n| if n == 0 { 1 } else { n + 1 });
        let note_body = &doc.result_sheet(&SheetId::new("res-1")).unwrap().analyzable_data.as_ref().unwrap().floating_notes[0].body_markdown;
        assert_eq!(note_body, "{{result:res-1:3:Mean}} and {{result:res-1:1:Mean}}");
    }
}
