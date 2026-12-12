//! Consolidated sheet-ID remapping across all typed [`SheetId`] references and inline template
//! hooks (`{{info:...}}`, `{{result:...}}`, `{{scalar:...}}`) in a [`ProjectDocument`].
//!
//! Used both by external archive import sanitization and by project-merge collision renumbering
//! so every `SheetId`-bearing field in the document model is handled in one canonical place.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::analysis::{AnalysisKind, NormalizeAnchor, ParameterScope, TransformAnalysisSpec};
use crate::graph::{GraphAnnotation, GraphSheet, GraphSpec};
use crate::ids::{FloatingNote, HookSource, ParsedHookToken, SheetId, parse_hook_token_borrowed};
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
    visit_graph_spec_text_fields_mut(spec, |text| remap_inline_hook_tokens(text, remap));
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

fn visit_analysis_kind_hooks_mut(kind: &mut AnalysisKind, mut f: impl FnMut(&mut HookSource)) {
    match kind {
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate { simulation_mode: Some(crate::SimulationMode::Column(col_sim)), .. }) => {
            for hook in col_sim.hooked_means.iter_mut().flatten() {
                f(hook);
            }
        }
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) => {
            if let NormalizeAnchor::Hooked(hook) = zero_anchor {
                f(hook);
            }
            if let NormalizeAnchor::Hooked(hook) = hundred_anchor {
                f(hook);
            }
        }
        AnalysisKind::NonlinearRegression(fit) => {
            for rule in &mut fit.parameter_rules {
                if let ParameterScope::HookedConstant(hook) = &mut rule.scope {
                    f(hook);
                }
            }
            if let Some(dist) = &mut fit.plot_distribution {
                for hook in dist.parameter_hooks.iter_mut().flatten() {
                    f(hook);
                }
            }
        }
        _ => {}
    }
}

fn visit_graph_spec_text_fields_mut(spec: &mut GraphSpec, mut f: impl FnMut(&mut String)) {
    f(&mut spec.title);
    for axis in [&mut spec.x_axis, &mut spec.y_axis].into_iter().chain(spec.y2_axis.as_mut()) {
        f(&mut axis.title);
        for tick in &mut axis.additional_ticks {
            if let Some(ref mut label) = tick.label {
                f(label);
            }
        }
        for thr in &mut axis.thresholds {
            if let Some(ref mut label) = thr.label {
                f(label);
            }
        }
    }
    for series in &mut spec.series {
        if let Some(ref mut label) = series.legend_label {
            f(label);
        }
    }
    for cmp in &mut spec.comparisons {
        if let crate::BracketLabelMode::Custom(ref mut label) = cmp.label_mode {
            f(label);
        }
    }
    for ann in &mut spec.annotations {
        if let GraphAnnotation::TextBox { markdown, .. } = ann {
            f(markdown);
        }
    }
}

fn visit_layout_spec_text_fields_mut(spec: &mut LayoutSpec, mut f: impl FnMut(&mut String)) {
    for item in &mut spec.items {
        if let LayoutItem::TextCallout { markdown, .. } = item {
            f(markdown);
        }
    }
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

fn remap_hook_source(hook: &mut HookSource, remap: &BTreeMap<SheetId, SheetId>) {
    match hook {
        HookSource::InfoConstant { info_sheet_id, .. } => apply_opt_sheet_remap(info_sheet_id, remap),
        HookSource::ResultScalar { result_sheet_id, .. } => apply_sheet_remap(result_sheet_id, remap),
        HookSource::ColumnTitleValue { data_sheet_id, .. } => apply_sheet_remap(data_sheet_id, remap),
    }
}

/// Remap all [`SheetId`] and [`HookSource`] references stored inside an [`AnalysisKind`].
pub fn remap_analysis_kind_references(kind: &mut AnalysisKind, remap: &BTreeMap<SheetId, SheetId>) {
    if remap.is_empty() {
        return;
    }
    visit_analysis_kind_hooks_mut(kind, |hook| remap_hook_source(hook, remap));
    match kind {
        AnalysisKind::PowerAnalysis(power) => {
            apply_opt_sheet_remap(&mut power.info_sheet_id, remap);
        }
        AnalysisKind::MonteCarloSimulation(mc) => {
            apply_opt_sheet_remap(&mut mc.downstream_result_sheet_id, remap);
            for scalar in &mut mc.tracked_scalars {
                apply_opt_sheet_remap(&mut scalar.result_sheet_id, remap);
            }
        }
        _ => {}
    }
}

fn remap_data_sheet_references(ds: &mut DataSheet, remap: &BTreeMap<SheetId, SheetId>) {
    apply_opt_sheet_remap(&mut ds.info_sheet_id, remap);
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
            ParsedHookToken::InfoUnscoped { .. } => None,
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

fn pin_unscoped_info_tokens(text: &mut String, default_info_id: &SheetId) {
    rewrite_inline_hooks(text, |raw_inner| match parse_hook_token_borrowed(raw_inner) {
        Some(ParsedHookToken::InfoUnscoped { name }) => Some(format!("{{{{info:{default_info_id}:{name}}}}}")),
        _ => None,
    });
}

struct PairedInfoIndex<'a> {
    info_ids: HashSet<&'a SheetId>,
    ds_info: HashMap<&'a SheetId, Option<&'a SheetId>>,
    rs_links: HashMap<&'a SheetId, (Option<&'a SheetId>, Option<&'a SheetId>)>,
}

impl<'a> PairedInfoIndex<'a> {
    fn build(doc: &'a ProjectDocument) -> Self {
        let info_ids: HashSet<&'a SheetId> = doc.info_sheets.iter().map(|i| &i.id).collect();
        let ds_info: HashMap<&'a SheetId, Option<&'a SheetId>> = doc.data_sheets.iter().map(|ds| (&ds.id, ds.info_sheet_id.as_ref())).collect();
        let rs_links: HashMap<&'a SheetId, (Option<&'a SheetId>, Option<&'a SheetId>)> = doc
            .result_sheets
            .iter()
            .map(|rs| (&rs.id, (rs.analyzable_data.as_ref().and_then(|d| d.info_sheet_id.as_ref()), rs.analysis.source_sheet_id.as_ref())))
            .collect();
        Self { info_ids, ds_info, rs_links }
    }

    fn has_valid_info(&self, info_id: Option<&SheetId>) -> bool {
        info_id.is_some_and(|iid| self.info_ids.contains(iid))
    }

    fn sheet_has_paired_info(&self, sheet_id: &'a SheetId) -> bool {
        let mut cursor = sheet_id;
        let mut seen: HashSet<&'a SheetId> = HashSet::new();
        while seen.insert(cursor) {
            if let Some(&opt_info) = self.ds_info.get(cursor) {
                return self.has_valid_info(opt_info);
            }
            if let Some(&(derived_info, source_id)) = self.rs_links.get(cursor) {
                if self.has_valid_info(derived_info) {
                    return true;
                }
                if let Some(src) = source_id {
                    cursor = src;
                    continue;
                }
            }
            break;
        }
        false
    }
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
        let index = PairedInfoIndex::build(doc);
        let ds_flags: Vec<bool> = doc.data_sheets.iter().map(|ds| !index.has_valid_info(ds.info_sheet_id.as_ref())).collect();
        let rs_flags: Vec<bool> = doc.result_sheets.iter().map(|rs| !index.sheet_has_paired_info(&rs.id)).collect();
        let gs_flags: Vec<bool> = doc.graph_sheets.iter().map(|gs| !index.sheet_has_paired_info(&gs.spec.primary_source_sheet_id)).collect();
        (ds_flags, rs_flags, gs_flags)
    };

    for (ds, unpaired) in doc.data_sheets.iter_mut().zip(ds_unpaired) {
        if unpaired {
            visit_floating_notes_mut(&mut ds.floating_notes, |text| pin_unscoped_info_tokens(text, &default_info_id));
        }
    }
    for info in &mut doc.info_sheets {
        pin_unscoped_info_tokens(&mut info.notes_markdown, &default_info_id);
        visit_floating_notes_mut(&mut info.floating_notes, |text| pin_unscoped_info_tokens(text, &default_info_id));
    }
    for (rs, unpaired) in doc.result_sheets.iter_mut().zip(rs_unpaired) {
        if unpaired {
            visit_floating_notes_mut(&mut rs.floating_notes, |text| pin_unscoped_info_tokens(text, &default_info_id));
            if let Some(ref mut derived) = rs.analyzable_data {
                visit_floating_notes_mut(&mut derived.floating_notes, |text| pin_unscoped_info_tokens(text, &default_info_id));
            }
            visit_analysis_kind_hooks_mut(&mut rs.analysis.kind, |hook| {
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
        visit_graph_spec_text_fields_mut(&mut gs.spec, |text| pin_unscoped_info_tokens(text, &default_info_id));
        visit_floating_notes_mut(&mut gs.floating_notes, |text| pin_unscoped_info_tokens(text, &default_info_id));
    }
    for ls in &mut doc.layout_sheets {
        visit_layout_spec_text_fields_mut(&mut ls.spec, |text| pin_unscoped_info_tokens(text, &default_info_id));
        visit_floating_notes_mut(&mut ls.floating_notes, |text| pin_unscoped_info_tokens(text, &default_info_id));
    }
}
