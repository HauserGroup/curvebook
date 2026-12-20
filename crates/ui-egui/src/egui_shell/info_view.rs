//! Native `egui` `InfoSheet` workspace (`docs/planning/gui-layout-spec.md` §8.4, `R15.3`):
//! `38%` structured Key/Value/Hook-Badge constants table + `62%` formatted laboratory notes.

use std::collections::HashMap;

use curvebook_doc::{
    AnalysisKind, ConstantValue, HookSource, InfoConstant, InfoSheet, ParameterScope, ProjectDocument, SheetId, TableArchetype, VariableSource,
    extract_template_hooks,
};
use curvebook_math::SafeClamp;
use curvebook_text::expand_template_hooks;
use curvebook_transform::{DependencyTarget, extract_dependencies, parse_formula};
use egui::{CornerRadius, FontId, Id, Key, Rect, RichText, Sense, Stroke, StrokeKind, Vec2, pos2, vec2};
use serde_json::json;

use crate::UiApp;
use crate::egui_shell::ui_kit::{LinkButtonSpec, TooltipSpec, link_button};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens};
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{LocalePreset, tr_or_fallback};
use crate::inspect::ZLayer;

const DEFAULT_SPLIT_RATIO: f32 = 0.38;
const MIN_SPLIT_RATIO: f32 = 0.24;
const MAX_SPLIT_RATIO: f32 = 0.62;
const DIVIDER_VISUAL_W: f32 = 4.0;
const DIVIDER_HIT_SLOP_W: f32 = 8.0;

/// Value type selector for inline constant editing (`§8.4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum InfoConstantKind {
    #[default]
    Auto,
    Text,
    Number,
    Date,
}

impl InfoConstantKind {
    const fn from_value(value: &ConstantValue) -> Self {
        match value {
            ConstantValue::Empty => Self::Auto,
            ConstantValue::Number(_) => Self::Number,
            ConstantValue::Text(_) => Self::Text,
            ConstantValue::Date(_) => Self::Date,
        }
    }

    const fn badge(self) -> &'static str {
        match self {
            Self::Auto => "AUTO",
            Self::Text => "TXT",
            Self::Number => "NUM",
            Self::Date => "DATE",
        }
    }

    const fn as_param(self) -> Option<&'static str> {
        match self {
            Self::Auto => None,
            Self::Text => Some("text"),
            Self::Number => Some("number"),
            Self::Date => Some("date"),
        }
    }

    const fn slug(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Text => "text",
            Self::Number => "number",
            Self::Date => "date",
        }
    }
}

/// Downstream document target referencing an [`InfoConstant`] via `HookSource::InfoConstant` or `{{info:...}}`.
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
    pub(crate) downstream_refs: Vec<super::trailing_studio::InfoDownstreamRef>,
}

/// Persistent `egui_shell` editor state for `InfoSheet` (`R15.3`).
#[derive(Debug, Clone, PartialEq)]
pub struct InfoViewEguiState {
    pub selected_row: Option<usize>,
    pub editing_sheet_id: Option<SheetId>,
    pub editing_key: Option<String>,
    pub editing_value: String,
    pub notes_draft: Option<(SheetId, String)>,
    pub split_ratio: f32,
    pub editing_units: String,
    pub editing_kind: InfoConstantKind,
    pub editing_focus_seen: bool,
    pub notes_preview_mode: bool,
    pub notes_dirty: bool,
    pub notes_focus_seen: bool,
    #[doc(hidden)]
    pub ref_index_cache: Option<(u64, SheetId, InfoSheetRefIndex)>,
}

impl Default for InfoViewEguiState {
    fn default() -> Self {
        Self {
            selected_row: None,
            editing_sheet_id: None,
            editing_key: None,
            editing_value: String::new(),
            notes_draft: None,
            split_ratio: DEFAULT_SPLIT_RATIO,
            editing_units: String::new(),
            editing_kind: InfoConstantKind::Auto,
            editing_focus_seen: false,
            notes_preview_mode: false,
            notes_dirty: false,
            notes_focus_seen: false,
            ref_index_cache: None,
        }
    }
}

impl InfoViewEguiState {
    /// Flush any uncommitted notes edits for the currently tracked Info sheet before switching or saving.
    pub fn flush_pending_notes(&mut self, doc: &ProjectDocument, intents: &mut PendingUiIntents) {
        if self.notes_dirty
            && let Some((sheet_id, draft)) = self.notes_draft.clone()
        {
            flush_dirty_notes_if_needed(doc, &sheet_id, &draft, &mut self.notes_dirty, intents, true);
            self.notes_focus_seen = false;
        }
    }

    /// Clear transient note and constant-editing drafts when the underlying project or history
    /// changes (`project.new`, `project.open`, `project.restoreCheckpoint`, `edit.undo`, `edit.redo`).
    pub(crate) fn reset_project_drafts(&mut self) {
        self.notes_draft = None;
        self.notes_dirty = false;
        self.notes_focus_seen = false;
        self.editing_key = None;
        self.editing_sheet_id = None;
        self.editing_value.clear();
        self.editing_units.clear();
        self.editing_focus_seen = false;
        self.ref_index_cache = None;
    }
}

/// Per-frame region report returned by [`render_info_view`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InfoViewFrameReport {
    pub table_rect_pt: Option<Rect>,
    pub notes_rect_pt: Option<Rect>,
    pub divider_rect_pt: Option<Rect>,
    pub split_ratio: f32,
    pub hook_badge_count: usize,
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
    use super::trailing_studio::InfoDownstreamRef;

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
    use super::trailing_studio::InfoDownstreamRef;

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
    use super::trailing_studio::InfoDownstreamRef;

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

/// Render the active [`curvebook_doc::InfoSheet`] (`38%` structured constants table + `62%` notes pane).
pub fn render_info_view(
    ui: &mut egui::Ui,
    app: &UiApp,
    state: &mut InfoViewEguiState,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> InfoViewFrameReport {
    let active_id = app.document().active_sheet_id.clone();
    render_info_view_for_sheet(ui, app, active_id.as_ref(), state, tokens, enabled, meta, intents)
}

/// Render a specific [`curvebook_doc::InfoSheet`] inside `ui` (`38%` / `62%` split with draggable divider).
#[allow(clippy::too_many_arguments)]
pub fn render_info_view_for_sheet(
    ui: &mut egui::Ui,
    app: &UiApp,
    sheet_id: Option<&SheetId>,
    state: &mut InfoViewEguiState,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> InfoViewFrameReport {
    let mut report = InfoViewFrameReport { split_ratio: sanitize_split_ratio(state.split_ratio), ..InfoViewFrameReport::default() };
    let doc = app.document();
    let Some(target_id) = sheet_id else {
        return report;
    };
    let Some(info) = doc.info_sheet(target_id) else {
        return report;
    };

    sync_notes_draft_with_sheet(doc, state, info, intents);

    let avail = ui.available_rect_before_wrap();
    if avail.width() < 60.0 || avail.height() < 60.0 {
        return report;
    }

    let ratio = sanitize_split_ratio(state.split_ratio);
    let inner_w = (avail.width() - DIVIDER_VISUAL_W).max(20.0);
    let min_left = (inner_w * MIN_SPLIT_RATIO).max(160.0).min(inner_w * 0.55);
    let max_left = (inner_w * MAX_SPLIT_RATIO).max(min_left);
    let left_w = (inner_w * ratio).clamp_or_lo(min_left, max_left);
    let table_rect = Rect::from_min_max(avail.min, pos2(avail.left() + left_w, avail.bottom()));
    let divider_rect =
        Rect::from_min_max(pos2(table_rect.right(), avail.top()), pos2((table_rect.right() + DIVIDER_VISUAL_W).min(avail.right()), avail.bottom()));
    let notes_rect = Rect::from_min_max(pos2(divider_rect.right(), avail.top()), avail.max);

    report.table_rect_pt = Some(table_rect);
    report.divider_rect_pt = divider_rect.is_positive().then_some(divider_rect);
    report.notes_rect_pt = notes_rect.is_positive().then_some(notes_rect);

    super::ui_kit::apply_platform_scroll_style(ui, tokens);

    // Left Pane (38%): Structured Constants Table with Hook Badges + Typed Inline Edit
    let pane_ctx = InfoPaneRenderCtx { app, doc, info, tokens, enabled };
    let table_card = if table_rect.width() > 120.0 && table_rect.height() > 80.0 { table_rect.shrink(tokens.metrics.space_xs) } else { table_rect };
    ui.scope_builder(egui::UiBuilder::new().max_rect(table_card), |ui| {
        ui.set_clip_rect(table_card);
        super::ui_kit::paint_card_surface(ui.painter(), table_card, CornerRadius::same(tokens.metrics.radius_lg), tokens, tokens.elevation_card);
        report.hook_badge_count = render_constants_pane(ui, &pane_ctx, state, meta, intents);
    });

    // Draggable 4pt Divider gutter with 8pt hit slop (`V4.5`).
    if divider_rect.is_positive() {
        let hit_rect = divider_rect.expand2(vec2((DIVIDER_HIT_SLOP_W - DIVIDER_VISUAL_W) * 0.5, 0.0));
        let div_resp = ui.interact(hit_rect, Id::unique(("info_split_divider", info.id.as_str())), Sense::click_and_drag());
        if div_resp.double_clicked() && enabled {
            state.split_ratio = DEFAULT_SPLIT_RATIO;
        } else if div_resp.dragged() && enabled {
            let next_left = (table_rect.width() + div_resp.drag_delta().x) / inner_w.max(1.0);
            state.split_ratio = next_left.clamp_or_lo(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO);
        }
        report.split_ratio = sanitize_split_ratio(state.split_ratio);

        ui.painter().rect_filled(divider_rect, CornerRadius::ZERO, tokens.surface_backdrop);
        super::ui_kit::paint_splitter_gutter(ui.painter(), tokens, divider_rect, false, enabled, div_resp.hovered(), div_resp.dragged());

        meta.record_response(
            ui,
            &div_resp,
            FrameInspectEntryInput {
                widget_id: "info.split_divider",
                role: "splitter",
                label: "Info Constants/Notes Splitter",
                command_id: None,
                value: Some(json!({ "ratio": report.split_ratio })),
                enabled,
                disabled_reason: (!enabled).then_some("modal dialog is active"),
                z_layer: ZLayer::SplitHandle,
                ellipsized: false,
                full_label: None,
            },
        );
    }

    // Right Pane (62%): Formatted Protocol & Experiment Notes
    if notes_rect.is_positive() {
        let notes_card =
            if notes_rect.width() > 120.0 && notes_rect.height() > 80.0 { notes_rect.shrink(tokens.metrics.space_xs) } else { notes_rect };
        ui.scope_builder(egui::UiBuilder::new().max_rect(notes_card), |ui| {
            ui.set_clip_rect(notes_card);
            super::ui_kit::paint_card_surface(ui.painter(), notes_card, CornerRadius::same(tokens.metrics.radius_lg), tokens, tokens.elevation_card);
            render_notes_pane(ui, &pane_ctx, state, meta, intents);
        });
    }

    report
}

fn next_unused_constant_name(info: &InfoSheet) -> String {
    let mut n = 1usize;
    loop {
        let candidate = format!("Constant {n}");
        if !info.constants.iter().any(|c| c.name.trim().eq_ignore_ascii_case(&candidate)) {
            return candidate;
        }
        n = n.saturating_add(1);
    }
}

fn format_localized_constant_value(value: &ConstantValue, locale_preset: &LocalePreset) -> String {
    match value {
        ConstantValue::Number(v) if v.is_finite() => {
            let normalized = if *v == 0.0 { 0.0 } else { *v };
            let text = format!("{normalized}");
            if locale_preset.decimal_separator != '.' { text.replace('.', &locale_preset.decimal_separator.to_string()) } else { text }
        }
        _ => value.display_text(),
    }
}

struct InfoPaneRenderCtx<'a> {
    app: &'a UiApp,
    doc: &'a ProjectDocument,
    info: &'a InfoSheet,
    tokens: &'a Tokens,
    enabled: bool,
}

fn render_constants_pane(
    ui: &mut egui::Ui,
    ctx: &InfoPaneRenderCtx<'_>,
    state: &mut InfoViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) -> usize {
    let InfoPaneRenderCtx { app, info, tokens, enabled, .. } = *ctx;
    let doc = app.document();
    let locale_preset = &app.locale_preset;
    let mut hook_badge_count = 0usize;
    let padded = ui.available_rect_before_wrap().shrink(8.0);
    if !padded.is_positive() {
        return 0;
    }

    ui.scope_builder(egui::UiBuilder::new().max_rect(padded), |ui| {
        ui.set_clip_rect(padded);
        let const_heading = tr_or_fallback(tokens.locale, "info.constants_heading", "Constants");

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let title_lbl = ui.add(egui::Label::new(RichText::new(const_heading).strong().color(tokens.text_strong)).truncate());
            let _ = super::ui_kit::show_tooltip(&title_lbl, tokens, super::ui_kit::TooltipSpec::new(const_heading));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let add_lbl = "+ Add Constant";
                let add_resp =
                    ui.add_enabled(enabled, crate::egui_shell::ui_kit::egui_button(ui, add_lbl, crate::egui_shell::ui_kit::ButtonRole::Ghost, false));
                meta.record_response(
                    ui,
                    &add_resp,
                    FrameInspectEntryInput {
                        widget_id: "info.add_constant",
                        role: "button",
                        label: add_lbl,
                        command_id: Some("info.setConstant"),
                        value: None,
                        enabled,
                        disabled_reason: (!enabled).then_some("modal dialog is active"),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if add_resp.clicked() && enabled {
                    let new_name = next_unused_constant_name(info);
                    intents
                        .push_engine("info.setConstant", json!({ "sheet_id": info.id.as_str(), "name": new_name, "value": serde_json::Value::Null }));
                    state.selected_row = Some(info.constants.len());
                    begin_constant_edit(state, &info.id, &InfoConstant { name: new_name, value: ConstantValue::Empty, units: None }, locale_preset);
                }
            });
        });

        ui.add_space(4.0);
        // Column header strip
        let hdr_rect = ui.allocate_space(vec2(ui.available_width().max(1.0), 22.0)).1;
        ui.painter().rect_filled(hdr_rect, CornerRadius::same(2), tokens.header_bg);
        ui.painter().rect_stroke(hdr_rect, CornerRadius::same(2), Stroke::new(1.0, tokens.divider), StrokeKind::Inside);
        let name_w = (hdr_rect.width() * 0.42).max(60.0);
        let badge_w = 72.0_f32.min((hdr_rect.width() * 0.28).max(48.0));
        let val_w = (hdr_rect.width() - name_w - badge_w).max(40.0);
        ui.painter().text(
            pos2(hdr_rect.left() + 6.0, hdr_rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Constant Name",
            FontId::proportional(tokens.metrics.font_ui_body_pt),
            tokens.text_strong,
        );
        ui.painter().text(
            pos2(hdr_rect.left() + name_w + 4.0, hdr_rect.center().y),
            egui::Align2::LEFT_CENTER,
            "Value",
            FontId::proportional(tokens.metrics.font_ui_body_pt),
            tokens.text_strong,
        );
        let hdr_badge_rect = Rect::from_min_size(pos2(hdr_rect.left() + name_w + val_w, hdr_rect.top()), vec2(badge_w, hdr_rect.height()));
        let _ =
            paint_ellipsized_cell_text(ui, hdr_badge_rect.shrink2(vec2(4.0, 2.0)), "Type / 🔗", tokens.text_strong, tokens.metrics.font_ui_body_pt);
        ui.add_space(2.0);

        let cache_hit = state.ref_index_cache.as_ref().is_some_and(|(seq, sid, _)| *seq == app.mutation_seq() && sid == &info.id);
        if !cache_hit {
            state.ref_index_cache = Some((app.mutation_seq(), info.id.clone(), build_info_sheet_ref_index(doc, info)));
        }

        let scroll_out =
            egui::ScrollArea::vertical().id_salt(("egui_shell.info.constants", info.id.as_str())).auto_shrink([false, false]).show(ui, |ui| {
                let row_w = ui.available_width().max(80.0);
                let mut rows_to_render = Vec::with_capacity(info.constants.len());
                for (idx, c) in info.constants.iter().enumerate() {
                    let norm = c.name.trim().to_ascii_lowercase();
                    let refs = state.ref_index_cache.as_ref().and_then(|(_, _, index)| index.by_constant.get(&norm)).cloned().unwrap_or_default();
                    rows_to_render.push((idx, c, refs));
                }

                for (idx, constant, refs) in rows_to_render {
                    let is_selected = state.selected_row == Some(idx);
                    let is_editing = state.editing_sheet_id.as_ref().is_none_or(|sid| sid == &info.id)
                        && state.editing_key.as_deref().is_some_and(|k| k.eq_ignore_ascii_case(&constant.name));
                    if !refs.is_empty() {
                        hook_badge_count += 1;
                    }

                    if is_editing {
                        let target = InlineConstantTarget { info, constant, locale_preset };
                        render_inline_constant_editor(ui, target, state, tokens, enabled, meta, intents);
                        continue;
                    }

                    let row_h = 26.0;
                    let (row_rect, row_resp) = ui.allocate_exact_size(vec2(row_w, row_h), if enabled { Sense::click() } else { Sense::hover() });
                    let bg = if is_selected {
                        tokens.active_bg
                    } else if row_resp.hovered() {
                        tokens.hover_bg
                    } else if idx % 2 == 1 {
                        tokens.panel_bg
                    } else {
                        tokens.surface_bg
                    };
                    ui.painter().rect_filled(row_rect, CornerRadius::same(2), bg);
                    if is_selected {
                        ui.painter().rect_stroke(row_rect, CornerRadius::same(2), Stroke::new(1.0, tokens.accent), StrokeKind::Inside);
                    }

                    let c_name_w = (row_rect.width() * 0.42).max(56.0);
                    let c_badge_w = 72.0_f32.min((row_rect.width() * 0.28).max(48.0));
                    let c_val_w = (row_rect.width() - c_name_w - c_badge_w).max(36.0);

                    let name_rect = Rect::from_min_size(row_rect.min, vec2(c_name_w, row_h));
                    let val_rect = Rect::from_min_size(pos2(name_rect.right(), row_rect.top()), vec2(c_val_w, row_h));
                    let badge_rect = Rect::from_min_size(pos2(val_rect.right(), row_rect.top()), vec2(c_badge_w, row_h));

                    let name_elided = paint_ellipsized_cell_text(
                        ui,
                        name_rect.shrink2(vec2(6.0, 2.0)),
                        &constant.name,
                        tokens.text_strong,
                        tokens.metrics.font_ui_body_pt,
                    );
                    let formatted_val = format_localized_constant_value(&constant.value, locale_preset);
                    let unit_suffix = constant.units.as_deref().filter(|u| !u.is_empty()).map_or(String::new(), |u| format!(" {u}"));
                    let val_display = if formatted_val.is_empty() { String::from("—") } else { format!("{formatted_val}{unit_suffix}") };
                    let val_col = if formatted_val.is_empty() { tokens.text_muted } else { tokens.text_primary };
                    let _ = paint_ellipsized_cell_text(ui, val_rect.shrink2(vec2(4.0, 2.0)), &val_display, val_col, tokens.metrics.font_ui_body_pt);

                    // Type pill & 🔗 Hook Badge inside trailing cell
                    if !refs.is_empty() {
                        let hook_lbl = format!("🔗 {}", refs.len());
                        let tip = refs.iter().map(|r| format!("{} — {}", r.target_title, r.context)).collect::<Vec<_>>().join("\n");
                        let hook_wid = format!("info.hook_badge.{idx}");
                        let slot = badge_rect.shrink2(vec2(2.0, 1.0));
                        let hook_resp = ui
                            .scope_builder(egui::UiBuilder::new().max_rect(slot), |ui| {
                                ui.set_clip_rect(slot.intersect(ui.clip_rect()));
                                link_button(
                                    ui,
                                    tokens,
                                    meta,
                                    LinkButtonSpec {
                                        font_size: tokens.metrics.font_ui_small_pt,
                                        command_id: Some("sheet.select"),
                                        value: Some(json!({ "constant": constant.name, "ref_count": refs.len() })),
                                        enabled,
                                        disabled_reason: (!enabled).then_some("modal dialog is active"),
                                        tooltip: Some(TooltipSpec::new(&hook_lbl).with_summary(&tip)),
                                        max_width: Some(slot.width()),
                                        min_height: slot.height().max(24.0),
                                        pad_x: 4.0,
                                        center_text: true,
                                        ..LinkButtonSpec::new(&hook_wid, &hook_lbl, ZLayer::Workspace)
                                    },
                                )
                            })
                            .inner;
                        if hook_resp.clicked() && enabled {
                            if let Some((draft_id, draft_text)) = state.notes_draft.clone()
                                && draft_id == info.id
                            {
                                flush_dirty_notes_if_needed(doc, &info.id, &draft_text, &mut state.notes_dirty, intents, true);
                                state.notes_focus_seen = false;
                            }
                            state.selected_row = Some(idx);
                            intents.push_engine("sheet.select", json!({ "sheet_id": refs[0].target_sheet_id.as_str() }));
                        }
                    } else {
                        let kind_badge = InfoConstantKind::from_value(&constant.value).badge();
                        let font = FontId::proportional(tokens.metrics.font_ui_small_pt);
                        ui.painter().text(badge_rect.center(), egui::Align2::CENTER_CENTER, kind_badge, font, tokens.text_muted);
                    }

                    let acc_name = constant.name.clone();
                    row_resp.widget_info(move || egui::WidgetInfo::selected(egui::Role::Button, enabled, is_selected, acc_name.clone()));
                    let row_wid = format!("info.const.{idx}");
                    meta.record_response(
                        ui,
                        &row_resp,
                        FrameInspectEntryInput {
                            widget_id: &row_wid,
                            role: "button",
                            label: &constant.name,
                            command_id: Some("info.setConstant"),
                            value: Some(json!({ "name": constant.name, "value": val_display, "hooks": refs.len() })),
                            enabled,
                            disabled_reason: (!enabled).then_some("modal dialog is active"),
                            z_layer: ZLayer::Workspace,
                            ellipsized: name_elided,
                            full_label: name_elided.then_some(constant.name.as_str()),
                        },
                    );
                    if row_resp.double_clicked() && enabled {
                        state.selected_row = Some(idx);
                        intents.push(crate::egui_shell::UiIntent::OpenInspector);
                        begin_constant_edit(state, &info.id, constant, locale_preset);
                    } else if row_resp.clicked() && enabled {
                        intents.push(crate::egui_shell::UiIntent::OpenInspector);
                        if state.selected_row == Some(idx) {
                            begin_constant_edit(state, &info.id, constant, locale_preset);
                        } else {
                            state.selected_row = Some(idx);
                        }
                    }
                    if name_elided {
                        let _ = super::ui_kit::show_tooltip(&row_resp, tokens, super::ui_kit::TooltipSpec::new(&constant.name));
                    }
                }
            });
        let _ = scroll_out.inner_rect;
    });

    hook_badge_count
}

struct InlineConstantTarget<'a> {
    info: &'a InfoSheet,
    constant: &'a InfoConstant,
    locale_preset: &'a LocalePreset,
}

fn begin_constant_edit(state: &mut InfoViewEguiState, info_id: &SheetId, constant: &InfoConstant, locale_preset: &LocalePreset) {
    state.editing_sheet_id = Some(info_id.clone());
    state.editing_key = Some(constant.name.clone());
    state.editing_value = format_localized_constant_value(&constant.value, locale_preset);
    state.editing_units = constant.units.clone().unwrap_or_default();
    state.editing_kind = InfoConstantKind::from_value(&constant.value);
    state.editing_focus_seen = false;
}

fn render_inline_constant_editor(
    ui: &mut egui::Ui,
    target: InlineConstantTarget<'_>,
    state: &mut InfoViewEguiState,
    tokens: &Tokens,
    enabled: bool,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let info = target.info;
    let constant = target.constant;
    let locale_preset = target.locale_preset;
    let editor_frame = egui::Frame::NONE
        .fill(tokens.panel_bg)
        .stroke(Stroke::new(1.5, tokens.accent))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(egui::Margin::same(6));

    editor_frame.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.strong(&constant.name);
            for kind in [InfoConstantKind::Auto, InfoConstantKind::Number, InfoConstantKind::Date, InfoConstantKind::Text] {
                let kind_resp = ui.add_enabled(
                    enabled,
                    crate::egui_shell::ui_kit::egui_button(
                        ui,
                        kind.badge(),
                        crate::egui_shell::ui_kit::ButtonRole::Toggle,
                        state.editing_kind == kind,
                    ),
                );
                let kind_wid = format!("info.const.kind.{}", kind.slug());
                meta.record_response(
                    ui,
                    &kind_resp,
                    FrameInspectEntryInput {
                        widget_id: &kind_wid,
                        role: "button",
                        label: kind.badge(),
                        command_id: None,
                        value: Some(json!(state.editing_kind == kind)),
                        enabled,
                        disabled_reason: (!enabled).then_some("modal dialog is active"),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if kind_resp.clicked() && enabled {
                    state.editing_kind = kind;
                }
            }
        });

        let valid_input = validate_constant_draft(state.editing_kind, &state.editing_value, locale_preset);
        ui.horizontal(|ui| {
            let edit_resp = super::ui_kit::input_border_scope(ui, tokens, |ui| {
                ui.add_enabled(
                    enabled,
                    super::ui_kit::singleline_text_edit(&mut state.editing_value)
                        .id(Id::unique(("info_const_value", info.id.as_str(), &constant.name)))
                        .desired_width(120.0),
                )
            });
            if !state.editing_focus_seen {
                edit_resp.request_focus();
                state.editing_focus_seen = true;
            }
            meta.record_response(
                ui,
                &edit_resp,
                FrameInspectEntryInput {
                    widget_id: "info.const.editor_value",
                    role: "textbox",
                    label: &constant.name,
                    command_id: Some("info.setConstant"),
                    value: Some(json!(state.editing_value)),
                    enabled,
                    disabled_reason: (!enabled).then_some("modal dialog is active"),
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );

            let units_resp = super::ui_kit::input_border_scope(ui, tokens, |ui| {
                ui.add_enabled(enabled, super::ui_kit::singleline_text_edit(&mut state.editing_units).hint_text("units").desired_width(48.0))
            });

            let save_enabled = enabled && valid_input;
            let save_resp = ui.add_enabled(
                save_enabled,
                crate::egui_shell::ui_kit::egui_button(ui, "Save", crate::egui_shell::ui_kit::ButtonRole::Secondary, false),
            );
            meta.record_response(
                ui,
                &save_resp,
                FrameInspectEntryInput {
                    widget_id: "info.const.editor_save",
                    role: "button",
                    label: "Save Constant",
                    command_id: Some("info.setConstant"),
                    value: None,
                    enabled: save_enabled,
                    disabled_reason: (!save_enabled).then_some("Enter a valid value for selected constant type"),
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );

            let cancel_resp = ui
                .add_enabled(enabled, crate::egui_shell::ui_kit::egui_button(ui, "Cancel", crate::egui_shell::ui_kit::ButtonRole::Secondary, false));
            let enter_commit = (edit_resp.lost_focus() || units_resp.lost_focus()) && ui.input(|i| i.key_pressed(Key::Enter));
            let esc_cancel = enabled && crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Escape);

            if esc_cancel || (cancel_resp.clicked() && enabled) {
                state.editing_key = None;
                state.editing_sheet_id = None;
            } else if (save_resp.clicked() || enter_commit) && save_enabled {
                commit_constant_edit(info, constant, state, locale_preset, intents);
            }
        });

        if !valid_input {
            let err_msg = match state.editing_kind {
                InfoConstantKind::Number => "Expected finite number (e.g., 12.5)",
                InfoConstantKind::Date => "Expected ISO date YYYY-MM-DD",
                _ => "Invalid value",
            };
            let err_resp = ui.colored_label(tokens.link_red, err_msg);
            meta.record_response(
                ui,
                &err_resp,
                FrameInspectEntryInput {
                    widget_id: "info.const.editor_error",
                    role: "text",
                    label: err_msg,
                    command_id: None,
                    value: None,
                    enabled: true,
                    disabled_reason: None,
                    z_layer: ZLayer::Workspace,
                    ellipsized: false,
                    full_label: None,
                },
            );
        }
    });
}

fn validate_constant_draft(kind: InfoConstantKind, draft: &str, locale_preset: &LocalePreset) -> bool {
    let trimmed = draft.trim();
    if trimmed.is_empty() {
        return true;
    }
    match kind {
        InfoConstantKind::Auto | InfoConstantKind::Text => true,
        InfoConstantKind::Number => parse_localized_number_input(trimmed, locale_preset).is_some(),
        InfoConstantKind::Date => is_valid_iso_date(trimmed),
    }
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

fn commit_constant_edit(
    info: &InfoSheet,
    constant: &InfoConstant,
    state: &mut InfoViewEguiState,
    locale_preset: &LocalePreset,
    intents: &mut PendingUiIntents,
) {
    let trimmed = state.editing_value.trim();
    let units_val = state.editing_units.trim();
    let kind = state.editing_kind;
    let parsed_num = parse_localized_number_input(trimmed, locale_preset);

    let value_json = if trimmed.is_empty() {
        serde_json::Value::Null
    } else if kind == InfoConstantKind::Number || (kind == InfoConstantKind::Auto && parsed_num.is_some()) {
        json!(parsed_num.unwrap_or(0.0))
    } else {
        json!(trimmed)
    };

    let mut params = serde_json::Map::new();
    params.insert(String::from("sheet_id"), json!(info.id.as_str()));
    params.insert(String::from("name"), json!(constant.name));
    params.insert(String::from("value"), value_json);
    params.insert(String::from("units"), if units_val.is_empty() { serde_json::Value::Null } else { json!(units_val) });
    if let Some(kind_str) = kind.as_param()
        && !trimmed.is_empty()
    {
        params.insert(String::from("kind"), json!(kind_str));
    } else if kind == InfoConstantKind::Auto && is_valid_iso_date(trimmed) {
        params.insert(String::from("kind"), json!("date"));
    }

    intents.push_engine("info.setConstant", serde_json::Value::Object(params));
    state.editing_key = None;
    state.editing_sheet_id = None;
}

fn flush_dirty_notes_if_needed(
    doc: &ProjectDocument,
    sheet_id: &SheetId,
    draft: &str,
    notes_dirty: &mut bool,
    intents: &mut PendingUiIntents,
    skip_if_unchanged: bool,
) {
    if !*notes_dirty {
        return;
    }
    if let Some(target_info) = doc.info_sheet(sheet_id)
        && (!skip_if_unchanged || target_info.notes_markdown != draft)
    {
        intents.push_engine("info.setNote", json!({ "sheet_id": sheet_id.as_str(), "text": draft, "append": false }));
    }
    *notes_dirty = false;
}

fn sync_notes_draft_with_sheet(doc: &ProjectDocument, state: &mut InfoViewEguiState, info: &InfoSheet, intents: &mut PendingUiIntents) {
    let same_sheet = state.notes_draft.as_ref().is_some_and(|(id, _)| id == &info.id);
    if !same_sheet {
        if let Some((prev_id, prev_draft)) = state.notes_draft.take() {
            flush_dirty_notes_if_needed(doc, &prev_id, &prev_draft, &mut state.notes_dirty, intents, true);
        }
        state.notes_draft = Some((info.id.clone(), info.notes_markdown.clone()));
        state.notes_dirty = false;
        state.notes_focus_seen = false;
        state.editing_sheet_id = None;
        state.editing_key = None;
        state.editing_value.clear();
        state.editing_units.clear();
        state.editing_kind = InfoConstantKind::Auto;
        state.editing_focus_seen = false;
        state.selected_row = None;
    } else if !state.notes_dirty
        && let Some((_, text)) = state.notes_draft.as_mut()
        && text != &info.notes_markdown
    {
        *text = info.notes_markdown.clone();
    }
}

fn render_notes_pane(
    ui: &mut egui::Ui,
    ctx: &InfoPaneRenderCtx<'_>,
    state: &mut InfoViewEguiState,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let InfoPaneRenderCtx { doc, info, tokens, enabled, .. } = *ctx;
    let padded = ui.available_rect_before_wrap().shrink(8.0);
    if !padded.is_positive() {
        return;
    }

    ui.scope_builder(egui::UiBuilder::new().max_rect(padded), |ui| {
        ui.set_clip_rect(padded);
        let notes_heading = tr_or_fallback(tokens.locale, "info.notes_heading", "Experiment Notes");
        let mut commit_now = false;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let hdr_lbl = ui.add(egui::Label::new(RichText::new(notes_heading).strong().color(tokens.text_strong)).truncate());
            let _ = super::ui_kit::show_tooltip(&hdr_lbl, tokens, super::ui_kit::TooltipSpec::new(notes_heading));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let save_enabled = enabled && state.notes_dirty;
                let save_resp = ui.add_enabled(
                    save_enabled,
                    crate::egui_shell::ui_kit::egui_button(ui, "Save", crate::egui_shell::ui_kit::ButtonRole::Ghost, false),
                );
                meta.record_response(
                    ui,
                    &save_resp,
                    FrameInspectEntryInput {
                        widget_id: "info.notes.save",
                        role: "button",
                        label: "Save Notes",
                        command_id: Some("info.setNote"),
                        value: None,
                        enabled: save_enabled,
                        disabled_reason: (!save_enabled).then_some("No unsaved notes changes"),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if save_resp.clicked() && save_enabled {
                    commit_now = true;
                }

                let preview_lbl = if state.notes_preview_mode { "Edit" } else { "Preview" };
                let prev_resp = ui.add_enabled(
                    enabled,
                    crate::egui_shell::ui_kit::egui_button(ui, preview_lbl, crate::egui_shell::ui_kit::ButtonRole::Toggle, state.notes_preview_mode),
                );
                meta.record_response(
                    ui,
                    &prev_resp,
                    FrameInspectEntryInput {
                        widget_id: "info.notes.preview_toggle",
                        role: "button",
                        label: preview_lbl,
                        command_id: None,
                        value: Some(json!(state.notes_preview_mode)),
                        enabled,
                        disabled_reason: (!enabled).then_some("modal dialog is active"),
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if prev_resp.clicked() && enabled {
                    state.notes_preview_mode = !state.notes_preview_mode;
                }
            });
        });

        ui.add_space(2.0);
        // Markdown formatting toolbar (icon-only ghost buttons with tooltips, `design-language.md` §7)
        ui.horizontal_wrapped(|ui| {
            use crate::egui_shell::icons::IconId;
            ui.spacing_mut().item_spacing.x = tokens.metrics.space_xs;
            let formats: &[(&str, IconId, &str, &str, &str)] = &[
                ("info.format.heading", IconId::TextH, "Heading", "Insert Markdown heading", "\n## Heading\n"),
                ("info.format.bold", IconId::TextB, "Bold", "Insert bold text", "**bold**"),
                ("info.format.italic", IconId::TextItalic, "Italic", "Insert italic text", "*italic*"),
                ("info.format.mono", IconId::Code, "Code", "Insert inline monospace code", "`code`"),
                ("info.format.bullet", IconId::ListBullets, "Bulleted List", "Insert bulleted list item", "\n- Item"),
                ("info.format.numbered", IconId::ListNumbers, "Numbered List", "Insert numbered list item", "\n1. Step"),
            ];
            let btn_enabled = enabled && !state.notes_preview_mode;
            let disabled_reason = if !enabled {
                Some("modal dialog is active")
            } else if state.notes_preview_mode {
                Some("Switch to Edit mode to format notes")
            } else {
                None
            };
            for &(wid, icon_id, lbl, summary, snippet) in formats {
                let (_, alloc) = ui.allocate_exact_size(Vec2::splat(tokens.metrics.min_hit_target_pt), Sense::click());
                let alloc = if btn_enabled { alloc } else { alloc.on_hover_cursor(egui::CursorIcon::Default) };
                let btn = super::ui_kit::paint_icon_button_state(ui, alloc, icon_id, lbl, "", false, btn_enabled);
                let btn = super::ui_kit::show_tooltip_with_mode(
                    &btn,
                    tokens,
                    super::ui_kit::TooltipSpec { title: lbl, shortcut: None, summary: Some(summary), disabled_reason },
                    super::ui_kit::TooltipMode::ModalAlwaysOpen,
                );
                meta.record_response(
                    ui,
                    &btn,
                    FrameInspectEntryInput {
                        widget_id: wid,
                        role: "button",
                        label: lbl,
                        command_id: None,
                        value: None,
                        enabled: btn_enabled,
                        disabled_reason,
                        z_layer: ZLayer::Workspace,
                        ellipsized: false,
                        full_label: None,
                    },
                );
                if btn.clicked()
                    && btn_enabled
                    && let Some((_, draft)) = state.notes_draft.as_mut()
                {
                    draft.push_str(snippet);
                    state.notes_dirty = true;
                }
            }
        });

        ui.separator();

        let scroll_out =
            egui::ScrollArea::vertical().id_salt(("egui_shell.info.notes", info.id.as_str())).auto_shrink([false, false]).show(ui, |ui| {
                if state.notes_preview_mode {
                    let raw = state.notes_draft.as_ref().map_or(info.notes_markdown.as_str(), |(_, s)| s.as_str());
                    let expanded = expand_template_hooks(raw, |token| resolve_hook_preview(doc, Some(info), &ctx.app.locale_preset, token));
                    render_formatted_markdown_preview(ui, &expanded, tokens);
                } else if let Some((_, draft)) = state.notes_draft.as_mut() {
                    let avail_w = ui.available_width().max(80.0);
                    let edit = crate::egui_shell::ui_kit::multiline_text_edit(draft)
                        .id(Id::unique(("info_notes_editor", info.id.as_str())))
                        .desired_width(avail_w)
                        .desired_rows(10)
                        .hint_text("Protocol conditions, reagent lots, notebook references");
                    let resp = super::ui_kit::input_border_scope(ui, tokens, |ui| ui.add_enabled(enabled, edit));
                    if resp.changed() {
                        state.notes_dirty = true;
                    }
                    if resp.has_focus() {
                        state.notes_focus_seen = true;
                    }
                    let cmd_enter = resp.has_focus() && ui.input(|i| (i.modifiers.command || i.modifiers.ctrl) && i.key_pressed(Key::Enter));
                    let focus_commit = state.notes_focus_seen && resp.lost_focus();
                    if (cmd_enter || focus_commit) && state.notes_dirty && enabled {
                        commit_now = true;
                    }
                    meta.record_response(
                        ui,
                        &resp,
                        FrameInspectEntryInput {
                            widget_id: "info.notes_editor",
                            role: "textbox",
                            label: notes_heading,
                            command_id: Some("info.setNote"),
                            value: Some(json!({ "len": draft.len(), "dirty": state.notes_dirty })),
                            enabled,
                            disabled_reason: (!enabled).then_some("modal dialog is active"),
                            z_layer: ZLayer::Workspace,
                            ellipsized: false,
                            full_label: None,
                        },
                    );
                }
            });
        let _ = scroll_out.inner_rect;

        let shortcut_flush = enabled
            && state.notes_dirty
            && ui.input(|i| (i.modifiers.command || i.modifiers.ctrl) && (i.key_pressed(Key::S) || i.key_pressed(Key::E) || i.key_pressed(Key::W)));
        let outside_click_flush = enabled
            && state.notes_dirty
            && ui.input(|i| i.pointer.primary_pressed() && i.pointer.interact_pos().is_some_and(|p| !padded.contains(p)));
        if shortcut_flush || outside_click_flush {
            commit_now = true;
        }

        if commit_now
            && state.notes_dirty
            && let Some((_, draft)) = &state.notes_draft
        {
            flush_dirty_notes_if_needed(doc, &info.id, draft, &mut state.notes_dirty, intents, false);
            state.notes_focus_seen = false;
        }
    });
}

fn format_hook_result_scalar(value: f64, locale_preset: &LocalePreset) -> String {
    let raw = curvebook_math::format::format_adaptive_scalar(value, 4);
    crate::grid_view::localize_decimal_str(raw, locale_preset)
}

/// Resolve `{{info:...}}` and `{{result:...}}` template hooks for Info-sheet notes and
/// floating-note overlays using `locale_preset` and `owning_info` (falling back to
/// `doc.info_sheets.first()` for unscoped `{{info:Name}}` hooks on non-info sheets).
pub(crate) fn resolve_hook_preview(
    doc: &ProjectDocument,
    owning_info: Option<&InfoSheet>,
    locale_preset: &LocalePreset,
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
    None
}

fn render_formatted_markdown_preview(ui: &mut egui::Ui, markdown: &str, tokens: &Tokens) {
    if markdown.trim().is_empty() {
        ui.colored_label(tokens.text_muted, "(No experimental notes recorded yet)");
        return;
    }
    for line in markdown.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            ui.add_space(4.0);
        } else if let Some(heading) = trimmed.strip_prefix("## ").or_else(|| trimmed.strip_prefix("# ")) {
            ui.label(RichText::new(heading).font(crate::egui_shell::fonts::title_font_id(ui.ctx(), tokens)).color(tokens.text_strong));
        } else if let Some(bullet) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            ui.label(RichText::new(format!("• {bullet}")).color(tokens.text_primary));
        } else if let Some(code) = trimmed.strip_prefix('`').and_then(|s| s.strip_suffix('`')) {
            ui.label(RichText::new(code).monospace().color(tokens.text_primary));
        } else {
            ui.label(RichText::new(trimmed).color(tokens.text_primary));
        }
    }
}

fn paint_ellipsized_cell_text(ui: &egui::Ui, rect: Rect, text: &str, color: egui::Color32, size_pt: f32) -> bool {
    if text.is_empty() || rect.width() <= 2.0 || rect.height() <= 2.0 {
        return false;
    }
    let mut job = egui::text::LayoutJob::single_section(
        text.to_owned(),
        egui::text::TextFormat { font_id: FontId::proportional(size_pt), color, ..Default::default() },
    );
    job.wrap = egui::text::TextWrapping { max_width: rect.width().max(1.0), max_rows: 1, break_anywhere: false, overflow_character: Some('…') };
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let elided = galley.elided;
    let y = rect.center().y - galley.size().y * 0.5;
    ui.painter().with_clip_rect(rect).galley(pos2(rect.left(), y), galley, color);
    elided
}

fn sanitize_split_ratio(ratio: f32) -> f32 {
    if ratio.is_finite() { ratio.clamp_or_lo(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO) } else { DEFAULT_SPLIT_RATIO }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iso_date_shape_validation_accepts_valid_and_rejects_edges() {
        assert!(is_valid_iso_date("2026-11-20"));
        assert!(is_valid_iso_date("0001-01-01"));
        assert!(is_valid_iso_date("9999-12-31"));
        assert!(is_valid_iso_date("2026-01-31"));

        assert!(!is_valid_iso_date("+123-01-01"));
        assert!(!is_valid_iso_date("-123-01-01"));
        assert!(!is_valid_iso_date("0000-12-31"));
        assert!(!is_valid_iso_date("10000-01-01"));
        assert!(!is_valid_iso_date("2026-13-01"));
        assert!(!is_valid_iso_date("2026-00-01"));
        assert!(!is_valid_iso_date("2026-01-00"));
        assert!(!is_valid_iso_date("2026-01-32"));
        assert!(!is_valid_iso_date("2026-1-01"));
        assert!(!is_valid_iso_date("2026/01/01"));
        assert!(!is_valid_iso_date("2026-+1-01"));
        assert!(!is_valid_iso_date("2026-01-+1"));
        assert!(!is_valid_iso_date(""));
    }

    #[test]
    fn next_unused_constant_name_avoids_case_insensitive_collisions() {
        let mut info = InfoSheet::new_preseeded("info-test", "Test").unwrap();
        info.constants.clear();
        assert_eq!(next_unused_constant_name(&info), "Constant 1");

        info.constants.push(InfoConstant::new("Constant 2", ConstantValue::Number(2.0), None).unwrap());
        info.constants.push(InfoConstant::new("Constant 3", ConstantValue::Number(3.0), None).unwrap());
        assert_eq!(next_unused_constant_name(&info), "Constant 1");

        info.constants.push(InfoConstant::new("constant 1", ConstantValue::Number(1.0), None).unwrap());
        assert_eq!(next_unused_constant_name(&info), "Constant 4");
    }

    #[test]
    fn localized_number_draft_validation_accepts_comma_decimals_in_de_locale() {
        let de = LocalePreset::for_locale("de");
        assert!(validate_constant_draft(InfoConstantKind::Number, "1,5", &de));
        assert!(validate_constant_draft(InfoConstantKind::Number, "-1.234,5", &de));
        assert!(!validate_constant_draft(InfoConstantKind::Number, "abc", &de));
    }
}
